//! Draws pictures with block characters.
//!
//! Each cell is split into two columns and three rows of blocks. A cell can only have two colors,
//! so its six blocks are divided into the two groups that change the picture the least.

use std::borrow::Cow;
use std::ops::Range;

use blitz_dom::node::{RasterImageData, SvgImageData};
use kurbo::{Point, Rect};
use resvg::tiny_skia::{Pixmap, Transform};

use crate::grid::{Grid, Rgb};

const BLOCK_COLS: usize = 2;
const BLOCK_ROWS: usize = 3;
const BLOCKS: usize = BLOCK_COLS * BLOCK_ROWS;
/// Pixels read per block in each direction. More would be slow for large photos and look the same.
const MAX_SAMPLES: usize = 8;
/// Largest width or height at which a vector image is drawn before it is reduced to blocks.
const MAX_SVG_SIZE: f64 = 2048.0;
/// Parts of a picture that are less opaque than this cannot be seen.
const LEAST_ALPHA: f32 = 0.02;

pub struct Picture<'a> {
    pub width: usize,
    pub height: usize,
    rgba: Cow<'a, [u8]>,
}

/// Where a picture goes on the grid, and which part of it.
pub struct Placement {
    pub cols: Range<i64>,
    pub rows: Range<i64>,
    /// The part of the picture that fills those cells, in the picture's pixels.
    pub source: Rect,
}

impl<'a> Picture<'a> {
    pub fn from_raster(image: &'a RasterImageData) -> Self {
        Self {
            width: image.width as usize,
            height: image.height as usize,
            rgba: Cow::Borrowed(image.data.as_ref()),
        }
    }

    /// Draws a vector image at about the given size.
    pub fn from_svg(svg: &SvgImageData, width: f64, height: f64) -> Option<Self> {
        let size = svg.tree.size();
        let (natural_width, natural_height) = (f64::from(size.width()), f64::from(size.height()));
        let scale = (width / natural_width)
            .max(height / natural_height)
            .min(MAX_SVG_SIZE / natural_width.max(natural_height));
        let mut pixmap = Pixmap::new(
            (natural_width * scale).ceil() as u32,
            (natural_height * scale).ceil() as u32,
        )?;
        let transform = Transform::from_scale(scale as f32, scale as f32);
        resvg::render(&svg.tree, transform, &mut pixmap.as_mut());
        Some(Self {
            width: pixmap.width() as usize,
            height: pixmap.height() as usize,
            rgba: Cow::Owned(pixmap.take_demultiplied()),
        })
    }

    /// The average color of an area, with red, green and blue already multiplied by alpha.
    fn average(&self, area: Rect) -> [f32; 4] {
        let mut sum = [0.0; 4];
        let mut count = 0.0;
        for y in samples(area.y0, area.y1, self.height) {
            for x in samples(area.x0, area.x1, self.width) {
                let start = (y * self.width + x) * 4;
                let Some(&[r, g, b, a]) = self.rgba.get(start..start + 4) else {
                    continue;
                };
                let alpha = f32::from(a) / 255.0;
                for (sum, value) in sum.iter_mut().zip([r, g, b]) {
                    *sum += f32::from(value) * alpha;
                }
                sum[3] += alpha;
                count += 1.0;
            }
        }
        sum.map(|value| if count > 0.0 { value / count } else { 0.0 })
    }

    /// Draws the picture over the grid's background. `visible` tells which cells to draw.
    pub fn draw(&self, grid: &mut Grid, place: &Placement, visible: impl Fn(i64, i64) -> bool) {
        let cols = (place.cols.end - place.cols.start) as f64;
        let rows = (place.rows.end - place.rows.start) as f64;
        let block_width = place.source.width() / (cols * BLOCK_COLS as f64);
        let block_height = place.source.height() / (rows * BLOCK_ROWS as f64);
        // Rows outside the grid cost nothing, however tall the picture is.
        for row in place.rows.start.max(0)..place.rows.end.min(grid.height() as i64) {
            for col in place.cols.start.max(0)..place.cols.end.min(grid.cols as i64) {
                if !visible(col, row) {
                    continue;
                }
                let blocks: [_; BLOCKS] = std::array::from_fn(|block| {
                    let x = (col - place.cols.start) as usize * BLOCK_COLS + block % BLOCK_COLS;
                    let y = (row - place.rows.start) as usize * BLOCK_ROWS + block / BLOCK_COLS;
                    let start = Point::new(
                        place.source.x0 + x as f64 * block_width,
                        place.source.y0 + y as f64 * block_height,
                    );
                    let end = Point::new(start.x + block_width, start.y + block_height);
                    self.average(Rect::from_points(start, end))
                });
                // Pages put clear pictures over text to make a link of it.
                if blocks.iter().all(|[.., alpha]| *alpha < LEAST_ALPHA) {
                    continue;
                }
                let background = grid.background(col, row).map(f32::from);
                let blocks = blocks.map(|[r, g, b, alpha]| {
                    let mix = |over: f32, under: f32| over + under * (1.0 - alpha);
                    [
                        mix(r, background[0]),
                        mix(g, background[1]),
                        mix(b, background[2]),
                    ]
                });
                let (c, fg, bg) = two_colors(&blocks);
                grid.put_picture(col, row, c, fg, bg);
            }
        }
    }
}

/// Positions of the pixels to read between two coordinates. There is always at least one.
fn samples(start: f64, end: f64, limit: usize) -> impl Iterator<Item = usize> {
    let last = limit.saturating_sub(1);
    let first = (start.max(0.0) as usize).min(last);
    let count = ((end.ceil() as usize).min(limit))
        .saturating_sub(first)
        .max(1);
    let step = count.div_ceil(MAX_SAMPLES);
    (first..first + count).step_by(step)
}

/// The character and its two colors that come closest to six blocks of color.
fn two_colors(blocks: &[[f32; 3]; BLOCKS]) -> (char, Rgb, Rgb) {
    // The last block is always background, because swapping the colors gives the same picture.
    let patterns = 0..1u32 << (BLOCKS - 1);
    let best = patterns
        .map(|pattern| split(blocks, pattern))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let (_, pattern, fg, bg) = best.unwrap_or_default();
    let round = |color: [f32; 3]| color.map(|value| value.round() as u8);
    (block_character(pattern), round(fg), round(bg))
}

/// Averages the blocks inside and outside a pattern, and measures how much that loses.
fn split(blocks: &[[f32; 3]; BLOCKS], pattern: u32) -> (f32, u32, [f32; 3], [f32; 3]) {
    // The eye is most sensitive to green and least to blue.
    const WEIGHTS: [f32; 3] = [0.3, 0.6, 0.1];
    let mut sums = [[0.0f32; 3]; 2];
    let mut counts = [0.0f32; 2];
    for (index, block) in blocks.iter().enumerate() {
        let side = (pattern >> index & 1) as usize;
        counts[side] += 1.0;
        for (sum, value) in sums[side].iter_mut().zip(block) {
            *sum += value;
        }
    }
    let mean = |side: usize| sums[side].map(|sum| sum / counts[side].max(1.0));
    let means = [mean(0), mean(1)];
    let error = blocks.iter().enumerate().map(|(index, block)| {
        let mean = means[(pattern >> index & 1) as usize];
        (0..3)
            .map(|i| WEIGHTS[i] * (block[i] - mean[i]).powi(2))
            .sum::<f32>()
    });
    (error.sum(), pattern, means[1], means[0])
}

/// The character that fills the blocks in a pattern. Blocks are numbered by row, from the top left.
fn block_character(pattern: u32) -> char {
    const LEFT_HALF: u32 = 0b010101;
    match pattern {
        0 => ' ',
        // Unicode has this one elsewhere, so the characters after it move up by one.
        LEFT_HALF => '▌',
        _ => char::from_u32(0x1FB00 + pattern - 1 - u32::from(pattern > LEFT_HALF)).unwrap_or(' '),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [f32; 3] = [255.0, 0.0, 0.0];
    const BLUE: [f32; 3] = [0.0, 0.0, 255.0];

    fn pattern(rows: [[[f32; 3]; 2]; 3]) -> (char, Rgb, Rgb) {
        two_colors(&[
            rows[0][0], rows[0][1], rows[1][0], rows[1][1], rows[2][0], rows[2][1],
        ])
    }

    #[test]
    fn characters_match_their_blocks() {
        let (red, blue) = ([255, 0, 0], [0, 0, 255]);
        assert_eq!(
            pattern([[RED, BLUE], [BLUE, BLUE], [BLUE, BLUE]]),
            ('🬀', red, blue)
        );
        assert_eq!(
            pattern([[RED, RED], [BLUE, BLUE], [BLUE, BLUE]]),
            ('🬂', red, blue)
        );
        assert_eq!(
            pattern([[RED, BLUE], [RED, BLUE], [RED, BLUE]]),
            ('▌', red, blue)
        );
        // Pattern 22 is the first one after the gap that the left half leaves.
        let after_gap = char::from_u32(0x1FB00 + 22 - 2).unwrap();
        assert_eq!(
            pattern([[BLUE, RED], [RED, BLUE], [RED, BLUE]]),
            (after_gap, red, blue)
        );
        assert_eq!(
            pattern([[RED, RED], [RED, RED], [RED, BLUE]]),
            ('🬝', red, blue)
        );
        assert_eq!(pattern([[RED, RED], [RED, RED], [RED, RED]]).2, red);
    }

    #[test]
    fn samples_stay_inside_the_picture() {
        assert_eq!(samples(0.0, 2.0, 10).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(samples(9.7, 10.4, 10).collect::<Vec<_>>(), [9]);
        assert_eq!(samples(40.0, 50.0, 10).collect::<Vec<_>>(), [9]);
        assert!(samples(0.0, 9000.0, 9000).count() <= MAX_SAMPLES);
    }
}
