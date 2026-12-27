/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Parts and states of elements that other browsers have and that never exist here, such as scroll bars.
//!
//! A selector that a browser does not know makes it drop the whole rule, also for the other selectors in
//! the list, and scripts that add the rule get an error. So these are read, and then nothing matches them.

#![deny(missing_docs)]

use crate::FxHashMap;
use crate::derives::*;
use crate::selector_parser::{SelectorImpl, SelectorParser};
use cssparser::{Parser, ToCss, Token, match_ignore_ascii_case, serialize_identifier};
use selectors::parser::{ParseRelative, SelectorList, SelectorParseErrorKind};
use std::sync::{LazyLock, RwLock};
use style_traits::ParseError;

/// Pages choose these names, so there has to be an end to what is kept of them.
const MAX_LENGTH: usize = 256;

/// The names so far. There are few different ones, and they are only looked up to show a selector as text.
#[derive(Default)]
struct Names {
    texts: Vec<&'static str>,
    numbers: FxHashMap<&'static str, u16>,
}

static NAMES: LazyLock<RwLock<Names>> = LazyLock::new(RwLock::default);

/// A pseudo-element that is never there.
#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, MallocSizeOf, PartialEq, Serialize, ToShmem,
)]
pub struct Unshown(u16);

impl Unshown {
    /// Stands for all of them where the name does not matter.
    pub(super) const ANY: Self = Self(0);

    /// `None` if the name is too long, or if there are too many.
    fn new(text: String) -> Option<Self> {
        if text.len() > MAX_LENGTH {
            return None;
        }
        let known = NAMES.read().unwrap().numbers.get(&*text).copied();
        if known.is_some() {
            return known.map(Self);
        }
        let mut names = NAMES.write().unwrap();
        if let Some(number) = names.numbers.get(&*text) {
            return Some(Self(*number));
        }
        let number = u16::try_from(names.texts.len()).ok()?;
        let text: &'static str = Box::leak(text.into_boxed_str());
        names.texts.push(text);
        names.numbers.insert(text, number);
        Some(Self(number))
    }

    /// The one with this name, without arguments. Browsers take every name that starts with `-webkit-`,
    /// see <https://drafts.csswg.org/selectors-4/#compat>.
    pub(super) fn find(name: &str) -> Option<Self> {
        let is_known = match_ignore_ascii_case! { name,
            "checkmark" | "column" | "cue" | "first-line" | "grammar-error" | "picker-icon"
            | "scroll-marker" | "scroll-marker-group" | "search-text" | "spelling-error"
            | "target-text" | "view-transition" => true,
            _ => false,
        };
        let prefix = "-webkit-";
        let has_prefix = name.len() > prefix.len()
            && name.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes());
        if !is_known && !has_prefix {
            return None;
        }
        Self::new(to_ident(&name.to_ascii_lowercase()))
    }

    /// The one with this name and these arguments.
    pub(super) fn parse_functional(
        parser: &SelectorParser,
        name: &str,
        arguments: &mut Parser,
    ) -> Result<Self, ParseError> {
        let argument = match_ignore_ascii_case! { name,
            "cue" => {
                SelectorList::<SelectorImpl>::parse(parser, arguments, ParseRelative::No)?.to_css_string()
            },
            "highlight" => to_ident(arguments.expect_ident()?),
            "picker" => {
                arguments.expect_ident_matching("select")?;
                "select".to_owned()
            },
            "scroll-button" => parse_scroll_button(arguments)?,
            "view-transition-group" | "view-transition-group-children" | "view-transition-image-pair"
            | "view-transition-new" | "view-transition-old" => parse_transition(arguments)?,
            _ => return Err(unknown()),
        };
        Self::new(format!("{}({argument})", name.to_ascii_lowercase())).ok_or_else(unknown)
    }

    /// How stylesheets call it, without the colons.
    pub(super) fn text(self) -> &'static str {
        NAMES.read().unwrap().texts[usize::from(self.0)]
    }

    /// Whether it is within `::view-transition`, where some more pseudo-classes make sense.
    pub(super) fn is_in_tree(self) -> bool {
        self.text().starts_with("view-transition-")
    }
}

fn unknown() -> ParseError {
    ParseError::custom(SelectorParseErrorKind::UnexpectedIdent)
}

fn to_ident(name: &str) -> String {
    let mut text = String::new();
    let _ = serialize_identifier(name, &mut text);
    text
}

fn parse_scroll_button(arguments: &mut Parser) -> Result<String, ParseError> {
    if arguments.try_parse(|input| input.expect_delim('*')).is_ok() {
        return Ok("*".to_owned());
    }
    let side = arguments.expect_ident()?.to_ascii_lowercase();
    match &*side {
        "block-end" | "block-start" | "down" | "inline-end" | "inline-start" | "left" | "next"
        | "prev" | "right" | "up" => Ok(side),
        _ => Err(unknown()),
    }
}

/// Reads the name of a transition, `*` for any, with classes behind it or instead of it.
fn parse_transition(arguments: &mut Parser) -> Result<String, ParseError> {
    arguments.skip_whitespace();
    let mut text = String::new();
    while let Ok(token) = arguments.next_including_whitespace().cloned() {
        match token {
            Token::Delim('*') if text.is_empty() => text.push('*'),
            Token::Ident(name) if text.is_empty() => text = to_ident(&name),
            Token::Delim('.') => match arguments.next_including_whitespace()? {
                Token::Ident(class) => {
                    text.push('.');
                    text.push_str(&to_ident(class));
                },
                _ => return Err(unknown()),
            },
            // There must not be anything else behind it, which is for the caller to find out.
            Token::WhiteSpace(_) if !text.is_empty() => break,
            _ => return Err(unknown()),
        }
    }
    if text.is_empty() {
        return Err(unknown());
    }
    Ok(text)
}

/// Reads the kinds of transitions in `:active-view-transition-type()`.
pub(super) fn parse_transition_types(arguments: &mut Parser) -> Result<String, ParseError> {
    let types = arguments
        .parse_comma_separated(|input| Ok::<_, ParseError>(to_ident(input.expect_ident()?)))?;
    Ok(format!("active-view-transition-type({})", types.join(", ")))
}

/// Finds a state that no element is ever in: those of scroll bars, and those of media that plays within
/// the page, of subtitles, of transitions between pages and of dragging.
pub(super) fn find_state(name: &str) -> Option<&'static str> {
    const STATES: &[&str] = &[
        "-webkit-drag",
        "-webkit-full-screen-ancestor",
        "-webkit-full-screen-document",
        "active-view-transition",
        "buffering",
        "corner-present",
        "current",
        "decrement",
        "double-button",
        "end",
        "future",
        "horizontal",
        "increment",
        "no-button",
        "past",
        "picture-in-picture",
        "playing",
        "seeking",
        "single-button",
        "stalled",
        "start",
        "target-after",
        "target-before",
        "target-current",
        "vertical",
        "volume-locked",
        "window-inactive",
    ];
    STATES
        .iter()
        .copied()
        .find(|state| state.eq_ignore_ascii_case(name))
}
