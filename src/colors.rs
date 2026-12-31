//! Keeps text readable whose color is made for something that looks different here.
//!
//! Pages choose the color of a text for what they have behind it. The pictures in their styles are not shown
//! here, so white text can end up on a white page.

use serde::{Deserialize, Serialize};

use crate::grid::{Rgb, blend, mix};

/// How different a text has to be from what is behind it. The same color would be 1.
const LEAST_CONTRAST: f32 = 1.5;
/// The same where the page has a picture that is not shown, so that its colors say little.
const LEAST_WITHOUT_PICTURE: f32 = 2.0;
/// The same on a picture. Its parts have different colors, which makes it harder to read.
const LEAST_ON_PICTURE: f32 = 3.0;
/// In how many steps a color gets darker or lighter.
const STEPS: u8 = 10;

const BLACK: Rgb = [0; 3];
const WHITE: Rgb = [255; 3];

/// What a page has behind the text of a cell.
#[derive(Clone, Copy, PartialEq, Default, Debug, Serialize, Deserialize)]
pub enum Behind {
    #[default]
    Color,
    /// A color gradient.
    Shades,
    /// A picture that is not shown.
    Missing,
    Picture,
    /// A picture on a light ground, such as a chart. It becomes dark when the page does, see `sheets.rs`.
    Sheet,
    /// A small picture, such as a logo. Words say more than what can be seen of it.
    Emblem,
    /// A color that lets through a picture behind it.
    Veil,
}

impl Behind {
    /// The colors of a text and of what is behind it, so that the text can be read.
    pub fn set_apart(self, text: Rgb, under: Rgb) -> (Rgb, Rgb) {
        match self {
            Self::Color | Self::Shades => (text, under),
            Self::Missing if contrast(text, under) >= LEAST_WITHOUT_PICTURE => (text, under),
            Self::Missing => (plain_on(under), under),
            // Lines of the same text would have different colors if the text changed here.
            Self::Picture | Self::Sheet | Self::Emblem | Self::Veil => {
                (text, move_away(under, text, LEAST_ON_PICTURE))
            }
        }
    }

    /// The color that has to lie over a picture with these colors, so that a text can be read there. The last value
    /// is alpha. Nothing if the text can be read already.
    pub fn veil(self, text: Rgb, colors: &[Rgb]) -> Option<[f32; 4]> {
        if !self.makes_room() {
            return None;
        }
        cover_for(colors, text, LEAST_ON_PICTURE)
    }

    pub fn is_picture(self) -> bool {
        matches!(self, Self::Picture | Self::Sheet | Self::Emblem)
    }

    /// Whether the colors can be different in each cell although they belong together.
    pub fn is_uneven(self) -> bool {
        self == Self::Shades || self.makes_room()
    }

    /// Whether this changes behind texts, so that they can keep their color.
    pub fn makes_room(self) -> bool {
        self == Self::Veil || self.is_picture()
    }
}

/// The color for a text of the given color, so that it can be read in front of another one.
pub fn readable(color: [f32; 4], under: Rgb) -> Rgb {
    let color = blend(color, under);
    if is_readable(color, under) {
        color
    } else {
        plain_on(under)
    }
}

/// Whether a text can be told apart from what is behind it.
pub fn is_readable(text: Rgb, under: Rgb) -> bool {
    contrast(text, under) >= LEAST_CONTRAST
}

/// Whether white is easier to read on a color than black.
pub fn is_dark(under: Rgb) -> bool {
    plain_on(under) == WHITE
}

/// Black or white, whichever is easier to read on a color.
pub fn plain_on(under: Rgb) -> Rgb {
    if contrast(BLACK, under) > contrast(WHITE, under) {
        BLACK
    } else {
        WHITE
    }
}

/// A darker or lighter color for a text, if it could not be read otherwise. Unlike [`readable`], this is also
/// for texts whose letters have different colors.
pub fn stand_out(text: Rgb, under: Rgb) -> Rgb {
    move_away(text, under, LEAST_WITHOUT_PICTURE)
}

/// The color of a text that lets through what is behind it, so that it can still be read. `full` has the colors
/// of the text and of what is behind it without that. A text that nobody could read there stays like that.
pub fn stay_apart([full, behind]: [Rgb; 2], [text, under]: [Rgb; 2]) -> Rgb {
    let least = contrast(full, behind).min(LEAST_ON_PICTURE);
    let mut steps = (0..=STEPS).map(|step| mix(full, text, f32::from(step) / f32::from(STEPS)));
    let own = steps.find(|color| contrast(*color, under) >= least);
    own.unwrap_or_else(|| move_away(text, under, least))
}

/// A darker or lighter color, if the given one is too much like another one.
fn move_away(color: Rgb, from: Rgb, least: f32) -> Rgb {
    cover_for(&[color], from, least).map_or(color, |cover| blend(cover, color))
}

/// How much black or white has to lie over some colors, if one of them is too much like another color. The last
/// value is alpha.
fn cover_for(colors: &[Rgb], from: Rgb, least: f32) -> Option<[f32; 4]> {
    let is_enough = |color: Rgb| contrast(color, from) >= least;
    if colors.iter().all(|color| is_enough(*color)) {
        return None;
    }
    let all: f32 = colors.iter().map(|color| brightness(*color)).sum();
    let (near, far) = if brightness(from) * colors.len() as f32 > all {
        (BLACK, WHITE)
    } else {
        (WHITE, BLACK)
    };
    let end = if contrast(near, from) >= LEAST_WITHOUT_PICTURE {
        near
    } else {
        far
    };
    let [r, g, b] = end.map(|value| f32::from(value) / 255.0);
    let mut steps = (1..STEPS).map(|step| [r, g, b, f32::from(step) / f32::from(STEPS)]);
    let cover = steps.find(|cover| colors.iter().all(|color| is_enough(blend(*cover, *color))));
    Some(cover.unwrap_or([r, g, b, 1.0]))
}

/// Backgrounds that are lighter than this are for dark texts, from 0 to 1.
const LIGHT: f32 = 0.72;
/// What black and white become when a page is made dark. Pure ones would be too strong for longer texts.
const DARKEST: f32 = 0.235;
const LIGHTEST: f32 = 0.93;
/// The least contrast of a small text according to the rules for accessible pages.
const LEAST_FOR_TEXTS: f32 = 4.5;

/// The color of a background on a page that is made dark. What is dark already stays, and so does what has
/// a strong color, like most buttons. All of these have a text that fits.
pub fn darkened(under: Rgb) -> Rgb {
    let [lightness, ..] = to_lab(under);
    if lightness > LIGHT {
        turned(under)
    } else {
        under
    }
}

/// Whether nobody could make out a color on a page that is made dark.
pub fn fades_in_the_dark(color: Rgb) -> bool {
    const LEAST: f32 = 1.8;
    contrast(color, darkened(WHITE)) < LEAST
}

/// Whether a text would be harder to read if what is behind it became another color.
pub fn fades_on(text: Rgb, under: Rgb, new: Rgb) -> bool {
    contrast(text, new) < contrast(text, under).min(LEAST_ON_PICTURE)
}

/// The colors of a text, or a line, and of what is behind it on a page that is made dark. The text can be read as
/// well as before.
pub fn darkened_text(text: Rgb, under: Rgb) -> (Rgb, Rgb) {
    let new = darkened(under);
    if new == under {
        return (text, under);
    }
    (text_on(text, under, new), new)
}

/// The color of a text if what is behind it changes from `under` to `new`. It can be read as well as before.
pub fn text_on(text: Rgb, under: Rgb, new: Rgb) -> Rgb {
    let least = contrast(text, under).min(LEAST_FOR_TEXTS);
    move_away(turned(text), new, least)
}

/// Makes a dark color light and the other way around. It stays the same kind of color, such as blue.
fn turned(color: Rgb) -> Rgb {
    let [lightness, a, b] = to_lab(color);
    let lightness = LIGHTEST - (LIGHTEST - DARKEST) * lightness;
    // Not every light blue is as strong as a dark one can be.
    let mut strengths = (0..=STEPS).map(|step| 1.0 - f32::from(step) / f32::from(STEPS));
    let found = strengths.find_map(|share| from_lab([lightness, a * share, b * share]));
    found.unwrap_or(color)
}

/// A color as Oklab has it: how light it is, from 0 to 1, and how far it is from gray in two directions. Unlike
/// in other systems, colors that are equally light there also look like that.
fn to_lab(color: Rgb) -> [f32; 3] {
    let [r, g, b] = color.map(|value| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Nothing if no screen can show such a color.
fn from_lab([lightness, a, b]: [f32; 3]) -> Option<Rgb> {
    const TOLERANCE: f32 = 0.002;
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let color = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ];
    let can_be = |value: &f32| (-TOLERANCE..=1.0 + TOLERANCE).contains(value);
    color.iter().all(can_be).then(|| {
        color.map(|value| {
            let value = value.clamp(0.0, 1.0);
            let value = if value <= 0.003_130_8 {
                value * 12.92
            } else {
                1.055 * value.powf(1.0 / 2.4) - 0.055
            };
            (value * 255.0).round() as u8
        })
    })
}

/// How different two colors are for the eye, from 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (brightness(a), brightness(b));
    (a / b).max(b / a)
}

fn brightness(color: Rgb) -> f32 {
    let [r, g, b] = color.map(|value| (f32::from(value) / 255.0).powf(2.2));
    0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAY: Rgb = [128; 3];

    #[test]
    fn light_colors_become_dark_ones() {
        assert_eq!(darkened_text(BLACK, WHITE), ([232; 3], [30; 3]));
        let ([r, g, b], under) = darkened_text([0, 0, 238], WHITE);
        assert!(b > r.max(g) + 60, "{r} {g} {b}");
        assert_eq!(under, [30; 3]);
        // Gray areas can still be told apart from white ones.
        let grays = [255, 245, 230, 215].map(|gray| darkened([gray; 3])[0]);
        assert!(grays.is_sorted() && grays[0] + 4 < grays[1], "{grays:?}");
        // These have a text that fits already.
        for under in [BLACK, [34; 3], [26, 115, 232], [200, 30, 30]] {
            assert_eq!(darkened_text(WHITE, under), (WHITE, under));
        }
        // Colors stay what they are, and texts are as easy to read as before.
        let parts = [0, 60, 120, 180, 240, 255];
        let colors = parts
            .iter()
            .flat_map(|r| parts.iter().map(move |g| [*r, *g]));
        let colors = colors.flat_map(|[r, g]| parts.iter().map(move |b| [r, g, *b]));
        for color in colors {
            let near = from_lab(to_lab(color)).unwrap();
            assert!(
                near.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 1),
                "{color:?}"
            );
            for under in [WHITE, [240, 240, 220], YELLOW, [200; 3]] {
                let (text, new) = darkened_text(color, under);
                let least = contrast(color, under).min(LEAST_FOR_TEXTS);
                assert!(
                    contrast(text, new) >= least - 0.01,
                    "{color:?} on {under:?}"
                );
            }
        }
    }
    const YELLOW: Rgb = [250, 220, 0];

    #[test]
    fn texts_change_where_a_picture_is_missing() {
        let set_apart = |text, under| Behind::Missing.set_apart(text, under);
        assert_eq!(set_apart(WHITE, WHITE), (BLACK, WHITE));
        assert_eq!(set_apart(BLACK, BLACK), (WHITE, BLACK));
        assert_eq!(set_apart(YELLOW, WHITE), (BLACK, WHITE));
        assert_eq!(set_apart([30; 3], [0, 0, 60]), (WHITE, [0, 0, 60]));
        // What can be read stays as it is.
        assert_eq!(set_apart(GRAY, WHITE), (GRAY, WHITE));
        assert_eq!(set_apart(YELLOW, BLACK), (YELLOW, BLACK));
    }

    #[test]
    fn pictures_make_room_for_texts() {
        let set_apart = |text, under| Behind::Picture.set_apart(text, under);
        for text in [WHITE, BLACK, GRAY, YELLOW, [200, 0, 0], [0, 0, 160]] {
            for under in [WHITE, BLACK, GRAY, YELLOW, [250, 130, 90], [20, 40, 30]] {
                let (shown, behind) = set_apart(text, under);
                assert_eq!(shown, text);
                let contrast = contrast(text, behind);
                assert!(contrast >= LEAST_ON_PICTURE, "{text:?} on {behind:?}");
            }
        }
        // It changes as little as possible, and looks like the rest of the picture.
        assert_eq!(set_apart(WHITE, [20, 40, 30]), (WHITE, [20, 40, 30]));
        let (_, [red, green, blue]) = set_apart(WHITE, [250, 160, 120]);
        assert!(
            red > green && green > blue && blue > 50,
            "{red} {green} {blue}"
        );
        assert!(set_apart(GRAY, [110; 3]).1 < [90; 3]);
        assert!(set_apart(GRAY, [150; 3]).1 > [170; 3]);
        // Light texts are on something dark, and the other way round.
        assert!(set_apart(WHITE, [230; 3]).1 < [160; 3]);
        assert!(set_apart(BLACK, [30; 3]).1 > [90; 3]);
    }

    #[test]
    fn faint_texts_stay_readable() {
        let faint = |text, under, opacity| {
            let [shown, behind] = [text, under].map(|color| mix(color, WHITE, opacity));
            (stay_apart([text, under], [shown, behind]), behind)
        };
        assert_eq!(faint(BLACK, WHITE, 0.6), ([102; 3], WHITE));
        for (text, under) in [
            (BLACK, WHITE),
            (WHITE, BLACK),
            (YELLOW, [0, 0, 60]),
            (GRAY, WHITE),
        ] {
            for opacity in [0.9, 0.5, 0.3, 0.1, 0.0] {
                let (text, under) = faint(text, under, opacity);
                let contrast = contrast(text, under);
                assert!(contrast >= LEAST_WITHOUT_PICTURE, "{text:?} on {under:?}");
            }
        }
        // It becomes fainter, never stronger.
        assert_eq!(faint([190; 3], WHITE, 0.5), ([190; 3], WHITE));
        assert!(faint(BLACK, WHITE, 0.1).0[0] > 100);
        // Pages can hide a text by its color.
        let (text, under) = faint(BLACK, BLACK, 0.5);
        assert_eq!(text, under);
    }

    #[test]
    fn colors_can_hide_a_text_on_purpose() {
        for (text, under) in [(WHITE, WHITE), (BLACK, BLACK), (GRAY, GRAY)] {
            assert_eq!(Behind::Color.set_apart(text, under), (text, under));
            assert!(!is_readable(text, under));
        }
        assert!(is_readable(GRAY, WHITE));
        // Pages can also make a text faint.
        assert!(is_readable([170; 3], WHITE));
        assert!(!is_readable([230; 3], WHITE));
        assert_eq!(readable([1.0, 1.0, 1.0, 1.0], WHITE), BLACK);
        assert_eq!(readable([1.0, 1.0, 1.0, 0.1], [20; 3]), WHITE);
        assert_eq!(readable([1.0, 0.0, 0.0, 1.0], WHITE), [255, 0, 0]);
    }
}
