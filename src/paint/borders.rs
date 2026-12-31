//! Draws the borders that consist of a picture or a color gradient.
//!
//! Such a picture is cut into nine parts. Four of them stay in the corners, and the others are stretched or
//! repeated between them. Pages also use this for a color that goes from one side of the window to the other,
//! behind something that is less wide.

use std::rc::Rc;

use blitz_dom::node::ImageData;
use blitz_dom::{CopyStyleGetters, Node};
use kurbo::{Rect, Size};
use style::properties::ComputedValues;
use style::values::computed::{Image, NumberOrPercentage};
use style::values::generics::border::BorderImageSideWidth;
use style::values::generics::length::LengthOrNumber;
use style::values::generics::rect::Rect as Sides;
use style::values::specified::border::BorderImageRepeatKeyword::{self, Stretch};

use super::backdrops::{Cover, MOST_SHADES, THIN, arrived, chosen, natural_of};
use super::{Painter, cells, place_of};
use crate::colors::Behind;
use crate::gradient::Shades;
use crate::layer::{Layer, Natural, Paint, TINY, add, pixels};
use crate::picture::{
    BLOCK_COLS, BLOCK_ROWS, BLOCKS, LEAST_ALPHA, Picture, mean_color, over, two_colors_for,
};

/// One of the nine parts, in its place on the page.
struct Part<'a> {
    layer: Layer<'a>,
    place: Rect,
}

impl<'a> Painter<'a> {
    /// Draws the border image of an element whose box is drawn in an area.
    pub(super) fn border_image(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        area: Rect,
        clip: Rect,
    ) {
        let border = style.get_border();
        let is_nothing = matches!(border.border_image_source, Image::None);
        if is_nothing || !self.ground.has_backdrops {
            return;
        }
        let Some(node) = self.doc.get_node(node.id) else {
            return;
        };
        let widths = node.unrounded_layout().border;
        let widths = [widths.top, widths.right, widths.bottom, widths.left].map(f64::from);
        let outsets = each(&border.border_image_outset);
        let outsets: [f64; 4] = std::array::from_fn(|side| match outsets[side] {
            LengthOrNumber::Number(times) => f64::from(times.0) * widths[side],
            LengthOrNumber::Length(length) => length.0.px().into(),
        });
        let [top, right, bottom, left] = outsets;
        let area = Rect::new(
            area.x0 - left,
            area.y0 - top,
            area.x1 + right,
            area.y1 + bottom,
        );
        if area.is_zero_area() {
            return;
        }
        let Some((middle, frame)) = self.parts_of_border(node, style, widths, area) else {
            return;
        };

        let (cols, rows) = cells(area);
        let cell = Size::new(
            area.width() / (cols.end - cols.start).max(1) as f64,
            area.height() / (rows.end - rows.start).max(1) as f64,
        );
        let first = (cols.start, rows.start);
        let Some(seen) = self.visible_cells(cols, rows, clip) else {
            return;
        };
        // Boxes rarely fill their cells exactly.
        let place = |col: usize, row: usize| {
            let x = area.x0 + (col as i64 - first.0) as f64 * cell.width;
            let y = area.y0 + (row as i64 - first.1) as f64 * cell.height;
            Rect::from_origin_size((x, y), cell)
        };
        let is_in_frame = |cell: Rect| {
            let is_in = |part: &Part| part.place.overlaps(cell.inset(-TINY));
            frame.iter().any(is_in)
        };
        if let Some(middle) = &middle {
            let Rect { x0, y0, x1, y1 } = middle.place;
            // The cells that are only partly in it also belong to the frame.
            let whole = |from: f64, to: f64, first: i64| {
                first + (from - TINY).ceil() as i64..first + (to + TINY).floor() as i64
            };
            let (cols, rows) = match frame.is_empty() {
                true => cells(middle.place),
                false => (
                    whole(
                        (x0 - area.x0) / cell.width,
                        (x1 - area.x0) / cell.width,
                        first.0,
                    ),
                    whole(
                        (y0 - area.y0) / cell.height,
                        (y1 - area.y0) / cell.height,
                        first.1,
                    ),
                ),
            };
            if let Some(inside) = self.visible_cells(cols, rows, clip) {
                self.shade(&middle.layer, place_of(&inside), Cover::All);
            }
        }
        if frame.is_empty() {
            return;
        }
        for row in seen.rows {
            for col in seen.cols.clone() {
                let cell = place(col, row);
                if !is_in_frame(cell) {
                    continue;
                }
                if self.shades >= MOST_SHADES {
                    return;
                }
                self.shades += 1;
                let parts = frame.iter().chain(&middle);
                let blocks = self.filter.blocks(blocks_in(cell, parts));
                self.edge((col as i64, row as i64), &blocks);
            }
        }
    }

    /// Draws a cell of a frame. What is behind that stays the background, for the texts that can follow.
    fn edge(&mut self, (col, row): (i64, i64), blocks: &[[f32; 4]; BLOCKS]) {
        let mean = mean_color(blocks);
        if mean[3] < LEAST_ALPHA {
            return;
        }
        let under = self.grid.blocks(col, row);
        if under.is_none() && mean[3] <= 0.5 {
            return self.grid.color(col..col + 1, row..row + 1, mean);
        }
        let own = self.grid.background(col, row);
        let is_plain = under.is_none_or(|under| under.iter().all(|it| *it == own.map(f32::from)));
        let under = under.unwrap_or([own.map(f32::from); BLOCKS]);
        let left = blocks.map(|[.., alpha]| 1.0 - alpha);
        let own = is_plain.then_some(own);
        let (letter, fg, bg) = two_colors_for(&over(blocks, &under), &left, own);
        self.grid
            .put_picture((col, row), letter, [fg, bg], Behind::Shades, false, None);
    }

    /// The middle of a border image, if it is to be shown, and what is around it. Nothing if there is nothing
    /// to see, or not yet.
    fn parts_of_border(
        &mut self,
        node: &'a Node,
        style: &ComputedValues,
        widths: [f64; 4],
        area: Rect,
    ) -> Option<(Option<Part<'a>>, Vec<Part<'a>>)> {
        let border = style.get_border();
        let (image, density) = chosen(&border.border_image_source);
        let room = area.size();
        let (paint, natural) = match image {
            Image::Gradient(gradient) => {
                let shades = Shades::new(gradient, room, &style.clone_color())?;
                (Paint::Shades(Rc::new(shades)), Natural::default())
            }
            _ => match arrived(&node.element_data()?.border_images, 0)? {
                ImageData::Raster(image) => {
                    let size = Size::new(image.width.into(), image.height.into()) / density;
                    let picture = Picture::from_raster(image);
                    (Paint::Picture(Rc::new(picture)), Natural::of(size))
                }
                ImageData::Svg(svg) => {
                    let natural = natural_of(svg, density);
                    let picture = self.drawn.get(svg, natural.size_in(room))?;
                    (Paint::Picture(picture), natural)
                }
                ImageData::None => return None,
            },
        };
        let whole = natural.size_in(room);
        // Top and bottom depend on the height, and the others on the width.
        let along = |size: Size, side: usize| {
            if side % 2 == 0 {
                size.height
            } else {
                size.width
            }
        };

        let slice = &border.border_image_slice;
        let offsets = each(&slice.offsets);
        let slices: [f64; 4] = std::array::from_fn(|side| {
            let whole = along(whole, side);
            let offset = match offsets[side].0 {
                NumberOrPercentage::Number(number) => number.into(),
                // A picture has whole pixels, and `33%` would leave a bit of one to the wrong part.
                NumberOrPercentage::Percentage(part) if matches!(paint, Paint::Picture(_)) => {
                    (f64::from(part.0) * whole).round()
                }
                NumberOrPercentage::Percentage(part) => f64::from(part.0) * whole,
            };
            offset.min(whole)
        });
        let wanted = each(&border.border_image_width);
        let mut sides: [f64; 4] = std::array::from_fn(|side| match wanted[side] {
            BorderImageSideWidth::Number(times) => f64::from(times.0) * widths[side],
            BorderImageSideWidth::LengthPercentage(length) => pixels(&length.0, along(room, side)),
            BorderImageSideWidth::Auto => {
                let natural = [natural.height, natural.width][side % 2];
                natural.map_or(widths[side], |_| slices[side])
            }
        });
        let [top, right, bottom, left] = sides;
        let scale = (room.width / (left + right)).min(room.height / (top + bottom));
        if scale < 1.0 {
            sides = sides.map(|side| side * scale);
        }

        let cuts = |sides: [f64; 4], place: Rect| {
            let [top, right, bottom, left] = sides;
            (
                [place.x0, place.x0 + left, place.x1 - right, place.x1],
                [place.y0, place.y0 + top, place.y1 - bottom, place.y1],
            )
        };
        let (from, to) = (cuts(slices, whole.to_rect()), cuts(sides, area));
        let part_at = |(xs, ys): &([f64; 4], [f64; 4]), across: usize, down: usize| {
            Rect::new(xs[across], ys[down], xs[across + 1], ys[down + 1])
        };
        // How much larger the parts beside the middle one get, which gives it its size too.
        let scale = |sides_to_ask: [usize; 2]| {
            let mut scales = sides_to_ask
                .map(|side| sides[side] / slices[side])
                .into_iter();
            let is_right = |scale: &f64| scale.is_finite() && *scale > 0.0;
            scales.find(is_right).unwrap_or(1.0)
        };
        let repeat = border.border_image_repeat;
        let part = |across: usize, down: usize| {
            let (source, place) = (part_at(&from, across, down), part_at(&to, across, down));
            let is_empty = |it: Rect| it.x1 - it.x0 < TINY || it.y1 - it.y0 < TINY;
            if is_empty(source) || is_empty(place) {
                return None;
            }
            let (wider, higher) = match (across, down) {
                (1, 0) => (sides[0] / slices[0], 1.0),
                (1, 2) => (sides[2] / slices[2], 1.0),
                (0, 1) => (1.0, sides[3] / slices[3]),
                (2, 1) => (1.0, sides[1] / slices[1]),
                _ => (scale([0, 2]), scale([3, 1])),
            };
            let of_side = |index: usize, repeat: BorderImageRepeatKeyword| match index {
                1 => repeat,
                _ => Stretch,
            };
            let tile = Size::new(source.width() * wider, source.height() * higher);
            let repeat = (of_side(across, repeat.0), of_side(down, repeat.1));
            let layer = Layer::of_border(paint.clone(), (whole, source), place, tile, repeat)?;
            Some(Part { layer, place })
        };

        let middle = slice.fill.then(|| part(1, 1)).flatten();
        // A thin one would be missing on some sides, because cells are higher than wide. The layout leaves no
        // room for one that is less than half a row high.
        let styles = [
            (&border.border_top_width, border.border_top_style),
            (&border.border_right_width, border.border_right_style),
            (&border.border_bottom_width, border.border_bottom_style),
            (&border.border_left_width, border.border_left_style),
        ];
        let is_thin = |side: usize| {
            let (width, style) = styles[side];
            let is_left_out = sides[side] == 0.0
                && widths[side] == 0.0
                && width.0.to_f32_px() > 0.0
                && !style.none_or_hidden()
                && !matches!(wanted[side], BorderImageSideWidth::LengthPercentage(_))
                && !matches!(wanted[side], BorderImageSideWidth::Number(times) if times.0 == 0.0);
            let thin = [THIN.height, THIN.width][side % 2];
            slices[side] > 0.0 && (is_left_out || (sides[side] > 0.0 && sides[side] < thin))
        };
        let mut frame = Vec::new();
        if !(0..4).any(is_thin) {
            let places = (0..3).flat_map(|down| (0..3).map(move |across| (across, down)));
            let around = places.filter(|place| *place != (1, 1));
            frame.extend(around.filter_map(|(across, down)| part(across, down)));
        }
        (middle.is_some() || !frame.is_empty()).then_some((middle, frame))
    }
}

/// The colors of the blocks of a cell, already multiplied by their alpha, which is the last value.
fn blocks_in<'p, 'a: 'p>(
    cell: Rect,
    parts: impl Iterator<Item = &'p Part<'a>> + Clone,
) -> [[f32; 4]; BLOCKS] {
    let size = Size::new(
        cell.width() / BLOCK_COLS as f64,
        cell.height() / BLOCK_ROWS as f64,
    );
    std::array::from_fn(|index| {
        let corner = (
            cell.x0 + (index % BLOCK_COLS) as f64 * size.width,
            cell.y0 + (index / BLOCK_COLS) as f64 * size.height,
        );
        let block = Rect::from_origin_size(corner, size);
        let mut sum = [0.0; 4];
        for part in parts.clone() {
            let seen = block.intersect(part.place);
            if !seen.is_zero_area() {
                let [r, g, b, alpha] = part.layer.mean(seen).map(f64::from);
                let color = [r, g, b].map(|value| value * alpha * 255.0);
                let color = [color[0], color[1], color[2], alpha];
                add(&mut sum, color, seen.area() / block.area());
            }
        }
        sum.map(|value| value as f32)
    })
}

/// The values for the top, right, bottom and left side.
fn each<T>(sides: &Sides<T>) -> [&T; 4] {
    [&sides.0, &sides.1, &sides.2, &sides.3]
}
