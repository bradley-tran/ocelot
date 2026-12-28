//! Works out the colors of gradients, such as `linear-gradient(red, blue)`, that pages have behind their text.
//!
//! A cell only has one background, so what counts is the mean color of a gradient in the area of a cell. Thin
//! lines and small patterns have little weight in it, wherever they are in the cell.

use kurbo::{Point, Rect, Size, Vec2};
use style::color::mix::{ColorInterpolationMethod, ColorMixItem, mix_many};
use style::color::{AbsoluteColor, ColorSpace};
use style::values::computed::background::BackgroundSize;
use style::values::computed::image::{Gradient as Description, LineDirection};
use style::values::computed::{
    AngleOrPercentage, Color, Length, LengthPercentage, NonNegativeLengthPercentageOrAuto, Position,
};
use style::values::generics::color::ColorMixKind;
use style::values::generics::image::{
    Circle, Ellipse, EndingShape, GradientCompatMode, GradientFlags, GradientItem, ShapeExtent,
};
use style::values::specified::background::BackgroundRepeatKeyword;
use style::values::specified::position::{HorizontalPositionKeyword, VerticalPositionKeyword};

use crate::cell_font::{CELL_H, CELL_W};

/// Red, green, blue and alpha. The others are already multiplied by alpha.
type Color4 = [f64; 4];

/// Into how many straight parts a change of color is divided that is not straight in itself.
const PARTS: usize = 12;
/// How large the areas are that round gradients are divided into, in pixels, and how many pairs of them there
/// are at most beside each other.
const SPOT: f64 = 4.0;
const MOST_SPOTS: f64 = 16.0;
/// An area with more repetitions of a gradient than this has the mean color of all of it.
const MOST_TILES: f64 = 64.0;
/// Patterns that are repeated after fewer pixels than this have the same color everywhere. Their parts would
/// be in different places of each cell.
const FINE: Size = Size::new(4.0 * CELL_W, 4.0 * CELL_H);
/// Areas are never seen as smaller than this, in pixels.
const TINY: f64 = 0.01;

/// A gradient at its place on the page.
pub struct Layer {
    shades: Shades,
    across: Tiles,
    down: Tiles,
}

/// How a page wants a gradient to be placed in an area.
pub struct Placing<'a> {
    pub size: &'a BackgroundSize,
    pub position: (&'a LengthPercentage, &'a LengthPercentage),
    pub repeat: (BackgroundRepeatKeyword, BackgroundRepeatKeyword),
}

impl Layer {
    /// Nothing if there is nothing to see. `current` is what `currentcolor` stands for.
    pub fn new(
        gradient: &Description,
        area: Rect,
        placing: &Placing,
        current: &AbsoluteColor,
    ) -> Option<Self> {
        let (width, height) = match placing.size {
            BackgroundSize::ExplicitSize { width, height } => (Some(width), Some(height)),
            // Gradients have no size of their own.
            BackgroundSize::Cover | BackgroundSize::Contain => (None, None),
        };
        let (x, y) = placing.position;
        let across = Tiles::new((area.x0, area.x1), width, x, placing.repeat.0, FINE.width)?;
        let down = Tiles::new((area.y0, area.y1), height, y, placing.repeat.1, FINE.height)?;
        let size = Size::new(across.size, down.size);
        let shades = Shades::new(gradient, size, current)?;
        Some(Self {
            shades,
            across,
            down,
        })
    }

    /// The mean color in an area of the page, with alpha as the last value.
    pub fn mean(&self, area: Rect) -> [f32; 4] {
        let (width, height) = (area.width().max(TINY), area.height().max(TINY));
        let mut sum = [0.0; 4];
        for (y0, y1, down) in self.down.parts(area.y0, area.y0 + height) {
            for (x0, x1, across) in self.across.parts(area.x0, area.x0 + width) {
                let color = self.shades.mean(Rect::new(x0, y0, x1, y1));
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
        self.shades.ramp.is_solid()
            && self.across.fills(area.x0, area.x1)
            && self.down.fills(area.y0, area.y1)
    }

    /// Whether all colors beside each other in an area are the same.
    pub fn is_even_across(&self, area: Rect) -> bool {
        let is_level = match self.shades.shape {
            Shape::Line { along, .. } => along.x.abs() * area.width() < 0.001,
            _ => false,
        };
        let is_same = is_level || self.shades.ramp.is_fine;
        self.across.is_fine || (is_same && self.across.fills(area.x0, area.x1))
    }

    /// Whether it is only a line in a larger area. Pages underline text like this.
    pub fn is_line(&self, area: Rect, thin: Size) -> bool {
        self.across.is_single_within(area.width(), thin.width)
            || self.down.is_single_within(area.height(), thin.height)
    }
}

/// Where the repetitions of a gradient are, in one direction.
struct Tiles {
    start: f64,
    size: f64,
    /// From the start of one to the start of the next, unless there is only one.
    step: Option<f64>,
    is_fine: bool,
}

impl Tiles {
    fn new(
        (start, end): (f64, f64),
        size: Option<&NonNegativeLengthPercentageOrAuto>,
        position: &LengthPercentage,
        repeat: BackgroundRepeatKeyword,
        fine: f64,
    ) -> Option<Self> {
        let room = end - start;
        let mut size = match size {
            Some(NonNegativeLengthPercentageOrAuto::LengthPercentage(size)) => {
                pixels(&size.0, room)
            }
            _ => room,
        };
        let count = room / size;
        if repeat == BackgroundRepeatKeyword::Round && count.is_finite() {
            size = room / count.round().max(1.0);
        }
        // What is smaller than a pixel is not drawn by others either.
        if size.is_nan() || size < 1.0 {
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
        Some(Self {
            start,
            size,
            step,
            is_fine: step.is_some_and(|step| step < fine && step < room),
        })
    }

    /// The parts between two places, measured from the start of the tile that each of them is in, and how much
    /// of the whole each of them is.
    fn parts(&self, from: f64, to: f64) -> impl Iterator<Item = (f64, f64, f64)> {
        let length = to - from;
        let step = self.step.unwrap_or(f64::INFINITY);
        let is_same = self.is_fine || length / step > MOST_TILES;
        let same = is_same.then_some((0.0, self.size, self.size / step));
        let index = |place: f64| match self.step {
            Some(step) => ((place - self.start) / step).floor() as i64,
            None => 0,
        };
        let tiles = if is_same {
            0..0
        } else {
            index(from)..index(to) + 1
        };
        let parts = tiles.filter_map(move |tile| {
            let before = self.step.map_or(0.0, |step| step * tile as f64);
            let start = self.start + before;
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

/// A gradient in a tile, whose upper left corner is at zero.
struct Shades {
    shape: Shape,
    ramp: Ramp,
}

/// How far each place in a tile is on the way through the colors.
enum Shape {
    /// What each pixel to the right and down adds, and where the corner is.
    Line {
        along: Vec2,
        start: f64,
    },
    Round {
        center: Point,
        radii: Size,
    },
    /// Where it starts, in whole turns.
    Turn {
        center: Point,
        start: f64,
    },
}

impl Shades {
    fn new(gradient: &Description, size: Size, current: &AbsoluteColor) -> Option<Self> {
        let is_repeating = |flags: &GradientFlags| flags.contains(GradientFlags::REPEATING);
        let on_line = |length: f64| move |place: &LengthPercentage| pixels(place, length) / length;
        let (shape, ramp) = match gradient {
            Description::Linear {
                direction,
                color_interpolation_method: method,
                items,
                flags,
                compat_mode,
            } => {
                let way = way_of(direction, *compat_mode, size);
                let length = (way.x * size.width).abs() + (way.y * size.height).abs();
                let along = way / length;
                let start = 0.5 - along.dot(size.to_vec2() / 2.0);
                let stops = stops(items, on_line(length), *method, current);
                let ramp = Ramp::new(stops, is_repeating(flags), length);
                (Shape::Line { along, start }, ramp)
            }
            Description::Radial {
                shape,
                position,
                color_interpolation_method: method,
                items,
                flags,
                ..
            } => {
                let center = place_of(position, size);
                let radii = radii_of(shape, center, size);
                let stops = stops(items, on_line(radii.width), *method, current);
                let ramp = Ramp::new(stops, is_repeating(flags), radii.width);
                (Shape::Round { center, radii }, ramp)
            }
            Description::Conic {
                angle,
                position,
                color_interpolation_method: method,
                items,
                flags,
            } => {
                let turn = |place: &AngleOrPercentage| match place {
                    AngleOrPercentage::Percentage(part) => part.0.into(),
                    AngleOrPercentage::Angle(angle) => f64::from(angle.degrees()) / 360.0,
                };
                let shape = Shape::Turn {
                    center: place_of(position, size),
                    start: f64::from(angle.degrees()) / 360.0,
                };
                let stops = stops(items, turn, *method, current);
                (shape, Ramp::new(stops, is_repeating(flags), f64::INFINITY))
            }
        };
        Some(Self { shape, ramp: ramp? })
    }

    fn mean(&self, part: Rect) -> Color4 {
        if let Shape::Line { along, start } = self.shape {
            let middle = start + along.dot(part.center().to_vec2());
            let reach = (along.x * part.width()).abs() + (along.y * part.height()).abs();
            return self.ramp.mean(middle - reach / 2.0, middle + reach / 2.0);
        }
        // An even number, so that the parts of small patterns count the same.
        let count = |length: f64| (length / SPOT / 2.0).ceil().clamp(1.0, MOST_SPOTS) * 2.0;
        let (cols, rows) = (count(part.width()), count(part.height()));
        let spot = Size::new(part.width() / cols, part.height() / rows);
        let mut sum = [0.0; 4];
        for row in 0..rows as usize {
            for col in 0..cols as usize {
                let (x, y) = (col as f64 + 0.5, row as f64 + 0.5);
                let place = part.origin() + Vec2::new(x * spot.width, y * spot.height);
                add(&mut sum, self.spot(place, spot), 1.0 / (rows * cols));
            }
        }
        sum
    }

    /// The color of a small area around a place in a round gradient.
    fn spot(&self, place: Point, size: Size) -> Color4 {
        match self.shape {
            Shape::Line { .. } => [0.0; 4],
            Shape::Round { center, radii } => {
                let part = |along: Vec2| Vec2::new(along.x / radii.width, along.y / radii.height);
                let (way, half) = (part(place - center), part(size.to_vec2() / 2.0));
                let far = way.hypot();
                let reach = if far > half.hypot() {
                    (way.x.abs() * half.x + way.y.abs() * half.y) / far
                } else {
                    half.hypot()
                };
                self.ramp.mean((far - reach).max(0.0), far + reach)
            }
            Shape::Turn { center, start } => {
                let way = place - center;
                let turn = way.x.atan2(-way.y) / std::f64::consts::TAU - start;
                self.ramp.at(turn.rem_euclid(1.0))
            }
        }
    }
}

/// The colors on the way through a gradient, which change evenly from each one to the next.
struct Ramp {
    stops: Vec<(f64, Color4)>,
    /// All colors before each stop, added up.
    sums: Vec<Color4>,
    is_repeating: bool,
    is_fine: bool,
}

impl Ramp {
    /// `length` is how long the whole way is, in pixels.
    fn new(stops: Vec<(f64, Color4)>, is_repeating: bool, length: f64) -> Option<Self> {
        let mut sum = [0.0; 4];
        let mut sums = vec![sum];
        for two in stops.windows(2) {
            let [(from, first), (to, last)] = [two[0], two[1]];
            add(&mut sum, between(first, last, 0.5), to - from);
            sums.push(sum);
        }
        let (first, last) = (stops.first()?.0, stops.last()?.0);
        let is_repeating = is_repeating && last - first > 1e-6;
        (first.is_finite() && last.is_finite()).then_some(Self {
            stops,
            sums,
            is_repeating,
            is_fine: is_repeating && (last - first) * length < FINE.width,
        })
    }

    fn is_solid(&self) -> bool {
        self.stops.iter().all(|(_, color)| color[3] >= 0.999)
    }

    /// How often the colors are repeated before a place, and where it is among them.
    fn turn(&self, place: f64) -> (f64, f64) {
        let (start, end) = (self.stops[0].0, self.stops[self.stops.len() - 1].0);
        if self.is_repeating {
            let turns = ((place - start) / (end - start)).floor();
            (turns, place - turns * (end - start))
        } else {
            (0.0, place)
        }
    }

    fn at(&self, place: f64) -> Color4 {
        self.known(self.turn(place).1).0
    }

    /// The color at a place, and all colors before it added up.
    fn known(&self, place: f64) -> (Color4, Color4) {
        let next = self.stops.partition_point(|(at, _)| *at <= place);
        let before = next.saturating_sub(1);
        let (start, first) = self.stops[before];
        let color = match self.stops.get(next).filter(|_| next > 0) {
            Some((end, last)) => between(first, *last, (place - start) / (end - start)),
            None => first,
        };
        let mut sum = self.sums[before];
        add(&mut sum, between(first, color, 0.5), place - start);
        (color, sum)
    }

    /// The mean color between two places.
    fn mean(&self, mut from: f64, mut to: f64) -> Color4 {
        if self.is_fine {
            (from, to) = (self.stops[0].0, self.stops[self.stops.len() - 1].0);
        }
        if to - from < 1e-6 {
            return self.at(from);
        }
        let mut mean = [0.0; 4];
        for (place, sign) in [(to, 1.0), (from, -1.0)] {
            let (turns, place) = self.turn(place);
            add(&mut mean, self.known(place).1, sign / (to - from));
            add(
                &mut mean,
                self.sums[self.sums.len() - 1],
                turns * sign / (to - from),
            );
        }
        mean
    }
}

/// The colors of a gradient and where they are. `place` tells how far something is on the way.
fn stops<T>(
    items: &[GradientItem<Color, T>],
    place: impl Fn(&T) -> f64,
    method: ColorInterpolationMethod,
    current: &AbsoluteColor,
) -> Vec<(f64, Color4)> {
    let mut known: Vec<(Option<f64>, Option<AbsoluteColor>)> = items
        .iter()
        .map(|item| match item {
            GradientItem::SimpleColorStop(color) => {
                (None, Some(color.resolve_to_absolute(current)))
            }
            GradientItem::ComplexColorStop { color, position } => (
                Some(place(position)),
                Some(color.resolve_to_absolute(current)),
            ),
            GradientItem::InterpolationHint(position) => (Some(place(position)), None),
        })
        .collect();
    if let Some((last, _)) = known.last_mut() {
        last.get_or_insert(1.0);
    }
    if let Some((first, _)) = known.first_mut() {
        first.get_or_insert(0.0);
    }
    // None of them can be before an earlier one, and those without a place share the room between others.
    let mut places: Vec<f64> = Vec::with_capacity(known.len());
    for (index, (at, _)) in known.iter().enumerate() {
        let before = places.last().copied();
        let after = || {
            let rest = known[index..].iter().map(|(at, _)| *at);
            let (count, at) = rest
                .enumerate()
                .find_map(|(count, at)| Some((count, at?)))?;
            let before = before?;
            Some(before + (at.max(before) - before) / (count + 1) as f64)
        };
        let at = at.or_else(after).unwrap_or(0.0);
        places.push(before.map_or(at, |before| at.max(before)));
    }

    let mut stops = Vec::new();
    let mut last: Option<(f64, AbsoluteColor)> = None;
    let mut middle = None;
    for (at, (_, color)) in places.into_iter().zip(known) {
        let Some(color) = color else {
            middle = Some(at);
            continue;
        };
        let middle = middle.take();
        let Some((start, first)) = last.replace((at, color)) else {
            stops.push((at, multiplied(color)));
            continue;
        };
        // The page can say where both colors have the same weight.
        let middle = middle.map(|middle| (middle - start) / (at - start));
        let is_straight = middle.is_none() && method.space == ColorSpace::Srgb;
        match middle.unwrap_or(0.5) {
            _ if is_straight || at == start => {}
            middle if middle > 0.999 => stops.push((at, multiplied(first))),
            middle => {
                let bend = 0.5_f64.ln() / middle.ln();
                // Some for the places that are far from each other, and some for the colors that are.
                let even = (1..PARTS).map(|part| part as f64 / PARTS as f64);
                let mut parts: Vec<_> = even.flat_map(|it| [it, it.powf(1.0 / bend)]).collect();
                parts.sort_by(f64::total_cmp);
                stops.extend(parts.into_iter().map(|part| {
                    let weight = part.powf(bend) as f32;
                    let items = [
                        ColorMixItem::new(first, 1.0 - weight),
                        ColorMixItem::new(color, weight),
                    ];
                    let color = mix_many(method, &items, ColorMixKind::Weighted);
                    (start + (at - start) * part, multiplied(color))
                }));
            }
        }
        stops.push((at, multiplied(color)));
    }
    stops
}

fn multiplied(color: AbsoluteColor) -> Color4 {
    let color = color.to_color_space(ColorSpace::Srgb);
    let [r, g, b, alpha] = color
        .raw_components()
        .map(|value| f64::from(value).clamp(0.0, 1.0));
    [r * alpha, g * alpha, b * alpha, alpha]
}

fn between(first: Color4, last: Color4, part: f64) -> Color4 {
    std::array::from_fn(|index| first[index] + (last[index] - first[index]) * part)
}

fn add(sum: &mut Color4, color: Color4, weight: f64) {
    for (sum, value) in sum.iter_mut().zip(color) {
        *sum += value * weight;
    }
}

fn pixels(length: &LengthPercentage, whole: f64) -> f64 {
    length.resolve(Length::new(whole as f32)).px().into()
}

fn place_of(position: &Position, size: Size) -> Point {
    Point::new(
        pixels(&position.horizontal, size.width),
        pixels(&position.vertical, size.height),
    )
}

/// Which way a gradient goes, with a length of 1.
fn way_of(direction: &LineDirection, compat_mode: GradientCompatMode, size: Size) -> Vec2 {
    let is_modern = compat_mode == GradientCompatMode::Modern;
    let across = |keyword: &HorizontalPositionKeyword| match keyword {
        HorizontalPositionKeyword::Left => -1.0,
        HorizontalPositionKeyword::Right => 1.0,
    };
    let down = |keyword: &VerticalPositionKeyword| match keyword {
        VerticalPositionKeyword::Top => -1.0,
        VerticalPositionKeyword::Bottom => 1.0,
    };
    let way = match direction {
        LineDirection::Angle(angle) => {
            let angle = f64::from(angle.radians());
            // The old notation starts at the right and turns the other way.
            return match is_modern {
                true => Vec2::new(angle.sin(), -angle.cos()),
                false => Vec2::new(angle.cos(), -angle.sin()),
            };
        }
        LineDirection::Horizontal(x) => Vec2::new(across(x), 0.0),
        LineDirection::Vertical(y) => Vec2::new(0.0, down(y)),
        // The other two corners have the color in the middle.
        LineDirection::Corner(x, y) => {
            Vec2::new(across(x) * size.height, down(y) * size.width).normalize()
        }
    };
    // The old notation says where a gradient starts, and not where it ends.
    if is_modern { way } else { -way }
}

/// How far a round gradient reaches from its center.
fn radii_of(
    shape: &style::values::computed::image::EndingShape,
    center: Point,
    size: Size,
) -> Size {
    let (left, right) = (center.x.abs(), (size.width - center.x).abs());
    let (top, bottom) = (center.y.abs(), (size.height - center.y).abs());
    let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
    let corners = corners.map(|(x, y)| Vec2::new(x, y));
    let near = Size::new(left.min(right), top.min(bottom));
    let far = Size::new(left.max(right), top.max(bottom));
    let by_length = |a: &Vec2, b: &Vec2| a.hypot().total_cmp(&b.hypot());
    let nearest = corners.into_iter().min_by(by_length).unwrap_or_default();
    let farthest = corners.into_iter().max_by(by_length).unwrap_or_default();
    let radii = match shape {
        EndingShape::Circle(circle) => {
            let radius = match circle {
                Circle::Radius(radius) => radius.0.px().into(),
                Circle::Extent(ShapeExtent::ClosestSide | ShapeExtent::Contain) => {
                    near.width.min(near.height)
                }
                Circle::Extent(ShapeExtent::FarthestSide) => far.width.max(far.height),
                Circle::Extent(ShapeExtent::ClosestCorner) => nearest.hypot(),
                Circle::Extent(ShapeExtent::FarthestCorner | ShapeExtent::Cover) => {
                    farthest.hypot()
                }
            };
            Size::new(radius, radius)
        }
        EndingShape::Ellipse(ellipse) => {
            // It goes through a corner, and has the same proportions as one that ends at the sides.
            let through = |corner: Vec2, sides: Size| {
                let scale =
                    (corner.x / sides.width.max(TINY)).hypot(corner.y / sides.height.max(TINY));
                sides * scale
            };
            match ellipse {
                Ellipse::Radii(x, y) => {
                    Size::new(pixels(&x.0, size.width), pixels(&y.0, size.height))
                }
                Ellipse::Extent(ShapeExtent::ClosestSide | ShapeExtent::Contain) => near,
                Ellipse::Extent(ShapeExtent::FarthestSide) => far,
                Ellipse::Extent(ShapeExtent::ClosestCorner) => through(nearest, near),
                Ellipse::Extent(ShapeExtent::FarthestCorner | ShapeExtent::Cover) => {
                    through(farthest, far)
                }
            }
        }
    };
    Size::new(radii.width.max(TINY), radii.height.max(TINY))
}
