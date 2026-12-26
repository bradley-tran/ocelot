//! The pages that the user has been to, so that Ocelot can suggest them again.

use std::cell::OnceCell;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use url::Url;

use crate::bookmarks::one_line;
use crate::files;
use crate::find::Letters;
use crate::suggest;

/// If there are more pages, the ones go that the user has not been to for the longest time.
const MOST_PAGES: usize = if cfg!(test) { 50 } else { 5000 };
/// Longer addresses hold whole files, or what somebody is in the middle of.
const LONGEST_ADDRESS: usize = 2000;
const LONGEST_TITLE: usize = 200;

/// A page that the user has been to.
#[derive(Clone, Debug)]
pub struct Known {
    pub address: String,
    pub title: String,
    pub visits: u32,
    /// When the user was there last, in seconds since 1970.
    pub last: u64,
    /// What people can type to find it. It takes a while to work this out for all pages, so that waits until
    /// they do.
    letters: OnceCell<Letters>,
}

impl Known {
    fn new(address: String, title: String, visits: u32, last: u64) -> Self {
        Self {
            letters: OnceCell::new(),
            address,
            title,
            visits,
            last,
        }
    }

    pub fn letters(&self) -> &Letters {
        let letters = || suggest::letters(&self.address, &self.title);
        self.letters.get_or_init(letters)
    }

    fn set_title(&mut self, title: &str) {
        if !title.is_empty() && self.title != title {
            title.clone_into(&mut self.title);
            self.letters = OnceCell::new();
        }
    }

    fn parse(line: &str) -> Option<Self> {
        let mut parts = line.splitn(4, ' ');
        let mut next = || parts.next();
        let (last, visits) = (next()?.parse().ok()?, next()?.parse().ok()?);
        let address = next()?;
        Url::parse(address).ok()?;
        let title = one_line(next().unwrap_or_default());
        Some(Self::new(address.into(), title, visits, last))
    }
}

/// Something that the file does not have yet.
struct News {
    address: String,
    title: String,
    /// When the user went there. Nothing if only the title is new.
    time: Option<u64>,
}

impl News {
    /// Changes a list of pages, which has the latest ones at the end.
    fn apply(&self, all: &mut Vec<Known>) {
        let index = all.iter().rposition(|known| known.address == self.address);
        match (index, self.time) {
            (Some(index), None) => all[index].set_title(&self.title),
            (None, None) => {}
            (index, Some(time)) => {
                let new = || Known::new(self.address.clone(), String::new(), 0, 0);
                let mut known = index.map_or_else(new, |index| all.remove(index));
                known.set_title(&self.title);
                known.visits = known.visits.saturating_add(1);
                known.last = time;
                all.push(known);
            }
        }
    }
}

pub struct Visited {
    /// One page per line: when the user was there last, how often, the address, and the title.
    file: Option<PathBuf>,
    all: Vec<Known>,
    news: Vec<News>,
    problem: Option<String>,
}

impl Visited {
    /// Without a file, the pages are forgotten when Ocelot quits.
    pub fn open(file: Option<PathBuf>) -> Self {
        Self {
            file,
            all: Vec::new(),
            news: Vec::new(),
            problem: None,
        }
    }

    /// Reads the pages again, because the user may have been to others in another window.
    pub fn refresh(&mut self) -> Result<(), String> {
        if let Some(file) = &self.file {
            self.all = parse(files::read(file)?);
            self.news.iter().for_each(|news| news.apply(&mut self.all));
        }
        Ok(())
    }

    pub fn all(&self) -> &[Known] {
        &self.all
    }

    /// Notes that the user has gone to a page. This does not write it down yet.
    pub fn add(&mut self, url: &Url, title: &str, time: u64) {
        self.note(url, title, Some(time));
    }

    /// Notes what a page is called now. Scripts often say that a little later.
    pub fn rename(&mut self, url: &Url, title: &str) {
        let title = short_title(title);
        let address = address(url);
        let mut all = self.all.iter().rev();
        let known = all.find(|known| Some(&known.address) == address.as_ref());
        if !title.is_empty() && known.is_some_and(|known| known.title != title) {
            // Some pages count something in there, and only the last one matters.
            self.news
                .retain(|news| news.time.is_some() || Some(&news.address) != address.as_ref());
            self.note(url, &title, None);
        }
    }

    fn note(&mut self, url: &Url, title: &str, time: Option<u64>) {
        let Some(address) = address(url) else { return };
        let title = short_title(title);
        let news = News {
            address,
            title,
            time,
        };
        news.apply(&mut self.all);
        if self.file.is_some() {
            self.news.push(news);
        }
    }

    /// Writes down where the user has been since the last time. A new title alone has to wait, because some
    /// pages change theirs every second. The same problem is only reported once.
    pub fn save(&mut self) -> Result<(), String> {
        if self.news.iter().all(|news| news.time.is_none()) {
            return Ok(());
        }
        let problem = self.change(|_| ()).err();
        let before = std::mem::replace(&mut self.problem, problem);
        match &self.problem {
            Some(problem) if self.problem != before => Err(problem.clone()),
            _ => Ok(()),
        }
    }

    /// Writes down everything, because Ocelot quits.
    pub fn finish(&mut self) {
        if !self.news.is_empty() {
            let _ = self.change(|_| ());
        }
    }

    pub fn forget(&mut self, address: &str) -> Result<(), String> {
        self.change(|all| all.retain(|known| known.address != address))
    }

    pub fn forget_all(&mut self) -> Result<(), String> {
        self.change(Vec::clear)
    }

    fn change(&mut self, change: impl FnOnce(&mut Vec<Known>)) -> Result<(), String> {
        let Some(file) = &self.file else {
            change(&mut self.all);
            return Ok(());
        };
        let mut all = Vec::new();
        files::update(file, |content| {
            all = parse(content);
            self.news.iter().for_each(|news| news.apply(&mut all));
            change(&mut all);
            let extra = all.len().saturating_sub(MOST_PAGES);
            all.drain(..extra);
            let lines = all.iter().map(|known| {
                let line = format!(
                    "{} {} {} {}",
                    known.last, known.visits, known.address, known.title
                );
                line.trim_end().to_owned() + "\n"
            });
            Ok(Some(lines.collect::<String>().into_bytes()))
        })
        .map_err(|error| format!("Could not change the list of pages you visited: {error}"))?;
        self.all = all;
        self.news.clear();
        Ok(())
    }
}

/// Leaves out whatever makes no sense.
fn parse(content: Option<Vec<u8>>) -> Vec<Known> {
    let content = content.unwrap_or_default();
    let content = String::from_utf8_lossy(&content);
    content.lines().filter_map(Known::parse).collect()
}

fn short_title(title: &str) -> String {
    let title = one_line(title);
    match title.char_indices().nth(LONGEST_TITLE) {
        Some((end, _)) => title[..end].trim_end().to_owned(),
        None => title,
    }
}

/// How the list calls a page. It has no names and passwords, and all parts of a page are the same one.
/// Gives nothing if the page cannot be found again by its address.
pub fn address(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https" | "file") {
        return None;
    }
    let mut url = url.clone();
    // This fails for files, which have none.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    // Some pages with scripts show something else for each of these.
    if !url
        .fragment()
        .is_some_and(|part| part.starts_with(['/', '!']))
    {
        url.set_fragment(None);
    }
    Some(String::from(url)).filter(|address| address.len() <= LONGEST_ADDRESS)
}

/// The current time in seconds since 1970.
pub fn now() -> u64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |time| time.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    fn url(url: &str) -> Url {
        Url::parse(url).unwrap()
    }

    fn content(file: &std::path::Path) -> String {
        std::fs::read_to_string(file).unwrap()
    }

    #[test]
    fn pages_are_there_the_next_time() {
        let temp = Temp::new("visited");
        let file = temp.0.join("history");
        let mut visited = Visited::open(Some(file.clone()));
        visited.refresh().unwrap();
        visited.save().unwrap();
        assert!(!file.exists());
        visited.add(&url("https://a.test/x"), " Hà\n Nội\x1b ", 5);
        visited.add(&url("https://b.test/"), "", 6);
        visited.add(&url("https://a.test/x"), "", 7);
        visited.save().unwrap();
        let expected = "6 1 https://b.test/\n7 2 https://a.test/x Hà Nội\n";
        assert_eq!(content(&file), expected);
        let mut again = Visited::open(Some(file.clone()));
        again.refresh().unwrap();
        again.add(&url("https://b.test/"), "B", 9);
        again.save().unwrap();
        let expected = "7 2 https://a.test/x Hà Nội\n9 2 https://b.test/ B\n";
        assert_eq!(content(&file), expected);
        // Lines that make no sense do no harm.
        std::fs::write(
            &file,
            b"x\n1 2\n3 4 nowhere\n5 6 https://c.test/ C  c\n\xff\n",
        )
        .unwrap();
        again.refresh().unwrap();
        assert_eq!(again.all().len(), 1);
        assert_eq!((again.all()[0].visits, &*again.all()[0].title), (6, "C c"));
    }

    #[test]
    fn windows_share_the_list() {
        let temp = Temp::new("visited-windows");
        let file = temp.0.join("history");
        let mut one = Visited::open(Some(file.clone()));
        let mut two = Visited::open(Some(file.clone()));
        one.add(&url("https://a.test/"), "A", 1);
        two.add(&url("https://b.test/"), "B", 2);
        one.save().unwrap();
        // This one has not written anything yet, and still knows both.
        two.refresh().unwrap();
        assert_eq!(two.all().len(), 2);
        two.save().unwrap();
        assert_eq!(
            content(&file),
            "1 1 https://a.test/ A\n2 1 https://b.test/ B\n"
        );
        // What the user forgets in one is gone for all.
        one.forget("https://b.test/").unwrap();
        two.add(&url("https://c.test/"), "C", 3);
        two.save().unwrap();
        assert_eq!(
            content(&file),
            "1 1 https://a.test/ A\n3 1 https://c.test/ C\n"
        );
        one.add(&url("https://d.test/"), "D", 4);
        one.forget_all().unwrap();
        assert_eq!((content(&file).as_str(), one.all().len()), ("", 0));
        two.finish();
        assert_eq!(content(&file), "");
    }

    #[test]
    fn a_new_title_alone_is_not_worth_writing() {
        let temp = Temp::new("visited-titles");
        let file = temp.0.join("history");
        let mut visited = Visited::open(Some(file.clone()));
        let page = url("https://a.test/");
        visited.rename(&page, "Unknown");
        visited.add(&page, "(0) Mail", 1);
        visited.save().unwrap();
        let finds = |visited: &Visited, word| {
            let known = &visited.all()[0];
            known.letters().place_of(&Letters::new(word)).is_some()
        };
        assert!(finds(&visited, "0"));
        visited.rename(&page, "(0) Mail");
        assert!(visited.news.is_empty());
        for count in 1..100 {
            visited.rename(&page, &format!("({count}) Mail"));
            visited.save().unwrap();
        }
        visited.rename(&page, "  ");
        assert_eq!(content(&file), "1 1 https://a.test/ (0) Mail\n");
        assert_eq!(
            (visited.all()[0].title.as_str(), visited.news.len()),
            ("(99) Mail", 1)
        );
        assert!(finds(&visited, "99"));
        visited.finish();
        assert_eq!(content(&file), "1 1 https://a.test/ (99) Mail\n");
        assert!(finds(&visited, "99") && !finds(&visited, "0"));
    }

    #[test]
    fn the_list_does_not_grow_forever() {
        let temp = Temp::new("visited-many");
        let file = temp.0.join("history");
        let mut visited = Visited::open(Some(file.clone()));
        for number in 0..MOST_PAGES + 5 {
            let title = "long ".repeat(1000);
            visited.add(&url(&format!("https://a.test/{number}")), &title, 1);
        }
        visited.add(&url("https://a.test/5"), "", 1);
        visited.save().unwrap();
        let content = content(&file);
        assert_eq!(content.lines().count(), MOST_PAGES);
        assert!(content.starts_with("1 1 https://a.test/6 long"));
        assert!(
            content
                .lines()
                .last()
                .unwrap()
                .starts_with("1 2 https://a.test/5 long")
        );
        assert!(content.lines().all(|line| line.len() < 250));
    }

    #[test]
    fn a_problem_is_only_reported_once() {
        let temp = Temp::new("visited-problem");
        std::fs::write(&temp.0, "no folder").unwrap();
        let mut visited = Visited::open(Some(temp.0.join("history")));
        visited.add(&url("https://a.test/"), "A", 1);
        assert!(
            visited
                .save()
                .unwrap_err()
                .contains("list of pages you visited")
        );
        visited.add(&url("https://b.test/"), "B", 1);
        assert_eq!(visited.save(), Ok(()));
        std::fs::remove_file(&temp.0).unwrap();
        visited.save().unwrap();
        assert_eq!(content(&temp.0.join("history")).lines().count(), 2);
    }

    #[test]
    fn addresses_lead_back_and_give_nothing_away() {
        let long = format!("https://a.test/{}", "x".repeat(LONGEST_ADDRESS));
        for (page, expected) in [
            (
                "https://me:secret@a.test/x?y=1#part",
                Some("https://a.test/x?y=1"),
            ),
            ("https://a.test/#/mail/3", Some("https://a.test/#/mail/3")),
            ("https://a.test/#!mail", Some("https://a.test/#!mail")),
            (
                "file:///home/me/a%20b.html#c",
                Some("file:///home/me/a%20b.html"),
            ),
            ("about:blank", None),
            ("data:text/html,x", None),
            ("blob:https://a.test/1", None),
            (long.as_str(), None),
        ] {
            assert_eq!(address(&url(page)).as_deref(), expected, "{page}");
        }
    }
}
