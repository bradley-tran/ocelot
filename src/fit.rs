//! Makes room for what is too wide: lines of code, tables, and rows of things that go on to the right.
//!
//! Other browsers let the user scroll such things sideways. In a terminal it is easier to read on
//! below, so lines wrap, tables get narrower and rows continue in the next line.

mod grids;
mod tables;

use std::collections::{HashMap, HashSet};

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId, QualName, ScrollBehavior, ns};
use kurbo::{Point, Rect};
use rustc_hash::FxHashMap;
use style::computed_values::flex_direction::T as FlexDirection;
use style::properties::ComputedValues;
use style::values::computed::{MaxSize, Size};
use style::values::specified::FlexWrap;
use style::values::specified::box_::{DisplayInside, Overflow};

use crate::cell_font::{CELL_H, CELL_W};
use crate::dom::{around, attr, is_frame, is_picture, tag};
use crate::filters::opacity_of;
use crate::page::lay_out;
use crate::paint::{Sight, border_box, is_page, look, measure};
use crate::sliders::{Originals, last_col};
use crate::slots;
use crate::unfold::{height_in_style, reach};

/// Says what has changed about an element, in one word for each of [`WORDS`]. The styles in `page.rs`
/// use it.
const FIT: &str = "ocelot-fit";
const WORDS: [(u16, &str); 13] = [
    (TEXT, "text"),
    (NARROW, "narrow"),
    (ROW, "row"),
    (GRID, "grid"),
    (TABLE, "table"),
    (TIGHT, "tight"),
    (BREAK, "break"),
    (PICTURE, "picture"),
    (ITEM, "item"),
    (START, "start"),
    (ROOM, "room"),
    (WIDE, "wide"),
    (TALL, "tall"),
];
/// Its lines wrap.
const TEXT: u16 = 1;
/// It is not wider than what it is in.
const NARROW: u16 = 1 << 1;
/// A row of boxes that goes on in the next line.
const ROW: u16 = 1 << 2;
/// A grid with everything below each other.
const GRID: u16 = 1 << 3;
/// A table with little space between its columns.
const TABLE: u16 = 1 << 4;
/// Also, its cells wrap even if the page does not want that.
const TIGHT: u16 = 1 << 5;
/// A cell with words that are so long that they have to be broken. Its table has this mark too.
const BREAK: u16 = 1 << 6;
/// A picture that is not wider than what it is in, and keeps its shape.
const PICTURE: u16 = 1 << 7;
/// Something in a [`ROW`] or [`GRID`].
const ITEM: u16 = 1 << 8;
/// Something that began outside of the window, so that a part of it could never be seen.
const START: u16 = 1 << 9;
/// Something that is as wide as its own style says now, because of the space beside it.
const ROOM: u16 = 1 << 10;
/// Something that the user wants in its original width, although the page does not let it scroll sideways.
const WIDE: u16 = 1 << 11;
/// Something in a [`ROW`] that was as tall as all of it. It would never fit now that there are others below it.
const TALL: u16 = 1 << 12;

/// Tells the table layout to put a table into parts below each other, like on paper. Its numbers are
/// how many columns at the start all of the parts have, how many others there are in each part, the
/// space between the parts in pixels, and maybe how wide the columns are in relation to each other.
const PARTS: &str = "ocelot-parts";

/// Making something fit can show what is too wide in there.
const MAX_ROUNDS: usize = 6;

/// Without this much room, nothing can be done.
const LEAST_CELLS: f64 = 5.0;

/// Something that is too wide.
struct Wide {
    /// What scrolls sideways in other browsers, or nothing if that is the whole page.
    area: Option<NodeId>,
    /// The text or picture that sticks out of the area, with its place in there.
    thing: Rect,
    /// The element that it belongs to and everything around it up to the area, with their places too.
    chain: Vec<(NodeId, Rect)>,
    /// Where the room ends.
    end: f64,
    /// The boxes around it that the page has placed freely.
    placed: Vec<NodeId>,
    /// Whether the thing is a box that the user wants in its original width. That box does fit in the end.
    is_slider: bool,
}

/// What has changed about an element.
#[derive(Clone, Default, PartialEq)]
struct Marks {
    words: u16,
    parts: Option<Parts>,
    /// What is added to its own styles.
    style: String,
    /// How wide it can be, in pixels, if [`ROOM`] is among the words.
    room: u32,
}

/// Whether a table is in parts below each other, because it is too wide.
pub fn is_in_parts(table: &Node) -> bool {
    attr(table, PARTS).is_some()
}

/// How the columns of a table are shared out among its parts.
#[derive(Clone, PartialEq)]
struct Parts {
    /// How many columns at the start all of the parts have.
    lead: usize,
    /// How many others there are in each part.
    columns: usize,
    /// How wide the page wants all of the columns, if that matters.
    widths: Vec<f64>,
}

/// What has changed about the elements of a page.
#[derive(Default)]
pub struct Fitted {
    marks: HashMap<NodeId, Marks>,
    /// The own styles of elements before something was added to them.
    styles: HashMap<NodeId, Option<String>>,
    /// Where everything was on the page before. It is empty if nothing has changed.
    places: FxHashMap<NodeId, Rect>,
    /// How long the page was before.
    height: f64,
    /// How far scripts have scrolled areas to the side in which everything can be seen now.
    scrolled: HashMap<NodeId, f64>,
    /// Boxes that the page has placed freely, with something in them that has changed.
    placed: HashSet<NodeId>,
    /// The boxes that would scroll sideways in their original width. Each says whether it has that.
    sliders: HashMap<NodeId, bool>,
}

impl Fitted {
    /// Makes everything fit that can, but nothing in the boxes that are refused, and nothing in those that
    /// the user wants in their original width. The page has to be laid out before, and is laid out afterwards.
    pub fn new(doc: &mut BaseDocument, refused: &HashSet<NodeId>, originals: &Originals) -> Self {
        let mut this = Self::default();
        this.rewind(doc, refused);
        this.widen(doc, originals);
        for _ in 0..MAX_ROUNDS {
            let mut wide = find(doc);
            wide.retain(|wide| wide.placed.iter().all(|id| !refused.contains(id)));
            let wide: Vec<_> = wide
                .into_iter()
                .filter_map(|wide| this.leave_out(wide))
                .collect();
            if wide.is_empty() {
                break;
            }
            if this.places.is_empty() {
                this.height = measure(doc, |node, place| {
                    this.places.insert(node.id, place);
                });
            }
            for wide in &wide {
                this.placed.extend(&wide.placed);
            }
            if !this.mark(doc, &wide) {
                break;
            }
            lay_out(doc);
        }
        if !this.places.is_empty() {
            this.make_room(doc);
        }
        this.slide(doc, originals);
        this
    }

    /// Lets boxes grow that have a height of their own, such as bars with a menu, if what is in them now takes more
    /// rows and does not fit anymore.
    fn make_room(&mut self, doc: &mut BaseDocument) {
        for _ in 0..MAX_ROUNDS {
            let mut known = HashSet::new();
            let mut small = Vec::new();
            for id in self.marks.keys() {
                let outer = |node: &&Node| doc.get_node(node.containing_block()?);
                let mut boxes = std::iter::successors(doc.get_node(*id), outer).peekable();
                while let Some(inner) = boxes.next()
                    && let Some(outer) = boxes.peek()
                    && !is_page(doc, outer)
                    && known.insert((inner.id, outer.id))
                {
                    if self.sticks_out(inner, outer) {
                        let height = outer.unrounded_layout().size.height;
                        small.push((outer.id, height_in_style(outer, height.into())));
                    }
                }
            }
            if small.is_empty() {
                break;
            }
            for (id, height) in small {
                let mut marks = self.marks.get(&id).cloned().unwrap_or_default();
                marks.style.push_str(&format!(
                    "; height: auto !important; max-height: none !important; min-height: {height}px !important"
                ));
                self.set(doc, id, marks);
            }
            lay_out(doc);
        }
    }

    /// Whether something was in a box before anything has changed, and is not now, because the box cannot grow.
    fn sticks_out(&self, inner: &Node, outer: &Node) -> bool {
        const LITTLE: f64 = CELL_H / 2.0;
        let is_fixed = outer.primary_styles().is_some_and(|style| {
            let position = style.get_position();
            let has_height = matches!(position.height, Size::LengthPercentage(_))
                || matches!(position.max_height, MaxSize::LengthPercentage(_));
            // Areas open later, or scroll by themselves.
            has_height
                && !matches!(
                    style.get_box().overflow_y,
                    Overflow::Auto | Overflow::Scroll
                )
        });
        let is_out = |inner: Rect, height: f64| inner.y0 < -LITTLE || inner.y1 > height + LITTLE;
        let was_inside = || {
            let (inner, outer) = (self.places.get(&inner.id)?, self.places.get(&outer.id)?);
            Some(!is_out(*inner - outer.origin().to_vec2(), outer.height()))
        };
        let height = f64::from(outer.unrounded_layout().size.height);
        is_fixed
            && !inner.is_out_of_flow()
            && !tables::is_part(outer)
            && is_out(border_box(inner, Point::ZERO), height)
            && was_inside() == Some(true)
    }

    /// Scrolls the boxes sideways that have their original width.
    pub fn slide(&self, doc: &mut BaseDocument, originals: &Originals) {
        for (id, col) in originals {
            if self.sliders.get(id) == Some(&true)
                && let Some(node) = doc.get_node_mut(*id)
            {
                let col = last_col(node).min(*col);
                node.scroll_offset_mut().x = col as f64 * CELL_W;
            }
        }
    }

    /// Shows the start of all lines. What is further to the left would seem to fit otherwise.
    fn rewind(&mut self, doc: &mut BaseDocument, refused: &HashSet<NodeId>) {
        let is_refused = |id| {
            let mut outer = around(doc, id).map(|node| node.id);
            refused.contains(&id) || outer.any(|id| refused.contains(&id))
        };
        let nodes = doc.tree().iter().filter(|(id, node)| {
            let is_scrolled = node.is_element() && node.scroll_offset().x != 0.0;
            is_scrolled && node.primary_styles().is_some_and(|it| is_area(&it)) && !is_refused(*id)
        });
        for id in nodes.map(|(id, _)| id).collect::<Vec<_>>() {
            if let Some(node) = doc.get_node_mut(id) {
                let left = std::mem::take(&mut node.scroll_offset_mut().x);
                self.scrolled.insert(id, left);
            }
        }
    }

    /// Lets boxes scroll sideways if the page does not.
    fn widen(&mut self, doc: &mut BaseDocument, originals: &Originals) {
        for id in originals.keys() {
            let Some(node) = doc.get_node_mut(*id) else {
                continue;
            };
            let Some(style) = node.primary_styles() else {
                continue;
            };
            let is_area = is_area(&style);
            drop(style);
            self.sliders.insert(*id, true);
            node.scroll_offset_mut().x = 0.0;
            self.scrolled.entry(*id).or_default();
            if !is_area {
                let marks = Marks {
                    words: WIDE,
                    ..Marks::default()
                };
                self.marks.insert(*id, marks);
            }
        }
        if self.marks.is_empty() {
            return;
        }
        self.height = measure(doc, |node, place| {
            self.places.insert(node.id, place);
        });
        for id in self.marks.keys() {
            doc.mutate().set_attribute(*id, name(FIT), "wide");
        }
        lay_out(doc);
    }

    /// Leaves out what the user can see by scrolling a box sideways. That box itself has to fit.
    fn leave_out(&self, mut wide: Wide) -> Option<Wide> {
        let is_wide = |id: NodeId| self.sliders.get(&id) == Some(&true);
        if wide.area.is_some_and(is_wide) {
            return None;
        }
        if let Some(index) = wide.chain.iter().position(|(id, _)| is_wide(*id)) {
            wide.thing = wide.chain[index].1;
            wide.chain.drain(..index);
            wide.is_slider = true;
            return wide.is_out(&wide.thing).then_some(wide);
        }
        Some(wide)
    }

    /// Whether a box has its original width, or nothing if it would be no wider then.
    pub fn slider(&self, id: NodeId) -> Option<bool> {
        self.sliders.get(&id).copied()
    }

    /// Where an element was on the page before anything has changed, if anything has.
    pub fn place_before(&self, id: NodeId) -> Option<Rect> {
        self.places.get(&id).copied()
    }

    /// How long the page was before anything has changed, if anything has.
    pub fn height_before(&self) -> Option<f64> {
        (!self.is_empty()).then_some(self.height)
    }

    /// The elements that have changed.
    pub fn changed(&self) -> impl Iterator<Item = NodeId> {
        self.marks.keys().copied()
    }

    /// Boxes that the page has placed freely, with something in them that has changed.
    pub fn placed(&self) -> impl Iterator<Item = NodeId> {
        self.placed.iter().copied()
    }

    /// Scrolls areas to the side again. The page has to be laid out as it was before.
    pub fn restore(&mut self, doc: &mut BaseDocument) {
        for (id, left) in self.scrolled.drain() {
            if let Some(node) = doc.get_node(id) {
                let top = node.scroll_offset().y;
                doc.scroll_to(id, left, top, ScrollBehavior::Instant);
            }
        }
    }

    /// Marks what has to change next so that these things fit. Tells whether there was anything.
    fn mark(&mut self, doc: &mut BaseDocument, all: &[Wide]) -> bool {
        let mut round = Round {
            doc,
            before: &self.marks,
            next: HashMap::new(),
            layouts: HashMap::new(),
            sliders: &mut self.sliders,
        };
        for wide in all {
            round.mark(wide);
        }
        round.mark_components();
        let mut next = round.next;
        next.retain(|id, marks| self.marks.get(id) != Some(marks) && *marks != Marks::default());
        let has_changed = !next.is_empty();
        for (id, marks) in next {
            self.set(doc, id, marks);
        }
        has_changed
    }

    /// Changes an element as its marks say.
    fn set(&mut self, doc: &mut BaseDocument, id: NodeId, marks: Marks) {
        let words = WORDS.iter().filter(|(mark, _)| marks.words & mark != 0);
        let words: Vec<_> = words.map(|(_, word)| *word).collect();
        doc.mutate().set_attribute(id, name(FIT), &words.join(" "));
        if let Some(parts) = &marks.parts {
            let mut numbers = format!("{} {} {CELL_H}", parts.lead, parts.columns);
            for width in &parts.widths {
                numbers.push_str(&format!(" {width:.1}"));
            }
            doc.mutate().set_attribute(id, name(PARTS), &numbers);
        }
        let mut style = marks.style.clone();
        if marks.words & ROOM != 0 {
            style.push_str(&format!("; max-width: {}px !important", marks.room));
        }
        if !style.is_empty() {
            let own = doc.get_node(id).and_then(|node| attr(node, "style"));
            let own = self
                .styles
                .entry(id)
                .or_insert_with(|| own.map(String::from));
            let style = format!("{}; {style}", own.as_deref().unwrap_or_default());
            doc.mutate().set_attribute(id, name("style"), &style);
        }
        self.marks.insert(id, marks);
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// Changes everything back. The page has to be laid out again afterwards.
    pub fn undo(&mut self, doc: &mut BaseDocument) {
        for (id, marks) in self.marks.drain() {
            if let Some(node) = doc.get_node_mut(id) {
                if marks.words & WIDE != 0 {
                    node.scroll_offset_mut().x = 0.0;
                }
                doc.mutate().clear_attribute(id, name(FIT));
                if marks.parts.is_some() {
                    doc.mutate().clear_attribute(id, name(PARTS));
                }
            }
        }
        for (id, style) in self.styles.drain() {
            match style {
                _ if doc.get_node(id).is_none() => {}
                Some(style) => doc.mutate().set_attribute(id, name("style"), &style),
                None => doc.mutate().clear_attribute(id, name("style")),
            }
        }
    }
}

fn name(attribute: &str) -> QualName {
    QualName::new(None, ns!(), attribute.into())
}

/// Finds text and pictures that cannot be seen because they are too far to the right.
fn find(doc: &BaseDocument) -> Vec<Wide> {
    let mut all = Vec::new();
    look(doc, &mut |node, sight| {
        let Sight::Box { place, clip, text } = sight else {
            return;
        };
        let is_whole = is_picture(node) || is_frame(node);
        let whole = is_whole.then(|| Rect::from_origin_size(Point::ZERO, place.size()));
        let Some(text) = whole.or(text) else {
            return;
        };
        let end = if clips(node) && !is_frame(node) {
            clip.x1.min(place.x1)
        } else {
            clip.x1
        };
        let is_out = place.x0 + text.x1 > end + CELL_W / 2.0;
        if is_out && clip.height() > 0.0 && clip.width() >= 2.0 * CELL_W {
            all.extend(Wide::new(doc, node, text));
        }
    });
    all
}

impl Wide {
    fn new(doc: &BaseDocument, node: &Node, mut thing: Rect) -> Option<Self> {
        let root = doc.try_root_element()?.id;
        let window = f64::from(doc.viewport().window_size.0);
        let mut chain: Vec<(NodeId, Rect)> = Vec::new();
        let (mut node, mut part) = (node, thing);
        let (area, end) = loop {
            let layout = node.unrounded_layout();
            let width = f64::from(layout.size.width);
            let is_page = node.id == root || (tag(node) == "body" && node.parent == Some(root));
            let style = node.primary_styles()?;
            let own = Rect::new(0.0, 0.0, width, layout.size.height.into());
            chain.push((node.id, own));
            if !is_page && clips(node) && part.x1 > width + CELL_W / 2.0 {
                // Pages use the other kinds for what they do not want to show.
                let end = width - f64::from(layout.border.right + layout.padding.right);
                break is_area(&style).then_some((Some(node.id), end))?;
            }
            if node.id == root {
                // What is all outside is a menu that comes in from there.
                let mut tables = chain.iter().filter_map(|(id, _)| doc.get_node(*id));
                let starts_inside = tables.any(|node| node.flags.is_table_root())
                    || chain.iter().all(|(_, place)| place.x0 < window - CELL_W);
                let is_out = part.x1 > window + CELL_W / 2.0 && starts_inside;
                break is_out.then_some((None, window))?;
            }
            let is_loose = node.is_out_of_flow() || !style.get_box().transform.0.is_empty();
            if opacity_of(&style) == 0.0 || (is_loose && width < window * 0.9) {
                return None;
            }
            let origin = border_box(node, Point::ZERO).origin().to_vec2();
            part = part + origin;
            thing = thing + origin;
            for (_, place) in &mut chain {
                *place = *place + origin;
            }
            node = doc.get_node(node.containing_block()?)?;
        };
        let mut placed = Vec::new();
        for (id, _) in &chain {
            placed.extend(doc.get_node(*id).filter(|node| node.is_out_of_flow()));
        }
        while let Some(around) = node.containing_block().and_then(|id| doc.get_node(id)) {
            node = around;
            placed.extend(Some(node).filter(|node| node.is_out_of_flow()));
        }
        let placed = placed.into_iter().map(|node| node.id).collect();
        Some(Self {
            area,
            thing,
            chain,
            end,
            placed,
            is_slider: false,
        })
    }

    /// Whether something ends where it cannot be seen anymore.
    fn is_out(&self, place: &Rect) -> bool {
        place.x1 > self.end + CELL_W / 2.0
    }
}

/// Works out what has to change next.
struct Round<'a> {
    doc: &'a BaseDocument,
    /// What has changed already.
    before: &'a HashMap<NodeId, Marks>,
    /// How everything that has to change is marked then.
    next: HashMap<NodeId, Marks>,
    /// Whether tables only put the parts of the page next to each other.
    layouts: HashMap<NodeId, bool>,
    /// See [`Fitted::sliders`].
    sliders: &'a mut HashMap<NodeId, bool>,
}

impl<'a> Round<'a> {
    fn marks(&self, id: NodeId) -> Marks {
        self.before.get(&id).cloned().unwrap_or_default()
    }

    fn add(&mut self, id: NodeId, words: u16) {
        let marks = self.marks(id);
        self.next.entry(id).or_insert(marks).words |= words;
    }

    /// Lines also have to wrap in components, which the styles for what is around them do not reach.
    fn mark_components(&mut self) {
        for tree in slots::trees(self.doc) {
            let wraps = |node: &Node| {
                let marks = self.next.get(&node.id);
                marks.is_some_and(|marks| marks.words & (TEXT | TIGHT) != 0)
            };
            if around(self.doc, tree).any(wraps) {
                let children = self.doc.get_node(tree).map(|tree| tree.children.clone());
                for id in children.into_iter().flatten() {
                    if self.doc.get_node(id).is_some_and(Node::is_element) {
                        self.add(id, TEXT);
                    }
                }
            }
        }
    }

    /// Splits a grid into parts below each other if it is a table or a row of cards. Tells whether it is one.
    fn split_grid(&mut self, grid: &Node, room: f64) -> bool {
        let is_split = |marks: Option<&Marks>| marks.is_some_and(|it| !it.style.is_empty());
        if is_split(self.before.get(&grid.id)) || is_split(self.next.get(&grid.id)) {
            return true;
        }
        let styles = grids::split(self.doc, grid, room);
        let styles = styles.or_else(|| grids::wrap(self.doc, grid, room));
        let styles = styles.unwrap_or_default();
        let is_split = !styles.is_empty();
        for (id, style) in styles {
            self.add(id, 0);
            self.next.entry(id).or_default().style = style;
        }
        is_split
    }

    /// How a box gets narrower that sticks out by itself. First it can be as wide as what it is in,
    /// and then it only gets the room that is left beside other things. Things in tables have to wait
    /// for that until the tables `are_done`.
    fn narrow(&mut self, wide: &Wide, index: usize, are_done: bool) -> u16 {
        let (id, place) = wide.chain[index];
        let mut words = NARROW;
        if place.x0 < -CELL_W / 2.0 {
            words |= START;
        }
        let has_room = wide.chain.get(index + 1).is_some_and(|(around, place)| {
            let around = self.doc.get_node(*around);
            !wide.is_out(place) || (are_done && around.is_some_and(tables::is_part))
        });
        let room = wide.end - place.x0;
        let marks = self.marks(id);
        if marks.words & NARROW != 0 && has_room && room >= LEAST_CELLS * CELL_W {
            words |= ROOM;
            self.next.entry(id).or_insert(marks).room = room as u32;
        }
        words
    }

    /// Notes which box would have to scroll sideways to show something in its original width.
    fn offer(&mut self, wide: &Wide, tables: &[tables::Table<'_>]) {
        let ids = wide.chain.iter().map(|(id, _)| *id).chain(wide.area);
        if wide.is_slider || ids.into_iter().any(|id| self.sliders.contains_key(&id)) {
            return;
        }
        /// What a box that scrolls sideways can have around the code or table in it.
        const LITTLE: f64 = 4.0 * CELL_H;
        let is_code = |node: &Node, _: &Rect| tag(node) == "pre";
        let mut found = self.find_in(wide, is_code).or_else(|| {
            let table = tables.iter().find(|table| !self.is_layout(table));
            table.map(|table| table.element)
        });
        if let Some(area) = wide.area.and_then(|id| self.doc.get_node(id)) {
            let inner = wide.chain.iter().find(|(id, _)| Some(*id) == found);
            let height = inner.map(|(_, place)| place.height());
            // What the page is about can scroll as well.
            if height.is_none_or(|height| reach(area).1 <= height + LITTLE) {
                found = Some(area.id);
            }
        }
        // All of a picture can be seen anyway.
        let is_drawn = |node: &Node, _: &Rect| is_picture(node) || is_frame(node);
        if found.is_none() && self.find_in(wide, is_drawn).is_none() {
            found = self.find_in(wide, |node, place| {
                !wide.is_out(place) && !is_page(self.doc, node) && !tables::is_part(node)
            });
        }
        if let Some(id) = found {
            self.sliders.insert(id, false);
        }
    }

    /// The innermost element around something, or itself, that is like this.
    fn find_in(&self, wide: &Wide, is_right: impl Fn(&Node, &Rect) -> bool) -> Option<NodeId> {
        let mut chain = wide.chain.iter();
        let found = chain.find(|(id, place)| {
            let node = self.doc.get_node(*id).filter(|node| node.is_element());
            node.is_some_and(|node| !node.is_anonymous() && is_right(node, place))
        });
        found.map(|(id, _)| *id)
    }

    /// Adds what has to change for something that is too wide.
    fn mark(&mut self, wide: &Wide) {
        let tables = tables::around(self.doc, wide);
        self.offer(wide, &tables);
        let range = self.fit_tables(&tables);
        let is_in_cell = tables.iter().any(|table| !self.is_layout(table));
        let are_done = tables.iter().all(|table| self.is_done(table));
        let last = wide.chain.len() - 1;
        for (index, (id, place)) in wide.chain.iter().enumerate() {
            let node = self.doc.get_node(*id).filter(|node| node.is_element());
            let Some(node) = node.filter(|node| range.contains(&index) && !node.is_anonymous())
            else {
                continue;
            };
            let Some(style) = node.primary_styles() else {
                continue;
            };
            if tables::is_part(node) {
                continue;
            }
            let is_end = Some(*id) == wide.area || (wide.area.is_none() && index == last);
            let mut words = 0;
            if index == 0 && !wide.is_slider {
                words |= match is_picture(node) {
                    true => PICTURE,
                    // Here, [`TIGHT`] makes lines wrap.
                    false if is_in_cell || is_frame(node) => 0,
                    false => TEXT,
                };
            } else if index > 0
                && wide.is_out(match index {
                    1 => &wide.thing,
                    _ => &wide.chain[index - 1].1,
                })
            {
                words |= match direction_change(&style) {
                    GRID if self.split_grid(node, wide.end - place.x0) => 0,
                    change => change,
                };
                if words != 0 {
                    for item in node.layout_children.borrow().iter().flatten() {
                        let is_tall =
                            words & ROW != 0 && self.doc.get_node(*item).is_some_and(is_as_tall);
                        self.add(*item, if is_tall { ITEM | TALL } else { ITEM });
                    }
                }
            }
            if wide.is_out(place) && !is_end && words != PICTURE {
                words |= self.narrow(wide, index, are_done);
            }
            self.add(*id, words);
        }
    }
}

/// How a box with things beside each other can have some of them below the others.
fn direction_change(style: &ComputedValues) -> u16 {
    let position = style.get_position();
    let is_row = matches!(
        position.flex_direction,
        FlexDirection::Row | FlexDirection::RowReverse
    );
    let wrap = FlexWrap::WRAP | FlexWrap::WRAP_REVERSE;
    match style.clone_display().inside() {
        DisplayInside::Flex if is_row && !position.flex_wrap.intersects(wrap) => ROW,
        DisplayInside::Grid => GRID,
        _ => 0,
    }
}

/// Whether the height of a box depends on what it is in. Pictures could become much larger without that.
fn is_as_tall(node: &Node) -> bool {
    let style = node.primary_styles().filter(|_| !is_picture(node));
    style.is_some_and(|style| {
 matches!(&style.get_position().height, Size::LengthPercentage(height) if height.0.has_percentage())
})
}

/// Whether something scrolls sideways if it is too wide.
fn is_area(style: &ComputedValues) -> bool {
    matches!(
        style.get_box().overflow_x,
        Overflow::Auto | Overflow::Scroll
    )
}

fn clips(node: &Node) -> bool {
    let style = node.primary_styles();
    style.is_some_and(|style| !matches!(style.get_box().overflow_x, Overflow::Visible))
}
