//! How a field of a form looks with what is filled in. A PDF keeps that as a small drawing beside the value, so that it looks
//! the same everywhere.

use std::fmt::Write;

use super::changes::{Dict, Value, number, pack};
use super::letters::{Faces, Script};
use crate::wire::FontStyle;

/// The smallest letters, in points. Nobody can read smaller ones.
const SMALLEST: f64 = 4.0;
/// How large the letters are in a field with several lines that does not say so.
const USUAL: f64 = 12.0;
/// How far the lines are from each other, as a share of the size of the letters.
const LINE: f64 = 1.2;
/// How much of a line with letters is above the line that they stand on.
const ABOVE: f64 = 0.92;
/// How high large letters are.
const CAPITAL: f64 = 0.7;
/// The ground of what is chosen in a list.
const CHOSEN: &str = "0.6 0.757 0.855 rg";

/// What is the same for everything that a field can say.
#[derive(Clone, PartialEq, Debug)]
pub struct Frame {
    /// How wide and high it is on the page.
    pub size: (f64, f64),
    /// By how many degrees its text is turned to the left.
    pub turned: u16,
    pub back: Vec<f64>,
    pub edge: Vec<f64>,
    pub edge_width: f64,
    /// Whether the edge is only a line below the text.
    pub is_underlined: bool,
}

/// How the letters of a field look.
#[derive(Clone, PartialEq, Debug)]
pub struct Hand {
    pub style: FontStyle,
    /// Zero if the letters are to be as large as they fit.
    pub size: f64,
    /// The color, as the language of PDFs says it.
    pub color: String,
    /// Zero for the left side, one for the middle and two for the right side.
    pub side: u8,
}

/// What a field says.
pub enum Words<'a> {
    Line(&'a str),
    Lines(&'a str),
    /// Each letter is in its own box, and there are so many of them.
    Boxes(&'a str, usize),
    /// A list, the numbers of what is chosen in it, and the number of the first line that can be seen.
    List(&'a [String], &'a [usize], usize),
}

impl Frame {
    /// How wide and high it is for somebody who reads the text.
    fn upright(&self) -> (f64, f64) {
        match self.turned {
            90 | 270 => (self.size.1, self.size.0),
            _ => self.size,
        }
    }

    /// How far the text is from the edge.
    fn space(&self) -> f64 {
        2.0 * self.edge_width.max(1.0)
    }

    /// Draws the ground and the edge.
    fn draw(&self, out: &mut String) {
        let (width, height) = self.upright();
        if let Some(color) = color(&self.back, false) {
            let (width, height) = (number(width), number(height));
            let _ = writeln!(out, "q {color} 0 0 {width} {height} re f Q");
        }
        if let Some(color) = color(&self.edge, true).filter(|_| self.edge_width > 0.0) {
            let (thick, half) = (number(self.edge_width), number(self.edge_width / 2.0));
            let _ = match self.is_underlined {
                true => writeln!(
                    out,
                    "q {color} {thick} w 0 {half} m {} {half} l S Q",
                    number(width)
                ),
                false => writeln!(
                    out,
                    "q {color} {thick} w {half} {half} {} {} re S Q",
                    number((width - self.edge_width).max(0.0)),
                    number((height - self.edge_width).max(0.0))
                ),
            };
        }
    }

    /// Makes a drawing of what somebody has written.
    fn finish(&self, content: &str, fonts: Dict) -> Value {
        let (width, height) = self.size;
        let matrix = match self.turned {
            90 => [0.0, 1.0, -1.0, 0.0, width, 0.0],
            180 => [-1.0, 0.0, 0.0, -1.0, width, height],
            270 => [0.0, -1.0, 1.0, 0.0, 0.0, height],
            _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        };
        let (width, height) = self.upright();
        let Value::Stream(dict, data) = pack(content.as_bytes()) else {
            unreachable!("packing always gives a stream");
        };
        let parts = Dict::default().with("Font", Value::Dict(fonts));
        let dict = dict
            .with("Type", Value::name("XObject"))
            .with("Subtype", Value::name("Form"))
            .with("BBox", Value::numbers([0.0, 0.0, width, height]))
            .with("Matrix", Value::numbers(matrix))
            .with("Resources", Value::Dict(parts));
        Value::Stream(dict, data)
    }

    /// A box that one can tick. The letter is the one that Adobe's font of signs has for the sign in it. Files mostly have
    /// drawings for these themselves.
    pub fn mark(&self, is_on: bool, letter: &str) -> Value {
        let mut out = String::new();
        let (width, height) = self.upright();
        let all = width.min(height);
        let at = |x: f64, y: f64, side: f64| {
            let place = |part: f64, all: f64| number(all / 2.0 + (part - 0.5) * side);
            format!("{} {}", place(x, width), place(y, height))
        };
        let circle = |side: f64| {
            let mut path = format!("{} m\n", at(1.0, 0.5, side));
            // Four arcs are as good as a circle. This is how far their handles are from their ends.
            let far = 0.5 * 0.5523;
            for (a, b, end) in [
                ((1.0, 0.5 + far), (0.5 + far, 1.0), (0.5, 1.0)),
                ((0.5 - far, 1.0), (0.0, 0.5 + far), (0.0, 0.5)),
                ((0.0, 0.5 - far), (0.5 - far, 0.0), (0.5, 0.0)),
                ((0.5 + far, 0.0), (1.0, 0.5 - far), (1.0, 0.5)),
            ] {
                let points = [a, b, end].map(|(x, y)| at(x, y, side));
                let _ = writeln!(path, "{} c", points.join(" "));
            }
            path
        };
        let shape = |points: &[(f64, f64)], side: f64| {
            let points = points.iter().enumerate().map(|(index, (x, y))| {
                let how = if index == 0 { "m" } else { "l" };
                format!("{} {how}\n", at(*x, *y, side))
            });
            points.collect::<String>()
        };
        if letter == "l" {
            let back = color(&self.back, false).map(|color| format!("{color} {}f\n", circle(all)));
            let edge = color(&self.edge, true).filter(|_| self.edge_width > 0.0);
            let edge = edge.map(|color| {
                let (thick, path) = (number(self.edge_width), circle(all - self.edge_width));
                format!("{color} {thick} w {path}S\n")
            });
            let _ = writeln!(
                out,
                "q {}{}Q",
                back.unwrap_or_default(),
                edge.unwrap_or_default()
            );
        } else {
            self.draw(&mut out);
        }
        let side = all * 0.65;
        let sign = match letter {
            "l" => circle(all * 0.45) + "f",
            "n" => {
                shape(
                    &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
                    side * 0.8,
                ) + "f"
            }
            "u" => shape(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)], side) + "f",
            "H" => {
                let points = (0..10).map(|index| {
                    let far = if index % 2 == 0 { 0.5 } else { 0.2 };
                    let (sin, cos) = (f64::from(index) * std::f64::consts::PI / 5.0).sin_cos();
                    (0.5 + far * sin, 0.5 + far * cos)
                });
                shape(&points.collect::<Vec<_>>(), side * 1.2) + "f"
            }
            letter => {
                let path = match letter {
                    "8" => {
                        shape(&[(0.0, 0.0), (1.0, 1.0)], side)
                            + &shape(&[(0.0, 1.0), (1.0, 0.0)], side)
                    }
                    _ => shape(&[(0.0, 0.5), (0.35, 0.08), (1.0, 0.95)], side),
                };
                format!("1 J 1 j {} w {path}S", number(side * 0.15))
            }
        };
        if is_on {
            let _ = writeln!(out, "0 g 0 G {sign}");
        }
        self.finish(&out, Dict::default())
    }
}

/// Writes a text in a field. Gives the drawing without its fonts, which the script still has.
pub fn write(
    frame: &Frame,
    hand: &Hand,
    words: &Words<'_>,
    script: &mut Script<'_>,
    faces: &Faces,
) -> String {
    let mut out = String::new();
    frame.draw(&mut out);
    let (width, height) = frame.upright();
    let edge = frame.edge_width.min(width / 4.0).min(height / 4.0);
    let space = frame.space().min(width / 4.0).min(height / 4.0);
    let wide = |text: &str| -> f64 { text.chars().map(|c| faces.width(hand.style, c)).sum() };
    let room = width - 2.0 * space;
    let _ = write!(
        out,
        "/Tx BMC\nq {} {} {} {} re W n\n",
        number(edge),
        number(edge),
        number(width - 2.0 * edge),
        number(height - 2.0 * edge)
    );
    let start = |text: &str, size: f64| {
        let free = room - wide(text) * size;
        space + free.max(0.0) * f64::from(hand.side) / 2.0
    };
    // A single line stands in the middle, as if all of its letters were large.
    let middle = |size: f64| (height - CAPITAL * size) / 2.0;
    let high = || ((height - 2.0 * edge) / 1.3).max(SMALLEST);
    let mut text = format!("BT\n{}\n", hand.color);
    match words {
        Words::Line(line) => {
            let fitting = high().min(room / wide(line).max(0.01));
            let size = if hand.size > 0.0 {
                hand.size
            } else {
                fitting.max(SMALLEST)
            };
            script.write(&mut text, line, size, (start(line, size), middle(size)));
        }
        Words::Boxes(line, count) => {
            let cell = width / (*count).max(1) as f64;
            let size = if hand.size > 0.0 {
                hand.size
            } else {
                high().min(cell * 1.3)
            };
            let free = count.saturating_sub(line.chars().count());
            let first = free * usize::from(hand.side) / 2;
            for (index, c) in line.chars().enumerate() {
                let own = faces.width(hand.style, c) * size;
                let x = ((first + index) as f64 + 0.5) * cell - own / 2.0;
                script.write(
                    &mut text,
                    c.encode_utf8(&mut [0; 4]),
                    size,
                    (x, middle(size)),
                );
            }
        }
        Words::Lines(all) => {
            let fits = |size: f64| {
                let lines = wrap(all, room / size, &wide).len();
                lines as f64 * LINE * size <= height - 2.0 * space
            };
            let size = if hand.size > 0.0 {
                hand.size
            } else {
                let sizes = (0..).map(|step| USUAL - f64::from(step) * 0.5);
                let mut sizes = sizes.take_while(|size| *size > SMALLEST);
                sizes.find(|size| fits(*size)).unwrap_or(SMALLEST)
            };
            for (index, line) in wrap(all, room / size, &wide).iter().enumerate() {
                let y = height - space - (ABOVE + index as f64 * LINE) * size;
                script.write(&mut text, line, size, (start(line, size), y));
            }
        }
        Words::List(lines, chosen, first) => {
            let size = if hand.size > 0.0 { hand.size } else { USUAL };
            let top = height - edge;
            for (row, (index, line)) in lines.iter().enumerate().skip(*first).enumerate() {
                let lower = top - (row + 1) as f64 * LINE * size;
                if lower < -LINE * size {
                    break;
                }
                if chosen.contains(&index) {
                    let _ = writeln!(
                        out,
                        "q {CHOSEN} {} {} {} {} re f Q",
                        number(edge),
                        number(lower),
                        number(width - 2.0 * edge),
                        number(LINE * size)
                    );
                }
                let y = lower + (LINE - ABOVE) * size;
                script.write(&mut text, line, size, (start(line, size), y));
            }
        }
    }
    out + &text + "ET\nQ\nEMC\n"
}

/// The same, as a drawing for the file.
pub fn finish(frame: &Frame, content: &str, fonts: Dict) -> Value {
    frame.finish(content, fonts)
}

/// Breaks a text into lines that are not wider than the room.
fn wrap(text: &str, room: f64, wide: &impl Fn(&str) -> f64) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut used = 0.0;
        for word in paragraph.split_inclusive(' ') {
            let own = wide(word.trim_end_matches(' '));
            if used + own > room && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                used = 0.0;
            }
            if own > room {
                // There is no good place to break it.
                for c in word.chars() {
                    let own = wide(c.encode_utf8(&mut [0; 4]));
                    if used + own > room && !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                        used = 0.0;
                    }
                    line.push(c);
                    used += own;
                }
            } else {
                line.push_str(word);
                used += wide(word);
            }
        }
        lines.push(line);
    }
    lines
}

/// How the language of PDFs says a color. Nothing if there is none.
fn color(parts: &[f64], is_line: bool) -> Option<String> {
    let how = match (parts.len(), is_line) {
        (1, false) => "g",
        (1, true) => "G",
        (3, false) => "rg",
        (3, true) => "RG",
        (4, false) => "k",
        (4, true) => "K",
        _ => return None,
    };
    let parts: Vec<String> = parts
        .iter()
        .map(|part| number(part.clamp(0.0, 1.0)))
        .collect();
    Some(format!("{} {how}", parts.join(" ")))
}

/// Reads how the letters of a field look, such as `/Helv 12 Tf 0 g`. Gives the name of the font, the size and the color.
pub fn read_hand(how: &str) -> (String, f64, String) {
    let (mut font, mut size, mut color_of) = (String::new(), 0.0, "0 g".to_owned());
    let mut before: Vec<&str> = Vec::new();
    for word in how.split_ascii_whitespace() {
        let count = match word {
            "g" => 1,
            "rg" => 3,
            "k" => 4,
            "Tf" => {
                if let [.., name, number] = before[..] {
                    font = name.trim_start_matches('/').to_owned();
                    size = number.parse::<f64>().unwrap_or(0.0).abs();
                }
                before.clear();
                continue;
            }
            _ => {
                before.push(word);
                continue;
            }
        };
        let parts = before.iter().rev().take(count).rev();
        let parts: Option<Vec<f64>> = parts.map(|part| part.parse().ok()).collect();
        if let Some(color) = color(&parts.unwrap_or_default(), false) {
            color_of = color;
        }
        before.clear();
    }
    let size = if size.is_finite() { size } else { 0.0 };
    (font, size, color_of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_of_letters_are_understood() {
        let read = |how| read_hand(how);
        assert_eq!(read("/Helv 12 Tf 0 g"), ("Helv".into(), 12.0, "0 g".into()));
        assert_eq!(
            read("0 0 1 rg /TiBo 0 Tf"),
            ("TiBo".into(), 0.0, "0 0 1 rg".into())
        );
        assert_eq!(read(""), (String::new(), 0.0, "0 g".into()));
        assert_eq!(read("rg Tf x k"), (String::new(), 0.0, "0 g".into()));
    }

    #[test]
    fn lines_break_between_words() {
        let wide = |text: &str| text.chars().count() as f64;
        let wrap = |text, room| wrap(text, room, &wide);
        assert_eq!(wrap("one two three", 7.0), ["one two ", "three"]);
        assert_eq!(wrap("one\n\ntwo", 7.0), ["one", "", "two"]);
        assert_eq!(wrap("abcdefgh ij", 3.0), ["abc", "def", "gh ", "ij"]);
    }
}
