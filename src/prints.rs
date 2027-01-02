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

use crate::drawing::Drawings;
use crate::film::{self, Recipe, Reel, can_be_made};
use crate::filters::Filter;
use crate::picture::{LEAST_ALPHA, Picture};
use crate::shapes::Cut;
use crate::wash::{Wash, Washes};

/// How many columns and rows a tile has. Kitty can tell 297 of each apart. Fewer rows arrive sooner.
pub const TILE: (u32, u32) = (256, 32);

/// How many a tile of a picture of this size has. Of one that is much wider than the screen, such as a page of a PDF
/// that is zoomed in, less has to be drawn that nobody sees.
pub fn tile_of(size: (u32, u32)) -> (u32, u32) {
    match size.0 > TILE.0 {
        true => (TILE.0 / 2, TILE.1),
        false => TILE,
    }
}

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
    /// The key of the same picture with light and dark the other way around, if it is an icon or a sheet that can have
    /// that.
    pub light: Option<u64>,
    /// The keys of both if this takes the place of something that has looked almost the same. That stays on screen until
    /// the new one is there.
    pub before: Option<[u64; 2]>,
    /// Whether it is on a light sheet, which becomes dark with the page.
    pub is_sheet: bool,
    /// Stands for its file if the picture can move.
    pub film: Option<u64>,
    /// Whether this is where the video goes that plays. The page does not know its pixels.
    pub is_screen: bool,
}

impl Print {
    /// The place for the video that plays.
    pub fn screen(corner: (i64, i64), size: (u32, u32)) -> Self {
        Self {
            key: 0,
            corner,
            size,
            is_lively: false,
            is_dark: true,
            light: None,
            before: None,
            is_sheet: false,
            film: None,
            is_screen: true,
        }
    }

    /// Whether the process of a page may say this.
    pub fn is_valid(&self) -> bool {
        let is_near = |place: i64| place.unsigned_abs() <= u64::from(u32::MAX);
        let is_small = self.size.0 <= film::LARGEST && self.size.1 <= film::LARGEST;
        is_near(self.corner.0)
            && is_near(self.corner.1)
            && (is_small || (self.film.is_none() && !self.is_screen))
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
        let (cols, rows) = tile_of(size);
        (
            range(self.place.0, cols, size.0),
            range(self.place.1, rows, size.1),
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
    /// Whether it is just a dark shape, which can have a light color as well. Photos cannot.
    pub is_silhouette: bool,
    /// Whether it is a light sheet that can become dark, see `sheets.rs`.
    pub is_sheet: bool,
    /// Whether it stands still although its file has several frames.
    is_still: bool,
}

impl Original {
    /// `drawn` is what the page has just drawn of it, and `darkness` is that of the part that it shows.
    pub fn new(source: Source, drawn: &Picture<'_>, darkness: f32) -> Self {
        let content = match &source {
            Source::Raster(image) => image.data.id(),
            // These can be made anew for each drawing of the page.
            Source::Vector(_) | Source::Shape(_) | Source::Canvas(..) => drawn.digest(),
        };
        Self {
            content,
            is_dark: darkness > 0.05,
            is_silhouette: source.is_shape() && darkness > 0.95,
            is_sheet: false,
            is_still: false,
            source,
        }
    }

    /// The same for a picture behind something else on the page. If one can see through it, what is around it is
    /// what it was made for.
    pub fn behind(source: Source, drawn: &Picture<'_>, filter: &Filter) -> Self {
        let all = Rect::new(0.0, 0.0, drawn.width as f64, drawn.height as f64);
        let darkness = match source.is_shape() {
            true => drawn.darkness(all, filter),
            false => 0.0,
        };
        Self {
            is_dark: !drawn.is_opaque(),
            ..Self::new(source, drawn, darkness).still()
        }
    }

    /// The same picture without moving.
    pub fn still(self) -> Self {
        Self {
            is_still: true,
            ..self
        }
    }

    /// How large it is, in its own coordinates.
    pub fn size(&self) -> Size {
        self.source.size()
    }

    /// Stands for its file if that has several frames, and if all of them can be shown in so many columns and rows.
    pub fn film(&self, size: (u32, u32)) -> Option<u64> {
        match &self.source {
            Source::Raster(image) if !self.is_still && can_be_made(image, size) => {
                Some(self.content)
            }
            _ => None,
        }
    }

    /// Whether scripts can change it.
    pub fn is_drawn(&self) -> bool {
        !matches!(self.source, Source::Raster(_) | Source::Shape(_))
    }
}

/// What the pixels of a picture come from.
#[derive(Clone)]
pub enum Source {
    Raster(RasterImageData),
    Vector(SvgImageData),
    /// An icon that a page has cut out of its background. It is made anew for each drawing of the page.
    Shape(RasterImageData),
    /// What scripts have drawn, with its size. It stays where it is, because it can be large.
    Canvas(NodeId, Size),
}

impl Source {
    /// Whether it can be just a shape. Photos are never that.
    fn is_shape(&self) -> bool {
        matches!(self, Self::Vector(_) | Self::Shape(_))
    }

    /// How large the picture is, in its own coordinates.
    fn size(&self) -> Size {
        match self {
            Self::Raster(image) | Self::Shape(image) => {
                Size::new(image.width.into(), image.height.into())
            }
            Self::Vector(svg) => {
                let size = svg.tree.size();
                Size::new(size.width().into(), size.height().into())
            }
            Self::Canvas(_, size) => *size,
        }
    }
}

/// What a page keeps of a picture to work out its pixels later.
#[derive(Clone)]
pub struct Negative {
    source: Source,
    /// The part of it that fills the cells, in its own coordinates.
    part: Rect,
    /// How many columns and rows that takes.
    size: (u32, u32),
    filter: Filter,
    /// The round corners and shapes that cut something off, with columns and rows of the picture.
    cuts: Vec<Cut>,
    /// The same as in [`Original`].
    content: u64,
    /// The pictures that it lies on.
    below: Vec<Below>,
}

/// The part of a picture that another one lies on. The terminal can only draw one picture in a cell, so the one on top
/// takes along what is under it.
#[derive(Clone)]
pub struct Below {
    pub negative: Negative,
    /// The column and row in this picture where the other one starts.
    pub place: (i64, i64),
    /// What lies over it in each cell of the other one and in those around that, row by row. Nothing where one cannot
    /// see it.
    pub washes: Vec<Option<Wash>>,
}

impl Below {
    /// Its pixels for a picture with this many columns and rows. They are clear where one cannot see it.
    fn pixels(
        &self,
        (cols, rows): (u32, u32),
        cell: (u16, u16),
        drawings: Option<&Drawings>,
    ) -> Option<Vec<u8>> {
        let (cols, rows) = (cols as usize, rows as usize);
        let (width, height) = (usize::from(cell.0), usize::from(cell.1));
        let mut pixels = vec![0; cols * width * rows * height * 4];
        let wash = |col: usize, row: usize| *self.washes.get(row * (cols + 2) + col)?;
        let places = (0..rows + 2).flat_map(|row| (0..cols + 2).map(move |col| (col, row)));
        let seen: Vec<_> = places
            .filter(|(col, row)| wash(*col, *row).is_some())
            .collect();
        let all_cols =
            seen.iter().map(|(col, _)| *col).min()?..seen.iter().map(|(col, _)| *col).max()? + 1;
        let all_rows = seen.first()?.1..seen.last()?.1 + 1;
        let mut washes = Washes::default();
        for (col, row) in &seen {
            let (x, y) = ((col - all_cols.start) as u32, (row - all_rows.start) as u32);
            washes.add(y, x..x + 1, wash(*col, *row)?);
        }
        let on_it = |cells: &Range<usize>, start: i64, side: u16| {
            let place = |cell: usize| u32::try_from(start + cell as i64 - 1).ok();
            Some(place(cells.start)? * u32::from(side)..place(cells.end)? * u32::from(side))
        };
        let (xs, ys) = (
            on_it(&all_cols, self.place.0, cell.0)?,
            on_it(&all_rows, self.place.1, cell.1)?,
        );
        let mut own = self.negative.pixels(&xs, &ys, cell, drawings)?;
        washes.color(&mut own, (all_cols.len(), all_rows.len()), cell);
        for (col, row) in seen {
            if !(1..=cols).contains(&col) || !(1..=rows).contains(&row) {
                continue;
            }
            for y in 0..height {
                let from = ((row - all_rows.start) * height + y) * all_cols.len() * width
                    + (col - all_cols.start) * width;
                let to = ((row - 1) * height + y) * cols * width + (col - 1) * width;
                pixels[to * 4..(to + width) * 4]
                    .copy_from_slice(own.get(from * 4..(from + width) * 4)?);
            }
        }
        Some(pixels)
    }
}

/// Puts pixels in front of others. Red, green and blue are not multiplied by alpha.
fn put_over(front: &mut [u8], behind: &[u8]) {
    let behind = behind.as_chunks::<4>().0;
    for (front, behind) in front.as_chunks_mut::<4>().0.iter_mut().zip(behind) {
        let [own, other] = [front[3], behind[3]].map(|alpha| f32::from(alpha) / 255.0);
        let rest = other * (1.0 - own);
        let alpha = own + rest;
        if rest == 0.0 || alpha == 0.0 {
            continue;
        }
        for (value, other) in front[..3].iter_mut().zip(behind) {
            *value = ((f32::from(*value) * own + f32::from(*other) * rest) / alpha).round() as u8;
        }
        front[3] = (alpha * 255.0).round() as u8;
    }
}

impl Negative {
    /// Gives it a key that is the same whenever the pixels are.
    pub fn new(
        original: &Original,
        part: Rect,
        size: (u32, u32),
        filter: &Filter,
        cuts: Vec<Cut>,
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
        cuts.hash(&mut hasher);
        let negative = Self {
            source: source.clone(),
            part,
            size,
            filter: filter.clone(),
            cuts,
            content: *content,
            below: Vec::new(),
        };
        (hasher.finish(), negative)
    }

    /// How many pictures lie on each other here.
    pub fn depth(&self) -> usize {
        1 + (self.below.iter().map(|below| below.negative.depth()).max()).unwrap_or(0)
    }

    /// This picture on others, which come with their keys. Its own key was `key`.
    pub fn on(self, key: u64, others: Vec<(u64, Below)>) -> (u64, Self) {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        for (key, below) in &others {
            (key, below.place, &below.washes).hash(&mut hasher);
        }
        let below = others.into_iter().map(|(_, below)| below).collect();
        (hasher.finish(), Self { below, ..self })
    }

    /// The pixels of a tile, with four bytes for each. Red, green and blue are not multiplied by alpha.
    fn develop(&self, tile: Tile, drawings: Option<&Drawings>) -> Option<Vec<u8>> {
        let (cols, rows) = tile.cells(self.size);
        let (width, height) = tile.cell;
        if cols.is_empty() || rows.is_empty() || !is_real(tile.cell) {
            return None;
        }
        let pixels = |cells: Range<u32>, cell: u16| {
            let cell = u32::from(cell);
            cells.start * cell..cells.end * cell
        };
        let (cols, rows) = (pixels(cols, width), pixels(rows, height));
        self.pixels(&cols, &rows, tile.cell, drawings)
    }

    /// Some of its pixels. These are their places, from its corner.
    fn pixels(
        &self,
        cols: &Range<u32>,
        rows: &Range<u32>,
        cell: (u16, u16),
        drawings: Option<&Drawings>,
    ) -> Option<Vec<u8>> {
        if self.below.is_empty() {
            return self.own_pixels(cols, rows, cell, drawings);
        }
        // These are never larger than a tile.
        let width = self.size.0 * u32::from(cell.0);
        let height = self.size.1 * u32::from(cell.1);
        let mut all = self.own_pixels(&(0..width), &(0..height), cell, drawings)?;
        for below in &self.below {
            put_over(&mut all, &below.pixels(self.size, cell, drawings)?);
        }
        if (cols.len(), rows.len()) == (width as usize, height as usize) {
            return Some(all);
        }
        let part = |row: u32| {
            let start = row as usize * width as usize * 4;
            all.get(start + cols.start as usize * 4..start + cols.end as usize * 4)
        };
        let parts: Option<Vec<_>> = rows.clone().map(part).collect();
        Some(parts?.concat())
    }

    /// The same without what is under it.
    fn own_pixels(
        &self,
        cols: &Range<u32>,
        rows: &Range<u32>,
        (width, height): (u16, u16),
        drawings: Option<&Drawings>,
    ) -> Option<Vec<u8>> {
        let whole = Size::new(
            f64::from(self.size.0) * f64::from(width),
            f64::from(self.size.1) * f64::from(height),
        );
        let mut colors = match &self.source {
            Source::Raster(image) | Source::Shape(image) => {
                Picture::from_raster(image).pixels(self.part, whole, cols, rows)
            }
            Source::Vector(svg) => self.draw(svg, whole, cols, rows)?,
            Source::Canvas(node, _) => {
                let drawing = drawings?.get(node)?.borrow();
                let picture = Picture::from_drawing(drawing.picture()?);
                // By now there can be something else on it. Then the page is about to be drawn again.
                if picture.digest() != self.content {
                    return None;
                }
                picture.pixels(self.part, whole, cols, rows)
            }
        };
        self.clear_around(&mut colors, whole, cols, rows);
        for cut in &self.cuts {
            cut.trim(&mut colors, cols, rows, (width, height));
        }
        Some(to_bytes(colors, &self.filter))
    }

    /// Removes what is beside the picture, if there is more room than it needs.
    fn clear_around(
        &self,
        colors: &mut [[f32; 4]],
        whole: Size,
        cols: &Range<u32>,
        rows: &Range<u32>,
    ) {
        let (part, size) = (self.part, self.source.size());
        // Which pixels have their middle in the picture, along one side.
        let inside = |start: f64, length: f64, limit: f64, count: f64| {
            move |place: u32| {
                let middle = start + (f64::from(place) + 0.5) * length / count;
                (0.0..=limit).contains(&middle)
            }
        };
        let is_across = inside(part.x0, part.width(), size.width, whole.width);
        let is_down = inside(part.y0, part.height(), size.height, whole.height);
        let has_room = |is_inside: &dyn Fn(u32) -> bool, places: &Range<u32>| {
            !is_inside(places.start) || !is_inside(places.end - 1)
        };
        if !has_room(&is_across, cols) && !has_room(&is_down, rows) {
            return;
        }
        for (row, colors) in rows.clone().zip(colors.chunks_mut(cols.len())) {
            for (col, color) in cols.clone().zip(colors) {
                if !is_across(col) || !is_down(row) {
                    *color = [0.0; 4];
                }
            }
        }
    }

    /// What is needed to work out how it moves.
    fn recipe(&self, cell: (u16, u16)) -> Option<Recipe> {
        let Source::Raster(image) = &self.source else {
            return None;
        };
        let is_plain = self.cuts.is_empty() && is_real(cell);
        is_plain.then(|| Recipe {
            image: image.clone(),
            part: self.part,
            size: self.size,
            filter: self.filter.clone(),
            cell,
        })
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

fn is_real((width, height): (u16, u16)) -> bool {
    let is_real = |side: u16| (1..=LARGEST_CELL).contains(&side);
    is_real(width) && is_real(height)
}

/// Four bytes for each color. Red, green and blue are not multiplied by alpha anymore.
pub fn to_bytes(colors: Vec<[f32; 4]>, filter: &Filter) -> Vec<u8> {
    let bytes = colors.into_iter().flat_map(|color| {
        let [[r, g, b, alpha]] = filter.blocks([color]);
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
    bytes.collect()
}

/// What a page has kept of the pictures in its last drawing.
#[derive(Default)]
pub struct Negatives(FxHashMap<u64, Negative>);

impl Negatives {
    pub fn get(&self, key: u64) -> Option<&Negative> {
        self.0.get(&key)
    }

    pub fn keep(&mut self, key: u64, negative: Negative) {
        self.0.insert(key, negative);
    }

    /// Takes those of another drawing as well.
    pub fn add(&mut self, others: Self) {
        self.0.extend(others.0);
    }

    /// The pixels of a tile. There are none if the page no longer has that picture. `drawings` are those that the
    /// scripts of the page have made.
    pub fn develop(&self, tile: Tile, drawings: Option<&Drawings>) -> Vec<u8> {
        let negative = self.0.get(&tile.key);
        let pixels = negative.and_then(|negative| negative.develop(tile, drawings));
        pixels.unwrap_or_default()
    }

    /// What is needed to make a film.
    pub fn recipe(&self, reel: Reel) -> Option<Recipe> {
        self.0.get(&reel.key)?.recipe(reel.cell)
    }
}
