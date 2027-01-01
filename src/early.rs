//! Finds the files that a page needs while the page itself is still arriving. Each of them is asked for right away, and
//! handed over once the page wants it. So there is only one request for it, and the same rules count as always.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::task::JoinHandle;
use url::Url;

use crate::net::{for_layout, lock};
use crate::policy::{Asker, Gate};
use crate::wire::{Answer, Credentials, Fetch, Kind, Purpose, Reuse};

/// How many files of a page are asked for early. Most pages need fewer before they can be shown.
const MOST: usize = 40;
/// A page that has not asked for a file by then does not need it.
const PATIENCE: Duration = Duration::from_secs(20);

/// What was asked for before the page did.
#[derive(Default)]
pub struct Early(Mutex<Vec<Coming>>);

struct Coming {
    page: Url,
    fetch: Fetch,
    since: Instant,
    answer: JoinHandle<Result<Answer, String>>,
}

impl Early {
    /// The answer to a request of a page, if it was asked for before.
    pub async fn take(&self, asker: &Asker, fetch: &Fetch) -> Option<Result<Answer, String>> {
        let coming = {
            let mut all = lock(&self.0);
            let is_wanted = |it: &Coming| {
                let early = &it.fetch;
                let is_same = early.url == fetch.url
                    && early.method == fetch.method
                    && early.headers == fetch.headers
                    && early.kind == fetch.kind
                    && early.purpose == fetch.purpose
                    && early.credentials == fetch.credentials
                    && early.reuse == fetch.reuse;
                // What is in a frame is seen as another page, even if it has the same address.
                is_same && asker.jar.is_none() && is_same_page(&it.page, &asker.page)
            };
            let index = all.iter().position(is_wanted)?;
            all.swap_remove(index)
        };
        coming.answer.await.ok()
    }

    fn add(&self, coming: Coming) {
        let mut all = lock(&self.0);
        all.retain(|it| {
            let is_wanted = it.since.elapsed() < PATIENCE;
            if !is_wanted {
                it.answer.abort();
            }
            is_wanted
        });
        all.push(coming);
    }
}

/// Reads a page while it arrives.
pub struct Scout {
    gate: Arc<Gate>,
    asker: Arc<Asker>,
    runs_scripts: bool,
    base: Url,
    /// What has arrived and may still be the start of something.
    rest: Vec<u8>,
    /// The element whose end comes next, because nothing inside it counts.
    inside: Option<&'static str>,
    asked: Vec<String>,
}

impl Scout {
    pub fn new(gate: Arc<Gate>, asker: Asker, runs_scripts: bool) -> Self {
        Self {
            gate,
            base: asker.page.clone(),
            asker: Arc::new(asker),
            runs_scripts,
            rest: Vec::new(),
            inside: None,
            asked: Vec::new(),
        }
    }

    /// Asks for everything in the next part of the page.
    pub fn read(&mut self, part: &[u8]) {
        if self.asked.len() >= MOST {
            return;
        }
        self.rest.extend_from_slice(part);
        for fetch in self.find() {
            if self.asked.len() >= MOST || self.asked.contains(&fetch.url) {
                continue;
            }
            self.asked.push(fetch.url.clone());
            let (gate, asker, copy) = (self.gate.clone(), self.asker.clone(), copy(&fetch));
            let answer = tokio::spawn(async move { gate.fetch_now(&asker, copy).await });
            self.gate.early.add(Coming {
                page: self.asker.page.clone(),
                fetch,
                since: Instant::now(),
                answer,
            });
        }
    }

    /// The files in what has arrived. Keeps the rest for the next time.
    fn find(&mut self) -> Vec<Fetch> {
        let rest = std::mem::take(&mut self.rest);
        let (mut at, mut found) = (0, Vec::new());
        loop {
            let text = &rest[at..];
            if let Some(name) = self.inside {
                let Some(end) = end_of(text, name) else {
                    // Its end can be cut in two.
                    at = at.max(rest.len().saturating_sub(name.len() + 2));
                    break;
                };
                self.inside = None;
                at += end;
                continue;
            }
            let Some(start) = text.iter().position(|byte| *byte == b'<') else {
                at = rest.len();
                break;
            };
            at += start;
            let text = &rest[at..];
            if text.starts_with(b"<!--") {
                let Some(end) = text[4..].windows(3).position(|it| it == b"-->") else {
                    break;
                };
                at += 4 + end + 3;
                continue;
            }
            // The start of a comment can be cut in two as well.
            let Some((tag, length)) = Tag::read(text) else {
                break;
            };
            at += length;
            found.extend(self.wanted(&tag));
        }
        self.rest = rest[at..].to_vec();
        found
    }

    fn wanted(&mut self, tag: &Tag) -> Option<Fetch> {
        /// Nothing in these belongs to the page itself.
        const CLOSED: [&str; 6] = ["script", "style", "title", "textarea", "template", "svg"];
        self.inside = CLOSED.into_iter().find(|name| *name == tag.name);
        if tag.name == "noscript" && self.runs_scripts {
            self.inside = Some("noscript");
        }
        match tag.name.as_str() {
            "base" => {
                if let Some(base) = tag.get("href").and_then(|href| self.base.join(href).ok()) {
                    self.base = base;
                }
                None
            }
            "link" => {
                let rel = tag.get("rel")?.to_ascii_lowercase();
                let has = |kind: &str| rel.split_ascii_whitespace().any(|word| word == kind);
                let fits = |media: &str| {
                    matches!(
                        media.trim().to_ascii_lowercase().as_str(),
                        "" | "all" | "screen"
                    )
                };
                let is_style = has("stylesheet") && !has("alternate")
                    || has("preload") && tag.get("as") == Some("style");
                let is_script = has("preload") && tag.get("as") == Some("script");
                // Others are for paper, or for windows of another size.
                if !tag.get("media").is_none_or(fits) || tag.get("disabled").is_some() {
                    return None;
                }
                let url = self.address(tag.get("href")?)?;
                let is_open = tag.get("crossorigin").is_none();
                match () {
                    () if is_style && (is_open || has("stylesheet")) => Some(style(url)),
                    () if !self.runs_scripts => None,
                    () if has("modulepreload") => Some(module(url)),
                    () if is_script && is_open => Some(script(url)),
                    () => None,
                }
            }
            "script" if self.runs_scripts => {
                let url = self.address(tag.get("src")?)?;
                match tag.get("type").unwrap_or_default().trim() {
                    "module" => Some(module(url)),
                    "" | "text/javascript" | "application/javascript" => {
                        tag.get("nomodule").is_none().then(|| script(url))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn address(&self, link: &str) -> Option<Url> {
        let link = link.trim().replace("&amp;", "&");
        let url = self.base.join(&link).ok()?;
        // Whatever needs a closer look can wait for the page.
        let is_clear = matches!(url.scheme(), "http" | "https")
            && !(link.contains("&#") || link.contains("&quot;"))
            && link.is_ascii();
        is_clear.then_some(url)
    }
}

/// Whether two addresses only differ in the part of the page.
fn is_same_page(one: &Url, other: &Url) -> bool {
    let place = |url: &Url| url[..url::Position::AfterQuery].to_owned();
    place(one) == place(other)
}

/// What a page asks for when it wants a stylesheet.
fn style(url: Url) -> Fetch {
    for_layout(blitz_dom::net::stylesheet_request(
        blitz_traits::net::Request::get(url),
    ))
}

/// The same for a script.
fn script(url: Url) -> Fetch {
    Fetch {
        id: 0,
        is_watched: false,
        in_parts: false,
        method: "GET".into(),
        url: url.into(),
        headers: Vec::new(),
        body: Vec::new(),
        purpose: Purpose::Part,
        kind: Kind::Script,
        credentials: Credentials::Always,
        reuse: Reuse::Allowed,
    }
}

fn module(url: Url) -> Fetch {
    Fetch {
        purpose: Purpose::Data,
        credentials: Credentials::SameOrigin,
        ..script(url)
    }
}

fn copy(fetch: &Fetch) -> Fetch {
    Fetch {
        method: fetch.method.clone(),
        url: fetch.url.clone(),
        headers: fetch.headers.clone(),
        body: Vec::new(),
        ..*fetch
    }
}

/// Where the text after the end of an element starts.
fn end_of(text: &[u8], name: &str) -> Option<usize> {
    let end = format!("</{name}");
    let is_end = |it: &[u8]| it.eq_ignore_ascii_case(end.as_bytes());
    let start = text.windows(end.len()).position(is_end)?;
    Some(start + end.len())
}

/// The start of an element.
#[derive(Debug, PartialEq)]
struct Tag {
    name: String,
    attributes: Vec<(String, String)>,
}

impl Tag {
    /// The first value counts, as for the page itself.
    fn get(&self, name: &str) -> Option<&str> {
        let mut attributes = self.attributes.iter();
        let found = attributes.find(|(other, _)| other == name);
        found.map(|(_, value)| value.as_str())
    }

    /// Reads what starts with `<`, and tells how long it is. Nothing if its end has not arrived.
    fn read(text: &[u8]) -> Option<(Self, usize)> {
        let word = |from: usize, ends: &[u8]| {
            let length = text[from..]
                .iter()
                .position(|byte| byte.is_ascii_whitespace() || ends.contains(byte))?;
            Some(from + length)
        };
        let gap = |from: usize, more: &[u8]| {
            let length = text[from..]
                .iter()
                .position(|byte| !byte.is_ascii_whitespace() && !more.contains(byte))?;
            Some(from + length)
        };
        let said = |from: usize, to: usize| String::from_utf8_lossy(&text[from..to]).into_owned();
        let mut at = word(1, b"/>")?.max(1);
        let name = said(1, at).to_ascii_lowercase();
        let mut attributes = Vec::new();
        // Of most elements, only the length matters.
        loop {
            at = gap(at, b"/")?;
            if text[at] == b'>' {
                return Some((Self { name, attributes }, at + 1));
            }
            let start = at;
            // A name can start with this, but it never ends there.
            at = word(at + 1, b"=/>")?;
            let attribute = said(start, at).to_ascii_lowercase();
            let next = gap(at, b"")?;
            if text[next] != b'=' {
                attributes.push((attribute, String::new()));
                continue;
            }
            let start = gap(next + 1, b"")?;
            let quote = text[start];
            let value = if matches!(quote, b'"' | b'\'') {
                let end = text[start + 1..].iter().position(|byte| *byte == quote)?;
                at = start + 1 + end + 1;
                said(start + 1, at - 1)
            } else {
                at = word(start, b">")?;
                said(start, at)
            };
            attributes.push((attribute, value));
        }
    }
}

#[cfg(test)]
mod tests;
