//! Finds out which parts of an element can be seen. Pages cut the shapes of icons out of a color like this, and
//! let the ends of something fade.

use std::ops::Range;

use blitz_dom::node::{ImageData, NodeData};
use blitz_dom::{CopyStyleGetters, Node};
use kurbo::{Rect, Size};
use style::properties::ComputedValues;
use style::values::computed::Image;
use style::values::specified::svg::{MaskComposite, MaskMode};

use super::backdrops::{
    Edges, LARGEST_EMBLEM, MOST_SHADES, Part, SMALLEST_ICON, arrived, cell_at, chosen, has_picture,
    of,
};
use super::{Area, Painter, cells, is_picture};
use crate::cell_font::CELL_H;
use crate::colors::Behind;
use crate::dom::shown_inside;
use crate::grid::{Mask, Purpose, Share};
use crate::layer::{Layer, Placing};
use crate::picture::BLOCKS;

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

    /// Whether an element has more to show than a color.
    fn has_content(&self, node: &Node, style: &ComputedValues) -> bool {
        let is_content = |node: &Node| match &node.data {
            NodeData::Text(text) => !text.content.trim().is_empty(),
            _ => is_picture(node),
        };
        has_picture(style) || is_content(node) || shown_inside(self.doc, node.id).any(is_content)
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
