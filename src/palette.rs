//! The colors of what Ocelot itself draws over a page.

use crate::colors::plain_on;
use crate::grid::{Rgb, blend};

/// The names of these colors in the settings.
pub const NAMES: &str = "active, menu, found, current, selected or label";

/// How things look that are not part of a page, as commands for the terminal.
#[derive(Clone, PartialEq, Debug)]
pub struct Palette {
    /// The field or menu that the user is working in.
    pub active: String,
    /// The rest of a menu.
    pub menu: String,
    /// The text that the user searches for.
    pub found: String,
    /// The place with it that the user has got to.
    pub current: String,
    /// The text that the user has selected.
    pub selected: String,
    /// The colors of the last three, for what the terminal draws over a PDF.
    pub shades: [Rgb; 3],
    /// Nothing if the terminal decides what yellow and cyan are.
    label: Option<Rgb>,
}

impl Default for Palette {
    fn default() -> Self {
        let shades = [[255, 225, 90], [255, 150, 40], [170, 210, 255]];
        let [found, current, selected] = shades;
        Self {
            shades,
            active: on([255, 240, 170]),
            menu: on([215, 215, 215]),
            found: on(found),
            current: on(current),
            selected: on(selected),
            label: None,
        }
    }
}

impl Palette {
    /// Changes the color with a name like `menu` to one like `#d7d7d7`.
    pub fn set(&mut self, name: &str, color: &str) -> Result<(), String> {
        let color = parse(color).ok_or("a color looks like #ffcc00")?;
        match name {
            "active" => self.active = on(color),
            "menu" => self.menu = on(color),
            "found" => (self.found, self.shades[0]) = (on(color), color),
            "current" => (self.current, self.shades[1]) = (on(color), color),
            "selected" => (self.selected, self.shades[2]) = (on(color), color),
            "label" => self.label = Some(color),
            _ => return Err(format!("the color can be {NAMES}")),
        }
        Ok(())
    }

    /// A label to pick something with. Every second one looks different if they touch each other.
    pub fn label(&self, is_picked: bool, is_second: bool) -> String {
        let plain = |color: u8| format!("\x1b[0;1;30;{color}m");
        match self.label {
            _ if is_picked => plain(45),
            None => plain(if is_second { 46 } else { 43 }),
            Some(color) => {
                let [r, g, b] = plain_on(color).map(|part| f32::from(part) / 255.0);
                let share = if is_second { 0.25 } else { 0.0 };
                on(blend([r, g, b, share], color)) + "\x1b[1m"
            }
        }
    }
}

/// Black or white on a color.
fn on(color: Rgb) -> String {
    let ([r, g, b], [br, bg, bb]) = (plain_on(color), color);
    format!("\x1b[0;38;2;{r};{g};{b};48;2;{br};{bg};{bb}m")
}

fn parse(color: &str) -> Option<Rgb> {
    let digits = color.strip_prefix('#')?;
    let is_right = digits.len() == 6 && digits.bytes().all(|it| it.is_ascii_hexdigit());
    let [_, r, g, b] = u32::from_str_radix(digits, 16)
        .ok()
        .filter(|_| is_right)?
        .to_be_bytes();
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_can_choose_colors() {
        let mut palette = Palette::default();
        assert_eq!(palette.active, "\x1b[0;38;2;0;0;0;48;2;255;240;170m");
        assert_eq!(palette.label(false, false), "\x1b[0;1;30;43m");
        palette.set("menu", "#102030").unwrap();
        assert_eq!(palette.menu, "\x1b[0;38;2;255;255;255;48;2;16;32;48m");
        palette.set("label", "#C0ffee").unwrap();
        let label = palette.label(false, false);
        assert_eq!(label, "\x1b[0;38;2;0;0;0;48;2;192;255;238m\x1b[1m");
        assert_ne!(palette.label(false, true), label);
        for color in ["", "red", "#fff", "#12345g", "123456", "#+12345", "#é1234"] {
            assert!(palette.set("menu", color).is_err(), "{color}");
        }
        assert!(palette.set("text", "#ffffff").is_err());
    }
}
