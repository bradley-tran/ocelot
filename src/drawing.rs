//! What scripts have drawn on a canvas, and the texts on drawings.
//!
//! Letters made of blocks could not be read. So a drawing keeps its texts apart from its picture, and
//! the painter writes them over it like any other text.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use blitz_dom::NodeId;
use kurbo::{Point, Rect, Size, Vec2};
use resvg::tiny_skia::{Color, Pixmap};

use crate::cell_font::{CELL_H, CELL_W, char_width};
use crate::grid::{Rgb, blend};
use crate::screen::width;

/// How many texts a drawing keeps. Nobody could read more of them.
const MOST_LABELS: usize = 3_000;
/// Texts that are less strong than this cannot be seen.
pub const WEAKEST: f32 = 0.35;
/// How far the middle of a text can be from the middle of its row, in pixels.
const ROW_REACH: f64 = 13.0;
/// How different a text has to be from what is behind it. The same color would be 1.
const LEAST_CONTRAST: f32 = 1.5;

/// The drawings of a page, by the canvas that shows them.
pub type Drawings = HashMap<NodeId, Rc<RefCell<Drawing>>>;

/// How much memory the drawings of a page need. The engine for scripts does not know about it.
#[derive(Clone, Default)]
pub struct Memory(Rc<Cell<usize>>);

impl Memory {
    /// How much all of them can have together.
    const MOST: usize = 512 << 20;

    pub fn used(&self) -> usize {
        self.0.get()
    }

    /// Sets some aside, if there is enough.
    pub fn take(&self, size: usize) -> Option<Share> {
        let used = self.0.get().checked_add(size)?;
        (used <= Self::MOST).then(|| {
            self.0.set(used);
            Share(self.clone(), size)
        })
    }
}

/// Memory that is free again when this is gone.
pub struct Share(Memory, usize);

impl Drop for Share {
    fn drop(&mut self) {
        let Memory(used) = &self.0;
        used.set(used.get().saturating_sub(self.1));
    }
}

pub struct Drawing {
    pub width: u32,
    pub height: u32,
    /// Nothing until there is something to see.
    picture: Option<(Pixmap, Share)>,
    pub labels: Vec<Label>,
    /// Whether it cannot be seen through.
    is_solid: bool,
    /// Whether it shows something of another site, which scripts must not read.
    pub is_foreign: bool,
    /// Whether something has changed since it was last shown.
    pub is_new: bool,
    /// How many of its pixels are as wide and as high as one of the page, if that is known.
    pub scale: Cell<Option<Vec2>>,
    /// The rows of the page where it was last shown.
    pub rows: Cell<Option<(i64, i64)>>,
    memory: Memory,
}

/// A text on a drawing. All places and lengths are in pixels of the drawing.
#[derive(Clone, PartialEq, Debug)]
pub struct Label {
    pub text: String,
    /// The point that it was drawn at, in the middle of its height.
    pub at: Point,
    /// How much of it comes before that point.
    pub align: f64,
    /// Where it goes from there. This has the length 1.
    pub direction: Vec2,
    pub color: [f32; 4],
    pub is_bold: bool,
    pub is_italic: bool,
    /// Whether only the outlines of its letters were drawn.
    pub is_outline: bool,
    /// How much of it can still be seen through what has been drawn over it.
    pub strength: f32,
}

impl Label {
    /// How long it is if it is written along `direction`.
    fn length(&self, scale: Vec2) -> f64 {
        let across = Vec2::new(self.direction.x * scale.x, self.direction.y * scale.y);
        width(&self.text) as f64 * CELL_W * across.hypot()
    }

    /// Whether some of it could be in an area. This is quick, because it does not look at the letters.
    pub fn may_reach(&self, area: Rect, scale: Vec2) -> bool {
        // No letter takes more cells than it has bytes.
        let reach = self.text.len() as f64 * CELL_W * scale.x.max(scale.y);
        area.inflate(reach, reach).contains(self.at)
    }

    /// Places near its start, in the middle and near its end.
    pub fn points(&self, scale: Vec2) -> [Point; 3] {
        let length = self.length(scale);
        [0.1, 0.5, 0.9].map(|part| self.at + self.direction * ((part - self.align) * length))
    }
}

impl Drawing {
    pub fn new(width: u32, height: u32, is_solid: bool, memory: Memory) -> Self {
        Self {
            width,
            height,
            picture: None,
            labels: Vec::new(),
            is_solid,
            is_foreign: false,
            is_new: true,
            scale: Cell::new(None),
            rows: Cell::new(None),
            memory,
        }
    }

    /// Makes one from a finished picture, if there is enough memory.
    pub fn of(picture: Pixmap, memory: &Memory) -> Option<Self> {
        let mut drawing = Self::new(picture.width(), picture.height(), false, memory.clone());
        let share = memory.take(picture.data().len())?;
        drawing.picture = Some((picture, share));
        Some(drawing)
    }

    /// Starts again with an empty drawing.
    pub fn resize(&mut self, width: u32, height: u32) {
        let is_same = (width, height) == (self.width, self.height);
        (self.width, self.height) = (width, height);
        match &mut self.picture {
            Some((picture, _)) if is_same => picture.fill(ground(self.is_solid)),
            _ => self.picture = None,
        }
        self.labels.clear();
        self.is_foreign = false;
        self.is_new = true;
        self.scale.set(None);
    }

    pub fn picture(&self) -> Option<&Pixmap> {
        self.picture.as_ref().map(|(picture, _)| picture)
    }

    /// The picture to draw on. There is none if it would be empty or if it is too large.
    pub fn canvas(&mut self) -> Option<&mut Pixmap> {
        self.is_new = true;
        if self.picture.is_none() {
            let size = (self.width as usize * 4).checked_mul(self.height as usize)?;
            let share = self.memory.take(size)?;
            let mut picture = Pixmap::new(self.width, self.height)?;
            if self.is_solid {
                picture.fill(Color::BLACK);
            }
            self.picture = Some((picture, share));
        }
        self.picture.as_mut().map(|(picture, _)| picture)
    }

    /// What it looks like where nothing has been drawn.
    pub fn ground(&self) -> Color {
        ground(self.is_solid)
    }

    /// Whether anything has been drawn.
    pub fn is_empty(&self) -> bool {
        self.picture.is_none() && self.labels.is_empty()
    }

    fn known_scale(&self) -> Vec2 {
        self.scale.get().unwrap_or(Vec2::new(1.0, 1.0))
    }

    pub fn write(&mut self, label: Label) {
        self.is_new = true;
        write(&mut self.labels, label);
    }

    /// Weakens the texts under something that is as opaque as `opacity` says for a point. This also is
    /// how texts are erased.
    pub fn cover(&mut self, opacity: impl Fn(Point) -> f32) {
        let scale = self.known_scale();
        const EVERYWHERE: Rect =
            Rect::new(-f64::INFINITY, -f64::INFINITY, f64::INFINITY, f64::INFINITY);
        cover(&mut self.labels, scale, EVERYWHERE, opacity);
    }

    pub fn size(&self) -> Size {
        Size::new(self.width.into(), self.height.into())
    }
}

/// Adds a text in front of the others.
pub fn write(labels: &mut Vec<Label>, label: Label) {
    // Many draw the outlines of a text first and fill them afterwards, or the other way around.
    let is_twin = |other: &Label| {
        other.text == label.text
            && other.at.distance(label.at) < 2.0
            && other.align == label.align
            && other.direction == label.direction
    };
    if let Some(twin) = labels.iter().position(is_twin) {
        if label.is_outline && !labels[twin].is_outline {
            return;
        }
        labels.remove(twin);
    }
    if labels.len() >= MOST_LABELS {
        labels.drain(..MOST_LABELS / 10);
    }
    labels.push(label);
}

/// Weakens the texts under something in an area that is as opaque as `opacity` says for a point.
pub fn cover(labels: &mut Vec<Label>, scale: Vec2, area: Rect, opacity: impl Fn(Point) -> f32) {
    labels.retain_mut(|label| {
        if !label.may_reach(area, scale) {
            return true;
        }
        let mut covers = label.points(scale).map(&opacity);
        covers.sort_by(f32::total_cmp);
        // What most of it looks like is what counts.
        label.strength *= 1.0 - covers[1].clamp(0.0, 1.0);
        label.strength >= WEAKEST
    });
}

/// Finds the cells for the texts of a drawing that has the given size and fills the area `whole` of the
/// page, of which `cols` and `rows` are the cells. The last ones come first, because they are in front.
pub fn place<'a>(
    labels: &'a [Label],
    size: Size,
    whole: Rect,
    cols: &Range<i64>,
    rows: &Range<i64>,
) -> Vec<Placed<'a>> {
    let stretch = Vec2::new(whole.width() / size.width, whole.height() / size.height);
    let mut taken = Taken::default();
    let mut found: Vec<Placed> = Vec::new();
    for label in labels.iter().rev() {
        let at = whole.origin() + Vec2::new(label.at.x * stretch.x, label.at.y * stretch.y);
        let direction = Vec2::new(label.direction.x * stretch.x, label.direction.y * stretch.y);
        let place = Place {
            label,
            at,
            direction: direction / direction.hypot().max(f64::MIN_POSITIVE),
            cols,
            rows,
        };
        let mut choices = place.choices();
        let Some(choice) = choices.iter().position(|cells| taken.is_free(cells, label)) else {
            continue;
        };
        let cells = choices.swap_remove(choice);
        taken.add(&cells, label);
        found.push(Placed { label, cells });
        if choice > 0 && place.is_level() {
            taken.put_in_order(&mut found);
        }
    }
    found
}

/// The cells that have a text, with the letters there.
#[derive(Default)]
struct Taken<'a>(HashMap<(i64, i64), (&'a Label, char)>);

impl<'a> Taken<'a> {
    fn add(&mut self, cells: &[Spot], label: &'a Label) {
        for spot in cells {
            for cell in spot.cells() {
                self.0.insert(cell, (label, spot.c));
            }
        }
    }

    fn remove(&mut self, cells: &[Spot]) {
        for cell in cells.iter().flat_map(Spot::cells) {
            self.0.remove(&cell);
        }
    }

    fn is_free(&self, cells: &[Spot], label: &Label) -> bool {
        let is_other = |c: char, col, row| {
            // Texts with several colors are drawn in parts that touch each other. Those start where
            // the last one ends, while numbers beside an axis are centered on something.
            self.0.get(&(col, row)).is_some_and(|(other, next)| {
                let are_digits = c.is_ascii_digit() && next.is_ascii_digit();
                other.align != 0.0 || label.align != 0.0 || are_digits
            })
        };
        !cells.is_empty()
            && cells.iter().all(|&Spot { col, row, c }| {
                let end = col + char_width(c).max(1) as i64;
                (col..end).all(|col| !self.0.contains_key(&(col, row)))
                    && !is_other(c, col - 1, row)
                    && !is_other(c, end, row)
            })
    }

    /// The last text had no room beside another one of the same line. If it is the first one of them,
    /// it has to be over the other one, not below it.
    fn put_in_order(&mut self, found: &mut [Placed<'a>]) {
        let Some((last, others)) = found.split_last_mut() else {
            return;
        };
        let (Some(first), line) = (last.cells.first().copied(), last.label.at.y) else {
            return;
        };
        let is_after = |other: &&mut Placed| {
            let start = other.cells.first();
            start.is_some_and(|start| start.row == first.row - 1 && start.col > first.col)
                && other.label.at.y == line
        };
        let Some(other) = others.iter_mut().find(is_after) else {
            return;
        };
        let moved = |cells: &[Spot], rows: i64| -> Vec<Spot> {
            let cells = cells.iter();
            cells
                .map(|spot| Spot {
                    row: spot.row + rows,
                    ..*spot
                })
                .collect()
        };
        let (up, down) = (moved(&last.cells, -1), moved(&other.cells, 1));
        self.remove(&last.cells);
        self.remove(&other.cells);
        if self.is_free(&up, last.label) && self.is_free(&down, other.label) {
            (last.cells, other.cells) = (up, down);
        }
        self.add(&last.cells, last.label);
        self.add(&other.cells, other.label);
    }
}

fn ground(is_solid: bool) -> Color {
    if is_solid {
        Color::BLACK
    } else {
        Color::TRANSPARENT
    }
}

/// A character of a text, and the cell where it goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub col: i64,
    pub row: i64,
    pub c: char,
}

impl Spot {
    /// The cells that it takes.
    pub fn cells(&self) -> impl Iterator<Item = (i64, i64)> + use<> {
        let row = self.row;
        (self.col..self.col + char_width(self.c).max(1) as i64).map(move |col| (col, row))
    }
}

/// A text with the cells that it goes to.
pub struct Placed<'a> {
    pub label: &'a Label,
    pub cells: Vec<Spot>,
}

/// Where the painter wants to have a text.
struct Place<'a> {
    label: &'a Label,
    /// The same as in the label, but on the page.
    at: Point,
    direction: Vec2,
    cols: &'a Range<i64>,
    rows: &'a Range<i64>,
}

impl Place<'_> {
    /// Whether the whole text has the same height.
    fn is_level(&self) -> bool {
        self.direction.y.abs() < 0.1
    }

    /// The cells that would do, with the best ones first.
    fn choices(&self) -> Vec<Vec<Spot>> {
        // Texts that go across by less than this are written downwards.
        const UPRIGHT: f64 = 0.35;
        let text = self.label.text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        if self.direction.x.abs() < UPRIGHT {
            return self.upright(text);
        }
        let row = (self.at.y / CELL_H).floor() as i64;
        let length = width(text) as f64 * CELL_W * self.direction.y;
        let ends = [0.0, 1.0].map(|part| (part - self.label.align) * length);
        let far = if ends[0].abs() > ends[1].abs() {
            ends[0]
        } else {
            ends[1]
        };
        let last = ((self.at.y + far) / CELL_H).floor() as i64;
        let rows: Vec<_> = if self.is_level() || last == row {
            let middle = (row as f64 + 0.5) * CELL_H;
            let other = if self.at.y < middle { row - 1 } else { row + 1 };
            let distance = ((other as f64 + 0.5) * CELL_H - self.at.y).abs();
            let other = (distance <= ROW_REACH).then_some(other);
            [Some(row), other].into_iter().flatten().collect()
        } else {
            // One that goes askew has several rows for itself, so that its neighbors can have others.
            let step = if last < row { -1 } else { 1 };
            (0..=(last - row).abs())
                .map(|away| row + away * step)
                .collect()
        };
        let rows = rows.into_iter().filter(|row| self.rows.contains(row));
        rows.map(|row| self.level(text, row)).collect()
    }

    /// Writes the text into a row.
    fn level(&self, text: &str, row: i64) -> Vec<Spot> {
        let length = width(text) as i64;
        let room = self.cols.end - self.cols.start;
        let start = self.at.x - self.label.align * length as f64 * CELL_W;
        let mut col = (start / CELL_W).round() as i64;
        let middle = col + length / 2;
        if self.cols.contains(&middle) && length <= room {
            // The real letters would be narrower, so this one was not meant to stick out.
            col = col.clamp(self.cols.start, self.cols.end - length);
        }
        let mut spots = Vec::new();
        for c in text.chars() {
            let width = char_width(c) as i64;
            if col >= self.cols.start && col + width <= self.cols.end {
                spots.push(Spot { col, row, c });
            }
            col += width;
        }
        spots
    }

    /// Writes the letters below each other.
    fn upright(&self, text: &str) -> Vec<Vec<Spot>> {
        let room = (self.rows.end - self.rows.start).max(0) as usize;
        let mut letters: Vec<_> = text.chars().filter(|c| char_width(*c) > 0).collect();
        // The middle of it stays where it is, because it is longer this way.
        let length = letters.len() as f64 * CELL_W;
        let middle = self.at.y + self.direction.y * (0.5 - self.label.align) * length;
        if letters.len() > room {
            letters.truncate(room.saturating_sub(1));
            letters.push('⋮');
        }
        let count = letters.len() as i64;
        let start = (middle / CELL_H - count as f64 / 2.0).round() as i64;
        let start = start.clamp(
            self.rows.start,
            (self.rows.end - count).max(self.rows.start),
        );
        let col = (self.at.x / CELL_W).floor() as i64;
        let cols = [col, col - 1, col + 1].into_iter();
        let cols = cols.filter(|col| self.cols.contains(col));
        cols.map(|col| {
            let letters = letters.iter().enumerate().filter(|(_, c)| **c != ' ');
            letters
                .map(|(index, c)| Spot {
                    col,
                    row: start + index as i64,
                    c: *c,
                })
                .collect()
        })
        .collect()
    }
}

/// The color for a text of the given color, so that it can be read in front of another one.
pub fn readable(color: [f32; 4], under: Rgb) -> Rgb {
    let color = blend(color, under);
    if contrast(color, under) >= LEAST_CONTRAST {
        return color;
    }
    let [black, white] = [[0; 3], [255; 3]];
    if contrast(black, under) > contrast(white, under) {
        black
    } else {
        white
    }
}

/// How different two colors are for the eye, from 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f32 {
    let brightness = |color: Rgb| {
        let [r, g, b] = color.map(|value| (f32::from(value) / 255.0).powf(2.2));
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (brightness(a), brightness(b));
    (a / b).max(b / a)
}

/// How many pixels of a drawing are one of the page if it is shown in this size.
pub fn scale_in(drawing: &Drawing, shown: Size) -> Option<Vec2> {
    let is_shown =
        shown.width > 0.0 && shown.height > 0.0 && drawing.width > 0 && drawing.height > 0;
    is_shown.then(|| {
        Vec2::new(
            f64::from(drawing.width) / shown.width,
            f64::from(drawing.height) / shown.height,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(text: &str, x: f64, y: f64, align: f64) -> Label {
        Label {
            text: text.into(),
            at: Point::new(x, y),
            align,
            direction: Vec2::new(1.0, 0.0),
            color: [0.0, 0.0, 0.0, 1.0],
            is_bold: false,
            is_italic: false,
            is_outline: false,
            strength: 1.0,
        }
    }

    /// Shows where the texts of a drawing with 20 by 6 cells go.
    fn show(labels: Vec<Label>) -> Vec<String> {
        let mut drawing = Drawing::new(160, 96, false, Memory::default());
        for label in labels {
            drawing.write(label);
        }
        let mut rows = vec![vec![' '; 20]; 6];
        let whole = Rect::new(0.0, 0.0, 160.0, 96.0);
        for placed in place(&drawing.labels, drawing.size(), whole, &(0..20), &(0..6)) {
            for Spot { col, row, c } in placed.cells {
                rows[row as usize][col as usize] = c;
            }
        }
        let line = |row: Vec<char>| row.into_iter().collect::<String>().trim_end().to_owned();
        rows.into_iter().map(line).collect()
    }

    #[test]
    fn texts_go_to_the_cells_where_they_were_drawn() {
        let shown = show(vec![
            label("left", 0.0, 8.0, 0.0),
            label("middle", 80.0, 40.0, 0.5),
            label("right", 160.0, 88.0, 1.0),
        ]);
        assert_eq!(
            shown,
            ["left", "", "       middle", "", "", "               right"]
        );
    }

    #[test]
    fn a_text_whose_row_is_taken_goes_to_the_next_one_if_that_is_close() {
        // The middle of the second row is at 24.
        let close = show(vec![
            label("one", 0.0, 13.0, 0.0),
            label("two", 0.0, 8.0, 0.0),
        ]);
        assert_eq!(&close[..2], ["two", "one"]);
        let far = show(vec![
            label("one", 0.0, 9.0, 0.0),
            label("two", 0.0, 8.0, 0.0),
        ]);
        assert_eq!(&far[..2], ["two", ""]);
    }

    #[test]
    fn numbers_beside_each_other_do_not_look_like_one() {
        let numbers = show(vec![
            label("10", 40.0, 8.0, 0.5),
            label("20", 56.0, 8.0, 0.5),
        ]);
        assert_eq!(numbers[0], "      20");
        let numbers = show(vec![
            label("10", 40.0, 8.0, 0.0),
            label("20", 56.0, 8.0, 0.0),
        ]);
        assert_eq!(numbers[0], "       20");
        // The parts of a text are meant to touch.
        let parts = show(vec![
            label("ab", 40.0, 8.0, 0.0),
            label("cd", 56.0, 8.0, 0.0),
        ]);
        assert_eq!(parts[0], "     abcd");
    }

    #[test]
    fn texts_of_a_line_without_room_go_below_each_other_in_order() {
        for y in [4.0, 12.0] {
            let badge = show(vec![
                label("build", 24.0, 16.0 + y, 0.5),
                label("passing", 48.0, 16.0 + y, 0.5),
            ]);
            let rows: Vec<_> = badge.iter().filter(|row| !row.is_empty()).collect();
            assert_eq!(rows, [" build", "   passing"], "{y}");
        }
    }

    #[test]
    fn a_text_stays_in_the_drawing_unless_it_is_mostly_outside() {
        assert_eq!(show(vec![label("12345", 4.0, 8.0, 0.5)])[0], "12345");
        assert_eq!(show(vec![label("12345", -24.0, 8.0, 0.5)])[0], "");
        assert_eq!(show(vec![label("12345", -4.0, 8.0, 0.5)])[0], "45");
    }

    #[test]
    fn texts_that_go_up_are_written_below_each_other() {
        let mut title = label("Tons", 12.0, 48.0, 0.5);
        title.direction = Vec2::new(0.0, -1.0);
        assert_eq!(show(vec![title.clone()]), ["", " T", " o", " n", " s", ""]);
        title.text = "Emissions".into();
        assert_eq!(show(vec![title]), [" E", " m", " i", " s", " s", " ⋮"]);
    }

    #[test]
    fn texts_that_go_askew_make_room_for_each_other() {
        for direction in [Vec2::new(0.6, -0.8), Vec2::new(0.96, -0.28)] {
            let askew = |text: &str, x: f64| Label {
                direction,
                ..label(text, x, 8.0, 1.0)
            };
            let shown = show(vec![askew("January", 64.0), askew("February", 96.0)]);
            assert_eq!(&shown[..3], ["    February", " January", ""]);
        }
    }

    #[test]
    fn what_is_drawn_over_a_text_hides_it() {
        let mut drawing = Drawing::new(160, 96, false, Memory::default());
        drawing.write(label("left", 0.0, 8.0, 0.0));
        drawing.write(label("right", 100.0, 8.0, 0.0));
        let covered = |alpha| move |at: Point| if at.x < 50.0 { alpha } else { 0.0 };
        drawing.cover(covered(0.3));
        assert_eq!(drawing.labels.len(), 2);
        drawing.cover(covered(0.6));
        let left: Vec<_> = drawing.labels.iter().map(|label| &*label.text).collect();
        assert_eq!(left, ["right"]);
    }

    #[test]
    fn an_outline_does_not_show_a_text_twice() {
        let mut drawing = Drawing::new(160, 96, false, Memory::default());
        let outline = Label {
            is_outline: true,
            ..label("a", 9.0, 8.0, 0.0)
        };
        drawing.write(outline.clone());
        drawing.write(label("a", 9.0, 8.0, 0.0));
        drawing.write(outline);
        assert_eq!(drawing.labels, [label("a", 9.0, 8.0, 0.0)]);
    }

    #[test]
    fn texts_are_readable_on_their_own_color() {
        assert_eq!(readable([1.0, 1.0, 1.0, 1.0], [250; 3]), [0; 3]);
        assert_eq!(readable([0.0, 0.0, 0.0, 1.0], [10; 3]), [255; 3]);
        assert_eq!(readable([1.0, 0.0, 0.0, 1.0], [255; 3]), [255, 0, 0]);
    }

    #[test]
    fn memory_is_free_again_when_a_drawing_is_gone() {
        let memory = Memory::default();
        let mut drawing = Drawing::new(100, 100, false, memory.clone());
        assert!(drawing.canvas().is_some());
        assert_eq!(memory.used(), 40_000);
        drop(drawing);
        assert_eq!(memory.used(), 0);
        let mut large = Drawing::new(20_000, 20_000, false, memory.clone());
        assert!(large.canvas().is_none());
    }
}
