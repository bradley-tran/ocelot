//! Finds out which parts of an element can be seen. Pages cut the shapes of icons out of a color like this, and
//! let the ends of something fade.

use std::ops::Range;
use std::sync::Arc;

use blitz_dom::node::{ImageData, NodeData, RasterImageData};
use blitz_dom::{CopyStyleGetters, Node};
use kurbo::{Point, Rect, Size};
use style::properties::ComputedValues;
use style::values::computed::Image;
use style::values::specified::svg::{MaskComposite, MaskMode};

use super::backdrops::{
    Edges, LARGEST_EMBLEM, MOST_SHADES, Part, SMALLEST_ICON, arrived, cell_at, chosen,
    color_behind, has_picture, of, only_place, parts, row_of,
};
use super::{Area, Painter, cells, is_picture};
use crate::cell_font::CELL_H;
use crate::colors::Behind;
use crate::dom::shown_inside;
use crate::grid::{Mask, Purpose, Share};
use crate::layer::{Layer, Placing};
use crate::picture::{BLOCKS, Picture};
use crate::prints::Source;

/// How many pixels an icon gets for each of the page, along a side. Terminals have more for their cells than
/// pages expect.
const SHARPNESS: f64 = 3.0;

/// A small picture that a page has cut out of a color.
pub(super) struct CutIcon {
    image: RasterImageData,
    /// Where all of it goes, and the cells that it is in.
    place: (Rect, Rect),
}

impl CutIcon {
    /// A row of small pictures. It ends where its cells do, because another part of the row can be beside it. What is
    /// empty above and below them would only make them smaller.
    pub(super) fn row(image: RasterImageData, area: Rect) -> Self {
        let line = image.width as usize * 4;
        let has_color = |line: &[u8]| line.iter().skip(3).step_by(4).any(|alpha| *alpha > 0);
        let lines = || image.data.as_ref().as_ref().chunks_exact(line);
        let top = lines().take_while(|line| !has_color(line)).count();
        let bottom = lines().rev().take_while(|line| !has_color(line)).count();
        // Both sides lose the same, so the parts of a star meet.
        let edge = top.min(bottom).min(image.height as usize / 2);
        let rest = image.height as usize - 2 * edge;
        let pixels = lines().skip(edge).take(rest).flatten().copied().collect();
        let image = RasterImageData::new(image.width, rest as u32, Arc::new(pixels));
        let height = (f64::from(image.height) / SHARPNESS).min(area.height());
        let whole = Rect::from_center_size(area.center(), (area.width(), height));
        Self {
            image,
            place: (whole, area),
        }
    }
}

/// Draws a small part of the page with more pixels than it has there. Nothing if it is empty. What starts again after a
/// `period` is only worked out once.
pub(super) fn drawn_in(
    place: Rect,
    period: Option<f64>,
    color_of: impl Fn(Rect) -> [f32; 4],
) -> Option<RasterImageData> {
    let (width, height) = (place.width() * SHARPNESS, place.height() * SHARPNESS);
    let (width, height) = (width.ceil() as u32, height.ceil() as u32);
    let step = Size::new(
        place.width() / f64::from(width),
        place.height() / f64::from(height),
    );
    let period = period.and_then(|period| {
        let count = period / step.width;
        let is_whole = count >= 1.0 && (count - count.round()).abs() < 0.1;
        is_whole.then(|| count.round() as u32)
    });
    let mut pixels: Vec<u8> = Vec::with_capacity((width * height) as usize * 4);
    for y in 0..height {
        for x in 0..width {
            if let Some(period) = period.filter(|period| x >= *period) {
                let start = pixels.len() - period as usize * 4;
                pixels.extend_from_within(start..start + 4);
                continue;
            }
            let corner = Point::new(f64::from(x) * step.width, f64::from(y) * step.height);
            let pixel = Rect::from_origin_size(place.origin() + corner.to_vec2(), step);
            let color = color_of(pixel).map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
            pixels.extend(color);
        }
    }
    let is_empty = pixels.iter().skip(3).step_by(4).all(|alpha| *alpha == 0);
    (!is_empty).then(|| RasterImageData::new(width, height, Arc::new(pixels)))
}

/// One of the pictures or gradients that make a mask.
struct Cut<'a, 's> {
    /// Nothing if it hides everything.
    part: Option<Part<'a, 's>>,
    /// Whether light colors let more through than dark ones.
    by_light: bool,
    /// What it does with those behind it.
    composite: MaskComposite,
}

impl Cut<'_, '_> {
    /// How much a color lets through that is already multiplied by its alpha.
    fn share(&self, [r, g, b, alpha]: [f32; 4]) -> f32 {
        if self.by_light {
            0.2125 * r + 0.7154 * g + 0.0721 * b
        } else {
            alpha
        }
    }

    fn combine(&self, share: f32, behind: f32) -> f32 {
        match self.composite {
            MaskComposite::Add => share + behind * (1.0 - share),
            MaskComposite::Subtract => share * (1.0 - behind),
            MaskComposite::Intersect => share * behind,
            MaskComposite::Exclude => share * (1.0 - behind) + behind * (1.0 - share),
        }
    }
}

impl<'a> Painter<'a> {
    /// Whether a mask hides nothing at all. Many pages have one of a single color, which only tells Safari to cut off
    /// round corners.
    pub(super) fn is_idle_mask(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        edges: Edges,
    ) -> bool {
        let node = self.doc.get_node(node.id);
        let Some(cuts) = node.and_then(|node| cuts(node, style, edges)) else {
            return false;
        };
        let current = style.clone_color();
        cuts.iter().all(|cut| {
            let Some(part) = cut.part.as_ref().filter(|part| part.is_gradient()) else {
                return false;
            };
            !cut.by_light
                && matches!(cut.composite, MaskComposite::Add)
                && part.shown.intersect(edges.border) == edges.border
                && self
                    .layer(part, part.area, &current)
                    .is_some_and(|layer| layer.hides(edges.border))
        })
    }

    /// What the mask of an element leaves of it. Nothing if it has none, if that is not known yet, or if
    /// nobody would recognize it.
    pub(super) fn mask(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        edges: Edges,
        clip: Rect,
    ) -> Option<Mask> {
        let node = self.doc.get_node(node.id)?;
        let place = edges.border.intersect(clip);
        let (cols, rows) = cells(place);
        let area = self.visible_cells(cols, rows, place)?;
        let cuts = cuts(node, style, edges)?;
        let current = style.clone_color();
        let mut layers = Vec::new();
        for cut in &cuts {
            let layer = |part: &Part<'a, '_>| self.layer(part, part.area, &current);
            layers.push((cut, cut.part.as_ref().and_then(layer)));
        }
        // Pictures show nothing in other places than their own. Gradients are not there to be recognized.
        let places = layers.iter().filter_map(|(cut, layer)| {
            let part = cut.part.as_ref().filter(|part| !part.is_gradient())?;
            Some(layer.as_ref()?.reach(place.intersect(part.shown)))
        });
        let pictures = places.reduce(|a, b| a.union(b));
        let (seen, least) = match pictures {
            Some(_) if !self.ground.has_backdrops => return None,
            Some(seen) => (seen, SMALLEST_ICON),
            None => (place, Size::new(SMALLEST_ICON.width, CELL_H)),
        };
        if seen.width() < least.width || seen.height() < least.height {
            return None;
        }
        let has_shape = layers
            .iter()
            .any(|(_, layer)| layer.as_ref().is_some_and(|it| it.picture().is_some()));
        let purpose = if has_shape && seen.height() < LARGEST_EMBLEM {
            Purpose::Shape(Behind::Emblem)
        } else if has_shape {
            Purpose::Shape(Behind::Picture)
        } else if !self.has_content(node, style) {
            Purpose::Hint
        } else {
            Purpose::Fade
        };

        let count = area.cols.len() * area.rows.len();
        let is_even = self.shades + count > MOST_SHADES
            || layers.iter().all(|(cut, layer)| {
                let shown = cut.part.as_ref().map_or(place, |part| part.shown);
                let is_whole = shown.x0 <= place.x0 && shown.x1 >= place.x1;
                (layer.as_ref()).is_none_or(|layer| is_whole && layer.is_even_across(place))
            });
        if !is_even {
            self.shades += count;
        }
        let mut shares: Option<Vec<Share>> = None;
        for (cut, layer) in &layers {
            let own = cut.shares(layer.as_ref(), place, &area, is_even);
            let Some(shares) = &mut shares else {
                shares = Some(own);
                continue;
            };
            for (share, own) in shares.iter_mut().flatten().zip(own.iter().flatten()) {
                *share = cut.combine(*own, *share);
            }
        }
        Mask::new(area.cols, area.rows, shares?, purpose)
    }

    /// What a mask leaves of an element without content, if that is as small as an icon and the terminal can draw it
    /// itself.
    pub(super) fn cut_icon(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        edges: Edges,
        clip: Rect,
    ) -> Option<CutIcon> {
        if !self.ground.has_prints || self.has_words(node) {
            return None;
        }
        let node = self.doc.get_node(node.id)?;
        let cuts = cuts(node, style, edges)?;
        let current = style.clone_color();
        let mut layers = Vec::new();
        let mut seen: Option<Rect> = None;
        let mut is_row = false;
        for cut in &cuts {
            let part = cut.part.as_ref();
            let mut layer = part.and_then(|part| self.layer(part, part.area, &current));
            if let Some(part) = part.filter(|part| !part.is_gradient())
                && let Some(found) = layer.take()
            {
                let area = edges.border.intersect(part.shown);
                let (found, place) = if let Some(row) = row_of(&found, area) {
                    is_row = true;
                    (found.with_shapes(), row)
                } else {
                    let found = match only_place(found.places(area), area) {
                        Some(whole) => found.only_in(whole),
                        None => found,
                    };
                    let place = found.reach(area);
                    (found, place)
                };
                seen = Some(seen.map_or(place, |seen| seen.union(place)));
                layer = Some(found);
            }
            layers.push((cut, layer));
        }
        let seen = seen?;
        let (place, area) = match is_row {
            true => (seen, self.place_row(seen, clip)?),
            false => self.place_icon(seen.size(), seen, seen, clip)?,
        };

        let mut behind = Vec::new();
        for part in parts(node, style, edges, false) {
            behind.extend(self.layer(&part, part.area, &current));
        }
        let color = color_behind(style);
        let color_of = |pixel: Rect| {
            let mut share = None;
            for (cut, layer) in &layers {
                let parts = cut.part.as_ref().zip(layer.as_ref());
                let own = match parts {
                    Some((part, layer)) if is_row || part.shown.contains(pixel.center()) => {
                        let [r, g, b, alpha] = layer.mean(pixel);
                        cut.share([r * alpha, g * alpha, b * alpha, alpha])
                    }
                    _ => 0.0,
                };
                share = Some(share.map_or(own, |behind| cut.combine(own, behind)));
            }
            let layers = behind.iter();
            let [r, g, b, alpha] =
                layers.fold(color, |color, layer| over(layer.mean(pixel), color));
            [r, g, b, alpha.clamp(0.0, 1.0) * share.unwrap_or(0.0)]
        };
        // Scripts often load the picture later, and choose the color.
        let period = match &layers[..] {
            [(_, Some(layer))] if is_row && behind.is_empty() => layer.period(),
            _ => None,
        };
        let image = drawn_in(seen, period, color_of)?;
        Some(match is_row {
            true => CutIcon::row(image, area),
            false => CutIcon {
                image,
                place: (place, area),
            },
        })
    }

    /// Draws such an icon.
    pub(super) fn cut_out_icon(&mut self, node: &Node, icon: CutIcon) {
        let CutIcon { image, place } = icon;
        let source = Source::Shape(image.clone());
        self.icon(node, &Picture::from_raster(&image), source, place, true);
    }

    /// Whether there are texts or pictures in an element.
    pub(super) fn has_words(&self, node: &Node) -> bool {
        let is_content = |node: &Node| match &node.data {
            NodeData::Text(text) => !text.content.trim().is_empty(),
            _ => is_picture(node),
        };
        is_content(node) || shown_inside(self.doc, node.id).any(is_content)
    }

    /// Whether an element has more to show than a color.
    fn has_content(&self, node: &Node, style: &ComputedValues) -> bool {
        has_picture(style) || self.has_words(node)
    }
}

impl Cut<'_, '_> {
    /// How much it lets through in each cell of an area, or in each row if all cells of a row are the same.
    fn shares(&self, layer: Option<&Layer>, place: Rect, area: &Area, is_even: bool) -> Vec<Share> {
        let width = if is_even { 1 } else { area.cols.len() };
        let mut shares = vec![[0.0; BLOCKS]; width * area.rows.len()];
        let (Some(layer), Some(part)) = (layer, &self.part) else {
            return shares;
        };
        let shown = part.shown.intersect(place);
        if let Some(picture) = layer.picture().filter(|_| !is_even) {
            for whole in layer.places(shown) {
                let place = picture.placement(whole, whole.intersect(shown), cells);
                let within = |range: &Range<usize>, own: &Range<i64>| {
                    (range.start as i64).max(own.start)..(range.end as i64).min(own.end)
                };
                let rows = within(&area.rows, &place.rows);
                if rows.is_empty() {
                    continue;
                }
                let blocks_at = picture.blocks_in(&place, rows.clone());
                for row in rows {
                    for col in within(&area.cols, &place.cols) {
                        let index = (row as usize - area.rows.start) * width;
                        shares[index + col as usize - area.cols.start] =
                            blocks_at(col, row).map(|[r, g, b, alpha]| {
                                self.share([r / 255.0, g / 255.0, b / 255.0, alpha])
                                    .min(1.0)
                            });
                    }
                }
            }
            return shares;
        }
        for (index, share) in shares.iter_mut().enumerate() {
            let row = (area.rows.start + index / width) as i64;
            let col = (area.cols.start + index % width) as i64;
            let mut cell = cell_at(col, row);
            if is_even {
                (cell.x0, cell.x1) = (place.x0, place.x1);
            }
            let cell = cell.intersect(place);
            let seen = cell.intersect(shown);
            if seen.area() > 0.0 {
                let [r, g, b, alpha] = layer.mean(seen);
                let color = [r * alpha, g * alpha, b * alpha, alpha];
                *share = [self.share(color) * (seen.area() / cell.area()) as f32; BLOCKS];
            }
        }
        shares
    }
}

/// A color in front of another one. Both are not multiplied by their alpha, which comes last.
fn over([r, g, b, alpha]: [f32; 4], behind: [f32; 4]) -> [f32; 4] {
    let rest = behind[3] * (1.0 - alpha);
    let whole = alpha + rest;
    if whole <= 0.0 {
        return [0.0; 4];
    }
    let mixed = |own: f32, behind: f32| (own * alpha + behind * rest) / whole;
    [
        mixed(r, behind[0]),
        mixed(g, behind[1]),
        mixed(b, behind[2]),
        whole,
    ]
}

/// What the mask of an element consists of, from back to front. Nothing if a part of it has not arrived.
fn cuts<'a, 's>(
    node: &'a Node,
    style: &'s ComputedValues,
    edges: Edges,
) -> Option<Vec<Cut<'a, 's>>> {
    let svg = style.get_svg();
    let loaded = &node.element_data()?.mask_images;
    let images = svg.mask_image.0.iter().enumerate().rev();
    let cuts = images.map(|(index, image)| {
        let (image, density) = chosen(image);
        let part = match image {
            Image::None => None,
            _ => {
                let repeat = of(&svg.mask_repeat.0, index);
                Some(Part {
                    owner: node,
                    image,
                    density,
                    picture: Some(match image {
                        Image::Gradient(_) => &ImageData::None,
                        _ => arrived(loaded, index)?,
                    }),
                    placing: Placing {
                        size: of(&svg.mask_size.0, index),
                        position: (
                            of(&svg.mask_position_x.0, index),
                            of(&svg.mask_position_y.0, index),
                        ),
                        repeat: (repeat.0, repeat.1),
                    },
                    area: edges.origin(*of(&svg.mask_origin.0, index)),
                    shown: edges.clip(*of(&svg.mask_clip.0, index)),
                    is_fixed: false,
                })
            }
        };
        Some(Cut {
            part,
            by_light: *of(&svg.mask_mode.0, index) == MaskMode::Luminance,
            composite: *of(&svg.mask_composite.0, index),
        })
    });
    cuts.collect()
}
