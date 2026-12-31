//! Puts rows together from several places of a grid.
//!
//! What is in an area that scrolls by itself is drawn below the page. The page has a hole for it, and what can be
//! seen of the area is copied in there. See `panes.rs`.

use std::ops::Range;

use super::{Grid, Id, Look, PAD, REST, Rgb, Row};
use crate::cell_font::char_width;

/// What the numbers of these areas have in [`Look::frame`], unlike those of frames.
const HOLE: Id = 1 << 31;

impl Look {
    /// The area that is seen here.
    pub(super) fn hole(&self) -> Option<usize> {
        let frame = self.frame.filter(|frame| frame & HOLE != 0)?;
        Some((frame & !HOLE) as usize)
    }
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
        self.set_frame(cols.clone(), rows.clone(), HOLE | area as Id);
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
        }
    }

    /// Takes some rows from another grid, and fills their holes. `source` tells which row is seen in the hole for
    /// an area, where that is in a given row.
    pub fn assemble(
        &mut self,
        from: &Self,
        rows: Range<usize>,
        source: &impl Fn(usize, usize) -> Option<usize>,
    ) {
        for index in rows.start..rows.end.min(self.rows.len()) {
            let Some(row) = from.rows.get(index) else {
                break;
            };
            let has_holes = row.runs.iter().any(|run| run.look.hole().is_some());
            self.rows[index] = if has_holes {
                let mut whole = Row::default();
                from.copy(&mut whole, index, 0..from.cols, 0, source);
                whole.runs.pop_if(|run| run.look == from.blank);
                whole.mend();
                whole
            } else {
                row.clone()
            };
        }
    }

    /// Adds some cells of a row to one that ends before them. Areas can only be in those with a smaller number.
    fn copy(
        &self,
        to: &mut Row,
        index: usize,
        cols: Range<usize>,
        least: usize,
        source: &impl Fn(usize, usize) -> Option<usize>,
    ) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let mut start = cols.start;
        let seen = row.runs(cols.clone()).map(|(cols, look)| (cols, *look));
        let mut parts: Vec<_> = seen.inspect(|(cols, _)| start = cols.end).collect();
        parts.push((start..cols.end, self.blank));
        for (cols, look) in parts.into_iter().filter(|(cols, _)| !cols.is_empty()) {
            if let Some(area) = look.hole() {
                match source(area, index).filter(|_| area >= least) {
                    Some(row) => self.copy(to, row, cols, area + 1, source),
                    None => to.add_run(cols, self.blank, self.blank),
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
