//! Finds what `box-shadow` draws around boxes and at the edges in them.
//!
//! Pages use it for much more than shadows: for frames that take no room, for lines below something, and for colors
//! that go on beyond a box. What is thinner than a cell is a line like a border. A soft shadow is one, too, with the
//! color that it has at the edge of the box.

use blitz_dom::{CopyStyleGetters, Node};
use kurbo::Rect;
use style::properties::ComputedValues;
use style::values::computed::effects::BoxShadow;

use super::{Painter, background_color, cells, srgb};
use crate::cell_font::{CELL_H, CELL_W};
use crate::corners::{Corners, radii_of};
use crate::dom::is_picture;
use crate::grid::{Line, Stroke};
use crate::shapes::Cut;

/// How large a cell is in the direction of the top, right, bottom and left side.
const CELL: [f64; 4] = [CELL_H, CELL_W, CELL_H, CELL_W];
/// Softer shadows inside of a box have no edge that one could draw, in pixels.
const SOFTEST_INSIDE: f64 = 8.0;
/// Colors that are less opaque than this cannot be seen.
const LEAST_TO_SEE: f32 = 0.01;

/// A single shadow.
struct Shadow {
    color: [f32; 4],
    /// How far it reaches beyond the top, right, bottom and left side of the box, or into the box.
    reach: [f64; 4],
    blur: f64,
    is_inside: bool,
}

impl Shadow {
    fn of(shadow: &BoxShadow, style: &ComputedValues) -> Self {
        let base = &shadow.base;
        let (x, y) = (
            f64::from(base.horizontal.px()),
            f64::from(base.vertical.px()),
        );
        let spread = f64::from(shadow.spread.px());
        let away = match shadow.inset {
            true => [y, -x, -y, x],
            false => [-y, x, y, -x],
        };
        Self {
            color: srgb(&base.color.resolve_to_absolute(&style.clone_color())),
            reach: away.map(|away| spread + away),
            blur: base.blur.0.px().into(),
            is_inside: shadow.inset,
        }
    }

    /// The number of whole cells that it fills beyond a side, or that it is away from it.
    fn cells(&self, side: usize) -> f64 {
        (self.reach[side] / CELL[side]).floor()
    }

    fn fills_cells(&self) -> bool {
        self.blur == 0.0 && (0..4).any(|side| self.cells(side) >= 1.0)
    }

    /// The line that it is on one side.
    fn line(&self, side: usize) -> Option<Line> {
        let reach = self.reach[side];
        let mut color = self.color;
        let width = if self.blur == 0.0 {
            if reach <= 0.0 || self.cells(side) >= 1.0 {
                return None;
            }
            reach
        } else {
            if self.is_inside && self.blur > SOFTEST_INSIDE {
                return None;
            }
            // The blur makes a slope out of the edge, with half of the color where the edge would be.
            color[3] *= slope(reach / (self.blur / 2.0));
            1.0
        };
        (color[3] >= LEAST_TO_SEE).then_some(Line {
            color,
            width,
            stroke: Stroke::Solid,
            is_outside: !self.is_inside,
        })
    }
}

/// How much is left of a color at this distance from the end of what is blurred, in standard deviations.
fn slope(distance: f64) -> f32 {
    // This is close to the integral of the normal distribution.
    (1.0 / (1.0 + (-1.702 * distance).exp())) as f32
}

fn shadows(style: &ComputedValues) -> impl DoubleEndedIterator<Item = Shadow> {
    let shadows = style.get_effects().box_shadow.0.iter();
    shadows.map(|shadow| Shadow::of(shadow, style))
}

/// The lines that shadows make at the top, right, bottom and left.
pub(super) fn sides_of_shadows(style: &ComputedValues) -> [Option<Line>; 4] {
    let mut sides = [None; 4];
    if style.get_effects().box_shadow.0.is_empty() {
        return sides;
    }
    // The first one is in front of the others.
    for shadow in shadows(style).rev() {
        for (side, below) in sides.iter_mut().enumerate() {
            if let Some(line) = shadow.line(side) {
                *below = Some(below.map_or(line, |below| over(line, below)));
            }
        }
    }
    sides
}

/// A line that looks like two of them, one in front of the other.
fn over(line: Line, below: Line) -> Line {
    // Most of a second ring around the first one can be seen.
    if below.width >= 2.0 * line.width {
        return below;
    }
    let [.., own] = line.color;
    let rest = below.color[3] * (1.0 - own);
    let alpha = own + rest;
    let mix = |part: usize| (line.color[part] * own + below.color[part] * rest) / alpha;
    Line {
        color: [mix(0), mix(1), mix(2), alpha],
        width: line.width.max(below.width),
        ..line
    }
}

impl Painter<'_> {
    /// Fills the cells around a box that its shadows cover all of, before the box itself is drawn.
    pub(super) fn shadows_around(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        area: Rect,
        clip: Rect,
    ) {
        self.thick_shadows(style, false, |painter, shadow| {
            let place = shadow.moved(area, 1.0);
            if background_color(style)[3] >= 1.0 || is_picture(node) {
                let radii = radii_of(style, area.size()).map(|radii| {
                    let more = shadow.reach.into_iter().fold(f64::MAX, f64::min).max(0.0);
                    radii.map(|radius| radius + kurbo::Size::new(more, more))
                });
                let cut = radii.and_then(|radii| Corners::at(cells(place), place.size(), radii));
                let groups = painter.groups.len();
                painter.start_cut(cut.map(Cut::Corners));
                painter.fill(place.intersect(clip), shadow.color);
                painter.end_groups(groups);
            } else {
                // Nothing of it can be seen through the box.
                painter.fill_between(place, area, clip, shadow.color);
            }
        });
    }

    /// The same for the cells at the edges in the box, after its background.
    pub(super) fn shadows_inside(&mut self, style: &ComputedValues, area: Rect, clip: Rect) {
        self.thick_shadows(style, true, |painter, shadow| {
            let hole = shadow.moved(area, -1.0);
            let groups = painter.groups.len();
            painter.start_cut(painter.corners(style, area, area));
            painter.fill_between(area, hole, clip, shadow.color);
            painter.end_groups(groups);
        });
    }

    fn thick_shadows(
        &mut self,
        style: &ComputedValues,
        is_inside: bool,
        mut fill: impl FnMut(&mut Self, &Shadow),
    ) {
        let has_any = !style.get_effects().box_shadow.0.is_empty();
        if !has_any || !self.ground.has_backdrops || self.turn.is_some() {
            return;
        }
        for shadow in shadows(style).rev() {
            if shadow.is_inside == is_inside && shadow.fills_cells() {
                fill(self, &shadow);
            }
        }
    }

    /// Fills what is in one box but not in another one.
    fn fill_between(&mut self, outer: Rect, inner: Rect, clip: Rect, color: [f32; 4]) {
        let inner = inner.intersect(outer);
        if inner.is_zero_area() {
            self.fill(outer.intersect(clip), color);
            return;
        }
        for part in [
            Rect {
                y1: inner.y0,
                ..outer
            },
            Rect {
                y0: inner.y1,
                ..outer
            },
            Rect {
                x1: inner.x0,
                y0: inner.y0,
                y1: inner.y1,
                ..outer
            },
            Rect {
                x0: inner.x1,
                y0: inner.y0,
                y1: inner.y1,
                ..outer
            },
        ] {
            self.fill(part.intersect(clip), color);
        }
    }
}

impl Shadow {
    /// A box whose sides are moved by the whole cells that the shadow fills, outwards or, for -1, inwards.
    fn moved(&self, area: Rect, way: f64) -> Rect {
        let (cols, rows) = cells(area);
        let by = |side: usize| self.cells(side) * CELL[side] * way;
        Rect::new(
            cols.start as f64 * CELL_W - by(3),
            rows.start as f64 * CELL_H - by(0),
            cols.end as f64 * CELL_W + by(1),
            rows.end as f64 * CELL_H + by(2),
        )
    }
}
