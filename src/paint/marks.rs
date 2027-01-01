//! Writes the state of the check boxes, radio buttons and switches that pages draw themselves.

use std::ops::Range;

use blitz_dom::Node;
use kurbo::Rect;

use super::{Area, Painter, SHORTEST_NAME, cells, cells_of_icon, is_smudge};
use crate::cell_font::{CELL_H, CELL_W};
use crate::colors::plain_on;
use crate::dom::{around, attr, tag};
use crate::grid::{Id, Style};
use crate::icons;
use crate::screen::width;
use crate::toggles::{Drawn, Found, Kind, Piece, Toggle, fits_box};

impl Painter<'_> {
    /// Marks the check boxes, radio buttons and switches that pages draw themselves.
    pub(super) fn mark_toggles(&mut self) {
        let (found, parts) = self.toggles.take(self.doc, self.entered);
        let of_kind = |kind| {
            found
                .iter()
                .filter(move |found: &&Found| found.kind == kind)
        };
        for control in of_kind(Kind::Invisible) {
            let parts: Vec<_> = self.toggles.parts_at(control.place).collect();
            let boxes = parts.iter().filter(|part| part.look != Drawn::Photo);
            if let Some(place) = self.first_blank(boxes) {
                self.mark_in(control, place, &parts);
            }
        }
        for own in of_kind(Kind::Own) {
            self.mark_own(own, parts.get(&own.node).map_or(&[], Vec::as_slice));
        }
        for label in of_kind(Kind::Label) {
            if let Some(parts) = parts.get(&label.node) {
                self.mark_label(label, parts);
            }
        }
        for control in of_kind(Kind::Placeless) {
            if let Some(parts) = parts.get(&control.node) {
                self.mark_beside(control, parts);
            }
        }
        for control in of_kind(Kind::Invisible) {
            // A mark that touches the text beside it would be hard to tell from it.
            let is_blank = |area: Area| {
                let start = area.cols.start;
                let around = start.saturating_sub(1)..(start + 2).min(self.grid.cols);
                self.grid.is_blank(around, area.rows)
            };
            let area = self.box_cells(control.place, control.clip);
            if area.is_some_and(is_blank) {
                let place = control.place.intersect(control.clip);
                self.mark_in(control, place, &[]);
            }
        }
    }

    fn mark_own(&mut self, own: &Found, parts: &[Piece]) {
        if self.has_mark(own) {
            return;
        }
        let looks = [Drawn::Box, Drawn::Icon, Drawn::Photo];
        let sorted = looks
            .iter()
            .flat_map(|look| parts.iter().filter(move |part| part.look == *look));
        // Without anything to see, it may still be where something belongs.
        let whole = own.place.intersect(own.clip);
        let whole = Some(whole).filter(|place| fits_box(*place) && !self.has_text(*place));
        let place = self.first_blank(sorted).or(whole);
        if let Some(place) = place.or_else(|| self.place_before_text(own)) {
            self.mark_in(own, place, parts);
        }
    }

    /// The empty cell before the text of a toggle that shows no box.
    fn place_before_text(&self, own: &Found) -> Option<Rect> {
        let (cols, mut rows) = cells(own.place.intersect(own.clip));
        let first = rows.find_map(|row| {
            let mut cols = cols.clone();
            let col = cols.find(|col| self.grid.has_text(*col, row))?;
            Some((col, row))
        });
        let (col, row) = first.filter(|(col, _)| *col > cols.start)?;
        let (x, y) = ((col - 1) as f64 * CELL_W, row as f64 * CELL_H);
        Some(Rect::new(x, y, x + CELL_W, y + CELL_H))
    }

    /// Marks what is beside a real control that has no place of its own.
    fn mark_beside(&mut self, control: &Found, parts: &[Piece]) {
        // Without anything that says so, this could be what opens a menu.
        let node = self.doc.get_node(control.control);
        if node.is_none_or(|node| attr(node, "role").is_none()) {
            return;
        }
        let is_in_label = |part: &Piece| {
            let node = self.doc.get_node(part.node).into_iter();
            let mut around = node.chain(around(self.doc, part.node));
            around.any(|node| tag(node) == "label")
        };
        let boxes = parts
            .iter()
            .filter(|part| is_box(part) && !is_in_label(part));
        if let Some(place) = self.first_blank(boxes) {
            self.mark_in(control, place, parts);
        }
    }

    /// Whether something in a toggle or label was marked already.
    fn has_mark(&self, found: &Found) -> bool {
        let (cols, rows) = cells(found.place.intersect(found.clip));
        let is_inside = |(col, row): &(usize, usize)| {
            cols.contains(&(*col as i64)) && rows.contains(&(*row as i64))
        };
        self.toggles.marks.iter().any(is_inside)
    }

    /// Marks the box that a label shows in place of the real one.
    fn mark_label(&mut self, label: &Found, parts: &[Piece]) {
        if self.has_mark(label) {
            return;
        }
        // Pages also use check boxes to remember whether a menu is open. The buttons of those menus are
        // labels too, but mostly without a text, or with an arrow.
        let is_around = around(self.doc, label.control).any(|around| around.id == label.node);
        if !is_around && !self.has_text(label.place.intersect(label.clip)) {
            return;
        }
        let is_icon = |part: &Piece| is_around && part.look == Drawn::Icon;
        let boxes = parts.iter().filter(|part| is_box(part) || is_icon(part));
        if let Some(place) = self.first_blank(boxes) {
            self.mark_in(label, place, parts);
        }
    }

    /// The first place that no text is in.
    fn first_blank<'p>(&self, mut parts: impl Iterator<Item = &'p Piece>) -> Option<Rect> {
        parts
            .find(|part| !self.has_text(part.place))
            .map(|part| part.place)
    }

    fn has_text(&self, place: Rect) -> bool {
        let (cols, mut rows) = cells(place);
        rows.any(|row| cols.clone().any(|col| self.grid.has_text(col, row)))
    }

    /// Writes the state of a control in the box that the page shows for it.
    fn mark_in(&mut self, found: &Found, place: Rect, parts: &[Piece]) {
        let control = found.control;
        let (Some(node), Some(shown)) = (self.doc.get_node(control), self.doc.get_node(found.node))
        else {
            return;
        };
        if self.toggles.marked.contains(&control) || self.toggles.is_covered(self.doc, found, place)
        {
            return;
        }
        let style = shown.primary_styles().map(|style| self.text_style(&style));
        let (Some(toggle), Some(style), Some(area)) = (
            Toggle::of(node, self.entered),
            style,
            self.cells_of_box(place),
        ) else {
            return;
        };
        self.toggles.marked.insert(control);
        let action = match found.kind {
            Kind::Invisible | Kind::Placeless => self.own_action(node),
            Kind::Own | Kind::Label => {
                let mut actors = [shown, node].into_iter().chain(self.actor(shown));
                actors.find_map(|actor| self.own_action(actor))
            }
        };
        let name = self.name_of_toggle(found, node, shown);
        let row = area.rows.start as i64;

        self.clear_emblems(place);
        self.clear_drawings(parts, place, row, action);
        // Around a box that is easy to touch, there is as much space on each side.
        let is_wide = place.width() > place.height() * 1.25;
        let before = match area.cols.len() {
            4.. if !is_wide && found.kind != Kind::Invisible => (area.cols.len() - 1) / 2,
            _ => 0,
        };
        let mut start = area.cols.start + before;
        // The mark is easier to tell from the text behind it with a space between them.
        let has_text = |col: usize| self.grid.has_text(col as i64, row);
        let is_free = |col: usize| !has_text(col) && (col == 0 || !has_text(col - 1));
        if has_text(start + 1) && start > 0 && is_free(start - 1) {
            start -= 1;
        }
        let mark = Area {
            cols: start..area.cols.end,
            rows: area.rows.clone(),
        };
        self.mark(shown, toggle, &mark, style);
        if let Some(action) = action {
            let col = start as i64;
            self.grid.set_action(col..col + 1, row..row + 1, action);
        }
        if let Some(name) = name {
            self.name_beside(&name, &area, style, action);
        }
    }

    /// Makes room where a page has a tiny picture for each state. They all look the same here.
    fn clear_drawings(&mut self, parts: &[Piece], place: Rect, row: i64, action: Option<Id>) {
        for part in parts {
            let (cols, rows) = match cells_of_icon(part.place) {
                Some(cells) if self.ground.has_prints => cells,
                _ => cells(part.place),
            };
            if part.look != Drawn::Icon
                || part.place.intersect(place).is_zero_area()
                || (is_smudge(&cols, &rows) && !self.ground.has_prints)
                || self.has_text(part.place)
            {
                continue;
            }
            let beside = if cols.start > 0 {
                cols.start - 1
            } else {
                cols.end
            };
            let background = self.grid.background(beside, row);
            let [r, g, b] = background.map(|channel| f32::from(channel) / 255.0);
            self.grid.fill(cols.clone(), rows, [r, g, b, 1.0]);
            if let Some(action) = action {
                self.grid.set_action(cols, row..row + 1, action);
            }
        }
    }

    /// The cells for a mark in a box. They are in the same row as the text beside it, even if a bit more of the
    /// box is in another row.
    fn cells_of_box(&self, place: Rect) -> Option<Area> {
        /// How far away the text can be, in cells.
        const REACH: usize = 4;
        let everywhere = Rect::new(0.0, 0.0, f64::MAX, f64::MAX);
        let area = self.box_cells(place, everywhere)?;
        let Range { start, end } = area.cols;
        let is_beside_text = |row: &usize| {
            let mut around = (start.saturating_sub(REACH)..start).chain(end..end + REACH);
            around.any(|col| self.grid.has_text(col as i64, *row as i64))
        };
        let middle = area.rows.start;
        let touched = (place.y0 / CELL_H).floor() as usize..(place.y1 / CELL_H).ceil() as usize;
        let row = std::iter::once(middle).chain(touched).find(is_beside_text);
        let row = row.unwrap_or(middle);
        Some(Area {
            cols: area.cols,
            rows: row..row + 1,
        })
    }

    /// What a page calls a toggle for people who cannot see it, if there is nothing to read beside it.
    fn name_of_toggle(&self, found: &Found, control: &Node, shown: &Node) -> Option<String> {
        if matches!(found.kind, Kind::Invisible | Kind::Placeless)
            || attr(control, "aria-labelledby").is_some()
            || self.has_text(found.place.intersect(found.clip))
        {
            return None;
        }
        icons::name(self.doc, shown)
    }

    /// Writes the name of a toggle beside its box, where nothing else is.
    fn name_beside(&mut self, name: &str, area: &Area, mut style: Style, action: Option<Id>) {
        let (row, end) = (area.rows.start, self.grid.cols);
        let text = self.grid.text_in(row, 0..end).to_lowercase();
        if text.contains(&name.to_lowercase()) {
            return;
        }
        let Range { start, end: after } = area.cols;
        // A box with only two cells has an empty one behind the mark.
        let gap = if area.cols.len() == 2 { 0 } else { 1 };
        let background = |col: usize| self.grid.background(col as i64, row as i64);
        let is_free = |col, beside| self.grid.is_free(col, row, beside);
        // One cell stays free between the name and what is behind it.
        let right = (after..end)
            .take_while(|col| is_free(*col, after.max(col - 1)))
            .count();
        let right = right - usize::from(after + right < end && right > 0);
        let left = (0..start).rev();
        let left = left
            .take_while(|col| is_free(*col, (start - 1).min(col + 1)))
            .count();
        let left = left - usize::from(left < start && left > 0);
        let fits = |room: usize| room >= width(name).min(SHORTEST_NAME);
        let (from, room) = match (right.saturating_sub(gap), left.saturating_sub(1)) {
            (right, _) if fits(right) => (after + gap, right),
            (_, left) if fits(left) => (start - 1 - width(name).min(left), left),
            _ => return,
        };
        let name = icons::shorten(name, room);
        style.fg = plain_on(background(from));
        let (row, cols) = (row as i64, from as i64..(from + width(&name)) as i64);
        let everywhere = Rect::new(0.0, 0.0, f64::MAX, f64::MAX);
        // It belongs to the mark.
        self.letters(&name, cols.start, row, everywhere, style);
        if let Some(action) = action {
            self.grid.set_action(cols, row..row + 1, action);
        }
    }
}

/// Whether this looks like a box that a page draws. Smaller things are bullets and arrows.
fn is_box(part: &Piece) -> bool {
    const SMALLEST: f64 = 10.0;
    let size = part.place.size();
    part.look == Drawn::Box && size.width >= SMALLEST && size.height >= SMALLEST
}
