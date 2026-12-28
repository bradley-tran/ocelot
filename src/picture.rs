//! Draws pictures with block characters.
//!
//! Each cell is split into two columns and three rows of blocks. A cell can only have two colors,
//! so its six blocks are divided into the two groups that change the picture the least.

use std::borrow::Cow;
use std::ops::Range;

use blitz_dom::node::{RasterImageData, SvgImageData};
use kurbo::{Point, Rect, Size, Vec2};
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
    /// Whether red, green and blue are already multiplied by alpha.
    is_multiplied: bool,
    /// Whether it may have thin lines that matter, as charts do.
    has_lines: bool,
}

/// Where a picture goes on the grid, and which part of it.
pub struct Placement {
    pub cols: Range<i64>,
    pub rows: Range<i64>,
    /// The part of the picture that fills those cells, in the picture's pixels.
    pub source: Rect,
}

/// What a picture shows in a cell.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Hidden,
    /// One color for a text that goes over it.
    Behind,
    Full,
}

impl<'a> Picture<'a> {
    pub fn from_raster(image: &'a RasterImageData) -> Self {
        Self {
            width: image.width as usize,
            height: image.height as usize,
            rgba: Cow::Borrowed(image.data.as_ref()),
            is_multiplied: false,
            has_lines: false,
        }
    }

    pub fn from_drawing(drawing: &'a Pixmap) -> Self {
        Self {
            width: drawing.width() as usize,
            height: drawing.height() as usize,
            rgba: Cow::Borrowed(drawing.data()),
            is_multiplied: true,
            has_lines: true,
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
            rgba: Cow::Owned(pixmap.take()),
            is_multiplied: true,
            has_lines: true,
        })
    }

    /// The colors in an area, with red, green and blue already multiplied by alpha.
    fn colors(&self, area: Rect) -> impl Iterator<Item = [f32; 4]> {
        let rows = samples(area.y0, area.y1, self.height);
        rows.flat_map(move |y| {
            samples(area.x0, area.x1, self.width).filter_map(move |x| {
                let start = (y * self.width + x) * 4;
                let &[r, g, b, a] = self.rgba.get(start..start + 4)?.as_array()?;
                let alpha = f32::from(a) / 255.0;
                let factor = if self.is_multiplied { 1.0 } else { alpha };
                let [r, g, b] = [r, g, b].map(|value| f32::from(value) * factor);
                Some([r, g, b, alpha])
            })
        })
    }

    fn average(&self, area: Rect) -> [f32; 4] {
        let mut sum = [0.0; 4];
        let mut count = 0.0;
        for color in self.colors(area) {
            for (sum, value) in sum.iter_mut().zip(color) {
                *sum += value;
            }
            count += 1.0;
        }
        sum.map(|value| if count > 0.0 { value / count } else { 0.0 })
    }

    /// The colors of all blocks in the given rows, with stronger lines. A line that is thinner than a
    /// block would almost have the color of what is around it.
    fn with_lines(&self, blocks: &Blocks, rows: Range<usize>) -> Vec<[f32; 4]> {
        /// How much stronger lines get, but never more than they are in the picture.
        const GAIN: f32 = 2.4;
        /// Lines have the same on both sides, unlike the edges of something large.
        const ALIKE: f32 = 0.25;
        let cols = blocks.cols;
        let places = rows.clone().flat_map(|y| (0..cols).map(move |x| (x, y)));
        let plain: Vec<_> = places
            .clone()
            .map(|(x, y)| self.average(blocks.area(x, y)))
            .collect();
        let at = |x: usize, y: usize| plain[(y - rows.start) * cols + x];
        let line = |x: usize, y: usize| {
            let color = at(x, y);
            // Two blocks away, because a line can touch two of them.
            let beside = (x >= 2 && x + 2 < cols).then(|| [at(x - 2, y), at(x + 2, y)]);
            let above =
                (y >= rows.start + 2 && y + 2 < rows.end).then(|| [at(x, y - 2), at(x, y + 2)]);
            let grounds = [beside, above].into_iter().flatten().filter_map(|[a, b]| {
                let ground = std::array::from_fn(|part| f32::midpoint(a[part], b[part]));
                let height = distance(color, ground);
                (height > 0.0 && distance(a, b) <= height * ALIKE).then_some((height, ground))
            });
            let Some((height, ground)) = grounds.max_by(|a, b| a.0.total_cmp(&b.0)) else {
                return color;
            };
            let colors = self.colors(blocks.area(x, y));
            let strongest = colors
                .map(|color| distance(color, ground))
                .fold(0.0, f32::max);
            let gain = GAIN.min(strongest / height).max(1.0);
            std::array::from_fn(|part| ground[part] + (color[part] - ground[part]) * gain)
        };
        places.map(|(x, y)| line(x, y)).collect()
    }

    /// Draws the picture over the grid's background. `look` tells what each cell is for.
    pub fn draw(&self, grid: &mut Grid, place: &Placement, look: impl Fn(i64, i64) -> Look) {
        let all = Blocks::of(place);
        // Rows outside the grid cost nothing, however tall the picture is.
        let rows = place.rows.start.max(0)..place.rows.end.min(grid.height() as i64);
        let known = (self.has_lines && !rows.is_empty()).then(|| {
            let [start, end] =
                [rows.start, rows.end].map(|row| (row - place.rows.start) as usize * BLOCK_ROWS);
            (start, self.with_lines(&all, start..end))
        });
        for row in rows {
            for col in place.cols.start.max(0)..place.cols.end.min(grid.cols as i64) {
                let look = look(col, row);
                if look == Look::Hidden {
                    continue;
                }
                let blocks: [_; BLOCKS] = std::array::from_fn(|block| {
                    let x = (col - place.cols.start) as usize * BLOCK_COLS + block % BLOCK_COLS;
                    let y = (row - place.rows.start) as usize * BLOCK_ROWS + block / BLOCK_COLS;
                    match &known {
                        Some((first, colors)) => colors[(y - first) * all.cols + x],
                        None => self.average(all.area(x, y)),
                    }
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
                let (c, fg, bg) = match look {
                    Look::Behind => {
                        let color = main_color(&blocks);
                        (' ', color, color)
                    }
                    _ => two_colors(&blocks),
                };
                grid.put_picture((col, row), c, [fg, bg], look == Look::Behind);
            }
        }
    }
}

/// Where the blocks of a picture are in it.
struct Blocks {
    cols: usize,
    origin: Point,
    size: Size,
}

impl Blocks {
    fn of(place: &Placement) -> Self {
        let cols = (place.cols.end - place.cols.start) as usize * BLOCK_COLS;
        let rows = (place.rows.end - place.rows.start) as usize * BLOCK_ROWS;
        Self {
            cols,
            origin: place.source.origin(),
            size: Size::new(
                place.source.width() / cols as f64,
                place.source.height() / rows as f64,
            ),
        }
    }

    fn area(&self, x: usize, y: usize) -> Rect {
        let away = Vec2::new(x as f64 * self.size.width, y as f64 * self.size.height);
        Rect::from_origin_size(self.origin + away, self.size)
    }
}

/// How different two colors are.
fn distance(a: [f32; 4], b: [f32; 4]) -> f32 {
    let parts = std::array::from_fn::<_, 4, _>(|part| (a[part] - b[part]).abs());
    parts[0] + parts[1] + parts[2] + parts[3] * 255.0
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

/// The color of the block that is most like the others.
fn main_color(blocks: &[[f32; 3]; BLOCKS]) -> Rgb {
    let distance =
        |a: &[f32; 3], b: &[f32; 3]| -> f32 { a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum() };
    let strangeness = |block| {
        blocks
            .iter()
            .map(|other| distance(block, other))
            .sum::<f32>()
    };
    let main = blocks
        .iter()
        .min_by(|a, b| strangeness(a).total_cmp(&strangeness(b)));
    main.map_or([0; 3], |color| color.map(|value| value.round() as u8))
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
    fn thin_lines_in_drawings_are_made_stronger() {
        // Blocks are 4 pixels wide, and a bit more than 5 pixels high.
        let blocks = Blocks::of(&Placement {
            cols: 0..8,
            rows: 0..3,
            source: Rect::new(0.0, 0.0, 64.0, 48.0),
        });
        let mut pixmap = Pixmap::new(64, 48).unwrap();
        pixmap.fill(resvg::tiny_skia::Color::WHITE);
        let black = resvg::tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 0, 255).unwrap();
        for y in 0..48 {
            // A line that is one pixel wide, and something large.
            pixmap.pixels_mut()[y * 64 + 9] = black;
            pixmap.pixels_mut()[y * 64 + 40..(y + 1) * 64].fill(black);
        }
        let picture = Picture::from_drawing(&pixmap);
        let plain = picture.average(blocks.area(2, 4))[0];
        let row = &picture.with_lines(&blocks, 0..9)[4 * blocks.cols..][..blocks.cols];
        let [line, beside, edge, inside] = [2, 4, 9, 10].map(|x| row[x][0]);
        assert!(plain > 180.0 && line < 110.0, "{plain} {line}");
        assert_eq!([beside, edge, inside], [255.0, 255.0, 0.0]);
    }

    #[test]
    fn samples_stay_inside_the_picture() {
        assert_eq!(samples(0.0, 2.0, 10).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(samples(9.7, 10.4, 10).collect::<Vec<_>>(), [9]);
        assert_eq!(samples(40.0, 50.0, 10).collect::<Vec<_>>(), [9]);
        assert!(samples(0.0, 9000.0, 9000).count() <= MAX_SAMPLES);
    }
}
