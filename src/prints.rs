//! Pictures that the terminal draws itself, with all of their pixels.
//!
//! A page says where it has such pictures, and keeps what they are made from. Their pixels are only worked out
//! for what is on screen, one [`Tile`] at a time, when the viewer asks for them.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use blitz_dom::NodeId;
use blitz_dom::node::{RasterImageData, SvgImageData};
use kurbo::{Rect, Size};
use resvg::tiny_skia::{Pixmap, Transform};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::corners::Corners;
use crate::drawing::Drawings;
use crate::filters::Filter;
use crate::picture::{LEAST_ALPHA, Picture};

/// How many columns and rows a tile has. Kitty can tell 297 of each apart. Fewer rows arrive sooner.
pub const TILE: (u32, u32) = (256, 32);
/// How wide and high a cell can be, in pixels. No terminal has larger ones.
const LARGEST_CELL: u16 = 256;

/// A picture on a page. Its cells refer to it by its position in the list of them.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Print {
    /// Stands for everything that its pixels depend on.
    pub key: u64,
    /// The column and row where it starts, which can be out of sight.
    pub corner: (i64, i64),
    /// How many columns and rows all of it has.
    pub size: (u32, u32),
    /// Whether scripts could change it all the time, as games and growing charts do.
    pub is_lively: bool,
    /// Whether a part of it could not be seen on a dark ground, because it is dark itself.
    pub is_dark: bool,
}

impl Print {
    /// Whether the process of a page may say this.
    pub fn is_valid(&self) -> bool {
        let is_near = |place: i64| place.unsigned_abs() <= u64::from(u32::MAX);
        is_near(self.corner.0) && is_near(self.corner.1)
    }

    /// The column and row of the picture that is in a cell of the grid.
    pub fn place(&self, col: usize, row: usize) -> Option<(u32, u32)> {
        let place = |cell: usize, start: i64, size: u32| {
            let place = u32::try_from(cell as i64 - start).ok()?;
            (place < size).then_some(place)
        };
        let col = place(col, self.corner.0, self.size.0)?;
        Some((col, place(row, self.corner.1, self.size.1)?))
    }
}

/// A part of a picture that is worked out as a whole.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Tile {
    /// Which picture it is from.
    pub key: u64,
    /// How many tiles are to the left of it and above it.
    pub place: (u32, u32),
    /// How wide and high a cell is, in pixels.
    pub cell: (u16, u16),
    /// Stands for the colors that lie over it. The page only gives this back.
    pub wash: u64,
}

impl Tile {
    /// Its columns and rows, if the picture has this many. They are empty if it is not in the picture.
    pub fn cells(&self, size: (u32, u32)) -> (Range<u32>, Range<u32>) {
        let range = |place: u32, most: u32, size: u32| {
            let start = place.saturating_mul(most).min(size);
            start..start.saturating_add(most).min(size)
        };
        (
            range(self.place.0, TILE.0, size.0),
            range(self.place.1, TILE.1, size.1),
        )
    }

    /// How many bytes its pixels take, with four of them for each.
    pub fn weight(&self, size: (u32, u32)) -> usize {
        let (cols, rows) = self.cells(size);
        let pixels = |cells: usize, cell: u16| cells * usize::from(cell);
        pixels(cols.len(), self.cell.0) * pixels(rows.len(), self.cell.1) * 4
    }
}

/// A picture as the terminal could draw it.
pub struct Original {
    source: Source,
    /// Stands for its content.
    content: u64,
    pub is_dark: bool,
}

impl Original {
    /// `drawn` is what the page has just drawn of it. `is_dark` is for [`Print::is_dark`].
    pub fn new(source: Source, drawn: &Picture<'_>, is_dark: bool) -> Self {
        let content = match &source {
            Source::Raster(image) => image.data.id(),
            // These can be made anew for each drawing of the page.
            Source::Vector(_) | Source::Canvas(..) => drawn.digest(),
        };
        Self {
            source,
            content,
            is_dark,
        }
    }

    /// How large it is, in its own coordinates.
    pub fn size(&self) -> Size {
        self.source.size()
    }

    /// Whether scripts can change it.
    pub fn is_drawn(&self) -> bool {
        !matches!(self.source, Source::Raster(_))
    }
}

/// What the pixels of a picture come from.
#[derive(Clone)]
pub enum Source {
    Raster(RasterImageData),
    Vector(SvgImageData),
    /// What scripts have drawn, with its size. It stays where it is, because it can be large.
    Canvas(NodeId, Size),
}

impl Source {
    /// How large the picture is, in its own coordinates.
    fn size(&self) -> Size {
        match self {
            Self::Raster(image) => Size::new(image.width.into(), image.height.into()),
            Self::Vector(svg) => {
                let size = svg.tree.size();
                Size::new(size.width().into(), size.height().into())
            }
            Self::Canvas(_, size) => *size,
        }
    }
}

/// What a page keeps of a picture to work out its pixels later.
pub struct Negative {
    source: Source,
    /// The part of it that fills the cells, in its own coordinates.
    part: Rect,
    /// How many columns and rows that takes.
    size: (u32, u32),
    filter: Filter,
    /// The round corners that cut something off, with columns and rows of the picture.
    corners: Vec<Corners>,
    /// The same as in [`Original`].
    content: u64,
}

impl Negative {
    /// Gives it a key that is the same whenever the pixels are.
    pub fn new(
        original: &Original,
        part: Rect,
        size: (u32, u32),
        filter: &Filter,
        corners: Vec<Corners>,
    ) -> (u64, Self) {
        let Original {
            source, content, ..
        } = original;
        // The numbers that this gives are the same in all processes.
        let mut hasher = DefaultHasher::new();
        std::mem::discriminant(source).hash(&mut hasher);
        content.hash(&mut hasher);
        [part.x0, part.y0, part.x1, part.y1]
            .map(f64::to_bits)
            .hash(&mut hasher);
        size.hash(&mut hasher);
        filter.hash(&mut hasher);
        corners.hash(&mut hasher);
        let negative = Self {
            source: source.clone(),
            part,
            size,
            filter: filter.clone(),
            corners,
            content: *content,
        };
        (hasher.finish(), negative)
    }

    /// The pixels of a tile, with four bytes for each. Red, green and blue are not multiplied by alpha.
    fn develop(&self, tile: Tile, drawings: Option<&Drawings>) -> Option<Vec<u8>> {
        let (cols, rows) = tile.cells(self.size);
        let (width, height) = tile.cell;
        let is_real = |side: u16| (1..=LARGEST_CELL).contains(&side);
        if cols.is_empty() || rows.is_empty() || !is_real(width) || !is_real(height) {
            return None;
        }
        let pixels = |cells: Range<u32>, cell: u16| {
            let cell = u32::from(cell);
            cells.start * cell..cells.end * cell
        };
        let (cols, rows) = (pixels(cols, width), pixels(rows, height));
        let whole = Size::new(
            f64::from(self.size.0) * f64::from(width),
            f64::from(self.size.1) * f64::from(height),
        );
        let mut colors = match &self.source {
            Source::Raster(image) => {
                Picture::from_raster(image).pixels(self.part, whole, &cols, &rows)
            }
            Source::Vector(svg) => self.draw(svg, whole, &cols, &rows)?,
            Source::Canvas(node, _) => {
                let drawing = drawings?.get(node)?.borrow();
                let picture = Picture::from_drawing(drawing.picture()?);
                // By now there can be something else on it. Then the page is about to be drawn again.
                if picture.digest() != self.content {
                    return None;
                }
                picture.pixels(self.part, whole, &cols, &rows)
            }
        };
        for corners in &self.corners {
            corners.trim(&mut colors, &cols, &rows, tile.cell);
        }
        let bytes = colors.into_iter().flat_map(|color| {
            let [[r, g, b, alpha]] = self.filter.blocks([color]);
            let opaque = |part: f32| match alpha {
                ..LEAST_ALPHA => 0,
                _ => (part / alpha).round() as u8,
            };
            [
                opaque(r),
                opaque(g),
                opaque(b),
                (alpha * 255.0).round() as u8,
            ]
        });
        Some(bytes.collect())
    }

    /// Draws a part of a vector image, if all of it has the size `whole`.
    fn draw(
        &self,
        svg: &SvgImageData,
        whole: Size,
        cols: &Range<u32>,
        rows: &Range<u32>,
    ) -> Option<Vec<[f32; 4]>> {
        let mut pixmap = Pixmap::new(cols.len() as u32, rows.len() as u32)?;
        let (across, down) = (
            whole.width / self.part.width(),
            whole.height / self.part.height(),
        );
        let transform = Transform::from_row(
            across as f32,
            0.0,
            0.0,
            down as f32,
            (-self.part.x0 * across - f64::from(cols.start)) as f32,
            (-self.part.y0 * down - f64::from(rows.start)) as f32,
        );
        resvg::render(&svg.tree, transform, &mut pixmap.as_mut());
        let pixels = pixmap.data().as_chunks::<4>().0.iter();
        let colors = pixels.map(|color| {
            let [r, g, b, alpha] = color.map(f32::from);
            [r, g, b, alpha / 255.0]
        });
        Some(colors.collect())
    }
}

/// What a page has kept of the pictures in its last drawing.
#[derive(Default)]
pub struct Negatives(FxHashMap<u64, Negative>);

impl Negatives {
    pub fn keep(&mut self, key: u64, negative: Negative) {
        self.0.insert(key, negative);
    }

    /// The pixels of a tile. There are none if the page no longer has that picture. `drawings` are those that the
    /// scripts of the page have made.
    pub fn develop(&self, tile: Tile, drawings: Option<&Drawings>) -> Vec<u8> {
        let negative = self.0.get(&tile.key);
        let pixels = negative.and_then(|negative| negative.develop(tile, drawings));
        pixels.unwrap_or_default()
    }
}
