//! What the names that pages give to their elements say about them.

use blitz_dom::Node;

use crate::dom::{attr, tag};

/// What a word in a name stands for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Word {
    /// Something that is not part of an article.
    Extra,
    /// The same, but only for things with little text. These words are also used for other things.
    Tool,
    /// What readers have said about it.
    Reply,
    /// Who has written something, and when.
    Byline,
    Note,
}

const EXTRAS: &[&str] = &[
    "ad",
    "ads",
    "advert",
    "advertisement",
    "banner",
    "consent",
    "cookie",
    "cookies",
    "footer",
    "gdpr",
    "modal",
    "navbox",
    "newsletter",
    "noprint",
    "outbrain",
    "overlay",
    "popup",
    "promo",
    "promoted",
    "promotion",
    "recommended",
    "recommendations",
    "related",
    "sidebar",
    "signup",
    "sponsor",
    "sponsored",
    "subscribe",
    "taboola",
];
const TOOLS: &[&str] = &[
    "breadcrumb",
    "breadcrumbs",
    "editsection",
    "menu",
    "nav",
    "navbar",
    "navigation",
    "pager",
    "pagination",
    "share",
    "sharing",
    "skip",
    "social",
    "tags",
    "toc",
    "toolbar",
];
const REPLIES: &[&str] = &[
    "comment",
    "commentlist",
    "comments",
    "disqus",
    "replies",
    "usernotes",
];
const BYLINES: &[&str] = &[
    "author",
    "authors",
    "byline",
    "date",
    "published",
    "timestamp",
];
const NOTES: &[&str] = &["note", "tip", "warning"];

/// Where a word is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Source {
    /// Pages also make an `id` from the heading of a section, which can be about anything.
    Id,
    /// The kind of an element.
    Class,
}

/// Looks for a word in the names of an element.
pub fn find(node: &Node, word: Word) -> Option<Source> {
    let list = match word {
        Word::Extra => EXTRAS,
        Word::Tool => TOOLS,
        Word::Reply => REPLIES,
        Word::Byline => BYLINES,
        Word::Note => NOTES,
    };
    let is_in = |name: &str| words(name).iter().any(|word| list.contains(&word.as_str()));
    // Elements that pages have made up have a name that says what they are.
    let own = Some(tag(node)).filter(|tag| tag.contains('-'));
    if [attr(node, "class"), own].into_iter().flatten().any(is_in) {
        return Some(Source::Class);
    }
    attr(node, "id").is_some_and(is_in).then_some(Source::Id)
}

/// The words that a name consists of, such as `side` and `bar` for `side-bar` and `sideBar`.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut was_small = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && was_small) {
            words.push(String::new());
        }
        was_small = c.is_lowercase();
        if c.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(c.to_lowercase());
        }
    }
    words
}
