//! Colors that lie over pictures which the terminal draws itself.
//!
//! Pages put dark layers and gradients over photos, so that people can read the text on them. The terminal cannot
//! mix colors like that. So the pixels of a picture get these colors before the terminal gets the picture.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::grid::Rgb;

/// How much a color can change from one cell to the next if it belongs to a gradient, from 0 to 1.
const SHADE: f32 = 16.0 / 255.0;

/// A color in front of a picture, with alpha as the last value.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, Serialize, Deserialize)]
pub struct Wash([u8; 4]);

/// The same with values from 0 to 1, where red, green and blue are already multiplied by alpha.
type Coat = [f32; 4];

impl Wash {
    fn coat(self) -> Coat {
        let [r, g, b, alpha] = self.0.map(|part| f32::from(part) / 255.0);
        [r * alpha, g * alpha, b * alpha, alpha]
    }

    fn of([r, g, b, alpha]: Coat) -> Self {
        let part = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
        match part(alpha) {
            0 => Self::default(),
            opacity => Self([part(r / alpha), part(g / alpha), part(b / alpha), opacity]),
        }
    }

    pub fn is_clear(self) -> bool {
        self == Self::default()
    }

    /// This with another color in front of it.
    pub fn behind(self, [r, g, b, alpha]: [f32; 4]) -> Self {
        let front = [r * alpha, g * alpha, b * alpha, alpha];
        let coat = self.coat();
        Self::of(std::array::from_fn(|part| {
            front[part] + coat[part] * (1.0 - alpha)
        }))
    }

    /// What it looks like if only `share` of it is seen, and `other` in the rest.
    pub fn mixed(self, other: Self, share: f32) -> Self {
        let (own, other) = (self.coat(), other.coat());
        Self::of(std::array::from_fn(|part| {
            own[part] * share + other[part] * (1.0 - share)
        }))
    }

    /// Changes its color, but not how opaque it is.
    pub fn with_color(self, change: impl Fn(Rgb) -> Rgb) -> Self {
        let Self([r, g, b, alpha]) = self;
        let [r, g, b] = change([r, g, b]);
        if alpha == 0 {
            self
        } else {
            Self([r, g, b, alpha])
        }
    }
}

/// The colors in front of a part of a picture.
#[derive(Default, Hash)]
pub struct Washes(Vec<(u32, Range<u32>, Wash)>);

impl Washes {
    /// Notes a color for some columns of a row, counted from the start of the part.
    pub fn add(&mut self, row: u32, cols: Range<u32>, wash: Wash) {
        if wash.is_clear() {
            return;
        }
        match self.0.last_mut() {
            Some((last, before, same)) if (*last, before.end, *same) == (row, cols.start, wash) => {
                before.end = cols.end;
            }
            _ => self.0.push((row, cols, wash)),
        }
    }

    /// Stands for all of them. Zero if there are none.
    pub fn digest(&self) -> u64 {
        if self.0.is_empty() {
            return 0;
        }
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish().max(1)
    }

    /// Changes the pixels of the part, which has this many columns and rows. Each pixel has four bytes, and red,
    /// green and blue are not multiplied by alpha. What is clear stays clear.
    pub fn color(&self, pixels: &mut [u8], (cols, rows): (usize, usize), cell: (u16, u16)) {
        if self.0.is_empty() {
            return;
        }
        let mut coats = Coats {
            cols,
            all: vec![[0.0; 4]; cols * rows],
        };
        for (row, places, wash) in &self.0 {
            let start = *row as usize * cols;
            let places = start + places.start as usize..start + places.end as usize;
            if let Some(coats) = coats.all.get_mut(places) {
                coats.fill(wash.coat());
            }
        }
        let (width, height) = (usize::from(cell.0), usize::from(cell.1));
        for (index, row) in pixels.chunks_exact_mut(cols * width * 4).enumerate() {
            let (row_of_cells, y) = (index / height, index % height);
            let down = Step::at(y, height);
            for (col, part) in row.chunks_exact_mut(width * 4).enumerate() {
                let near = coats.near((col, row_of_cells), down);
                let is_even = near.iter().all(|coat| *coat == near[0]);
                if is_even && near[0][3] == 0.0 {
                    continue;
                }
                for (x, pixel) in part.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let coat = if is_even {
                        near[0]
                    } else {
                        mix(near, Step::at(x, width), down)
                    };
                    for (value, over) in pixel[..3].iter_mut().zip(coat) {
                        let mixed = f32::from(*value) * (1.0 - coat[3]) + over * 255.0;
                        *value = mixed.round() as u8;
                    }
                }
            }
        }
    }
}

/// Where a pixel is between the middle of its cell and that of the next one.
#[derive(Clone, Copy)]
struct Step {
    is_before: bool,
    /// From 0 to a half.
    share: f32,
}

impl Step {
    fn at(pixel: usize, size: usize) -> Self {
        let place = (pixel as f32 + 0.5) / size as f32 - 0.5;
        Self {
            is_before: place < 0.0,
            share: place.abs(),
        }
    }
}

struct Coats {
    cols: usize,
    all: Vec<Coat>,
}

impl Coats {
    /// The colors that matter in the half of a cell that is nearer to the row before or after it: those of the
    /// cell, and of its neighbors on the left and on the right, each with the one above or below it. Without
    /// this, a gradient would have steps. Where the color changes a lot, there is an edge that has to stay.
    fn near(&self, (col, row): (usize, usize), down: Step) -> [Coat; 6] {
        let own = self.all[row * self.cols + col];
        let beside = |row: Option<usize>| {
            let at = |col: Option<usize>| {
                let place = col.filter(|col| *col < self.cols).zip(row);
                let coat = place.and_then(|(col, row)| self.all.get(row * self.cols + col));
                let is_near = |coat: &&Coat| {
                    let mut parts = coat.iter().zip(own);
                    parts.all(|(part, own)| (part - own).abs() <= SHADE)
                };
                coat.filter(is_near).copied().unwrap_or(own)
            };
            [at(Some(col)), at(col.checked_sub(1)), at(Some(col + 1))]
        };
        let next = match down.is_before {
            true => row.checked_sub(1),
            false => Some(row + 1),
        };
        let ([own, left, right], [next, next_left, next_right]) = (beside(Some(row)), beside(next));
        [own, left, right, next, next_left, next_right]
    }
}

fn mix(near: [Coat; 6], across: Step, down: Step) -> Coat {
    let side = if across.is_before { 1 } else { 2 };
    std::array::from_fn(|part| {
        let row = |first: usize| {
            near[first][part] * (1.0 - across.share) + near[first + side][part] * across.share
        };
        row(0) * (1.0 - down.share) + row(3) * down.share
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 0.5];

    /// Colors white pixels, and gives the red part of each in a row of them.
    fn row_of(washes: &Washes, size: (usize, usize), cell: (u16, u16), y: usize) -> Vec<u8> {
        let width = size.0 * usize::from(cell.0);
        let mut pixels = vec![255; width * size.1 * usize::from(cell.1) * 4];
        washes.color(&mut pixels, size, cell);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
        let row = &pixels[y * width * 4..(y + 1) * width * 4];
        row.iter().step_by(4).copied().collect()
    }

    #[test]
    fn colors_add_up() {
        let dark = Wash::default().behind(BLACK);
        assert_eq!(dark, Wash([0, 0, 0, 128]));
        assert_eq!(dark.behind([0.0; 4]), dark);
        assert_eq!(dark.behind(BLACK), Wash([0, 0, 0, 192]));
        assert_eq!(dark.behind([1.0, 0.0, 0.0, 1.0]), Wash([255, 0, 0, 255]));
        // Half of the light comes from white now, and a quarter from the picture.
        let gray = dark.behind([1.0, 1.0, 1.0, 0.5]);
        assert_eq!(gray, Wash([170, 170, 170, 192]));
        assert_eq!(dark.mixed(Wash::default(), 0.5), Wash([0, 0, 0, 64]));
        assert_eq!(dark.mixed(dark, 0.3), dark);
        assert!(Wash::default().mixed(Wash::default(), 0.5).is_clear());
    }

    #[test]
    fn only_the_right_cells_change() {
        let mut washes = Washes::default();
        assert_eq!(washes.digest(), 0);
        washes.add(0, 0..4, Wash::default());
        assert_eq!(washes.digest(), 0);
        let dark = Wash::default().behind(BLACK);
        washes.add(1, 1..2, dark);
        washes.add(1, 2..3, dark);
        assert_eq!(washes.0.len(), 1);
        let digest = washes.digest();
        assert_eq!(row_of(&washes, (4, 2), (2, 3), 2), [255; 8]);
        let row = [255, 255, 127, 127, 127, 127, 255, 255];
        assert_eq!(row_of(&washes, (4, 2), (2, 3), 3), row);
        assert_eq!(row_of(&washes, (4, 2), (2, 3), 5), row);
        // What does not fit is left out.
        washes.add(7, 0..4, dark);
        assert_ne!(washes.digest(), digest);
        assert_eq!(row_of(&washes, (4, 2), (2, 3), 5), row);
    }

    #[test]
    fn gradients_have_no_steps() {
        let mut washes = Washes::default();
        for row in 0..20 {
            let alpha = row as f32 * 0.04;
            let wash = Wash::default().behind([0.0, 0.0, 0.0, alpha]);
            washes.add(row, 0..3, wash);
        }
        let column: Vec<_> = (0..200)
            .map(|y| row_of(&washes, (3, 20), (4, 10), y)[5])
            .collect();
        let mut steps = column.windows(2).map(|pair| pair[0].abs_diff(pair[1]));
        assert!(steps.all(|step| step <= 2), "{column:?}");
        assert!(column.is_sorted_by(|a, b| a >= b) && column[199] < 70);
    }
}
