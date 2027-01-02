//! Reads the notes that people have put on the pages of a PDF: their texts with the answers to them, and how to draw
//! those that the file does not say how to draw.

use std::collections::{HashMap, HashSet};

use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::{
    Array, Dict, Name, ObjectIdentifier, Rect as Sides, String as Text,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Point, Rect, Shape};
use hayro::vello_cpu::RenderContext;
use hayro::vello_cpu::color::{AlphaColor, Srgb};
use hayro::vello_cpu::peniko::Mix;
use jiff::civil::DateTime;

use crate::paper::{Note, Said};

/// More than this on one page are from a mistake.
const MOST_ON_PAGE: usize = 5000;
/// Nobody writes more than this in a note.
const LONGEST: usize = 20_000;
/// How deep answers can be in each other.
const DEEPEST: usize = 16;
/// The size of the sign for a note, in points.
const SIGN: f64 = 18.0;
/// What is drawn for a text that somebody has marked.
const MARKS: [&str; 4] = ["Highlight", "Underline", "Squiggly", "StrikeOut"];
/// What else can be a note. Links and fields are not.
const KINDS: [&str; 12] = [
    "Text",
    "FreeText",
    "Line",
    "Square",
    "Circle",
    "Polygon",
    "PolyLine",
    "Ink",
    "Stamp",
    "Caret",
    "FileAttachment",
    "Redact",
];

/// What the notes on a page come to.
#[derive(Clone, Default)]
pub struct OnPage {
    /// Those that say something, each with its place from the upper left corner.
    pub notes: Vec<(Rect, Note)>,
    /// What to draw over the page.
    signs: Vec<Sign>,
}

#[derive(Clone)]
enum Sign {
    /// A small sheet of paper.
    Sheet(Point, [f32; 3]),
    /// An area or a line in this color. Like a marker, it leaves black letters black.
    Area(BezPath, [f32; 3]),
}

/// A note as the file has it.
struct Raw {
    id: Option<ObjectIdentifier>,
    place: Rect,
    author: String,
    time: String,
    text: String,
    /// The note that this one answers.
    parent: Option<ObjectIdentifier>,
}

/// Finds the notes on a page.
pub fn read(page: &Page<'_>, number: usize) -> OnPage {
    let Some(all) = page.raw().get::<Array<'_>>("Annots") else {
        return OnPage::default();
    };
    let upright = page.initial_transform(true).to_kurbo();
    let mut signs = Vec::new();
    let mut raw = Vec::new();
    for note in all.filter_iter::<Dict<'_>>().take(MOST_ON_PAGE) {
        if is_hidden(&note) {
            continue;
        }
        let Some(kind) = note.get::<Name<'_>>("Subtype") else {
            continue;
        };
        let kind = kind.as_str();
        if !MARKS.contains(&kind) && !KINDS.contains(&kind) {
            continue;
        }
        let Some(place) = note.get::<Sides>("Rect") else {
            continue;
        };
        let place = upright.transform_rect_bbox(Rect::new(place.x0, place.y0, place.x1, place.y1));
        let parent = note.get_ref("IRT").map(ObjectIdentifier::from);
        // Programs keep who has agreed to a note like an answer, with a text that nobody has written.
        if note.contains_key("StateModel") {
            continue;
        }
        let its = Raw {
            id: note.obj_id(),
            place,
            author: in_line(&read_text(&note, "T")),
            time: read_time(&note).unwrap_or_default(),
            text: either(tidy(&read_text(&note, "Contents")), || file_name(&note)),
            parent,
        };
        // Answers only have a look of their own by mistake.
        if !note.contains_key("AP") && parent.is_none() {
            let says = !its.text.is_empty();
            signs.extend(sign(&note, kind, place, &upright, says));
        }
        raw.push(its);
    }
    let height = f64::from(page.render_dimensions().1).max(1.0);
    let notes = with_answers(&raw).into_iter().map(|(place, said)| {
        let note = Note {
            page: number as u32,
            down: (place.y0 / height).clamp(0.0, 1.0) as f32,
            said,
        };
        (place, note)
    });
    let mut notes: Vec<_> = notes.collect();
    notes.sort_by(|(_, a), (_, b)| a.down.total_cmp(&b.down));
    OnPage { notes, signs }
}

fn is_hidden(note: &Dict<'_>) -> bool {
    const HIDDEN: i32 = 1 << 1;
    const NO_VIEW: i32 = 1 << 5;
    note.get::<i32>("F").unwrap_or(0) & (HIDDEN | NO_VIEW) != 0
}

/// Puts the answers below what they are for. What has no text gets lost, unless there is an answer to it.
fn with_answers(raw: &[Raw]) -> Vec<(Rect, Vec<Said>)> {
    let places: HashMap<_, _> = raw
        .iter()
        .enumerate()
        .filter_map(|(index, its)| Some((its.id?, index)))
        .collect();
    let mut answers: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut starts = Vec::new();
    for (index, its) in raw.iter().enumerate() {
        match its.parent.and_then(|parent| places.get(&parent)) {
            Some(parent) if *parent != index => answers.entry(*parent).or_default().push(index),
            // Its note is somewhere else, or hidden.
            _ => starts.push(index),
        }
    }
    let mut seen = HashSet::new();
    let threads = starts.into_iter().map(|start| {
        let mut said = Vec::new();
        let mut waiting = vec![(start, 0)];
        while let Some((index, depth)) = waiting.pop() {
            if depth > DEEPEST || !seen.insert(index) {
                continue;
            }
            let its = &raw[index];
            if !its.text.is_empty() {
                said.push(Said {
                    depth: depth as u8,
                    author: its.author.clone(),
                    time: its.time.clone(),
                    text: its.text.clone(),
                });
            }
            let below = answers.get(&index).into_iter().flatten().rev();
            waiting.extend(below.map(|index| (*index, depth + 1)));
        }
        (raw[start].place, said)
    });
    threads.filter(|(_, said)| !said.is_empty()).collect()
}

/// What to draw for a note that the file has no look for.
fn sign(note: &Dict<'_>, kind: &str, place: Rect, upright: &Affine, says: bool) -> Vec<Sign> {
    let color = note.get::<Array<'_>>("C");
    let color: Vec<f32> = color.map_or(Vec::new(), |color| color.iter::<f32>().collect());
    let color = match color[..] {
        [gray] => Some([gray; 3]),
        [r, g, b] => Some([r, g, b]),
        [c, m, y, k] => Some([c, m, y].map(|part| (1.0 - part) * (1.0 - k))),
        _ => None,
    };
    let yellow = [1.0, 0.85, 0.3];
    if !MARKS.contains(&kind) {
        let corner = Point::new(place.x0, place.y0);
        return match says {
            true => vec![Sign::Sheet(corner, color.unwrap_or(yellow))],
            false => Vec::new(),
        };
    }
    let points = note.get::<Array<'_>>("QuadPoints");
    let points: Vec<f64> = points.map_or(Vec::new(), |points| points.iter::<f64>().collect());
    let parts = points.as_chunks::<8>().0.iter().map(|part| {
        // The corners come in different orders, but what is marked is hardly ever turned.
        let corners = part.as_chunks::<2>().0.iter();
        let corners = corners.map(|[x, y]| *upright * Point::new(*x, *y));
        corners.fold(None, |area: Option<Rect>, corner| {
            Some(area.map_or(Rect::from_points(corner, corner), |area| {
                area.union_pt(corner)
            }))
        })
    });
    let parts: Vec<Rect> = parts.flatten().collect();
    let parts = if parts.is_empty() { vec![place] } else { parts };
    let lines = parts.into_iter().map(|part| {
        let thin = (part.height() / 12.0).max(0.7);
        let line =
            |middle: f64| Rect::new(part.x0, middle - thin / 2.0, part.x1, middle + thin / 2.0);
        let (area, usual) = match kind {
            "Highlight" => (part, yellow),
            "StrikeOut" => (line(part.center().y), [0.9, 0.1, 0.1]),
            _ => (line(part.y1 - thin), [0.1, 0.6, 0.1]),
        };
        let color = color.unwrap_or(usual);
        let color = match kind {
            // On a dark page, strong colors would be as light as the letters.
            "Highlight" => color.map(|part| 1.0 - (1.0 - part) * 0.45),
            _ => color,
        };
        Sign::Area(area.to_path(0.1), color)
    });
    lines.collect()
}

impl OnPage {
    /// Draws the signs over a page.
    pub fn draw(&self, context: &mut RenderContext, transform: Affine) {
        if self.signs.is_empty() {
            return;
        }
        let paint = |[r, g, b]: [f32; 3], alpha: f32| AlphaColor::<Srgb>::new([r, g, b, alpha]);
        context.reset_mask();
        context.set_transform(transform);
        for sign in &self.signs {
            match sign {
                Sign::Area(path, color) => {
                    context.push_blend_layer(Mix::Multiply.into());
                    context.set_paint(paint(*color, 1.0));
                    context.fill_path(path);
                    context.pop_layer();
                }
                Sign::Sheet(corner, color) => {
                    let sheet = Rect::from_origin_size(*corner, (SIGN, SIGN));
                    context.set_paint(paint([0.25; 3], 1.0));
                    context.fill_rect(&sheet);
                    context.set_paint(paint(*color, 1.0));
                    context.fill_rect(&sheet.inset(-1.0));
                    context.set_paint(paint([0.25; 3], 1.0));
                    for (line, end) in [(5.0, 4.0), (8.5, 4.0), (12.0, 8.0)] {
                        let (x0, x1, y) = (sheet.x0 + 4.0, sheet.x1 - end, sheet.y0 + line);
                        context.fill_rect(&Rect::new(x0, y, x1, y + 1.2));
                    }
                }
            }
        }
        context.reset_transform();
    }

    /// Where one can click on a note. Some have no size.
    pub fn places(&self) -> impl Iterator<Item = Rect> {
        self.notes.iter().map(|(place, _)| {
            let least = Rect::from_origin_size((place.x0, place.y0), (SIGN, SIGN));
            match place.width() < 4.0 || place.height() < 4.0 {
                true => place.union(least),
                false => *place,
            }
        })
    }
}

fn read_text(note: &Dict<'_>, key: &str) -> String {
    let text = note.get::<Text<'_>>(key);
    text.map_or(String::new(), |text| super::read_text(text.as_bytes()))
}

/// The first of two texts that says something.
fn either(text: String, other: impl FnOnce() -> String) -> String {
    if text.is_empty() { other() } else { text }
}

/// The name of a file that somebody has pinned to the page.
fn file_name(note: &Dict<'_>) -> String {
    let Some(file) = note.get::<Dict<'_>>("FS") else {
        return String::new();
    };
    let name = in_line(&either(read_text(&file, "UF"), || read_text(&file, "F")));
    match name.is_empty() {
        true => name,
        false => format!("The file {name} is pinned here"),
    }
}

/// The lines of a text, without letters that only say how to write something.
fn tidy(text: &str) -> String {
    let text: String = text.chars().take(LONGEST).collect();
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines = text.split('\n').map(|line| {
        let line: String = line
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .collect();
        line.chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim_end()
            .to_owned()
    });
    lines
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .trim_end()
        .to_owned()
}

fn in_line(text: &str) -> String {
    super::outline::tidy(text)
}

/// When somebody has written a note, as their clock said.
fn read_time(note: &Dict<'_>) -> Option<String> {
    let time = either(read_text(note, "CreationDate"), || read_text(note, "M"));
    show_time(&time)
}

/// Turns `D:20240315103000+07'00'` into `15 Mar 2024, 10:30`.
fn show_time(time: &str) -> Option<String> {
    let time = time.trim().strip_prefix("D:").unwrap_or(time.trim());
    let count = time.bytes().take_while(u8::is_ascii_digit).count();
    let digits = &time[..count];
    let part = |range: std::ops::Range<usize>, usual: i8| match digits.get(range) {
        Some(part) => part.parse::<i8>().ok(),
        None => Some(usual),
    };
    let year = digits.get(0..4)?.parse().ok()?;
    let (month, day) = (part(4..6, 1)?, part(6..8, 1)?);
    let time = DateTime::new(year, month, day, part(8..10, 0)?, part(10..12, 0)?, 0, 0).ok()?;
    let format = match count {
        0..6 => "%Y",
        6..8 => "%b %Y",
        8..12 => "%-d %b %Y",
        _ => "%-d %b %Y, %H:%M",
    };
    Some(time.strftime(format).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_short() {
        let show = |time| show_time(time).unwrap_or_default();
        assert_eq!(show("D:20240315103000+07'00'"), "15 Mar 2024, 10:30");
        assert_eq!(show("D:20240301"), "1 Mar 2024");
        assert_eq!(show("2024"), "2024");
        assert_eq!(show("D:20241315"), "");
        assert_eq!(show("yesterday"), "");
    }

    #[test]
    fn texts_have_plain_lines() {
        assert_eq!(tidy("\rOne\r\nT\two\x07 \r\r"), "One\nT wo");
    }
}
