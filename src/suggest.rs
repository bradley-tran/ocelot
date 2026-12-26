//! Finds the pages that the user could mean while they type an address.

use std::cmp::Reverse;
use std::collections::HashSet;

use url::Url;

use crate::address::readable;
use crate::bookmarks::Bookmarks;
use crate::find::Letters;
use crate::visited::Visited;

const DAY: u64 = 24 * 60 * 60;
/// How much a visit counts, by how many days ago the last one was at most.
const WORTH: [(u64, u64); 4] = [(1, 100), (7, 70), (31, 50), (91, 30)];
const LEAST_WORTH: u64 = 10;
/// A bookmark counts as much as some visits.
const BOOKMARK_WORTH: u64 = 200;

#[derive(Clone, PartialEq, Debug)]
pub struct Suggestion {
    pub url: Url,
    pub title: String,
    pub is_bookmark: bool,
}

/// How well a page fits. The best one is the largest.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Fit {
    /// Whether its address goes on from what the user has typed.
    starts: bool,
    /// Whether words of the page start with all the ones that the user has typed.
    has_words: bool,
    worth: u64,
    /// The start page of a site is better than what is on it.
    length: Reverse<usize>,
}

/// What people can type to find a page. The address comes first, because they start with that.
pub fn letters(address: &str, title: &str) -> Letters {
    let short = without_scheme(address);
    let url = Url::parse(address).ok();
    let shown = url.map_or_else(|| address.to_owned(), |url| readable(&url));
    let shown = without_scheme(&shown);
    let coded = if short == shown { "" } else { short };
    Letters::new(&format!("{shown} {title} {coded}"))
}

/// The pages that have all of these words in their title or address, best first.
pub fn suggest(
    typed: &str,
    bookmarks: &Bookmarks,
    visited: &Visited,
    now: u64,
    most: usize,
) -> Vec<Suggestion> {
    let typed = without_scheme(typed.trim());
    // A question mark is for words that somebody wants to search the web for.
    if typed.is_empty() || typed.starts_with('?') {
        return Vec::new();
    }
    let words: Vec<_> = typed.split_whitespace().map(Letters::new).collect();
    let typed = Letters::new(typed);
    let fit = |letters: &Letters, worth: u64, address: &str| {
        let mut has_words = true;
        for word in &words {
            has_words &= letters.place_of(word)?;
        }
        Some(Fit {
            starts: letters.starts_with(&typed),
            has_words,
            worth,
            length: Reverse(address.len()),
        })
    };

    let marks = bookmarks.search("");
    let marked: HashSet<&str> = marks.iter().map(|mark| mark.url.as_str()).collect();
    let mut found = Vec::new();
    // If nothing else makes a difference, the latest is the best.
    for known in visited.all().iter().rev() {
        let is_bookmark = marked.contains(known.address.as_str());
        let days = now.saturating_sub(known.last) / DAY;
        let recent = WORTH.iter().find(|(most, _)| days < *most);
        let worth = u64::from(known.visits) * recent.map_or(LEAST_WORTH, |(_, worth)| *worth)
            + if is_bookmark { BOOKMARK_WORTH } else { 0 };
        if let Some(fit) = fit(known.letters(), worth, &known.address) {
            found.push((
                fit,
                known.address.as_str(),
                known.title.as_str(),
                is_bookmark,
            ));
        }
    }
    let known: HashSet<&str> = visited.all().iter().map(|k| k.address.as_str()).collect();
    for mark in marks {
        let address = mark.url.as_str();
        if !known.contains(address)
            && let Some(fit) = fit(&letters(address, &mark.title), BOOKMARK_WORTH, address)
        {
            found.push((fit, address, mark.title.as_str(), true));
        }
    }
    found.sort_by(|(a, ..), (b, ..)| b.cmp(a));
    let found = found
        .into_iter()
        .filter_map(|(_, address, title, is_bookmark)| {
            Some(Suggestion {
                url: Url::parse(address).ok()?,
                title: title.to_owned(),
                is_bookmark,
            })
        });
    found.take(most).collect()
}

/// An address without what people leave out when they type it.
fn without_scheme(address: &str) -> &str {
    let rest = ["https://", "http://", "file://"]
        .iter()
        .find_map(|scheme| address.strip_prefix(scheme))
        .unwrap_or(address);
    rest.strip_prefix("www.").unwrap_or(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1000 * DAY;

    /// Finds pages in a list of days since the last visit, visits, address and title. Bookmarks have no
    /// visits.
    fn found(pages: &[(u64, u32, &str, &str)], typed: &str) -> Vec<String> {
        let (mut marks, mut visited) = (Bookmarks::open(None), Visited::open(None));
        for (days, visits, address, title) in pages {
            let url = Url::parse(address).unwrap();
            for _ in 0..*visits {
                visited.add(&url, title, NOW - days * DAY);
            }
            if *visits == 0 {
                marks.toggle(&url, title).unwrap();
            }
        }
        let found = suggest(typed, &marks, &visited, NOW, 4).into_iter();
        found
            .map(|page| {
                let mark = if page.is_bookmark { "*" } else { "" };
                format!("{mark}{}", without_scheme(page.url.as_str()))
            })
            .collect()
    }

    #[test]
    fn pages_are_found_by_what_people_type() {
        let pages = [
            (1, 1, "https://www.a.test/H%C3%A0", "Đẹp"),
            (2, 1, "http://b.test/rust?x=1", "The Book"),
        ];
        for (typed, expected) in [
            ("a.t", &["a.test/H%C3%A0"][..]),
            ("https://www.a.test/ha", &["a.test/H%C3%A0"]),
            ("a.test/H%C3", &["a.test/H%C3%A0"]),
            ("www.a", &["a.test/H%C3%A0"]),
            (" dep ", &["a.test/H%C3%A0"]),
            ("đep", &["a.test/H%C3%A0"]),
            ("book RUST", &["b.test/rust?x=1"]),
            ("book dep", &[]),
            // Every address starts with this.
            ("http", &[]),
            ("https://", &[]),
            ("", &[]),
            ("?x", &[]),
        ] {
            assert_eq!(found(&pages, typed), expected, "{typed}");
        }
    }

    #[test]
    fn the_best_page_comes_first() {
        // What starts with the text wins, however often the user has been to others.
        let pages = [
            (0, 90, "https://a.test/", "My news"),
            (0, 95, "https://b.test/", "Oldnews"),
            (300, 1, "https://news.test/x", ""),
            (300, 1, "https://news.test/", ""),
        ];
        let expected = ["news.test/", "news.test/x", "a.test/", "b.test/"];
        assert_eq!(found(&pages, "news"), expected);
        // A letter with marks is still a part of the word.
        let pages = [
            (0, 90, "https://a.test/", "Hàm"),
            (0, 1, "https://b.test/", "Mà"),
        ];
        assert_eq!(found(&pages, "m"), ["b.test/", "a.test/"]);
        // Many visits count, but less if they were a long time ago.
        let pages = [
            (0, 1, "https://a.test/1", "x"),
            (0, 3, "https://a.test/2", "x"),
            (200, 25, "https://a.test/3", "x"),
            (5, 3, "https://a.test/4", "x"),
            (40, 4, "https://a.test/5", "x"),
        ];
        let expected = ["a.test/2", "a.test/3", "a.test/4", "a.test/5"];
        assert_eq!(found(&pages, "x"), expected);
    }

    #[test]
    fn bookmarks_are_suggested_once() {
        let pages = [
            (0, 1, "https://a.test/1", "x"),
            (0, 1, "https://a.test/2", "x"),
            (0, 0, "https://a.test/2", "My x"),
            (0, 0, "https://a.test/3#part", "x"),
        ];
        let expected = ["*a.test/2", "*a.test/3#part", "a.test/1"];
        assert_eq!(found(&pages, "x"), expected);
    }
}
