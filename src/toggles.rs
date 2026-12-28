//! Check boxes, radio buttons and switches, most of all those that pages draw themselves.
//!
//! Pages often hide the real control and show some boxes in its place, or do without a real control. Those
//! boxes are a few cells large at most, and mostly tell on and off apart with a color or a tiny picture.
//! So the state is written in them as a mark.

use blitz_dom::{BaseDocument, BoundingRect, CopyStyleGetters, Node, NodeId};
use kurbo::{Point, Rect};
use rustc_hash::{FxHashMap, FxHashSet};
use style::properties::ComputedValues;
use style::values::computed::{BorderSideWidth, BorderStyle, Image};
use stylo_dom::ElementState;

use crate::cell_font::char_width;
use crate::dom::{attr, is_picture, shown_around, tag};
use crate::forms::{self, Control, Entered};
use crate::paint::{SMALLEST_ICON, background_color, srgb};

/// The sizes, in pixels, of what can be the box of a toggle. Some have a wide space around them, so that
/// they are easier to touch.
const SMALLEST_BOX: f64 = 8.0;
const LARGEST_BOX: f64 = 64.0;
/// How far inside a toggle its box can be.
const DEEPEST_BOX: usize = 16;

/// The state of something that can be on or off.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Toggle {
    is_radio: bool,
    state: State,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Off,
    On,
    /// Some of the things that it stands for are on.
    Partly,
}

/// What the script of a component says about it for people who cannot see it. Both are empty if it does not.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Said {
    pub role: String,
    pub checked: String,
}

impl Toggle {
    /// The state of an element, if it says that it is a toggle.
    pub fn of(node: &Node, entered: &Entered) -> Option<Self> {
        let said = entered.said(node.id);
        let role = attr(node, "role").or(said.map(|said| &*said.role));
        let role = role.map(str::trim).filter(|role| !role.is_empty());
        let is_radio = role.and_then(|role| match role {
            "radio" | "menuitemradio" => Some(true),
            "checkbox" | "switch" | "menuitemcheckbox" | "option" | "treeitem" => Some(false),
            _ => None,
        });
        if let Some(real) = Self::real(node) {
            // Pages also use them to remember whether a menu is open. Then they say that this is a button.
            return (role.is_none() || is_radio.is_some()).then_some(real);
        }
        let checked = attr(node, "aria-checked").or(said.map(|said| &*said.checked));
        let state = match checked?.trim() {
            "true" => State::On,
            "false" => State::Off,
            "mixed" => State::Partly,
            _ => return None,
        };
        let is_radio = is_radio?;
        Some(Self { is_radio, state })
    }

    /// The state of a real check box or radio button.
    pub fn real(node: &Node) -> Option<Self> {
        let is_radio = match Control::of(node)? {
            Control::Check => false,
            Control::Radio => true,
            _ => return None,
        };
        let element = node.element_data()?;
        let is_unknown = element.element_state.contains(ElementState::INDETERMINATE)
            || attr(node, "aria-checked") == Some("mixed");
        let state = if !is_radio && is_unknown {
            State::Partly
        } else if forms::is_checked(node) {
            State::On
        } else {
            State::Off
        };
        Some(Self { is_radio, state })
    }

    pub fn mark(self) -> &'static str {
        match (self.is_radio, self.state) {
            (false, State::Off) => "□",
            (false, State::On) => "■",
            (false, State::Partly) => "◪",
            (true, State::Off) => "○",
            (true, _) => "●",
        }
    }
}

/// How a page shows a toggle that it draws itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// A real control that is see-through. What can be seen in its place belongs to it.
    Invisible,
    /// One that is cut off or has no size. The page shows something else around it.
    Placeless,
    /// Something that is only a toggle because the page says so.
    Own,
    /// A label. Its control can be anywhere.
    Label,
}

/// An element that can need a mark.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    /// What the user sees of it is in here.
    pub node: NodeId,
    pub kind: Kind,
    pub control: NodeId,
    /// Where the control or label is.
    pub place: Rect,
    /// The part of the page where it can be seen.
    pub clip: Rect,
    /// How many covers had been there before.
    covers: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drawn {
    /// Has a background or a border.
    Box,
    /// A drawing, or a letter from an icon font.
    Icon,
    Photo,
}

/// Something small that can be seen, and that can be the box of a toggle.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub node: NodeId,
    /// As far as it can be seen.
    pub place: Rect,
    pub look: Drawn,
    /// Where all of it starts.
    corner: Point,
    clip: Rect,
    covers: usize,
}

/// What comes up during the drawing of a page.
#[derive(Default)]
pub struct Toggles {
    found: Vec<Found>,
    parts: Vec<Piece>,
    /// What can hide a toggle.
    covers: Vec<(NodeId, Rect)>,
    /// The controls that have a mark, and the columns and rows of the marks.
    pub marked: FxHashSet<NodeId>,
    pub marks: Vec<(usize, usize)>,
}

impl Toggles {
    /// Notes what is drawn. Everything comes up after what is behind it.
    pub fn see(
        &mut self,
        doc: &BaseDocument,
        node: &Node,
        entered: &Entered,
        style: &ComputedValues,
        place: Rect,
        clip: Rect,
    ) {
        if let Some((kind, control)) = kind_of(doc, node, entered) {
            self.found.push(Found {
                node: node.id,
                kind,
                control,
                place,
                clip,
                covers: self.covers.len(),
            });
        }
        let seen = place.intersect(clip);
        let color = background_color(style);
        if !fits_box(seen) {
            if color[3] > 0.5 {
                self.covers.push((node.id, seen));
            }
        } else if let Some(look) = look_of(node, style, color) {
            self.parts.push(Piece {
                node: node.id,
                place: seen,
                look,
                corner: place.origin(),
                clip,
                covers: self.covers.len(),
            });
        }
    }

    /// Notes a control that cannot be seen. `is_there` tells whether it is only see-through.
    pub fn miss(
        &mut self,
        node: &Node,
        entered: &Entered,
        is_there: bool,
        place: Rect,
        clip: Rect,
    ) {
        // Some pages keep a real one only so that forms work. It is not meant for anyone.
        let is_copy = attr(node, "aria-hidden") == Some("true");
        let Some(around) = node.parent.filter(|_| !is_copy) else {
            return;
        };
        if Toggle::of(node, entered).is_none() {
            return;
        }
        self.found.push(Found {
            node: around,
            kind: if is_there && place.width().min(place.height()) >= SMALLEST_ICON {
                Kind::Invisible
            } else {
                Kind::Placeless
            },
            control: node.id,
            place,
            clip,
            covers: self.covers.len(),
        });
    }

    /// Everything that was found, and the parts inside, from the outermost to the innermost ones.
    pub fn take(
        &mut self,
        doc: &BaseDocument,
        entered: &Entered,
    ) -> (Vec<Found>, FxHashMap<NodeId, Vec<Piece>>) {
        let mut found = std::mem::take(&mut self.found);
        // An element around a real control can be a label as well, which may be in a line of text.
        let (mut known, mut holders) = (FxHashMap::default(), FxHashSet::default());
        for Found { node, kind, .. } in &found {
            if matches!(kind, Kind::Own | Kind::Label) {
                known.insert(*node, true);
            } else {
                holders.insert(*node);
            }
        }
        let mut inside: FxHashMap<NodeId, Vec<Piece>> = FxHashMap::default();
        for part in &self.parts {
            let around = doc.get_node(part.node).into_iter();
            let around = around.chain(shown_around(doc, part.node));
            for owner in around.take(DEEPEST_BOX) {
                let is_known = *known.entry(owner.id).or_insert_with(|| {
                    let in_line = find_in_line(doc, entered, owner, part);
                    found.extend(in_line);
                    in_line.is_some()
                });
                if is_known || holders.contains(&owner.id) {
                    inside.entry(owner.id).or_default().push(*part);
                }
            }
        }
        (found, inside)
    }

    /// The parts that are drawn where an invisible control is.
    pub fn parts_at(&self, place: Rect) -> impl Iterator<Item = Piece> {
        let parts = self.parts.iter().filter(move |_| fits_box(place));
        parts
            .filter(move |part| place.contains(part.place.center()))
            .copied()
    }

    /// Whether something else was drawn over a toggle later.
    pub fn is_covered(&self, doc: &BaseDocument, found: &Found, place: Rect) -> bool {
        let is_own = |node| shown_around(doc, node).any(|around| around.id == found.node);
        let mut covers = self.covers[found.covers..].iter();
        covers.any(|(node, cover)| cover.contains(place.center()) && !is_own(*node))
    }
}

/// What an element has to do with a toggle, and the control that this is about.
fn kind_of(doc: &BaseDocument, node: &Node, entered: &Entered) -> Option<(Kind, NodeId)> {
    match Control::of(node) {
        Some(Control::Check | Control::Radio) => None,
        _ if tag(node) == "label" => {
            forms::labelled(doc, node).map(|control| (Kind::Label, control.id))
        }
        _ => Toggle::of(node, entered).map(|_| (Kind::Own, node.id)),
    }
}

/// The same as [`Toggles::see`] for an element in a line of text, which is not drawn as a box. Something in it is.
fn find_in_line(doc: &BaseDocument, entered: &Entered, node: &Node, part: &Piece) -> Option<Found> {
    let (kind, control) = kind_of(doc, node, entered)?;
    let place = doc.inline_fragment_rects(node.id)?;
    let place = place.reduce(BoundingRect::union)?;
    // The drawing can have it somewhere else than the layout.
    let corner = doc.get_client_bounding_rect(part.node)?;
    let shift = part.corner - Point::new(corner.x, corner.y);
    Some(Found {
        node: node.id,
        kind,
        control,
        place: Rect::from_origin_size((place.x, place.y), (place.width, place.height)) + shift,
        clip: part.clip,
        covers: part.covers,
    })
}

/// Whether something has a size that the box of a toggle can have.
pub fn fits_box(place: Rect) -> bool {
    let fits = |size: f64| (SMALLEST_BOX..=LARGEST_BOX).contains(&size);
    fits(place.width()) && fits(place.height())
}

fn look_of(node: &Node, style: &ComputedValues, color: [f32; 4]) -> Option<Drawn> {
    if is_picture(node) {
        let is_drawing = tag(node) == "svg";
        return Some(if is_drawing {
            Drawn::Icon
        } else {
            Drawn::Photo
        });
    }
    let is_image = |image: &Image| !matches!(image, Image::None);
    if style.get_svg().mask_image.0.iter().any(is_image) {
        return Some(Drawn::Icon);
    }
    // A line on only some of the sides is an arrow or a line between other things.
    let border = style.get_border();
    let lines = [
        (&border.border_top_width, border.border_top_style),
        (&border.border_right_width, border.border_right_style),
        (&border.border_bottom_width, border.border_bottom_style),
        (&border.border_left_width, border.border_left_style),
    ];
    let is_line = |(width, kind): (&BorderSideWidth, BorderStyle)| {
        width.0.0 > 0 && !matches!(kind, BorderStyle::None | BorderStyle::Hidden)
    };
    let line = border
        .border_top_color
        .resolve_to_absolute(&style.clone_color());
    let has_border = lines.into_iter().all(is_line) && srgb(&line)[3] > 0.0;
    if color[3] > 0.0
        || has_border
        || !style.get_effects().box_shadow.0.is_empty()
        || style
            .get_background()
            .background_image
            .0
            .iter()
            .any(is_image)
    {
        return Some(Drawn::Box);
    }
    let text = &node.element_data()?.inline_layout_data.as_ref()?.text;
    let mut letters = text.chars().filter(|c| !c.is_whitespace()).peekable();
    let is_icon = letters.peek().is_some() && letters.all(|c| char_width(c) == 0);
    is_icon.then_some(Drawn::Icon)
}
