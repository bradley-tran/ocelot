//! Finds out what the shapes that pages cut out with `clip-path`, and boxes that are turned, leave of the cells
//! that they are in.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Ellipse, PathEl, Point, Rect, Shape as _, Size, Vec2};
use style::properties::ComputedValues;
use style::values::computed::basic_shape::{BasicShape, ClipPath, FillRule, ShapeRadius};
use style::values::computed::{BorderRadius, Position};
use style::values::generics::basic_shape::GenericPathOrShapeFunction;
use style::values::generics::position::GenericPositionOrAuto;

use crate::cell_font::{CELL_H, CELL_W};
use crate::corners::{self, Corners};
use crate::grid::Share;
use crate::layer::pixels;
use crate::picture::{BLOCK_COLS, BLOCK_ROWS, BLOCKS};

/// A block is whole if at least this much of it is left, and otherwise it is gone. A cell has only two colors.
/// Blocks that are half there would make slanted sides, which touch many cells, look uneven.
const LEAST_LEFT: f64 = 0.5;
/// In how many lines a block is measured.
const LINES: usize = 8;
/// How far the straight lines that stand for a curve can be away from it, in pixels.
const TOLERANCE: f64 = 0.1;
/// Pages also use enormous shapes, of which only a part can be seen. This is as large as they get, in pixels.
const LARGEST: f64 = 4e6;
/// A cell is not touched by something that is less than this part of it inside of it.
const LEAST_TOUCH: f64 = 0.02;
/// How much of a cell has to be inside for a picture that the terminal draws. This is less than a pixel.
const LEAST_PIXELS: f64 = 0.004;

/// What something that is drawn as a whole loses at its edges.
#[derive(Clone, Hash)]
pub enum Cut {
    Corners(Corners),
    Shape(Shape),
}

impl Cut {
    /// How much is left of the blocks of a cell, and in which column this can change.
    pub fn share(&self, col: i64, row: i64) -> (Share, i64) {
        match self {
            Self::Corners(corners) => corners.share(col, row),
            Self::Shape(shape) => shape.share(col, row),
        }
    }

    /// Whether something can be missing in a row.
    pub fn cuts_in(&self, row: i64) -> bool {
        match self {
            Self::Corners(corners) => corners.cuts_in(row),
            Self::Shape(shape) => shape.cuts_in(row),
        }
    }

    /// Whether a cell keeps some pixels, even if it is too little for its blocks.
    pub fn has_pixels(&self, col: i64, row: i64) -> bool {
        match self {
            // Their blocks can also be there partly.
            Self::Corners(_) => false,
            Self::Shape(shape) => shape.left(col, row).is_none_or(|left| left.has_pixels),
        }
    }

    /// The same as seen from another cell.
    pub fn seen_from(&self, from: (i64, i64)) -> Self {
        match self {
            Self::Corners(corners) => Self::Corners(corners.seen_from(from)),
            Self::Shape(shape) => Self::Shape(shape.seen_from(from)),
        }
    }

    /// Lets the pixels of a picture fade that are cut off. They are those in the given columns and rows of pixels
    /// from the cell where this starts to count. `cell` is the size of a cell in pixels.
    pub fn trim(
        &self,
        colors: &mut [[f32; 4]],
        cols: &Range<u32>,
        rows: &Range<u32>,
        cell: (u16, u16),
    ) {
        match self {
            Self::Corners(corners) => corners.trim(colors, cols, rows, cell),
            Self::Shape(shape) => shape.trim(colors, cols, rows, cell),
        }
    }
}

/// A shape at the cells that it touches.
#[derive(Clone)]
pub struct Shape {
    cols: Range<i64>,
    rows: Range<i64>,
    /// What is left of the cells of each row. Nothing where all of them are whole.
    rests: Arc<[Vec<Left>]>,
    /// Its exact shape, for pictures that the terminal draws. A cell has the size 1 there.
    edges: Arc<[Edge]>,
    is_even_odd: bool,
    /// The column and row from which all of this counts.
    from: (i64, i64),
}

/// How much is left of cells beside each other.
#[derive(Clone)]
struct Left {
    /// The column after the last one.
    end: i64,
    share: Share,
    has_pixels: bool,
}

impl Shape {
    /// `to_cells` leads from the pixels of the path to columns and rows. Only those in `room` count.
    pub fn new(
        path: &BezPath,
        is_even_odd: bool,
        to_cells: Affine,
        room: &(Range<i64>, Range<i64>),
    ) -> Option<Self> {
        let is_known = path.bounding_box().size().max_side() <= LARGEST;
        if !is_known {
            return None;
        }
        let edges = edges_of(path, to_cells);
        let ends = edges.iter().flat_map(|edge| [edge.from, edge.to]);
        let bounds = ends
            .map(|end| Rect::from_points(end, end))
            .reduce(|all, end| all.union(end))?;
        let range = |start: f64, end: f64| {
            (start + LEAST_TOUCH).floor() as i64..(end - LEAST_TOUCH).ceil() as i64
        };
        let within =
            |own: Range<i64>, room: &Range<i64>| own.start.max(room.start)..own.end.min(room.end);
        let cols = within(range(bounds.x0, bounds.x1), &room.0);
        let rows = within(range(bounds.y0, bounds.y1), &room.1);
        if cols.is_empty() || rows.is_empty() {
            return None;
        }
        let of_row = |row| shares_of_row(&edges, is_even_odd, &cols, row);
        let seen = Rect::new(
            cols.start as f64,
            rows.start as f64,
            cols.end as f64,
            rows.end as f64,
        );
        // Of enormous shapes, the edges are often far away.
        let is_seen = |edge: &Edge| Rect::from_points(edge.from, edge.to).overlaps(seen);
        let rests = match edges.iter().any(is_seen) {
            true => rows.clone().map(of_row).collect(),
            false => std::iter::repeat_n(of_row(rows.start), rows.clone().count()).collect(),
        };
        Some(Self {
            cols,
            rows,
            rests,
            edges: edges.into(),
            is_even_odd,
            from: (0, 0),
        })
    }

    /// The cells that it touches, in pixels.
    pub fn area(&self) -> Rect {
        Rect::new(
            self.cols.start as f64 * CELL_W,
            self.rows.start as f64 * CELL_H,
            self.cols.end as f64 * CELL_W,
            self.rows.end as f64 * CELL_H,
        )
    }

    fn row(&self, row: i64) -> &[Left] {
        let index = usize::try_from(row - self.rows.start).ok();
        index
            .and_then(|index| self.rests.get(index))
            .map_or(&[], Vec::as_slice)
    }

    /// Nothing if all of the cell is left, or if the shape is not there at all.
    fn left(&self, col: i64, row: i64) -> Option<&Left> {
        let cells = self.row(row);
        let index = cells.partition_point(|left| left.end <= col);
        cells.get(index).filter(|_| col >= self.cols.start)
    }

    fn share(&self, col: i64, row: i64) -> (Share, i64) {
        const WHOLE: Share = [1.0; BLOCKS];
        if col < self.cols.start && !self.row(row).is_empty() {
            return (WHOLE, self.cols.start);
        }
        match self.left(col, row) {
            Some(Left { end, share, .. }) if share.iter().all(|other| *other == share[0]) => {
                (*share, *end)
            }
            // Cells with a pattern are drawn one by one.
            Some(Left { share, .. }) => (*share, col + 1),
            None => (WHOLE, i64::MAX),
        }
    }

    /// See [`Cut::seen_from`]. This only counts for its pixels.
    fn seen_from(&self, from: (i64, i64)) -> Self {
        Self {
            from,
            ..self.clone()
        }
    }

    /// See [`Cut::trim`].
    fn trim(
        &self,
        colors: &mut [[f32; 4]],
        cols: &Range<u32>,
        rows: &Range<u32>,
        cell: (u16, u16),
    ) {
        /// In how many lines a pixel is measured.
        const LINES: usize = 4;
        let (width, height) = (f64::from(cell.0), f64::from(cell.1));
        let across = Steps {
            start: self.from.0 as f64 + f64::from(cols.start) / width,
            size: 1.0 / width,
            count: cols.len(),
        };
        let place = |y: f64| self.from.1 as f64 + y / height;
        // Many rows of pixels are beside the same edges.
        let mut known: Option<(i64, Vec<&Edge>)> = None;
        for (y, colors) in rows.clone().zip(colors.chunks_mut(cols.len().max(1))) {
            let row = place(f64::from(y) + 0.5).floor() as i64;
            let near = match &known {
                Some((of, near)) if *of == row => near,
                _ => {
                    let near = beside(&self.edges, row as f64, row as f64 + 1.0);
                    &known.insert((row, near)).1
                }
            };
            let lines =
                (0..LINES).map(|line| place(f64::from(y) + (line as f64 + 0.5) / LINES as f64));
            let shares = shares_between(near, self.is_even_odd, &across, lines);
            for (color, share) in colors.iter_mut().zip(shares) {
                if share < 1.0 {
                    *color = color.map(|part| part * share as f32);
                }
            }
        }
    }

    fn cuts_in(&self, row: i64) -> bool {
        !self.row(row).is_empty()
    }

    /// Whether it leaves all of some cells.
    pub fn leaves(&self, cols: &Range<i64>, rows: &Range<i64>) -> bool {
        let is_whole = |row| {
            let mut col = cols.start;
            while col < cols.end {
                let (share, end) = self.share(col, row);
                if share != [1.0; BLOCKS] {
                    return false;
                }
                col = end;
            }
            true
        };
        rows.clone().all(is_whole)
    }
}

impl Hash for Shape {
    fn hash<H: Hasher>(&self, state: &mut H) {
        /// Where it is on a page changes its numbers a bit, but not what one sees.
        const FINEST: f64 = 4096.0;
        self.is_even_odd.hash(state);
        for Edge { from, to } in self.edges.iter() {
            let ends = [from, to].map(|Point { x, y }| {
                let place = [x - self.from.0 as f64, y - self.from.1 as f64];
                place.map(|it| (it * FINEST).round() as i64)
            });
            // Where a curve ends, a tiny edge can be left that is only there in some places.
            if ends[0] != ends[1] {
                ends.hash(state);
            }
        }
    }
}

/// A straight part of the edge of a shape, in cells.
struct Edge {
    from: Point,
    to: Point,
}

fn edges_of(path: &BezPath, to_cells: Affine) -> Vec<Edge> {
    let (mut edges, mut start, mut last) = (Vec::new(), Point::ZERO, Point::ZERO);
    kurbo::flatten(path, TOLERANCE, |part| {
        let end = match part {
            PathEl::MoveTo(to) | PathEl::LineTo(to) => to_cells * to,
            // Shapes are always closed.
            _ => start,
        };
        if matches!(part, PathEl::MoveTo(_)) {
            edges.push((last, start));
            start = end;
        } else {
            edges.push((last, end));
        }
        last = end;
    });
    edges.push((last, start));
    let edges = edges.into_iter().filter(|(from, to)| from != to);
    let edges = edges.filter(|(from, to)| from.is_finite() && to.is_finite());
    edges.map(|(from, to)| Edge { from, to }).collect()
}

/// How much a shape leaves of the cells of a row. Nothing if it leaves all of them.
fn shares_of_row(edges: &[Edge], is_even_odd: bool, cols: &Range<i64>, row: i64) -> Vec<Left> {
    let edges = beside(edges, row as f64, row as f64 + 1.0);
    let width = (cols.end - cols.start) as usize * BLOCK_COLS;
    let across = Steps {
        start: cols.start as f64,
        size: 1.0 / BLOCK_COLS as f64,
        count: width,
    };
    let of_blocks = |index: usize| {
        let lines = (0..LINES).map(|line| {
            let part = (index as f64 + (line as f64 + 0.5) / LINES as f64) / BLOCK_ROWS as f64;
            row as f64 + part
        });
        shares_between(&edges, is_even_odd, &across, lines)
    };
    let blocks: [_; BLOCK_ROWS] = std::array::from_fn(of_blocks);
    let mut left: Vec<Left> = Vec::new();
    let mut is_whole = true;
    for (index, col) in cols.clone().enumerate() {
        let exact: [f64; BLOCKS] = std::array::from_fn(|block| {
            blocks[block / BLOCK_COLS][index * BLOCK_COLS + block % BLOCK_COLS]
        });
        is_whole &= exact.iter().all(|share| *share > 1.0 - LEAST_PIXELS);
        let share = exact.map(|share| if share >= LEAST_LEFT { 1.0 } else { 0.0 });
        let has_pixels = exact.iter().sum::<f64>() > LEAST_PIXELS * BLOCKS as f64;
        match left.last_mut() {
            Some(last) if (last.share, last.has_pixels) == (share, has_pixels) => {
                last.end = col + 1;
            }
            _ => left.push(Left {
                end: col + 1,
                share,
                has_pixels,
            }),
        }
    }
    if is_whole {
        left.clear();
    }
    left
}

/// The edges that are at least partly between two heights.
fn beside(edges: &[Edge], top: f64, bottom: f64) -> Vec<&Edge> {
    let is_beside =
        |edge: &&Edge| edge.from.y.min(edge.to.y) < bottom && edge.from.y.max(edge.to.y) > top;
    edges.iter().filter(is_beside).collect()
}

/// Areas of the same width beside each other, such as blocks or pixels.
struct Steps {
    start: f64,
    size: f64,
    count: usize,
}

/// How much of each area is inside of a shape, where these lines go through them.
fn shares_between(
    edges: &[&Edge],
    is_even_odd: bool,
    across: &Steps,
    lines: impl ExactSizeIterator<Item = f64>,
) -> Vec<f64> {
    let width = across.count;
    let mut shares = vec![0.0; width];
    // By how much more of each area is covered than of the one before it, for those that are all covered.
    let mut steps = vec![0.0; width + 1];
    let mut crossings = Vec::new();
    let count = lines.len() as f64;
    for y in lines {
        crossings.clear();
        crossings.extend(edges.iter().filter_map(|Edge { from, to }| {
            let is_down = to.y > from.y;
            let crosses = (from.y <= y) != (to.y <= y);
            let x = from.x + (y - from.y) / (to.y - from.y) * (to.x - from.x);
            let x = (x - across.start) / across.size;
            crosses.then_some((x.clamp(0.0, width as f64), if is_down { 1 } else { -1 }))
        }));
        crossings.sort_by(|one, other| one.0.total_cmp(&other.0));
        let (mut turns, mut start) = (0, 0.0);
        for (x, turn) in &crossings {
            let is_inside = |turns: i32| match is_even_odd {
                true => turns % 2 != 0,
                false => turns != 0,
            };
            let was_inside = is_inside(turns);
            turns += turn;
            match (was_inside, is_inside(turns)) {
                (false, true) => start = *x,
                (true, false) => cover(&mut shares, &mut steps, start, *x),
                _ => {}
            }
        }
    }
    let mut whole = 0.0;
    for (share, step) in shares.iter_mut().zip(steps) {
        whole += step;
        *share = (*share + whole) / count;
    }
    shares
}

/// Adds a line from one place in a row of blocks to another one.
fn cover(blocks: &mut [f64], steps: &mut [f64], start: f64, end: f64) {
    let (first, last) = (start as usize, end as usize);
    if first == last {
        if let Some(block) = blocks.get_mut(first) {
            *block += end - start;
        }
        return;
    }
    blocks[first] += first as f64 + 1.0 - start;
    if let Some(block) = blocks.get_mut(last) {
        *block += end - last as f64;
    }
    steps[first + 1] += 1.0;
    steps[last] -= 1.0;
}

/// What `clip-path` leaves of an element, in pixels from the corner of its box.
pub enum Rest {
    /// A box, which can have round corners.
    Box(Rect, Option<[Size; 4]>),
    /// Whether the last part is true says how it is filled.
    Path(BezPath, bool),
}

impl Rest {
    /// Nothing if the page does not cut out a shape, or one that is not known here.
    pub fn of(style: &ComputedValues, size: Size) -> Option<Self> {
        let ClipPath::Shape(shape, _) = &style.get_svg().clip_path else {
            return None;
        };
        let place = |position: &Position| {
            Point::new(
                pixels(&position.horizontal, size.width),
                pixels(&position.vertical, size.height),
            )
        };
        let center = |position: &GenericPositionOrAuto<Position>| match position {
            GenericPositionOrAuto::Position(position) => place(position),
            GenericPositionOrAuto::Auto => size.to_rect().center(),
        };
        Some(match &**shape {
            BasicShape::Rect(inset) => {
                let [top, right, bottom, left] =
                    [&inset.rect.0, &inset.rect.1, &inset.rect.2, &inset.rect.3];
                let area = Rect::new(
                    pixels(left, size.width),
                    pixels(top, size.height),
                    size.width - pixels(right, size.width),
                    size.height - pixels(bottom, size.height),
                );
                let BorderRadius {
                    top_left,
                    top_right,
                    bottom_right,
                    bottom_left,
                } = &inset.round;
                let radii = [top_left, top_right, bottom_right, bottom_left];
                // Their percentages are those of the whole box.
                Self::Box(area, corners::radii(radii, size, area.size()))
            }
            BasicShape::Circle(circle) => {
                let center = center(&circle.position);
                let whole = size.to_vec2().hypot() / std::f64::consts::SQRT_2;
                let sides = [sides(center.x, size.width), sides(center.y, size.height)];
                let radius = match &circle.radius {
                    ShapeRadius::Length(radius) => pixels(&radius.0, whole),
                    other => distance(other, &sides.concat(), center, size),
                };
                Self::ellipse(center, Vec2::new(radius, radius))
            }
            BasicShape::Ellipse(ellipse) => {
                let center = center(&ellipse.position);
                let radius = |radius: &ShapeRadius, center_at: f64, length: f64| match radius {
                    ShapeRadius::Length(radius) => pixels(&radius.0, length),
                    other => distance(other, &sides(center_at, length), center, size),
                };
                let across = radius(&ellipse.semiaxis_x, center.x, size.width);
                let down = radius(&ellipse.semiaxis_y, center.y, size.height);
                Self::ellipse(center, Vec2::new(across, down))
            }
            BasicShape::Polygon(polygon) => {
                let points = polygon.coordinates.iter();
                let points = points
                    .map(|at| Point::new(pixels(&at.0, size.width), pixels(&at.1, size.height)));
                let mut path = BezPath::new();
                for (index, point) in points.enumerate() {
                    match index {
                        0 => path.move_to(point),
                        _ => path.line_to(point),
                    }
                }
                Self::Path(path, polygon.fill == FillRule::Evenodd)
            }
            BasicShape::PathOrShape(GenericPathOrShapeFunction::Path(path)) => {
                let mut text = String::new();
                let mut writer = style_traits::CssWriter::new(&mut text);
                path.path.to_css(&mut writer, false).ok()?;
                let known = BezPath::from_svg(&text).ok()?;
                Self::Path(known, path.fill == FillRule::Evenodd)
            }
            BasicShape::PathOrShape(_) => return None,
        })
    }

    fn ellipse(center: Point, radii: Vec2) -> Self {
        let most = LARGEST / 4.0;
        let radii = Vec2::new(radii.x.min(most), radii.y.min(most));
        let path = match radii.x > 0.0 && radii.y > 0.0 {
            true => Ellipse::new(center, radii, 0.0).to_path(TOLERANCE),
            false => BezPath::new(),
        };
        Self::Path(path, false)
    }

    /// The smallest box around it.
    pub fn bounds(&self) -> Rect {
        match self {
            Self::Box(area, _) => *area,
            Self::Path(path, _) if path.is_empty() => Rect::ZERO,
            Self::Path(path, _) => path.bounding_box(),
        }
    }

    pub fn into_path(self) -> (BezPath, bool) {
        match self {
            Self::Box(area, radii) => (rounded(area, radii), false),
            Self::Path(path, is_even_odd) => (path, is_even_odd),
        }
    }
}

fn sides(center: f64, length: f64) -> [f64; 2] {
    [center.abs(), (length - center).abs()]
}

/// How large a circle is that reaches one of the sides or corners of a box.
fn distance(to: &ShapeRadius, sides: &[f64], center: Point, size: Size) -> f64 {
    let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
    let corners =
        corners.map(|(x, y)| center.distance(Point::new(x * size.width, y * size.height)));
    let least = |all: &[f64]| all.iter().copied().fold(f64::MAX, f64::min);
    let most = |all: &[f64]| all.iter().copied().fold(0.0, f64::max);
    match to {
        ShapeRadius::FarthestSide => most(sides),
        ShapeRadius::ClosestCorner => least(&corners),
        ShapeRadius::FarthestCorner => most(&corners),
        _ => least(sides),
    }
}

/// The edge of a box with round corners.
pub fn rounded(area: Rect, radii: Option<[Size; 4]>) -> BezPath {
    /// How far the handles of a curve are from its ends to make it a quarter of a circle.
    const HANDLE: f64 = 0.552_284_75;
    let Some([top_left, top_right, bottom_right, bottom_left]) = radii else {
        return area.to_path(TOLERANCE);
    };
    let mut path = BezPath::new();
    let mut corner = |corner: Point, from: Vec2, to: Vec2| {
        let (start, end) = (corner + from, corner + to);
        match path.is_empty() {
            true => path.move_to(start),
            false => path.line_to(start),
        }
        let handle = 1.0 - HANDLE;
        path.curve_to(corner + from * handle, corner + to * handle, end);
    };
    let (across, down) = (|x| Vec2::new(x, 0.0), |y| Vec2::new(0.0, y));
    corner(area.origin(), down(top_left.height), across(top_left.width));
    corner(
        Point::new(area.x1, area.y0),
        across(-top_right.width),
        down(top_right.height),
    );
    corner(
        Point::new(area.x1, area.y1),
        down(-bottom_right.height),
        across(-bottom_right.width),
    );
    corner(
        Point::new(area.x0, area.y1),
        across(bottom_left.width),
        down(-bottom_left.height),
    );
    path.close_path();
    path
}
