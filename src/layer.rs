//! Places the gradients and pictures that pages have behind their text, and repeats them where they are too
//! small for that.
//!
//! What counts for the background of a cell is the mean color in its area. Thin lines and small patterns have
//! little weight in it, wherever they are in the cell.

use std::rc::Rc;

use kurbo::{Rect, Size};
use style::color::AbsoluteColor;
use style::values::computed::background::BackgroundSize;
use style::values::computed::image::Gradient;
use style::values::computed::{Length, LengthPercentage, NonNegativeLengthPercentageOrAuto};
use style::values::specified::background::BackgroundRepeatKeyword;
use style::values::specified::border::BorderImageRepeatKeyword;

use crate::cell_font::{CELL_H, CELL_W};
use crate::gradient::Shades;
use crate::picture::Picture;

/// Red, green, blue and alpha. The others are already multiplied by alpha.
pub type Color4 = [f64; 4];

/// An area with more repetitions than this has the mean color of all of it.
const MOST_TILES: f64 = 64.0;
/// Patterns that are repeated after fewer pixels than this have the same color everywhere. Their parts would
/// be in different places of each cell.
pub const FINE: Size = Size::new(4.0 * CELL_W, 4.0 * CELL_H);
/// The same for the borders, which are drawn in blocks.
const FINE_BORDER: f64 = 2.0 * CELL_W;
/// Areas are never seen as smaller than this, in pixels.
pub const TINY: f64 = 0.01;

/// A gradient or picture at its place on the page.
pub struct Layer<'a> {
    paint: Paint<'a>,
    /// How large the whole gradient or picture is, and which part of it is shown.
    whole: Size,
    part: Rect,
    across: Tiles,
    down: Tiles,
}

#[derive(Clone)]
pub enum Paint<'a> {
    Shades(Rc<Shades>),
    Picture(Rc<Picture<'a>>),
}

/// How a page wants something to be placed in an area.
pub struct Placing<'a> {
    pub size: &'a BackgroundSize,
    pub position: (&'a LengthPercentage, &'a LengthPercentage),
    pub repeat: (BackgroundRepeatKeyword, BackgroundRepeatKeyword),
}

/// What a picture says about its size, in pixels. Gradients say nothing.
#[derive(Clone, Copy, Default)]
pub struct Natural {
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// The width of something that is as high as one pixel.
    pub ratio: Option<f64>,
}

impl Natural {
    pub fn of(size: Size) -> Self {
        Self {
            width: Some(size.width),
            height: Some(size.height),
            ratio: Some(size.width / size.height),
        }
    }

    /// The size where the page asks for none.
    pub fn size_in(&self, room: Size) -> Size {
        match (self.width, self.height) {
            (Some(width), Some(height)) => Size::new(width, height),
            (Some(width), None) => Size::new(width, self.height_for(width, room)),
            (None, Some(height)) => Size::new(self.width_for(height, room), height),
            (None, None) => self.fit(room, false),
        }
    }

    fn height_for(&self, width: f64, room: Size) -> f64 {
        let by_ratio = self.ratio.map(|ratio| width / ratio);
        by_ratio.or(self.height).unwrap_or(room.height)
    }

    fn width_for(&self, height: f64, room: Size) -> f64 {
        let by_ratio = self.ratio.map(|ratio| height * ratio);
        by_ratio.or(self.width).unwrap_or(room.width)
    }

    /// The largest size that has room in an area, or the smallest one that fills it.
    fn fit(&self, room: Size, fills: bool) -> Size {
        let Some(ratio) = self.ratio else {
            return room;
        };
        let is_higher = room.width / ratio >= room.height;
        if is_higher == fills {
            Size::new(room.width, room.width / ratio)
        } else {
            Size::new(room.height * ratio, room.height)
        }
    }
}

impl Placing<'_> {
    /// How large something is, before it is repeated.
    fn size_of(&self, natural: Natural, room: Size) -> Size {
        let (width, height) = match self.size {
            BackgroundSize::Cover => {
                return self.round(natural.fit(room, true), room, (false, false));
            }
            BackgroundSize::Contain => {
                return self.round(natural.fit(room, false), room, (false, false));
            }
            BackgroundSize::ExplicitSize { width, height } => (width, height),
        };
        let given = |size: &NonNegativeLengthPercentageOrAuto, room: f64| match size {
            NonNegativeLengthPercentageOrAuto::LengthPercentage(size) => {
                Some(pixels(&size.0, room))
            }
            NonNegativeLengthPercentageOrAuto::Auto => None,
        };
        let (width, height) = (given(width, room.width), given(height, room.height));
        let size = match (width, height) {
            (Some(width), Some(height)) => Size::new(width, height),
            (Some(width), None) => Size::new(width, natural.height_for(width, room)),
            (None, Some(height)) => Size::new(natural.width_for(height, room), height),
            (None, None) => natural.size_in(room),
        };
        self.round(size, room, (width.is_none(), height.is_none()))
    }

    /// Changes a size so that it fits into the area a whole number of times, if the page asks for that.
    /// `is_free` tells which sides follow the other one then.
    fn round(&self, size: Size, room: Size, is_free: (bool, bool)) -> Size {
        let is_round = |repeat| repeat == BackgroundRepeatKeyword::Round;
        let (across, down) = (is_round(self.repeat.0), is_round(self.repeat.1));
        let fitted = |size: f64, room: f64| {
            let count = room / size;
            if count.is_finite() {
                room / count.round().max(1.0)
            } else {
                size
            }
        };
        let width = if across {
            fitted(size.width, room.width)
        } else {
            size.width
        };
        let height = if down {
            fitted(size.height, room.height)
        } else {
            size.height
        };
        match (across, down) {
            (true, false) if is_free.1 => Size::new(width, size.height * width / size.width),
            (false, true) if is_free.0 => Size::new(size.width * height / size.height, height),
            _ => Size::new(width, height),
        }
    }
}

impl<'a> Layer<'a> {
    /// Nothing if there is nothing to see. `current` is what `currentcolor` stands for.
    pub fn of_gradient(
        gradient: &Gradient,
        area: Rect,
        placing: &Placing,
        current: &AbsoluteColor,
    ) -> Option<Self> {
        let size = placing.size_of(Natural::default(), area.size());
        let (across, down) = Tiles::both(area, size, placing)?;
        let shades = Shades::new(gradient, size, current)?;
        Some(Self {
            paint: Paint::Shades(Rc::new(shades)),
            whole: size,
            part: size.to_rect(),
            across,
            down,
        })
    }

    /// The same for a picture, which `draw` makes in the size that it gets.
    pub fn of_picture(
        natural: Natural,
        area: Rect,
        placing: &Placing,
        draw: impl FnOnce(Size) -> Option<Rc<Picture<'a>>>,
    ) -> Option<Self> {
        let size = placing.size_of(natural, area.size());
        let (mut across, mut down) = Tiles::both(area, size, placing)?;
        let picture = draw(size)?;
        // A pattern has the same color everywhere, unless it is only repeated in one direction.
        let is_pattern = across.is_repeated && down.is_repeated;
        if is_pattern && (across.is_fine || down.is_fine || picture.is_even()) {
            (across.is_fine, down.is_fine) = (true, true);
        }
        Some(Self {
            paint: Paint::Picture(picture),
            whole: size,
            part: size.to_rect(),
            across,
            down,
        })
    }

    /// A part of something that is `whole` pixels large, for an area of a border. `tile` is how large it is
    /// there before it is repeated.
    pub fn of_border(
        paint: Paint<'a>,
        (whole, part): (Size, Rect),
        area: Rect,
        tile: Size,
        repeat: (BorderImageRepeatKeyword, BorderImageRepeatKeyword),
    ) -> Option<Self> {
        Some(Self {
            paint,
            whole,
            part,
            across: Tiles::of_border((area.x0, area.x1), tile.width, repeat.0)?,
            down: Tiles::of_border((area.y0, area.y1), tile.height, repeat.1)?,
        })
    }

    /// The mean color in an area of the page, with alpha as the last value.
    pub fn mean(&self, area: Rect) -> [f32; 4] {
        let (width, height) = (area.width().max(TINY), area.height().max(TINY));
        let (wider, higher) = (
            self.part.width() / self.across.size,
            self.part.height() / self.down.size,
        );
        let start = self.part.origin();
        let mut sum = [0.0; 4];
        for (y0, y1, down) in self.down.parts(area.y0, area.y0 + height) {
            for (x0, x1, across) in self.across.parts(area.x0, area.x0 + width) {
                let part = Rect::new(
                    start.x + x0 * wider,
                    start.y + y0 * higher,
                    start.x + x1 * wider,
                    start.y + y1 * higher,
                );
                let color = match &self.paint {
                    Paint::Shades(shades) => shades.mean(part),
                    Paint::Picture(picture) => picture.mean(part, self.whole),
                };
                add(&mut sum, color, across * down);
            }
        }
        let [r, g, b, alpha] = sum.map(|value| value as f32);
        if alpha <= 0.0 {
            return [0.0; 4];
        }
        let [r, g, b] = [r, g, b].map(|value| (value / alpha).clamp(0.0, 1.0));
        [r, g, b, alpha.min(1.0)]
    }

    /// Whether nothing behind it can be seen in an area.
    pub fn hides(&self, area: Rect) -> bool {
        let is_solid = match &self.paint {
            Paint::Shades(shades) => shades.is_solid(),
            Paint::Picture(_) => false,
        };
        is_solid && self.across.fills(area.x0, area.x1) && self.down.fills(area.y0, area.y1)
    }

    /// Whether all colors beside each other in an area are the same.
    pub fn is_even_across(&self, area: Rect) -> bool {
        let is_same = match &self.paint {
            Paint::Shades(shades) => shades.is_even_across(area.width()),
            Paint::Picture(_) => false,
        };
        self.across.is_fine || (is_same && self.across.fills(area.x0, area.x1))
    }

    /// Whether it is only a line in a larger area. Pages underline text like this.
    pub fn is_line(&self, area: Rect, thin: Size) -> bool {
        self.across.is_single_within(area.width(), thin.width)
            || self.down.is_single_within(area.height(), thin.height)
    }

    /// The picture, if it is large enough to show more than its colors.
    pub fn picture(&self) -> Option<&Rc<Picture<'a>>> {
        self.any_picture()
            .filter(|_| !self.across.is_fine && !self.down.is_fine)
    }

    /// The picture, even if it is part of a fine pattern.
    pub fn any_picture(&self) -> Option<&Rc<Picture<'a>>> {
        match &self.paint {
            Paint::Picture(picture) => Some(picture),
            _ => None,
        }
    }

    /// The part of an area that it is in.
    pub fn reach(&self, area: Rect) -> Rect {
        let (x0, x1) = self.across.reach(area.x0, area.x1);
        let (y0, y1) = self.down.reach(area.y0, area.y1);
        Rect::new(x0, y0, x1, y1)
    }

    /// The same without any other repetitions than the one in this place.
    pub fn only_in(mut self, place: Rect) -> Self {
        for (tiles, start) in [(&mut self.across, place.x0), (&mut self.down, place.y0)] {
            *tiles = Tiles {
                start,
                size: tiles.size,
                step: None,
                is_repeated: false,
                is_fine: false,
            };
        }
        self
    }

    /// After how many pixels it starts again to the right.
    pub fn period(&self) -> Option<f64> {
        self.across.step
    }

    /// Whether the page repeats it to the sides, and not downwards.
    pub fn is_in_line(&self) -> bool {
        self.across.step.is_some() && self.down.step.is_none()
    }

    /// The same, but with the shape of each repetition, also if these are small.
    pub fn with_shapes(mut self) -> Self {
        self.across.is_fine = false;
        self.down.is_fine = false;
        self
    }

    /// Everywhere that it is to be drawn to fill an area.
    pub fn places(&self, area: Rect) -> impl Iterator<Item = Rect> {
        let rows = self.down.starts(area.y0, area.y1);
        rows.flat_map(move |y| {
            let cols = self.across.starts(area.x0, area.x1);
            cols.map(move |x| Rect::from_origin_size((x, y), (self.across.size, self.down.size)))
        })
    }
}

/// Where the repetitions of something are, in one direction.
struct Tiles {
    start: f64,
    size: f64,
    /// From the start of one to the start of the next, unless there is only one.
    step: Option<f64>,
    /// Whether there is more than one in the area.
    is_repeated: bool,
    is_fine: bool,
}

impl Tiles {
    fn both(area: Rect, size: Size, placing: &Placing) -> Option<(Self, Self)> {
        let (x, y) = placing.position;
        let across = Self::new(
            (area.x0, area.x1),
            size.width,
            x,
            placing.repeat.0,
            FINE.width,
        );
        let down = Self::new(
            (area.y0, area.y1),
            size.height,
            y,
            placing.repeat.1,
            FINE.height,
        );
        across.zip(down)
    }

    fn new(
        (start, end): (f64, f64),
        size: f64,
        position: &LengthPercentage,
        repeat: BackgroundRepeatKeyword,
        fine: f64,
    ) -> Option<Self> {
        let room = end - start;
        let count = room / size;
        // What is smaller than a pixel is not drawn by others either.
        if !size.is_finite() || size < 1.0 {
            return None;
        }
        let place = start + pixels(position, room - size);
        let (start, step) = match repeat {
            BackgroundRepeatKeyword::NoRepeat => (place, None),
            BackgroundRepeatKeyword::Repeat | BackgroundRepeatKeyword::Round => (place, Some(size)),
            BackgroundRepeatKeyword::Space if count >= 2.0 => {
                (start, Some((room - size) / (count.floor() - 1.0)))
            }
            BackgroundRepeatKeyword::Space => (place, None),
        };
        let is_repeated = step.is_some_and(|step| step < room);
        Some(Self {
            start,
            size,
            step,
            is_repeated,
            is_fine: is_repeated && step.is_some_and(|step| step < fine),
        })
    }

    /// The same for a part of a border. Nothing if there is no room for a whole one that has to be whole.
    fn of_border(
        (start, end): (f64, f64),
        size: f64,
        repeat: BorderImageRepeatKeyword,
    ) -> Option<Self> {
        let room = end - start;
        let count = room / size;
        if !count.is_finite() || room <= 0.0 || size < TINY {
            return None;
        }
        let (start, size, step) = match repeat {
            BorderImageRepeatKeyword::Stretch => (start, room, None),
            BorderImageRepeatKeyword::Repeat => (start + (room - size) / 2.0, size, Some(size)),
            BorderImageRepeatKeyword::Round => {
                let size = room / count.round().max(1.0);
                (start, size, Some(size))
            }
            BorderImageRepeatKeyword::Space => {
                let count = (count + TINY).floor();
                if count < 1.0 {
                    return None;
                }
                let gap = (room - size * count) / (count + 1.0);
                (start + gap, size, Some(size + gap))
            }
        };
        let is_repeated = step.is_some_and(|step| step < room);
        Some(Self {
            start,
            size,
            step,
            is_repeated,
            is_fine: is_repeated && step.is_some_and(|step| step < FINE_BORDER),
        })
    }

    /// The tiles that are between two places, at least with a part of them.
    fn tiles(&self, from: f64, to: f64) -> std::ops::Range<i64> {
        let index = |place: f64| match self.step {
            Some(step) => ((place - self.start) / step).floor() as i64,
            None => 0,
        };
        index(from)..index(to) + 1
    }

    fn start_of(&self, tile: i64) -> f64 {
        self.start + self.step.map_or(0.0, |step| step * tile as f64)
    }

    /// Where the tiles between two places start.
    fn starts(&self, from: f64, to: f64) -> impl Iterator<Item = f64> {
        let starts = self.tiles(from, to).map(|tile| self.start_of(tile));
        starts.filter(move |start| *start < to && start + self.size > from)
    }

    fn reach(&self, from: f64, to: f64) -> (f64, f64) {
        match self.step {
            Some(_) => (from, to),
            None => {
                let start = from.max(self.start);
                (start, to.min(self.start + self.size).max(start))
            }
        }
    }

    /// The parts between two places, measured from the start of the tile that each of them is in, and how much
    /// of the whole each of them is.
    fn parts(&self, from: f64, to: f64) -> impl Iterator<Item = (f64, f64, f64)> {
        let length = to - from;
        let step = self.step.unwrap_or(f64::INFINITY);
        let is_same = self.is_fine || length / step > MOST_TILES;
        let same = is_same.then_some((0.0, self.size, self.size / step));
        let tiles = if is_same { 0..0 } else { self.tiles(from, to) };
        let parts = tiles.filter_map(move |tile| {
            let start = self.start_of(tile);
            let (from, to) = ((from - start).max(0.0), (to - start).min(self.size));
            (from < to).then_some((from, to, (to - from) / length))
        });
        same.into_iter().chain(parts)
    }

    fn fills(&self, from: f64, to: f64) -> bool {
        const NEAR: f64 = 0.01;
        match self.step {
            Some(step) => step <= self.size + NEAR,
            None => self.start <= from + NEAR && self.start + self.size >= to - NEAR,
        }
    }

    fn is_single_within(&self, room: f64, thin: f64) -> bool {
        self.step.is_none() && self.size < thin && self.size < room / 2.0
    }
}

pub fn add(sum: &mut Color4, color: Color4, weight: f64) {
    for (sum, value) in sum.iter_mut().zip(color) {
        *sum += value * weight;
    }
}

pub fn pixels(length: &LengthPercentage, whole: f64) -> f64 {
    length.resolve(Length::new(whole as f32)).px().into()
}
