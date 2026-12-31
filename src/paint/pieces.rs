//! Draws the frames and colors of elements within a line, such as code, keys and tags, as far as they go beyond
//! their text.
//!
//! Most of them have a small space around their text. The layout has a cell for it if it is large enough, or there is
//! the space to the word beside it. All of this can only be drawn once the whole text is there.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use blitz_dom::node::TextBrush;
use blitz_dom::{CopyStyleGetters, Node, NodeId};
use kurbo::{Affine, Rect};
use parley::{Layout, PositionedLayoutItem};
use style::computed_values::direction::T as Direction;
use style::properties::ComputedValues;
use style::values::computed::{BorderCornerRadius, Image, LengthPercentage};

use super::backdrops::{Cover, Edges, color_behind, has_picture};
use super::lines::sides_of_line;
use super::{Painter, contains, filter_between, opacity_between};
use crate::cell_font::{CELL_H, CELL_W};
use crate::corners;
use crate::dom::shown_around;
use crate::filters::opacity_of;
use crate::grid::{Frame, Line};
use crate::shapes::{Cut, Shape, rounded};

const RIGHT: usize = 1;
const LEFT: usize = 3;

/// Less space than this beside a text is too little for a block, in pixels. With round corners, bits of it would be
/// left.
const LEAST_SPACE: f64 = CELL_W / 4.0;

/// The cells of a text in a single style.
#[derive(Clone)]
pub(super) struct Bit {
    pub node: NodeId,
    /// The index of its line.
    pub line: usize,
    pub rows: Range<i64>,
    pub cols: Range<i64>,
}

/// What an element has around its text.
struct Look {
    has_backdrop: bool,
    sides: [Option<Line>; 4],
    /// From the text to the outer edge, at the left and right, in pixels.
    space: [f64; 2],
    radii: [BorderCornerRadius; 4],
    is_from_right: bool,
}

impl Look {
    /// Nothing for elements that have nothing there, which most of them are.
    fn of(style: &ComputedValues) -> Option<Self> {
        let images = &style.get_background().background_image.0;
        let is_shade = |image: &Image| matches!(image, Image::None | Image::Gradient(_));
        // Pictures beside a text are mostly icons, which are too small to be drawn.
        let has_backdrop =
            images.iter().all(is_shade) && (color_behind(style)[3] > 0.0 || has_picture(style));
        let mut sides = sides_of_line(style);
        // Those above and below alone are drawn as a part of the text, or not at all.
        if sides[LEFT].is_none() && sides[RIGHT].is_none() {
            sides = [None; 4];
        }
        if !has_backdrop && sides.iter().all(Option::is_none) {
            return None;
        }
        let length = |padding: &LengthPercentage| {
            let length = padding.to_length();
            length.map_or(0.0, |length| f64::from(length.px()))
        };
        let width = |side: usize| sides[side].map_or(0.0, |line| line.width);
        let padding = style.get_padding();
        let space = [
            length(&padding.padding_left.0) + width(LEFT),
            length(&padding.padding_right.0) + width(RIGHT),
        ];
        let border = style.get_border();
        let radii = [
            &border.border_top_left_radius,
            &border.border_top_right_radius,
            &border.border_bottom_right_radius,
            &border.border_bottom_left_radius,
        ];
        Some(Self {
            has_backdrop,
            sides,
            space,
            radii: radii.map(Clone::clone),
            is_from_right: style.clone_direction() == Direction::Rtl,
        })
    }
}

/// An element within a line, with the cells of its text in each of its lines.
struct Piece {
    look: Look,
    node: NodeId,
    lines: Vec<Bit>,
}

impl Painter<'_> {
    /// Draws what is beside the text of the elements in a paragraph, which has just been drawn.
    pub(super) fn pieces(
        &mut self,
        bits: &[Bit],
        layout: &Layout<TextBrush>,
        inline_root: NodeId,
        clip: Rect,
    ) {
        if !self.can_have_lines() {
            return;
        }
        let root = self.doc.get_node(inline_root);
        let mut taken = HashSet::new();
        for Piece { look, node, lines } in self.pieces_of(bits, layout) {
            let Some((node, style)) = self
                .doc
                .get_node(node)
                .and_then(|node| Some((node, node.primary_styles()?)))
            else {
                continue;
            };
            let around = root.map_or(1.0, |root| opacity_between(self.doc, node, root));
            let opacity = opacity_of(&style) * around;
            if opacity == 0.0 {
                continue;
            }
            let filter = self.filter.clone();
            if let Some(root) = root {
                self.filter = filter_between(self.doc, node, root, &filter).within(&style);
            }
            let groups = self.groups.len();
            self.start_group(opacity, None);
            let last = lines.len() - 1;
            for (index, Bit { rows, cols, .. }) in lines.into_iter().enumerate() {
                // Only the first and last part have an end.
                let (is_first, is_last) = (index == 0, index == last);
                let has_end = match look.is_from_right {
                    false => [is_first, is_last],
                    true => [is_last, is_first],
                };
                self.ends_in_line(node, &style, &look, (rows, cols, has_end), clip, &mut taken);
            }
            self.end_groups(groups);
            self.filter = filter;
        }
    }

    /// The elements that have something around their text, with the outer ones first.
    fn pieces_of(&self, bits: &[Bit], layout: &Layout<TextBrush>) -> Vec<Piece> {
        let mut pieces: Vec<Piece> = Vec::new();
        let mut places: HashMap<NodeId, Option<usize>> = HashMap::new();
        for bit in bits {
            let node = self.doc.get_node(bit.node);
            let around = node.map(|node| self.around(node)).unwrap_or_default();
            for id in around.into_iter().rev().chain([bit.node]) {
                let place = *places.entry(id).or_insert_with(|| {
                    let style = self.doc.get_node(id)?.primary_styles()?;
                    let look = Look::of(&style)?;
                    pieces.push(Piece {
                        look,
                        node: id,
                        lines: Vec::new(),
                    });
                    Some(pieces.len() - 1)
                });
                let Some(piece) = place.map(|place| &mut pieces[place]) else {
                    continue;
                };
                match piece.lines.last_mut().filter(|last| last.line == bit.line) {
                    Some(last) => {
                        last.cols.end = last.cols.end.max(bit.cols.end);
                        last.rows.start = last.rows.start.min(bit.rows.start);
                        last.rows.end = last.rows.end.max(bit.rows.end);
                    }
                    None => piece.lines.push(bit.clone()),
                }
            }
        }
        if pieces.is_empty() {
            return pieces;
        }
        // Boxes in them can be of any size, and a frame around the text alone would look wrong.
        let boxes = layout.lines().flat_map(|line| line.items());
        for item in boxes {
            if let PositionedLayoutItem::InlineBox(inside) = item
                && inside.width > 0.0
            {
                let node = self.doc.get_node(NodeId::from_u64(inside.id));
                let around = node.map(|node| self.around(node)).unwrap_or_default();
                pieces.retain(|piece| !around.contains(&piece.node));
            }
        }
        pieces
    }

    /// The elements around something in a line that are in the same line.
    fn around(&self, node: &Node) -> Vec<NodeId> {
        let is_in_line = |node: &&Node| {
            let style = node.primary_styles();
            style.is_some_and(|style| style.clone_display().is_inline_flow())
        };
        let around = shown_around(self.doc, node.id).take_while(is_in_line);
        around.map(|node| node.id).collect()
    }

    /// Draws both ends of an element as far as they are in this line.
    fn ends_in_line(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        look: &Look,
        (rows, cols, has_end): (Range<i64>, Range<i64>, [bool; 2]),
        clip: Rect,
        taken: &mut HashSet<(i64, i64)>,
    ) {
        // The ends of a frame that goes over several rows would look like letters.
        let is_framed = look.sides.iter().any(Option::is_some) && has_end == [true; 2];
        // The cells beside the text that belong to the element, at least in part.
        let own = [0, 1].map(|end| match look.space[end] {
            space if is_framed => (space / CELL_W).round() as i64,
            space if has_end[end] => ((space - LEAST_SPACE) / CELL_W).ceil() as i64,
            _ => 0,
        });
        let is_seen = |col: i64, row: i64| {
            let (x, y) = ((col as f64 + 0.5) * CELL_W, (row as f64 + 0.5) * CELL_H);
            contains(clip, x, y)
        };
        let col = |end: usize, at: i64| match end {
            0 => cols.start - 1 - at,
            _ => cols.end + at,
        };
        let is_free = |col: i64| {
            let mut rows = rows.clone();
            rows.all(|row| is_seen(col, row) && self.grid.is_space(col, row))
        };
        let own = [0, 1].map(|end| {
            // The one before can already have taken the space between them.
            let is_left = |at: &i64| {
                let col = col(end, *at);
                is_free(col) && !rows.clone().any(|row| taken.contains(&(row, col)))
            };
            (0..own[end]).take_while(is_left).count() as i64
        });
        // Without a cell of its own, a line needs the one beside the text. It can share that with another line. One
        // end without the other would not look like a frame.
        let is_framed = is_framed && (0..2).all(|end| own[end] > 0 || is_free(col(end, 0)));
        let outer = cols.start - own[0]..cols.end + own[1];
        for beside in [outer.start..cols.start, cols.end..outer.end] {
            let of_row = |row: i64| beside.clone().map(move |col| (row, col));
            taken.extend(rows.clone().flat_map(of_row));
        }
        let beside = i64::from(is_framed);
        for beside in [
            outer.start.min(cols.start - beside)..cols.start,
            cols.end..outer.end.max(cols.end + beside),
        ] {
            self.grid.free_up(beside, rows.clone());
        }

        let place = |cols: &Range<i64>| {
            Rect::new(
                cols.start as f64 * CELL_W,
                rows.start as f64 * CELL_H,
                cols.end as f64 * CELL_W,
                rows.end as f64 * CELL_H,
            )
        };
        let whole = place(&outer);
        let groups = self.groups.len();
        if !is_framed {
            // They are often less wide than a cell, and round.
            let text = place(&cols);
            let start = (text.x0 - look.space[0]).max(whole.x0);
            let end = (text.x1 + look.space[1]).min(whole.x1);
            let exact = Rect {
                x0: if own[0] > 0 { start } else { text.x0 },
                x1: if own[1] > 0 { end } else { text.x1 },
                ..whole
            };
            let radii = corners::radii(look.radii.each_ref(), exact.size(), exact.size());
            let to_cells = Affine::scale_non_uniform(1.0 / CELL_W, 1.0 / CELL_H);
            let shape = Shape::new(
                &rounded(exact, radii),
                false,
                to_cells,
                &(outer.clone(), rows.clone()),
            );
            self.start_cut(shape.map(Cut::Shape));
        }
        for beside in [outer.start..cols.start, cols.end..outer.end] {
            if look.has_backdrop && !beside.is_empty() {
                let seen = place(&beside);
                self.backdrop(node, style, Edges::plain(whole), seen, Cover::Nothing);
            }
        }
        self.end_groups(groups);

        if is_framed {
            let frame = Frame {
                cols: outer,
                rows,
                sides: look.sides,
                is_round: false,
                middle: None,
                is_in_text: true,
            };
            self.add_frame(frame, whole);
        }
    }
}
