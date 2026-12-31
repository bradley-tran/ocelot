//! Finds the videos and sounds of a page. Another program plays them.

use std::collections::HashMap;

use blitz_dom::{BaseDocument, Node, NodeId};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::dom::{attr, inside, tag};
use crate::files;
use crate::paint::Area;

/// Something to play.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Media {
    /// Its element. Nothing if the page only tells others about it.
    #[serde(with = "crate::dom::maybe_id")]
    pub node: Option<NodeId>,
    /// Whether there is nothing to see.
    pub is_sound: bool,
    /// Where it can be seen. Many pages have a player that is hidden until somebody uses it.
    pub area: Option<Area>,
    /// Its address as the page wrote it. Nothing if only the scripts of the page have what is in there.
    pub source: Option<String>,
}

pub fn is_media(node: &Node) -> bool {
    matches!(tag(node), "video" | "audio")
}

/// Everything to play on a page, in page order. Takes where each of them can be seen, which is in several
/// places if a table repeats some of its columns.
pub fn find(doc: &BaseDocument, mut places: HashMap<NodeId, Vec<Area>>) -> Vec<Media> {
    // Long pages have hundreds of thousands of elements, so this only goes through them once.
    let mut announcing = Vec::new();
    let mut all: Vec<_> = inside(doc, doc.root_node().id)
        .filter(|node| {
            if matches!(tag(node), "meta" | "link" | "script") {
                announcing.push(*node);
            }
            is_media(node)
        })
        .flat_map(|node| {
            let areas = places.remove(&node.id).unwrap_or_default();
            let areas: Vec<_> = match areas.is_empty() {
                true => vec![None],
                false => areas.into_iter().map(Some).collect(),
            };
            let source = source(doc, node);
            areas.into_iter().map(move |area| Media {
                node: Some(node.id),
                is_sound: tag(node) == "audio",
                area,
                source: source.clone(),
            })
        })
        .collect();
    if all.iter().all(|media| media.source.is_none())
        && let Some(source) = announcing.into_iter().find_map(announced)
    {
        all.push(Media {
            node: None,
            is_sound: is_sound_file(&source),
            area: None,
            source: Some(source),
        });
    }
    all
}

/// The address of the best version that the page offers.
pub fn source(doc: &BaseDocument, node: &Node) -> Option<String> {
    let usable = |node| {
        let source = attr(node, "src").map(str::trim);
        // Scripts have put these together, and they only work on the page itself.
        source.filter(|source| !source.is_empty() && !source.starts_with("blob:"))
    };
    if attr(node, "src").is_some() {
        return usable(node).map(str::to_owned);
    }
    let mut best: Option<((u32, bool), &str)> = None;
    for version in inside(doc, node.id).filter(|node| tag(node) == "source") {
        let Some(source) = usable(version) else {
            continue;
        };
        // There is no standard for this, but many pages say how high the picture is.
        let height = ["data-height", "height", "size", "data-res", "res", "label"]
            .iter()
            .find_map(|name| leading_number(attr(version, name)?));
        // A list of small parts has several versions, and not every program can deal with it.
        let quality = (height.unwrap_or(0), !is_list(source));
        if best.is_none_or(|(before, _)| quality > before) {
            best = Some((quality, source));
        }
    }
    best.map(|(_, source)| source.to_owned())
}

fn leading_number(text: &str) -> Option<u32> {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_digit());
    text[..end.unwrap_or(text.len())].parse().ok()
}

/// The address of a video that a page tells search engines and other sites about, while its own player
/// only shows up with scripts.
fn announced(node: &Node) -> Option<String> {
    let found = match tag(node) {
        "meta" => {
            const NAMES: [&str; 4] = [
                "og:video:secure_url",
                "og:video:url",
                "og:video",
                "og:audio",
            ];
            let name = attr(node, "property").or(attr(node, "name"));
            let is_content = attr(node, "itemprop") == Some("contentUrl");
            let is_media = is_content || name.is_some_and(|name| NAMES.contains(&name));
            attr(node, "content").filter(|_| is_media)?.to_owned()
        }
        "link" if attr(node, "itemprop") == Some("contentUrl") => attr(node, "href")?.to_owned(),
        "script" if attr(node, "type") == Some("application/ld+json") => {
            return content_url(&node.text_content());
        }
        _ => return None,
    };
    // This can also be a page with a player.
    is_media_file(&found).then_some(found)
}

/// The first file that structured data has as the content of something, such as
/// `"contentUrl": "https:\/\/a.test\/b.mp4"`.
fn content_url(json: &str) -> Option<String> {
    let mut parts = json.split("\"contentUrl\"").skip(1);
    parts.find_map(|part| {
        let part = part.trim_start().strip_prefix(':')?.trim_start();
        let found = json_text(part.strip_prefix('"')?)?;
        is_media_file(&found).then_some(found)
    })
}

/// A text in JSON up to the quotation mark at its end.
fn json_text(json: &str) -> Option<String> {
    let mut text = String::new();
    let mut chars = json.chars();
    loop {
        text.push(match chars.next()? {
            '"' => return Some(text),
            '\\' => match chars.next()? {
                'u' => {
                    let code = chars.as_str().get(..4)?;
                    chars = chars.as_str()[4..].chars();
                    char::from_u32(u32::from_str_radix(code, 16).ok()?)?
                }
                c @ ('"' | '\\' | '/') => c,
                _ => return None,
            },
            c => c,
        });
    }
}

/// Whether a link leads to a video or sound. Wikis have pages about them with names like `File:cat.webm`.
pub fn is_media_link(link: &Url) -> bool {
    // Archives have the whole address of the original in theirs.
    let is_page = link.path().replace("://", "").contains(':');
    is_media_file(link.path()) && !is_page
}

/// Whether an address looks like the one of a video or sound.
pub fn is_media_file(address: &str) -> bool {
    let kind = files::kind_of(path(address));
    kind.starts_with("video/") || kind.starts_with("audio/") || is_list(address)
}

/// Whether an address looks like the one of a sound.
pub fn is_sound_file(address: &str) -> bool {
    files::kind_of(path(address)).starts_with("audio/")
}

/// Whether this is a list of small parts, which servers use for long videos.
fn is_list(address: &str) -> bool {
    let path = path(address).to_ascii_lowercase();
    path.ends_with(".m3u8") || path.ends_with(".mpd")
}

/// An address without what comes after the name of the file.
fn path(address: &str) -> &str {
    let end = address.find(['?', '#']).unwrap_or(address.len());
    &address[..end]
}
