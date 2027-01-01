//! Opens the areas of a page that scroll, so that everything in them can be read.
//!
//! In a terminal only the page as a whole scrolls. An area with more in it than it has room for gets
//! as tall as all of that, and everything that it is in grows along. Whatever comes after it moves
//! down. This only changes how a page is drawn: its scripts measure what other browsers show, see
//! `script/scroll.rs`.
//!
//! Frames get as tall as what is in them in the same way, or as short. See `page/frames.rs`.

use std::collections::{HashMap, HashSet};

use blitz_dom::{
    BaseDocument, CopyStyleGetters, Node, NodeId, QualName, RestyleHint, ScrollBehavior, ns,
};
use kurbo::{Point, Rect, Vec2};
use style::computed_values::box_sizing::T as BoxSizing;
use style::computed_values::flex_direction::T as FlexDirection;
use style::computed_values::position::T as Position;
use style::properties::PropertyDeclarationBlock;
use style::servo_arc::Arc;
use style::shared_lock::Locked;
use style::values::computed::basic_shape::ClipPath;
use style::values::specified::box_::{DisplayInside, Overflow};

use crate::cell_font::{CELL_H, CELL_W};
use crate::dom::{attr, is_frame, is_picture, shown_around, shown_inside, tag};
use crate::filters::opacity_of;
use crate::fit::Fitted;
use crate::forms::Control;
use crate::overlays::{Lifts, is_lifted};
use crate::page::lay_out;
use crate::paint::{
    self, Sight, border_box, has_mask, is_turned, look, look_through, look_with, text_place,
};
use crate::panes::MOST_PANES;
use crate::pins::{self, Stuck};
use crate::sliders::Originals;

/// Marks everything that is taller than the page wants it. The styles in `page.rs` use it.
const FULL: &str = "ocelot-full";
/// Opening an area can show others in it.
const MAX_ROUNDS: usize = 4;
/// How many boxes that are placed freely can be in each other.
const MAX_DEPTH: usize = 6;
/// Areas can have room for a huge list of which only a part is there. These stay as they are.
const LONGEST: f64 = 10_000.0 * CELL_H;

#[derive(Default)]
pub struct Unfolded {
    /// What has changed, with all that is needed to change it back.
    opened: HashMap<NodeId, Opened>,
    /// The areas that are open now. Those that are in others come after them.
    pub areas: Vec<Area>,
    /// What else has made the page longer.
    pub moved: Vec<Moved>,
    /// What has made it shorter.
    pub lost: Vec<Lost>,
    /// How tall the page wants the frames to be whose content is known, in pixels.
    frames: HashMap<NodeId, f64>,
    /// How long the page was before, in pixels.
    pub height: f64,
    /// Which boxes are further down in the drawing than in the window.
    pub lifts: Lifts,
    /// How long the page is now without them, if there are any.
    pub own_height: Option<f64>,
    /// What wraps or got narrower.
    fitted: Fitted,
    /// Boxes that the page has placed freely, with an area that is in them.
    placed: Vec<(NodeId, NodeId)>,
    /// The areas that scroll by themselves, see `panes.rs`.
    pub panes: Vec<NodeId>,
    /// The boxes that stay in sight while others scroll, see `pins.rs`.
    pub pins: HashMap<NodeId, Stuck>,
    /// Boxes that do not grow by themselves with one that is placed freely in them, which comes first.
    around: Vec<(NodeId, NodeId)>,
}

/// Where something starts that got longer because it is narrower now.
#[derive(Clone)]
pub struct Moved {
    /// Where it was on the page.
    pub before: f64,
    /// Where it is now.
    pub now: f64,
}

/// A frame with less in it than the page has left room for.
#[derive(Clone)]
pub struct Lost {
    pub frame: NodeId,
    /// Where it is now on the page, in pixels.
    pub now: f64,
    /// How much shorter it is.
    pub height: f64,
}

/// How many rows there are in each frame of a page.
pub type FrameRows = HashMap<NodeId, usize>;

/// An area that is open. All of its numbers are pixels.
#[derive(Clone)]
pub struct Area {
    pub id: NodeId,
    /// Which one of the areas it is in.
    pub outer: Option<usize>,
    /// Where it was on the page, or in all that is in the area around it.
    pub before: f64,
    /// Where it is now.
    pub now: f64,
    /// How much of what is in it could not be seen without scrolling.
    pub hidden: f64,
    /// How much of that was above what could be seen.
    pub scroll: f64,
    /// Whether it starts with its end and scrolls up from there, like many chats.
    pub is_reversed: bool,
    /// Whether it takes up most of the window, so that it is what the page is about.
    pub is_main: bool,
    /// Whether it stays where it is when the page scrolls.
    pub is_stuck: bool,
    /// Whether it is in one that scrolls by itself, so that it does not matter where the page is.
    pub is_in_pane: bool,
}

/// An element that can grow.
struct Opened {
    /// Where it was before.
    place: Rect,
    style: Option<Arc<Locked<PropertyDeclarationBlock>>>,
    /// Its least height, as styles count it.
    least: f64,
    /// Where a box starts that is placed freely.
    top: Option<f64>,
    /// Whether it is one of the things below each other in a flexible box.
    is_item: bool,
    /// Whether it is a grid whose rows can be as tall as they need to be.
    has_rows: bool,
    /// Whether it is a frame, which has exactly its least height.
    is_frame: bool,
}

impl Unfolded {
    /// Opens the areas of a page that has been laid out, and lays it out again. The boxes that open where the
    /// user is get their final places afterwards, see `overlays.rs`.
    #[cfg(test)]
    pub fn new(doc: &mut BaseDocument, frames: &FrameRows, lifts: Lifts) -> Self {
        Self::with_panes(doc, frames, lifts, &Originals::new(), false)
    }

    /// The same, but if `has_panes` is set, some of the areas scroll by themselves instead: those beside the text,
    /// what the page is about, and those that would be longer than the window. Boxes that the user wants in their
    /// original width scroll sideways.
    pub fn with_panes(
        doc: &mut BaseDocument,
        frames: &FrameRows,
        lifts: Lifts,
        originals: &Originals,
        has_panes: bool,
    ) -> Self {
        let mut refused = HashSet::new();
        loop {
            let mut this = Self {
                fitted: Fitted::new(doc, &refused, originals),
                lifts: lifts.clone(),
                ..Self::default()
            };
            this.open_all(doc, frames, &refused, has_panes);
            this.add_moved(doc);
            let covering = this.covering(doc);
            if covering.is_empty() {
                if has_panes {
                    this.pins = pins::find(doc, &this);
                    this.isolate_cells(doc);
                }
                return this;
            }
            refused.extend(covering);
            this.undo(doc);
        }
    }

    /// Cells stay in sight together with their row, but are not in a layer of their own like other such boxes. All that
    /// is in them has to be drawn together with them.
    fn isolate_cells(&self, doc: &mut BaseDocument) {
        let is_cell = |id: &NodeId| {
            let node = doc.get_node(*id);
            node.is_some_and(|node| !matches!(node.position(), Position::Fixed | Position::Sticky))
        };
        let mut boxes: Vec<_> = self.pins.keys().copied().filter(is_cell).collect();
        if !boxes.is_empty() {
            boxes.sort_unstable();
            boxes.extend(&self.panes);
            doc.isolate(&boxes);
        }
    }

    /// Whether what is in a box scrolls with it and not with what is around it, or did so before the box was opened.
    pub fn scrolls(&self, node: &Node) -> bool {
        node.is_scroll_container() || self.areas.iter().any(|area| area.id == node.id)
    }

    /// Changes everything back, lays the page out again and scrolls its areas to where they were.
    pub fn undo(&mut self, doc: &mut BaseDocument) {
        if self.opened.is_empty() && self.fitted.is_empty() {
            self.fitted.restore(doc);
            return;
        }
        self.fold(doc);
        lay_out(doc);
        for area in &self.areas {
            area.restore(doc);
        }
        self.fitted.restore(doc);
    }

    /// Scrolls boxes sideways that have their original width.
    pub fn slide(&self, doc: &mut BaseDocument, originals: &Originals) {
        self.fitted.slide(doc, originals);
    }

    /// Changes everything back. The page has to be laid out again afterwards.
    pub fn fold(&mut self, doc: &mut BaseDocument) {
        self.fitted.undo(doc);
        for (id, opened) in std::mem::take(&mut self.opened) {
            if doc.get_node(id).is_none() {
                continue;
            }
            doc.mutate().clear_attribute(id, name());
            if let Some(node) = doc.get_node_mut(id)
                && let Some(element) = node.element_data_mut()
            {
                element.style_attribute = opened.style;
                node.set_restyle_hint(RestyleHint::RESTYLE_STYLE_ATTRIBUTE);
            }
        }
    }

    /// Whether a box has its original width, or nothing if it would be no wider then.
    pub fn slider(&self, id: NodeId) -> Option<bool> {
        self.fitted.slider(id)
    }

    /// How tall the page wants a frame to be, if that is not how tall it is now. In pixels.
    pub fn frame_height(&self, id: NodeId) -> Option<f64> {
        self.frames.get(&id).copied()
    }

    fn open_all(
        &mut self,
        doc: &mut BaseDocument,
        frames: &FrameRows,
        refused: &HashSet<NodeId>,
        has_panes: bool,
    ) {
        if !has_panes {
            doc.isolate(&[]);
        }
        let mut cutting = Vec::new();
        for round in 0..MAX_ROUNDS {
            let mut areas = self.find(doc);
            loop {
                let is_pane = |area: &NodeId| self.is_pane(doc, *area, refused);
                let new: Vec<_> = areas.iter().copied().filter(is_pane).collect();
                if !has_panes || new.is_empty() {
                    break;
                }
                self.panes.extend(new);
                doc.isolate(&self.panes);
                areas = self.find(doc);
            }
            areas.retain(|id| !refused.contains(id) && can_open(doc, *id));
            let mut unfit = Vec::new();
            if round == 0 {
                unfit = self.find_frames(doc, frames);
                unfit.retain(|(id, _)| !refused.contains(id));
            }
            if areas.is_empty() && unfit.is_empty() {
                break;
            }
            if self.opened.is_empty() {
                self.height = paint::height(doc);
                cutting = find_cutting(doc);
            }
            for area in areas {
                let found = self.describe(doc, area);
                self.areas.extend(found);
                self.open(doc, area);
            }
            for (frame, more) in unfit {
                self.resize(doc, frame, more);
            }
            self.shrink_around_frames(doc);
            lay_out(doc);
            for _ in 0..MAX_DEPTH {
                if !self.stretch(doc) {
                    break;
                }
                lay_out(doc);
            }
            for _ in 0..MAX_DEPTH {
                if !self.keep_height(doc, &cutting) {
                    break;
                }
                lay_out(doc);
            }
        }
        for area in &mut self.areas {
            area.now = doc
                .get_node(area.id)
                .map_or(area.before, |node| place(doc, node).y0);
        }
        self.lost.retain_mut(|lost| {
            let frame = doc.get_node(lost.frame);
            frame.is_some_and(|frame| {
                lost.now = place(doc, frame).y0;
                is_in_flow(doc, frame, &self.areas)
            })
        });
    }

    /// The areas that scroll and have more in them than can be seen, except for those that are known.
    fn find(&self, doc: &BaseDocument) -> Vec<NodeId> {
        let mut areas = Vec::new();
        let root = doc.try_root_element().map(|root| root.id);
        let mut see = |node: &Node, sight: Sight| {
            let Sight::Box { place, clip, .. } = sight else {
                return;
            };
            let is_page = Some(node.id) == root || (tag(node) == "body" && node.parent == root);
            let seen = place.intersect(clip);
            if !is_page
                && !node.is_anonymous()
                && scrolls(node)
                && Control::of(node).is_none()
                && seen.width() >= 2.0 * CELL_W
                && seen.height() >= CELL_H / 2.0
                && is_too_small(node)
                && !self.panes.contains(&node.id)
                && !self.areas.iter().any(|area| area.id == node.id)
            {
                areas.push(node.id);
            }
        };
        look(doc, &mut see);
        for pane in self.panes.iter().filter_map(|id| doc.get_node(*id)) {
            look_through(doc, pane, &mut see);
        }
        areas
    }

    /// Whether an area should scroll by itself.
    fn is_pane(&self, doc: &BaseDocument, id: NodeId, refused: &HashSet<NodeId>) -> bool {
        /// Smaller ones show too little at once, in pixels.
        const SMALLEST: (f64, f64) = (10.0 * CELL_W, 4.0 * CELL_H);
        /// Some lists only make what can be seen, and leave room for this much more.
        const VIRTUAL: f64 = 2.0;
        let Some(node) = doc.get_node(id).filter(|_| self.panes.len() < MOST_PANES) else {
            return false;
        };
        let (place, length) = (place(doc, node), length(node));
        let (width, height) = (place.width(), place.height());
        let window = doc.viewport().window_size;
        let window = (f64::from(window.0), f64::from(window.1));
        if width < SMALLEST.0 || height < SMALLEST.1 {
            return false;
        }
        let is_tall = height >= window.1 / 2.0;
        let is_beside_text = is_tall && width <= window.0 / 2.0;
        let is_main = is_tall && width >= window.0 / 2.0;
        let is_wanted = is_beside_text || is_main || length > window.1 || refused.contains(&id);
        is_wanted
            && (length > height * VIRTUAL || has_more(doc, node))
            && !is_lifted(doc, &self.lifts, id)
            // What dialogs show at once cannot be missed, but there is not always room for that.
            && (refused.contains(&id) || !is_in_dialog(doc, node))
            && std::iter::once(node)
                .chain(shown_around(doc, id))
                .all(can_have_panes)
    }

    /// Finds the frames that are not as tall as what is in them, and how much taller they have to be.
    fn find_frames(&mut self, doc: &BaseDocument, frames: &FrameRows) -> Vec<(NodeId, f64)> {
        let mut unfit = Vec::new();
        for (id, rows) in frames {
            let Some(node) = doc.get_node(*id).filter(|node| is_frame(node)) else {
                continue;
            };
            if node.primary_styles().is_none() {
                continue;
            }
            let layout = node.unrounded_layout();
            let inset = layout.border + layout.padding;
            let height = f64::from(layout.size.height - inset.top - inset.bottom);
            self.frames.insert(*id, height);
            let more = *rows as f64 * CELL_H - height;
            if more.abs() >= 0.5 {
                unfit.push((*id, more));
            }
        }
        unfit
    }

    /// Makes a frame taller or shorter. Everything that it is in only grows along if it has to.
    fn resize(&mut self, doc: &mut BaseDocument, frame: NodeId, more: f64) {
        if more > 0.0 {
            if let Some(mut area) = self.describe(doc, frame) {
                area.hidden = more;
                // Its page scrolls, but not the element that scripts of the page around it know.
                area.is_main = false;
                self.areas.push(area);
            }
            self.open(doc, frame);
        }
        let Some(node) = doc.get_node(frame) else {
            return;
        };
        let place = place(doc, node);
        let least = height_in_style(node, place.height() + more);
        let style = node
            .element_data()
            .and_then(|it| it.style_attribute.clone());
        if more < 0.0 {
            self.lost.push(Lost {
                frame,
                now: place.y0,
                height: -more,
            });
        }
        let opened = self.opened.entry(frame).or_insert(Opened {
            place,
            style,
            least,
            top: None,
            is_item: false,
            has_rows: false,
            is_frame: true,
        });
        (opened.least, opened.is_frame) = (least, true);
        opened.mark(doc, frame);
    }

    /// What is around short frames does not have to be as tall as before, if other things in there have
    /// opened it.
    fn shrink_around_frames(&mut self, doc: &mut BaseDocument) {
        let mut shorter: HashMap<NodeId, f64> = HashMap::new();
        for lost in &self.lost {
            let mut next = doc.get_node(lost.frame).and_then(Node::containing_block);
            while let Some(node) = next.and_then(|id| doc.get_node(id)) {
                *shorter.entry(node.id).or_default() += lost.height;
                next = node.containing_block();
            }
        }
        for (id, height) in shorter {
            let Some((opened, node)) = self.opened.get_mut(&id).zip(doc.get_node(id)) else {
                continue;
            };
            opened.least = height_in_style(node, (opened.place.height() - height).max(0.0));
            opened.mark(doc, id);
        }
    }

    /// Notes where things are that got longer without scrolling, so that what comes after them can be
    /// found.
    fn add_moved(&mut self, doc: &mut BaseDocument) {
        if let Some(height) = self.fitted.height_before() {
            self.height = height;
        }
        for id in self.fitted.changed() {
            let Some((node, before)) = doc.get_node(id).zip(self.fitted.place_before(id)) else {
                continue;
            };
            if is_in_flow(doc, node, &self.areas) {
                self.moved.push(Moved {
                    before: before.y0,
                    now: place(doc, node).y0,
                });
            }
        }
    }

    fn describe(&self, doc: &mut BaseDocument, id: NodeId) -> Option<Area> {
        let node = doc.get_node(id)?;
        let place = place(doc, node);
        let mut outer = None;
        let mut is_stuck = false;
        let mut next = Some(node);
        while let Some(node) = next.filter(|_| outer.is_none()) {
            let position = node.primary_styles().map(|style| style.clone_position());
            is_stuck |= matches!(position, Some(Position::Fixed | Position::Sticky));
            next = node.containing_block().and_then(|id| doc.get_node(id));
            outer = next.and_then(|node| self.areas.iter().position(|area| area.id == node.id));
        }
        let mut before = place;
        let mut start = outer
            .and_then(|outer| doc.get_node(self.areas[outer].id))
            .map_or(0.0, |outer| self::place(doc, outer).y0);
        if let Some(place) = self.fitted.place_before(id) {
            let outer = outer.map(|outer| &self.areas[outer]);
            before = place;
            start = outer.map_or(0.0, |outer| {
                let place = self.fitted.place_before(outer.id);
                place.map_or(outer.before, |place| place.y0) - outer.scroll
            });
        }
        let window = doc.viewport().window_size;
        let hidden = f64::from(node.final_layout().scroll_height());
        let is_reversed = is_reversed(node);
        let scroll = node.scroll_offset().y + if is_reversed { hidden } else { 0.0 };
        if let Some(node) = doc.get_node_mut(id) {
            node.scroll_offset_mut().y = 0.0;
        }
        Some(Area {
            id,
            outer,
            before: before.y0 - start,
            now: place.y0,
            hidden,
            scroll,
            is_reversed,
            is_main: place.width() >= f64::from(window.0) / 2.0
                && place.height() >= f64::from(window.1) / 2.0,
            is_stuck,
            is_in_pane: around_box(doc, id).any(|node| node.flags.is_isolated()),
        })
    }

    /// Lets an area grow, and everything that it is in.
    fn open(&mut self, doc: &mut BaseDocument, area: NodeId) {
        let root = doc.try_root_element().map(|root| root.id);
        let mut next = Some(area);
        while let Some(node) = next.and_then(|id| doc.get_node(id)) {
            let id = node.id;
            next = node.containing_block();
            if self.panes.contains(&id) {
                break;
            }
            let Some(style) = node
                .primary_styles()
                .filter(|_| node.is_element() && !node.is_anonymous())
            else {
                continue;
            };
            let place = place(doc, node);
            let mut top = None;
            let around = next.and_then(|id| doc.get_node(id));
            if node.is_out_of_flow() {
                self.placed.push((id, area));
                let layout = node.unrounded_layout();
                let border = around.map_or(0.0, |around| around.unrounded_layout().border.top);
                top = Some(f64::from(layout.location.y - layout.margin.top - border));
                // What sticks out of the box around it, such as a menu, has never made that larger.
                let is_inside = style.clone_position() != Position::Fixed;
                let container = around.filter(|around| {
                    let end = self::place(doc, around).y1;
                    is_inside && Some(around.id) != root && place.y1 <= end + CELL_H / 2.0
                });
                next = container.map(|container| container.id);
                self.around.extend(next.map(|around| (id, around)));
            }
            let is_item = top.is_none() && around.is_some_and(stands_in_column);
            let least = height_in_style(node, place.height());
            drop(style);
            if self.opened.contains_key(&id) {
                // Everything around it is open too.
                break;
            }
            let style = node
                .element_data()
                .and_then(|it| it.style_attribute.clone());
            let opened = Opened {
                place,
                style,
                least,
                top,
                is_item,
                has_rows: false,
                is_frame: false,
            };
            opened.mark(doc, id);
            self.opened.insert(id, opened);
        }
    }

    /// Corrects what has not grown by itself. Tells whether there was anything.
    fn stretch(&mut self, doc: &mut BaseDocument) -> bool {
        let mut changed = HashSet::new();
        let height = |doc: &BaseDocument, id| {
            doc.get_node(id)
                .map_or(0.0, |node| f64::from(node.unrounded_layout().size.height))
        };
        for (inner, outer) in &self.around {
            let Some(before) = self.opened.get(inner).map(|it| it.place.height()) else {
                continue;
            };
            let more = height(doc, *inner) - before;
            let now = height(doc, *outer);
            if let Some(opened) = self.opened.get_mut(outer)
                && let wanted = opened.place.height() + more
                && now < wanted - 0.5
                && let Some(node) = doc.get_node(*outer)
            {
                opened.least = height_in_style(node, wanted);
                changed.insert(*outer);
            }
        }
        for area in &self.areas {
            let Some(node) = doc.get_node(area.id).filter(|node| is_too_small(node)) else {
                continue;
            };
            let is_grid = |node: &&Node| {
                let style = node.primary_styles();
                style.is_some_and(|style| style.clone_display().inside() == DisplayInside::Grid)
            };
            if let Some(grid) = shown_around(doc, node.id).find(is_grid)
                && let Some(opened) = self.opened.get_mut(&grid.id)
                && !opened.has_rows
            {
                opened.has_rows = true;
                changed.insert(grid.id);
            } else if let Some(opened) = self.opened.get_mut(&area.id) {
                // Something in it sticks out of a box that has a height of its own.
                opened.least = height_in_style(node, length(node));
                changed.insert(area.id);
            }
        }
        for id in &changed {
            if let Some(opened) = self.opened.get(id) {
                opened.mark(doc, *id);
            }
        }
        !changed.is_empty()
    }

    /// Makes boxes as tall as before that would cut more off now. They were as tall as something around them that
    /// is open, and has no height of its own any more. Tells whether there were any.
    fn keep_height(&mut self, doc: &mut BaseDocument, cutting: &[(NodeId, Rect)]) -> bool {
        let mut kept: Vec<NodeId> = Vec::new();
        for (id, place) in cutting {
            let Some(node) = doc.get_node(*id) else {
                continue;
            };
            let height = f64::from(node.unrounded_layout().size.height);
            if height > place.height() - CELL_H
                || !is_too_small(node)
                || self.opened.contains_key(id)
                // Those around it come first, and can be enough.
                || around_box(doc, *id).any(|around| kept.contains(&around.id))
            {
                continue;
            }
            let opened = Opened {
                place: *place,
                style: (node.element_data()).and_then(|it| it.style_attribute.clone()),
                least: height_in_style(node, place.height()),
                top: None,
                is_item: false,
                has_rows: false,
                is_frame: false,
            };
            opened.mark(doc, *id);
            self.opened.insert(*id, opened);
            kept.push(*id);
        }
        !kept.is_empty()
    }

    /// The areas in boxes that would hide something now that they have grown. Boxes with a place of
    /// their own do not move anything out of the way.
    fn covering(&self, doc: &BaseDocument) -> HashSet<NodeId> {
        let window = doc.viewport().window_size;
        let window = (f64::from(window.0), f64::from(window.1));
        let opened = self.placed.iter().filter_map(|(id, area)| {
            let before = self.opened.get(id)?.place;
            Some((*id, *area, before))
        });
        let fitted = self.fitted.placed().filter_map(|id| {
            let before = self.fitted.place_before(id)?;
            Some((id, id, before))
        });
        // Boxes that the user has opened go away again.
        let grown = opened.chain(fitted);
        let grown = grown.filter(|(id, ..)| !is_lifted(doc, &self.lifts, *id));
        let grown = grown.filter_map(|(id, area, before)| {
            // This is all that there is to see at first, whatever is behind it.
            let is_everything =
                before.width() >= window.0 * 0.9 && before.height() >= window.1 * 0.9;
            let mut place = place(doc, doc.get_node(id)?);
            place.y0 += before.height();
            (!is_everything && place.height() > CELL_H / 2.0).then_some((id, area, place))
        });
        let grown: Vec<_> = grown.collect();
        let mut covering = HashSet::new();
        if grown.is_empty() {
            return covering;
        }
        look_with(doc, &self.lifts, &mut |node, sight| {
            let Sight::Thing(thing) = sight else { return };
            for (id, area, place) in &grown {
                let both = thing.intersect(*place);
                if both.width() >= CELL_W / 2.0
                    && both.height() >= CELL_H / 2.0
                    && !covering.contains(area)
                    && node.id != *id
                    && !shown_around(doc, node.id).any(|around| around.id == *id)
                {
                    covering.insert(*area);
                }
            }
        });
        covering
    }
}

impl Area {
    /// Where the area has to be scrolled to, the way that scripts count it.
    pub fn offset(&self) -> f64 {
        self.scroll - if self.is_reversed { self.hidden } else { 0.0 }
    }

    /// Scrolls the area to where it was.
    pub fn restore(&self, doc: &mut BaseDocument) {
        if let Some(node) = doc.get_node(self.id) {
            let left = node.scroll_offset().x;
            doc.scroll_to(self.id, left, self.offset(), ScrollBehavior::Instant);
        }
    }
}

impl Opened {
    fn mark(&self, doc: &mut BaseDocument, id: NodeId) {
        let mut kinds = String::from("yes");
        if self.is_item {
            kinds.push_str(" item");
        }
        if self.has_rows {
            kinds.push_str(" rows");
        }
        if self.is_frame {
            kinds.push_str(" frame");
        }
        if let Some(top) = self.top {
            kinds.push_str(" placed");
            doc.set_style_property(id, "--ocelot-top", &format!("{top}px"));
        }
        doc.set_style_property(id, "--ocelot-least", &format!("{}px", self.least));
        doc.mutate().set_attribute(id, name(), &kinds);
    }
}

/// The boxes that cut off what is too tall for them, and where they are. The outer ones come first.
fn find_cutting(doc: &BaseDocument) -> Vec<(NodeId, Rect)> {
    let mut cutting = Vec::new();
    paint::look(doc, &mut |node, sight| {
        let style = node.primary_styles();
        if let Sight::Box { place, .. } = sight
            && place.height() >= 2.0 * CELL_H
            && style.is_some_and(|it| !matches!(it.get_box().overflow_y, Overflow::Visible))
            && !paint::is_page(doc, node)
        {
            cutting.push((node.id, place));
        }
    });
    cutting
}

/// Whether what comes after an element on the page has to make room for it, wherever that is.
pub fn is_in_flow(doc: &BaseDocument, node: &Node, areas: &[Area]) -> bool {
    let is_placed = |node: &Node| {
        let style = node.primary_styles();
        style.is_none_or(|style| {
            !matches!(
                style.clone_position(),
                Position::Static | Position::Relative
            )
        })
    };
    let is_open =
        |node: &Node| node.flags.is_isolated() || areas.iter().any(|area| area.id == node.id);
    let mut boxes = around_box(doc, node.id);
    boxes.all(|node| !is_placed(node) && !is_open(node))
}

/// The boxes that something is placed in, starting with its own.
pub fn around_box(doc: &BaseDocument, id: NodeId) -> impl Iterator<Item = &Node> {
    std::iter::successors(doc.get_node(id), |node| {
        node.containing_block().and_then(|id| doc.get_node(id))
    })
}

fn name() -> QualName {
    QualName::new(None, ns!(), FULL.into())
}

/// Whether all that is in an area can be shown at once, and there is something to read that cannot be seen without
/// that.
fn can_open(doc: &BaseDocument, area: NodeId) -> bool {
    doc.get_node(area)
        .is_some_and(|area| length(area) <= LONGEST && has_more(doc, area))
}

/// Whether an element is in a dialog or menu, which goes away again.
pub fn is_in_dialog(doc: &BaseDocument, node: &Node) -> bool {
    let is_dialog = |node: &Node| {
        let role = attr(node, "role").unwrap_or_default();
        let is_open = attr(node, "popover").is_some() || tag(node) == "dialog";
        is_open || matches!(role, "dialog" | "alertdialog" | "menu" | "listbox")
    };
    std::iter::once(node)
        .chain(shown_around(doc, node.id))
        .any(is_dialog)
}

/// Whether areas in an element can scroll by themselves. They cannot where all of it is drawn as a whole first.
pub fn can_have_panes(node: &Node) -> bool {
    let Some(style) = node.primary_styles() else {
        return true;
    };
    opacity_of(&style) >= 1.0
        && !has_mask(&style)
        && matches!(style.get_clip_path(), ClipPath::None)
        && !is_turned(node)
}

/// Whether an element has things below each other that share its height.
fn stands_in_column(outer: &Node) -> bool {
    outer.primary_styles().is_some_and(|style| {
        let direction = style.get_position().flex_direction;
        style.clone_display().inside() == DisplayInside::Flex
            && matches!(
                direction,
                FlexDirection::Column | FlexDirection::ColumnReverse
            )
    })
}

fn scrolls(node: &Node) -> bool {
    node.primary_styles().is_some_and(|style| {
        matches!(
            style.get_box().overflow_y,
            Overflow::Auto | Overflow::Scroll
        )
    })
}

fn is_too_small(node: &Node) -> bool {
    length(node) >= f64::from(node.final_layout().size.height) + CELL_H / 2.0
}

/// How tall an element is with all that is in it.
fn length(node: &Node) -> f64 {
    let (above, below) = reach(node);
    above + below
}

/// How far everything in an element goes up and down from its top edge.
pub fn reach(node: &Node) -> (f64, f64) {
    let all = node.scrollable_overflow();
    // This does not know about the element's own text.
    let text = text_place(node).map_or(0.0, |text| text.y1);
    let above = if is_reversed(node) { -all.y0 } else { 0.0 };
    (above.max(0.0), all.y1.max(text))
}

/// Whether an area starts with its end and scrolls up from there, like many chats.
fn is_reversed(area: &Node) -> bool {
    let overflow = area.final_layout().scrollable_overflow_rect;
    overflow.is_reversed().y
}

/// Whether something that can be read is only there after scrolling an area.
fn has_more(doc: &BaseDocument, area: &Node) -> bool {
    let size = area.unrounded_layout().size;
    let start = if is_reversed(area) { f64::MIN } else { 0.0 };
    let end = f64::from(size.height) + CELL_H / 4.0;
    let room = Rect::new(0.0, start, size.width.into(), f64::MAX);
    shown_inside(doc, area.id).any(|node| {
        let Some(style) = node.primary_styles() else {
            return false;
        };
        let size = node.unrounded_layout().size;
        let is_thing = is_picture(node) || is_frame(node) || Control::of(node).is_some();
        let thing = is_thing.then(|| Rect::new(0.0, 0.0, size.width.into(), size.height.into()));
        let is_visible =
            style.get_inherited_box().visibility == style::computed_values::visibility::T::Visible;
        text_place(node)
            .or(thing)
            .filter(|_| is_visible && node.id != area.id)
            .and_then(|thing| place_in(doc, node, thing, area))
            .is_some_and(|seen| {
                let seen = seen.intersect(room);
                let is_out = seen.y1 > end || seen.y0 < CELL_H / -4.0;
                seen.width() >= CELL_W / 2.0 && seen.height() >= CELL_H / 2.0 && is_out
            })
            || (node.id == area.id && text_place(node).is_some_and(|text| text.y1 > end))
    })
}

/// Where a part of an element is in the box of another one around it, as far as it can be seen.
/// Nothing if it is see-through or not placed in there.
pub fn place_in(doc: &BaseDocument, node: &Node, part: Rect, outer: &Node) -> Option<Rect> {
    let (mut part, mut node) = (part, node);
    loop {
        let style = node.primary_styles();
        if style.is_some_and(|style| opacity_of(&style) == 0.0) {
            return None;
        }
        part = part + border_box(node, Point::ZERO).origin().to_vec2();
        node = doc.get_node(node.containing_block()?)?;
        let scroll = scroll_of(node);
        part = part - scroll;
        if node.id == outer.id {
            // Its own scrolling does not matter here.
            return Some(part + scroll);
        }
        let style = node.primary_styles();
        if style.is_some_and(|style| !matches!(style.get_box().overflow_y, Overflow::Visible)) {
            part.y0 = part.y0.max(0.0);
            part.y1 = part.y1.min(node.unrounded_layout().size.height.into());
        }
    }
}

fn scroll_of(node: &Node) -> Vec2 {
    let scroll = node.scroll_offset();
    Vec2::new(scroll.x, scroll.y)
}

/// Where an element is on the page.
pub fn place(doc: &BaseDocument, node: &Node) -> Rect {
    let mut place = border_box(node, Point::ZERO);
    let mut outer = node.containing_block();
    while let Some(node) = outer.and_then(|id| doc.get_node(id)) {
        let scroll = scroll_of(node);
        place = place + border_box(node, Point::ZERO).origin().to_vec2() - scroll;
        outer = node.containing_block();
    }
    place
}

/// The height that styles have to ask for to make a box this tall.
pub fn height_in_style(node: &Node, height: f64) -> f64 {
    let is_whole = node
        .primary_styles()
        .is_some_and(|style| style.clone_box_sizing() == BoxSizing::BorderBox);
    if is_whole {
        return height;
    }
    let layout = node.unrounded_layout();
    let inset = layout.border + layout.padding;
    (height - f64::from(inset.top + inset.bottom)).max(0.0)
}
