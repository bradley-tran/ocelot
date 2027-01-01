//! Finds the videos and sounds of a page. Another program plays them.

use std::collections::HashMap;

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId};
use serde::{Deserialize, Serialize};
use style::computed_values::object_fit::T as ObjectFit;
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
    /// All of its versions with their heights, if there are several and the page tells how high they are. The lowest
    /// one comes first.
    pub versions: Vec<(u32, String)>,
    /// Whether it is a video that makes no sound, so that it can play without anybody asking for that.
    pub is_clip: bool,
    /// Whether it starts again each time that it is over.
    pub loops: bool,
    /// Whether it fills its place, even if that cuts off something at the sides.
    pub fills: bool,
    /// Whether the page does not show it at the moment. Many do that until the mouse is there.
    pub is_hidden: bool,
}

impl Media {
    /// Where one can see it.
    pub fn seen(&self) -> Option<&Area> {
        self.area.as_ref().filter(|_| !self.is_hidden)
    }
}

/// Where the videos and sounds of a page are, and what one cannot find there.
#[derive(Default)]
pub struct Places {
    pub areas: HashMap<NodeId, Vec<Area>>,
    /// Those that the page does not show.
    pub hidden: HashMap<NodeId, Area>,
}

impl Places {
    /// Leaves out what is beyond the edges of a page with this many columns and rows.
    pub fn cut(&mut self, cols: usize, rows: usize) {
        let cut = |area: &mut Area| {
            for (range, end) in [(&mut area.cols, cols), (&mut area.rows, rows)] {
                *range = range.start.min(end)..range.end.min(end);
            }
            !area.cols.is_empty() && !area.rows.is_empty()
        };
        for areas in self.areas.values_mut() {
            areas.retain_mut(cut);
        }
        self.hidden.retain(|_, area| cut(area));
    }
}

pub fn is_media(node: &Node) -> bool {
    matches!(tag(node), "video" | "audio")
}

/// Everything to play on a page, in page order. Takes where each of them can be seen, which is in several
/// places if a table repeats some of its columns, and which ones scripts have made silent or not.
pub fn find(
    doc: &BaseDocument,
    mut places: Places,
    silenced: impl Fn(NodeId) -> Option<bool>,
) -> Vec<Media> {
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
            let areas = places.areas.remove(&node.id).unwrap_or_default();
            let hidden = places.hidden.remove(&node.id);
            let is_hidden = areas.is_empty() && hidden.is_some();
            let areas: Vec<_> = match areas.is_empty() {
                true => vec![hidden],
                false => areas.into_iter().map(Some).collect(),
            };
            let media = Media {
                node: Some(node.id),
                is_sound: tag(node) == "audio",
                area: None,
                source: source(doc, node),
                versions: versions(doc, node),
                is_clip: is_clip(node, &silenced),
                loops: attr(node, "loop").is_some(),
                fills: node
                    .primary_styles()
                    .is_some_and(|styles| styles.clone_object_fit() == ObjectFit::Cover),
                is_hidden,
            };
            areas.into_iter().map(move |area| Media {
                area,
                ..media.clone()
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
            versions: Vec::new(),
            is_clip: false,
            loops: false,
            fills: false,
            is_hidden: false,
        });
    }
    all
}

/// Whether a video makes no sound. Scripts can say that without changing the page.
pub fn is_clip(node: &Node, silenced: impl Fn(NodeId) -> Option<bool>) -> bool {
    tag(node) == "video" && silenced(node.id).unwrap_or_else(|| attr(node, "muted").is_some())
}

/// The address of the best version that the page offers.
pub fn source(doc: &BaseDocument, node: &Node) -> Option<String> {
    if attr(node, "src").is_some() {
        return usable(node).map(str::to_owned);
    }
    let mut best: Option<((u32, bool), &str)> = None;
    for (height, source) in offered(doc, node) {
        // A list of small parts has several versions, and not every program can deal with it.
        let quality = (height.unwrap_or(0), !is_list(source));
        if best.is_none_or(|(before, _)| quality > before) {
            best = Some((quality, source));
        }
    }
    best.map(|(_, source)| source.to_owned())
}

/// All versions that the page offers, with their heights.
fn versions(doc: &BaseDocument, node: &Node) -> Vec<(u32, String)> {
    /// More than this is no choice any more.
    const MOST: usize = 20;
    if attr(node, "src").is_some() {
        return Vec::new();
    }
    let mut versions: Vec<(u32, String)> = Vec::new();
    for (height, source) in offered(doc, node).take(MOST) {
        // Of the same height, the page wants the first one.
        if let Some(height) = height
            && versions.iter().all(|(other, _)| *other != height)
        {
            versions.push((height, source.to_owned()));
        }
    }
    versions.sort_by_key(|(height, _)| *height);
    if versions.len() < 2 {
        versions.clear();
    }
    versions
}

/// The addresses in a player, each with its height if that is known.
fn offered<'a>(doc: &'a BaseDocument, node: &Node) -> impl Iterator<Item = (Option<u32>, &'a str)> {
    let sources = inside(doc, node.id).filter(|node| tag(node) == "source");
    sources.filter_map(|version| {
        let source = usable(version)?;
        // There is no standard for this, but many pages say how high the picture is.
        let height = ["data-height", "height", "size", "data-res", "res", "label"]
            .iter()
            .find_map(|name| leading_number(attr(version, name)?));
        Some((height.or_else(|| height_in(source)), source))
    })
}

fn usable(node: &Node) -> Option<&str> {
    let source = attr(node, "src").map(str::trim);
    // Scripts have put these together, and they only work on the page itself.
    source.filter(|source| !source.is_empty() && !source.starts_with("blob:"))
}

/// How high a video is by the name of its file, such as `cat-720p.mp4`, `cat_1280_720_30fps.mp4` or `cat-360.mp4`.
fn height_in(address: &str) -> Option<u32> {
    /// Other numbers mostly mean something else.
    const USUAL: [u32; 13] = [
        240, 270, 320, 360, 432, 480, 540, 576, 640, 720, 1080, 1440, 2160,
    ];
    let name = path(address).rsplit('/').next()?.to_ascii_lowercase();
    let mut numbers = Vec::new();
    let mut rest = name.as_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let before = rest[..start].chars().next_back();
        rest = &rest[start..];
        let end = rest.find(|c: char| !c.is_ascii_digit());
        let (number, after) = rest.split_at(end.unwrap_or(rest.len()));
        let next = after.chars().next();
        let has_letter = before.is_some_and(char::is_alphabetic) && before != Some('x');
        if let Some(number) = number.parse().ok().filter(|_| !has_letter) {
            numbers.push((number, before, next));
        }
        rest = after;
    }
    let is_side = |number: u32| (100..=8192).contains(&number);
    // The width and the height.
    let pair = numbers.windows(2).find_map(|pair| {
        let [(width, _, between), (height, before, _)] = pair else {
            return None;
        };
        let is_pair = matches!(between, Some('x' | '_' | '-')) && between == before;
        let is_likely = USUAL.contains(width) || USUAL.contains(height);
        (is_pair && is_likely && is_side(*width) && is_side(*height)).then_some(*height)
    });
    let marked = || {
        let mut marked = numbers.iter().rev();
        marked.find_map(|(number, _, next)| {
            (*next == Some('p') && is_side(*number)).then_some(*number)
        })
    };
    let last = || {
        let (number, before, next) = numbers.last()?;
        let is_apart = matches!(before, Some('-' | '_' | '.')) && *next == Some('.');
        (is_apart && USUAL.contains(number)).then_some(*number)
    };
    pair.or_else(marked).or_else(last)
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
