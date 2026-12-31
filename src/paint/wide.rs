//! Boxes that can have their original width, and all that is in those that have it, see `sliders.rs`.

use super::*;
use crate::sliders::{MOST_SLIDERS, WideText, last_col};

/// How many columns of such a box can be searched. No grid that the process of a page sends can have more.
const MOST_COLS: usize = u16::MAX as usize;

impl<'a> Painter<'a> {
    /// Notes where a box is that can have its original width. `origin` is where the box starts that contains it.
    pub(super) fn slider(&mut self, node: &Node, origin: Point, border_box: Rect, clip: Rect) {
        let Some(is_wide) = self.unfolded.slider(node.id) else {
            return;
        };
        if self.is_copy || self.turn.is_some() || self.sliders.len() >= MOST_SLIDERS {
            return;
        }
        let border = node.unrounded_layout().border;
        let (cols, rows) = cells(Rect {
            x0: border_box.x0 + f64::from(border.left),
            x1: border_box.x1 - f64::from(border.right),
            ..border_box
        });
        if let Some(area) = self.visible_cells(cols, rows, clip) {
            let last = if is_wide { last_col(node) } else { 0 };
            let col = (node.scroll_offset().x / CELL_W).round().max(0.0) as usize;
            self.sliders.push(Slider {
                node: node.id,
                area,
                is_wide,
                col: col.min(last),
                last,
            });
            self.origins.push(origin);
        }
    }

    /// Draws all that is in the boxes that have something out of sight at their sides, for the search.
    pub(super) fn wide_texts(&self) -> Vec<WideText> {
        let sliders = self.sliders.iter().zip(&self.origins);
        let sliders = sliders.filter(|(slider, _)| slider.last > 0);
        let texts = sliders.filter_map(|(slider, origin)| self.wide_text(slider, *origin));
        texts.collect()
    }

    fn wide_text(&self, slider: &Slider, origin: Point) -> Option<WideText> {
        let node = self.doc.get_node(slider.node)?;
        let Area { cols, rows } = &slider.area;
        let width = (cols.len() + slider.last).min(MOST_COLS);
        let mut painter = Self::new(
            self.doc,
            self.entered,
            self.scripted,
            self.unfolded,
            self.ground,
        );
        let color = self.grid.background(cols.start as i64, rows.start as i64);
        painter.grid = Grid::new(width, rows.len(), color);
        painter.is_copy = true;
        painter.opened = Some(node.id);
        let corner = Vec2::new(cols.start as f64 * CELL_W, rows.start as f64 * CELL_H);
        let all = Rect::new(0.0, 0.0, width as f64 * CELL_W, rows.len() as f64 * CELL_H);
        painter.element(node, origin - corner, all);
        Some(WideText {
            node: node.id,
            area: slider.area.clone(),
            col: slider.col,
            grid: painter.grid,
        })
    }
}
