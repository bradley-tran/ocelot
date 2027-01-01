//! Draws pictures with block characters.
//!
//! Each cell is split into two columns and three rows of blocks. A cell can only have two colors,
//! so its six blocks are divided into the two groups that change the picture the least.

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use blitz_dom::node::{RasterImageData, SvgImageData};
use kurbo::{Point, Rect, Size, Vec2};
use resvg::tiny_skia::{Pixmap, Transform};
use rustc_hash::{FxHashMap, FxHasher};

use crate::colors::{Behind, fades_in_the_dark};
use crate::filters::Filter;
use crate::grid::{Grid, Id, Rgb, Sharp};
use crate::layer::Color4;
use crate::wash::Wash;

pub const BLOCK_COLS: usize = 2;
pub const BLOCK_ROWS: usize = 3;
pub const BLOCKS: usize = BLOCK_COLS * BLOCK_ROWS;
/// Pixels read per block in each direction. More would be slow for large photos and look the same.
const MAX_SAMPLES: usize = 8;
/// Largest width or height at which a vector image is drawn before it is reduced to blocks.
const MAX_SVG_SIZE: f64 = 2048.0;
/// Parts of a picture that are less opaque than this cannot be seen.
pub const LEAST_ALPHA: f32 = 0.02;
/// How much a picture fades behind its own texts. These are larger here than in the picture, so lines that were
/// beside them can be behind them.
const HAZE: f32 = 0.6;
/// Into how many parts a picture is divided in each direction to find out whether it has the same color
/// everywhere, and how much they can differ from the mean, out of 255.
const PARTS: usize = 32;
const EVEN: f32 = 10.0;

pub struct Picture<'a> {
    pub width: usize,
    pub height: usize,
    rgba: Cow<'a, [u8]>,
    /// Whether red, green and blue are already multiplied by alpha.
    is_multiplied: bool,
    /// Whether it may have thin lines that matter, as charts do.
    has_lines: bool,
    /// What [`Self::digest`] has found.
    digest: OnceCell<u64>,
    /// Stands for its file, if it comes from one. It never changes then.
    file: Option<u64>,
}

/// The colors of the blocks in a cell.
type Colors = [[f32; 4]; BLOCKS];
/// The cells of a picture, by rows. Those that nobody has asked for are empty.
type Cells = Rc<[OnceCell<Colors>]>;

/// The content of a picture, the part that is shown of it, in how many columns, and which rows of blocks its lines
/// were looked for in.
type Shown = (u64, [u64; 4], usize, Option<Range<usize>>);

/// What has been worked out for the pictures of a page. Scripts have the page drawn again and again, but its pictures
/// stay as they are, and large ones have many pixels for each cell.
#[derive(Default)]
struct Seen {
    pictures: FxHashMap<Shown, Cells>,
    /// How many cells all of them have.
    count: usize,
    /// How much of a part of a picture disappears on a dark ground, for its content, the part, and what happens to
    /// its colors.
    darkness: FxHashMap<(u64, [u64; 4], u64), f32>,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
}

impl Seen {
    /// How many cells are kept. This takes about 30 MB.
    const MOST: usize = 300_000;

    /// The cells of a picture in some place, unless they are too many.
    fn of(content: u64, place: &Placement, rows: Option<Range<usize>>) -> Option<Cells> {
        let source = &place.source;
        let length = |range: &Range<i64>| usize::try_from(range.end - range.start).ok();
        let (width, height) = (length(&place.cols)?, length(&place.rows)?);
        let count = width
            .checked_mul(height)
            .filter(|count| *count <= Self::MOST)?;
        let source = bits(*source);
        SEEN.with_borrow_mut(|seen| {
            let key = (content, source, width, rows);
            if let Some(cells) = seen.pictures.get(&key).filter(|cells| cells.len() == count) {
                return Some(cells.clone());
            }
            if seen.count + count > Self::MOST {
                *seen = Self::default();
            }
            let cells: Cells = std::iter::repeat_with(OnceCell::new).take(count).collect();
            seen.count += count;
            seen.pictures.insert(key, cells.clone());
            Some(cells)
        })
    }
}

/// Something like an area that can be compared exactly.
fn bits(area: Rect) -> [u64; 4] {
    [area.x0, area.y0, area.x1, area.y1].map(f64::to_bits)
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
    /// The same, for a light sheet that can become dark, see `sheets.rs`.
    Sheet,
    /// The page has it behind its texts. It only hides something if it is opaque enough, or never.
    Backdrop {
        hides: bool,
        is_emblem: bool,
    },
}

impl<'a> Picture<'a> {
    pub fn from_raster(image: &'a RasterImageData) -> Self {
        Self {
            width: image.width as usize,
            height: image.height as usize,
            rgba: Cow::Borrowed(image.data.as_ref()),
            is_multiplied: false,
            has_lines: false,
            digest: OnceCell::new(),
            file: Some(image.data.id()),
        }
    }

    pub fn from_drawing(drawing: &'a Pixmap) -> Self {
        Self {
            width: drawing.width() as usize,
            height: drawing.height() as usize,
            rgba: Cow::Borrowed(drawing.data()),
            is_multiplied: true,
            has_lines: true,
            digest: OnceCell::new(),
            file: None,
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
            digest: OnceCell::new(),
            file: None,
        })
    }

    /// Draws a vector image for a place of exactly this size. Long ones only have fewer details along their
    /// longer side.
    pub fn from_svg_in(svg: &SvgImageData, size: Size) -> Option<Self> {
        let [width, height] = [size.width, size.height].map(|side| side.ceil().min(MAX_SVG_SIZE));
        let mut pixmap = Pixmap::new(width as u32, height as u32)?;
        let transform = svg.viewport_transform(size.width as f32, size.height as f32);
        let transform =
            transform.post_scale((width / size.width) as f32, (height / size.height) as f32);
        resvg::render(&svg.tree, transform, &mut pixmap.as_mut());
        Some(Self {
            width: pixmap.width() as usize,
            height: pixmap.height() as usize,
            rgba: Cow::Owned(pixmap.take()),
            is_multiplied: true,
            has_lines: true,
            digest: OnceCell::new(),
            file: None,
        })
    }

    /// Where it goes if it fills the area `whole`, but only a part of that is shown. `cells` tells which columns
    /// and rows are in an area.
    pub fn placement(
        &self,
        whole: Rect,
        shown: Rect,
        cells: impl Fn(Rect) -> (Range<i64>, Range<i64>),
    ) -> Placement {
        let (cols, rows) = cells(shown);
        let size = Size::new(self.width as f64, self.height as f64);
        Placement {
            cols,
            rows,
            source: part_of(size, whole, shown),
        }
    }

    /// Stands for all of its pixels.
    pub fn digest(&self) -> u64 {
        *self.digest.get_or_init(|| {
            let mut hasher = FxHasher::default();
            hasher.write_usize(self.width);
            hasher.write(&self.rgba);
            hasher.finish()
        })
    }

    /// The colors of the pixels in some columns and rows, if `part` of the picture fills an area with the size
    /// `whole`. Red, green and blue are already multiplied by alpha.
    pub fn pixels(
        &self,
        part: Rect,
        whole: Size,
        cols: &Range<u32>,
        rows: &Range<u32>,
    ) -> Vec<[f32; 4]> {
        let across = Spread::new(part.x0, part.width() / whole.width, cols, self.width);
        let down = Spread::new(part.y0, part.height() / whole.height, rows, self.height);
        let known = across.range();
        let mut colors = Vec::with_capacity(across.0.len() * down.0.len());
        // What a row of the new pixels gets from all rows of the picture that count for it.
        let mut row = vec![[0.0; 4]; known.len()];
        for (first, weights) in &down.0 {
            row.fill([0.0; 4]);
            for (y, weight) in (*first..).zip(weights) {
                let start = y * self.width;
                let from = (start + known.start) * 4..(start + known.end) * 4;
                let from = self.rgba.get(from).unwrap_or_default().as_chunks::<4>().0;
                for (sum, color) in row.iter_mut().zip(from) {
                    let [r, g, b, alpha] = color.map(f32::from);
                    let alpha = alpha / 255.0;
                    let factor = if self.is_multiplied { 1.0 } else { alpha };
                    let color = [r * factor, g * factor, b * factor, alpha];
                    for (sum, part) in sum.iter_mut().zip(color) {
                        *sum += part * weight;
                    }
                }
            }
            colors.extend(across.0.iter().map(|(first, weights)| {
                let mut color = [0.0; 4];
                for (from, weight) in row[first - known.start..].iter().zip(weights) {
                    for (sum, part) in color.iter_mut().zip(from) {
                        *sum += part * weight;
                    }
                }
                color
            }));
        }
        colors
    }

    /// Which of the pixels that [`Self::pixels`] can give depend on some columns and rows of the picture. All of
    /// them together have the size `whole`.
    pub fn touched(
        &self,
        part: Rect,
        whole: (u32, u32),
        (cols, rows): &(Range<usize>, Range<usize>),
    ) -> (Range<u32>, Range<u32>) {
        let along = |start: f64, length: f64, count: u32, limit: usize, old: &Range<usize>| {
            Spread::new(start, length / f64::from(count), &(0..count), limit).touched(old)
        };
        (
            along(part.x0, part.width(), whole.0, self.width, cols),
            along(part.y0, part.height(), whole.1, self.height, rows),
        )
    }

    /// How much memory it needs of its own, in bytes.
    pub fn weight(&self) -> usize {
        match &self.rgba {
            Cow::Owned(rgba) => rgba.len(),
            Cow::Borrowed(_) => 0,
        }
    }

    /// The mean color in a part of it, where all of it has the given size.
    pub fn mean(&self, part: Rect, size: Size) -> Color4 {
        let (across, down) = (
            self.width as f64 / size.width,
            self.height as f64 / size.height,
        );
        let [r, g, b, alpha] = self.average(Rect::new(
            part.x0 * across,
            part.y0 * down,
            part.x1 * across,
            part.y1 * down,
        ));
        [r / 255.0, g / 255.0, b / 255.0, alpha].map(f64::from)
    }

    /// Whether it has almost the same color everywhere, as the pictures of paper and cloth do.
    pub fn is_even(&self) -> bool {
        let whole = Rect::new(0.0, 0.0, self.width as f64, self.height as f64);
        let mean = self.average(whole);
        let (cols, rows) = (self.width.min(PARTS), self.height.min(PARTS));
        let size = Size::new(whole.width() / cols as f64, whole.height() / rows as f64);
        let mut places = (0..rows).flat_map(|row| (0..cols).map(move |col| (col, row)));
        places.all(|(col, row)| {
            let corner = Point::new(col as f64 * size.width, row as f64 * size.height);
            let [r, g, b, alpha] = self.average(Rect::from_origin_size(corner, size));
            let is_near = |a: f32, b: f32| (a - b).abs() <= EVEN;
            is_near(r, mean[0])
                && is_near(g, mean[1])
                && is_near(b, mean[2])
                && is_near(alpha * 255.0, mean[3] * 255.0)
        })
    }

    /// Whether one cannot see through any part of it.
    pub fn is_opaque(&self) -> bool {
        let size = Size::new(
            self.width as f64 / PARTS as f64,
            self.height as f64 / PARTS as f64,
        );
        let mut places = (0..PARTS).flat_map(|row| (0..PARTS).map(move |col| (col, row)));
        places.all(|(col, row)| {
            let corner = Point::new(col as f64 * size.width, row as f64 * size.height);
            let [.., alpha] = self.average(Rect::from_origin_size(corner, size));
            alpha > 1.0 - LEAST_ALPHA
        })
    }

    /// How much of what one can see of a part of it would disappear on a dark ground, from 0 to 1. Nothing of it does
    /// if one cannot see through it anywhere.
    pub fn darkness(&self, part: Rect, filter: &Filter) -> f32 {
        if !self.has_clear_spots(part) {
            return 0.0;
        }
        let Some(file) = self.file else {
            return self.work_out_darkness(part, filter);
        };
        let mut hasher = FxHasher::default();
        filter.hash(&mut hasher);
        let key = (file, bits(part), hasher.finish());
        if let Some(darkness) = SEEN.with_borrow(|seen| seen.darkness.get(&key).copied()) {
            return darkness;
        }
        let darkness = self.work_out_darkness(part, filter);
        SEEN.with_borrow_mut(|seen| {
            if seen.darkness.len() >= Seen::MOST / 10 {
                seen.darkness.clear();
            }
            seen.darkness.insert(key, darkness);
        });
        darkness
    }

    fn work_out_darkness(&self, part: Rect, filter: &Filter) -> f32 {
        let size = Size::new(part.width() / PARTS as f64, part.height() / PARTS as f64);
        let places = (0..PARTS).flat_map(|row| (0..PARTS).map(move |col| (col, row)));
        let colors = places.map(|(col, row)| {
            let away = Vec2::new(col as f64 * size.width, row as f64 * size.height);
            let color = self.average(Rect::from_origin_size(part.origin() + away, size));
            let [color] = filter.blocks([color]);
            color
        });
        let colors: Vec<_> = colors.filter(|color| color[3] > LEAST_ALPHA).collect();
        let all: f32 = colors.iter().map(|color| color[3]).sum();
        // Most photos end here, before the part that takes longer.
        let is_opaque = all > (PARTS * PARTS) as f32 * (1.0 - LEAST_ALPHA);
        if is_opaque || all == 0.0 {
            return 0.0;
        }
        let mut dark = 0.0;
        // Most icons have a single color.
        let mut last: Option<([u8; 3], bool)> = None;
        for [r, g, b, alpha] in colors {
            let color = [r, g, b].map(|part| (part / alpha).round() as u8);
            let fades = match last {
                Some((same, fades)) if same == color => fades,
                _ => fades_in_the_dark(color),
            };
            last = Some((color, fades));
            dark += if fades { alpha } else { 0.0 };
        }
        dark / all
    }

    /// Whether a quick look at a part of it finds anything that one can see through.
    fn has_clear_spots(&self, part: Rect) -> bool {
        const LOOKS: usize = 9;
        let step = Vec2::new(part.width(), part.height()) / (LOOKS - 1) as f64;
        let mut places = (0..LOOKS).flat_map(|row| (0..LOOKS).map(move |col| (col, row)));
        places.any(|(col, row)| {
            let place = part.origin() + Vec2::new(col as f64 * step.x, row as f64 * step.y);
            let at = |place: f64, size: usize| (place.max(0.0) as usize).min(size.max(1) - 1);
            let start = at(place.y, self.height) * self.width + at(place.x, self.width);
            self.rgba
                .get(start * 4 + 3)
                .is_none_or(|alpha| *alpha < 255)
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

    /// The mean of these colors. Drawing a picture mostly consists of this, so it uses whole numbers.
    pub fn average(&self, area: Rect) -> [f32; 4] {
        let mut sum = [0; 4];
        let mut count = 0;
        for y in samples(area.y0, area.y1, self.height) {
            let start = y * self.width;
            let row = self.rgba.get(start * 4..(start + self.width) * 4);
            let row = row.unwrap_or_default().as_chunks::<4>().0;
            for x in samples(area.x0, area.x1, self.width) {
                let Some([r, g, b, a]) = row.get(x).map(|color| color.map(u32::from)) else {
                    continue;
                };
                let factor = if self.is_multiplied { 255 } else { a };
                for (sum, value) in sum.iter_mut().zip([r * factor, g * factor, b * factor, a]) {
                    *sum += value;
                }
                count += 1;
            }
        }
        let count = count.max(1) as f32 * 255.0;
        sum.map(|sum| sum as f32 / count)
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

    /// The colors of the blocks in a cell of its place, if that is in one of the given rows. Red, green and
    /// blue are already multiplied by alpha.
    pub fn blocks_in(
        &self,
        place: &Placement,
        rows: Range<i64>,
    ) -> impl Fn(i64, i64) -> [[f32; 4]; BLOCKS] {
        let all = Blocks::of(place);
        let (first_col, first_row) = (place.cols.start, place.rows.start);
        let rows = [rows.start, rows.end].map(|row| (row - first_row) as usize * BLOCK_ROWS);
        let rows = (self.has_lines).then_some(rows[0]..rows[1]);
        // The next picture of an animation is another one, and there would soon be too many of them.
        let is_vector = self.has_lines && matches!(self.rgba, Cow::Owned(_));
        let content = (self.file).or_else(|| is_vector.then(|| self.digest()));
        let seen = content.and_then(|content| Seen::of(content, place, rows.clone()));
        let with_lines = OnceCell::new();
        move |col, row| {
            let (col, row) = ((col - first_col) as usize, (row - first_row) as usize);
            let work_out = || {
                std::array::from_fn(|block| {
                    let x = col * BLOCK_COLS + block % BLOCK_COLS;
                    let y = row * BLOCK_ROWS + block / BLOCK_COLS;
                    let Some(rows) = &rows else {
                        return self.average(all.area(x, y));
                    };
                    let colors = with_lines.get_or_init(|| self.with_lines(&all, rows.clone()));
                    colors[(y - rows.start) * all.cols + x]
                })
            };
            let place = row * (all.cols / BLOCK_COLS) + col;
            match seen.as_ref().and_then(|seen| seen.get(place)) {
                Some(cell) => *cell.get_or_init(work_out),
                None => work_out(),
            }
        }
    }

    /// Draws the picture over what is in the grid. `look` tells what each cell is for. If it is on the list of
    /// those that the terminal can draw itself, `print` is its place there, and whether it can move.
    pub fn draw(
        &self,
        grid: &mut Grid,
        place: &Placement,
        filter: &Filter,
        print: Option<OnTerminal>,
        look: impl Fn(i64, i64) -> Look,
    ) {
        let moves = print.as_ref().is_some_and(|print| print.moves);
        // Rows outside the grid cost nothing, however tall the picture is.
        let rows = place.rows.start.max(0)..place.rows.end.min(grid.height() as i64);
        let blocks_at = self.blocks_in(place, rows.clone());
        for row in rows {
            for col in place.cols.start.max(0)..place.cols.end.min(grid.cols as i64) {
                let look = look(col, row);
                if look == Look::Hidden {
                    continue;
                }
                let blocks = filter.blocks(blocks_at(col, row));
                // Pages put clear pictures over text to make a link of it.
                if blocks.iter().all(|[.., alpha]| *alpha < LEAST_ALPHA) {
                    if let Some(print) = print.as_ref().filter(|print| print.moves) {
                        grid.reserve((col, row), print.id);
                    }
                    continue;
                }
                let mut hides = false;
                if let Look::Backdrop {
                    hides: can_hide, ..
                } = look
                {
                    let mean = mean_color(&blocks);
                    hides = can_hide && mean[3] > 0.5;
                    if !hides && grid.blocks(col, row).is_none() {
                        grid.color(col..col + 1, row..row + 1, mean);
                        continue;
                    }
                }
                let under = grid.blocks(col, row);
                let under = under.unwrap_or([grid.background(col, row).map(f32::from); BLOCKS]);
                let is_opaque = blocks.iter().all(|[.., alpha]| *alpha > 1.0 - LEAST_ALPHA);
                // The terminal can only have a single color behind it.
                // But the picture can have brought along another one that is there.
                let below = grid.sharp(col, row).filter(|sharp| {
                    (print.as_ref()).is_some_and(|print| print.below.contains(&sharp.print))
                });
                let can_be_sharp =
                    is_opaque || below.is_some() || under.iter().all(|it| *it == under[0]);
                let blocks = over(&blocks, &under);
                let sharp = print.as_ref().filter(|_| can_be_sharp).map(|print| Sharp {
                    print: print.id,
                    under: match below {
                        Some(below) => below.under,
                        // Later frames can be clear where this one is not.
                        None => {
                            (!is_opaque || moves).then(|| under[0].map(|part| part.round() as u8))
                        }
                    },
                    wash: match look {
                        Look::Behind => {
                            let [r, g, b] = main_color(&blocks).map(|part| f32::from(part) / 255.0);
                            Wash::default().behind([r, g, b, HAZE])
                        }
                        _ => Wash::default(),
                    },
                });
                let (c, fg, bg) = match look {
                    Look::Behind => {
                        let color = main_color(&blocks);
                        (' ', color, color)
                    }
                    _ => two_colors(&blocks),
                };
                // Texts of the picture itself have the right color for it.
                let behind = match look {
                    Look::Behind => Behind::Color,
                    Look::Backdrop {
                        is_emblem: true, ..
                    } => Behind::Emblem,
                    Look::Sheet => Behind::Sheet,
                    // One can see the sheet through what is over it.
                    _ if !is_opaque && grid.behind(col, row).0 == Behind::Sheet => Behind::Sheet,
                    _ => Behind::Picture,
                };
                grid.put_picture((col, row), c, [fg, bg], behind, hides, sharp);
            }
        }
    }
}

/// A picture that the terminal can draw itself.
#[derive(Clone)]
pub struct OnTerminal {
    /// Its place on the list of those.
    pub id: Id,
    pub moves: bool,
    /// Those that it lies on, as far as its pixels have them as well.
    pub below: Vec<Id>,
}

/// The part of a picture with the given size that is seen in the area `shown`, if all of it fills `whole`.
pub fn part_of(size: Size, whole: Rect, shown: Rect) -> Rect {
    let (across, down) = (size.width / whole.width(), size.height / whole.height());
    Rect::new(
        (shown.x0 - whole.x0) * across,
        (shown.y0 - whole.y0) * down,
        (shown.x1 - whole.x0) * across,
        (shown.y1 - whole.y0) * down,
    )
}

/// For each new pixel along one side, the first of the old ones that count for it, and how much each does.
struct Spread(Vec<(usize, Vec<f32>)>);

impl Spread {
    /// The new pixels are `step` old ones apart, and the first of all starts at `start`. There are `limit` old ones.
    fn new(start: f64, step: f64, places: &Range<u32>, limit: usize) -> Self {
        // Smaller pictures use all pixels, and larger ones have no edges between them.
        let reach = step.max(1.0);
        let spread = places.clone().map(|place| {
            let middle = start + (f64::from(place) + 0.5) * step;
            let first = ((middle - reach).max(0.0) as usize).min(limit.saturating_sub(1));
            let end =
                ((middle + reach).ceil().max(0.0) as usize).clamp(first + 1, limit.max(first + 1));
            let weight = |old: usize| 1.0 - (old as f64 + 0.5 - middle).abs() / reach;
            let mut weights: Vec<_> = (first..end)
                .map(|old| weight(old).max(0.0) as f32)
                .collect();
            let sum: f32 = weights.iter().sum();
            if sum > 0.0 {
                weights.iter_mut().for_each(|weight| *weight /= sum);
            } else {
                weights[0] = 1.0;
            }
            // The outermost ones often do not count at all.
            let skipped = weights.iter().take_while(|weight| **weight == 0.0).count();
            weights.drain(..skipped);
            let used = weights.iter().rposition(|weight| *weight > 0.0);
            weights.truncate(used.map_or(1, |last| last + 1));
            (first + skipped, weights)
        });
        Self(spread.collect())
    }

    /// All old pixels that count for any of the new ones.
    fn range(&self) -> Range<usize> {
        let start = self.0.iter().map(|(first, _)| *first).min();
        let end = self.0.iter().map(|(first, weights)| first + weights.len());
        start.unwrap_or(0)..end.max().unwrap_or(0)
    }

    /// The new pixels that any of these old ones count for.
    fn touched(&self, old: &Range<usize>) -> Range<u32> {
        let starts = |(first, _): &(usize, Vec<f32>)| *first < old.end;
        let ends = |(first, weights): &(usize, Vec<f32>)| first + weights.len() <= old.start;
        let end = self.0.partition_point(starts);
        (self.0.partition_point(ends).min(end)) as u32..end as u32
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
    /// Keeps tiny errors in calculations from adding the pixel beside the area.
    const NUDGE: f64 = 1e-6;
    let (start, end) = (start + NUDGE, end - NUDGE);
    let last = limit.saturating_sub(1);
    let first = (start.max(0.0) as usize).min(last);
    let count = ((end.ceil() as usize).min(limit))
        .saturating_sub(first)
        .max(1);
    let step = count.div_ceil(MAX_SAMPLES);
    (first..first + count).step_by(step)
}

/// Some blocks in front of others that nothing can be seen through.
pub fn over(blocks: &[[f32; 4]; BLOCKS], under: &[[f32; 3]; BLOCKS]) -> [[f32; 3]; BLOCKS] {
    std::array::from_fn(|block| {
        let ([colors @ .., alpha], under) = (blocks[block], under[block]);
        std::array::from_fn(|part| colors[part] + under[part] * (1.0 - alpha))
    })
}

/// The mean color of some blocks, without its alpha in the other values.
pub fn mean_color(blocks: &[[f32; 4]; BLOCKS]) -> [f32; 4] {
    let sum = |part: usize| blocks.iter().map(|block| block[part]).sum::<f32>();
    let alpha = sum(3);
    let color = |part| (sum(part) / alpha / 255.0).clamp(0.0, 1.0);
    [color(0), color(1), color(2), alpha / BLOCKS as f32]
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
pub fn two_colors(blocks: &[[f32; 3]; BLOCKS]) -> (char, Rgb, Rgb) {
    /// The eye is most sensitive to green and least to blue. These are the roots of the weights.
    const WEIGHTS: [f32; 3] = [0.547_722_6, 0.774_596_7, 0.316_227_77];
    /// The last block is always background, because swapping the colors gives the same picture.
    const PATTERNS: usize = 1 << (BLOCKS - 1);
    /// Smaller gains cannot be seen. Something with a single color would look uneven because of them.
    const LEAST_GAIN: f32 = 0.01;
    let sum = |is_in: &dyn Fn(usize) -> bool| {
        let blocks = blocks.iter().enumerate().filter(|(block, _)| is_in(*block));
        blocks.fold([0.0; 3], |sum: [f32; 3], (_, color)| {
            std::array::from_fn(|part| sum[part] + color[part])
        })
    };
    let mean = sum(&|_| true).map(|sum| sum / BLOCKS as f32);
    // What is lost is least where the means of both groups are furthest from the mean of all blocks. Those
    // of the background are as far away as those in front of it, so the sums of one group are enough.
    let mut sums = [[0.0f32; 3]; PATTERNS];
    let (mut best, mut most) = (0, 0.0);
    for pattern in 1..PATTERNS {
        let block = pattern.trailing_zeros() as usize;
        let rest = sums[pattern & (pattern - 1)];
        sums[pattern] = std::array::from_fn(|part| {
            rest[part] + (blocks[block][part] - mean[part]) * WEIGHTS[part]
        });
        let count = pattern.count_ones() as f32;
        let square: f32 = sums[pattern].iter().map(|sum| sum * sum).sum();
        let gain = square * (1.0 / count + 1.0 / (BLOCKS as f32 - count));
        if gain > most + LEAST_GAIN {
            (best, most) = (pattern, gain);
        }
    }
    let count = best.count_ones() as f32;
    let color = |is_front: bool, count: f32| {
        let sum = sum(&|block| (best >> block & 1 == 1) == is_front);
        sum.map(|sum| (sum / count.max(1.0)).round() as u8)
    };
    (
        block_character(best as u32),
        color(true, count),
        color(false, BLOCKS as f32 - count),
    )
}

/// The patterns that Unicode has in another place than the others.
const LEFT_HALF: u32 = 0b010101;
const RIGHT_HALF: u32 = 0b101010;
/// The pattern that fills all blocks. Swapping the colors of an empty cell does the same.
const ALL: u32 = (1 << BLOCKS) - 1;

/// The colors of the blocks that a character of a picture consists of. Nothing if it is another one.
pub fn blocks_of(c: char, [fg, bg]: [Rgb; 2]) -> Option<[[f32; 3]; BLOCKS]> {
    let pattern = pattern_of(c)?;
    Some(std::array::from_fn(|block| {
        let is_front = pattern >> block & 1 == 1;
        (if is_front { fg } else { bg }).map(f32::from)
    }))
}

fn pattern_of(c: char) -> Option<u32> {
    Some(match c {
        ' ' => 0,
        '▌' => LEFT_HALF,
        '▐' => RIGHT_HALF,
        '\u{1FB00}'..='\u{1FB3B}' => {
            let pattern = u32::from(c) - 0x1FB00 + 1;
            let pattern = pattern + u32::from(pattern >= LEFT_HALF);
            pattern + u32::from(pattern >= RIGHT_HALF)
        }
        _ => return None,
    })
}

/// The character that fills the blocks in a pattern, unless that is all of them. Blocks are numbered by row,
/// from the top left.
fn block_character(pattern: u32) -> char {
    match pattern {
        0 => ' ',
        // The characters after each of these move up by one.
        LEFT_HALF => '▌',
        RIGHT_HALF => '▐',
        _ => {
            let missing = u32::from(pattern > LEFT_HALF) + u32::from(pattern > RIGHT_HALF);
            char::from_u32(0x1FB00 + pattern - 1 - missing).unwrap_or(' ')
        }
    }
}

/// The character with the two colors that come closest to six blocks of color. The background is the one that
/// belongs to the blocks with the higher weights, so that a text in this cell looks as if it were on them. If
/// these are high enough, it is exactly the color `own`.
pub fn two_colors_for(
    blocks: &[[f32; 3]; BLOCKS],
    weights: &[f32; BLOCKS],
    own: Option<Rgb>,
) -> (char, Rgb, Rgb) {
    const MOST: f32 = 0.7;
    let (mut letter, mut fg, mut bg) = two_colors(blocks);
    let pattern = pattern_of(letter).unwrap_or(0);
    if pattern == 0 {
        return (letter, fg, bg);
    }
    let mean = |is_front: bool| {
        let weights = weights.iter().enumerate();
        let own = weights.filter(|(block, _)| (pattern >> block & 1 == 1) == is_front);
        let (sum, count) = own.fold((0.0, 0.0), |(sum, count), (_, weight)| {
            (sum + weight, count + 1.0)
        });
        sum / count
    };
    let (front, back) = (mean(true), mean(false));
    if front > back {
        (letter, fg, bg) = (block_character(pattern ^ ALL), bg, fg);
    }
    let own = own.filter(|_| front.max(back) >= MOST);
    (letter, fg, own.unwrap_or(bg))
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
    fn colors_are_only_worked_out_once() {
        let place = |x: f64, cols: Range<i64>| Placement {
            cols,
            rows: 0..2,
            source: Rect::new(x, 0.0, x + 4.0, 4.0),
        };
        let seen = |file, place: &Placement| Seen::of(file, place, None).unwrap();
        let is_same = |a: &Cells, b: &Cells| Rc::ptr_eq(a, b);
        let first = seen(1, &place(0.0, 0..4));
        assert_eq!(first.len(), 8);
        // Where it is on the page does not matter.
        assert!(is_same(&first, &seen(1, &place(0.0, 3..7))));
        for other in [
            seen(2, &place(0.0, 0..4)),
            seen(1, &place(1.0, 0..4)),
            seen(1, &place(0.0, 0..5)),
        ] {
            assert!(!is_same(&first, &other));
        }
        // They do not take more and more memory.
        assert!(Seen::of(1, &place(0.0, 0..Seen::MOST as i64), None).is_none());
        seen(3, &place(0.0, 0..Seen::MOST as i64 / 2));
        assert!(!is_same(&first, &seen(1, &place(0.0, 0..4))));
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
    fn characters_can_be_split_into_their_blocks() {
        for pattern in 0..ALL {
            let blocks = blocks_of(block_character(pattern), [[255, 0, 0], [0, 0, 255]]).unwrap();
            let expected = |block| [BLUE, RED][(pattern >> block & 1) as usize];
            assert_eq!(blocks, std::array::from_fn(expected), "{pattern}");
        }
        assert_eq!(blocks_of('a', [[0; 3]; 2]), None);
    }

    #[test]
    fn texts_are_on_the_part_that_counts() {
        let (red, blue) = ([255, 0, 0], [0, 0, 255]);
        let blocks = [RED, BLUE, RED, BLUE, RED, BLUE];
        let of = |weights: [f32; 2], own| {
            let weights = std::array::from_fn(|block| weights[block % 2]);
            two_colors_for(&blocks, &weights, own)
        };
        assert_eq!(of([0.0, 1.0], None), ('▌', red, blue));
        assert_eq!(of([1.0, 0.0], None), ('▐', blue, red));
        let own = Some([0, 200, 0]);
        assert_eq!(of([0.9, 0.0], own), ('▐', blue, [0, 200, 0]));
        assert_eq!(of([0.5, 0.0], own), ('▐', blue, red));
    }

    #[test]
    fn differences_that_cannot_be_seen_are_left_out() {
        let blocks = std::array::from_fn(|block| [100.0 + block as f32 * 0.01; 3]);
        assert_eq!(two_colors(&blocks), (' ', [0; 3], [100; 3]));
    }

    #[test]
    fn clear_pixels_do_not_change_the_color() {
        let mut picture = Picture {
            width: 2,
            height: 1,
            rgba: Cow::Borrowed(&[200, 100, 0, 255, 255, 255, 255, 0]),
            is_multiplied: false,
            has_lines: false,
            digest: OnceCell::new(),
            file: None,
        };
        let all = Rect::new(0.0, 0.0, 2.0, 1.0);
        assert_eq!(picture.average(all), [100.0, 50.0, 0.0, 0.5]);
        picture.rgba = Cow::Borrowed(&[100, 50, 0, 127, 0, 0, 0, 0]);
        picture.is_multiplied = true;
        assert_eq!(picture.average(all)[..3], [50.0, 25.0, 0.0]);
    }

    #[test]
    fn no_other_character_is_closer_to_a_picture() {
        let mut seed = 1_u32;
        let mut random = |most: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((seed >> 16) % most) as f32
        };
        for (_, range) in (0..500).flat_map(|round| [3, 30, 256].map(|range| (round, range))) {
            let blocks: [[f32; 3]; BLOCKS] =
                std::array::from_fn(|_| std::array::from_fn(|_| random(range)));
            let losses = (0..1_u32 << (BLOCKS - 1)).map(|pattern| {
                let side = |block: usize| pattern >> block & 1;
                let loss = |block: usize| {
                    let beside = (0..BLOCKS).filter(|other| side(*other) == side(block));
                    let beside: Vec<_> = beside.map(|other| blocks[other]).collect();
                    let loss = [0.3, 0.6, 0.1].iter().enumerate().map(|(part, weight)| {
                        let sum: f32 = beside.iter().map(|color| color[part]).sum();
                        weight * (blocks[block][part] - sum / beside.len() as f32).powi(2)
                    });
                    loss.sum::<f32>()
                };
                let loss: f32 = (0..BLOCKS).map(loss).sum();
                (block_character(pattern), loss)
            });
            let losses: Vec<_> = losses.collect();
            let least = losses
                .iter()
                .map(|(_, loss)| *loss)
                .fold(f32::MAX, f32::min);
            let chosen = two_colors(&blocks).0;
            let (_, loss) = losses.iter().find(|(c, _)| *c == chosen).unwrap();
            assert!(loss - least < 0.05, "{blocks:?}: {loss}, not {least}");
        }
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
        assert_eq!(
            samples(1.999_999_99, 4.000_000_01, 10).collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(samples(9.7, 10.4, 10).collect::<Vec<_>>(), [9]);
        assert_eq!(samples(40.0, 50.0, 10).collect::<Vec<_>>(), [9]);
        assert!(samples(0.0, 9000.0, 9000).count() <= MAX_SAMPLES);
    }
}
