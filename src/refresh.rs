//! Follows pages that send the user on by themselves, or that load themselves again.
//!
//! Many pages that have moved consist of nothing but `<meta http-equiv="refresh">` with the new address,
//! and sites that need scripts often lead everyone else to a simpler version this way.

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::{Instant, Sleep, sleep};
use url::{Position, Url};

use crate::dom::{around, attr, inside, tag};
use crate::page::{Markup, Place, guarded, parse_still, viewport};

/// Pages that want to go on later than this stay. Most of them are news that load themselves again every
/// few minutes, which would only disturb people who read them. They can do that themselves.
const LONGEST: Duration = Duration::from_secs(30);
/// Nobody can read what a page says in this time, so it does not have to be shown.
const SHORTEST: Duration = Duration::from_secs(1);

/// What a page does by itself some time after it has loaded.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Refresh {
    pub wait: Duration,
    /// Where it goes. Nothing means that it loads itself again.
    pub address: Option<String>,
}

impl Refresh {
    /// Reads what a page or a server says, such as `5; url=/new`.
    ///
    /// <https://html.spec.whatwg.org/#shared-declarative-refresh-steps>
    pub fn parse(text: &str) -> Option<Self> {
        let text = after_space(text);
        let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &text[..text.len() - rest.len()];
        if digits.is_empty() && !rest.starts_with('.') {
            return None;
        }
        let is_number = |c: char| c.is_ascii_digit() || c == '.';
        let rest = rest.trim_start_matches(is_number);
        let ends_number = |c: char| matches!(c, ';' | ',') || c.is_ascii_whitespace();
        if !rest.is_empty() && !rest.starts_with(ends_number) {
            return None;
        }
        let rest = after_space(rest);
        let rest = after_space(rest.strip_prefix([';', ',']).unwrap_or(rest));
        let address = after_name(rest).unwrap_or(rest);
        let address = match address.chars().next() {
            Some(quote @ ('"' | '\'')) => address[1..].split(quote).next().unwrap_or_default(),
            _ => address,
        };
        // It only fails for numbers that are too large.
        let seconds = match digits {
            "" => 0,
            digits => digits.parse().unwrap_or(u32::MAX),
        };
        Some(Self {
            wait: Duration::from_secs(seconds.into()),
            address: (!rest.is_empty()).then(|| address.to_owned()),
        })
    }

    /// The same for something in a page, with a full address. Gives nothing if that leads nowhere.
    pub fn read(text: &str, place: Place, is_part: bool) -> Option<Self> {
        let Self { wait, address } = Self::parse(text)?;
        let address = match address {
            Some(address) => Some(place.resolve(&address).ok()?.into()),
            // It would load the page around it instead of itself.
            None if is_part => return None,
            None => None,
        };
        Some(Self { wait, address })
    }
}

fn after_space(text: &str) -> &str {
    text.trim_start_matches(|c: char| c.is_ascii_whitespace())
}

/// What comes after `url=`.
fn after_name(text: &str) -> Option<&str> {
    let (name, rest) = text.split_at_checked(3)?;
    let rest = after_space(rest).strip_prefix('=');
    rest.filter(|_| name.eq_ignore_ascii_case("url"))
        .map(after_space)
}

/// What a page without scripts does by itself, and whether it only does so because they are off. See also
/// [`may_refresh`].
pub fn of_markup(markup: &Markup, page: &Url) -> Option<(Refresh, bool)> {
    // Nothing is laid out here, so the size makes no difference.
    let (cols, rows) = (80, 24);
    let doc = guarded(|| {
        parse_still(
            markup,
            viewport(cols, rows),
            Some(page.to_string()),
            None,
            "",
        )
    })
    .ok()?;
    let place = Place {
        page,
        base: doc.base_url(),
        charset: markup.charset,
    };
    inside(&doc, doc.root_node().id)
        .filter(|node| tag(node) == "meta")
        .filter(|node| {
            let name = attr(node, "http-equiv").unwrap_or_default();
            name.eq_ignore_ascii_case("refresh")
        })
        .find_map(|node| {
            let refresh = Refresh::read(attr(node, "content")?, place, markup.is_part)?;
            let needs_no_scripts = around(&doc, node.id).any(|node| tag(node) == "noscript");
            Some((refresh, needs_no_scripts))
        })
}

/// Whether it is worth looking for this. Few pages have it, and they would all have to be read twice.
pub fn may_refresh(text: &str) -> bool {
    let has = |text: &[u8], word: &str| {
        let mut parts = text.windows(word.len());
        parts.any(|part| part.eq_ignore_ascii_case(word.as_bytes()))
    };
    let tags = text.split('<').filter(|tag| {
        let name = tag.as_bytes().get(..4);
        name.is_some_and(|name| name.eq_ignore_ascii_case(b"meta"))
    });
    let mut tags = tags.map(str::as_bytes);
    tags.any(|tag| has(tag, "http-equiv") && has(tag, "refresh"))
}

/// Where a page goes by itself, unless the user leaves it before.
pub struct Next {
    wait: Duration,
    pub url: Url,
    /// Whether the page only loads itself again.
    pub is_same: bool,
    /// Runs while the user sees the page.
    timer: Option<Pin<Box<Sleep>>>,
}

impl Next {
    /// Gives nothing if the page has to stay.
    pub fn new(refresh: Refresh, place: Place) -> Option<Self> {
        let page = place.page;
        let url = match &refresh.address {
            Some(address) => place.resolve(address).ok()?,
            None => page.clone(),
        };
        let is_same = url[..Position::AfterQuery] == page[..Position::AfterQuery];
        // This only goes to another part of the page.
        let is_part = is_same && refresh.address.is_some() && url.fragment().is_some();
        (refresh.wait <= LONGEST && !is_part).then_some(Self {
            wait: refresh.wait,
            url,
            is_same,
            timer: None,
        })
    }

    /// Whether the user is not meant to see the page at all.
    pub fn is_at_once(&self) -> bool {
        self.wait.is_zero() || (!self.is_same && self.wait <= SHORTEST)
    }

    /// Waits until it is time.
    pub fn poll(&mut self, cx: &mut Context) -> Poll<()> {
        let timer = self.timer.get_or_insert_with(|| Box::pin(sleep(self.wait)));
        timer.as_mut().poll(cx)
    }

    /// Starts to wait again when the user comes back.
    pub fn stop(&mut self) {
        self.timer = None;
    }

    /// How many seconds are left.
    pub fn seconds(&self) -> u64 {
        let left = self.timer.as_ref().map_or(self.wait, |timer| {
            let deadline = timer.deadline();
            deadline.saturating_duration_since(Instant::now())
        });
        left.as_millis().div_ceil(1000) as u64
    }
}

#[cfg(test)]
mod tests;
