//! Finds out what the round corners of a box leave of its cells.

use std::hash::{Hash, Hasher};
use std::ops::Range;

use kurbo::{Rect, Size};
use style::properties::ComputedValues;
use style::values::computed::BorderCornerRadius;

use crate::grid::Share;
use crate::layer::pixels;
use crate::picture::{BLOCK_COLS, BLOCK_ROWS, BLOCKS};

/// A block that loses less than this looks like a whole one. So most of the many corners that are only a bit
/// round stay as they are.
const LEAST_CUT: f64 = 0.25;
/// In how many lines a block is measured.
const LINES: usize = 8;

/// A box with round corners, at the cells in which it is drawn.
#[derive(Clone, PartialEq, Debug)]
pub struct Corners {
    cols: Range<i64>,
    rows: Range<i64>,
    /// How large a cell is in pixels of the box. Boxes rarely fill their cells exactly.
    cell: Size,
    size: Size,
    /// From the top left one, clockwise.
    radii: [Size; 4],
    /// The rows between the upper and the lower corners.
    whole: Range<i64>,
}

impl Corners {
    /// The corners of a box, or of an area inside of it, such as a picture with space around it. Nothing if
    /// nobody would see that they are round. `cells` tells which columns and rows are in an area.
    pub fn within(
        style: &ComputedValues,
        border_box: Rect,
        area: Rect,
        cells: impl Fn(Rect) -> (Range<i64>, Range<i64>),
    ) -> Option<Self> {
        let outer = border_box.size();
        let radii = radii_of(style, outer)?;
        let gap = |from: f64, to: f64| (to - from).max(0.0);
        let (left, right) = (gap(border_box.x0, area.x0), gap(area.x1, border_box.x1));
        let (top, bottom) = (gap(border_box.y0, area.y0), gap(area.y1, border_box.y1));
        let gaps = [(left, top), (right, top), (right, bottom), (left, bottom)];
        let radii = std::array::from_fn(|corner| {
            let (radius, (across, down)) = (radii[corner], gaps[corner]);
            Size::new(gap(across, radius.width), gap(down, radius.height))
        });
        Self::at(cells(area), area.size(), radii)
    }

    pub fn at(
        (cols, rows): (Range<i64>, Range<i64>),
        size: Size,
        radii: [Size; 4],
    ) -> Option<Self> {
        if cols.is_empty() || rows.is_empty() || size.is_zero_area() {
            return None;
        }
        let cell = Size::new(
            size.width / (cols.end - cols.start) as f64,
            size.height / (rows.end - rows.start) as f64,
        );
        let (first, last) = ((cols.start, rows.start), (cols.end - 1, rows.end - 1));
        let places = [first, (last.0, first.1), last, (first.0, last.1)];
        let radii = fitted(radii, size);
        let rows_of = |one: Size, other: Size| {
            let radii = [one, other].into_iter();
            let heights = radii.filter(|it| it.width > 0.0).map(|it| it.height);
            (heights.fold(0.0, f64::max) / cell.height).ceil() as i64
        };
        let whole =
            rows.start + rows_of(radii[0], radii[1])..rows.end - rows_of(radii[2], radii[3]);
        let corners = Self {
            cols,
            rows,
            cell,
            size,
            radii,
            whole,
        };
        let mut places = places.iter();
        let is_cut = |(col, row): &(i64, i64)| corners.share(*col, *row).0 != [1.0; BLOCKS];
        places.any(is_cut).then_some(corners)
    }

    /// How much is left of the blocks of a cell, and in which column this can change.
    pub fn share(&self, col: i64, row: i64) -> (Share, i64) {
        const WHOLE: Share = [1.0; BLOCKS];
        if !self.rows.contains(&row) || col >= self.cols.end {
            return (WHOLE, i64::MAX);
        }
        if col < self.cols.start {
            return (WHOLE, self.cols.start);
        }
        let place = Size::new(
            (col - self.cols.start) as f64 * self.cell.width,
            (row - self.rows.start) as f64 * self.cell.height,
        );
        let (top, bottom) = (place.height, place.height + self.cell.height);
        // Round corners are widest at the ends of the box.
        let [above, below] = [self.cuts(top), self.cuts(bottom)];
        let (left, right) = (above.0.max(below.0), above.1.max(below.1));
        if place.width >= left && place.width + self.cell.width <= self.size.width - right {
            let whole = ((self.size.width - right - place.width) / self.cell.width) as i64;
            return (WHOLE, col + whole.max(1));
        }
        let block = Size::new(
            self.cell.width / BLOCK_COLS as f64,
            self.cell.height / BLOCK_ROWS as f64,
        );
        let share = std::array::from_fn(|index| {
            let x = place.width + (index % BLOCK_COLS) as f64 * block.width;
            let y = place.height + (index / BLOCK_COLS) as f64 * block.height;
            let lines = (0..LINES).map(|line| {
                let y = y + (line as f64 + 0.5) / LINES as f64 * block.height;
                let (left, right) = self.cuts(y);
                let (start, end) = (x.max(left), (x + block.width).min(self.size.width - right));
                (end - start).max(0.0)
            });
            let share = lines.sum::<f64>() / LINES as f64 / block.width;
            if share > 1.0 - LEAST_CUT {
                1.0
            } else {
                share as f32
            }
        });
        (share, col + 1)
    }

    /// The same corners as seen from another cell.
    pub fn seen_from(&self, (col, row): (i64, i64)) -> Self {
        let shift = |range: &Range<i64>, by: i64| range.start - by..range.end - by;
        Self {
            cols: shift(&self.cols, col),
            rows: shift(&self.rows, row),
            whole: shift(&self.whole, row),
            ..self.clone()
        }
    }

    /// Lets the pixels of a picture fade that are outside of the box. They are those in the given columns and rows
    /// of pixels from the cell where the columns and rows of the corners start to count. `cell` is the size of a
    /// cell in pixels.
    pub fn trim(
        &self,
        colors: &mut [[f32; 4]],
        cols: &Range<u32>,
        rows: &Range<u32>,
        cell: (u16, u16),
    ) {
        /// In how many lines a pixel is measured.
        const LINES: usize = 4;
        let cell = Size::new(cell.0.into(), cell.1.into());
        // How large a pixel is in the box.
        let pixel = Size::new(self.cell.width / cell.width, self.cell.height / cell.height);
        let left = self.cols.start as f64 * self.cell.width;
        let top = self.rows.start as f64 * self.cell.height;
        for (y, colors) in rows.clone().zip(colors.chunks_mut(cols.len().max(1))) {
            if !self.cuts_in((f64::from(y) / cell.height) as i64) {
                continue;
            }
            let lines: [_; LINES] = std::array::from_fn(|line| {
                let part = (line as f64 + 0.5) / LINES as f64;
                let (from_left, from_right) = self.cuts((f64::from(y) + part) * pixel.height - top);
                (from_left, self.size.width - from_right)
            });
            for (x, color) in cols.clone().zip(colors) {
                let start = f64::from(x) * pixel.width - left;
                let end = start + pixel.width;
                let shares = lines
                    .iter()
                    .map(|(from, to)| (end.min(*to) - start.max(*from)).max(0.0));
                let share = shares.sum::<f64>() / LINES as f64 / pixel.width;
                if share < 1.0 {
                    *color = color.map(|part| part * share as f32);
                }
            }
        }
    }

    /// Whether something can be missing in a row.
    pub fn cuts_in(&self, row: i64) -> bool {
        self.rows.contains(&row) && !self.whole.contains(&row)
    }

    /// How much is missing at the left and right of a line.
    fn cuts(&self, y: f64) -> (f64, f64) {
        let [top_left, top_right, bottom_right, bottom_left] = self.radii;
        let below = self.size.height - y;
        let cut = |radius: Size, from_end: f64| {
            if from_end >= radius.height || radius.width == 0.0 {
                return 0.0;
            }
            let away = 1.0 - from_end.max(0.0) / radius.height;
            radius.width * (1.0 - (1.0 - away * away).sqrt())
        };
        (
            cut(top_left, y).max(cut(bottom_left, below)),
            cut(top_right, y).max(cut(bottom_right, below)),
        )
    }
}

impl Hash for Corners {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (&self.cols, &self.rows).hash(state);
        let sizes = [self.cell, self.size].into_iter().chain(self.radii);
        for Size { width, height } in sizes {
            (width.to_bits(), height.to_bits()).hash(state);
        }
    }
}

/// The radii of the corners of a box, if any of them is round.
pub fn radii_of(style: &ComputedValues, size: Size) -> Option<[Size; 4]> {
    let border = style.get_border();
    let all = [
        &border.border_top_left_radius,
        &border.border_top_right_radius,
        &border.border_bottom_right_radius,
        &border.border_bottom_left_radius,
    ];
    radii(all, size, size)
}

/// The same for some radii. `whole` is what their percentages are parts of.
pub fn radii(all: [&BorderCornerRadius; 4], whole: Size, size: Size) -> Option<[Size; 4]> {
    let radii = all.map(|radius| {
        let (width, height) = (&radius.0.width.0, &radius.0.height.0);
        Size::new(pixels(width, whole.width), pixels(height, whole.height))
    });
    let is_round = |radius: &Size| !radius.is_zero_area();
    radii.iter().any(is_round).then(|| fitted(radii, size))
}

/// Makes all corners smaller until they have room beside each other.
fn fitted(radii: [Size; 4], size: Size) -> [Size; 4] {
    let [top_left, top_right, bottom_right, bottom_left] = radii;
    let sides = [
        (size.width, top_left.width + top_right.width),
        (size.width, bottom_left.width + bottom_right.width),
        (size.height, top_left.height + bottom_left.height),
        (size.height, top_right.height + bottom_right.height),
    ];
    let scales = sides.iter().filter(|(_, needed)| *needed > 0.0);
    let scale = scales
        .map(|(room, needed)| room / needed)
        .fold(1.0, f64::min);
    radii.map(|radius| radius * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell_font::{CELL_H, CELL_W};

    fn even(cols: i64, rows: i64, radius: f64) -> Option<Corners> {
        let size = Size::new(cols as f64 * CELL_W, rows as f64 * CELL_H);
        Corners::at((0..cols, 0..rows), size, [Size::new(radius, radius); 4])
    }

    /// The blocks of a box, with a dot where most of one is missing.
    fn drawn(corners: &Corners) -> Vec<String> {
        let rows = corners.rows.start * BLOCK_ROWS as i64..corners.rows.end * BLOCK_ROWS as i64;
        let row = |y: i64| {
            let cols = corners.cols.start * BLOCK_COLS as i64..corners.cols.end * BLOCK_COLS as i64;
            let block = |x: i64| {
                let (cols, rows) = (BLOCK_COLS as i64, BLOCK_ROWS as i64);
                let (share, _) = corners.share(x / cols, y / rows);
                match share[(y % rows * cols + x % cols) as usize] {
                    share if share >= 0.5 => '#',
                    _ => '.',
                }
            };
            cols.map(block).collect()
        };
        rows.map(row).collect()
    }

    #[test]
    fn circles_are_round() {
        assert_eq!(
            drawn(&even(4, 2, 100.0).unwrap()),
            [
                "..####..", ".######.", "########", "########", ".######.", "..####.."
            ]
        );
    }

    #[test]
    fn corners_that_are_hardly_round_do_not_count() {
        for radius in [0.0, 1.0, 2.0, 3.0, 4.0] {
            assert!(even(10, 3, radius).is_none(), "{radius}");
        }
        for radius in [6.0, 8.0, 30.0] {
            assert!(even(10, 3, radius).is_some(), "{radius}");
        }
    }

    #[test]
    fn what_is_left_adds_up_to_the_area() {
        // The rest is what makes a circle smaller than the square around it.
        for radius in [40.0_f64, 100.0, 170.0] {
            let corners = even(50, 25, radius).unwrap();
            let share = |(col, row)| corners.share(col, row).0.iter().sum::<f32>();
            let places = (0..25).flat_map(|row| (0..50).map(move |col| (col, row)));
            let sum = f64::from(places.map(share).sum::<f32>()) / BLOCKS as f64;
            let missing = (50.0 * 25.0 - sum) * CELL_W * CELL_H;
            let expected = (4.0 - std::f64::consts::PI) * radius * radius;
            // Blocks that lose only a bit count as whole ones.
            let ratio = missing / expected;
            assert!((0.85..=1.0).contains(&ratio), "{radius}: {ratio}");
        }
    }

    #[test]
    fn columns_that_look_the_same_are_skipped() {
        let corners = even(40, 9, 24.0).unwrap();
        for row in -1..10 {
            let mut col = -2;
            while col < 42 {
                let (share, end) = corners.share(col, row);
                assert!(end > col);
                for other in col..end.min(42) {
                    assert_eq!(corners.share(other, row).0, share, "{other}, {row}");
                }
                col = end;
            }
        }
        let rows: Vec<_> = (-1..10).filter(|row| corners.cuts_in(*row)).collect();
        assert_eq!(rows, [0, 1, 7, 8]);
        let is_whole = |row| (0..40).all(|col| corners.share(col, row).0 == [1.0; BLOCKS]);
        assert!((2..7).all(is_whole));
    }

    #[test]
    fn corners_get_smaller_where_they_have_no_room() {
        let size = Size::new(100.0, 40.0);
        let round = |radius| Size::new(radius, radius);
        assert_eq!(fitted([round(9.0); 4], size), [round(9.0); 4]);
        assert_eq!(fitted([round(500.0); 4], size), [round(20.0); 4]);
        let one = [round(80.0), Size::ZERO, Size::ZERO, Size::ZERO];
        assert_eq!(fitted(one, size)[0], round(40.0));
    }
}
