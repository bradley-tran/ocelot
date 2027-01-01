//! Finds the places of boxes that pages turn, and the shapes in which they and the cut out ones are drawn.
//!
//! Letters cannot be turned. So whatever has something to read in it stays upright, in the middle of the place
//! where the page has it, and as large as it is. Only decoration is turned, such as the slices of a chart, or made
//! smaller, such as the bar that shows how far something is.

use std::ops::Range;

use blitz_dom::{BaseDocument, Node};
use kurbo::{Affine, BezPath, Point, Rect, Shape as _, Size, Vec2};
use style::properties::ComputedValues;
use style::values::computed::{Image, Length};

use super::{Painter, cells, has_mask, is_smudge, tag};
use crate::cell_font::{CELL_H, CELL_W};
use crate::corners::{Corners, radii_of};
use crate::dom::{is_frame, is_picture};
use crate::forms::Control;
use crate::media::is_media;
use crate::shapes::{Cut, Rest, Shape, rounded};

/// How much a value of a transform can be away from another one that looks the same.
const TINY: f64 = 0.01;

/// Where an element is that the page has not moved, if the box that contains it starts at `origin`.
pub(super) fn flat_box(node: &Node, origin: Point) -> Rect {
    // The final layout has whole pixels, but only for boxes. Text would sometimes end up in another
    // row than its background, which then covers what is there.
    let layout = node.unrounded_layout();
    let origin = origin + Vec2::new(layout.location.x.into(), layout.location.y.into());
    let size = Size::new(layout.size.width.into(), layout.size.height.into());
    Rect::from_origin_size(origin, size)
}

fn own_transform(node: &Node) -> Option<Affine> {
    node.transform().as_deref().copied()
}

/// How far a page moves an element that stays upright and as large as it is.
pub(super) fn shift(node: &Node) -> Vec2 {
    let Some(transform) = own_transform(node) else {
        return Vec2::ZERO;
    };
    let size = node.unrounded_layout().size;
    let place = if turns(&transform) {
        Point::new(f64::from(size.width) / 2.0, f64::from(size.height) / 2.0)
    } else {
        // Something that grows does it from here.
        let style = node.primary_styles();
        style.map_or(Point::ZERO, |style| {
            let origin = &style.get_box().transform_origin;
            let at = |along: &style::values::computed::LengthPercentage, length: f32| {
                along.resolve(Length::new(length)).px().into()
            };
            Point::new(
                at(&origin.horizontal, size.width),
                at(&origin.vertical, size.height),
            )
        })
    };
    transform * place - place
}

/// Where to show an element that stays upright. One that is turned can be wider than its place, and is not to
/// leave the window then.
pub(super) fn upright_box(doc: &BaseDocument, node: &Node, origin: Point) -> Rect {
    let flat = flat_box(node, origin);
    let place = flat + shift(node);
    let Some(own) = own_transform(node).filter(is_slanted) else {
        return place;
    };
    let turned = (own * Affine::translate(-flat.origin().to_vec2())).transform_rect_bbox(flat)
        + flat.origin().to_vec2();
    let width = f64::from(doc.viewport().window_size.0);
    let is_inside = turned.x0 > -CELL_W && turned.x1 < width + CELL_W;
    if !is_inside {
        return place;
    }
    let across = (width - place.x1).min(0.0).max(-place.x0);
    place + Vec2::new(across, 0.0)
}

fn only_moves(transform: &Affine) -> bool {
    let [across, along, over, down, ..] = transform.as_coeffs();
    [across, along, over, down] == [1.0, 0.0, 0.0, 1.0]
}

/// Whether something looks different after this, apart from its place and size.
fn turns(transform: &Affine) -> bool {
    let [across, _, _, down, ..] = transform.as_coeffs();
    is_slanted(transform) || across < 0.0 || down < 0.0
}

fn is_slanted(transform: &Affine) -> bool {
    let [_, along, down, ..] = transform.as_coeffs();
    along.abs() > TINY || down.abs() > TINY
}

/// The rows of pixels that an element and what is in it take once it is turned, if those are not the same. `rows` are
/// those that it would take otherwise.
pub(super) fn turned_rows(node: &Node, origin: Point, rows: Range<f64>) -> Option<Range<f64>> {
    let own = own_transform(node).filter(|own| !only_moves(own))?;
    let flat = flat_box(node, origin);
    let reach = (rows.end - rows.start).max(flat.width()).max(flat.height());
    let [across, along, over, down, ..] = own.as_coeffs();
    let scale = [across, along, over, down]
        .map(f64::abs)
        .iter()
        .sum::<f64>();
    let middle = (own * (flat.center() - flat.origin()).to_point() + flat.origin().to_vec2()).y;
    Some(middle - reach * scale..middle + reach * scale)
}

/// Whether the page shows an element with slanted sides, or on its side.
pub(super) fn is_tilted(node: &Node) -> bool {
    own_transform(node).as_ref().is_some_and(is_slanted)
}

/// Whether a page shows an element in another way than upright and as large as it is.
pub fn is_turned(node: &Node) -> bool {
    own_transform(node)
        .as_ref()
        .is_some_and(|own| !only_moves(own))
}

/// Whether the sides of a box are still level and upright after this.
fn is_square(transform: &Affine) -> bool {
    let [across, along, over, down, ..] = transform.as_coeffs();
    !is_slanted(transform)
        || (across.abs() <= TINY && along.abs() > TINY) && (down.abs() <= TINY && over.abs() > TINY)
}

/// Whether something can be read in the lines of an element.
fn has_letters(node: &Node) -> bool {
    /// Stands for a box in a line.
    const BOX: char = '\u{fffc}';
    let text = node.element_data();
    let text = text.and_then(|element| element.inline_layout_data.as_ref());
    text.is_some_and(|text| {
        let mut letters = text.text.chars();
        letters.any(|letter| !letter.is_whitespace() && letter != BOX)
    })
}

/// Whether an element has nothing in it but colors.
fn is_plain(doc: &BaseDocument, node: &Node) -> bool {
    let Some(style) = node.primary_styles() else {
        return node
            .text_data()
            .is_none_or(|text| text.content.trim().is_empty());
    };
    let background = &style.get_background().background_image.0;
    let has_picture =
        |image: &Image| !matches!(image, Image::None) && !matches!(image, Image::Gradient(_));
    let is_thing = is_picture(node)
        || is_frame(node)
        || is_media(node)
        || matches!(tag(node), "canvas" | "svg" | "a")
        || Control::of(node).is_some();
    if is_thing
        || has_mask(&style)
        || background.iter().any(has_picture)
        || !matches!(style.get_border().border_image_source, Image::None)
        || has_letters(node)
    {
        return false;
    }
    let children = node.layout_children.borrow();
    let mut children = children.iter().flatten();
    children.all(|id| doc.get_node(*id).is_none_or(|child| is_plain(doc, child)))
}

impl Painter<'_> {
    /// What leads from where an element would be to where the page shows it, if that is not an upright box.
    pub(super) fn turn_of(&self, node: &Node, flat: Rect) -> Option<Affine> {
        let own = own_transform(node);
        let start = flat.origin().to_vec2();
        let place =
            |transform: Affine| Affine::translate(start) * transform * Affine::translate(-start);
        match self.turn {
            Some(outer) => Some(own.map_or(outer, |own| outer * place(own))),
            None => {
                let own = own.filter(|own| !only_moves(own) && is_plain(self.doc, node))?;
                Some(place(own))
            }
        }
    }

    /// Whether what is being drawn has slanted sides.
    pub(super) fn is_slanted(&self) -> bool {
        self.turn.is_some_and(|turn| !is_square(&turn))
    }

    /// The shape of a box that is turned. It is in `area` if that has upright sides.
    pub(super) fn turned_box(
        &self,
        style: &ComputedValues,
        flat: Rect,
        area: Rect,
        clip: Rect,
    ) -> Option<Cut> {
        let path = self.turn? * rounded(flat, radii_of(style, flat.size()));
        Shape::new(&path, false, self.to_cells(area), &self.room(clip)).map(Cut::Shape)
    }

    /// Draws the sides of a border as they are where they meet, in the direction of the corners. That is how pages
    /// make triangles. `widths` are those of the sides, from the top one clockwise.
    pub(super) fn slanted_border(
        &mut self,
        flat: Rect,
        widths: [f64; 4],
        colors: [Option<[f32; 4]>; 4],
        clip: Rect,
    ) {
        let [top, right, bottom, left] = widths;
        let outer = [
            (flat.x0, flat.y0),
            (flat.x1, flat.y0),
            (flat.x1, flat.y1),
            (flat.x0, flat.y1),
        ];
        let inner = [
            (flat.x0 + left, flat.y0 + top),
            (flat.x1 - right, flat.y0 + top),
            (flat.x1 - right, flat.y1 - bottom),
            (flat.x0 + left, flat.y1 - bottom),
        ];
        let turn = self.turn.unwrap_or_default();
        let to_cells = self.to_cells(turn.transform_rect_bbox(flat));
        for (side, color) in colors.into_iter().enumerate() {
            let Some(color) = color else {
                continue;
            };
            let next = (side + 1) % 4;
            let mut path = BezPath::new();
            path.move_to(outer[side]);
            for corner in [outer[next], inner[next], inner[side]] {
                path.line_to(corner);
            }
            let Some(shape) = Shape::new(&(turn * path), false, to_cells, &self.room(clip)) else {
                continue;
            };
            let area = shape.area();
            let (cols, rows) = cells(area);
            if !is_smudge(&cols, &rows) {
                let groups = self.groups.len();
                self.start_cut(Some(Cut::Shape(shape)));
                self.fill(area.intersect(clip), color);
                self.end_groups(groups);
            }
        }
    }

    /// The columns and rows of the page in which something can be seen.
    fn room(&self, clip: Rect) -> (Range<i64>, Range<i64>) {
        let (cols, rows) = cells(clip);
        (
            cols.start.max(0)..cols.end.min(self.grid.cols as i64),
            rows.start.max(0)..rows.end.min(self.grid.height() as i64),
        )
    }

    /// The part of the page that a turned box has colors in. Its slanted sides can go through any cell.
    pub(super) fn turned_area(&self, place: Rect) -> Rect {
        if !self.is_slanted() {
            return place;
        }
        Rect::new(
            (place.x0 / CELL_W).floor() * CELL_W,
            (place.y0 / CELL_H).floor() * CELL_H,
            (place.x1 / CELL_W).ceil() * CELL_W,
            (place.y1 / CELL_H).ceil() * CELL_H,
        )
    }

    /// Leads from the page to the cells of a box. Those are often a bit larger or smaller than the box.
    fn to_cells(&self, place: Rect) -> Affine {
        let (cols, rows) = cells(place);
        if self.is_slanted() || cols.is_empty() || rows.is_empty() {
            return Affine::scale_non_uniform(1.0 / CELL_W, 1.0 / CELL_H);
        }
        let across = (cols.end - cols.start) as f64 / place.width();
        let down = (rows.end - rows.start) as f64 / place.height();
        Affine::translate((cols.start as f64, rows.start as f64))
            * Affine::scale_non_uniform(across, down)
            * Affine::translate(-place.origin().to_vec2())
    }

    /// Whether nothing is to be drawn of a turned box. It is only decoration, so nobody misses it without colors.
    pub(super) fn is_lost(&self) -> bool {
        self.turn.is_some() && !self.ground.has_backdrops
    }

    /// The area in which something can be seen of an element that has a shape cut out, and what it loses in
    /// there. `flat` is where the element is without `turn`, and `place` where it is shown.
    pub(super) fn cut_out(
        &self,
        style: &ComputedValues,
        flat: Rect,
        place: Rect,
        clip: Rect,
    ) -> Option<(Rect, Option<Cut>)> {
        let rest = Rest::of(style, flat.size())?;
        let start = flat.origin().to_vec2();
        match rest {
            Rest::Box(area, radii) if self.turn.is_none() => {
                let area = area + start;
                let corners = radii.and_then(|radii| Corners::at(cells(area), area.size(), radii));
                Some((
                    area,
                    corners
                        .map(Cut::Corners)
                        .filter(|_| self.ground.has_backdrops),
                ))
            }
            rest => {
                let (path, is_even_odd) = rest.into_path();
                let path = self.turn.unwrap_or_default() * Affine::translate(start) * path;
                let bounds = path.bounding_box();
                if !self.ground.has_backdrops {
                    return Some((bounds, None));
                }
                let shape = Shape::new(&path, is_even_odd, self.to_cells(place), &self.room(clip));
                let area = shape.as_ref().map_or(bounds, Shape::area);
                Some((area, shape.map(Cut::Shape)))
            }
        }
    }
}

/// The part of the page in which an element can be seen that has a shape cut out.
pub(super) fn clip_shape(style: &ComputedValues, place: Rect, clip: Rect) -> Rect {
    let rest = Rest::of(style, place.size());
    rest.map_or(clip, |rest| {
        clip.intersect(rest.bounds() + place.origin().to_vec2())
    })
}
