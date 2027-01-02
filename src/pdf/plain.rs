//! Writes the text of a PDF as a page that Ocelot can lay out for any width.

use std::fmt::Write;

use hayro::kurbo::Rect;

use super::links::{Goal, Link};
use crate::grid::LineStart;
use crate::page::escape;
use crate::paper::{Kind, Leaf, Line, Note, PAGE, Passage, WIDTH};

/// Lines are not longer than this, in pixels of a page. Nobody likes to read longer ones.
const STYLE: &str = "body { margin: 0 auto; max-width: 640px } td { padding: 0 16px 0 0; \
    vertical-align: top } h2, h3, p, table { margin: 0 0 16px } hr { margin: 0 0 16px } \
    section { overflow-wrap: break-word }";

/// What is on one page.
pub struct Sheet<'a> {
    pub leaf: &'a Leaf,
    pub links: &'a [Link],
    pub notes: Vec<&'a Note>,
    /// How wide the page is, in the units of its links.
    pub width: f64,
}

/// Writes all pages, one after the other.
pub fn write<'a>(sheets: impl Iterator<Item = Sheet<'a>>, title: &str) -> String {
    let mut out = format!(
        "<!doctype html><title>{}</title><style>{STYLE}</style>",
        escape(title)
    );
    for (index, sheet) in sheets.enumerate() {
        if index > 0 {
            out.push_str("<hr>");
        }
        let _ = write!(out, "<section id='{PAGE}{}'>", index + 1);
        let mut passages = &sheet.leaf.passages[..];
        while let Some(first) = passages.first() {
            let is_cell = |passage: &&Passage| matches!(passage.kind, Kind::Cell(_));
            let count = passages.iter().take_while(is_cell).count();
            if count > 0 {
                table(&mut out, &passages[..count], &sheet);
                passages = &passages[count..];
                continue;
            }
            let tag = match first.kind {
                Kind::Title(2) => "h2",
                Kind::Title(_) => "h3",
                _ => "p",
            };
            let _ = write!(out, "<{tag}>");
            text(&mut out, first, &sheet);
            let _ = write!(out, "</{tag}>");
            passages = &passages[1..];
        }
        sheet.notes.iter().for_each(|it| note(&mut out, it));
        out.push_str("</section>");
    }
    out
}

/// Writes a note below the text of its page, because nobody can say which words it is about.
fn note(out: &mut String, note: &Note) {
    for said in &note.said {
        let edge = 16 * (usize::from(said.depth) + 1);
        let head = escape(&said.head());
        let _ = write!(out, "<p style='margin-left: {edge}px'><b>{head}:</b>");
        for line in said.text.split('\n') {
            let _ = write!(out, "<br>{}", escape(line));
        }
        out.push_str("</p>");
    }
}

/// Where a passage starts and ends across the page.
fn sides(passage: &Passage) -> (u16, u16) {
    let places = passage.lines.iter().flat_map(|line| &line.places);
    places.fold((u16::MAX, 0), |(start, end), place| {
        (start.min(place.0), end.max(place.1))
    })
}

/// Writes some rows of cells. Those that are below each other get into the same column.
fn table(out: &mut String, cells: &[Passage], sheet: &Sheet<'_>) {
    let mut all: Vec<_> = cells.iter().map(sides).collect();
    all.sort_unstable();
    let mut columns: Vec<(u16, u16)> = Vec::new();
    for (start, end) in all {
        match columns.last_mut() {
            Some(last) if start < last.1 => last.1 = last.1.max(end),
            _ => columns.push((start, end)),
        }
    }
    out.push_str("<table>");
    for row in cells.chunk_by(|a, b| a.kind == b.kind) {
        out.push_str("<tr>");
        let mut next = 0;
        for cell in row {
            let (start, _) = sides(cell);
            let column = columns.partition_point(|column| column.1 <= start);
            out.extend(std::iter::repeat_n("<td>", column.saturating_sub(next)));
            out.push_str(if column < next { " " } else { "<td>" });
            text(out, cell, sheet);
            next = column + 1;
        }
    }
    out.push_str("</table>");
}

fn text(out: &mut String, passage: &Passage, sheet: &Sheet<'_>) {
    let mut open: Option<&Link> = None;
    for line in &passage.lines {
        if line.start == LineStart::Wrapped {
            out.push(' ');
        }
        let count = line.places.len() - usize::from(line.is_split);
        for (c, place) in line.text.chars().zip(&line.places).take(count) {
            let link = match c {
                // Words of the same link have one around all of them.
                ' ' => open,
                _ => link_at(line, *place, sheet),
            };
            let is_same = open.map(|link| &link.goal) == link.map(|link| &link.goal);
            if !is_same {
                out.push_str(open.map_or("", |_| "</a>"));
                if let Some(link) = link {
                    let address = escape(&address(&link.goal)).replace('"', "&quot;");
                    let _ = write!(out, "<a href=\"{address}\">");
                }
                open = link;
            }
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                c => out.push(c),
            }
        }
    }
    out.push_str(open.map_or("", |_| "</a>"));
}

/// The address that a link gets in the drawing.
pub fn address(goal: &Goal) -> String {
    match goal {
        Goal::Address(address) => address.clone(),
        // The numbers of pages start with one.
        Goal::Spot(spot) => match spot.down {
            Some(down) => format!("#{PAGE}{}&down={}", spot.page + 1, down.round()),
            None => format!("#{PAGE}{}", spot.page + 1),
        },
    }
}

fn link_at<'a>(line: &Line, place: (u16, u16), sheet: &Sheet<'a>) -> Option<&'a Link> {
    if line.is_upright {
        return None;
    }
    let scale = sheet.width / f64::from(WIDTH);
    let middle = |start: f64, end: f64| f64::midpoint(start, end) * scale;
    let x = middle(place.0.into(), place.1.into());
    let y = middle(line.sides.0.into(), line.sides.1.into());
    let is_in = |place: &Rect| place.x0 <= x && x <= place.x1 && place.y0 <= y && y <= place.y1;
    sheet.links.iter().find(|link| is_in(&link.place))
}
