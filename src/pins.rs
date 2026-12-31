//! Boxes that stay in sight while what is around them scrolls: headers, lists beside the text, and the names of
//! columns and sections.
//!
//! Such a box is drawn once, in rows of its own below those of the page, like the areas in `panes.rs`. While the user
//! scrolls, it is laid over whatever is where it stays then, unless the page has put that in front of it. All of this
//! is in whole rows. Scripts measure with the same rules, but in pixels.
//!
//! A header that is there for all of the page only takes room while the user scrolls up.

use std::collections::HashMap;

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId};
use kurbo::Rect;
use serde::{Deserialize, Serialize};
use style::computed_values::position::T as Position;
use style::values::computed::Length;
use style::values::computed::position::Inset;
use style::values::specified::box_::DisplayInside;

use crate::cell_font::{CELL_H, CELL_W};
use crate::dom::{around, shown_around, shown_inside, tag};
use crate::fit::is_in_parts;
use crate::overlays::{first_screen, is_lifted};
use crate::paint::{self, Sight, is_page, look, look_through};
use crate::panes::Pane;
use crate::unfold::{Unfolded, around_box, can_have_panes, is_in_dialog, place, reach};

/// How many boxes of a page can stay in sight.
pub const MOST_PINS: usize = 200;

/// The part of the screen that wide boxes can take, so that there is enough room for what the user reads.
const MOST_OF_SCREEN: usize = 4;

/// How a box stays in sight, in rows.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Pin {
    /// How far it stays from the top of the screen, or of the area that it is in.
    pub inset: usize,
    /// How far it can go down from its place on the page.
    pub limit: usize,
    /// How many of its rows are above the box itself.
    pub above: usize,
    /// Whether it may leave while the user scrolls down. Names of columns and sections never do.
    pub can_leave: bool,
}

/// What the user sees of a page.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct View {
    /// The row at the top of the screen.
    pub top: usize,
    /// How many rows the screen has. Nothing stays in sight as long as nobody knows.
    pub rows: usize,
    /// Whether the headers are there, because the user has scrolled up.
    pub shows_headers: bool,
}

/// What scrolls: the page or one of its areas.
struct Scroller {
    /// The first of its rows that can be seen, and how many can be.
    scroll: usize,
    rows: usize,
    /// How long all of it is.
    length: usize,
    cols: usize,
    /// Where it starts in the drawing.
    start: usize,
}

/// A box that stays in sight, in pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stuck {
    pub inset: f64,
    pub limit: f64,
    pub can_leave: bool,
}

impl Pane {
    /// The row of the drawing where the box starts that stays in sight.
    fn first(&self) -> i64 {
        self.top + self.pin.map_or(0, |pin| pin.above as i64)
    }

    /// Whether it is there for almost all of something this long, and may leave.
    fn is_header(&self, pin: Pin, scroller: &Scroller) -> bool {
        let range = pin.limit.min(scroller.length) + self.area.rows.len();
        pin.can_leave && self.is_wide(scroller) && range * 4 >= scroller.length * 3
    }

    fn is_wide(&self, scroller: &Scroller) -> bool {
        self.area.cols.len() * 2 >= scroller.cols
    }
}

impl Scroller {
    /// Takes the page, or one of its areas.
    fn new(panes: &[Pane], outer: Option<usize>, page: (usize, usize), view: View) -> Option<Self> {
        let Some(outer) = outer else {
            return Some(Self {
                scroll: view.top,
                rows: view.rows,
                length: page.0,
                cols: page.1,
                start: 0,
            });
        };
        let pane = panes.get(outer)?;
        Some(Self {
            scroll: pane.scroll,
            rows: pane.height,
            length: pane.rows.len(),
            cols: pane.area.cols.len(),
            start: pane.rows.start,
        })
    }

    /// How many rows wide boxes can take.
    fn most(&self) -> usize {
        (self.rows / MOST_OF_SCREEN).max(1)
    }

    /// How far each of the boxes in it goes down to stay in sight.
    fn shifts<'a>(
        &self,
        pins: impl Iterator<Item = (usize, &'a Pane, Pin)> + Clone,
        shows_headers: bool,
    ) -> impl Iterator<Item = (usize, usize)> {
        let end = |pane: &Pane, pin: Pin| pin.inset + pane.area.rows.len();
        let headers = pins
            .clone()
            .filter(|(_, pane, pin)| pane.is_header(*pin, self));
        let gone = headers.filter(|(_, pane, pin)| !shows_headers || end(pane, *pin) > self.most());
        // What stays below a header moves up when that is not there.
        let free = gone.map(|(_, pane, pin)| end(pane, pin)).max();
        let free = free.unwrap_or(0);
        pins.map(move |(index, pane, pin)| {
            let height = pane.area.rows.len();
            let is_header = pane.is_header(pin, self);
            let inset = match is_header {
                true => pin.inset,
                false => pin.inset.saturating_sub(free),
            };
            // One that is taller than the screen could never be read to its end.
            let room = match pane.is_wide(self) {
                true => self.most(),
                false => self.rows,
            };
            if self.rows == 0 || inset + height > room || (is_header && !shows_headers) {
                return (index, 0);
            }
            let first = usize::try_from(pane.first() - self.start as i64).unwrap_or(0);
            let limit = self.length.saturating_sub(first + height).min(pin.limit);
            (
                index,
                (self.scroll + inset).saturating_sub(first).min(limit),
            )
        })
    }
}

fn pins_in(
    panes: &[Pane],
    outer: Option<usize>,
) -> impl Iterator<Item = (usize, &Pane, Pin)> + Clone {
    let panes = panes.iter().enumerate();
    let panes = panes.filter(move |(_, pane)| pane.outer == outer);
    panes.filter_map(|(index, pane)| Some((index, pane, pane.pin?)))
}

/// How far each of the areas and boxes of a page goes down to stay in sight. Takes how many rows and columns the page
/// has.
pub fn shifts(panes: &[Pane], page: (usize, usize), view: View) -> Vec<usize> {
    let mut shifts = vec![0; panes.len()];
    let mut outers: Vec<_> = panes
        .iter()
        .filter(|pane| pane.pin.is_some())
        .map(|pane| pane.outer)
        .collect();
    outers.sort_unstable();
    outers.dedup();
    for outer in outers {
        if let Some(scroller) = Scroller::new(panes, outer, page, view) {
            let pins = pins_in(panes, outer);
            for (index, shift) in scroller.shifts(pins, view.shows_headers) {
                shifts[index] = shift;
            }
        }
    }
    shifts
}

/// How many rows at the top of the screen, or of an area, would be hidden by boxes that stay there if it was scrolled
/// like this. What is beside the text does not count.
pub fn hidden_rows(
    panes: &[Pane],
    outer: Option<usize>,
    page: (usize, usize),
    view: View,
    scroll: usize,
) -> usize {
    let Some(mut scroller) = Scroller::new(panes, outer, page, view) else {
        return 0;
    };
    scroller.scroll = scroll;
    let pins = pins_in(panes, outer);
    let mut places = Vec::new();
    for (index, shift) in scroller.shifts(pins, view.shows_headers) {
        let pane = &panes[index];
        let height = pane.area.rows.len();
        if shift > 0 && height <= scroller.most() {
            let first = pane.first() + shift as i64 - (scroller.start + scroll) as i64;
            places.push((first..first + height as i64, &pane.area.cols));
        }
    }
    places.sort_unstable_by_key(|(_, cols)| cols.start);
    let is_hidden = |row: &usize| {
        let row = *row as i64;
        let (mut end, mut count) = (0, 0);
        for (_, cols) in places.iter().filter(|(rows, _)| rows.contains(&row)) {
            count += cols.end.saturating_sub(end.max(cols.start));
            end = end.max(cols.end);
        }
        count * 2 >= scroller.cols
    };
    match places.is_empty() {
        true => 0,
        false => (0..scroller.most()).take_while(is_hidden).count(),
    }
}

/// Finds the boxes that stay in sight. The page has to look as it is drawn.
pub fn find(doc: &BaseDocument, unfolded: &Unfolded) -> HashMap<NodeId, Stuck> {
    let mut found = HashMap::new();
    let mut texts = Vec::new();
    let mut see = |node: &Node, sight: Sight| {
        let Sight::Box { place, text, clip } = sight else {
            return;
        };
        let text = text.map(|text| (text + place.origin().to_vec2()).intersect(clip));
        if text.is_some_and(|text| text.area() > 0.0) {
            texts.push((node.id, text.unwrap_or_default()));
        }
        if found.len() < MOST_PINS
            && let Some(stuck) = sticky(doc, unfolded, node)
        {
            found.insert(node.id, stuck);
        }
    };
    look(doc, &mut see);
    for pane in unfolded.panes.iter().filter_map(|id| doc.get_node(*id)) {
        look_through(doc, pane, &mut see);
    }
    for node in first_screen(doc, &unfolded.lifts) {
        if found.len() < MOST_PINS
            && let Some(stuck) = fixed(doc, unfolded, node, &texts)
        {
            found.insert(node.id, stuck);
        }
    }
    found
}

/// How a sticky box stays in sight. Nothing if it does not, also in other browsers.
fn sticky(doc: &BaseDocument, unfolded: &Unfolded, node: &Node) -> Option<Stuck> {
    // Most elements are not sticky, and this is quick to find out.
    let holder = holder(doc, node)?;
    let scroller = around_box(doc, node.id)
        .skip(1)
        .find(|outer| is_page(doc, outer) || is_placed(outer) || unfolded.scrolls(outer))?;
    let (height, is_page) = match scroller {
        outer if is_page(doc, outer) => (f64::from(doc.viewport().window_size.1), true),
        outer if unfolded.panes.contains(&outer.id) => {
            (outer.unrounded_layout().size.height.into(), false)
        }
        _ => return None,
    };
    let inset = inset_of(doc, node, holder, height)?;
    let limit = room_below(doc, node, is_page);
    let is_name = matches!(
        tag(node),
        "th" | "td" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "dt" | "caption" | "summary"
    );
    let stuck = Stuck {
        inset,
        limit,
        can_leave: !is_name,
    };
    let size = place(doc, node);
    let window = f64::from(doc.viewport().window_size.0);
    (limit >= CELL_H && fits(size, inset, (window, height)) && can_stay(doc, unfolded, node))
        .then_some(stuck)
}

/// The same for a box at a place of the window, which starts on the first screen. Those that hide what the user would
/// read there, such as questions, are only at that place.
fn fixed(
    doc: &BaseDocument,
    unfolded: &Unfolded,
    node: &Node,
    texts: &[(NodeId, Rect)],
) -> Option<Stuck> {
    let (width, height) = doc.viewport().window_size;
    let (width, height) = (f64::from(width), f64::from(height));
    let place = place(doc, node);
    let is_free = |(text, seen): &(NodeId, Rect)| {
        let part = seen.intersect(place);
        // Boxes at the edge of a line only touch it.
        part.width() < CELL_W
            || part.height() < CELL_H / 2.0
            || around_box(doc, *text).any(|node| node.position() == Position::Fixed)
    };
    (place.y0 > -CELL_H / 2.0
        && place.y0 < height / 2.0
        && fits(place, place.y0, (width, height))
        && can_stay(doc, unfolded, node)
        && texts.iter().all(is_free))
    .then_some(Stuck {
        inset: place.y0.max(0.0),
        limit: f64::MAX,
        can_leave: true,
    })
}

/// Whether a box leaves enough room for others if it stays in sight, and can be read to its end.
fn fits(place: Rect, inset: f64, (width, height): (f64, f64)) -> bool {
    let is_wide = place.width() >= width / 2.0;
    let room = if is_wide {
        height / MOST_OF_SCREEN as f64
    } else {
        height
    };
    place.width() >= CELL_W && place.height() >= CELL_H / 2.0 && {
        // Rows are whole, so it can take a little more.
        let end = place.height() + if is_wide { 0.0 } else { inset };
        end < room + CELL_H
    }
}

fn can_stay(doc: &BaseDocument, unfolded: &Unfolded, node: &Node) -> bool {
    !is_lifted(doc, &unfolded.lifts, node.id)
        && !is_in_dialog(doc, node)
        && !paint::is_turned(node)
        && shown_around(doc, node.id).all(can_have_panes)
}

fn is_placed(node: &Node) -> bool {
    matches!(node.position(), Position::Fixed | Position::Sticky)
}

/// The element that says that a box is sticky. For a cell, that can be its row or the head of its table.
fn holder<'a>(doc: &'a BaseDocument, node: &'a Node) -> Option<&'a Node> {
    let is_sticky = |node: &Node| node.position() == Position::Sticky;
    if is_sticky(node) {
        let is_row = node.primary_styles().is_some_and(|style| {
            matches!(
                style.clone_display().inside(),
                DisplayInside::TableRow
                    | DisplayInside::TableHeaderGroup
                    | DisplayInside::TableRowGroup
                    | DisplayInside::TableFooterGroup
            )
        });
        return (!is_row && !is_in_split_table(doc, node)).then_some(node);
    }
    if !matches!(tag(node), "th" | "td") {
        return None;
    }
    let mut rows = around(doc, node.id).take_while(|node| tag(node) != "table");
    let row = rows.find(|node| is_sticky(node))?;
    (matches!(tag(row), "tr" | "thead" | "tbody") && !is_in_split_table(doc, node)).then_some(row)
}

/// Whether a box belongs to a table that is too wide, and whose parts are below each other.
fn is_in_split_table(doc: &BaseDocument, node: &Node) -> bool {
    matches!(tag(node), "th" | "td")
        && around(doc, node.id)
            .find(|node| tag(node) == "table")
            .is_none_or(is_in_parts)
}

/// How far a box stays from the top of something this tall, if it does.
fn inset_of(doc: &BaseDocument, node: &Node, holder: &Node, height: f64) -> Option<f64> {
    let style = holder.primary_styles()?;
    let Inset::LengthPercentage(top) = &style.get_position().top else {
        return None;
    };
    let inset = f64::from(top.resolve(Length::new(height as f32)).px());
    if holder.id == node.id {
        return Some(inset);
    }
    // The rows of a head stay below each other.
    let is_cell = |node: &&Node| matches!(tag(node), "th" | "td");
    let first = shown_inside(doc, holder.id).find(is_cell)?;
    Some(inset + place(doc, node).y0 - place(doc, first).y0)
}

/// How far a box can go down before it leaves what it is in.
fn room_below(doc: &BaseDocument, node: &Node, is_in_page: bool) -> f64 {
    let own = place(doc, node);
    let Some(outer) = node.containing_block().and_then(|id| doc.get_node(id)) else {
        return 0.0;
    };
    let around = place(doc, outer);
    let layout = outer.unrounded_layout();
    let mut end = around.y1 - f64::from(layout.border.bottom + layout.padding.bottom);
    if outer.is_scroll_container() && !is_page(doc, outer) {
        end = around.y0 - outer.scroll_offset().y + reach(outer).1;
    } else if is_in_page && is_page(doc, outer) {
        end = end.max(paint::height(doc));
    }
    let is_grid = outer.primary_styles().is_some_and(|style| {
        style.clone_display().inside() == DisplayInside::Grid && !outer.flags.is_table_root()
    });
    if is_grid {
        // It stays in its own cell, which is as tall as what is beside it.
        let children = outer.layout_children.borrow();
        let children = children.iter().flatten();
        let places = children.filter_map(|id| Some(place(doc, doc.get_node(*id)?)));
        let beside = places.filter(|it| it.y0 < own.y1 && it.y1 > own.y0);
        end = beside.map(|it| it.y1).fold(own.y1, f64::max).min(end);
    }
    end - f64::from(node.unrounded_layout().margin.bottom) - own.y1
}

/// How much further down a box is than on the page, because it or something around it stays in sight. Takes how far the
/// page has scrolled, all in pixels.
pub fn shift_of(doc: &BaseDocument, id: NodeId, scroll: f64) -> f64 {
    let shift = |node: &Node| {
        let holder = holder(doc, node)?;
        let mut outer = around_box(doc, node.id).skip(1);
        let outer = outer.find(|outer| is_page(doc, outer) || outer.is_scroll_container())?;
        let own = place(doc, node).y0;
        let is_in_page = is_page(doc, outer);
        let (top, height) = if is_in_page {
            (scroll, f64::from(doc.viewport().window_size.1))
        } else {
            let layout = outer.unrounded_layout();
            let top = place(doc, outer).y0 + f64::from(layout.border.top);
            (top, layout.size.height.into())
        };
        let inset = inset_of(doc, node, holder, height)?;
        let room = room_below(doc, node, is_in_page).max(0.0);
        Some((top + inset - own).clamp(0.0, room))
    };
    around_box(doc, id).filter_map(shift).sum()
}
