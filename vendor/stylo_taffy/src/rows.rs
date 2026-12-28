//! Added for Ocelot: rounds vertical spacing to whole rows of a terminal.
//!
//! A row is 16 px high. Pages are full of vertical spacing that is not a multiple of that, such as
//! the 1.6 px between the items of a list. A little of it is left over after every item, until it
//! adds up to an empty row in the middle of the list. With spacing in whole rows, equal items look
//! equal wherever they are.
//!
//! Only lengths are rounded. Percentages, `calc()` and keywords depend on other sizes, so these
//! pass through as they are.

use crate::convert::{self, stylo};
use style::properties::ComputedValues;
use taffy::prelude::TaffyAuto;
use taffy::{CompactLength, Dimension, LengthPercentage, LengthPercentageAuto};

/// The height of a row.
const ROW: f32 = 16.0;

/// Rounds the height of a box. Pages make their lines of text higher than a row, so where a height
/// is half a row too much, it is rounded down.
fn height(px: f32) -> f32 {
    (px / ROW - 0.5).ceil().max(0.0) * ROW
}

/// Rounds something that has to stay visible: half a row is enough for a whole one.
fn visible(px: f32) -> f32 {
    if px < ROW / 2.0 {
        0.0
    } else {
        height(px).max(ROW)
    }
}

/// Rounds spacing. Paragraphs stay apart, but nothing is pulled over something else.
fn spacing(px: f32) -> f32 {
    if px < 0.0 { -height(-px) } else { visible(px) }
}

/// Rounds the spacing around the items of a list. These are easy to tell apart without it.
fn dense_spacing(px: f32) -> f32 {
    height(px.abs()).copysign(px)
}

/// Rounds the spacing above and below something. If both together would grow by more than half a
/// row, the lower one gives up a row.
fn pair(top: f32, bottom: f32, round: fn(f32) -> f32) -> (f32, f32) {
    let (above, mut below) = (round(top), round(bottom));
    if above + below - top - bottom > ROW / 2.0 && below >= ROW {
        below -= ROW;
    }
    (above, below)
}

fn length(value: CompactLength) -> Option<f32> {
    (value.tag() == CompactLength::LENGTH_TAG).then(|| value.value())
}

pub(crate) fn margins(style: &ComputedValues) -> (LengthPercentageAuto, LengthPercentageAuto) {
    let margin = style.get_margin();
    // The items of a list may touch, but paragraphs may not.
    let round = if style.get_box().display.is_list_item() {
        dense_spacing
    } else {
        spacing
    };
    let top = convert::margin(&margin.margin_top);
    let bottom = convert::margin(&margin.margin_bottom);
    let (above, below) = both(top.into_raw(), bottom.into_raw(), round);
    (
        above.map_or(top, LengthPercentageAuto::length),
        below.map_or(bottom, LengthPercentageAuto::length),
    )
}

pub(crate) fn paddings(style: &ComputedValues) -> (LengthPercentage, LengthPercentage) {
    let padding = style.get_padding();
    let top = convert::length_percentage(&padding.padding_top.0);
    let bottom = convert::length_percentage(&padding.padding_bottom.0);
    let (mut above, mut below) = both(top.into_raw(), bottom.into_raw(), spacing);
    let position = style.get_position();
    // In a box of a fixed height that includes its padding, leave room for a line of text.
    if position.box_sizing == stylo::BoxSizing::BorderBox {
        let height = length(box_height(style).into_raw());
        let limit = length(max_size(&position.max_height).into_raw());
        let room = height.into_iter().chain(limit).fold(f32::MAX, f32::min) - ROW;
        above = above.map(|above| above.min(room.max(0.0)));
        below = below.map(|below| below.min((room - above.unwrap_or(0.0)).max(0.0)));
    }
    (
        above.map_or(top, LengthPercentage::length),
        below.map_or(bottom, LengthPercentage::length),
    )
}

fn both(
    top: CompactLength,
    bottom: CompactLength,
    round: fn(f32) -> f32,
) -> (Option<f32>, Option<f32>) {
    match (length(top), length(bottom)) {
        (Some(top), Some(bottom)) => {
            let (above, below) = pair(top, bottom, round);
            (Some(above), Some(below))
        }
        (top, bottom) => (top.map(round), bottom.map(round)),
    }
}

/// The height of a border.
pub fn border_height(px: f32) -> f32 {
    spacing(px)
}

pub(crate) fn borders(style: &ComputedValues) -> (LengthPercentage, LengthPercentage) {
    let border = style.get_border();
    let side = |width, style| {
        let width = convert::border(width, style);
        length(width.into_raw()).map_or(width, |px| LengthPercentage::length(border_height(px)))
    };
    (
        side(&border.border_top_width, border.border_top_style),
        side(&border.border_bottom_width, border.border_bottom_style),
    )
}

pub(crate) fn gap(value: &stylo::Gap) -> LengthPercentage {
    let gap = convert::gap(value);
    length(gap.into_raw()).map_or(gap, |px| LengthPercentage::length(spacing(px)))
}

pub(crate) fn dimension(value: &stylo::Size) -> Dimension {
    let size = convert::exact_dimension(value);
    length(size.into_raw()).map_or(size, |px| Dimension::length(height(px)))
}

/// Whether something is the cell of a table with a length as its height. That length is only a
/// minimum, or else text that needs more would cover the next row.
fn is_cell_with_height(style: &ComputedValues) -> bool {
    let height = convert::exact_dimension(&style.get_position().height);
    style.get_box().display.inside() == stylo::DisplayInside::TableCell
        && length(height.into_raw()).is_some()
}

/// The height of a box. If it is as wide as it is high, there is most likely a picture in it.
pub(crate) fn box_height(style: &ComputedValues) -> Dimension {
    if is_cell_with_height(style) {
        return Dimension::AUTO;
    }
    let position = style.get_position();
    let width = length(convert::exact_dimension(&position.width).into_raw());
    if width.is_some() && width == length(convert::exact_dimension(&position.height).into_raw()) {
        picture_height(style)
    } else {
        dimension(&position.height)
    }
}

/// The height of a picture. Half a row becomes a whole one, because pictures of a single row are
/// too small to be drawn.
pub(crate) fn picture_height(style: &ComputedValues) -> Dimension {
    let size = convert::exact_dimension(&style.get_position().height);
    match length(size.into_raw()) {
        Some(px) if px >= ROW / 2.0 => Dimension::length((px / ROW + 0.5).floor() * ROW),
        _ => size,
    }
}

pub(crate) fn min_height(style: &ComputedValues) -> LengthPercentageAuto {
    let position = style.get_position();
    let least = if is_cell_with_height(style) {
        &position.height
    } else {
        &position.min_height
    };
    let size = convert::min_size(least);
    length(size.into_raw()).map_or(size, |px| LengthPercentageAuto::length(height(px)))
}

pub(crate) fn max_size(value: &stylo::MaxSize) -> LengthPercentageAuto {
    let size = convert::max_size(value);
    match length(size.into_raw()) {
        Some(px) if px >= ROW / 2.0 => LengthPercentageAuto::length(visible(px)),
        _ => size,
    }
}
