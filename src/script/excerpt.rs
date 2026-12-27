//! What is on screen while the user sees only the article of a page, as its scripts see it.
//!
//! Scripts measure the whole page. This finds the place there of what is at the top of the screen, so
//! that pictures load that wait for the user to come near.

use std::collections::HashSet;

use blitz_dom::{BaseDocument, NodeId};

use crate::cell_font::CELL_H;
use crate::dom;
use crate::paint::Start;
use crate::unfold::place;

/// The parts of a page that a drawing of its article has.
pub struct Excerpt {
    /// The element that has most of them.
    pub article: NodeId,
    /// Where they are in the drawing, from top to bottom.
    starts: Vec<Start>,
}

impl Excerpt {
    /// Takes where everything starts in the drawing.
    pub fn new(doc: &BaseDocument, article: NodeId, starts: &[Start]) -> Self {
        // Only boxes have a place on the page, and what is around the article is not at its place.
        let around: HashSet<_> = dom::shown_around(doc, article)
            .map(|node| node.id)
            .collect();
        let is_part = |start: &&Start| {
            let node = doc.get_node(start.node);
            node.is_some_and(|node| node.unrounded_layout().size.height > 0.0)
                && !around.contains(&start.node)
        };
        let mut starts: Vec<_> = starts.iter().filter(is_part).copied().collect();
        starts.sort_by_key(|start| start.row);
        Self { article, starts }
    }

    /// Where a row of the drawing is on the page, and what is there.
    pub fn place_of(&self, doc: &BaseDocument, row: usize) -> Option<(NodeId, f64)> {
        let after = self.starts.partition_point(|start| start.row <= row);
        let start = self.starts.get(after.saturating_sub(1))?;
        let top = top_of(doc, start.node)?;
        let inside = row.saturating_sub(start.row) as f64;
        // Text has wrapped differently there, so go equally far towards the next part.
        let next = self.starts.get(after);
        let next = next.and_then(|next| Some((next.row, top_of(doc, next.node)?)));
        let step = match next {
            Some((next_row, next_top)) if next_top > top => {
                (next_top - top) / (next_row - start.row) as f64
            }
            _ => CELL_H,
        };
        Some((start.node, top + inside * step))
    }

    /// The first row of what is at a place on the page or below it.
    pub fn row_at(&self, doc: &BaseDocument, top: f64) -> Option<usize> {
        let is_there = |start: &&Start| top_of(doc, start.node).is_some_and(|it| it + 1.0 > top);
        let found = self.starts.iter().find(is_there);
        found.or(self.starts.last()).map(|start| start.row)
    }
}

/// Where an element starts on the page, in pixels.
fn top_of(doc: &BaseDocument, node: NodeId) -> Option<f64> {
    doc.get_node(node).map(|node| place(doc, node).y0)
}
