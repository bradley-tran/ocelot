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
            Self::Picture | Self::Emblem | Self::Veil => {
                (text, move_away(under, text, LEAST_ON_PICTURE))
            }
        }
    }

    pub fn is_picture(self) -> bool {
        matches!(self, Self::Picture | Self::Emblem)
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
    let is_enough = |color: &Rgb| contrast(*color, from) >= least;
    if is_enough(&color) {
        return color;
    }
    let (near, far) = if brightness(from) > brightness(color) {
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
    let mut steps =
        (1..STEPS).map(|step| blend([r, g, b, f32::from(step) / f32::from(STEPS)], color));
    steps.find(is_enough).unwrap_or(end)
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
