//! Boxes that are too wide for the window, which can be shown as wide as the page wants them.
//!
//! What is in them wraps, unless the user prefers the original width of such a box. Then it is cut off at the edge
//! of the box, and scrolls sideways like in other browsers. This is only so until the user leaves the page.

use std::collections::HashMap;
use std::ops::Range;

use blitz_dom::{Node, NodeId};
use serde::{Deserialize, Serialize};

use crate::cell_font::CELL_W;
use crate::grid::Grid;
use crate::paint::{Area, Painting, text_place};

/// A page can have this many of these boxes. The others are only shown as they are.
pub const MOST_SLIDERS: usize = 1000;

/// The boxes that the user wants in their original width, and how many columns each of them has scrolled.
pub type Originals = HashMap<NodeId, usize>;

/// A box in a drawing that is wider on the page.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Slider {
    #[serde(with = "crate::dom::id")]
    pub node: NodeId,
    /// The cells where what is in it can be seen.
    pub area: Area,
    /// Whether it has its original width.
    pub is_wide: bool,
    /// How many columns are out of sight at its left.
    pub col: usize,
    /// How many there can be.
    pub last: usize,
}

impl Slider {
    /// Whether there is more at its left and right.
    pub fn has_more(&self) -> (bool, bool) {
        (self.col > 0, self.col < self.last)
    }

    pub fn is_valid(&self) -> bool {
        // No page is wider than this, and it can be added to other numbers.
        self.col <= self.last && self.last <= u32::MAX as usize
    }
}

/// All that is in a box that has its original width, also what is out of sight at its sides. Only the search reads it.
#[derive(Clone, Serialize, Deserialize)]
pub struct WideText {
    #[serde(with = "crate::dom::id")]
    pub node: NodeId,
    /// The cells of the drawing that show a part of it.
    pub area: Area,
    /// How many of its columns are out of sight at the left.
    pub col: usize,
    /// All of its columns, and the rows of the area.
    pub grid: Grid,
}

impl WideText {
    pub fn is_valid(&self) -> bool {
        self.grid.is_valid()
            && self.col <= u32::MAX as usize
            && self.grid.height() <= self.area.rows.len()
    }

    /// Which of its columns can be seen.
    pub fn seen(&self) -> Range<usize> {
        self.col..self.col + self.area.cols.len()
    }
}

/// How many columns a box can scroll to the right. The last one may only be needed in part.
pub fn last_col(node: &Node) -> usize {
    let layout = node.unrounded_layout();
    let end = f64::from(layout.size.width - layout.border.right);
    // The first one does not know about the element's own text.
    let text = text_place(node).map_or(0.0, |text| text.x1);
    let hidden = node.scrollable_overflow().x1.max(text) - end;
    // Less than half of a cell cannot be seen.
    (hidden / CELL_W).round().clamp(0.0, f64::from(u32::MAX)) as usize
}

impl Painting {
    /// Notes how far a box has scrolled until there is a new drawing.
    pub fn slide(&mut self, node: NodeId, col: usize) {
        for slider in self.sliders.iter_mut().filter(|it| it.node == node) {
            slider.col = col.min(slider.last);
        }
    }

    /// The boxes that have their original width, and how far each of them has scrolled.
    pub fn slides(&self) -> Vec<(NodeId, usize)> {
        let wide = self.sliders.iter().filter(|slider| slider.is_wide);
        wide.map(|slider| (slider.node, slider.col)).collect()
    }
}
