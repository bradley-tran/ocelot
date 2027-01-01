//! Boxes that stay at one place of the window while the page scrolls, such as dialogs, menus and messages.
//!
//! In a terminal, the whole page is one long drawing. What a page starts with, such as its header, is on
//! the first screen of that. A box that opens because of something that the user does would open there as
//! well, out of sight. It is drawn where the user is instead, and stays there until it closes, so that
//! all of a long one can be read. Whoever has scrolled through that gets back to where it was then.
//!
//! Scripts do not notice any of this. For them, such a box is at its place in the window.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::{Duration, Instant};

use blitz_dom::{BaseDocument, Node, NodeId};
use kurbo::Rect;
use style::computed_values::position::T as Position;

use crate::cell_font::CELL_H;
use crate::dom::shown_around;
use crate::filters::opacity_of;
use crate::paint::{self, Moves, SMALLEST_ICON, Sight, Start, cell_row};
use crate::unfold::{Unfolded, is_in_flow, place, place_in};

/// A box that opens later than this has nothing to do with what the user has done last.
const PATIENCE: Duration = Duration::from_secs(15);

/// Which boxes are not drawn at their place in the window. That is on the first screen of the drawing.
#[derive(Clone, Default)]
pub struct Lifts {
    /// How far below that the others are, in pixels.
    places: HashMap<NodeId, f64>,
    /// Those that wait below the window until they are needed. They are not drawn at all.
    waiting: HashSet<NodeId>,
}

#[derive(Default)]
pub struct Overlays {
    /// Those that can be seen.
    open: HashMap<NodeId, Open>,
    here: Option<Here>,
    /// Where the user was before they scrolled through a box that has closed now.
    back: Option<Spot>,
    /// Those that show nothing at the moment.
    hidden: HashSet<NodeId>,
    /// Where everything starts in the last drawing.
    rows: Vec<Start>,
}

struct Open {
    /// What it is measured from in the drawing, unless it is on the first screen.
    spot: Option<Spot>,
    /// Where it is in the window.
    place: Rect,
    /// Whether it has left the window together with something on the page that it belongs to.
    is_away: bool,
    /// What was at the top of the screen when it got there.
    top: f64,
    /// Where it starts and ends in the drawing.
    drawn: (f64, f64),
}

/// Where the user was when they did something last.
struct Here {
    /// The top of the screen.
    spot: Spot,
    /// How much further down the window was for what they have used. Areas that scroll are open in the
    /// drawing, so that this is not always the top of the screen.
    shift: f64,
    at: Instant,
}

/// A place in the drawing. It moves with what is there when something above gets longer or shorter.
#[derive(Clone)]
struct Spot {
    /// In pixels.
    top: f64,
    /// Something that starts there or above, and how far above that is.
    mark: Option<(NodeId, f64)>,
}

/// A box and what it shows in the window.
struct Found {
    id: NodeId,
    place: Rect,
    /// Whether it shows something in the window.
    is_seen: bool,
    /// Whether it would if the window was tall enough.
    is_there: bool,
    /// How far down it would show something then.
    end: f64,
    /// Where the first thing in it is that can be read or used.
    first: Option<f64>,
}

impl Overlays {
    /// Notes that the user does something, with this at the top of the screen. If it is with an element,
    /// that comes with its place in the window.
    pub fn touch(&mut self, doc: &BaseDocument, top: f64, used: Option<(NodeId, f64)>) {
        let start = used.and_then(|(id, place)| Some(self.start(id)? - place));
        // Rows are whole, and this may be right between two.
        let start = start.map(|start| (start / CELL_H - 0.5).ceil() * CELL_H);
        self.here = Some(Here {
            spot: Spot::new(doc, &self.rows, top),
            shift: start.map_or(0.0, |start| start - top),
            at: Instant::now(),
        });
    }

    /// Notes that the user has gone to another place. What opens now may only do so because of that.
    pub fn leave(&mut self, top: f64) {
        self.here.take_if(|here| here.spot.top != top);
    }

    /// Notes that the drawing shows only the article, which has none of these boxes. What opens in the
    /// meantime has no place in the drawing of the whole page.
    pub fn forget(&mut self) {
        self.here = None;
    }

    /// Notes that the page has moved the user to another place.
    pub fn follow(&mut self, doc: &BaseDocument, top: f64) {
        let spot = Spot::new(doc, &self.rows, top);
        if let Some(here) = &mut self.here {
            (here.spot, here.shift) = (spot, 0.0);
        }
    }

    /// Finds the boxes that can be seen now. Takes what is at the top of the screen, and how far a script
    /// has just moved that. Those that are not on the first screen are where they were until
    /// [`Overlays::put`].
    pub fn find(&mut self, doc: &BaseDocument, top: f64, moved: Option<f64>) -> Lifts {
        let mut last = std::mem::take(&mut self.open);
        let is_open = |found: &Found| {
            let last = last.get(&found.id);
            let is_away = |open: &Open| open.is_away || open.carried(found, top).is_some();
            found.is_seen || found.is_there && last.is_some_and(is_away)
        };
        let (seen, hidden): (Vec<_>, Vec<_>) = find_all(doc).partition(is_open);
        let mut new = Vec::new();
        for found in seen {
            let Some(mut open) = last.remove(&found.id) else {
                new.push(found);
                continue;
            };
            let (carried, has_moved) = (open.carried(&found, top), open.place.y0 != found.place.y0);
            if let Some(spot) = &mut open.spot {
                // What has opened on the first screen can be a header, which would cover things elsewhere.
                let moved = moved.filter(|_| spot.top > 0.0 || has_moved);
                spot.shift(moved.or(carried).unwrap_or(0.0));
            }
            if has_moved || moved.is_some() {
                open.top = top + moved.unwrap_or(0.0);
            }
            open.place = found.place;
            open.is_away = !found.is_seen;
            self.open.insert(found.id, open);
        }
        let window = f64::from(doc.viewport().window_size.1);
        self.here.take_if(|here| here.at.elapsed() >= PATIENCE);
        if let Some(here) = &mut self.here {
            here.spot.shift(moved.unwrap_or(0.0));
            let first = new.iter().filter_map(|found| found.first);
            let first = first.reduce(f64::min);
            if moved.is_some()
                || first.is_some_and(|first| !(0.0..window).contains(&(first + here.shift)))
            {
                here.shift = 0.0;
            }
        }
        let mut has_new = false;
        for found in new {
            // Scripts often make something again instead of changing it.
            let is_again = |gone: &Open| gone.spot.is_none() && gone.place == found.place;
            let here = self.here.as_ref();
            let here = here.filter(|_| !last.values().any(is_again));
            let spot = here.map(|here| {
                let start = here.spot.top;
                let lift = self.lift_in_flow(&found, start);
                let mut spot = here.spot.clone();
                spot.shift(lift.map_or(here.shift, |lift| lift - start));
                spot
            });
            has_new |= spot.is_some();
            let open = Open {
                spot,
                place: found.place,
                is_away: false,
                top,
                drawn: (0.0, 0.0),
            };
            self.open.insert(found.id, open);
        }
        let waiting = hidden.iter().filter(|found| found.is_there);
        let waiting = waiting.map(|found| found.id).collect();
        self.hidden = hidden.into_iter().map(|found| found.id).collect();
        // Long ones have to be scrolled through.
        let was_in = |gone: &Open| {
            let (start, end) = gone.drawn;
            start < top && top < end && end - start > window
        };
        let left = last.into_values().filter(was_in);
        let left = left.filter_map(|gone| gone.spot);
        let left = left.min_by(|one, other| one.top.total_cmp(&other.top));
        self.back = left.filter(|_| !has_new);
        let places = self.open.iter();
        let places = places.filter_map(|(id, open)| Some((*id, open.spot.as_ref()?.top)));
        Lifts {
            places: places.collect(),
            waiting,
        }
    }

    /// How far below its place in the window a box has to be to stay where it was in the drawing. Pages can
    /// take something that is on screen out of the text, often all of it to keep it from scrolling.
    fn lift_in_flow(&self, found: &Found, top: f64) -> Option<f64> {
        let start = self.start(found.id)?;
        let was_box = self.hidden.contains(&found.id);
        let is_there = !was_box && start <= top && start + found.place.height() > top;
        is_there.then_some(start - found.place.y0)
    }

    /// Puts the boxes in their place, now that the page looks as it is drawn. Gives what the user gets back
    /// to, if they were in a box that has closed.
    pub fn put(&mut self, doc: &BaseDocument, unfolded: &mut Unfolded) -> Option<f64> {
        let back = self.back.take();
        let back = back.map(|spot| spot.now(doc));
        if let Some(here) = &mut self.here {
            here.spot.top = here.spot.now(doc);
        }
        if !unfolded.lifts.has_places() {
            return back;
        }
        unfolded.own_height = Some(paint::height(doc));
        let lifts = &mut unfolded.lifts;
        for (id, open) in &mut self.open {
            let Some((spot, node)) = open.spot.as_mut().zip(doc.get_node(*id)) else {
                continue;
            };
            spot.top = spot.now(doc);
            lifts.places.insert(*id, spot.top);
            let place = place(doc, node);
            open.drawn = (place.y0 + spot.top, place.y1 + spot.top);
        }
        for area in &mut unfolded.areas {
            area.now += lift_of(doc, lifts, area.id);
        }
        back
    }

    /// Where everything starts in the last drawing.
    pub fn rows(&self) -> &[Start] {
        &self.rows
    }

    /// Moves that to where it is in a drawing of another length.
    pub fn move_all(&mut self, moves: &Moves) {
        for start in &mut self.rows {
            start.row = moves.place(start.row);
        }
    }

    /// Remembers what a drawing looks like. If that has only some of the rows of the page, they come with it.
    pub fn remember<'a>(
        &mut self,
        doc: &BaseDocument,
        rows: impl Iterator<Item = &'a Start>,
        part: Option<&[Range<usize>]>,
    ) {
        let old = std::mem::take(&mut self.rows);
        self.rows = match part {
            Some(part) => paint::join_rows(old, rows.copied().collect(), part),
            None => rows.copied().collect(),
        };
        let open = self.open.values_mut();
        let open = open.filter_map(|open| open.spot.as_mut());
        for spot in open.chain(self.here.as_mut().map(|here| &mut here.spot)) {
            *spot = Spot::new(doc, &self.rows, spot.top);
        }
    }

    /// Where an element starts in the last drawing, in pixels.
    fn start(&self, id: NodeId) -> Option<f64> {
        let start = self.rows.iter().find(|start| start.node == id)?;
        Some(start.row as f64 * CELL_H)
    }
}

impl Open {
    /// How far it has gone up in the window, if that is because the user has scrolled down. Menus do this
    /// together with what they belong to. In the drawing, they stay where they are then.
    fn carried(&self, found: &Found, top: f64) -> Option<f64> {
        let (up, scrolled) = (self.place.y0 - found.place.y0, top - self.top);
        (up * scrolled > 0.0 && up.abs() < scrolled.abs() + CELL_H).then_some(up)
    }
}

impl Spot {
    /// Takes where everything starts in the last drawing.
    fn new(doc: &BaseDocument, rows: &[Start], top: f64) -> Self {
        let above = |start: &Start| top - start.row as f64 * CELL_H;
        let mut marks: Vec<_> = rows.iter().filter(|start| above(start) >= 0.0).collect();
        marks.sort_by_key(|start| start.row);
        let mark = marks
            .into_iter()
            .rev()
            .find(|start| is_mark(doc, start.node));
        Self {
            top,
            mark: mark.map(|start| (start.node, above(start))),
        }
    }

    fn shift(&mut self, by: f64) {
        self.top += by;
        if let Some((_, above)) = &mut self.mark {
            *above += by;
        }
    }

    /// Where it is now.
    fn now(&self, doc: &BaseDocument) -> f64 {
        let mark = self.mark.filter(|(id, _)| is_mark(doc, *id));
        let mark = mark.and_then(|(id, above)| {
            let row = cell_row(place(doc, doc.get_node(id)?).y0);
            Some(row as f64 * CELL_H + above)
        });
        mark.unwrap_or(self.top).max(0.0)
    }
}

/// Whether the place of an element says where on the page something is. What has a place of its own can go
/// anywhere, and what is cut off is not where it seems to be.
fn is_mark(doc: &BaseDocument, id: NodeId) -> bool {
    let Some((node, root)) = doc.get_node(id).zip(doc.try_root_element()) else {
        return false;
    };
    let size = node.unrounded_layout().size;
    let own = Rect::new(0.0, 0.0, size.width.into(), size.height.into());
    let starts_there =
        |part: Rect| part.y0 <= part.y1 && (part.y0 - place(doc, node).y0).abs() < 1.0;
    size.height > 0.0
        && is_in_flow(doc, node, &[])
        && place_in(doc, node, own, root).is_some_and(starts_there)
}

/// Whether something is in a box that is further down than in the window.
pub fn is_lifted(doc: &BaseDocument, lifts: &Lifts, id: NodeId) -> bool {
    lifts.has_places() && boxes_around(doc, id).any(|node| lifts.of(node.id).is_some())
}

/// How far below its place in the window something is drawn, in pixels.
fn lift_of(doc: &BaseDocument, lifts: &Lifts, id: NodeId) -> f64 {
    let lift = boxes_around(doc, id).find_map(|node| lifts.of(node.id));
    lift.unwrap_or(0.0)
}

impl Lifts {
    /// Knows only which boxes wait below the window, as the page is now. Also gives how far down the others
    /// reach that show something in the window.
    pub fn waiting(doc: &BaseDocument) -> (Self, f64) {
        let (seen, others): (Vec<_>, Vec<_>) = find_all(doc).partition(|found| found.is_seen);
        let waiting = others.iter().filter(|found| found.is_there);
        let lifts = Self {
            places: HashMap::new(),
            waiting: waiting.map(|found| found.id).collect(),
        };
        (
            lifts,
            seen.iter().fold(0.0, |end, found| found.end.max(end)),
        )
    }

    /// Whether some boxes are further down than in the window.
    pub fn has_places(&self) -> bool {
        !self.places.is_empty()
    }

    /// The boxes that are.
    pub fn ids(&self) -> impl Iterator<Item = NodeId> {
        self.places.keys().copied()
    }

    /// How far below its place in the window a box is drawn, if it is not on the first screen.
    pub fn of(&self, id: NodeId) -> Option<f64> {
        self.places.get(&id).copied()
    }

    /// Whether a box is not drawn because nobody can see it yet.
    pub fn hides(&self, id: NodeId) -> bool {
        self.waiting.contains(&id)
    }
}

/// The boxes at a place of the window that are drawn there, on the first screen.
pub fn first_screen<'a>(doc: &'a BaseDocument, lifts: &Lifts) -> impl Iterator<Item = &'a Node> {
    let seen = find_all(doc).filter(|found| found.is_seen);
    let seen = seen.filter(|found| lifts.of(found.id).is_none() && !lifts.hides(found.id));
    seen.filter_map(|found| doc.get_node(found.id))
}

/// The boxes that something is placed in, starting with its own.
fn boxes_around(doc: &BaseDocument, id: NodeId) -> impl Iterator<Item = &Node> {
    std::iter::successors(doc.get_node(id), |node| {
        node.containing_block().and_then(|id| doc.get_node(id))
    })
}

/// The boxes at a place of the window. Pages keep many empty ones ready, or some that are next to the window
/// until they are needed.
fn find_all(doc: &BaseDocument) -> impl Iterator<Item = Found> {
    let boxes = doc.try_root_element().map(|root| {
        let boxes = root.hoisted_children.borrow();
        boxes.iter().copied().collect::<Vec<_>>()
    });
    let boxes = boxes.unwrap_or_default().into_iter();
    let boxes = boxes.filter_map(|id| doc.get_node(id));
    let boxes = boxes.filter(|node| node.position() == Position::Fixed);
    boxes.map(|node| Found::new(doc, node))
}

impl Found {
    fn new(doc: &BaseDocument, node: &Node) -> Self {
        let (width, height) = doc.viewport().window_size;
        let window = Rect::new(0.0, 0.0, width.into(), height.into());
        let mut found = Self {
            id: node.id,
            place: place(doc, node),
            is_seen: false,
            is_there: false,
            end: 0.0,
            first: None,
        };
        let mut around = shown_around(doc, node.id).filter_map(Node::primary_styles);
        if around.any(|style| opacity_of(&style) == 0.0) {
            return found;
        }
        paint::look_in(doc, node, &mut |node, sight| {
            let (part, is_thing) = match sight {
                Sight::Box { place, clip, .. } => (place.intersect(clip), false),
                Sight::Thing(part) => (part, true),
            };
            let is_visible = |part: Rect| {
                part.width() >= SMALLEST_ICON
                    && part.height() >= SMALLEST_ICON
                    && (is_thing || paint::has_color(node))
            };
            if is_visible(part) {
                found.is_there = true;
                found.end = found.end.max(part.y1);
            }
            let part = part.intersect(window);
            if !is_visible(part) {
                return;
            }
            found.is_seen = true;
            if is_thing {
                let first = found.first.map_or(part.y0, |first| first.min(part.y0));
                found.first = Some(first);
            }
        });
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{lay_out, parse_still, viewport};

    #[test]
    fn boxes_that_open_much_later_are_on_the_first_screen() {
        let html = "<style>p { height: 900px } div { position: fixed; top: 0 }</style><p>text</p><div>box</div>";
        let mut doc = parse_still(&html.to_owned().into(), viewport(80, 20), None, None, "");
        lay_out(&mut doc);
        for (wait, expected) in [(0, &[320.0][..]), (14, &[320.0]), (15, &[])] {
            let mut overlays = Overlays::default();
            overlays.touch(&doc, 320.0, None);
            if let Some(here) = &mut overlays.here {
                here.at -= Duration::from_secs(wait);
            }
            let lifts = overlays.find(&doc, 320.0, None);
            let lifts: Vec<_> = lifts.places.into_values().collect();
            assert_eq!(lifts, expected, "{wait}");
        }
    }
}
