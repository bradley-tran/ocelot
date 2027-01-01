//! Ocelot: icons that pages have as letters of fonts of their own. Only these fonts are loaded, and only once there is an
//! icon that needs one. Each icon gets a character of its own in the layout, which is one or two cells wide.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex};

use blitz_traits::net::{Bytes, NetHandler};
use parlance::{FontStyle, FontWeight};
use style::properties::ComputedValues;
use style::values::computed::font::SingleFontFamily;
use url::Url;

use super::setup;
use super::{FaceDescriptors, FontFaceOverrides};
use crate::layout::damage::ALL_DAMAGE;
use crate::net::{Resource, ResourceHandler, stamped_request};
use crate::{BaseDocument, NodeId};

/// Stand for icons that are one cell wide.
pub const NARROW_ICONS: Range<u32> = 0x10F000..0x10F800;
/// Stand for icons that are two cells wide.
pub const WIDE_ICONS: Range<u32> = 0x10F800..0x10FFF0;
/// Keeps some room for an icon until its font is there. It is as wide as most icons.
const ROOM: char = '\u{10FFEF}';
/// Takes no space.
const NOTHING: char = '\u{E000}';
/// Icons that are wider than this, in units of their font size, get two cells.
const NARROWEST_WIDE: f32 = 0.75;
/// Fonts larger than this are not for icons.
const LARGEST_FONT: usize = 6 << 20;

/// An icon from a font.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    /// How much room a line has for it. All lengths are in units of the font size.
    pub width: f32,
    /// The left, top, width and height of the area that it is in.
    pub area: [f32; 4],
    /// Its outline, as in the `d` of a `<path>` in an SVG.
    pub outline: String,
}

/// Finds the icon for a letter or a name in a font, if there is one.
#[derive(Clone)]
pub struct ReadIcon(pub Arc<dyn Fn(&str) -> Option<Icon> + Send + Sync>);

impl std::fmt::Debug for ReadIcon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReadIcon")
    }
}

enum State {
    Unasked,
    Asked,
    Ready(ReadIcon),
    Failed,
}

/// A font that a page has somewhere, for texts that ask for it by its name.
struct Face {
    family: String,
    descriptors: FaceDescriptors,
    url: Url,
    state: State,
}

/// The fonts of a page that can have icons, and the icons that it shows.
#[derive(Default)]
pub(crate) struct Icons {
    pub(crate) is_on: bool,
    faces: Vec<Face>,
    used: Mutex<Used>,
}

#[derive(Default)]
struct Used {
    narrow: Vec<Arc<Icon>>,
    wide: Vec<Arc<Icon>>,
    /// The characters for what has been looked up, with the index of the font.
    known: HashMap<(usize, String), Option<char>>,
    /// The fonts to ask for.
    wanted: BTreeSet<usize>,
    /// The texts that can look different once there is another font.
    waiting: HashSet<NodeId>,
}

/// What is there for an icon.
enum Found {
    Icon(char),
    /// Its font can still come.
    Room,
    Nothing,
}

impl Icons {
    /// What to lay out for a text instead, if there are icons in it. `symbol` is what the embedder would show.
    pub(crate) fn replace(
        &self,
        node: NodeId,
        style: Option<&ComputedValues>,
        text: &str,
        symbol: Option<&str>,
    ) -> Option<String> {
        let is_name = symbol.is_some_and(|symbol| symbol.chars().any(is_private));
        if symbol.is_some() && !is_name || !is_name && !text.chars().any(is_private) {
            return None;
        }
        let find = |letter: &str| match style.filter(|_| self.is_on) {
            Some(style) => self.find(node, style, letter),
            None => Found::Nothing,
        };
        if is_name {
            return match find(text.trim()) {
                Found::Icon(c) => Some(c.into()),
                Found::Room => Some(ROOM.into()),
                Found::Nothing => None,
            };
        }
        let show = |c: char| match is_private(c).then(|| find(c.encode_utf8(&mut [0; 4]))) {
            Some(Found::Icon(icon)) => icon,
            Some(Found::Room) => ROOM,
            // Pages can have the characters that stand for icons here.
            Some(Found::Nothing) if is_icon(c) => NOTHING,
            Some(Found::Nothing) | None => c,
        };
        Some(text.chars().map(show).collect())
    }

    fn find(&self, node: NodeId, style: &ComputedValues, letter: &str) -> Found {
        let mut used = self.used.lock().unwrap();
        let font = style.get_font();
        let weight = font.font_weight.value();
        let is_slanted = font.font_style != style::values::computed::font::FontStyle::NORMAL;
        for family in font.font_family.families.iter() {
            let SingleFontFamily::FamilyName(family) = family else {
                continue;
            };
            for index in self.faces_for(&family.name, weight, is_slanted, letter) {
                match &self.faces[index].state {
                    State::Unasked | State::Asked => {
                        used.wanted.insert(index);
                        used.waiting.insert(node);
                        return Found::Room;
                    }
                    State::Ready(read) => {
                        if let Some(c) = used.character(index, letter, read) {
                            return Found::Icon(c);
                        }
                    }
                    State::Failed => {}
                }
            }
        }
        used.waiting.insert(node);
        Found::Nothing
    }

    /// The fonts of a family that fit best, the last ones of the page first.
    fn faces_for(&self, family: &str, weight: f32, is_slanted: bool, letter: &str) -> Vec<usize> {
        let fits = |face: &Face| {
            let ranges = face.descriptors.unicode_range.as_ref();
            face.family.eq_ignore_ascii_case(family)
                && ranges.is_none_or(|ranges| {
                    let has = |c: char| ranges.iter().any(|range| range.contains(&(c as u32)));
                    letter.chars().all(has)
                })
        };
        let rank = |index: &usize| self.faces[*index].distance(weight, is_slanted);
        let all = (0..self.faces.len()).rev();
        let fitting: Vec<_> = all.filter(|index| fits(&self.faces[*index])).collect();
        let best = fitting
            .iter()
            .map(rank)
            .reduce(|a, b| if b < a { b } else { a });
        let is_best = |index: &usize| Some(rank(index)) == best;
        fitting.into_iter().filter(is_best).collect()
    }
}

impl Face {
    /// How far its style and weight are from what a text asks for. The first number is what matters most.
    fn distance(&self, weight: f32, is_slanted: bool) -> (bool, u8, f32) {
        let style = self.descriptors.style.map(|(style, _)| style);
        let is_different = is_slanted != style.is_some_and(|style| style != FontStyle::Normal);
        let normal = (FontWeight::NORMAL, FontWeight::NORMAL);
        let (least, most) = self.descriptors.weight.unwrap_or(normal);
        let (least, most) = (least.value(), most.value());
        let (is_heavier, distance) = match weight {
            _ if weight < least => (true, least - weight),
            _ if weight > most => (false, weight - most),
            _ => return (is_different, 0, 0.0),
        };
        // These rules are from CSS.
        let step = match is_heavier {
            true if weight >= 400.0 && least <= 500.0 => 1,
            _ if is_heavier == (weight > 500.0) => 2,
            _ => 3,
        };
        (is_different, step, distance)
    }
}

impl Used {
    fn character(&mut self, face: usize, letter: &str, read: &ReadIcon) -> Option<char> {
        let key = (face, letter.to_owned());
        if let Some(known) = self.known.get(&key) {
            return *known;
        }
        let character = (read.0)(letter).and_then(|icon| {
            let (icons, characters) = match icon.width > NARROWEST_WIDE {
                true => (&mut self.wide, WIDE_ICONS.start..ROOM as u32),
                false => (&mut self.narrow, NARROW_ICONS),
            };
            let c = characters.clone().nth(icons.len())?;
            icons.push(Arc::new(icon));
            char::from_u32(c)
        });
        self.known.insert(key, character);
        character
    }
}

/// Whether fonts can have any meaning for a character.
fn is_private(c: char) -> bool {
    matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{10FFFF}')
}

/// Whether a character in a layout stands for an icon, or for the room that one will take.
pub fn is_icon(c: char) -> bool {
    NARROW_ICONS.contains(&(c as u32)) || WIDE_ICONS.contains(&(c as u32))
}

/// A font from the styles of a page that nobody has asked for yet.
#[derive(Clone, Debug)]
pub struct NotedFace {
    pub(crate) url: Url,
    pub(crate) overrides: FontFaceOverrides,
}

/// Reads a font with icons.
struct IconFontHandler {
    face: usize,
}

impl NetHandler for ResourceHandler<IconFontHandler> {
    fn error(self: Box<Self>, url: String, _error: String) {
        let face = self.data().face;
        self.respond(url, Ok(Resource::IconFont(face, None)));
    }

    fn bytes(self: Box<Self>, resolved_url: String, bytes: Bytes) {
        let is_small = bytes.len() <= LARGEST_FONT;
        let read = is_small.then(|| setup::read_icons(&bytes)).flatten();
        let face = self.data().face;
        self.respond(resolved_url, Ok(Resource::IconFont(face, read)));
    }
}

impl BaseDocument {
    /// The icon that a character in a text of the layout stands for.
    pub fn icon(&self, c: char) -> Option<Arc<Icon>> {
        let used = self.nodes.icons.used.lock().unwrap();
        let (icons, start) = match c as u32 {
            c if NARROW_ICONS.contains(&c) => (&used.narrow, NARROW_ICONS.start),
            c if WIDE_ICONS.contains(&c) => (&used.wide, WIDE_ICONS.start),
            _ => return None,
        };
        icons.get((c as u32 - start) as usize).cloned()
    }

    /// Notes the fonts in the styles of the page.
    pub(crate) fn note_faces(&mut self, noted: Vec<NotedFace>) {
        let icons = &mut self.nodes.icons;
        if !icons.is_on {
            return;
        }
        let count = icons.faces.len();
        for NotedFace { url, overrides } in noted {
            let family = overrides.family_name.unwrap_or_default();
            let descriptors = overrides.descriptors;
            let is_same = |face: &Face| {
                face.url == url && face.family == family && face.descriptors == descriptors
            };
            if !icons.faces.iter().any(is_same) {
                icons.faces.push(Face {
                    family,
                    descriptors,
                    url,
                    state: State::Unasked,
                });
            }
        }
        if icons.faces.len() > count {
            self.lay_out_icons_again();
        }
    }

    /// Asks for the fonts that the texts need which have just been laid out.
    pub(crate) fn fetch_icon_fonts(&mut self) {
        let wanted = std::mem::take(&mut self.nodes.icons.used.get_mut().unwrap().wanted);
        for index in wanted {
            let face = &mut self.nodes.icons.faces[index];
            if !matches!(face.state, State::Unasked) {
                continue;
            }
            face.state = State::Asked;
            let url = face.url.clone();
            let mut request = stamped_request(url.clone(), self.abort_signal.as_ref());
            request
                .headers
                .insert("accept", "font/*,*/*;q=0.1".parse().unwrap());
            let handler = ResourceHandler::boxed(
                self.tx.clone(),
                self.id(),
                None,
                url,
                self.shell_provider.clone(),
                IconFontHandler { face: index },
            );
            self.net_provider.fetch(self.id(), request, handler);
        }
    }

    pub(crate) fn icon_font_arrived(&mut self, face: usize, read: Option<ReadIcon>) {
        if let Some(face) = self.nodes.icons.faces.get_mut(face) {
            face.state = read.map_or(State::Failed, State::Ready);
            self.lay_out_icons_again();
        }
    }

    /// Lays out the texts again that had to do without their icons.
    fn lay_out_icons_again(&mut self) {
        let waiting = std::mem::take(&mut self.nodes.icons.used.get_mut().unwrap().waiting);
        for id in waiting {
            // It can be gone by now.
            let Some(mut node) = self.nodes.get(id) else {
                continue;
            };
            while !node.flags.is_inline_root() {
                let around = node.layout_parent.get().or(node.parent);
                let Some(parent) = around.and_then(|id| self.nodes.get(id)) else {
                    break;
                };
                node = parent;
            }
            // One for a part of a text, or for an element from `content`, can be made anew with the one around it.
            let around = node.layout_parent.get().filter(|_| node.is_anonymous());
            for id in [Some(node.id), around].into_iter().flatten() {
                if let Some(node) = self.nodes.get_mut(id) {
                    node.insert_damage(ALL_DAMAGE);
                    node.mark_ancestors_dirty();
                }
            }
        }
    }
}
