//! Draws the colors and color gradients that pages have behind their content.

use std::ops::Range;

use blitz_dom::{BaseDocument, CopyStyleGetters, Node};
use kurbo::{Rect, Size, Vec2};
use style::properties::ComputedValues;
use style::values::computed::{BackgroundClip, Image};
use style::values::specified::background::BackgroundOrigin;
use taffy::Layout;

use super::{Area, Painter, background_color, filled_cells, is_page, srgb};
use crate::cell_font::{CELL_H, CELL_W};
use crate::colors::stand_out;
use crate::dom::{shown_around, tag};
use crate::gradient::{Layer, Placing};
use crate::grid::{Grid, Rgb, blend};

/// How many cells of a page can have a color of their own from a gradient. In what is drawn after that, all
/// cells of a row have the same, which takes much less memory.
const MOST_SHADES: usize = 200_000;
/// Borders thinner than this do not count, because they are not drawn. The same goes for lines.
const THIN: Size = Size::new(CELL_W / 2.0, CELL_H / 2.0);

/// Whether something can cover what has been drawn before.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Cover {
    All,
    /// It can reach a bit into the next line, but is never meant to cover that.
    Nothing,
}

/// The edges of a box that a background can end at.
#[derive(Clone, Copy)]
pub(super) struct Edges {
    border: Rect,
    padding: Rect,
    content: Rect,
}

impl Edges {
    pub fn new(border: Rect, layout: &Layout) -> Self {
        let within = |outer: Rect, sides: taffy::Rect<f32>| {
            let far = |side: f32, thin| Some(f64::from(side)).filter(|side| *side >= thin);
            let across = |side| far(side, THIN.width).unwrap_or(0.0);
            let down = |side| far(side, THIN.height).unwrap_or(0.0);
            Rect::new(
                outer.x0 + across(sides.left),
                outer.y0 + down(sides.top),
                outer.x1 - across(sides.right),
                outer.y1 - down(sides.bottom),
            )
        };
        let padding = within(border, layout.border);
        Self {
            border,
            padding,
            content: within(padding, layout.padding),
        }
    }

    /// A box without borders.
    pub fn plain(place: Rect) -> Self {
        Self {
            border: place,
            padding: place,
            content: place,
        }
    }
}

/// A box that another one can fill except for a thin edge, which looks like a border.
#[derive(Clone, Copy)]
pub(super) struct Shell {
    /// Where the page has it.
    pub place: Rect,
    /// Where it is drawn.
    pub area: Rect,
}

impl Shell {
    /// Where to draw a box so that it covers all of this one, if it is meant to do that.
    pub fn filled_by(&self, inner: Rect) -> Option<Rect> {
        let is_near = |a: f64, b: f64, thin: f64| (a - b).abs() < thin;
        let is_filled = is_near(self.place.x0, inner.x0, THIN.width)
            && is_near(self.place.x1, inner.x1, THIN.width)
            && is_near(self.place.y0, inner.y0, THIN.height)
            && is_near(self.place.y1, inner.y1, THIN.height);
        is_filled.then_some(self.area)
    }
}

/// A gradient that an element has behind it, and where it can be seen. Nothing if it is a picture instead, which
/// is not shown.
type Part = Option<(Layer, Rect)>;

/// What gives a text its colors, if that is the background of an element.
pub(super) struct Ink {
    color: [f32; 4],
    layers: Vec<(Layer, Rect)>,
}

impl Ink {
    pub fn new(style: &ComputedValues, edges: Edges) -> Option<Self> {
        let layers: Vec<_> = parts(style, edges, true).flatten().collect();
        let color = match is_color_in_text(style) {
            true => background_color(style),
            false => [0.0; 4],
        };
        (color[3] > 0.0 || !layers.is_empty()).then_some(Self { color, layers })
    }

    /// The color of a letter in a cell, so that it can be read.
    pub fn at(&self, col: i64, row: i64, under: Rgb) -> Rgb {
        let cell = cell_at(col, row);
        let mut color = blend(self.color, under);
        for (layer, place) in &self.layers {
            // A letter beside the box looks like the nearest one in it.
            let shift = |start: f64, end: f64, low: f64, high: f64| {
                (low - start).max(0.0) + (high - end).min(0.0)
            };
            let across = shift(cell.x0, cell.x1, place.x0, place.x1.max(place.x0 + CELL_W));
            let down = shift(cell.y0, cell.y1, place.y0, place.y1.max(place.y0 + CELL_H));
            color = blend(layer.mean(cell + Vec2::new(across, down)), color);
        }
        stand_out(color, under)
    }
}

impl Painter<'_> {
    /// Draws what the whole page has behind it, which comes from the root element, or from the body if the root
    /// has nothing.
    pub(super) fn canvas(&mut self, root: &Node, cols: usize, rows: usize, ground: Rgb) {
        let color = canvas_color(self.doc, root).map_or(ground, |color| blend(color, ground));
        self.grid = Grid::new(cols, rows, color);
        let mut owners = [Some(root), body(self.doc, root)].into_iter().flatten();
        let Some((owner, style)) = owners.find_map(|node| {
            let style = node.primary_styles()?;
            let is_something = has_picture(&style) || background_color(&style)[3] > 0.0;
            is_something.then_some((node, style))
        }) else {
            return;
        };
        self.canvas = Some(owner.id);
        let (width, height) = (cols as f64 * CELL_W, rows as f64 * CELL_H);
        let page = Rect::new(0.0, 0.0, width, height);
        let layers = parts(&style, Edges::plain(page), false).flatten();
        let layers: Vec<_> = layers.map(|(layer, _)| layer).collect();
        if layers.is_empty() || rows == 0 {
            return;
        }
        // Where the page ends before the window does, its last color goes on.
        let last = Rect::new(0.0, height - CELL_H, width, height);
        let end = layers
            .iter()
            .fold(color, |under, layer| blend(layer.mean(last), under));
        self.grid = Grid::new(cols, rows, end);
        let [r, g, b] = color.map(|value| f32::from(value) / 255.0);
        self.fill(page, [r, g, b, 1.0]);
        for layer in layers {
            self.shade(&layer, page, Cover::All, 1.0);
        }
    }

    /// Draws what an element has behind it, as far as it can be seen.
    pub(super) fn backdrop(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        edges: Edges,
        clip: Rect,
        cover: Cover,
    ) {
        if self.canvas == Some(node.id) {
            return;
        }
        let area = edges.border.intersect(clip);
        let color = color_behind(style);
        match cover {
            Cover::All => self.fill(area, color),
            Cover::Nothing => self.color(area, color),
        }
        if !has_picture(style) {
            return;
        }
        for part in parts(style, edges, false) {
            match part {
                Some((layer, place)) => {
                    self.shade(&layer, place.intersect(clip), cover, self.opacity);
                }
                // The page itself is not only behind its texts, but also around them.
                None if is_page(self.doc, node) => {}
                None => self.miss_picture(area),
            }
        }
    }

    /// Draws a gradient. Each cell gets the mean color of its area.
    fn shade(&mut self, layer: &Layer, area: Rect, cover: Cover, opacity: f32) {
        let Some((cols, rows)) = filled_cells(area, [0.0, 0.0, 0.0, opacity]) else {
            return;
        };
        let Some(Area { cols, rows }) = self.visible_cells(cols, rows, area) else {
            return;
        };
        let hides = cover == Cover::All && opacity >= 1.0 && layer.hides(area);
        let mean = |place: Rect| {
            let [r, g, b, alpha] = layer.mean(place.intersect(area));
            let alpha = if hides { 1.0 } else { alpha * opacity };
            [r, g, b, alpha]
        };
        let count = cols.len() * rows.len();
        let is_even = layer.is_even_across(area) || self.shades + count > MOST_SHADES;
        if !is_even {
            self.shades += count;
        }
        for row in rows {
            let of_row = |cols: &Range<usize>| Rect {
                x1: cols.end as f64 * CELL_W,
                ..cell_at(cols.start as i64, row as i64)
            };
            if !is_even {
                let color = |col: usize| mean(of_row(&(col..col + 1)));
                self.grid.shade(cols.clone(), row, hides, color);
                continue;
            }
            let color = mean(of_row(&cols));
            let cols = cols.start as i64..cols.end as i64;
            let rows = row as i64..row as i64 + 1;
            match hides {
                true => self.grid.fill(cols, rows, color),
                false => self.grid.color(cols, rows, color),
            }
        }
    }

    /// Keeps the background of an element for the texts in it, if it is only shown there.
    pub(super) fn keep_ink(&mut self, node: &Node, style: &ComputedValues, edges: Edges) {
        if is_seen_in_text(style)
            && let Some(ink) = Ink::new(style, edges)
        {
            self.inks.insert(node.id, ink);
        }
    }

    /// The element whose background gives a text its colors.
    pub(super) fn source_of_ink(&self, node: &Node, color: [f32; 4]) -> Option<&Node> {
        if color[3] > 0.0 {
            return None;
        }
        let mut around =
            std::iter::once(node.id).chain(shown_around(self.doc, node.id).map(|it| it.id));
        around.find_map(|id| {
            let node = self.doc.get_node(id)?;
            is_seen_in_text(&*node.primary_styles()?).then_some(node)
        })
    }
}

/// The gradients and pictures of an element, from back to front. Some of them are only shown where the
/// element has text.
fn parts(style: &ComputedValues, edges: Edges, is_in_text: bool) -> impl Iterator<Item = Part> {
    let current = style.clone_color();
    let background = style.get_background();
    let images = background.background_image.0.iter().enumerate().rev();
    images.filter_map(move |(index, image)| {
        /// Shorter lists are repeated.
        fn of<T>(list: &[T], index: usize) -> &T {
            &list[index % list.len()]
        }
        let clip = of(&background.background_clip.0, index);
        if (*clip == BackgroundClip::Text) != is_in_text {
            return None;
        }
        let gradient = match image {
            Image::None => return None,
            Image::Gradient(gradient) => gradient,
            _ => return Some(None),
        };
        let shown = match clip {
            BackgroundClip::PaddingBox => edges.padding,
            BackgroundClip::ContentBox => edges.content,
            _ => edges.border,
        };
        let area = match of(&background.background_origin.0, index) {
            BackgroundOrigin::BorderBox => edges.border,
            BackgroundOrigin::PaddingBox => edges.padding,
            BackgroundOrigin::ContentBox => edges.content,
        };
        let repeat = of(&background.background_repeat.0, index);
        let placing = Placing {
            size: of(&background.background_size.0, index),
            position: (
                of(&background.background_position_x.0, index),
                of(&background.background_position_y.0, index),
            ),
            repeat: (repeat.0, repeat.1),
        };
        let layer = Layer::new(gradient, area, &placing, &current)?;
        (!layer.is_line(area, THIN)).then_some(Some((layer, shown)))
    })
}

/// The color that is behind the whole page.
fn canvas_color(doc: &BaseDocument, root: &Node) -> Option<[f32; 4]> {
    let nodes = [Some(root), body(doc, root)].into_iter().flatten();
    nodes
        .filter_map(|node| Some(background_color(&**node.primary_styles()?)))
        .find(|color| color[3] > 0.0)
}

fn body<'a>(doc: &'a BaseDocument, root: &Node) -> Option<&'a Node> {
    let mut children = root.children.iter().filter_map(|id| doc.get_node(*id));
    children.find(|node| tag(node) == "body")
}

/// The color that fills the box of an element.
pub(super) fn color_behind(style: &ComputedValues) -> [f32; 4] {
    if is_color_in_text(style) {
        [0.0; 4]
    } else {
        background_color(style)
    }
}

/// Whether the background color of an element is only shown where there are letters in front of it. It belongs
/// to the picture that is furthest back.
fn is_color_in_text(style: &ComputedValues) -> bool {
    let background = style.get_background();
    let last = background.background_image.0.len().max(1) - 1;
    let clips = &background.background_clip.0;
    clips[last % clips.len()] == BackgroundClip::Text
}

/// The same for anything that is behind it.
fn is_seen_in_text(style: &ComputedValues) -> bool {
    let mut parts = style.get_background().background_clip.0.iter();
    parts.any(|part| *part == BackgroundClip::Text)
}

/// Whether an element has a picture or a color gradient behind it.
pub fn has_picture(style: &ComputedValues) -> bool {
    is_any(&style.get_background().background_image.0)
}

/// Whether an element has a picture behind it that is not shown.
pub(super) fn misses_picture(style: &ComputedValues) -> bool {
    let mut images = style.get_background().background_image.0.iter();
    images.any(|image| !matches!(image, Image::None | Image::Gradient(_)))
}

/// Whether only parts of an element are shown, in the shape of a picture.
pub fn has_mask(style: &ComputedValues) -> bool {
    is_any(&style.get_svg().mask_image.0)
}

fn is_any(images: &[Image]) -> bool {
    images.iter().any(|image| !matches!(image, Image::None))
}

/// The color of the letters of an element, which can be another one than that of everything else in it.
pub(super) fn letter_color(style: &ComputedValues) -> [f32; 4] {
    let color = style.clone_color();
    let fill = &style.get_inherited_text()._webkit_text_fill_color;
    srgb(&fill.resolve_to_absolute(&color))
}

/// The part of the page that is behind a cell.
fn cell_at(col: i64, row: i64) -> Rect {
    let (x, y) = (col as f64 * CELL_W, row as f64 * CELL_H);
    Rect::new(x, y, x + CELL_W, y + CELL_H)
}
