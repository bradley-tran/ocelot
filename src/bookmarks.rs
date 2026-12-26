//! The pages that the user wants to find again.

use std::path::PathBuf;

use url::Url;

use crate::address::readable;
use crate::files;
use crate::find::has_words;

pub struct Bookmarks {
    /// One bookmark per line, with the address first and then the title. The newest is the last.
    file: Option<PathBuf>,
    all: Vec<Bookmark>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Bookmark {
    pub url: Url,
    pub title: String,
}

impl Bookmarks {
    /// Without a file, bookmarks are gone when Ocelot quits.
    pub fn open(file: Option<PathBuf>) -> Self {
        let all = Vec::new();
        Self { file, all }
    }

    /// Reads the bookmarks again, because the user or another window may have changed them.
    pub fn refresh(&mut self) -> Result<(), String> {
        if let Some(file) = &self.file {
            let explain = |error| format!("Could not read the bookmarks: {error}");
            let content = files::read(file).and_then(text).map_err(explain)?;
            self.all = content.lines().filter_map(parse).collect();
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// The bookmarks that have all of these words in their title or address, newest first.
    pub fn search(&self, words: &str) -> Vec<&Bookmark> {
        let all = self.all.iter().rev();
        all.filter(|mark| {
            let Bookmark { url, title } = mark;
            has_words(&format!("{title} {url} {}", readable(url)), words)
        })
        .collect()
    }

    /// Adds a bookmark for a page, or removes the one that is there. Tells whether there is one now.
    pub fn toggle(&mut self, url: &Url, title: &str) -> Result<bool, String> {
        let mut is_new = false;
        self.change(|lines| {
            let before = lines.len();
            lines.retain(|line| !is_for(line, url));
            is_new = lines.len() == before;
            if is_new {
                lines.push(format!("{url} {}", one_line(title)).trim_end().to_owned());
            }
        })?;
        Ok(is_new)
    }

    pub fn remove(&mut self, url: &Url) -> Result<(), String> {
        self.change(|lines| lines.retain(|line| !is_for(line, url)))
    }

    /// Changes the lines of the file. The ones that are no bookmarks stay as they are.
    fn change(&mut self, change: impl FnOnce(&mut Vec<String>)) -> Result<(), String> {
        let mut all = Vec::new();
        let apply = |content: &str| -> String {
            let mut lines = content.lines().map(str::to_owned).collect();
            change(&mut lines);
            all = lines.iter().filter_map(|line| parse(line)).collect();
            lines.iter().map(|line| format!("{line}\n")).collect()
        };
        if let Some(file) = &self.file {
            files::update(file, |content| {
                Ok(Some(apply(&text(content)?).into_bytes()))
            })
            .map_err(|error| format!("Could not change the bookmarks: {error}"))?;
        } else {
            let own = self.all.iter();
            let own: Vec<_> = own
                .map(|mark| format!("{} {}", mark.url, mark.title))
                .collect();
            apply(&own.join("\n"));
        }
        self.all = all;
        Ok(())
    }
}

fn text(content: Option<Vec<u8>>) -> Result<String, String> {
    String::from_utf8(content.unwrap_or_default()).map_err(|_| "the file is not text".into())
}

fn parse(line: &str) -> Option<Bookmark> {
    let line = line.trim();
    let (url, title) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    Some(Bookmark {
        url: Url::parse(url).ok()?,
        title: one_line(title),
    })
}

fn is_for(line: &str, url: &Url) -> bool {
    parse(line).is_some_and(|mark| mark.url == *url)
}

/// Text from a page without line breaks and other characters that do not belong in a title.
pub fn one_line(text: &str) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    fn url(url: &str) -> Url {
        Url::parse(url).unwrap()
    }

    fn found(bookmarks: &Bookmarks, words: &str) -> Vec<String> {
        let found = bookmarks.search(words).into_iter();
        found
            .map(|mark| format!("{} {}", mark.url, mark.title))
            .collect()
    }

    #[test]
    fn bookmarks_can_be_added_found_and_removed() {
        let mut marks = Bookmarks::open(None);
        assert!(marks.is_empty());
        assert_eq!(marks.toggle(&url("https://a.test/"), "Hà Nội"), Ok(true));
        let title = " The \n Rust\x1b[2J Book ";
        assert_eq!(
            marks.toggle(&url("https://b.test/book#one"), title),
            Ok(true)
        );
        let (a, b) = (
            "https://a.test/ Hà Nội",
            "https://b.test/book#one The Rust [2J Book",
        );
        assert_eq!(found(&marks, ""), [b, a]);
        assert_eq!(found(&marks, "book rust"), [b]);
        assert_eq!(found(&marks, "noi A.test"), [a]);
        assert_eq!(found(&marks, "rust noi"), Vec::<String>::new());
        assert_eq!(marks.toggle(&url("https://b.test/book#one"), ""), Ok(false));
        assert_eq!(found(&marks, ""), [a]);
        marks.remove(&url("https://a.test/")).unwrap();
        assert!(marks.is_empty());
    }

    #[test]
    fn windows_and_people_can_change_the_file() {
        let temp = Temp::new("bookmarks");
        let file = temp.0.join("bookmarks");
        let mut one = Bookmarks::open(Some(file.clone()));
        let mut two = Bookmarks::open(Some(file.clone()));
        one.refresh().unwrap();
        one.toggle(&url("https://a.test/"), "A").unwrap();
        two.toggle(&url("https://b.test/"), "").unwrap();
        one.refresh().unwrap();
        assert_eq!(found(&one, ""), ["https://b.test/ ", "https://a.test/ A"]);
        // What someone has written into the file by hand stays there.
        let content = "# Mine\nhttps://a.test/ A\n\n  https://c.test   C  c\n";
        std::fs::write(&file, content).unwrap();
        two.toggle(&url("https://a.test/"), "A").unwrap();
        assert_eq!(found(&two, ""), ["https://c.test/ C c"]);
        let content = std::fs::read_to_string(&file).unwrap();
        assert_eq!(content, "# Mine\n\n  https://c.test   C  c\n");
        // Nothing is lost if the file is something else.
        std::fs::write(&file, b"\xff\xfe").unwrap();
        assert!(two.toggle(&url("https://a.test/"), "A").is_err());
        assert!(two.refresh().is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"\xff\xfe");
    }
}
