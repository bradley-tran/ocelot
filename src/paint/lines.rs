//! Finds the lines that boxes have around them: ordinary borders, and boxes that are only a line themselves.

use blitz_dom::{CopyStyleGetters, Node};
use kurbo::{Rect, Size};
use style::computed_values::border_collapse::T as BorderCollapse;
use style::properties::ComputedValues;
use style::values::computed::{BorderSideWidth, Image, Size as Length};
use style::values::specified::border::BorderStyle;
use style::values::specified::box_::DisplayInside;
use taffy::Layout;

use super::shadows::sides_of_shadows;
use super::turned::is_tilted;
use super::{Painter, background_color, cell_col, cell_row, cells, srgb};
use crate::cell_font::{CELL_H, CELL_W};
use crate::corners::radii_of;
use crate::dom::tag;
use crate::forms::Control;
use crate::grid::{Frame, Line, Stroke};

/// A box that is not higher or wider than this is a line.
const MOST_WIDTH: (f64, f64) = (CELL_W / 2.0, CELL_H / 2.0);
/// Wider borders that are see-through on one side give the others a slanted end, which is how pages draw arrows.
const LEAST_SLANT: f64 = 3.0;
/// Less wide boxes are too small to be a frame around something. They are check boxes and arrows.
const LEAST_COLS: i64 = 4;

/// Lines have no place for corners that are rounder than this, in pixels.
const LARGEST_CORNER: f64 = 2.0 * CELL_H;

const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

impl Painter<'_> {
    /// Draws the borders of an element, or notes them for later if they are thin. The element is at `flat`
    /// if it is not turned, and is drawn in `area`.
    pub(super) fn borders(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        layout: &Layout,
        (flat, area): (Rect, Rect),
        clip: Rect,
    ) {
        if !self.can_have_lines() || !matches!(style.get_border().border_image_source, Image::None)
        {
            return;
        }
        // Fields have a shade instead, and the others are drawn as a text.
        let is_drawn_as_text = matches!(
            Control::of(node),
            Some(
                Control::Text { .. }
                    | Control::Check
                    | Control::Radio
                    | Control::Select
                    | Control::File
            )
        );
        if is_drawn_as_text {
            return;
        }
        let mut sides = sides_of(style);
        let mut area = area;
        let is_cell = style.clone_display().inside() == DisplayInside::TableCell;
        if is_cell && style.clone_border_collapse() == BorderCollapse::Collapse {
            self.add_sides_of_row(node, &mut sides);
            // The layout has these between the cells. Both of them have to find the same place for it.
            let half = |side: Option<Line>| side.map_or(0.0, |line| line.width / 2.0);
            area.x0 -= half(sides[LEFT]);
            area.x1 += half(sides[RIGHT]);
        }
        let shadows = sides_of_shadows(style);
        let has_none = sides.iter().chain(&shadows).all(Option::is_none);
        if (self.turn.is_none() && is_tilted(node)) || has_none {
            return;
        }
        let is_slanted = |line: Line| line.width >= LEAST_SLANT && line.color[3] == 0.0;
        let is_arrow = sides.into_iter().flatten().any(is_slanted);
        let (cols, rows) = cells(area);
        if is_arrow || self.turn.is_some() {
            // These are rings with a gap, which show that something is loading.
            if radii_of(style, flat.size()).is_some() {
                return;
            }
            // The layout has whole rows for them.
            let widths = [TOP, RIGHT, BOTTOM, LEFT].map(|side| match side {
                TOP => layout.border.top.into(),
                BOTTOM => layout.border.bottom.into(),
                _ => sides[side].map_or(0.0, |line| line.width),
            });
            let colors = sides.map(|line| line.map(|line| line.color));
            self.slanted_border(flat, widths, colors, clip);
            return;
        }
        let is_frame = |sides: &[Option<Line>; 4]| sides.iter().flatten().count() > 1;
        let is_small = cols.end - cols.start < LEAST_COLS;
        if is_small && (is_frame(&sides) || is_frame(&shadows)) {
            return;
        }
        for (side, shadow) in sides.iter_mut().zip(shadows) {
            *side = side.filter(|line| line.color[3] > 0.0).or(shadow);
        }
        let is_thick = |side: usize, line: &Line| {
            let thick = if side % 2 == 0 { CELL_H } else { CELL_W };
            line.width >= thick
        };
        let thick: Vec<_> = (sides.iter_mut().enumerate())
            .filter_map(|(side, line)| Some((side, line.take_if(|line| is_thick(side, line))?)))
            .collect();
        if !thick.is_empty() {
            let groups = self.groups.len();
            self.start_cut(self.corners(style, area, area));
            for (side, line) in thick {
                self.thick_border(side, line, layout, area, clip);
            }
            self.end_groups(groups);
        }
        if self.is_like_circle(style, area) {
            return;
        }
        let radius = style
            .get_border()
            .border_top_left_radius
            .0
            .width
            .0
            .to_length();
        let frame = Frame {
            is_round: radius.is_none_or(|radius| radius.px() >= 2.0),
            middle: (rows.is_empty()).then(|| middle_of(area.y0)).flatten(),
            is_in_text: false,
            cols,
            rows,
            sides,
        };
        self.add_frame(frame, clip);
    }

    /// Whether the corners of a box are so round that a frame with corners would look wrong.
    fn is_like_circle(&self, style: &ComputedValues, area: Rect) -> bool {
        let radii = radii_of(style, area.size()).unwrap_or_default();
        let is_large = |radius: &Size| radius.width.min(radius.height) >= LARGEST_CORNER;
        radii.iter().any(is_large)
    }

    /// Whether lines can be shown. The dump as plain text has none, and masks cut out too much of them.
    pub(super) fn can_have_lines(&self) -> bool {
        self.ground.has_backdrops && self.groups.iter().all(|group| group.mask.is_none())
    }

    /// The borders of rows and of the parts of a table only count if the cells have none themselves.
    fn add_sides_of_row(&self, cell: &Node, sides: &mut [Option<Line>; 4]) {
        let around = |node: &Node| {
            self.doc
                .shown_parent(node)
                .and_then(|id| self.doc.get_node(id))
        };
        let Some(row) = around(cell).filter(|row| tag(row) == "tr") else {
            return;
        };
        let part = around(row).filter(|part| matches!(tag(part), "thead" | "tbody" | "tfoot"));
        let is_at_end = |part: &&Node, is_first: bool| {
            let mut rows = part.children.iter().filter_map(|id| self.doc.get_node(*id));
            let is_row = |node: &&Node| node.is_element();
            let end = match is_first {
                true => rows.find(is_row),
                false => rows.rfind(is_row),
            };
            end.is_some_and(|end| end.id == row.id)
        };
        for (side, is_first) in [(TOP, true), (BOTTOM, false)] {
            let part = part.filter(|part| is_at_end(part, is_first));
            let mut around = [Some(row), part].into_iter().flatten();
            let of = |node: &Node| sides_of(&*node.primary_styles()?)[side];
            sides[side] = sides[side].or_else(|| around.find_map(of));
        }
    }

    /// Fills the cells of a border that is wide enough for that.
    fn thick_border(&mut self, side: usize, line: Line, layout: &Layout, area: Rect, clip: Rect) {
        let mut place = area;
        // The layout has whole rows for them.
        match side {
            TOP => place.y1 = area.y0 + f64::from(layout.border.top),
            BOTTOM => place.y0 = area.y1 - f64::from(layout.border.bottom),
            LEFT => place.x1 = area.x0 + (line.width / CELL_W).round() * CELL_W,
            _ => place.x0 = area.x1 - (line.width / CELL_W).round() * CELL_W,
        }
        self.fill(place.intersect(clip), line.color);
    }

    /// Notes a box that is only a line, such as `height: 1px` with a background. Says whether it is one.
    pub(super) fn thin_box(&mut self, style: &ComputedValues, place: Rect, clip: Rect) -> bool {
        let color = background_color(style);
        if color[3] == 0.0 || !self.can_have_lines() {
            return false;
        }
        let size = place.size();
        let position = style.get_position();
        // The layout rounds small heights down to nothing.
        let height = match size.height {
            0.0 => {
                let least = [&position.height, &position.min_height].map(length);
                least.into_iter().flatten().fold(0.0, f64::max)
            }
            height => height,
        };
        let is_across = height > 0.0 && height < MOST_WIDTH.1;
        let is_down = size.width > 0.0 && size.width < MOST_WIDTH.0;
        let width = match (is_across, is_down) {
            (true, _) => height,
            (_, true) => size.width,
            _ => return false,
        };
        let line = Line {
            color,
            width,
            stroke: Stroke::Solid,
            is_outside: false,
        };
        let (cols, rows) = cells(place);
        let frame = match is_across {
            true => Frame {
                cols,
                rows: rows.start..rows.start,
                sides: [Some(line), None, None, None],
                is_round: false,
                middle: middle_of(place.y0 + height / 2.0),
                is_in_text: false,
            },
            false => Frame {
                cols: cols.start..cols.start,
                rows,
                sides: [None, None, None, Some(line)],
                is_round: false,
                middle: None,
                is_in_text: false,
            },
        };
        self.add_frame(frame, clip);
        true
    }

    pub(super) fn add_frame(&mut self, mut frame: Frame, clip: Rect) {
        for line in frame.sides.iter_mut().flatten() {
            line.color = self.filter.color(line.color);
            line.color[3] *= self.opacity;
        }
        let mut shapes = self.groups.iter().filter_map(|group| group.shape.as_ref());
        let is_whole = shapes.all(|shape| shape.leaves(&frame.cols, &frame.rows));
        if is_whole && frame.sides.iter().any(Option::is_some) {
            let cols = cell_col(clip.x0)..cell_col(clip.x1);
            let rows = cell_row(clip.y0)..cell_row(clip.y1);
            self.grid.add_frame(frame, cols, rows);
        }
    }
}

/// The borders at the top, right, bottom and left.
fn sides_of(style: &ComputedValues) -> [Option<Line>; 4] {
    let border = style.get_border();
    let current = style.clone_color();
    let side =
        |width: &BorderSideWidth, kind: BorderStyle, color: &style::values::computed::Color| {
            let width = f64::from(width.0.to_f32_px());
            (width > 0.0 && !kind.none_or_hidden()).then(|| Line {
                color: srgb(&color.resolve_to_absolute(&current)),
                width,
                stroke: match kind {
                    BorderStyle::Dashed | BorderStyle::Dotted => Stroke::Dashed,
                    BorderStyle::Double => Stroke::Double,
                    _ => Stroke::Solid,
                },
                is_outside: false,
            })
        };
    [
        side(
            &border.border_top_width,
            border.border_top_style,
            &border.border_top_color,
        ),
        side(
            &border.border_right_width,
            border.border_right_style,
            &border.border_right_color,
        ),
        side(
            &border.border_bottom_width,
            border.border_bottom_style,
            &border.border_bottom_color,
        ),
        side(
            &border.border_left_width,
            border.border_left_style,
            &border.border_left_color,
        ),
    ]
}

/// The lines around an element in a line of text, by its borders and shadows. Its text is always beside them.
pub(super) fn sides_of_line(style: &ComputedValues) -> [Option<Line>; 4] {
    let mut sides = sides_of(style);
    for (side, shadow) in sides.iter_mut().zip(sides_of_shadows(style)) {
        let is_seen = |line: &Line| line.color[3] > 0.0;
        *side = side.filter(is_seen).or(shadow).map(|line| Line {
            is_outside: false,
            ..line
        });
    }
    sides
}

/// Whether an element in a line has a border or a shadow only below its text, which looks like it is underlined.
pub(super) fn is_underlined(style: &ComputedValues) -> bool {
    // The blocks around a line also give their decoration to it, but not their border.
    if !style.clone_display().is_inline_flow() {
        return false;
    }
    let [top, right, bottom, left] = sides_of_line(style);
    bottom.is_some() && [top, right, left].iter().all(Option::is_none)
}

/// The row that something is in the middle of, rather than at its top or bottom.
fn middle_of(y: f64) -> Option<i64> {
    let row = y / CELL_H;
    let part = row - row.floor();
    (0.25..=0.75).contains(&part).then_some(row.floor() as i64)
}

fn length(size: &Length) -> Option<f64> {
    match size {
        Length::LengthPercentage(length) => length.0.to_length().map(|length| length.px().into()),
        _ => None,
    }
}
