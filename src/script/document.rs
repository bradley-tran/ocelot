//! The page as its scripts see it: every way in which they can look at it or change it.
//!
//! These are small steps that work on element ids. The rules of the web's own interfaces, such as
//! events and custom elements, are written in JavaScript on top of them, in the `web` folder.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use blitz_dom::node::{Attribute, ImageData};
use blitz_dom::{
    BaseDocument, BoundingRect, CopyStyleGetters, LocalName, Node, NodeData, NodeId, QualName,
    RegisterCustomPropertyResult, ScrollBehavior, ns, parse_media_query,
};
use blitz_traits::events::DomEventData;
use blitz_traits::net::Request;
use kurbo::{Affine, Vec2};
use rquickjs::{Array, Ctx, FromJs, Function, IntoJs, Object, Result, TypedArray, Value};
use style::computed_values::visibility::T as Visibility;
use style::computed_values::white_space_collapse::T as WhiteSpace;
use style::values::specified::box_::{Display, DisplayOutside};
use style::values::specified::ui::CursorKind;
use stylo_dom::ElementState;
use url::Url;

use crate::cell_font::{CELL_H, CELL_W};
use crate::charset::Charset;
use crate::dom::{DRAWN, around, attr, inside, shown_around, tag};
use crate::drawing::{Drawings, Memory, scale_in};
use crate::faults::{self, Group};
use crate::film::{Recipe, Reel};
use crate::fixes::Fixes;
use crate::forms::{self, Control, Entered, Entry};
use crate::formulas::{self, Drafts, TextWriter};
use crate::html;
use crate::overlays::{Lifts, Overlays};
use crate::page::{self, NO_TRANSITIONS, guarded, lay_out};
use crate::paint::{self, Form, Ground, Moves, Painting, Scripted, text_place};
use crate::panes::{Pane, follow};
use crate::pins;
use crate::prints::{Negatives, Tile};
use crate::reading::Reading;
use crate::sliders::Originals;
use crate::slots::{self, SHADOW, Slots};
use crate::states::{self, Places};
use crate::toggles::Said;
use crate::unfold::{FrameRows, Unfolded, place, reach};
use crate::wire::{Extent, FileWish, Pointed, Upload};

use super::canvas::Sheet;
use super::engine::bytes_of;
use super::excerpt::Excerpt;
use super::scroll::Areas;
use super::shapes::{self, Shapes};
use super::stage::Stage;

/// Names of elements that stand for other kinds of nodes, which Blitz does not have. No real
/// element can have a name like this.
pub const FRAGMENT: &str = "#document-fragment";
const DOCUMENT: &str = "#document";
/// Attributes that start like this are Ocelot's own, so scripts do not see them.
const OWN: &str = "ocelot-";

/// More than this at once can only be decoration.
const MAX_MOTIONS: usize = 1000;

/// An animation or a transition that has started or ended.
pub struct Motion {
    pub node: NodeId,
    /// What the event for it is called.
    pub kind: &'static str,
    /// The animation, or the property that has changed.
    pub name: String,
    pub seconds: f32,
    /// The part of the element that it belongs to, such as `::before`.
    pub pseudo: String,
}

pub struct Document {
    pub doc: BaseDocument,
    pub charset: Charset,
    pub entered: Entered,
    /// Where the user is.
    places: Places,
    /// Whether the styles know what has been entered.
    is_settled: bool,
    fixes: Fixes,
    /// The formulas that are shown until scripts have drawn them.
    drafts: Drafts,
    writer: TextWriter,
    /// Nodes that scripts must not come across. See [`SHADOW`].
    hidden: HashSet<NodeId>,
    /// What the components show.
    slots: Slots,
    /// Shadow trees that came with the HTML of the page. Scripts have not heard of them yet.
    new_trees: Vec<NodeId>,
    /// Boxes that were checked or cleared before they became part of the page.
    checks: HashMap<NodeId, bool>,
    /// Elements whose scripts wait for clicks.
    listening: HashSet<NodeId>,
    /// Nodes outside the page that scripts have made or taken out, with everything in them.
    loose: HashSet<NodeId>,
    /// How many of these there were after the last cleaning up.
    in_use: usize,
    /// What scripts have drawn on canvases.
    drawings: Drawings,
    /// The pictures in the last drawing of the page, if the terminal can draw them.
    negatives: Negatives,
    /// What is open for a drawing until [`Document::close`].
    unfolded: Option<Unfolded>,
    /// What the last drawing looked like from afar, and what it was on.
    last: Option<(Form, Ground)>,
    /// The rows that are up to date, if not all of the last drawing is. What is in the areas there is as well, as far
    /// as it can be seen.
    fresh: Option<Range<usize>>,
    /// Whether the user can see others now.
    pub shows_old: bool,
    /// Whether the next drawing has to have everything in it.
    pub needs_all: bool,
    /// The memory of everything that they have drawn, and how much of it was in use after the last
    /// cleaning up.
    memory: (Memory, usize),
    /// Whether one of them has changed that the user can see now, and whether another one has.
    has_new_drawing: bool,
    has_hidden_drawing: bool,
    /// Whether the last layout may be out of date.
    is_stale: bool,
    /// Whether the page has been laid out again since it was last corrected.
    needs_fixes: bool,
    /// What scripts have to learn about animations and transitions.
    motions: Vec<Motion>,
    /// How long the page is, if someone has asked since the last layout.
    height: Option<f64>,
    /// Whether anything but the drawings has changed since the page was last drawn.
    pub has_changed: bool,
    /// What has changed since the diary last asked. Often that is something about an element.
    changed: Option<(Option<NodeId>, String)>,
    /// Which row of the last drawing is at the top of the screen.
    row: usize,
    /// Which part of the page is on screen, in pixels.
    scroll: f64,
    /// Whether a script has moved the page to another part.
    has_scrolled: bool,
    /// The areas that are open in the last drawing.
    areas: Areas,
    /// Those that scroll by themselves in it.
    panes: Vec<Pane>,
    /// Whether boxes stay in sight while others scroll, see `pins.rs`.
    has_pins: bool,
    /// The ones that scripts have scrolled since.
    moved_panes: HashSet<NodeId>,
    /// The boxes that stay at their place in the window.
    overlays: Overlays,
    /// Whether the user wants to see only the article.
    pub reads: bool,
    /// The boxes that the user wants in their original width.
    originals: Originals,
    /// What the last drawing shows, and which parts of the page are in it if that is only the article.
    pub extent: Extent,
    excerpt: Option<Excerpt>,
    /// Whether the rows mean something else since the user has scrolled to `row`.
    has_other_rows: bool,
    /// How tall the content of its frames is.
    pub frame_rows: FrameRows,
    /// The pages that scripts have put in frames.
    frame_pages: HashMap<NodeId, String>,
    /// The frames that scripts wait for, although nobody can see them.
    awaited_frames: Vec<NodeId>,
    /// Which videos scripts have made silent, or not silent any more.
    silenced: HashMap<NodeId, bool>,
}

impl Document {
    pub fn new(
        doc: BaseDocument,
        (drafts, writer): (Drafts, TextWriter),
        charset: Charset,
        memory: Memory,
        has_pictures: bool,
    ) -> Self {
        let trees = slots::trees(&doc);
        Self {
            doc,
            charset,
            entered: Entered::default(),
            places: Places::default(),
            is_settled: false,
            fixes: Fixes::new(has_pictures),
            drafts,
            writer,
            hidden: trees.iter().copied().collect(),
            slots: Slots::default(),
            new_trees: trees,
            checks: HashMap::new(),
            listening: HashSet::new(),
            loose: HashSet::new(),
            in_use: 0,
            drawings: Drawings::new(),
            negatives: Negatives::default(),
            unfolded: None,
            last: None,
            fresh: None,
            shows_old: false,
            needs_all: false,
            memory: (memory, 0),
            has_new_drawing: false,
            has_hidden_drawing: false,
            is_stale: true,
            needs_fixes: true,
            motions: Vec::new(),
            height: None,
            has_changed: true,
            changed: None,
            row: 0,
            scroll: 0.0,
            has_scrolled: false,
            areas: Areas::default(),
            panes: Vec::new(),
            has_pins: false,
            moved_panes: HashSet::new(),
            overlays: Overlays::default(),
            reads: false,
            originals: Originals::new(),
            extent: Extent::Whole,
            excerpt: None,
            has_other_rows: false,
            frame_rows: FrameRows::default(),
            frame_pages: HashMap::new(),
            awaited_frames: Vec::new(),
            silenced: HashMap::new(),
        }
    }

    /// What to ask the server for to send a form with the given button, or without one.
    pub fn submission(
        &self,
        page: &str,
        (form, button): (Id, Id),
        entries: &Entries,
    ) -> Option<Request> {
        let page = Url::parse(page).ok()?;
        let button = Some(button.0).filter(|id| self.doc.get_node(*id).is_some());
        let page = (&page, self.charset);
        forms::send(&self.doc, page, form.0, button, &entries.0).ok()
    }

    pub fn file_wish(&self, field: Id) -> Option<FileWish> {
        self.doc.get_node(field.0).map(FileWish::of)
    }

    pub fn touch(&mut self) {
        self.touch_at(None, "something else");
    }

    /// The same after something has happened to an element, for example. What that was is only for people.
    pub fn touch_at(&mut self, node: Option<NodeId>, what: &str) {
        (self.is_stale, self.has_changed) = (true, true);
        self.height = None;
        self.changed = Some((node, what.to_owned()));
    }

    /// What has changed since this was last asked, if anything has.
    pub fn change(&mut self) -> Option<String> {
        let (node, what) = self.changed.take()?;
        let Some(node) = node else {
            return Some(format!("{what} changed"));
        };
        let mut nodes = std::iter::successors(self.doc.get_node(node), |node| {
            self.doc.get_node(node.parent?)
        });
        let element = nodes.find(|node| node.is_element());
        let name = element.map_or("something".into(), |node| {
            let id = attr(node, "id").map(|id| format!("#{id}"));
            let class = || attr(node, "class").map(|class| format!(".{}", class.trim()));
            let more = id.or_else(class).unwrap_or_default();
            format!("<{}>{}", tag(node), more.replace(char::is_whitespace, "."))
        });
        Some(format!("{what} of {name} changed"))
    }

    /// Notes that something has been entered, which most styles do not depend on.
    fn enter(&mut self) {
        self.has_changed = true;
        self.is_settled = false;
    }

    /// Notes that these nodes come or go.
    fn note_move(&mut self, parent: NodeId, nodes: &[NodeId]) {
        let doc = &self.doc;
        let holds = |id: NodeId| doc.get_node(id).is_some_and(states::matters_inside);
        let matters = |id: &NodeId| {
            let old = doc.get_node(*id).and_then(|node| node.parent);
            old.is_some_and(holds) || inside(doc, *id).any(states::matters)
        };
        if self.is_settled && (holds(parent) || nodes.iter().any(matters)) {
            self.is_settled = false;
        }
    }

    /// Notes that some states of elements are different now.
    fn note_states(&mut self, changed: ElementState) {
        if self.doc.style_depends_on_state(changed) {
            (self.is_stale, self.has_changed) = (true, true);
            self.height = None;
        }
    }

    /// Lets the styles know what has been entered and where the user is.
    pub fn settle(&mut self) {
        let mut changed = self.places.settle(&mut self.doc);
        // Looking at a long page takes a while, so this has to know when nothing can be different.
        if !self.is_settled || cfg!(debug_assertions) {
            let root = self.doc.root_node().id;
            let new = states::settle(&mut self.doc, &self.entered, root);
            debug_assert!(!self.is_settled || new.is_empty(), "missed {new:?}");
            changed |= new;
            self.is_settled = true;
        }
        self.note_states(changed);
    }

    /// Whether the page has the styles that it cannot be shown without.
    pub fn has_styles(&self) -> bool {
        !self.doc.has_pending_critical_resources()
    }

    /// Puts a page in a frame that scripts have made, or takes it out again.
    pub fn fill_frame(&mut self, frame: Id, page: Option<String>) {
        let has_changed = match page {
            Some(page) => self.frame_pages.insert(frame.0, page.clone()) != Some(page),
            None => self.frame_pages.remove(&frame.0).is_some(),
        };
        self.has_changed |= has_changed;
    }

    /// Lets a frame load that nobody can see, because a script waits for what it says.
    pub fn await_frame(&mut self, frame: Id) {
        let doc = &self.doc;
        let is_there = |id: &NodeId| {
            doc.get_node(*id)
                .is_some_and(|it| it.flags.is_in_document())
        };
        self.awaited_frames.retain(is_there);
        if !self.awaited_frames.contains(&frame.0) {
            self.awaited_frames.push(frame.0);
            self.has_changed = true;
        }
    }

    /// Learns how tall the content of its frames is.
    pub fn fit_frames(&mut self, rows: FrameRows) {
        if self.frame_rows != rows {
            self.frame_rows = rows;
            self.has_changed = true;
        }
    }

    /// Gives the page another address, without loading anything.
    pub fn change_address(&mut self, url: &str) {
        if Url::parse(url).is_ok() {
            self.doc.set_base_url(url);
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        page::resize(&mut self.doc, cols, rows);
        self.touch();
    }

    /// Makes styles and positions match what scripts have changed.
    fn lay_out(&mut self) {
        self.settle();
        if self.is_stale {
            self.needs_fixes = true;
            self.fill_slots();
            lay_out(&mut self.doc);
            // It does nothing while the page's own stylesheets are missing.
            self.is_stale = self.doc.is_render_blocked();
            self.notice_motions();
        }
    }

    /// Notes which animations and transitions the last layout has started. They have ended there as well
    /// if they ever do.
    fn notice_motions(&mut self) {
        while let Some(event) = self.doc.pop_pending_event() {
            let kind = event.data.name();
            let (name, seconds, pseudo) = match event.data {
                DomEventData::AnimationStart(motion)
                | DomEventData::AnimationEnd(motion)
                | DomEventData::AnimationCancel(motion) => (
                    motion.animation_name,
                    motion.elapsed_time,
                    motion.pseudo_element,
                ),
                DomEventData::TransitionRun(motion)
                | DomEventData::TransitionStart(motion)
                | DomEventData::TransitionEnd(motion) => (
                    motion.property_name,
                    motion.elapsed_time,
                    motion.pseudo_element,
                ),
                _ => continue,
            };
            if self.motions.len() < MAX_MOTIONS {
                self.motions.push(Motion {
                    node: event.target,
                    kind,
                    name,
                    seconds,
                    pseudo,
                });
            }
        }
    }

    pub fn take_motions(&mut self) -> Vec<Motion> {
        let mut motions = std::mem::take(&mut self.motions);
        motions.retain(|motion| self.doc.get_node(motion.node).is_some());
        motions
    }

    /// How long the page is, in pixels.
    fn height(&mut self) -> f64 {
        self.lay_out();
        *self.height.get_or_insert_with(|| paint::height(&self.doc))
    }

    /// Finds out where the components show what is in them.
    fn fill_slots(&mut self) {
        let roots = self.hidden.iter().copied();
        let is_root = |id: &NodeId| {
            self.doc
                .get_node(*id)
                .is_some_and(|node| tag(node) == SHADOW)
        };
        let roots: Vec<_> = roots.filter(is_root).collect();
        let (fixes, drafts, hidden) = (&self.fixes, &self.drafts, &self.hidden);
        let is_seen = |id| !fixes.is_added(id) && !drafts.is_added(id) && !hidden.contains(&id);
        self.slots.fill(&mut self.doc, roots.into_iter(), is_seen);
    }

    /// The elements and texts in the component around a shadow tree, each with the slot that it belongs in.
    fn places(&self, tree: NodeId) -> Vec<(NodeId, Option<NodeId>)> {
        slots::places(&self.doc, tree, |id| self.is_seen(id))
    }

    /// The title of the page for people. Scripts find the TeX of the formulas in it.
    pub fn title(&mut self) -> String {
        let title = self.doc.find_title_node().map(Node::text_content);
        let title = self.writer.title(&title.unwrap_or_default());
        title.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Draws the page. The drawing also has the corrections that pages without scripts get. Tells
    /// which row scripts want at the top of the screen, if they have scrolled. If `is_part` is set, only what the
    /// user can see is drawn, if that is enough. This needs a [`Document::close`] afterwards.
    pub fn paint(
        &mut self,
        ground: Ground,
        is_part: bool,
    ) -> std::result::Result<(Painting, Option<usize>), String> {
        let page = self;
        guarded(move || {
            page.drafts.check(&mut page.doc);
            page.settle();
            if page.is_stale {
                states::restyle(&mut page.doc);
            }
            page.lay_out();
            if std::mem::take(&mut page.needs_fixes) {
                page.fixes.apply(&mut page.doc);
            }
            page.is_stale = false;
            page.has_changed = false;
            (page.has_new_drawing, page.has_hidden_drawing) = (false, false);
            for drawing in page.drawings.values() {
                drawing.borrow_mut().is_new = false;
            }
            let reading = page.reads.then(|| Reading::new(&mut page.doc)).flatten();
            let lifts = if reading.is_some() {
                page.overlays.forget();
                Lifts::default()
            } else {
                page.find_overlays()
            };
            let has_panes = ground.has_panes && reading.is_none();
            page.has_pins = has_panes;
            let mut unfolded = Unfolded::with_panes(
                &mut page.doc,
                &page.frame_rows,
                lifts,
                &page.originals,
                has_panes,
            );
            let back = page.overlays.put(&page.doc, &mut unfolded);
            let mut clickable = HashSet::new();
            if let Some(root) = page.doc.try_root_element() {
                page.find_clickable(root, false, &mut clickable);
            }
            let is_clickable = |node: &Node| clickable.contains(&node.id);
            let scripted = Scripted {
                is_clickable: &is_clickable,
                drawings: &page.drawings,
                frames: &page.frame_pages,
                awaited: &page.awaited_frames,
                silenced: &page.silenced,
            };
            let (doc, entered) = (&page.doc, &page.entered);
            let draw =
                |part| paint::paint_rows(doc, entered, Some(scripted), &unfolded, ground, part);
            let part = (is_part && back.is_none() && reading.is_none())
                .then(|| page.rows_near(ground))
                .flatten();
            let mut painting = draw(part);
            if painting.part.is_some() {
                if !page.takes_part(&painting) {
                    painting = draw(None);
                } else if cfg!(debug_assertions) {
                    painting.check_part(&draw(None));
                }
            }
            let negatives = std::mem::take(&mut painting.negatives);
            match painting.part.is_some() {
                true => page.negatives.add(negatives),
                false => page.negatives = negatives,
            }
            let form = Form::of(&painting);
            if let Some((part, (last, _))) = painting.part.as_ref().zip(page.last.as_ref())
                && let Some(moves) = Moves::new(last, &form, part)
            {
                page.overlays.move_all(&moves);
            }
            page.last = Some((form, ground));
            page.fresh = (painting.part.as_ref()).and_then(|rows| rows.first().cloned());
            (page.shows_old, page.needs_all) = (false, false);
            for pane in &mut painting.panes {
                pane.is_moved = page.moved_panes.contains(&pane.node);
            }
            page.moved_panes.clear();
            page.panes.clone_from(&painting.panes);
            let extent = match reading {
                Some(_) => Extent::Article,
                None if page.reads => Extent::NoArticle,
                None => Extent::Whole,
            };
            page.has_other_rows |= extent.is_article() != page.extent.is_article();
            page.extent = extent;
            let row = if let Some(reading) = reading {
                unfolded.fold(&mut page.doc);
                reading.undo(&mut page.doc);
                lay_out(&mut page.doc);
                reading.restore(&mut page.doc);
                page.excerpt = Some(Excerpt::new(&page.doc, reading.article, &painting.rows));
                page.find_excerpt_row()
            } else {
                page.excerpt = None;
                let part = painting.part.as_deref();
                (page.overlays).remember(&page.doc, painting.own_rows(), part);
                let row = page.find_row(&unfolded, painting.height());
                page.unfolded = Some(unfolded);
                let row = row.or(back.map(|back| (back / CELL_H).round() as usize));
                if let Some(row) = row {
                    page.overlays.follow(&page.doc, row as f64 * CELL_H);
                    page.note_sight();
                }
                row
            };
            (painting, row)
        })
    }

    /// Changes everything back that was only different for the drawing. Scripts must not run before that, but whoever
    /// waits for the drawing does not need it.
    pub fn close(&mut self) -> std::result::Result<(), String> {
        guarded(|| {
            if let Some(mut unfolded) = self.unfolded.take() {
                unfolded.undo(&mut self.doc);
            }
            // Animations also start again when something was hidden for the drawing.
            while self.doc.pop_pending_event().is_some() {}
        })
    }

    /// How many rows the window has.
    fn window_rows(&self) -> usize {
        (f64::from(self.doc.viewport().window_size.1) / CELL_H).round() as usize
    }

    /// The rows that the user can see now or will soon, if it is enough to draw these again.
    fn rows_near(&self, ground: Ground) -> Option<Range<usize>> {
        /// How much longer a page has to be. Otherwise it takes more time to draw the rest later.
        const LONGER: usize = if cfg!(test) { 1 } else { 2 };
        let (form, _) = self.last.as_ref().filter(|(_, last)| *last == ground)?;
        let has_moved = self.has_scrolled || self.has_other_rows || self.excerpt.is_some();
        // A video can lie over much more than it did before.
        if has_moved || self.reads || self.needs_all || ground.playing.is_some() {
            return None;
        }
        let window = self.window_rows();
        let rows = self.row.saturating_sub(window / 2)..self.row + window + window / 2;
        (form.rows() > rows.len() * LONGER).then_some(rows)
    }

    /// Whether the rows of a drawing can be put into the last one, and have everything that the user sees then.
    fn takes_part(&self, painting: &Painting) -> bool {
        let Some(((last, _), rows)) = self.last.as_ref().zip(painting.part.as_ref()) else {
            return false;
        };
        let form = Form::of(painting);
        if !last.fits(&form) {
            return false;
        }
        if self.row == 0 || Moves::new(last, &form, rows).is_none() {
            return true;
        }
        // The screen stays at what it shows if there is something new above.
        let (old, new) = (0..last.page_rows(), 0..form.page_rows());
        let starts = (self.overlays.rows(), &painting.rows[..]);
        let row = follow((starts.0, &old), (starts.1, &new), self.row, true);
        let end = (row + self.window_rows()).min(new.end);
        rows[0].start <= row && end <= rows[0].end
    }

    /// Whether parts of the last drawing are out of date that the user cannot see.
    pub fn is_partial(&self) -> bool {
        self.fresh.is_some()
    }

    /// Finds out whether the user can see something that is out of date.
    fn note_sight(&mut self) {
        let rows = self.row..self.row + self.window_rows();
        let fresh = self.fresh.as_ref();
        self.shows_old |= fresh.is_some_and(|it| rows.start < it.start || rows.end > it.end);
    }

    /// The pixels of a part of a picture that the page has shown.
    pub fn develop(&self, tile: Tile) -> Vec<u8> {
        self.negatives.develop(tile, Some(&self.drawings))
    }

    /// What is needed to work out how a picture moves that the page has shown.
    pub fn recipe(&self, reel: Reel) -> Option<Recipe> {
        self.negatives.recipe(reel)
    }

    /// Finds the boxes that stay at their place in the window.
    fn find_overlays(&mut self) -> Lifts {
        let wanted = self.wanted_row();
        // This is still a row of the article if that was shown until now.
        let row = self.excerpt.as_ref().map_or(self.row, |_| wanted);
        let [top, wanted] = [row, wanted].map(|row| row as f64 * CELL_H);
        let moved = self.has_scrolled.then_some(wanted - top);
        self.overlays.find(&self.doc, top, moved)
    }

    /// Notes that the user does something with an element.
    pub fn note_use(&mut self, node: NodeId) {
        let rect = self.rect_list(Id(node), |doc| {
            doc.get_client_bounding_rect(node).into_iter().collect()
        });
        let used = rect.get(1).map(|place| (node, *place));
        let top = self.row as f64 * CELL_H;
        self.overlays.touch(&self.doc, top, used);
    }

    /// Finds the element that the mouse is on, and where that is in the window. It counts as that for the styles.
    pub fn point(&mut self, place: Option<Pointed>) -> Option<(NodeId, f64, f64)> {
        let found = place.and_then(|place| {
            let x = (place.col as f64 + 0.5) * CELL_W;
            let y = (place.row as f64 - self.row as f64 + 0.5) * CELL_H;
            // The rows of an article are not those of its page.
            let hit = match self.excerpt {
                Some(_) => None,
                None => self.at_point(x, y),
            };
            // Cells are not as exact as pixels, so what the user sees there counts.
            let is_in = |node| {
                hit.filter(|hit| {
                    *hit == node || shown_around(&self.doc, *hit).any(|it| it.id == node)
                })
            };
            let node = match place.node.filter(|node| self.node(Id(*node)).is_some()) {
                Some(node) => is_in(node).unwrap_or(node),
                None => hit?,
            };
            Some((node, x, y))
        });
        if self.doc.hover_on(found.map(|(node, ..)| node)) {
            self.note_states(ElementState::HOVER);
        }
        found
    }

    /// The element at a place in the window.
    fn at_point(&mut self, x: f64, y: f64) -> Option<NodeId> {
        self.lay_out();
        let found = self.in_window(|doc| doc.element_from_point(x as f32, y as f32));
        let mut found = std::iter::successors(found, |id| self.doc.get_node(*id)?.parent);
        found.find(|id| self.is_seen(*id))
    }

    /// Which row of the last drawing is at the top of the screen when the page is scrolled as it is now.
    fn wanted_row(&self) -> usize {
        (self.areas.find(self.scroll) / CELL_H).round() as usize
    }

    /// Which row of a new drawing scripts want at the top of the screen, if they have scrolled.
    fn find_row(&mut self, unfolded: &Unfolded, rows: usize) -> Option<usize> {
        let window = f64::from(self.doc.viewport().window_size.1);
        let height = unfolded
            .own_height
            .map(|height| (height / CELL_H).ceil() * CELL_H);
        let height = height.unwrap_or(rows as f64 * CELL_H);
        let areas = Areas::new(unfolded, height, window);
        let last = std::mem::replace(&mut self.areas, areas);
        let has_scrolled = std::mem::take(&mut self.has_scrolled);
        if self.has_other_rows && !has_scrolled {
            // The user has scrolled these in the article, and Ocelot finds the row for that. Until then, this
            // is about where it is.
            self.row = self.wanted_row();
            return None;
        }
        let top = self.row as f64 * CELL_H;
        let wanted = self.areas.find_moved(&last, top, self.scroll);
        let wanted = wanted.or_else(|| has_scrolled.then(|| self.areas.find(self.scroll)));
        let row = wanted.map(|wanted| (wanted / CELL_H).round() as usize)?;
        self.row = row;
        Some(row)
    }

    /// The same for a drawing of the article only.
    fn find_excerpt_row(&mut self) -> Option<usize> {
        let has_scrolled = std::mem::take(&mut self.has_scrolled);
        let excerpt = self.excerpt.as_ref().filter(|_| has_scrolled)?;
        let article = excerpt.article;
        let mut top = self.scroll;
        for area in self.scrollers(article) {
            let area = self.doc.get_node(area)?;
            top = top.max(place(&self.doc, area).y0);
        }
        self.row = self.excerpt.as_ref()?.row_at(&self.doc, top)?;
        Some(self.row)
    }

    /// Scrolls to a row of the last drawing, as the user has done. Gives the areas that have scrolled
    /// with it, and whether the page has.
    pub fn follow(&mut self, row: usize) -> Option<(Vec<NodeId>, bool)> {
        let has_other_rows = std::mem::take(&mut self.has_other_rows);
        if std::mem::replace(&mut self.row, row) == row && !has_other_rows {
            // The user has gone where scripts wanted, which they know.
            return None;
        }
        self.note_sight();
        self.overlays.leave(row as f64 * CELL_H);
        self.has_new_drawing |= self.has_hidden_drawing;
        self.lay_out();
        let before = self.scroll;
        let mut moved = Vec::new();
        if let Some(excerpt) = &self.excerpt {
            if let Some((node, place)) = excerpt.place_of(&self.doc, row) {
                moved = self.scroll_up_to(node, place);
            }
            return Some((moved, self.scroll != before));
        }
        self.scroll = self.areas.follow(row as f64 * CELL_H);
        for area in &self.areas.list {
            let offset =
                |doc: &BaseDocument| doc.get_node(area.id).map(|node| *node.scroll_offset());
            let before = offset(&self.doc);
            area.restore(&mut self.doc);
            if offset(&self.doc) != before {
                moved.push(area.id);
            }
        }
        Some((moved, self.scroll != before))
    }

    /// Scrolls an area that does so by itself to one of its rows, as the user has done. Tells whether that has moved
    /// it.
    pub fn follow_pane(&mut self, node: NodeId, row: usize, is_end: bool) -> bool {
        if let Some(pane) = self.panes.iter_mut().find(|pane| pane.node == node) {
            pane.scroll = row.min(pane.last());
            self.shows_old |= self.fresh.is_some();
        }
        self.has_new_drawing |= self.has_hidden_drawing;
        self.lay_out();
        let Some(area) = self
            .doc
            .get_node(node)
            .filter(|it| it.is_scroll_container())
        else {
            return false;
        };
        let (above, _) = reach(area);
        let before = *area.scroll_offset();
        // What is there does not always end with a whole row.
        let wanted = match is_end {
            true => f64::MAX,
            false => (row as f64 - (above / CELL_H).ceil()) * CELL_H,
        };
        if !is_end && ((before.y / CELL_H).round() * CELL_H - wanted).abs() < 1.0 {
            // Scripts have put it between two rows.
            return false;
        }
        self.doc
            .scroll_to(node, before.x, wanted, ScrollBehavior::Instant);
        self.doc
            .get_node(node)
            .is_some_and(|area| *area.scroll_offset() != before)
    }

    /// Shows a box in its original width in the next drawing, or no longer.
    pub fn widen(&mut self, node: NodeId, is_wide: bool) {
        self.originals.remove(&node);
        if is_wide && let Some(area) = self.doc.get_node(node) {
            let col = (area.scroll_offset().x / CELL_W).round().max(0.0);
            self.originals.insert(node, col as usize);
        }
        self.has_changed = true;
    }

    /// Scrolls such a box sideways. Tells whether scripts can notice that.
    pub fn slide(&mut self, node: NodeId, col: usize) -> bool {
        let Some(wanted) = self.originals.get_mut(&node) else {
            return false;
        };
        *wanted = col;
        self.has_changed = true;
        self.lay_out();
        let area = self.doc.get_node(node);
        let Some(area) = area.filter(|area| area.is_scroll_container()) else {
            return false;
        };
        let before = *area.scroll_offset();
        let left = col as f64 * CELL_W;
        self.doc
            .scroll_to(node, left, before.y, ScrollBehavior::Instant);
        let area = self.doc.get_node(node);
        area.is_some_and(|area| *area.scroll_offset() != before)
    }

    /// Scrolls the page and the areas around an element so that a place in it is as far up as it can be.
    /// Gives the areas that have moved.
    fn scroll_up_to(&mut self, node: NodeId, mut top: f64) -> Vec<NodeId> {
        let mut moved = Vec::new();
        for id in self.scrollers(node) {
            let Some(area) = self.doc.get_node(id) else {
                continue;
            };
            let (start, before) = (place(&self.doc, area).y0, *area.scroll_offset());
            let wanted = before.y + top - start;
            self.doc
                .scroll_to(id, before.x, wanted, ScrollBehavior::Instant);
            let now = self.doc.get_node(id).map(|area| *area.scroll_offset());
            if let Some(now) = now.filter(|now| *now != before) {
                top -= now.y - before.y;
                moved.push(id);
            }
        }
        let window = f64::from(self.doc.viewport().window_size.1);
        self.scroll = top.min(self.height() - window).max(0.0);
        moved
    }

    /// The areas around an element that scroll by themselves, starting with the closest one.
    fn scrollers(&mut self, node: NodeId) -> Vec<NodeId> {
        let first = self.scroller(Id(node));
        std::iter::successors(first, |id| self.scroller(Id(*id))).collect()
    }

    /// Collects the elements that do something when they are picked because of the page's scripts.
    /// Gives how many things inside the given one can be picked.
    fn find_clickable(&self, node: &Node, in_hand: bool, found: &mut HashSet<NodeId>) -> usize {
        /// A list or a whole app often has one listener for everything in it. Picking the list
        /// itself does nothing then.
        const FEW: usize = 3;
        let cursor = node.primary_styles();
        let has_hand = cursor
            .is_some_and(|style| style.get_inherited_ui().cursor.keyword == CursorKind::Pointer);
        let children = self.doc.shown_children(node).iter();
        let children = children.filter_map(|id| self.doc.get_node(*id));
        let mut inner = 0;
        for child in children.filter(|child| child.is_element()) {
            inner += self.find_clickable(child, has_hand, found);
        }
        let can_listen = || can_listen(node) && !forms::is_disabled(&self.doc, node);
        let is_wanted = is_scripted_control(node)
            || (inner <= FEW && self.listening.contains(&node.id) && can_listen())
            // The hand is inherited, so what the page means is the outermost element that has it.
            || (inner == 0 && has_hand && !in_hand && can_listen());
        if is_wanted && tag(node) == "slot" {
            found.extend(self.shown_in(node));
        } else if is_wanted {
            found.insert(node.id);
        }
        let is_control = Control::of(node).is_some() || tag(node) == "a";
        inner + usize::from(is_wanted || is_control)
    }

    /// What the user picks in a slot: the elements that are shown there. Only texts belong to the slot itself.
    fn shown_in(&self, slot: &Node) -> Vec<NodeId> {
        let children = self.doc.shown_children(slot).iter();
        let children = children.filter_map(|id| self.doc.get_node(*id));
        let elements = children.flat_map(|child| match tag(child) {
            "slot" => self.shown_in(child),
            _ if child.is_element() => vec![child.id],
            _ => vec![slot.id],
        });
        elements.collect()
    }

    fn is_seen(&self, node: NodeId) -> bool {
        !self.fixes.is_added(node) && !self.drafts.is_added(node) && !self.hidden.contains(&node)
    }

    fn node(&self, id: Id) -> Option<&Node> {
        self.doc.get_node(id.0)
    }

    /// The shadow tree that a node is in, if it is in one.
    fn shadow_of(&self, node: NodeId) -> Option<NodeId> {
        if self.hidden.is_empty() {
            return None;
        }
        let mut around = around(&self.doc, node);
        around.find(|node| tag(node) == SHADOW).map(|node| node.id)
    }

    /// Whether a search from the first node may come across the second one. What is inside a shadow
    /// tree is only found from there. Formulas that the page keeps are not found at all, because MathJax
    /// would draw them once more.
    fn may_find(&self, from: NodeId, found: NodeId) -> bool {
        let node = self.doc.get_node(found);
        if node.is_some_and(|node| attr(node, formulas::WRITTEN).is_some()) {
            return false;
        }
        let is_shadow = self
            .doc
            .get_node(from)
            .is_some_and(|node| tag(node) == SHADOW);
        let tree = if is_shadow {
            Some(from)
        } else {
            self.shadow_of(from)
        };
        self.is_seen(found) && self.shadow_of(found) == tree
    }

    fn find_all(&mut self, from: Id, selector: &str) -> Option<Vec<NodeId>> {
        let mut found = self.select(from, selector, |doc, id, selector| {
            Some(doc.query_selector_all_in(id, selector).ok()?.to_vec())
        })?;
        found.retain(|node| self.may_find(from.0, *node));
        Some(found)
    }

    /// The outermost node of the tree that a node is in.
    fn top(&self, id: NodeId) -> NodeId {
        around(&self.doc, id).last().map_or(id, |node| node.id)
    }

    fn is_shown(&self, id: NodeId) -> bool {
        let node = self.doc.get_node(id);
        node.is_some_and(|node| node.flags.is_in_document())
    }

    /// Whether an element takes part in the layout.
    fn has_box(&self, id: NodeId) -> bool {
        let is_laid_out = |node: &Node| {
            let display = node.primary_styles().map(|style| style.clone_display());
            display.is_some_and(|display| !display.is_none())
        };
        self.is_shown(id)
            && self.doc.get_node(id).is_some_and(is_laid_out)
            && around(&self.doc, id)
                .filter(|node| node.is_element())
                .all(is_laid_out)
    }

    fn children(&self, id: Id) -> impl Iterator<Item = NodeId> + '_ {
        let children = self.node(id).map_or(&[][..], |node| &node.children[..]);
        children.iter().copied().filter(|id| self.is_seen(*id))
    }

    fn beside(&self, id: Id, step: isize) -> Option<NodeId> {
        let siblings = &self.doc.get_node(self.node(id)?.parent?)?.children;
        let mut at = siblings.iter().position(|sibling| *sibling == id.0)?;
        loop {
            at = at.checked_add_signed(step)?;
            let sibling = *siblings.get(at)?;
            if self.is_seen(sibling) {
                return Some(sibling);
            }
        }
    }

    fn create_element(&mut self, name: &str, space: &str) -> NodeId {
        let space = match space {
            "" | "http://www.w3.org/1999/xhtml" => ns!(html),
            other => other.into(),
        };
        let name = QualName::new(None, space, LocalName::from(name));
        let new = self.doc.mutate().create_element(name, Vec::new());
        self.loosen(new)
    }

    /// Remembers that a node is not part of the page.
    fn loosen(&mut self, id: NodeId) -> NodeId {
        self.loose.insert(id);
        id
    }

    /// Whether there are enough nodes outside the page to look for ones that nobody needs.
    pub fn needs_sweep(&self) -> bool {
        // Canvases are nodes too, and a few large ones need more than many other nodes.
        const MUCH: usize = 64 << 20;
        let (memory, in_use) = &self.memory;
        self.loose.len() > self.in_use * 2 + 5_000 || memory.used() > in_use * 2 + MUCH
    }

    /// Notices what scripts have drawn. Tells whether the user can see any of it.
    pub fn notice_drawings(&mut self) -> bool {
        // The user can scroll before the next drawing is there.
        let rows = f64::from(self.doc.viewport().window_size.1) / CELL_H;
        let near = |start: i64| {
            let mut panes = self.panes.iter();
            let pane = panes.find(|pane| pane.rows.contains(&usize::try_from(start).unwrap_or(0)));
            let top = pane.map_or(self.row, |pane| pane.rows.start + pane.scroll);
            let (top, rows) = (top as i64, rows as i64);
            top - rows..top + rows * 2
        };
        let mut is_seen = false;
        for (id, drawing) in &self.drawings {
            let mut drawing = drawing.borrow_mut();
            if !std::mem::take(&mut drawing.is_new) || !self.is_shown(*id) {
                continue;
            }
            // If it has not been shown yet, nobody knows where it will be.
            let is_near = drawing.rows.get().is_none_or(|(start, end)| {
                let near = near(start);
                start < near.end && end > near.start
            });
            is_seen |= is_near;
            self.has_hidden_drawing |= !is_near;
        }
        self.has_new_drawing |= is_seen;
        is_seen
    }

    /// Whether there are this many words in the page, no matter if one can see them.
    pub fn has_words(&self, count: usize) -> bool {
        const NO_TEXT: [&str; 5] = ["head", "script", "style", "noscript", "template"];
        let mut left = count;
        let mut nodes: Vec<_> = self.doc.try_root_element().into_iter().collect();
        while let Some(node) = nodes.pop() {
            match &node.data {
                NodeData::Text(text) => {
                    left = left.saturating_sub(text.content.split_whitespace().take(left).count());
                }
                _ if NO_TEXT.contains(&tag(node)) => {}
                _ => nodes.extend(node.children.iter().filter_map(|id| self.doc.get_node(*id))),
            }
            if left == 0 {
                return true;
            }
        }
        false
    }

    /// Whether the user may be looking at something that is out of date.
    pub fn is_new(&self) -> bool {
        self.has_changed || self.has_new_drawing || self.shows_old || self.needs_all
    }

    /// What a canvas shows. It is empty at first.
    pub fn add_drawing(&mut self, id: Id, sheet: &Sheet) {
        if self.node(id).is_some() {
            self.set_attr(id, DRAWN, "");
            self.drawings.insert(id.0, sheet.0.clone());
        }
    }

    /// The picture that an element shows, once it has been loaded.
    pub fn image(&self, id: Id) -> Option<&ImageData> {
        self.node(id).and_then(Node::element_data)?.image_data()
    }

    /// Finds out how large the pixels of a canvas are shown.
    fn find_scale(&mut self, id: Id) {
        if !self.drawings.contains_key(&id.0) || !self.is_shown(id.0) {
            return;
        }
        self.lay_out();
        if let Some(node) = self.node(id).filter(|_| self.has_box(id.0))
            && let Some(drawing) = self.drawings.get(&id.0)
        {
            let layout = node.unrounded_layout();
            let inset = layout.border + layout.padding;
            let shown = kurbo::Size::new(
                (layout.size.width - inset.left - inset.right).into(),
                (layout.size.height - inset.top - inset.bottom).into(),
            );
            let drawing = drawing.borrow();
            drawing.scale.set(scale_in(&drawing, shown));
        }
    }

    fn insert(&mut self, parent: Id, nodes: Vec<NodeId>, before: Id) {
        if self.node(parent).is_none() || nodes.iter().any(|id| self.doc.get_node(*id).is_none()) {
            return;
        }
        let shows = self.is_shown(parent.0) || nodes.iter().any(|id| self.is_shown(*id));
        let anchor = self.node(before).filter(|n| n.parent == Some(parent.0));
        let anchor = anchor.map(|node| node.id);
        if shows {
            self.note_move(parent.0, &nodes);
        }
        let mut mutator = self.doc.mutate();
        match anchor {
            Some(anchor) => mutator.insert_nodes_before(anchor, &nodes),
            None => mutator.append_children(parent.0, &nodes),
        }
        drop(mutator);
        for node in &nodes {
            self.loose.remove(node);
        }
        if shows {
            self.touch_at(Some(parent.0), "the content");
            // Blitz reads the state of new boxes from their attributes.
            let checks = std::mem::take(&mut self.checks);
            for (id, checked) in checks {
                if self.is_shown(id) {
                    forms::set_checked(&mut self.doc, id, checked);
                } else if self.doc.get_node(id).is_some() {
                    self.checks.insert(id, checked);
                }
            }
        }
    }

    fn remove(&mut self, id: NodeId) {
        if self.is_shown(id) {
            let parent = self.doc.get_node(id).and_then(|node| node.parent);
            self.touch_at(parent, "the content");
            self.note_move(NodeId::default(), &[id]);
        }
        if self.doc.get_node(id).is_some() {
            self.doc.mutate().remove_node(id);
            self.loosen(id);
        }
    }

    /// Takes everything out of an element. Scripts may still have a use for it.
    fn clear(&mut self, id: Id) {
        let children = self.children(id).collect::<Vec<_>>();
        for child in children {
            self.remove(child);
        }
    }

    fn set_text(&mut self, id: Id, text: &str) {
        let Some(node) = self.node(id) else { return };
        if matches!(node.data, NodeData::Text(_) | NodeData::Comment { .. }) {
            self.doc.mutate().set_node_text(id.0, text);
        } else {
            self.clear(id);
            if !text.is_empty() {
                let text = self.doc.create_text_node(text);
                self.doc.mutate().append_children(id.0, &[text]);
            }
        }
        if self.is_shown(id.0) {
            self.touch_at(Some(id.0), "the text");
            let parent = self.doc.get_node(id.0).and_then(|node| node.parent);
            self.note_move(id.0, &[]);
            self.note_move(parent.unwrap_or_default(), &[]);
        }
    }

    fn set_html(&mut self, id: Id, html: &str, has_trees: bool) {
        self.clear(id);
        let Some(node) = self.node(id) else { return };
        // What a component shows stays when its content is replaced.
        let old = node.children.iter().filter(|id| !self.hidden.contains(id));
        let old: Vec<_> = old.copied().collect();
        let mut mutator = self.doc.mutate();
        for child in old {
            mutator.remove_and_drop_node(child);
        }
        let trees = html::read_part(&mut mutator, id.0, html, has_trees);
        self.hidden.extend(&trees);
        self.new_trees.extend(trees);
        // What is inside a template is kept apart from the page.
        if mutator
            .element_name(id.0)
            .is_some_and(|n| &*n.local == "template")
        {
            let contents = mutator.template_contents(id.0);
            let old = mutator.child_ids(contents);
            for child in &old {
                mutator.remove_node(*child);
            }
            let new = mutator.child_ids(id.0);
            mutator.append_children(contents, &new);
            drop(mutator);
            self.loose.extend(old);
        } else {
            drop(mutator);
        }
        if self.is_shown(id.0) {
            self.touch_at(Some(id.0), "the content");
            self.note_move(id.0, &[id.0]);
        }
    }

    fn copy(&mut self, id: NodeId, is_deep: bool) -> Option<NodeId> {
        let node = self.doc.get_node(id)?;
        let children = node.children.clone();
        let (new, contents) = match &node.data {
            NodeData::Text(text) => {
                let text = text.content.clone();
                (self.doc.create_text_node(&text), None)
            }
            NodeData::Comment { contents } => {
                let contents = contents.clone();
                (self.doc.mutate().create_comment_node(&contents), None)
            }
            NodeData::Element(element) => {
                let (name, attrs) = (element.name.clone(), element.attrs().to_vec());
                let contents = element.template_contents;
                (self.doc.mutate().create_element(name, attrs), contents)
            }
            _ => return None,
        };
        if let Some(node) = self.doc.get_node(id)
            && let Some(text) = self.entered.changed_text(node)
        {
            self.entered.set_text(new, text);
        }
        // Shadow trees are only copied if they say so.
        let trees = children.iter().filter(|id| {
            let node = self.doc.get_node(**id).filter(|node| tag(node) == SHADOW);
            node.is_some_and(|node| attr(node, "shadowrootclonable").is_some())
        });
        for tree in trees.copied().collect::<Vec<_>>() {
            if let Some(tree) = self.copy(tree, true) {
                self.doc.mutate().append_children(new, &[tree]);
                self.hidden.insert(tree);
                self.new_trees.push(tree);
            }
        }
        if is_deep {
            let copy_all = |page: &mut Self, children: Vec<NodeId>, into: NodeId| {
                let copies = children.into_iter().filter(|id| page.is_seen(*id));
                let copies: Vec<_> = copies.collect();
                let copies = copies.into_iter().filter_map(|id| page.copy(id, true));
                let copies: Vec<_> = copies.collect();
                page.doc.mutate().append_children(into, &copies);
            };
            copy_all(self, children.to_vec(), new);
            if let Some(contents) = contents {
                let children = self.doc.get_node(contents)?.children.to_vec();
                let into = self.doc.mutate().template_contents(new);
                copy_all(self, children, into);
            }
        }
        Some(new)
    }

    fn set_attr(&mut self, id: Id, attr: &str, value: &str) {
        let Some(node) = self.node(id) else { return };
        let is_box = tag(node) == "input" && attr == "checked";
        let is_same = crate::dom::attr(node, attr) == Some(value);
        let name = find_attr(node, attr).map_or_else(|| attr_name(attr), |old| old.name.clone());
        self.doc.mutate().set_attribute(id.0, name, value);
        if is_box {
            forms::set_checked(&mut self.doc, id.0, true);
        }
        // Some scripts do this all the time.
        if !is_same || is_box {
            self.note_attr(id.0, attr);
        }
    }

    /// Notes that an attribute has changed.
    fn note_attr(&mut self, id: NodeId, name: &str) {
        if self.is_shown(id) {
            self.touch_at(Some(id), name);
            let node = self.doc.get_node(id);
            let matters = node.is_some_and(|node| states::matters_as_attr(node, name));
            self.is_settled &= !matters;
        }
    }

    fn remove_attr(&mut self, id: Id, name: &str) {
        let Some(old) = self.node(id).and_then(|node| find_attr(node, name)) else {
            return;
        };
        let name = old.name.clone();
        let attr = name.local.to_string();
        self.note_attr(id.0, &attr);
        self.doc.mutate().clear_attribute(id.0, name);
    }

    fn set_state(&mut self, id: Id, state: ElementState, is_on: bool) {
        let now = if is_on { state } else { ElementState::empty() };
        let changed = self.doc.set_states(id.0, state, now);
        self.note_states(changed);
    }

    /// Runs a query from an element. Gives nothing if the selector is not valid.
    fn select<T>(
        &mut self,
        id: Id,
        selector: &str,
        query: impl Fn(&BaseDocument, NodeId, &str) -> Option<T>,
    ) -> Option<T> {
        self.node(id)?;
        if selector.contains(":focus") {
            let changed = self.places.settle(&mut self.doc);
            self.note_states(changed);
        }
        if states::asks_for_states(selector) {
            self.settle();
            if !self.is_shown(id.0) {
                let top = self.top(id.0);
                states::settle(&mut self.doc, &self.entered, top);
            }
        }
        if !selector.contains(":scope") {
            return query(&self.doc, id.0, selector);
        }
        // Blitz takes `:scope` for the whole page, so mark the element that is meant instead.
        const MARK: &str = "ocelot-scope";
        let mark = |doc: &mut BaseDocument, is_on: bool| {
            let element = doc.get_node_mut(id.0).and_then(Node::element_data_mut);
            if let Some(element) = element {
                element.attrs.retain(|attr| &*attr.name.local != MARK);
                if is_on {
                    element.attrs.push(Attribute {
                        name: attr_name(MARK),
                        value: String::new(),
                    });
                }
            }
        };
        mark(&mut self.doc, true);
        let found = query(
            &self.doc,
            id.0,
            &selector.replace(":scope", &format!("[{MARK}]")),
        );
        mark(&mut self.doc, false);
        found
    }

    /// The text of a node, or the page's code for it, without what scripts must not see.
    fn write_text(&self, id: NodeId, out: &mut String) {
        let Some(node) = self.doc.get_node(id).filter(|_| self.is_seen(id)) else {
            return;
        };
        match &node.data {
            NodeData::Text(text) => out.push_str(&text.content),
            NodeData::Comment { .. } => {}
            _ => {
                for child in &node.children {
                    self.write_text(*child, out);
                }
            }
        }
    }

    fn write_children(&self, node: &Node, out: &mut String) {
        let contents = node.element_data().and_then(|data| data.template_contents);
        let contents = contents.and_then(|id| self.doc.get_node(id));
        for child in &contents.unwrap_or(node).children {
            self.write_html(*child, out);
        }
    }

    fn write_html(&self, id: NodeId, out: &mut String) {
        const EMPTY: [&str; 14] = [
            "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source",
            "track", "wbr", "param",
        ];
        let Some(node) = self.doc.get_node(id).filter(|_| self.is_seen(id)) else {
            return;
        };
        match &node.data {
            NodeData::Text(text) => {
                let parent = node.parent.and_then(|id| self.doc.get_node(id));
                let is_code = |node| {
                    matches!(
                        tag(node),
                        "style" | "script" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript"
                    )
                };
                if parent.is_some_and(is_code) {
                    out.push_str(&text.content);
                } else {
                    escape(&text.content, false, out);
                }
            }
            NodeData::Comment { contents } => {
                out.push_str("<!--");
                out.push_str(contents);
                out.push_str("-->");
            }
            NodeData::Element(element) if !element.name.local.starts_with('#') => {
                out.push('<');
                out.push_str(&element.name.local);
                let attrs = element.attrs().iter();
                for attr in attrs.filter(|attr| !attr.name.local.starts_with(OWN)) {
                    out.push(' ');
                    out.push_str(&full_name(&attr.name));
                    out.push_str("=\"");
                    escape(&attr.value, true, out);
                    out.push('"');
                }
                out.push('>');
                if !EMPTY.contains(&&*element.name.local) {
                    self.write_children(node, out);
                    out.push_str("</");
                    out.push_str(&element.name.local);
                    out.push('>');
                }
            }
            _ => self.write_children(node, out),
        }
    }

    /// The text of an element as the user sees it.
    fn write_seen(&self, id: NodeId, out: &mut Seen) {
        let Some(node) = self.doc.get_node(id).filter(|_| self.is_seen(id)) else {
            return;
        };
        if let NodeData::Text(text) = &node.data {
            let style = node.parent.and_then(|id| self.doc.get_node(id));
            let style = style.and_then(Node::primary_styles);
            if style
                .as_ref()
                .is_some_and(|style| style.get_inherited_box().visibility == Visibility::Visible)
            {
                let collapse = style.map(|style| style.clone_white_space_collapse());
                out.add(&text.content, collapse == Some(WhiteSpace::Collapse));
            }
            return;
        }
        if tag(node) == "br" {
            out.text.push('\n');
            return;
        }
        let Some(display) = shown_as(node) else {
            return;
        };
        let is_block = display.outside() == DisplayOutside::Block;
        let breaks = usize::from(is_block) + usize::from(tag(node) == "p");
        out.lines = out.lines.max(breaks);
        for child in &node.children {
            self.write_seen(*child, out);
        }
        out.lines = out.lines.max(breaks);
    }

    fn inner_text(&mut self, id: Id) -> String {
        self.lay_out();
        let is_seen = |node: &Node| shown_as(node).is_some();
        if !self.is_shown(id.0) || !self.node(id).is_some_and(is_seen) {
            let mut out = String::new();
            self.write_text(id.0, &mut out);
            return out;
        }
        let mut out = Seen::default();
        self.write_seen(id.0, &mut out);
        out.text.trim_end_matches(' ').to_owned()
    }

    /// Looks at an element in an inline `<svg>`, for which Blitz has no box.
    fn shape<T>(&mut self, id: Id, of: impl Fn(&Shapes<'_>, &Node) -> T) -> Option<T> {
        self.lay_out();
        let node = self.doc.get_node(id.0).filter(|_| self.has_box(id.0))?;
        Some(of(&Shapes::around(&self.doc, id.0)?, node))
    }

    /// The way from the coordinates of an element in an inline `<svg>` to those of the window.
    fn way_to_window(&mut self, id: Id) -> Option<Affine> {
        let (svg, way) = self.shape(id, |shapes, node| {
            let layout = shapes.svg.unrounded_layout();
            let inset = layout.border + layout.padding;
            let inset = Affine::translate((f64::from(inset.left), f64::from(inset.top)));
            let way = inset * shapes.way(node, shapes::Around::Outermost);
            (shapes.svg.id, way)
        })?;
        let corner = self.rect_list(Id(svg), |doc| {
            doc.get_client_bounding_rect(svg).into_iter().collect()
        });
        let &[x, y, ..] = &corner[..] else {
            return None;
        };
        Some(Affine::translate((x, y)) * way)
    }

    fn rect_list(&mut self, id: Id, of: impl Fn(&BaseDocument) -> Vec<BoundingRect>) -> Vec<f64> {
        self.lay_out();
        if !self.has_box(id.0) {
            return Vec::new();
        }
        if around(&self.doc, id.0).any(|node| tag(node) == "svg") {
            let bounds = self.shape(id, |shapes, node| shapes.bounds(node)).flatten();
            let place = bounds.zip(self.way_to_window(id));
            let area = place.map(|(area, way)| way.transform_rect_bbox(area));
            return area.map_or(Vec::new(), |area| {
                vec![area.x0, area.y0, area.width(), area.height()]
            });
        }
        let rects = self.in_window(of);
        // Blitz also moves the box that scrolls, not only what is in it.
        let own = self.doc.get_node(id.0);
        let own = own.filter(|_| self.doc.inline_fragment_rects(id.0).is_none());
        let own = own.map_or(Vec2::ZERO, |node| {
            let scroll = node.scroll_offset();
            Vec2::new(scroll.x, scroll.y)
        });
        let stuck = match self.has_pins {
            true => pins::shift_of(&self.doc, id.0, self.scroll),
            false => 0.0,
        };
        let top = own.y + stuck;
        let rects = rects.into_iter();
        rects
            .flat_map(|rect| [rect.x + own.x, rect.y + top, rect.width, rect.height])
            .collect()
    }

    /// Looks at the page while it is scrolled to where the user is. Only boxes that stay at their place in
    /// the window do not move with it.
    fn in_window<T>(&mut self, look: impl FnOnce(&BaseDocument) -> T) -> T {
        let scroll = blitz_dom::Point {
            x: 0.0,
            y: self.scroll,
        };
        self.doc.set_viewport_scroll(scroll);
        let seen = look(&self.doc);
        self.doc.set_viewport_scroll(blitz_dom::Point::ZERO);
        seen
    }

    /// Whether an element scrolls together with the whole page.
    fn is_page(&self, node: &Node) -> bool {
        let root = self.doc.try_root_element().map(|root| root.id);
        Some(node.id) == root || (tag(node) == "body" && node.parent == root)
    }

    /// How far an element has scrolled.
    fn box_scroll(&mut self, id: Id) -> Vec<f64> {
        self.lay_out();
        let node = self.node(id).filter(|node| !self.is_page(node));
        node.map_or(vec![0.0; 2], |node| {
            let scroll = node.scroll_offset();
            vec![scroll.x, scroll.y]
        })
    }

    /// Scrolls an element. Tells whether that has moved anything.
    fn scroll_box(&mut self, id: Id, x: f64, y: f64) -> bool {
        self.lay_out();
        let Some(node) = self.node(id).filter(|node| !self.is_page(node)) else {
            return false;
        };
        let before = *node.scroll_offset();
        self.doc.scroll_to(id.0, x, y, ScrollBehavior::Instant);
        let has_moved = self
            .node(id)
            .is_some_and(|node| *node.scroll_offset() != before);
        self.has_changed |= has_moved;
        if has_moved {
            let left = self.doc.get_node(id.0).map(|node| node.scroll_offset().x);
            if let Some((col, left)) = self.originals.get_mut(&id.0).zip(left) {
                *col = (left / CELL_W).round().max(0.0) as usize;
            }
            self.moved_panes.insert(id.0);
        }
        // Those in the article do not move it.
        let article = self.excerpt.as_ref().map(|excerpt| excerpt.article);
        if let Some(article) = article.filter(|_| has_moved) {
            self.has_scrolled |= self.scrollers(article).contains(&id.0);
        }
        has_moved
    }

    /// The closest element around another one that scrolls by itself.
    fn scroller(&mut self, id: Id) -> Option<NodeId> {
        self.lay_out();
        let outer = |node: &Node| self.doc.get_node(node.containing_block()?);
        let mut node = outer(self.node(id)?)?;
        while !node.is_scroll_container() || node.is_anonymous() || self.is_page(node) {
            node = outer(node)?;
        }
        Some(node.id)
    }

    /// The size of the inside of an element, and of everything in it.
    fn inner_sizes(&mut self, id: Id) -> Vec<f64> {
        self.lay_out();
        let Some(node) = self.node(id) else {
            return vec![0.0; 6];
        };
        let layout = node.final_layout();
        let (border, size) = (layout.border, layout.size);
        let mut width = f64::from(size.width - border.left - border.right);
        let mut height = f64::from(size.height - border.top - border.bottom);
        let all = node.scrollable_overflow();
        let mut whole = (all.x1.max(width), all.y1.max(height));
        // This does not know about the element's own text.
        if let Some(text) = text_place(node) {
            let end = match node.is_scroll_container() {
                true => layout.padding,
                false => Default::default(),
            };
            let right = text.x1 + f64::from(end.right - border.left);
            let bottom = text.y1 + f64::from(end.bottom - border.top);
            whole = (whole.0.max(right), whole.1.max(bottom));
        }
        if self
            .doc
            .try_root_element()
            .is_some_and(|root| root.id == id.0)
        {
            let (wide, high) = self.doc.viewport().window_size;
            (width, height) = (wide.into(), high.into());
            whole.1 = self.height().max(height);
        }
        vec![
            width,
            height,
            whole.0,
            whole.1,
            border.left.into(),
            border.top.into(),
        ]
    }

    fn style(&self, id: Id) -> &str {
        self.node(id)
            .and_then(|node| attr(node, "style"))
            .unwrap_or_default()
    }

    /// Whether a node, or one inside it, is one of the given ones.
    fn holds(&self, id: NodeId, wanted: &HashSet<NodeId>) -> bool {
        let mut left = vec![id];
        while let Some(id) = left.pop() {
            if wanted.contains(&id) {
                return true;
            }
            if let Some(node) = self.doc.get_node(id) {
                left.extend(&node.children);
                left.extend(node.element_data().and_then(|data| data.template_contents));
            }
        }
        false
    }

    /// Drops everything outside the page, except for what these nodes belong to.
    fn forget_all_but(&mut self, used: &HashSet<NodeId>) {
        for id in std::mem::take(&mut self.loose) {
            let is_loose = |node: &Node| node.parent.is_none() && !node.flags.is_in_document();
            if !self.doc.get_node(id).is_some_and(is_loose) {
                continue;
            }
            if self.holds(id, used) {
                self.loose.insert(id);
            } else {
                self.doc.mutate().remove_and_drop_node(id);
            }
        }
        self.in_use = self.loose.len();
        let doc = &self.doc;
        self.listening.retain(|id| doc.get_node(*id).is_some());
        self.checks.retain(|id, _| doc.get_node(*id).is_some());
        self.hidden.retain(|id| doc.get_node(*id).is_some());
        self.drawings.retain(|id, _| doc.get_node(*id).is_some());
        self.memory.1 = self.memory.0.used();
        self.entered.forget(doc);
    }
}

/// Text that is being put together the way it looks on the page.
#[derive(Default)]
struct Seen {
    text: String,
    /// How many line breaks have to come before the next text.
    lines: usize,
}

impl Seen {
    fn add(&mut self, text: &str, collapse: bool) {
        let is_start = self.text.is_empty() || self.lines > 0 || self.text.ends_with(['\n', ' ']);
        let collapsed = collapse.then(|| {
            let mut words = text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
            if text.starts_with(|c: char| c.is_ascii_whitespace()) && !is_start {
                words.insert(0, ' ');
            }
            if text.ends_with(|c: char| c.is_ascii_whitespace())
                && !words.is_empty()
                && !words.ends_with(' ')
            {
                words.push(' ');
            }
            words
        });
        let text = collapsed.as_deref().unwrap_or(text);
        if text.is_empty() {
            return;
        }
        if self.lines > 0 && !self.text.is_empty() {
            self.text.truncate(self.text.trim_end_matches(' ').len());
            self.text.extend(std::iter::repeat_n('\n', self.lines));
        }
        self.lines = 0;
        self.text.push_str(text);
    }
}

/// Whether an element can be picked at all because of its own scripts.
fn can_listen(node: &Node) -> bool {
    !matches!(tag(node), "html" | "body")
        && attr(node, "disabled").is_none()
        && attr(node, "aria-disabled") != Some("true")
}

/// Whether this is a control that only a script can give a meaning to.
fn is_scripted_control(node: &Node) -> bool {
    const ROLES: [&str; 10] = [
        "button",
        "checkbox",
        "link",
        "menuitem",
        "menuitemcheckbox",
        "menuitemradio",
        "option",
        "radio",
        "switch",
        "tab",
    ];
    let is_control = match tag(node) {
        "button" => true,
        "input" => attr(node, "type").is_some_and(|kind| kind.eq_ignore_ascii_case("button")),
        "a" => attr(node, "role").is_some() || attr(node, "tabindex").is_some(),
        _ => attr(node, "role").is_some_and(|role| ROLES.contains(&role)),
    };
    can_listen(node) && (is_control || attr(node, "onclick").is_some())
}

fn escape(text: &str, in_attribute: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if in_attribute => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

/// The name of an attribute as pages write it.
fn full_name(name: &QualName) -> String {
    let prefix = match &*name.ns {
        "http://www.w3.org/1999/xlink" => "xlink:",
        "http://www.w3.org/XML/1998/namespace" => "xml:",
        "http://www.w3.org/2000/xmlns/" if &*name.local != "xmlns" => "xmlns:",
        _ => "",
    };
    format!("{prefix}{}", name.local)
}

fn attr_name(name: &str) -> QualName {
    match name.split_once(':') {
        Some(("xlink", local)) => QualName::new(None, ns!(xlink), LocalName::from(local)),
        Some(("xml", local)) => QualName::new(None, ns!(xml), LocalName::from(local)),
        _ => QualName::new(None, ns!(), LocalName::from(name)),
    }
}

/// How an element takes part in the layout. Gives nothing for one that is hidden.
fn shown_as(node: &Node) -> Option<Display> {
    let display = node.primary_styles()?.clone_display();
    (!display.is_none()).then_some(display)
}

fn find_attr<'a>(node: &'a Node, name: &str) -> Option<&'a Attribute> {
    let has_prefix = name.contains(':');
    node.attrs()?
        .iter()
        .find(|attr| *attr.name.local == *name || (has_prefix && full_name(&attr.name) == name))
}

/// The number of a node, or 0 for none.
#[derive(Clone, Copy)]
pub struct Id(pub NodeId);

impl<'js> FromJs<'js> for Id {
    fn from_js(_: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        let number = value.as_number().unwrap_or(0.0);
        Ok(Self(NodeId::from_u64(number as u64)))
    }
}

impl<'js> IntoJs<'js> for Id {
    fn into_js(self, ctx: &Ctx<'js>) -> Result<Value<'js>> {
        // Ids only outgrow what a number can hold after one slot was used two million times.
        Ok(Value::new_number(ctx.clone(), self.0.as_u64() as f64))
    }
}

impl From<Option<NodeId>> for Id {
    fn from(id: Option<NodeId>) -> Self {
        Self(id.unwrap_or_default())
    }
}

struct Ids(Vec<NodeId>);

impl<'js> FromJs<'js> for Ids {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        let array = Array::from_js(ctx, value)?;
        let ids = array.iter::<Id>().map(|id| id.map(|id| id.0));
        Ok(Self(ids.collect::<Result<_>>()?))
    }
}

impl<'js> IntoJs<'js> for Ids {
    fn into_js(self, ctx: &Ctx<'js>) -> Result<Value<'js>> {
        let array = Array::new(ctx.clone())?;
        for (index, id) in self.0.into_iter().enumerate() {
            array.set(index, Id(id))?;
        }
        array.into_js(ctx)
    }
}

/// Text from a script. Scripts can cut emoji in half, which Rust's text cannot hold.
pub struct Text(pub String);

impl<'js> FromJs<'js> for Text {
    fn from_js(_: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        let Some(text) = value.into_string() else {
            return Ok(Self(String::new()));
        };
        let text = text.to_cstring()?;
        Ok(Self(without_halves(text.as_bytes())))
    }
}

/// Puts a replacement character in the place of each half of a letter. Both take three bytes.
fn without_halves(text: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(text) {
        return text.to_owned();
    }
    let mut text = text.to_vec();
    for at in 0..text.len().saturating_sub(2) {
        if text[at] == 0xed && text[at + 1] >= 0xa0 {
            text[at..at + 3].copy_from_slice("\u{fffd}".as_bytes());
        }
    }
    String::from_utf8_lossy(&text).into_owned()
}

/// Files as lists of their name, type, time and content.
pub struct Files(pub Vec<Upload>);

fn read_file(file: &Array) -> Result<Upload> {
    let content = file.get::<TypedArray<u8>>(3)?;
    Ok(Upload {
        name: file.get::<Text>(0)?.0,
        kind: file.get::<Text>(1)?.0,
        modified: file.get::<f64>(2)? as u64,
        content: bytes_of(&content),
    })
}

impl<'js> FromJs<'js> for Files {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        let files = Array::from_js(ctx, value)?;
        let files = files.iter::<Array>().map(|file| read_file(&file?));
        Ok(Self(files.collect::<Result<_>>()?))
    }
}

/// What a form sends: names, each with a text or a file.
pub struct Entries(Vec<(String, Entry)>);

impl<'js> FromJs<'js> for Entries {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        let entries = Array::from_js(ctx, value)?;
        let entries = entries.iter::<Array>().map(|entry| {
            let entry = entry?;
            let value = entry.get::<Value>(1)?;
            let value = match value.as_array() {
                Some(file) => Entry::File(read_file(file)?),
                None => Entry::Text(Text::from_js(ctx, value)?.0),
            };
            Ok((entry.get::<Text>(0)?.0, value))
        });
        Ok(Self(entries.collect::<Result<_>>()?))
    }
}

impl<'js> IntoJs<'js> for Files {
    fn into_js(self, ctx: &Ctx<'js>) -> Result<Value<'js>> {
        let files = Array::new(ctx.clone())?;
        for (index, file) in self.0.into_iter().enumerate() {
            let parts = Array::new(ctx.clone())?;
            parts.set(0, file.name)?;
            parts.set(1, file.kind)?;
            parts.set(2, file.modified as f64)?;
            parts.set(3, TypedArray::<u8>::new(ctx.clone(), file.content)?)?;
            files.set(index, parts)?;
        }
        Ok(files.into_value())
    }
}

/// Defines functions that scripts' interfaces are built from.
macro_rules! steps {
    ($ctx:ident, $host:ident, $page:ident;
     $($name:ident = |$it:ident $(, $arg:ident: $kind:ty)*| $body:expr;)*) => {
        $({
            let page = $page.clone();
            let step = move |$($arg: $kind),*| {
                let mut page = page.page.borrow_mut();
                let $it = &mut *page;
                $body
            };
            $host.set(stringify!($name), Function::new($ctx.clone(), step)?)?;
        })*
    };
}
pub(super) use steps;

pub fn define<'js>(ctx: &Ctx<'js>, host: &Object<'js>, page: &Rc<Stage>) -> Result<()> {
    steps! { ctx, host, page;
        root = |it| Id(it.doc.root_node().id);
        kind = |it, id: Id| match it.node(id).map(|node| &node.data) {
            Some(NodeData::Document(_)) => 9,
            Some(NodeData::Text(_)) => 3,
            Some(NodeData::Comment { .. }) => 8,
            Some(NodeData::Element(element)) => match &*element.name.local {
                FRAGMENT | SHADOW => 11,
                DOCUMENT => 9,
                _ => 1,
            },
            _ => 0,
        };
        name = |it, id: Id| it.node(id).map_or("", tag).to_owned();
        space = |it, id: Id| {
            let element = it.node(id).and_then(Node::element_data);
            element.map_or(String::new(), |element| element.name.ns.to_string())
        };
        parent = |it, id: Id| Id::from(it.node(id).and_then(|node| node.parent));
        first = |it, id: Id| { let first = it.children(id).next(); Id::from(first) };
        last = |it, id: Id| { let last = it.children(id).last(); Id::from(last) };
        next = |it, id: Id| Id::from(it.beside(id, 1));
        previous = |it, id: Id| Id::from(it.beside(id, -1));
        children = |it, id: Id| { let all = it.children(id).collect(); Ids(all) };
        elements = |it, id: Id| {
            let is_element = |id: &NodeId| it.doc.get_node(*id).is_some_and(Node::is_element);
            let all = it.children(id).filter(is_element).collect();
            Ids(all)
        };
        // The outermost node around this one.
        top = |it, id: Id| Id(it.top(id.0));
        // The shadow tree that a node is in, or is itself.
        tree = |it, id: Id| {
            let is_tree = it.node(id).is_some_and(|node| tag(node) == SHADOW);
            Id::from(if is_tree { Some(id.0) } else { it.shadow_of(id.0) })
        };
        slots = |it, tree: Id| Ids(slots::slots(&it.doc, tree.0));
        // What belongs in a slot.
        content = |it, slot: Id| {
            let places = it.shadow_of(slot.0).map(|tree| it.places(tree));
            let places = places.into_iter().flatten();
            let content = places.filter(|(_, place)| *place == Some(slot.0));
            Ids(content.map(|(id, _)| id).collect())
        };
        // The slot of a shadow tree that a node belongs in.
        place = |it, tree: Id, node: Id| {
            Id::from(it.node(node).and_then(|node| slots::place(&it.doc, tree.0, node)))
        };
        contains = |it, id: Id, other: Id| {
            // What is around a shadow tree does not contain it, as far as scripts can see.
            let mut around = around(&it.doc, other.0);
            id.0 == other.0
                || around
                    .find(|node| node.id == id.0 || tag(node) == SHADOW)
                    .is_some_and(|node| node.id == id.0)
        };
        // The same, but with shadow trees.
        surrounds = |it, id: Id, other: Id| {
            id.0 == other.0 || around(&it.doc, other.0).any(|node| node.id == id.0)
        };
        is_shown = |it, id: Id| it.is_shown(id.0);
        // What needs attention when it becomes part of the page.
        special = |it, id: Id| {
            let is_special = |node: &&Node| {
                const PARTS: [&str; 7] =
                    ["script", "link", "img", "iframe", "frame", "style", "meta"];
                PARTS.contains(&tag(node)) || tag(node).contains('-')
            };
            Ids(inside(&it.doc, id.0).filter(is_special).map(|node| node.id).collect())
        };
        // All elements on the page with a name, also those in shadow trees.
        named = |it, name: Text| {
            let root = it.doc.root_node().id;
            let named = inside(&it.doc, root).filter(|node| tag(node) == name.0);
            Ids(named.map(|node| node.id).collect())
        };

        create = |it, name: Text, space: Text| Id(it.create_element(&name.0, &space.0));
        create_text = |it, text: Text| {
            let new = it.doc.create_text_node(&text.0);
            Id(it.loosen(new))
        };
        create_comment = |it, text: Text| {
            let new = it.doc.mutate().create_comment_node(&text.0);
            Id(it.loosen(new))
        };
        create_shadow = |it, host: Id| {
            let shadow = it.create_element(SHADOW, "");
            let first = it.node(host).and_then(|host| host.children.first().copied());
            it.insert(host, vec![shadow], Id::from(first));
            it.hidden.insert(shadow);
            Id(shadow)
        };
        // The shadow trees that came with HTML since the last time.
        new_trees = |it| {
            let trees = std::mem::take(&mut it.new_trees);
            Ids(trees)
        };
        // Notes that a script has said what an element of its own does, such as being a field of a form.
        set_defined = |it, id: Id, is_field: bool| {
            it.doc.mutate().set_defined(id.0, is_field);
            if is_field {
                it.enter();
            }
            if it.is_shown(id.0) {
                it.touch();
            }
        };
        insert = |it, parent: Id, nodes: Ids, before: Id| it.insert(parent, nodes.0, before);
        remove = |it, id: Id| it.remove(id.0);
        copy = |it, id: Id, is_deep: bool| {
            let new = it.copy(id.0, is_deep);
            Id::from(new.map(|new| it.loosen(new)))
        };
        contents = |it, id: Id| {
            it.node(id)?;
            Some(Id(it.doc.mutate().template_contents(id.0)))
        };
        forget = |it, used: Ids| it.forget_all_but(&used.0.into_iter().collect());

        text = |it, id: Id| {
            let mut text = String::new();
            let Some(node) = it.node(id) else { return text };
            match &node.data {
                NodeData::Comment { contents } => text.push_str(contents),
                NodeData::Text(_) => it.write_text(id.0, &mut text),
                // This can be a shadow tree, which is only found by those who ask for it.
                _ => node.children.iter().for_each(|child| it.write_text(*child, &mut text)),
            }
            text
        };
        set_text = |it, id: Id, text: Text| it.set_text(id, &text.0);
        html = |it, id: Id, is_outer: bool| {
            let mut html = String::new();
            match it.node(id) {
                Some(node) if !is_outer => it.write_children(node, &mut html),
                _ => it.write_html(id.0, &mut html),
            }
            html
        };
        set_html = |it, id: Id, html: Text, has_trees: bool| it.set_html(id, &html.0, has_trees);
        inner_text = |it, id: Id| it.inner_text(id);

        attr = |it, id: Id, name: Text| {
            let found = it.node(id).and_then(|node| find_attr(node, &name.0));
            found.map(|attr| attr.value.clone())
        };
        attrs = |it, id: Id| {
            let attrs = it.node(id).and_then(Node::attrs).unwrap_or_default().iter();
            let names = attrs.map(|attr| full_name(&attr.name));
            names.filter(|name| !name.starts_with(OWN)).collect::<Vec<_>>()
        };
        set_attr = |it, id: Id, name: Text, value: Text| it.set_attr(id, &name.0, &value.0);
        remove_attr = |it, id: Id, name: Text| it.remove_attr(id, &name.0);

        by_id = |it, id: Text| {
            let root = it.doc.root_node().id;
            let found = it.doc.get_element_by_id(&id.0);
            if found.is_none_or(|found| it.may_find(root, found)) {
                return Id::from(found);
            }
            // The first one is inside a component, which the page must not know.
            let mut all = inside(&it.doc, root);
            let is_wanted = |node: &&Node| {
                attr(node, "id") == Some(&*id.0) && it.may_find(root, node.id)
            };
            Id::from(all.find(is_wanted).map(|node| node.id))
        };
        find = |it, id: Id, selector: Text| {
            let first = it.select(id, &selector.0, |doc, id, selector| {
                doc.query_selector_in(id, selector).ok()
            })?;
            match first {
                Some(first) if !it.may_find(id.0, first) => {
                    let all = it.find_all(id, &selector.0)?;
                    Some(Id::from(all.first().copied()))
                }
                first => Some(Id::from(first)),
            }
        };
        find_all = |it, id: Id, selector: Text| it.find_all(id, &selector.0).map(Ids);
        matches = |it, id: Id, selector: Text| it.select(id, &selector.0, |doc, id, selector| {
            doc.matches_selector(id, selector).ok()
        });
        closest = |it, id: Id, selector: Text| {
            let found = it.select(id, &selector.0, |doc, id, selector| {
                doc.closest(id, selector).ok()
            })?;
            Some(Id::from(found.filter(|found| it.may_find(id.0, *found))))
        };

        style_text = |it, id: Id| it.doc.style_attr_serialize(it.style(id));
        style = |it, id: Id, name: Text| it.doc.style_attr_get_property(it.style(id), &name.0);
        set_style = |it, id: Id, name: Text, value: Text, is_important: bool| {
            let style = it.style(id);
            let new = it.doc.style_attr_set_property(style, &name.0, &value.0, is_important);
            if let Some(new) = new.filter(|new| new != style) {
                it.set_attr(id, "style", &new);
            }
        };
        computed = |it, id: Id, part: Text, name: Text| {
            it.lay_out();
            let node = it.node(id)?;
            let node = match part.0.trim_start_matches(':') {
                "" => Some(id.0),
                "before" => node.before(),
                "after" => node.after(),
                _ => None,
            };
            let node = node?;
            Some(match name.0.as_ref() {
                // Scripts that want to wait for a transition look at these first.
                "transition" | "transition-property" => "none".to_owned(),
                "transition-duration" | "transition-delay" => "0s".to_owned(),
                name => it.doc.resolved_style_value(node, name),
            })
        };
        style_names = |_it| blitz_dom::resolved_style_property_names()
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>();
        silence = |it, id: Id, is_silent: bool| {
            it.silenced.insert(id.0, is_silent);
            it.has_changed = true;
        };
        set_popover = |it, id: Id, is_open: bool| it.set_state(id, ElementState::POPOVER_OPEN, is_open);
        set_modal = |it, id: Id, is_open: bool| it.set_state(id, ElementState::MODAL, is_open);
        set_indeterminate = |it, id: Id, is_on: bool| {
            it.set_state(id, ElementState::INDETERMINATE, is_on);
        };
        // What the script of a component says about it.
        set_custom_state = |it, id: Id, name: Text, is_on: bool| {
            if it.node(id).is_some() {
                it.doc.set_custom_state(id.0, &name.0, is_on);
                it.touch();
            }
        };
        set_focus = |it, id: Id, is_visible: bool| {
            it.places.set_focus(it.node(id).map(|node| (node.id, is_visible)));
            let changed = it.places.settle(&mut it.doc);
            it.note_states(changed);
        };
        aim = |it, part: Text| {
            let changed = it.places.aim(&mut it.doc, Some(&*part.0));
            it.note_states(changed);
        };
        media = |it, query: Text| parse_media_query(&query.0).matches(&mut it.doc);
        supports = |it, condition: Text| it.doc.css_supports_condition(&condition.0);
        // Gives a custom property a type, and says what is wrong if that is not possible.
        register_property = |it, name: Text, syntax: Text, inherits: bool, start: Option<Text>| {
            use RegisterCustomPropertyResult::*;
            let start = start.as_ref().map(|start| &*start.0);
            let result = it.doc.register_custom_property(&name.0, &syntax.0, inherits, start);
            it.touch();
            match result {
                SuccessfullyRegistered => None,
                AlreadyRegistered => Some("is there already"),
                InvalidName => Some("is not a name like --this"),
                InvalidSyntax => Some("has an unknown syntax"),
                NoInitialValue => Some("needs an initial value"),
                InvalidInitialValue | InitialValueNotComputationallyIndependent => {
                    Some("cannot have this initial value")
                }
            }
        };
        has_styles = |it| it.has_styles();
        // The stylesheets that scripts add do not hold up anything.
        start_layout = |it| it.doc.stop_waiting_for_critical_resources();
        lay_out = |it| it.lay_out();
        allow_transitions = |it| it.doc.remove_user_agent_stylesheet(&NO_TRANSITIONS);

        rect = |it, id: Id| it.rect_list(id, |doc| {
            doc.get_client_bounding_rect(id.0).into_iter().collect()
        });
        rects = |it, id: Id| it.rect_list(id, |doc| doc.node_client_rects(id.0));
        shape_bounds = |it, id: Id| {
            let area = it.shape(id, |shapes, node| shapes.bounds(node)).flatten();
            area.map(|area| vec![area.x0, area.y0, area.width(), area.height()])
        };
        shape_way = |it, id: Id, is_to_window: bool| {
            let way = if is_to_window {
                it.way_to_window(id)
            } else {
                it.shape(id, |shapes, node| shapes.way(node, shapes::Around::Closest))
            };
            way.map(|way| way.as_coeffs().to_vec())
        };
        shape_length = |it, id: Id| {
            let length = |shapes: &Shapes<'_>, node: &Node| {
                let outline = shapes.outline(node);
                outline.map_or(0.0, |outline| shapes::length_of(&outline))
            };
            it.shape(id, length).unwrap_or_default()
        };
        shape_point = |it, id: Id, way: f64| {
            let outline = it.shape(id, |shapes, node| shapes.outline(node)).flatten();
            let at = outline.map(|outline| shapes::point_at(&outline, way));
            at.map(|at| vec![at.x, at.y])
        };
        // Some measure hundreds of texts and change something each time, so this does not lay out
        // the page again.
        text_length = |it, id: Id| {
            let shapes = Shapes::around(&it.doc, id.0);
            let node = it.doc.get_node(id.0);
            shapes.zip(node).map_or(0.0, |(shapes, node)| shapes.text_length(node))
        };
        offset = |it, id: Id| {
            it.lay_out();
            let rect = it.doc.offset_rect(id.0).filter(|_| it.has_box(id.0));
            rect.map(|rect| vec![rect.x, rect.y, rect.width, rect.height])
        };
        offset_parent = |it, id: Id| {
            it.lay_out();
            Id::from(it.node(id).and_then(|node| node.offset_parent()).map(|node| node.id))
        };
        inner_sizes = |it, id: Id| it.inner_sizes(id);
        at_point = |it, x: f64, y: f64| Id::from(it.at_point(x, y));
        window = |it| {
            let (width, height) = it.doc.viewport().window_size;
            vec![f64::from(width), f64::from(height), it.scroll]
        };
        box_scroll = |it, id: Id| it.box_scroll(id);
        scroll_box = |it, id: Id, x: f64, y: f64| it.scroll_box(id, x, y);
        scroller = |it, id: Id| Id::from(it.scroller(id));
        stays_in_window = |it, id: Id| {
            it.lay_out();
            it.node(id).is_some_and(Node::is_viewport_anchored)
        };
        scroll_to = |it, y: f64| {
            let end = it.height() - f64::from(it.doc.viewport().window_size.1);
            let y = y.min(end).max(0.0);
            if y != it.scroll {
                (it.has_scrolled, it.has_changed) = (true, true);
                it.scroll = y;
            }
        };
        image_size = |it, id: Id| {
            let (width, height) = match it.image(id)? {
                ImageData::Raster(image) => (image.width as f32, image.height as f32),
                ImageData::Svg(image) => image.intrinsic_size(),
                ImageData::None => return None,
            };
            let density = it.doc.image_density(id.0);
            Some([width, height].map(|size| f64::from((size / density).round())).to_vec())
        };
        // Pictures can offer several versions. This is the address of the one to use, and how many of its
        // pixels there are for one of the page.
        chosen_image = |it, id: Id| it.doc.choose_image(id.0).map(|image| image.source.url);
        chosen_density = |it, id: Id| {
            let chosen = it.doc.choose_image(id.0);
            chosen.map_or(1.0, |image| f64::from(image.source.density))
        };

        find_scale = |it, id: Id| it.find_scale(id);

        value = |it, id: Id| it.node(id).map_or(String::new(), |node| it.entered.text(node));
        set_value = |it, id: Id, text: Text, is_typed: bool| {
            if is_typed {
                it.entered.type_text(id.0, text.0);
            } else {
                it.entered.set_text(id.0, text.0);
            }
            it.enter();
        };
        set_files = |it, id: Id, files: Files| {
            it.entered.set_files(id.0, files.0);
            it.enter();
        };
        // What is wrong with a control, as names of the fields of a `ValidityState`.
        faults = |it, id: Id| {
            let names = |node: &Node| {
                let group = Group::of(&it.doc, node);
                let faults = it.entered.faults(&it.doc, node, group);
                faults.iter().map(|fault| fault.name().to_owned()).collect()
            };
            it.node(id).map_or(Vec::new(), names)
        };
        is_checked_over = |it, id: Id| {
            it.node(id).is_some_and(|node| faults::is_checked_over(&it.doc, node))
        };
        set_rejected = |it, id: Id, is_rejected: bool| {
            it.entered.set_rejected(id.0, is_rejected);
            it.enter();
        };
        // What the script of a component says about it for people who cannot see it.
        set_said = |it, id: Id, role: Text, checked: Text| {
            it.entered.set_said(id.0, Said { role: role.0, checked: checked.0 });
            it.enter();
        };
        // The user is done with these.
        leave_controls = |it, controls: Ids| {
            it.entered.leave(controls.0);
            it.enter();
        };
        is_checked = |it, id: Id| match it.checks.get(&id.0) {
            Some(checked) => *checked,
            None if it.is_shown(id.0) => it.node(id).is_some_and(forms::is_checked),
            None => it.node(id).is_some_and(|node| attr(node, "checked").is_some()),
        };
        set_checked = |it, id: Id, checked: bool| {
            if !it.is_shown(id.0) {
                it.checks.insert(id.0, checked);
            }
            if it.node(id).is_some() {
                forms::set_checked(&mut it.doc, id.0, checked);
                it.enter();
                it.touch();
            }
        };
        chosen = |it, id: Id| {
            Ids(it.node(id).map_or(Vec::new(), |node| it.entered.chosen(&it.doc, node)))
        };
        set_chosen = |it, id: Id, options: Ids| {
            it.entered.set_chosen(id.0, options.0);
            it.enter();
            it.touch();
        };
        is_disabled = |it, id: Id| {
            it.node(id).is_some_and(|node| forms::is_disabled(&it.doc, node))
        };
        form = |it, id: Id| Id::from(it.node(id).and_then(|node| forms::owner(&it.doc, node)));
        controls = |it, form: Id, has_pictures: bool| {
            Ids(forms::controls(&it.doc, form.0, has_pictures))
        };
        form_charset = |it, form: Id| forms::charset(&it.doc, form.0, it.charset).name();
        default_button = |it, form: Id| Id::from(forms::default_button(&it.doc, form.0));
        reset = |it, form: Id| {
            it.entered.reset(&mut it.doc, form.0);
            it.enter();
            it.touch();
        };
        listen = |it, id: Id| {
            it.listening.insert(id.0);
        };
    }
    Ok(())
}

/// The field that the page wants the user to type in, if it is one.
pub fn text_field(page: &Document, id: u64) -> Option<NodeId> {
    let node = page.doc.get_node(NodeId::from_u64(id))?;
    matches!(Control::of(node), Some(Control::Text { .. })).then_some(node.id)
}
