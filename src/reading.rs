//! Shows only the article of a page, without menus, sidebars and other extras.
//!
//! This hides everything around the article and gives the rest one column that is easy to read. It only
//! changes how a page is drawn. Its scripts see it as it was.

mod article;
mod names;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId, QualName, ScrollBehavior, ns};
use kurbo::Rect;
use style::computed_values::position::T as Position;
use style::values::specified::box_::{DisplayInside, DisplayOutside};

use crate::cell_font::CELL_W;
use crate::dom::tag;
use crate::page::lay_out;
use crate::paint::{Sight, look};
use article::Place;

/// Marks what is part of the reading view, and how. The styles in `page.rs` use it.
const READ: &str = "ocelot-read";
/// Putting something back into the column can move others out of it.
const MAX_ROUNDS: usize = 3;
/// Paragraphs are too narrow if they have less than this part of the column.
const LEAST_WIDTH: f64 = 0.9;
/// Text beside something needs at least this part of it.
const LEAST_BESIDE: f64 = 0.35;

/// The changes that make a page show only its article.
pub struct Reading {
    /// The element that has most of the article.
    pub article: NodeId,
    marks: HashMap<NodeId, Vec<&'static str>>,
    /// Where hidden areas have been scrolled to.
    scrolled: Vec<(NodeId, f64, f64)>,
}

impl Reading {
    /// Changes a page that has been laid out, and lays it out again. Gives nothing and changes nothing if the
    /// page has no article.
    pub fn new(doc: &mut BaseDocument) -> Option<Self> {
        // What has been scrolled away is still a part of the article.
        let scrolled = scrolled(doc);
        for (id, _, _) in &scrolled {
            doc.scroll_to(*id, 0.0, 0.0, ScrollBehavior::Instant);
        }
        let found = article::find(doc);
        let mut this = Self {
            article: doc.root_element().id,
            marks: HashMap::new(),
            scrolled,
        };
        let Some((article, places)) = found else {
            this.restore(doc);
            return None;
        };
        this.article = article;
        let mut parts = Vec::new();
        for (id, place) in places {
            if place == Place::Part {
                parts.push(id);
            }
            this.mark(doc, id, place.word());
        }
        if let Some(first) = parts.first() {
            let (starts, room) = article::starts(doc, *first);
            for id in starts {
                this.mark(doc, id, "top");
            }
            for id in room {
                this.mark(doc, id, Place::Out.word());
            }
        }
        lay_out(doc);
        for _ in 0..MAX_ROUNDS {
            let unfit = unfit(doc, &parts);
            let mut has_changed = false;
            for (id, word) in unfit {
                has_changed |= this.mark(doc, id, word);
            }
            if !has_changed {
                break;
            }
            lay_out(doc);
        }
        Some(this)
    }

    /// Tells whether this is new.
    fn mark(&mut self, doc: &mut BaseDocument, id: NodeId, word: &'static str) -> bool {
        let words = self.marks.entry(id).or_default();
        if words.contains(&word) {
            return false;
        }
        words.push(word);
        doc.mutate().set_attribute(id, name(), &words.join(" "));
        true
    }

    /// Changes everything back. The page has to be laid out again afterwards.
    pub fn undo(&self, doc: &mut BaseDocument) {
        for id in self.marks.keys() {
            if doc.get_node(*id).is_some() {
                doc.mutate().clear_attribute(*id, name());
            }
        }
    }

    /// Scrolls areas to where they were. The page has to be laid out as it was before.
    pub fn restore(&self, doc: &mut BaseDocument) {
        for (id, left, top) in &self.scrolled {
            if doc.get_node(*id).is_some() {
                doc.scroll_to(*id, *left, *top, ScrollBehavior::Instant);
            }
        }
    }
}

fn name() -> QualName {
    QualName::new(None, ns!(), READ.into())
}

/// The areas that are not at their start.
fn scrolled(doc: &BaseDocument) -> Vec<(NodeId, f64, f64)> {
    let mut scrolled = Vec::new();
    look(doc, &mut |node, sight| {
        let offset = node.scroll_offset();
        if matches!(sight, Sight::Box { .. }) && (offset.x != 0.0 || offset.y != 0.0) {
            scrolled.push((node.id, offset.x, offset.y));
        }
    });
    scrolled
}

/// Finds what has no column or sticks out of it, and paragraphs that do not use enough of it.
fn unfit(doc: &BaseDocument, parts: &[NodeId]) -> Vec<(NodeId, &'static str)> {
    let mut boxes = HashMap::new();
    look(doc, &mut |node, sight| {
        if let Sight::Box { place, .. } = sight {
            boxes.insert(node.id, place);
        }
    });
    let texts = article::texts(doc);
    let mut unfit = Unfit {
        doc,
        boxes,
        texts,
        found: Vec::new(),
    };
    for part in parts.iter().filter_map(|id| doc.get_node(*id)) {
        // Only a box can have the width of the column.
        if !is_box(part) {
            unfit.found.push((part.id, "stack"));
        } else if let Some(column) = unfit.boxes.get(&part.id).copied() {
            unfit.look_in(part, column);
        }
    }
    unfit.found
}

struct Unfit<'a> {
    doc: &'a BaseDocument,
    boxes: HashMap<NodeId, Rect>,
    /// What has paragraphs in it.
    texts: HashSet<NodeId>,
    found: Vec<(NodeId, &'static str)>,
}

impl Unfit<'_> {
    fn look_in(&mut self, around: &Node, column: Rect) {
        // These may need more room, or have a good reason to be narrow.
        if matches!(
            tag(around),
            "table" | "pre" | "ul" | "ol" | "dl" | "blockquote" | "svg"
        ) {
            return;
        }
        let inside = around
            .primary_styles()
            .map(|style| style.clone_display().inside());
        let has_columns = matches!(inside, Some(DisplayInside::Flex | DisplayInside::Grid));
        for id in &around.children {
            let Some(node) = self.doc.get_node(*id).filter(|node| node.is_element()) else {
                continue;
            };
            let Some(place) = self.boxes.get(id).copied() else {
                self.look_in(node, column);
                continue;
            };
            let is_out = place.x0 < column.x0 - CELL_W || place.x1 > column.x1 + CELL_W;
            let leaves_little = place.width() > column.width() * (1.0 - LEAST_BESIDE);
            if is_beside_text(node) {
                if is_out || (leaves_little && is_floating(node)) {
                    self.found.push((*id, "held"));
                }
            } else if is_out && !matches!(tag(node), "table" | "pre") {
                self.found.push((*id, "held"));
            } else if self.texts.contains(id) && inner_width(node) < column.width() * LEAST_WIDTH {
                self.found.push((*id, "held"));
                if has_columns {
                    self.found.push((around.id, "stack"));
                }
            } else {
                self.look_in(node, column);
            }
        }
    }
}

fn is_box(node: &Node) -> bool {
    let style = node.primary_styles();
    style.is_some_and(|style| style.clone_display().outside() == DisplayOutside::Block)
}

/// How much room there is for the text of a box.
fn inner_width(node: &Node) -> f64 {
    let layout = node.unrounded_layout();
    let inset = layout.border + layout.padding;
    f64::from(layout.size.width - inset.left - inset.right)
}

/// Whether the text around something flows along it, or does not know about it.
fn is_beside_text(node: &Node) -> bool {
    let is_placed = |position| matches!(position, Position::Absolute | Position::Fixed);
    let style = node.primary_styles();
    is_floating(node) || style.is_some_and(|style| is_placed(style.get_box().position))
}

fn is_floating(node: &Node) -> bool {
    let style = node.primary_styles();
    style.is_some_and(|style| style.get_box().float.is_floating())
}
