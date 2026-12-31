//! Puts rows together from several places of a grid.
//!
//! What is in an area that scrolls by itself is drawn below the page. The page has a hole for it, and what can be
//! seen of the area is copied in there. See `panes.rs`.

use std::ops::Range;

use super::{Grid, Id, Look, PAD, REST, Rgb, Row};
use crate::cell_font::char_width;

/// What the numbers of these areas have in [`Look::frame`], unlike those of frames.
const HOLE: Id = 1 << 31;

/// Where a box that stays in sight has nothing, so that the page can be seen beside it.
const CLEAR: Id = !0;

impl Look {
    /// The area that is seen here.
    pub(super) fn hole(&self) -> Option<usize> {
        let is_hole = |frame: &Id| frame & HOLE != 0 && *frame != CLEAR;
        let frame = self.frame.filter(is_hole)?;
        Some((frame & !HOLE) as usize)
    }

    /// Whether this belongs to a frame and not to an area.
    pub(super) fn own_frame(&self) -> Option<Id> {
        self.frame.filter(|frame| frame & HOLE == 0)
    }
}

/// Where the areas of a page and the boxes that stay in sight are.
pub trait Places {
    /// The row that is seen in the hole for an area, where that is in a given row.
    fn source(&self, area: usize, row: usize) -> Option<usize>;

    /// The boxes that stay in sight in a row of the page or of an area, with their own row there. What is in front
    /// comes first.
    fn over(&self, outer: Option<usize>, row: usize) -> Vec<(usize, usize)>;
}

impl Grid {
    /// Adds empty rows, and gives the first one of them.
    pub fn grow(&mut self, rows: usize) -> usize {
        let start = self.rows.len();
        self.rows.resize_with(start + rows, Row::default);
        start
    }

    /// Leaves room for an area that scrolls by itself.
    pub fn set_hole(&mut self, cols: Range<usize>, rows: Range<usize>, area: usize, color: Rgb) {
        self.leave(cols, rows, HOLE | area as Id, color);
    }

    fn leave(&mut self, cols: Range<usize>, rows: Range<usize>, frame: Id, color: Rgb) {
        self.set_frame(cols.clone(), rows.clone(), frame);
        let blank = self.blank;
        for row in rows {
            let change = |look: &mut Look| look.style.bg = color;
            self.row_mut(row).change(cols.clone(), blank, change);
        }
    }

    /// Takes away the room in a column again, for a line that is beside the area.
    pub fn close_hole(&mut self, col: usize, rows: Range<usize>, area: usize, color: Rgb) {
        let blank = self.blank;
        for row in &mut self.rows[rows] {
            if row.look(col).and_then(Look::hole) == Some(area) {
                row.change(col..col + 1, blank, |look| {
                    look.frame = None;
                    look.style.bg = color;
                });
            }
        }
    }

    /// Lets everything be seen that is behind some rows, until something is drawn there.
    /// The color is only seen around letters.
    pub fn set_clear(&mut self, rows: Range<usize>, color: Rgb) {
        self.leave(0..self.cols, rows, CLEAR, color);
    }

    /// Whether what is behind a cell can be seen there.
    pub(super) fn is_clear(&self, row: usize, col: usize) -> bool {
        let look = self.rows.get(row).and_then(|row| row.look(col));
        look.is_some_and(|look| look.frame == Some(CLEAR))
    }

    /// Which of the boxes that stay in sight is seen in a cell, and its row. They are given as [`Places::over`] does.
    pub fn over(&self, row: usize, col: usize, boxes: &[(usize, usize)]) -> Option<(usize, usize)> {
        let under = self.rows.get(row).and_then(|row| row.look(col));
        let under = under.unwrap_or(&self.blank);
        let is_seen = |(area, row): &&(usize, usize)| {
            usize::from(under.layer) <= *area && !self.is_clear(*row, col)
        };
        boxes.iter().find(is_seen).copied()
    }

    /// The area that is seen in a cell.
    pub fn hole_at(&self, row: usize, col: usize) -> Option<usize> {
        self.rows.get(row)?.look(col)?.hole()
    }

    /// Whether cells only refer to this many areas.
    pub fn has_holes(&self, count: usize) -> bool {
        self.looks().filter_map(Look::hole).all(|area| area < count)
    }

    /// The first row of each picture that the terminal can draw.
    pub fn rows_of_prints(&self, count: usize) -> Vec<Option<usize>> {
        let mut found = vec![None; count];
        for (index, row) in self.rows.iter().enumerate() {
            for sharp in row.runs.iter().filter_map(|run| run.look.sharp) {
                if let Some(place) = found.get_mut(sharp.print as usize) {
                    place.get_or_insert(index);
                }
            }
        }
        found
    }

    /// The first rows of a grid, with nothing in them yet.
    pub fn without_rows(&self, rows: usize) -> Self {
        Self {
            cols: self.cols,
            blank: self.blank,
            rows: vec![Row::default(); rows],
            collisions: self.collisions,
            groups: Vec::new(),
            lines: super::Lines::default(),
            outer_groups: 0,
            layer: self.layer,
        }
    }

    /// Takes some rows from another grid, and puts all that is seen there in its place.
    pub fn assemble(&mut self, from: &Self, rows: Range<usize>, places: &impl Places) {
        for index in rows.start..rows.end.min(self.rows.len()) {
            let Some(row) = from.rows.get(index) else {
                break;
            };
            let is_plain = |look: &Look| look.frame.is_none_or(|frame| frame & HOLE == 0);
            let is_plain = row.runs.iter().all(|run| is_plain(&run.look));
            self.rows[index] = if !is_plain || !places.over(None, index).is_empty() {
                let mut whole = Row::default();
                from.copy(&mut whole, index, 0..from.cols, None, places);
                whole.runs.pop_if(|run| run.look == from.blank);
                whole.mend();
                whole
            } else {
                row.clone()
            };
        }
    }

    /// Adds some cells of a row to one that ends before them, with all that is in front of them. The row belongs to an
    /// area or to the page. Areas can only be in those with a smaller number.
    fn copy(
        &self,
        to: &mut Row,
        index: usize,
        cols: Range<usize>,
        outer: Option<usize>,
        places: &impl Places,
    ) {
        let mut boxes = places.over(outer, index);
        boxes.retain(|(area, _)| outer.is_none_or(|outer| *area > outer));
        if boxes.is_empty() {
            return self.copy_own(to, index, cols, outer, places);
        }
        let mut start = cols.start;
        while start < cols.end {
            let seen = self.over(index, start, &boxes);
            let mut others = start + 1..cols.end;
            let end = others.find(|col| self.over(index, *col, &boxes) != seen);
            let part = start..end.unwrap_or(cols.end);
            start = part.end;
            match seen {
                Some((area, row)) => self.copy(to, row, part, Some(area), places),
                None => self.copy_own(to, index, part, outer, places),
            }
        }
    }

    /// The same without what is in front of them.
    fn copy_own(
        &self,
        to: &mut Row,
        index: usize,
        cols: Range<usize>,
        outer: Option<usize>,
        places: &impl Places,
    ) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let mut start = cols.start;
        let seen = row.runs(cols.clone()).map(|(cols, look)| (cols, *look));
        let mut parts: Vec<_> = seen.inspect(|(cols, _)| start = cols.end).collect();
        parts.push((start..cols.end, self.blank));
        for (cols, look) in parts.into_iter().filter(|(cols, _)| !cols.is_empty()) {
            if look.frame.is_some() && look.own_frame().is_none() {
                let area = look.hole();
                let area = area.filter(|area| outer.is_none_or(|outer| *area > outer));
                match area.and_then(|area| Some((area, places.source(area, index)?))) {
                    Some((area, row)) => self.copy(to, row, cols, Some(area), places),
                    None => {
                        let empty = Look {
                            frame: None,
                            ..look
                        };
                        to.add_run(cols, self.blank, empty);
                    }
                }
                continue;
            }
            for col in cols.start..cols.end.min(row.letters.len()) {
                // Only a part of a large letter can be here, and the first of its cells is the one that counts.
                let letter = row.letter(col);
                let is_before = letter == PAD && row.home(col) < cols.start;
                let is_lost = is_before && !to.goes_on(cols.start, look);
                to.set_letter(col, if is_lost { ' ' } else { letter });
                for (_, mark) in row.marks(col) {
                    to.add_mark(col, *mark);
                }
            }
            to.add_run(cols, self.blank, look);
        }
    }
}

impl Row {
    /// Whether the cell before a column belongs to the same text.
    fn goes_on(&self, col: usize, look: Look) -> bool {
        let last = self.runs.last().filter(|run| run.end as usize == col);
        last.is_some_and(|run| run.look.piece.is_some() && run.look.piece == look.piece)
    }

    /// Removes the halves of wide letters whose other half is not there.
    fn mend(&mut self) {
        for col in 0..self.letters.len() {
            let is_wide = |letter: char| !matches!(letter, REST | PAD) && char_width(letter) == 2;
            let letter = self.letters[col];
            let is_half = match letter {
                REST => !col
                    .checked_sub(1)
                    .is_some_and(|col| is_wide(self.letters[col])),
                _ => is_wide(letter) && self.letter(col + 1) != REST,
            };
            if is_half {
                self.marks.retain(|(at, _)| *at as usize != col);
                self.letters[col] = ' ';
            }
        }
    }
}
