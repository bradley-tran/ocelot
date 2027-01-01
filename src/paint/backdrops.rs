//! Draws the colors, color gradients and pictures that pages have behind their content.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use blitz_dom::node::{ImageData, ImageResourceData, SvgImageData};
use blitz_dom::{BaseDocument, CopyStyleGetters, Node};
use kurbo::{Point, Rect, Size, Vec2};
use rustc_hash::FxHashMap;
use style::color::AbsoluteColor;
use style::properties::ComputedValues;
use style::values::computed::background::ImageLayerAttachment;
use style::values::computed::{BackgroundClip, Image};
use style::values::specified::background::BackgroundOrigin;
use taffy::Layout;

use super::masks::{CutIcon, drawn_in};
use super::{
    Area, Painter, background_color, border_box, cells, filled_cells, is_page, natural_size,
    place_of, srgb,
};
use crate::cell_font::{CELL_H, CELL_W};
use crate::colors::stand_out;
use crate::dom::{shown_around, tag};
use crate::forms::Control;
use crate::grid::{Grid, Rgb, blend, mix};
use crate::layer::{Layer, Natural, Placing};
use crate::picture::{LEAST_ALPHA, Look, Picture};
use crate::prints::{Original, Source};

/// How many cells of a page can have colors of their own from gradients and pictures. In what is drawn after
/// that, all cells of a row have the same, which takes much less memory.
pub(super) const MOST_SHADES: usize = 200_000;
/// How much memory drawn vector pictures can take before they are drawn again when they are needed, in bytes.
const MOST_DRAWN: usize = 64 << 20;
/// Pictures smaller than this would only be a smudge.
const SMALLEST_PHOTO: Size = Size::new(3.0 * CELL_W, 2.0 * CELL_H);
pub(super) const SMALLEST_ICON: Size = Size::new(5.0 * CELL_W, 3.0 * CELL_H);
/// In one that is less high, nobody can read the words of a logo.
pub(super) const LARGEST_EMBLEM: f64 = 4.0 * CELL_H;
/// Borders thinner than this do not count, because they are not drawn. The same goes for lines.
pub(super) const THIN: Size = Size::new(CELL_W / 2.0, CELL_H / 2.0);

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
    pub border: Rect,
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

    /// Where something ends.
    pub fn clip(&self, clip: BackgroundClip) -> Rect {
        match clip {
            BackgroundClip::PaddingBox => self.padding,
            BackgroundClip::ContentBox => self.content,
            _ => self.border,
        }
    }

    /// What the size and place of something depend on.
    pub fn origin(&self, origin: BackgroundOrigin) -> Rect {
        match origin {
            BackgroundOrigin::BorderBox => self.border,
            BackgroundOrigin::PaddingBox => self.padding,
            BackgroundOrigin::ContentBox => self.content,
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

/// A gradient or picture that an element has behind it, or that is a part of its mask.
pub(super) struct Part<'a, 's> {
    pub owner: &'a Node,
    pub image: &'s Image,
    /// How many of its pixels are beside each other in one of the page.
    pub density: f64,
    /// Nothing until it has arrived.
    pub picture: Option<&'a ImageData>,
    pub placing: Placing<'s>,
    /// What its size and place depend on.
    pub area: Rect,
    /// Where it can be seen.
    pub shown: Rect,
    /// Whether it stays where it is in the window.
    pub is_fixed: bool,
}

impl<'a> Part<'a, '_> {
    pub fn is_gradient(&self) -> bool {
        matches!(self.image, Image::Gradient(_))
    }

    /// What the terminal needs to draw it itself, and the vector picture that it is, if it is one.
    fn source(&self) -> (Option<Source>, Option<&'a SvgImageData>) {
        match self.picture {
            Some(ImageData::Raster(image)) => (Some(Source::Raster(image.clone())), None),
            Some(ImageData::Svg(svg)) => (Some(Source::Vector(svg.clone())), Some(svg)),
            _ => (None, None),
        }
    }
}

/// What gives a text its colors, if that is the background of an element.
pub(super) struct Ink<'a> {
    color: [f32; 4],
    layers: Vec<(Layer<'a>, Rect)>,
}

impl Ink<'_> {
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

/// A small picture, and the colors that were there before it.
pub(super) struct Emblem {
    place: Rect,
    cells: Vec<((usize, usize), Rgb)>,
    /// Whether it goes away if it is mostly behind texts.
    makes_room: bool,
}

impl Emblem {
    /// The shape that a mask cuts out of the group that is about to end.
    pub fn of_mask(area: &Area, grid: &Grid) -> Self {
        let places = area
            .rows
            .clone()
            .flat_map(|row| area.cols.clone().map(move |col| (col, row)));
        let cells = places.map(|(col, row)| ((col, row), grid.background_before(col, row)));
        Self {
            place: place_of(area),
            cells: cells.collect(),
            makes_room: false,
        }
    }

    /// Mixes these colors with what is behind the group that they are in, which is about to end.
    pub fn fade(&mut self, grid: &Grid, opacity: impl Fn(usize, usize) -> f32) {
        for ((col, row), color) in &mut self.cells {
            *color = mix(
                *color,
                grid.background_before(*col, *row),
                opacity(*col, *row),
            );
        }
    }
}

/// The vector pictures that have been drawn for a place of some size. Some pages have one picture with all
/// their icons, and show a part of it in many places.
#[derive(Default)]
pub(super) struct Drawn<'a> {
    pictures: FxHashMap<(usize, u32, u32), Rc<Picture<'a>>>,
    weight: usize,
}

impl<'a> Drawn<'a> {
    pub fn get(&mut self, svg: &SvgImageData, size: Size) -> Option<Rc<Picture<'a>>> {
        let side = |side: f64| (side as f32).to_bits();
        let key = (
            Arc::as_ptr(&svg.tree) as usize,
            side(size.width),
            side(size.height),
        );
        if let Some(picture) = self.pictures.get(&key) {
            return Some(picture.clone());
        }
        let picture = Rc::new(Picture::from_svg_in(svg, size)?);
        if self.weight > MOST_DRAWN {
            *self = Self::default();
        }
        self.weight += picture.weight();
        self.pictures.insert(key, picture.clone());
        Some(picture)
    }
}

impl<'a> Painter<'a> {
    /// Draws what the whole page has behind it, which comes from the root element, or from the body if the root
    /// has nothing.
    pub(super) fn canvas(&mut self, root: &'a Node, cols: usize, rows: usize, ground: Rgb) {
        let color = canvas_color(self.doc, root).map_or(ground, |color| blend(color, ground));
        // What is behind the page is not a part of the root element, unless that has a background.
        let around = self.filter.clone();
        let mut owners = [Some(root), body(self.doc, root)].into_iter().flatten();
        let has_background = |node: &Node| {
            let style = node.primary_styles();
            style.is_some_and(|style| background_color(&style)[3] > 0.0 || has_picture(&style))
        };
        if owners.any(has_background)
            && let Some(style) = root.primary_styles()
        {
            self.filter = around.within(&style);
        }
        self.background_of_page(root, cols, rows, color);
        self.filter = around;
    }

    fn background_of_page(&mut self, root: &'a Node, cols: usize, rows: usize, color: Rgb) {
        self.grid = Grid::new(cols, rows, self.filter.rgb(color));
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
        let current = style.clone_color();
        let mut parts: Vec<_> = parts(owner, &style, Edges::plain(page), false).collect();
        if parts.is_empty() || rows == 0 {
            return;
        }
        // Where the page ends before the window does, its last color goes on.
        let last = Rect::new(0.0, height - CELL_H, width, height);
        let gradients = parts.iter().filter(|part| part.is_gradient());
        let end = gradients.fold(color, |under, part| {
            let layer = self.layer(part, part.area, &current);
            layer.map_or(under, |layer| blend(layer.mean(last), under))
        });
        self.grid = Grid::new(cols, rows, self.filter.rgb(end));
        let [r, g, b] = color.map(|value| f32::from(value) / 255.0);
        self.fill(page, [r, g, b, 1.0]);
        for part in &mut parts {
            // A gradient that starts again below the first screen would have an edge there.
            if !part.is_gradient() {
                part.area = border_box(root, Point::ZERO);
            }
            self.part(part, &current, page, Cover::All);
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
        let window = self.doc.viewport().window_size;
        let is_sheet = area.width() >= window.0.into() && area.height() >= window.1.into();
        if is_sheet && cover == Cover::All && color[3] > 0.5 {
            // The names of icons behind it would seem to be in front of it, because they are written at the end.
            self.boxes
                .retain(|(_, place, _)| area.union(*place) != area);
        }
        let Some(node) = self.doc.get_node(node.id).filter(|_| has_picture(style)) else {
            return;
        };
        let current = style.clone_color();
        for part in parts(node, style, edges, false) {
            if self.part(&part, &current, clip, cover) {
                self.backed.insert(node.id);
            } else if part.picture.is_none() && !part.is_gradient() && !is_page(self.doc, node) {
                // The page itself is not only behind its texts, but also around them.
                self.miss_picture(area);
            }
        }
    }

    /// Makes a part ready to be drawn in an area. Nothing if there is nothing to see, or not yet.
    pub(super) fn layer(
        &mut self,
        part: &Part<'a, '_>,
        area: Rect,
        current: &AbsoluteColor,
    ) -> Option<Layer<'a>> {
        let layer = match (part.image, part.picture?) {
            (Image::Gradient(gradient), _) => {
                Layer::of_gradient(gradient, area, &part.placing, current)
            }
            (_, ImageData::Raster(image)) => {
                let size = Size::new(image.width.into(), image.height.into()) / part.density;
                let picture = || Some(Rc::new(Picture::from_raster(image)));
                Layer::of_picture(Natural::of(size), area, &part.placing, |_| picture())
            }
            (_, ImageData::Svg(svg)) => {
                let natural = natural_of(svg, part.density);
                let drawn = &mut self.drawn;
                Layer::of_picture(natural, area, &part.placing, |size| drawn.get(svg, size))
            }
            (_, ImageData::None) => None,
        };
        layer.filter(|layer| !layer.is_line(area, THIN))
    }

    /// Draws a gradient or picture as far as it can be seen, and tells whether there is anything of it.
    fn part(
        &mut self,
        part: &Part<'a, '_>,
        current: &AbsoluteColor,
        clip: Rect,
        cover: Cover,
    ) -> bool {
        if part.is_gradient() {
            let layer = self.layer(part, part.area, current);
            if let Some(layer) = &layer {
                self.shade(layer, part.shown.intersect(clip), cover);
            }
            return layer.is_some();
        }
        if !self.ground.has_backdrops {
            return false;
        }
        if !part.is_fixed {
            return self.backed_by(part, part.area, part.shown.intersect(clip), current, cover);
        }
        let mut is_seen = false;
        for screen in screens(self.doc, part.shown) {
            let place = part.shown.intersect(clip).intersect(screen);
            is_seen |= self.backed_by(part, screen, place, current, cover);
        }
        is_seen
    }

    /// Draws a picture that belongs to `area` in the part of the page that is its `place`.
    fn backed_by(
        &mut self,
        part: &Part<'a, '_>,
        area: Rect,
        place: Rect,
        current: &AbsoluteColor,
        cover: Cover,
    ) -> bool {
        if place.is_zero_area() {
            return false;
        }
        let Some(layer) = self.layer(part, area, current) else {
            return false;
        };
        if self.ground.has_prints
            && let Some(row) = row_of(&layer, place)
            && !self.has_words(part.owner)
            && let Some(area) = self.place_row(row, place)
        {
            let layer = layer.with_shapes();
            if let Some(image) = drawn_in(row, layer.period(), |pixel| layer.mean(pixel)) {
                let icon = CutIcon::row(image, area);
                self.cut_out_icon(part.owner, icon);
            }
            return true;
        }
        let seen = layer.reach(place);
        // Icons are mostly see-through, and need more room to be recognized than photos.
        let is_opaque = layer.mean(seen)[3] > 0.5;
        let least = if is_opaque {
            SMALLEST_PHOTO
        } else {
            SMALLEST_ICON
        };
        let is_small = seen.width() < least.width || seen.height() < least.height;
        // It can still be what a button or the title of a list looks like.
        let is_area = is_small && is_opaque && seen.width() >= least.width;
        // The user picks something from a list with an arrow that is already there.
        let is_select = matches!(Control::of(part.owner), Some(Control::Select));
        let is_emblem = seen.height() < LARGEST_EMBLEM;
        let only = ((is_small || is_emblem) && self.ground.has_prints && !is_select)
            .then(|| only_place(layer.places(place), place))
            .flatten();
        if is_small
            && let (Some(picture), Some(whole)) = (layer.any_picture(), only)
            && self.icon_behind(part, picture, (whole, place), !is_area)
        {
            return true;
        }
        // Many logos are only a few rows high. One can read them if the terminal draws them itself.
        let logo = only.filter(|whole| {
            let seen = whole.intersect(place);
            seen.width() >= SMALLEST_PHOTO.width && layer.mean(seen)[3] >= LEAST_ALPHA
        });
        let (cols, rows) = cells(seen);
        let Some(Area { cols, rows }) = self.visible_cells(cols, rows, seen) else {
            return false;
        };
        if is_small && logo.is_none() {
            if is_area {
                self.shade(&layer, seen, cover);
            }
            return is_area;
        }
        let count = cols.len() * rows.len();
        let picture = match logo {
            Some(_) => layer.any_picture(),
            None => layer.picture(),
        };
        let picture = picture.cloned();
        let Some(picture) = picture.filter(|_| self.shades + count <= MOST_SHADES) else {
            self.shade(&layer, place, cover);
            return true;
        };
        self.shades += count;
        if is_emblem {
            self.note_emblem(Area { cols, rows }, seen, false);
        }
        let look = Look::Backdrop {
            hides: cover == Cover::All,
            is_emblem,
        };
        // Boxes can be much larger than what the user sees of them.
        let (width, height) = (self.grid.cols as f64, self.grid.height() as f64);
        let place = place.intersect(Rect::new(0.0, 0.0, width * CELL_W, height * CELL_H));
        let (source, svg) = part.source();
        let original = match (source, logo) {
            (Some(source), Some(whole)) => {
                let all = Rect::new(0.0, 0.0, picture.width as f64, picture.height as f64);
                let place = picture.placement(whole, whole.intersect(place), cells);
                let original = self.original(source, &picture, place.source.intersect(all));
                original.map(Original::still)
            }
            (Some(source), None) if self.ground.has_prints => {
                Some(Original::behind(source, &picture, &self.filter))
            }
            _ => None,
        };
        if logo.is_some()
            && original.is_some()
            && let Some(actor) = self.actor(part.owner)
        {
            self.shown.insert(actor.id);
        }
        let all = match logo {
            Some(_) => 0,
            None => usize::MAX,
        };
        for whole in logo.into_iter().chain(layer.places(place).take(all)) {
            let shown = whole.intersect(place);
            let drawn = svg.map_or(whole, |svg| area_of(svg, whole));
            let print = (original.as_ref()).and_then(|it| self.print(it, drawn, shown));
            self.picture(&picture, whole, shown, print, |_| look);
        }
        true
    }

    /// Draws a picture that is only as large as an icon, if the terminal can do that itself. It fills `whole` and ends
    /// at the edges of `place`.
    fn icon_behind(
        &mut self,
        part: &Part<'a, '_>,
        picture: &Picture<'_>,
        (whole, place): (Rect, Rect),
        makes_room: bool,
    ) -> bool {
        /// Wider ones are mostly edges and shadows.
        const WIDEST: f64 = 6.0 * CELL_W;
        let seen = whole.intersect(place);
        if seen.width() > WIDEST {
            return false;
        }
        let Some((drawn, area)) = self.place_icon(whole.size(), whole, seen, place) else {
            return false;
        };
        let (Some(source), svg) = part.source() else {
            return false;
        };
        let drawn = svg.map_or(drawn, |svg| area_of(svg, drawn));
        self.icon(part.owner, picture, source, (drawn, area), makes_room)
    }

    /// Draws a picture where [`Self::place_icon`] has found room for it, and tells whether there is anything to see.
    /// It can make room again for a text that comes later.
    pub(super) fn icon(
        &mut self,
        node: &Node,
        picture: &Picture<'_>,
        source: Source,
        (whole, area): (Rect, Rect),
        makes_room: bool,
    ) -> bool {
        let all = Rect::new(0.0, 0.0, picture.width as f64, picture.height as f64);
        let part = picture.placement(whole, area, cells).source.intersect(all);
        // Pages also use clear pictures, or show a part of one that is empty.
        if part.is_zero_area() || picture.average(part)[3] < LEAST_ALPHA {
            return false;
        }
        let (cols, rows) = cells(area);
        let Some(seen) = self.visible_cells(cols, rows, area) else {
            return false;
        };
        self.note_emblem(seen, area, makes_room);
        if let Some(actor) = self.actor(node) {
            self.shown.insert(actor.id);
        }
        let original = self.original(source, picture, part).map(Original::still);
        let print = original.and_then(|original| self.print(&original, whole, area));
        let look = Look::Backdrop {
            hides: true,
            is_emblem: true,
        };
        self.picture(picture, whole, area, print, |_| look);
        true
    }

    /// Notes what is in some cells before a small picture is drawn there.
    fn note_emblem(&mut self, area: Area, place: Rect, makes_room: bool) {
        let Area { cols, rows } = area;
        let places = rows.flat_map(|row| cols.clone().map(move |col| (col, row)));
        let color = |(col, row)| self.grid.background(col as i64, row as i64);
        let cells = places.map(|place| (place, color(place))).collect();
        self.emblems.push(Emblem {
            place,
            cells,
            makes_room,
        });
    }

    /// Takes the icons away that are mostly behind texts by now.
    pub(super) fn clear_torn_icons(&mut self) {
        for emblem in self.emblems.iter().filter(|emblem| emblem.makes_room) {
            self.grid.clear_torn(&emblem.cells);
        }
    }

    /// Takes the small pictures in an area away again, to make room for something that says more.
    pub(super) fn clear_emblems(&mut self, area: Rect) {
        let area = area.inflate(CELL_W, CELL_H);
        for Emblem { place, cells, .. } in &self.emblems {
            if area.union(*place) == area {
                for ((col, row), color) in cells {
                    self.grid.clear_emblem(*col, *row, *color);
                }
            }
        }
    }

    /// Draws a gradient or the colors of a picture. Each cell gets the mean color of its area.
    pub(super) fn shade(&mut self, layer: &Layer, area: Rect, cover: Cover) {
        let Some((cols, rows)) = filled_cells(area, [0.0, 0.0, 0.0, 1.0]) else {
            return;
        };
        let Some(Area { cols, rows }) = self.visible_cells(cols, rows, area) else {
            return;
        };
        let hides = cover == Cover::All && layer.hides(area);
        let filter = self.filter.clone();
        let mean = |place: Rect| {
            let [r, g, b, alpha] = layer.mean(place.intersect(area));
            filter.color([r, g, b, if hides { 1.0 } else { alpha }])
        };
        let count = cols.len() * rows.len();
        let is_even = layer.is_even_across(area) || self.shades + count > MOST_SHADES;
        if !is_even {
            self.shades += count;
        }
        if hides {
            self.grid.hide_lines(&cols, &rows);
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

    /// What gives the texts of an element their colors.
    pub(super) fn ink(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        edges: Edges,
    ) -> Option<Ink<'a>> {
        let node = self.doc.get_node(node.id)?;
        let current = style.clone_color();
        let mut layers = Vec::new();
        for part in parts(node, style, edges, true) {
            if let Some(layer) = self.layer(&part, part.area, &current) {
                layers.push((layer, part.shown));
            }
        }
        let color = match is_color_in_text(style) {
            true => background_color(style),
            false => [0.0; 4],
        };
        (color[3] > 0.0 || !layers.is_empty()).then_some(Ink { color, layers })
    }

    /// Keeps the background of an element for the texts in it, if it is only shown there.
    pub(super) fn keep_ink(&mut self, node: &Node, style: &ComputedValues, edges: Edges) {
        if is_seen_in_text(style)
            && let Some(ink) = self.ink(node, style, edges)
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

    /// Whether an element has a picture behind it that is not shown.
    pub(super) fn misses_picture(&self, node: &Node, style: &ComputedValues) -> bool {
        let mut images = style.get_background().background_image.0.iter();
        !self.backed.contains(&node.id)
            && images.any(|image| !matches!(image, Image::None | Image::Gradient(_)))
    }
}

/// The gradients and pictures of an element, from back to front. Some of them are only shown where the
/// element has text.
pub(super) fn parts<'a, 's>(
    node: &'a Node,
    style: &'s ComputedValues,
    edges: Edges,
    is_in_text: bool,
) -> impl Iterator<Item = Part<'a, 's>> {
    let background = style.get_background();
    let images = background.background_image.0.iter().enumerate().rev();
    images.filter_map(move |(index, image)| {
        let clip = of(&background.background_clip.0, index);
        if *image == Image::None || (*clip == BackgroundClip::Text) != is_in_text {
            return None;
        }
        let (image, density) = chosen(image);
        let picture = match image {
            Image::Gradient(_) => Some(&ImageData::None),
            _ => arrived(&node.element_data()?.background_images, index),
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
        let attachment = of(&background.background_attachment.0, index);
        Some(Part {
            owner: node,
            image,
            density,
            picture,
            placing,
            area: edges.origin(*of(&background.background_origin.0, index)),
            shown: edges.clip(*clip),
            is_fixed: *attachment == ImageLayerAttachment::Fixed,
        })
    })
}

/// Where a picture is that fills its place only once. The layout makes boxes a bit taller than pages want them, and a
/// picture that pages repeat starts again there.
pub(super) fn only_place(places: impl Iterator<Item = Rect>, place: Rect) -> Option<Rect> {
    const MOST: usize = 4;
    let places: Vec<_> = places.take(MOST + 1).collect();
    let seen = |whole: &Rect| whole.intersect(place).area();
    let all: f64 = places.iter().map(seen).sum();
    let largest = places
        .iter()
        .copied()
        .max_by(|a, b| seen(a).total_cmp(&seen(b)))?;
    (places.len() <= MOST && seen(&largest) > all * 0.7).then_some(largest)
}

/// Where a few small pictures are beside each other in a place, such as the stars of a rating. Nothing if they are
/// anything else, such as a pattern. They can be a bit higher than the place, which gets the height of its text.
pub(super) fn row_of(layer: &Layer, place: Rect) -> Option<Rect> {
    const MOST: usize = 12;
    const SMALLEST: f64 = CELL_W;
    const LARGEST: f64 = 2.0 * CELL_H;
    /// The layout makes boxes a bit larger than pages want them, so a picture often starts again at their end.
    const ALMOST_ONE: f64 = 1.2;
    let places: Vec<_> = layer.places(place).take(2 * MOST + 1).collect();
    let seen = |whole: &Rect| whole.intersect(place);
    let first =
        (places.iter().copied()).max_by(|a, b| seen(a).height().total_cmp(&seen(b).height()))?;
    let count = places.iter().filter(|whole| whole.y0 == first.y0).count();
    let sides = [first.width(), first.height()];
    // Only a part of one star can be left beside those that are full.
    let is_several = count > 1 && place.width() > first.width() * ALMOST_ONE;
    let is_row = (is_several || layer.is_in_line())
        && count <= MOST
        && places.len() <= 2 * MOST
        && sides.iter().all(|side| (SMALLEST..=LARGEST).contains(side))
        && seen(&first).height() > place.height() * 0.7
        && seen(&first).height() > first.height() * 0.6;
    is_row.then(|| Rect::new(place.x0, first.y0, place.x1, first.y1))
}

/// What a list in a style has for a layer. Shorter lists are repeated.
pub(super) fn of<T>(list: &[T], index: usize) -> &T {
    &list[index % list.len()]
}

/// The picture of a layer, if there already is one.
pub(super) fn arrived(loaded: &[Option<ImageResourceData>], index: usize) -> Option<&ImageData> {
    let image = &loaded.get(index)?.as_ref()?.image;
    (!matches!(image, ImageData::None)).then_some(image)
}

/// The image to show, and how dense its pixels are. Pages can offer several versions of one.
pub(super) fn chosen(image: &Image) -> (&Image, f64) {
    if let Image::ImageSet(set) = image
        && let Some(item) = set.items.get(set.selected_index)
    {
        return (&item.image, item.resolution.dppx().into());
    }
    (image, 1.0)
}

pub(super) fn natural_of(svg: &SvgImageData, density: f64) -> Natural {
    let (width, height) = (svg.intrinsic_width(), svg.intrinsic_height());
    let ratio = match (width, height) {
        (Some(width), Some(height)) => Some(width / height),
        _ => svg.viewbox_aspect_ratio(),
    };
    Natural {
        width: width.map(|width| f64::from(width) / density),
        height: height.map(|height| f64::from(height) / density),
        ratio: ratio.map(f64::from),
    }
}

/// Where all of a vector picture goes that belongs into an area. It can have another shape than that.
pub(super) fn area_of(svg: &SvgImageData, view: Rect) -> Rect {
    let to_view = svg.viewport_transform(view.width() as f32, view.height() as f32);
    let corner = view.origin() + Vec2::new(to_view.tx.into(), to_view.ty.into());
    let size = natural_size(svg);
    let size = Size::new(
        size.width * f64::from(to_view.sx),
        size.height * f64::from(to_view.sy),
    );
    Rect::from_origin_size(corner, size)
}

/// The screens in which the user sees an area. What stays in the window while the page moves looks as if it
/// were in each of them. A small area is in the middle of one.
fn screens(doc: &BaseDocument, area: Rect) -> impl Iterator<Item = Rect> {
    let (width, height) = doc.viewport().window_size;
    let height = f64::from(height).max(CELL_H);
    let count = (area.height() / height).ceil().max(1.0);
    let top = match count {
        1.0 => area.center().y - height / 2.0,
        _ => area.y0,
    };
    (0..count as usize).map(move |index| {
        let top = top + index as f64 * height;
        Rect::new(0.0, top, width.into(), top + height)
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
pub(super) fn cell_at(col: i64, row: i64) -> Rect {
    let (x, y) = (col as f64 * CELL_W, row as f64 * CELL_H);
    Rect::new(x, y, x + CELL_W, y + CELL_H)
}
