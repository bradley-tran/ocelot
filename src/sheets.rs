//! Tells drawings on a light sheet, such as charts and sketches, from other pictures.
//!
//! When a page is made dark, such a sheet becomes dark with it, and its lines and words become light. A photo would
//! look like a negative then, and many phones could not read a code.

use std::collections::HashMap;

use resvg::tiny_skia::Pixmap;

use crate::colors::darkened;
use crate::grid::Rgb;

/// How many pixels of a drawing are looked at, more or less. That is enough to know what most of it is like.
const SAMPLES: usize = 1 << 16;
/// How much of it has to have the color of the sheet, from 0 to 1. The second one is for drawings that were a sheet
/// before, or they would change all the time while somebody draws.
const LEAST_SHEET: [f32; 2] = [0.5, 0.35];
/// How much of it can be a photo, in the same way.
const MOST_PHOTO: [f32; 2] = [0.02, 0.05];

/// Whether this is a sheet that can become dark. `ground` is what is behind it, and `was` tells whether it was one
/// before.
pub fn is_sheet(picture: &Pixmap, ground: Rgb, was: bool) -> bool {
    let look = Sight { picture, ground };
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let step = (width * height).div_ceil(SAMPLES).isqrt().max(1);
    let places = || {
        (step / 2..height)
            .step_by(step)
            .flat_map(|y| (step / 2..width).step_by(step).map(move |x| (x, y)))
    };
    let mut counts: HashMap<[u8; 3], (usize, Rgb)> = HashMap::new();
    let mut all = 0;
    for (x, y) in places() {
        let color = look.color(x, y);
        counts.entry(rough(color)).or_insert((0, color)).0 += 1;
        all += 1;
    }
    let mut counts: Vec<_> = counts.into_values().collect();
    counts.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    let share = |count: usize| count as f32 / all as f32;
    let index = usize::from(was);
    let is_light = |(_, color): &&(usize, Rgb)| darkened(*color) != *color;
    let Some((count, sheet)) = counts.iter().find(is_light).copied() else {
        return false;
    };
    if share(count) < LEAST_SHEET[index] {
        return false;
    }
    // Photos are uneven in all directions. What is filled is even, and next to a line there is the sheet.
    let is_noise = |(x, y): &(usize, usize)| {
        const NEAR: usize = 1;
        const FAR: usize = 4;
        let (x, y) = (*x, *y);
        if x < FAR || y < FAR || x + FAR >= width || y + FAR >= height {
            return false;
        }
        let own = look.color(x, y);
        let around = |reach: usize| {
            let places = [
                (x - reach, y),
                (x + reach, y),
                (x, y - reach),
                (x, y + reach),
            ];
            places.map(|(x, y)| look.color(x, y))
        };
        let is_off = |color: Rgb| rough(color) != rough(sheet);
        is_off(own)
            && around(NEAR).iter().filter(|color| **color != own).count() >= 3
            && around(FAR).iter().all(|color| is_off(*color))
    };
    let noise = places().filter(is_noise).count();
    let has_two_colors = || share(counts.iter().take(2).map(|(count, _)| count).sum()) > 0.95;
    share(noise) <= MOST_PHOTO[index] && !(has_two_colors() && look.is_code(sheet))
}

/// Colors that nobody can tell apart are the same here.
fn rough(color: Rgb) -> [u8; 3] {
    color.map(|part| part >> 3)
}

/// A picture with something behind it.
struct Sight<'a> {
    picture: &'a Pixmap,
    ground: Rgb,
}

impl Sight<'_> {
    fn color(&self, x: usize, y: usize) -> Rgb {
        let pixels = self.picture.pixels();
        let Some(pixel) = pixels.get(y * self.picture.width() as usize + x) else {
            return self.ground;
        };
        // Red, green and blue are already multiplied by alpha.
        let clear = 255 - u32::from(pixel.alpha());
        let parts = [pixel.red(), pixel.green(), pixel.blue()];
        std::array::from_fn(|part| {
            let ground = (u32::from(self.ground[part]) * clear + 127) / 255;
            (u32::from(parts[part]) + ground).min(255) as u8
        })
    }

    /// Whether this has the corners of a QR code. A line through the middle of them is dark, light, dark, light and
    /// dark, and the one in the middle is three times as long. The upper two are next to each other.
    fn is_code(&self, sheet: Rgb) -> bool {
        const PARTS: [f32; 5] = [1.0, 1.0, 3.0, 1.0, 1.0];
        /// Each row of blocks has several rows of pixels, so there is more than one like this.
        const LEAST_ROWS: usize = 2;
        let (width, height) = (
            self.picture.width() as usize,
            self.picture.height() as usize,
        );
        let is_corner = |runs: &[(bool, usize)]| {
            let length: usize = runs.iter().map(|(_, length)| length).sum();
            let block = length as f32 / PARTS.iter().sum::<f32>();
            let mut parts = runs.iter().zip(PARTS);
            runs[0].0
                && parts.all(|((_, length), part)| {
                    (*length as f32 - part * block).abs() <= (block * 0.5).max(0.5)
                })
        };
        let step = (height / 200).max(1);
        let has_corners = |y: &usize| {
            let mut runs: Vec<(bool, usize)> = Vec::new();
            for x in 0..width {
                let is_dark = rough(self.color(x, *y)) != rough(sheet);
                match runs.last_mut() {
                    Some((last, length)) if *last == is_dark => *length += 1,
                    _ => runs.push((is_dark, 1)),
                }
            }
            let parts = runs.windows(PARTS.len());
            parts.filter(|runs| is_corner(runs)).count() >= 2
        };
        let rows = (0..height).step_by(step).filter(has_corners);
        rows.take(LEAST_ROWS).count() == LEAST_ROWS
    }
}

#[cfg(test)]
mod tests {
    use resvg::tiny_skia::{Color, Paint, PathBuilder, Rect, Stroke, Transform};

    use super::*;

    const WHITE: Rgb = [255; 3];

    fn paper() -> Pixmap {
        let mut picture = Pixmap::new(300, 200).unwrap();
        picture.fill(Color::WHITE);
        picture
    }

    fn paint([r, g, b]: Rgb) -> Paint<'static> {
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, 255);
        paint
    }

    fn fill(picture: &mut Pixmap, place: [f32; 4], color: Rgb) {
        let [x, y, width, height] = place;
        let place = Rect::from_xywh(x, y, width, height).unwrap();
        picture.fill_rect(place, &paint(color), Transform::identity(), None);
    }

    /// Lines in all directions, as in a sketch.
    fn sketch(picture: &mut Pixmap) {
        for index in 0..12 {
            let mut path = PathBuilder::new();
            path.move_to(10.0, 10.0 + index as f32 * 15.0);
            path.quad_to(
                150.0,
                index as f32 * 40.0,
                290.0,
                190.0 - index as f32 * 12.0,
            );
            let stroke = Stroke {
                width: 2.0,
                ..Stroke::default()
            };
            let path = path.finish().unwrap();
            picture.stroke_path(&path, &paint([30; 3]), &stroke, Transform::identity(), None);
        }
    }

    /// Fills an area with what a camera would see.
    fn photo(picture: &mut Pixmap, width: usize, height: usize) {
        let all = picture.width() as usize;
        let mut seed = 7_u32;
        for y in 0..height {
            for x in 0..width {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (seed >> 16) as usize % 12;
                let parts = [x / 2 + noise, y / 2 + 40 + noise, 90 + noise];
                let start = (y * all + x) * 4;
                for (part, value) in parts.iter().enumerate() {
                    picture.data_mut()[start + part] = (*value).min(255) as u8;
                }
            }
        }
    }

    #[test]
    fn charts_and_sketches_are_sheets() {
        let mut picture = paper();
        assert!(is_sheet(&picture, WHITE, false));
        sketch(&mut picture);
        assert!(is_sheet(&picture, WHITE, false));
        let colors = [[220, 50, 40], [40, 90, 220], [30, 160, 70]];
        for (index, color) in colors.into_iter().enumerate() {
            let height = 60.0 + index as f32 * 30.0;
            fill(
                &mut picture,
                [20.0 + index as f32 * 60.0, 200.0 - height, 50.0, height],
                color,
            );
        }
        assert!(is_sheet(&picture, WHITE, false));
        // Many charts have no color of their own behind them.
        let mut picture = Pixmap::new(300, 200).unwrap();
        sketch(&mut picture);
        assert!(is_sheet(&picture, WHITE, false));
        assert!(!is_sheet(&picture, [30; 3], false));
    }

    #[test]
    fn photos_and_dark_drawings_are_none() {
        let mut picture = paper();
        photo(&mut picture, 300, 200);
        assert!(!is_sheet(&picture, WHITE, false));
        // One on a sheet would look wrong as well.
        let mut picture = paper();
        sketch(&mut picture);
        photo(&mut picture, 90, 70);
        assert!(!is_sheet(&picture, WHITE, false) && !is_sheet(&picture, WHITE, true));
        for color in [[20, 20, 30], [40, 90, 220]] {
            let mut picture = paper();
            fill(&mut picture, [0.0, 0.0, 300.0, 200.0], color);
            sketch(&mut picture);
            assert!(!is_sheet(&picture, WHITE, false));
        }
    }

    #[test]
    fn a_sheet_can_get_fuller_before_it_changes() {
        let mut picture = paper();
        fill(&mut picture, [0.0, 0.0, 180.0, 200.0], [220, 50, 40]);
        assert!(!is_sheet(&picture, WHITE, false) && is_sheet(&picture, WHITE, true));
        fill(&mut picture, [0.0, 0.0, 220.0, 200.0], [220, 50, 40]);
        assert!(!is_sheet(&picture, WHITE, true));
    }

    #[test]
    fn codes_for_phones_stay_as_they_are() {
        // The smallest kind has 21 blocks on each side, and four empty ones around it.
        let draw = |block: usize, has_corners: bool| {
            let side = (29 * block) as u32;
            let mut picture = Pixmap::new(side, side).unwrap();
            picture.fill(Color::WHITE);
            let mut dark = |x: usize, y: usize, size: usize, color: Rgb| {
                let place = [x + 4, y + 4, size, size].map(|it| (it * block) as f32);
                fill(&mut picture, place, color);
            };
            for (x, y) in (0..21).flat_map(|y| (0..21).map(move |x| (x, y))) {
                if (x * 7 + y * 13 + x * y) % 5 < 2 {
                    dark(x, y, 1, [0; 3]);
                }
            }
            for (x, y) in [(0, 0), (14, 0), (0, 14)]
                .into_iter()
                .filter(|_| has_corners)
            {
                // There is an empty line around each of them.
                dark(x.max(1) - 1, y.max(1) - 1, 8, WHITE);
                dark(x, y, 7, [0; 3]);
                dark(x + 1, y + 1, 5, WHITE);
                dark(x + 2, y + 2, 3, [0; 3]);
            }
            picture
        };
        for block in [1, 4, 9] {
            assert!(!is_sheet(&draw(block, true), WHITE, false), "{block}");
        }
        assert!(is_sheet(&draw(4, false), WHITE, false));
    }
}
