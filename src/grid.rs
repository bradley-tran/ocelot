//! A page drawn as terminal cells.

mod groups;
pub mod holes;
mod large;
mod lines;

use std::collections::HashSet;
use std::fmt::Write;
use std::ops::Range;

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::cell_font::{
    AS_EMOJI, AS_TEXT, can_be_emoji, char_width, is_accent, is_layout_control, is_private_use,
};
use crate::colors::{
    Behind, darkened, darkened_text, fades_on, is_dark, is_readable, plain_on, text_on,
};
use crate::filters::Filter;
use crate::gallery::Seat;
use crate::picture::blocks_of;
use crate::prints::{Print, Tile};
use crate::screen::width;
use crate::wash::{Wash, Washes};
use groups::{Group, Sight, shines_through};
use lines::{Lines, is_line};

pub use groups::{Mask, Purpose, Share, mix};
pub use lines::{Frame, Line, Stroke};

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Style {
    pub fg: Rgb,
    pub bg: Rgb,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

/// Everything about a cell except for its text.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
struct Look {
    style: Style,
    action: Option<Id>,
    image: Option<Id>,
    /// The frame that is seen here, or the area that scrolls by itself.
    frame: Option<Id>,
    /// Nothing if the cell has no text, or only had it before something covered it.
    piece: Option<Piece>,
    /// Counts while the page is drawn, and when it is [made dark](Grid::darken) afterwards.
    behind: Behind,
    /// Set if the terminal can draw this part of a picture better than the cell does.
    sharp: Option<Sharp>,
    /// How many areas and boxes that stay in sight were there already when this was put in front of what they are in.
    /// It lies over those.
    layer: u16,
}

/// A cell of a picture that is on the list of `prints.rs`.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Sharp {
    /// Its place on that list.
    pub print: Id,
    /// What can be seen where the picture is clear. Nothing if it is not clear anywhere in the cell.
    pub under: Option<Rgb>,
    /// What lies over the picture, but not over what is under it.
    pub wash: Wash,
}

impl Sharp {
    /// Puts a color over all that can be seen.
    fn tint(&mut self, color: [f32; 4]) {
        self.wash = self.wash.behind(color);
        self.under = self.under.map(|under| blend(color, under));
    }

    /// What this looks like if only `share` of it is seen, and `other` in the rest. Nothing if that is another
    /// picture.
    fn mixed(self, other: Self, share: f32) -> Option<Self> {
        let under = match (self.under, other.under) {
            (Some(own), Some(other)) => Some(mix(own, other, share)),
            (None, None) => None,
            _ => return None,
        };
        (self.print == other.print).then(|| Self {
            under,
            wash: self.wash.mixed(other.wash, share),
            ..self
        })
    }
}

impl Look {
    /// Hides everything behind a color.
    fn cover(&mut self, color: [f32; 4], layer: Option<u16>) {
        self.style.bg = blend(color, self.style.bg);
        self.style.underline = false;
        self.style.strike = false;
        self.action = None;
        self.image = None;
        self.frame = None;
        self.piece = None;
        self.behind = Behind::Color;
        self.sharp = None;
        self.layer = layer.unwrap_or(self.layer);
    }

    /// Changes the background. Texts keep their color as long as they can be read.
    fn tint(&mut self, color: [f32; 4]) {
        if let Some(sharp) = &mut self.sharp {
            sharp.tint(color);
        }
        let style = &mut self.style;
        style.bg = blend(color, style.bg);
        // Pictures consist of both colors of their cells.
        if self.piece.is_none() || !is_readable(style.fg, style.bg) {
            style.fg = blend(color, style.fg);
        }
    }
}

/// Text that belongs together, such as a paragraph.
#[derive(Clone, Copy, PartialEq, Default, Debug, Serialize, Deserialize)]
pub struct Piece {
    /// These are in the order in which people read the page.
    pub id: Id,
    pub line: LineStart,
    /// Set if the letters are large, which means that they are two rows high and twice as wide as others.
    pub half: Option<Half>,
}

/// Which part of a large letter is in a cell.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Half {
    Upper,
    Lower,
}

/// What a line of a text is to the one before it.
#[derive(Clone, Copy, PartialEq, Default, Debug, Serialize, Deserialize)]
pub enum LineStart {
    /// The text starts here, or the page wants a new line, as in code.
    #[default]
    New,
    /// There was no room for another word. The space before it is not on screen.
    Wrapped,
    /// It starts in the middle of a word, or between letters that have no spaces between them.
    InWord,
}

/// What [`Grid::mark`] puts in cells. No page can have this as text.
const MARK: char = '\0';
/// What the right half of a wide letter has as its letter. No page can have this as text either.
const REST: char = '\u{1}';
/// What the cells of a large letter have that it does not have in the usual size. No page can have this as text.
const PAD: char = '\u{2}';

/// How much the colors of a gradient or picture can change from one cell to the next, out of 255.
const SHADE: u8 = 16;

/// Cells next to each other that look the same.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
struct Run {
    /// The column after the last one. The first one is where the run before this one ends.
    end: u32,
    look: Look,
}

/// The cells of a row. Most of them look like those next to them, and most rows end with empty cells, so
/// none of that is stored for each cell. A long page has millions of them.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
struct Row {
    /// The cells after these show a space.
    #[serde(with = "text")]
    letters: Vec<char>,
    /// Accents and the like, with the column of the letter that they belong to, from left to right.
    marks: Vec<(u32, char)>,
    /// The cells after these look like the blank cells of the grid, which most functions want to know.
    runs: Vec<Run>,
}

/// Sends letters as text, which takes the least space.
mod text {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(letters: &[char], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&letters.iter().collect::<String>())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<char>, D::Error> {
        Ok(String::deserialize(from)?.chars().collect())
    }
}

/// Sends rows that are equal to the one above only once. A PDF has thousands of them.
mod rows {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    use super::Row;

    /// A page that is taken over by somebody could say that it has far more than there is memory for.
    const MOST: usize = 1 << 22;

    pub fn serialize<S: Serializer>(rows: &[Row], to: S) -> Result<S::Ok, S::Error> {
        let parts: Vec<_> = rows.chunk_by(|a, b| a == b).collect();
        to.collect_seq(parts.iter().map(|part| (part.len(), &part[0])))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Row>, D::Error> {
        let parts = Vec::<(usize, Row)>::deserialize(from)?;
        let mut rows = Vec::new();
        for (count, row) in parts {
            if count > MOST - rows.len() {
                return Err(D::Error::custom("the page is too long"));
            }
            rows.extend(std::iter::repeat_n(row, count));
        }
        Ok(rows)
    }
}

impl Row {
    fn letter(&self, col: usize) -> char {
        self.letters.get(col).copied().unwrap_or(' ')
    }

    fn set_letter(&mut self, col: usize, letter: char) {
        if col >= self.letters.len() {
            if letter == ' ' {
                return;
            }
            self.letters.resize(col + 1, ' ');
        }
        self.letters[col] = letter;
    }

    /// What belongs to the letter in a cell.
    fn marks(&self, col: usize) -> &[(u32, char)] {
        if self.marks.is_empty() {
            return &[];
        }
        let end = self.marks.partition_point(|(at, _)| *at as usize <= col);
        let start = self.marks[..end].partition_point(|(at, _)| (*at as usize) < col);
        &self.marks[start..end]
    }

    fn add_mark(&mut self, col: usize, mark: char) {
        let place = self.marks.partition_point(|(at, _)| *at as usize <= col);
        self.marks.insert(place, (col as u32, mark));
        if col >= self.letters.len() {
            self.letters.resize(col + 1, ' ');
        }
    }

    /// Empties some cells.
    fn clear(&mut self, cols: Range<usize>) {
        if !self.marks.is_empty() {
            self.marks.retain(|(at, _)| !cols.contains(&(*at as usize)));
        }
        if cols.end >= self.letters.len() {
            self.letters.truncate(cols.start);
        } else {
            self.letters[cols].fill(' ');
        }
    }

    /// The letter in a cell with its marks. Empty for the right half of a wide letter.
    fn text(&self, col: usize) -> String {
        let letter = Some(self.letter(col)).filter(|letter| *letter != REST);
        let marks = self.marks(col).iter().map(|(_, mark)| *mark);
        letter.into_iter().chain(marks).collect()
    }

    /// The column of the letter that a cell belongs to, if that has several of them.
    fn home(&self, col: usize) -> usize {
        /// The last cell of a large and wide letter is so far away from it.
        const FARTHEST: usize = 3;
        let mut cols = (col.saturating_sub(FARTHEST)..=col).rev();
        let home = cols.find(|col| !matches!(self.letter(*col), PAD | REST));
        home.unwrap_or(col)
    }

    fn set_text(&mut self, col: usize, text: &str) {
        self.clear(col..col + 1);
        let mut text = text.chars();
        self.set_letter(col, text.next().unwrap_or(REST));
        text.for_each(|mark| self.add_mark(col, mark));
    }

    fn write(&self, out: &mut String, cols: Range<usize>) {
        let known = cols.start.min(self.letters.len())..cols.end.min(self.letters.len());
        let spaces = cols.len() - known.len();
        for col in known {
            if col > cols.start && self.is_rest_of_emoji(col) {
                continue;
            }
            match self.letters[col] {
                REST => {}
                PAD => out.push(' '),
                letter => out.push(letter),
            }
            out.extend(self.marks(col).iter().map(|(_, mark)| mark));
        }
        out.extend(std::iter::repeat_n(' ', spaces));
    }

    /// Whether a cell only looks empty because the emoji before it needs it.
    fn is_rest_of_emoji(&self, col: usize) -> bool {
        let before = col.checked_sub(1).filter(|_| !self.marks.is_empty());
        before.is_some_and(|before| {
            self.letter(col) == ' '
                && self.marks(col).is_empty()
                && is_emoji(self.letter(before), self.marks(before))
        })
    }

    /// The same for a terminal. Some take fewer cells for a word than it has here, because they join several letters
    /// to one, such as a family of emojis or some letters in Hindi. And a sign like `♥` gets twice as wide if the page
    /// wants it to be an emoji. So what comes after such a word is put where it belongs.
    fn write_words(&self, out: &mut String, cols: Range<usize>) {
        if !self.has_joined(&cols) {
            return self.write(out, cols);
        }
        let mut next = cols.start;
        while next < cols.end {
            let end_of = |is_blank: bool, from: usize| {
                let mut rest = from..cols.end;
                let end = rest.find(|col| (self.letter(*col) == ' ') != is_blank);
                end.unwrap_or(cols.end)
            };
            let start = end_of(true, next);
            self.write(out, next..start);
            let word = start..end_of(false, start);
            next = word.end;
            if !self.has_joined(&word) {
                self.write(out, word);
                continue;
            }
            // Emojis can only be wide if there is nothing beside them.
            let is_emoji = |col: &usize| is_emoji(self.letter(*col), self.marks(*col));
            let count = word.clone().filter(is_emoji).count();
            let has_room = end_of(true, word.end) - word.end >= count;
            next += if has_room { count } else { 0 };
            out.extend(std::iter::repeat_n(' ', next - start));
            let _ = write!(out, "\x1b[{}G", start + 1);
            for col in word {
                let is_narrow = is_emoji(&col) && !has_room;
                out.extend(self.text(col).chars().filter(|c| match *c {
                    AS_TEXT => false,
                    AS_EMOJI => !is_narrow,
                    _ => true,
                }));
            }
            let _ = write!(out, "\x1b[{}G", next + 1);
        }
    }

    /// Whether a terminal could have another width for some of these cells.
    fn has_joined(&self, cols: &Range<usize>) -> bool {
        let is_tone = |letter: &char| matches!(letter, '\u{1F3FB}'..='\u{1F3FF}');
        let end = cols.end.min(self.letters.len());
        let mut marks = self.marks.iter();
        marks.any(|(col, mark)| cols.contains(&(*col as usize)) && !is_accent(*mark))
            || self.letters[cols.start.min(end)..end].iter().any(is_tone)
    }

    fn is_text(&self, col: usize) -> bool {
        let is_pad = self.letter(col) == PAD;
        let col = if is_pad { self.home(col) } else { col };
        // The blocks that pictures are made of are not text.
        let is_blank = |c| {
            matches!(
                c,
                ' ' | MARK | REST | PAD | '▌' | '▐' | '\u{1FB00}'..='\u{1FB3B}'
            )
        };
        !is_blank(self.letter(col)) || !self.marks(col).is_empty()
    }

    /// Whether some cells have nothing to see except for their background.
    fn is_blank(&self, cols: Range<usize>) -> bool {
        let end = cols.end.min(self.letters.len());
        let mut letters = self.letters.iter().enumerate().take(end).skip(cols.start);
        // A page can also have such letters as text.
        let is_drawn = |col| self.look(col).is_none_or(|look| look.piece.is_none());
        let mut marks = self.marks.iter();
        let mut runs = self.runs(cols.clone());
        letters.all(|(col, letter)| match *letter {
            REST => true,
            PAD => !self.is_text(col),
            letter => letter.is_whitespace() || (is_line(letter) && is_drawn(col)),
        }) && !marks.any(|(at, _)| cols.contains(&(*at as usize)))
            && runs.all(|(_, look)| look.image.is_none())
    }

    fn look(&self, col: usize) -> Option<&Look> {
        let index = self.runs.partition_point(|run| run.end as usize <= col);
        self.runs.get(index).map(|run| &run.look)
    }

    /// The runs in some columns, and where each of them starts and ends there.
    fn runs(&self, cols: Range<usize>) -> impl Iterator<Item = (Range<usize>, &Look)> {
        let first = (self.runs).partition_point(|run| run.end as usize <= cols.start);
        let mut start = cols.start;
        let runs = self.runs[first..].iter().map(move |run| {
            let end = (run.end as usize).min(cols.end);
            (std::mem::replace(&mut start, end)..end, &run.look)
        });
        runs.take_while(|(cols, _)| !cols.is_empty())
    }

    /// Makes a run start at a column, and gives its position.
    fn split(&mut self, col: usize, blank: Look) -> usize {
        let end = col as u32;
        let index = self.runs.partition_point(|run| run.end <= end);
        let start = match index.checked_sub(1) {
            Some(last) => self.runs[last].end,
            None => 0,
        };
        if start == end {
            return index;
        }
        let look = self.runs.get(index).map_or(blank, |run| run.look);
        self.runs.insert(index, Run { end, look });
        index + 1
    }

    /// Changes what some cells look like.
    fn change(&mut self, cols: Range<usize>, blank: Look, change: impl Fn(&mut Look)) {
        if cols.is_empty() {
            return;
        }
        let first = self.split(cols.start, blank);
        let end = self.split(cols.end, blank);
        for run in &mut self.runs[first..end] {
            change(&mut run.look);
        }
        // Some of them can be like their neighbors now.
        let mut last = first.saturating_sub(1);
        let end = self.runs.len().min(end + 1);
        for index in last + 1..end {
            if self.runs[index].look == self.runs[last].look {
                self.runs[last].end = self.runs[index].end;
            } else {
                last += 1;
                self.runs[last] = self.runs[index];
            }
        }
        self.runs.drain(last + 1..end);
        self.runs.pop_if(|run| run.look == blank);
    }

    /// Changes what some cells look like, each in its own way.
    fn change_each(
        &mut self,
        cols: Range<usize>,
        blank: Look,
        mut change: impl FnMut(usize, &mut Look),
    ) {
        if cols.is_empty() {
            return;
        }
        let first = self.split(cols.start, blank);
        let end = self.split(cols.end, blank);
        let after = self.runs.split_off(end);
        let mut start = cols.start;
        for run in self.runs.split_off(first) {
            for col in start..run.end as usize {
                let mut look = run.look;
                change(col, &mut look);
                self.add_run(col..col + 1, blank, look);
            }
            start = run.end as usize;
        }
        for run in after {
            self.add_run(start..run.end as usize, blank, run.look);
            start = run.end as usize;
        }
        self.runs.pop_if(|run| run.look == blank);
    }

    /// Whether nothing has been drawn in a column or after it.
    fn ends_before(&self, col: usize) -> bool {
        let end = self.runs.last().map_or(0, |run| run.end as usize);
        self.letters.len().max(end) <= col
    }

    /// Changes what cells look like that are after all others. Most text is drawn from left to right, so
    /// this is faster than [`Self::change`], and does the same.
    fn add_run(&mut self, cols: Range<usize>, blank: Look, look: Look) {
        let (start, end) = (cols.start as u32, cols.end as u32);
        if self.runs.last().map_or(0, |run| run.end) < start {
            self.runs.push(Run {
                end: start,
                look: blank,
            });
        }
        match self.runs.last_mut().filter(|run| run.look == look) {
            Some(run) => run.end = end,
            None => self.runs.push(Run { end, look }),
        }
    }

    /// Removes the wide letters that are only partly in the given columns, which are about to get something
    /// else.
    fn cut(&mut self, cols: Range<usize>) {
        if cols.is_empty() {
            return;
        }
        if cols.start > 0 && self.letter(cols.start) == REST {
            self.clear(cols.start - 1..cols.start);
        }
        if self.letter(cols.end) == REST {
            self.letters[cols.end] = ' ';
        }
    }

    /// Whether these can be the cells of a row in a grid with this many columns.
    fn is_valid(&self, cols: usize) -> bool {
        let is_text = |c: char| !c.is_control() && !is_layout_control(c);
        let mut needs_rest = false;
        let mut letters = self.letters.iter();
        let has_letters = letters.all(|letter| {
            let is_rest = *letter == REST;
            let is_right = is_rest == needs_rest;
            let width = char_width(*letter);
            needs_rest = !is_rest && width == 2;
            // The last ones only show something if they belong to a large letter, see `large.rs`.
            let is_known = is_rest || *letter == PAD;
            is_right && (is_known || (is_text(*letter) && (1..=2).contains(&width)))
        });
        let has_marks = self.marks.is_sorted_by_key(|(at, _)| at)
            && self.marks.iter().all(|(at, mark)| {
                let letter = self.letters.get(*at as usize);
                letter.is_some_and(|letter| !matches!(*letter, REST | PAD))
                    && is_text(*mark)
                    && !is_private_use(*mark)
                    && char_width(*mark) == 0
            });
        let mut end = 0;
        let mut runs = self.runs.iter();
        let has_runs = runs.all(|run| std::mem::replace(&mut end, run.end) < run.end);
        self.letters.len() <= cols
            && has_letters
            && !needs_rest
            && has_marks
            && has_runs
            && end as usize <= cols
    }
}

/// What becomes of a picture on a page that is made dark.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum InTheDark {
    /// It can be seen on a dark ground.
    Fits,
    /// A part of it could not be seen there.
    NeedsLight,
    /// It is on a light sheet, which becomes dark with everything on it.
    Turns,
}

/// A cell on its own, which is easier to move around than a part of a [`Row`].
#[derive(Clone)]
struct Cell {
    /// The letter and its marks. Empty for the right half of a wide letter.
    text: String,
    look: Look,
}

impl Cell {
    fn is_wide(&self) -> bool {
        // Most cells have a simple letter or a space.
        self.text.len() > 1 && width(&self.text) > 1
    }
}

/// A letter of a text.
pub struct Shown<'a> {
    /// The one that it stands on, if it is in two.
    pub row: usize,
    pub col: usize,
    pub piece: Piece,
    pub letter: char,
    /// How many rows it is in.
    pub height: usize,
    marks: &'a [(u32, char)],
}

impl Shown<'_> {
    /// The letter and what belongs to it.
    pub fn text(&self) -> impl Iterator<Item = char> {
        std::iter::once(self.letter).chain(self.marks.iter().map(|(_, mark)| *mark))
    }

    /// How many cells it has beside each other.
    pub fn width(&self) -> usize {
        match is_emoji(self.letter, self.marks) {
            true => 2 * cells_of(self.letter, self.piece.half),
            false => cells_of(self.letter, self.piece.half),
        }
    }

    pub fn is_space(&self) -> bool {
        self.letter.is_whitespace() && self.marks.is_empty()
    }

    /// The letter, if it is one that all keyboards have.
    pub fn only_ascii(&self) -> Option<char> {
        (self.letter.is_ascii() && self.marks.is_empty()).then_some(self.letter)
    }
}

/// Whether a letter with these marks is a sign like `♥` that the page wants to be an emoji. It has two cells then, and the
/// second one looks empty.
fn is_emoji(letter: char, marks: &[(u32, char)]) -> bool {
    marks.iter().any(|(_, mark)| *mark == AS_EMOJI) && can_be_emoji(letter)
}

/// How many cells a letter has beside each other.
fn cells_of(letter: char, half: Option<Half>) -> usize {
    char_width(letter) * if half.is_some() { 2 } else { 1 }
}

/// Identifies an action, image or frame by its position in the page's list of them.
pub type Id = u32;

/// How much to add to the numbers in a frame, because the page around it has numbers of its own.
#[derive(Clone, Copy)]
pub struct Shift {
    pub action: Id,
    pub image: Id,
    pub piece: Id,
    pub print: Id,
}

/// Whether two numbers from different grids stand for the same.
pub type Same<'a> = &'a dyn Fn(Id, Id) -> bool;

impl Shift {
    fn apply(self, look: &mut Look) {
        look.action = look.action.map(|id| id + self.action);
        look.image = look.image.map(|id| id + self.image);
        if let Some(piece) = &mut look.piece {
            piece.id += self.piece;
        }
        if let Some(sharp) = &mut look.sharp {
            sharp.print += self.print;
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Grid {
    pub cols: usize,
    /// What cells look like where nothing has been drawn.
    blank: Look,
    #[serde(with = "rows")]
    rows: Vec<Row>,
    /// Characters drawn over other characters, which means the page's layout did not fit the grid.
    pub collisions: usize,
    /// Those that are being drawn, from the outermost one.
    #[serde(skip)]
    groups: Vec<Group>,
    #[serde(skip)]
    lines: Lines,
    /// How many of the groups do not matter, because something is drawn that is not beside what is in them.
    #[serde(skip)]
    pub outer_groups: usize,
    /// What gets a place in front of others from now on, see [`Look::layer`]. If this is nothing, all stays as it is.
    pub layer: Option<u16>,
}

impl Grid {
    pub fn new(cols: usize, rows: usize, background: Rgb) -> Self {
        let style = Style {
            fg: [0; 3],
            bg: background,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
        };
        let blank = Look {
            style,
            action: None,
            image: None,
            frame: None,
            piece: None,
            behind: Behind::Color,
            sharp: None,
            layer: 0,
        };
        Self {
            cols,
            rows: vec![Row::default(); rows],
            blank,
            collisions: 0,
            groups: Vec::new(),
            lines: Lines::default(),
            outer_groups: 0,
            layer: Some(0),
        }
    }

    /// Whether a grid from the process of a page can be shown. That process runs the page's scripts,
    /// so it could be made to send terminal commands as text, or rows that do not fit.
    pub fn is_valid(&self) -> bool {
        // No terminal is wider than this, and rows below the page are filled with this many cells.
        let is_real = self.cols <= usize::from(u16::MAX);
        is_real && self.rows.iter().all(|row| row.is_valid(self.cols))
    }

    /// Puts any text in a cell, as only the process of a page that has been taken over would.
    #[cfg(test)]
    pub fn smuggle(&mut self, text: &str) {
        self.rows[0].set_text(0, text);
    }

    /// Hides everything in an area behind the video that plays, which is on the list of pictures. If it `keeps` what
    /// people can read or pick there, only pictures and colors are hidden.
    pub fn show_video(&mut self, cols: Range<i64>, rows: Range<i64>, print: Id, keeps: bool) {
        const DARK: Rgb = [0; 3];
        let sharp = Sharp {
            print,
            under: None,
            wash: Wash::default(),
        };
        let area = self.inside(cols.clone(), rows.clone());
        self.hide_lines(&area.0, &area.1);
        for row in rows {
            for col in cols.clone() {
                if keeps && self.is_text(col, row) {
                    continue;
                }
                let (place, colors) = ((col, row), [DARK; 2]);
                // With a space, the cell would be empty, and something else could be written there.
                let behind = Behind::Picture;
                self.put_picture(place, '▌', colors, behind, !keeps, Some(sharp));
            }
        }
    }

    /// Makes some cells the place of a page on white paper, which is on the list of pictures. This is far faster than
    /// to put a picture in each cell.
    pub fn put_sheet(&mut self, cols: Range<usize>, rows: Range<usize>, print: Id) {
        let sharp = Sharp {
            print,
            under: None,
            wash: Wash::default(),
        };
        let blank = self.blank;
        for row in &mut self.rows[rows] {
            row.change(cols.clone(), blank, |look| {
                (look.style.fg, look.style.bg) = ([255; 3], [255; 3]);
                (look.behind, look.sharp) = (Behind::Sheet, Some(sharp));
            });
        }
    }

    /// Whether a cell has text or an icon.
    fn is_text(&self, col: i64, row: i64) -> bool {
        let look = self.index(col, row);
        let look = look.and_then(|(col, row)| self.rows[row].look(col));
        look.is_some_and(|look| look.piece.is_some() || look.behind == Behind::Emblem)
    }

    /// Makes a cell belong to a picture, whether that is on the list or not.
    #[cfg(test)]
    pub fn refer_to_print(&mut self, print: Id) {
        let sharp = Sharp {
            print,
            under: None,
            wash: Wash::default(),
        };
        self.change(0..1, 0..1, |look| look.sharp = Some(sharp));
    }

    pub fn height(&self) -> usize {
        self.rows.len()
    }

    pub fn background(&self, col: i64, row: i64) -> Rgb {
        self.behind(col, row).1
    }

    /// The columns and rows of an area that are in the grid.
    fn inside(&self, cols: Range<i64>, rows: Range<i64>) -> (Range<usize>, Range<usize>) {
        let clamp = |range: Range<i64>, end: usize| {
            let [start, end] = [range.start, range.end].map(|it| it.clamp(0, end as i64) as usize);
            start..end.max(start)
        };
        (clamp(cols, self.cols), clamp(rows, self.rows.len()))
    }

    /// Paints a background over an area, hiding whatever was drawn there.
    pub fn fill(&mut self, cols: Range<i64>, rows: Range<i64>, color: [f32; 4]) {
        if color[3] <= 0.5 {
            return self.color(cols, rows, color);
        }
        let (blank, layer) = (self.blank, self.layer);
        let (cols, rows) = self.inside(cols, rows);
        self.lines.cover(&cols, &rows);
        let [r, g, b, alpha] = color;
        for row in rows {
            let row = self.row_mut(row);
            let is_picture = |(_, look): (_, &Look)| shines_through(look);
            let shows_picture = alpha < 1.0 && row.runs(cols.clone()).any(is_picture);
            let before = shows_picture.then(|| row.clone());
            let color = if shows_picture { [r, g, b, 1.0] } else { color };
            row.cut(cols.clone());
            row.clear(cols.clone());
            row.change(cols.clone(), blank, |look| look.cover(color, layer));
            if let Some(before) = before {
                row.let_through(&before, Sight::even(alpha), blank);
            }
        }
    }

    /// Paints a background behind what is in an area.
    pub fn color(&mut self, cols: Range<i64>, rows: Range<i64>, color: [f32; 4]) {
        self.change(cols, rows, |look| look.tint(color));
    }

    /// Paints a background with a color for each column in a part of a row. It hides whatever was drawn there,
    /// or is only in front of it.
    pub fn shade(
        &mut self,
        cols: Range<usize>,
        row: usize,
        hides: bool,
        color: impl Fn(usize) -> [f32; 4],
    ) {
        let (blank, layer) = (self.blank, self.layer);
        let row = self.row_mut(row);
        if hides {
            row.cut(cols.clone());
            row.clear(cols.clone());
        }
        row.change_each(cols, blank, |col, look| {
            match hides {
                true => look.cover(color(col), layer),
                false => look.tint(color(col)),
            }
            if look.behind == Behind::Color {
                look.behind = Behind::Shades;
            }
        });
    }

    /// Notes that something covers an area, one row or cell at a time. The lines between these are hidden too.
    pub fn hide_lines(&mut self, cols: &Range<usize>, rows: &Range<usize>) {
        self.lines.cover(cols, rows);
    }

    /// Notes that the page has a picture in an area that is not shown.
    pub fn miss_picture(&mut self, cols: Range<i64>, rows: Range<i64>) {
        self.change(cols, rows, |look| {
            if look.behind == Behind::Color {
                look.behind = Behind::Missing;
            }
        });
    }

    /// The colors of a cell and of what is behind its text.
    #[cfg(test)]
    pub fn colors(&self, col: usize, row: usize) -> [Rgb; 2] {
        let style = self.rows[row].look(col).unwrap_or(&self.blank).style;
        [style.fg, style.bg]
    }

    /// What is behind the text of a cell, and its color.
    pub fn behind(&self, col: i64, row: i64) -> (Behind, Rgb) {
        let look = self.index(col, row);
        let look = look.and_then(|(col, row)| self.rows[row].look(col));
        let look = look.unwrap_or(&self.blank);
        (look.behind, look.style.bg)
    }

    fn change(&mut self, cols: Range<i64>, rows: Range<i64>, change: impl Fn(&mut Look)) {
        let blank = self.blank;
        let (cols, rows) = self.inside(cols, rows);
        for row in rows {
            self.row_mut(row).change(cols.clone(), blank, &change);
        }
    }

    /// Makes an area do something when it is picked.
    pub fn set_action(&mut self, cols: Range<i64>, rows: Range<i64>, action: Id) {
        self.change(cols, rows, |look| look.action = Some(action));
    }

    /// The same where there is nothing to pick yet.
    pub fn add_action(&mut self, cols: Range<i64>, rows: Range<i64>, action: Id) {
        self.change(cols, rows, |look| {
            look.action.get_or_insert(action);
        });
    }

    /// Marks cells that should get something later if nothing covers them until then. Gives back their
    /// text, for [`Self::unmark`].
    pub fn mark(&mut self, cols: Range<i64>, row: i64) -> Vec<String> {
        let mark = |col| {
            let (col, row) = self.index(col, row)?;
            let row = self.row_mut(row);
            let text = row.text(col);
            row.set_text(col, MARK.encode_utf8(&mut [0; 4]));
            Some(text)
        };
        cols.map(mark).map(Option::unwrap_or_default).collect()
    }

    /// Puts the text back where nothing has covered the marks, and says whether that is everywhere.
    pub fn unmark(&mut self, cols: Range<i64>, row: i64, texts: Vec<String>) -> bool {
        let mut is_free = true;
        for (col, text) in cols.zip(texts) {
            match self.index(col, row) {
                Some((col, row)) if self.rows[row].letter(col) == MARK => {
                    self.rows[row].set_text(col, &text);
                }
                _ => is_free = false,
            }
        }
        is_free
    }

    /// Whether a cell only has a background, also if it is a space in a text.
    pub fn is_space(&self, col: i64, row: i64) -> bool {
        self.index(col, row).is_some_and(|(col, row)| {
            let row = &self.rows[row];
            let col = row.home(col);
            row.letter(col) == ' ' && row.marks(col).is_empty()
        })
    }

    /// Ends a text with `…` that goes on beyond the first ones of these columns. Nothing of it is in the others then.
    pub fn elide(&mut self, row: i64, cols: Range<i64>, beyond: i64) {
        let end = cols.end;
        let (cols, rows) = self.inside(cols.start..beyond.max(end), row..row + 1);
        let end = (end.max(0) as usize).min(cols.end);
        let Some(row) = rows.into_iter().next().filter(|_| cols.start < end) else {
            return;
        };
        let blank = self.blank;
        let row = self.row_mut(row);
        // The parts of large letters are not worth the trouble.
        let is_large = |look: &Look| look.piece.is_some_and(|piece| piece.half.is_some());
        if row.runs(cols.clone()).any(|(_, look)| is_large(look)) {
            return;
        }
        row.cut(end..cols.end);
        row.clear(end..cols.end);
        let Some(last) = (cols.start..end).rev().find(|col| row.is_text(*col)) else {
            return;
        };
        let look = row.look(last).copied().unwrap_or(blank);
        let mut col = last + char_width(row.letter(last)).max(1);
        if col >= end {
            // A wide letter makes more room than that.
            row.clear(last..end);
            col = last;
        }
        row.set_text(col, "…");
        row.change(col..col + 1, blank, |own| {
            let bg = own.style.bg;
            (own.style, own.action, own.piece) = (look.style, look.action, look.piece);
            own.style.bg = bg;
        });
    }

    /// How to draw `…` in place of a letter, as a command for the terminal, if there is one that is not wide or large.
    pub fn cut_style(&self, row: usize, col: usize) -> Option<String> {
        let line = self.rows.get(row)?;
        let look = line.look(col)?;
        // Lines and blocks do not say anything.
        let is_drawn = |c: char| matches!(c, '\u{2500}'..='\u{259f}' | '\u{1fb00}'..='\u{1fbff}');
        if line.home(col) != col
            || matches!(line.letter(col), ' ' | PAD)
            || is_drawn(line.letter(col))
            || line.letter(col + 1) == REST
            || look.piece.is_some_and(|piece| piece.half.is_some())
            || look.sharp.is_some()
        {
            return None;
        }
        let bg = self.background(col as i64, row as i64);
        let [r, g, b] = plain_on(bg).map(|part| f32::from(part) / 255.0);
        let mut out = String::new();
        write_style(
            &mut out,
            &Style {
                fg: blend([r, g, b, 0.6], bg),
                bg,
                ..self.blank.style
            },
        );
        Some(out)
    }

    /// How to draw a mark in a cell, as a command for the terminal, if the cell shows nothing.
    pub fn mark_style(&self, row: usize, col: usize, is_strong: bool) -> Option<String> {
        let (at_col, at_row) = (col as i64, row as i64);
        let is_free = |row: i64| self.is_space(at_col, row);
        let has_large_letter = |row: usize| {
            let look = self.rows.get(row).and_then(|row| row.look(col));
            look.is_some_and(|look| look.piece.is_some_and(|piece| piece.half.is_some()))
        };
        let look = self.rows.get(row)?.look(col);
        if !is_free(at_row)
            || look.is_some_and(|look| look.sharp.is_some())
            || has_large_letter(row)
            || has_large_letter(row + 1)
        {
            return None;
        }
        let bg = self.background(at_col, at_row);
        let share = if is_strong { 0.6 } else { 0.25 };
        let [r, g, b] = plain_on(bg).map(|part| f32::from(part) / 255.0);
        let fg = blend([r, g, b, share], bg);
        let mut out = String::new();
        write_style(
            &mut out,
            &Style {
                fg,
                bg,
                ..self.blank.style
            },
        );
        Some(out)
    }

    /// Makes room for something else in spaces that belong to a text.
    pub fn free_up(&mut self, cols: Range<i64>, rows: Range<i64>) {
        self.change(cols, rows, |look| look.piece = None);
    }

    pub fn has_text(&self, col: i64, row: i64) -> bool {
        self.index(col, row)
            .is_some_and(|(col, row)| self.rows[row].is_text(col))
    }

    /// Whether a cell shows only a color.
    #[cfg(test)]
    pub fn is_empty(&self, col: i64, row: i64) -> bool {
        self.index(col, row).is_none_or(|(col, row)| {
            let row = &self.rows[row];
            row.letter(col) == ' ' && row.marks(col).is_empty()
        })
    }

    /// Whether an area has nothing to see except its background, or small pictures that have a name. A picture
    /// that shines through a color belongs to the background, and so do its edges.
    pub fn is_blank(&self, cols: Range<usize>, rows: Range<usize>) -> bool {
        let mut rows = self.rows[rows].iter();
        rows.all(|row| {
            let is_open = |col: usize| {
                let is_open = |look: &Look| match look.behind {
                    Behind::Emblem | Behind::Veil => true,
                    Behind::Picture | Behind::Sheet => false,
                    Behind::Color | Behind::Shades | Behind::Missing => look.image.is_none(),
                };
                row.look(col).is_some_and(is_open) && !row.is_text(col)
            };
            row.is_blank(cols.clone())
                || (cols.clone()).all(|col| is_open(col) || row.is_blank(col..col + 1))
        })
    }

    /// Puts a color in the place of a small picture, where nothing has covered that.
    pub fn clear_emblem(&mut self, col: usize, row: usize, color: Rgb) {
        if self.is_emblem(col, row) && !self.rows[row].is_text(col) {
            self.rows[row].clear(col..col + 1);
            self.fill_emblem(col, row, color);
        }
    }

    /// Takes a small picture away if texts have taken at least half of its cells. These stay.
    pub fn clear_torn(&mut self, cells: &[((usize, usize), Rgb)]) {
        let cells: Vec<_> = (cells.iter())
            .filter(|((col, row), _)| self.is_emblem(*col, *row))
            .collect();
        let is_text = |&&((col, row), _): &&((usize, usize), Rgb)| self.rows[row].is_text(col);
        let texts = cells.iter().copied().filter(is_text).count();
        if texts == 0 || texts * 2 < cells.len() {
            return;
        }
        for ((col, row), color) in cells {
            if !self.rows[*row].is_text(*col) {
                self.rows[*row].clear(*col..*col + 1);
            }
            self.fill_emblem(*col, *row, *color);
        }
    }

    fn is_emblem(&self, col: usize, row: usize) -> bool {
        self.rows[row]
            .look(col)
            .is_some_and(|look| look.behind == Behind::Emblem)
    }

    /// Has only a color behind a cell with a small picture.
    fn fill_emblem(&mut self, col: usize, row: usize, color: Rgb) {
        let blank = self.blank;
        self.rows[row].change(col..col + 1, blank, |look| {
            // Texts keep their own color.
            look.style.bg = color;
            look.behind = Behind::Color;
            look.sharp = None;
        });
    }

    /// Whether a cell shows only the background that the one beside it has, and does nothing when it is picked.
    pub fn is_free(&self, col: usize, row: usize, beside: usize) -> bool {
        let row = self.rows.get(row).filter(|_| col < self.cols);
        row.is_some_and(|row| {
            let look = |col| row.look(col).unwrap_or(&self.blank);
            let (look, beside) = (look(col), look(beside));
            let is_uneven = [look, beside].map(|look| look.behind.is_uneven());
            let most = if is_uneven == [true; 2] { SHADE } else { 0 };
            let mut colors = look.style.bg.into_iter().zip(beside.style.bg);
            let mut own = look.style.fg.into_iter().zip(look.style.bg);
            let is_faint = look.behind.makes_room()
                && !row.is_text(col)
                && own.all(|(fg, bg)| fg.abs_diff(bg) <= SHADE);
            look.action.is_none()
                && colors.all(|(color, beside)| color.abs_diff(beside) <= most)
                && (is_faint || row.is_blank(col..col + 1))
        })
    }

    /// Marks an area as showing an image.
    pub fn set_image(&mut self, cols: Range<i64>, rows: Range<i64>, image: Id) {
        self.change(cols, rows, |look| look.image = Some(image));
    }

    /// Leaves room for a frame.
    pub fn set_frame(&mut self, cols: Range<usize>, rows: Range<usize>, frame: Id) {
        let (blank, layer) = (self.blank, self.layer);
        self.lines.cover(&cols, &rows);
        for row in rows {
            let row = self.row_mut(row);
            row.cut(cols.clone());
            row.clear(cols.clone());
            row.change(cols.clone(), blank, |look| {
                *look = Look {
                    frame: Some(frame),
                    layer: layer.unwrap_or(look.layer),
                    ..blank
                };
            });
        }
    }

    /// Removes what a frame has shown.
    pub fn empty_frame(&mut self, frame: Id, (cols, rows): (&Range<usize>, &Range<usize>)) {
        let blank = Cell {
            text: " ".into(),
            look: Look {
                frame: Some(frame),
                ..self.blank
            },
        };
        for row in rows.start..rows.end.min(self.rows.len()) {
            self.edit(row, |cells| {
                let cells = cells.iter_mut().take(cols.end).skip(cols.start);
                for cell in cells.filter(|cell| cell.look.frame == Some(frame)) {
                    let layer = cell.look.layer;
                    *cell = blank.clone();
                    cell.look.layer = layer;
                }
            });
        }
    }

    /// Changes the cells of a row one by one.
    fn edit(&mut self, row: usize, edit: impl FnOnce(&mut [Cell])) {
        let mut cells = self.cells(row);
        edit(&mut cells);
        let mut changed = Row::default();
        for (col, Cell { text, look }) in cells.into_iter().enumerate() {
            changed.set_text(col, &text);
            match changed.runs.last_mut().filter(|run| run.look == look) {
                Some(run) => run.end += 1,
                None => changed.runs.push(Run {
                    end: col as u32 + 1,
                    look,
                }),
            }
        }
        changed.runs.pop_if(|run| run.look == self.blank);
        self.rows[row] = changed;
    }

    /// All cells of a row, or none if there is no such row.
    fn cells(&self, row: usize) -> Vec<Cell> {
        let Some(row) = self.rows.get(row) else {
            return Vec::new();
        };
        let cell = |col| Cell {
            text: row.text(col),
            look: *row.look(col).unwrap_or(&self.blank),
        };
        (0..self.cols).map(cell).collect()
    }

    /// Draws what a frame shows where the page has left room for it. The frame starts at the given
    /// column and row, which can be outside of what can be seen of it.
    pub fn fill_frame(
        &mut self,
        frame: Id,
        (cols, rows): (&Range<usize>, &Range<usize>),
        (left, top): (i64, i64),
        content: &Self,
        shift: Shift,
    ) {
        let blank = Cell {
            text: " ".into(),
            look: content.blank,
        };
        for row in rows.start..rows.end.min(self.rows.len()) {
            let from = usize::try_from(row as i64 - top).ok();
            let from = from.map(|row| content.cells(row)).unwrap_or_default();
            self.edit(row, |cells| {
                let is_ours = |cell: &Cell| cell.look.frame == Some(frame);
                let end = cols.end.min(cells.len());
                for (col, place) in cells.iter_mut().enumerate().take(end).skip(cols.start) {
                    if !is_ours(place) {
                        continue;
                    }
                    let cell = usize::try_from(col as i64 - left).ok();
                    let cell = cell.and_then(|col| from.get(col));
                    let Cell { text, mut look } = cell.unwrap_or(&blank).clone();
                    shift.apply(&mut look);
                    (look.frame, look.layer) = (Some(frame), place.look.layer);
                    *place = Cell { text, look };
                }
                // Something can cover a half of a wide letter.
                for col in cols.start..end {
                    let next = cells.get(col + 1).filter(|cell| is_ours(cell));
                    let has_rest = next.is_some_and(|cell| cell.text.is_empty());
                    let before = col.checked_sub(1).map(|before| &cells[before]);
                    let is_rest = before.is_some_and(|cell| is_ours(cell) && cell.is_wide());
                    let cell = &cells[col];
                    let is_half =
                        (cell.is_wide() && !has_rest) || (cell.text.is_empty() && !is_rest);
                    if is_ours(cell) && is_half {
                        cells[col].text = " ".into();
                    }
                }
            });
        }
    }

    /// Moves some rows to other places, and leaves the others empty. Takes how many there are afterwards.
    pub fn move_rows(&mut self, rows: usize, moved: impl Iterator<Item = (Range<usize>, usize)>) {
        let mut old = std::mem::take(&mut self.rows);
        self.rows.resize_with(rows, Row::default);
        for (from, to) in moved {
            for (row, to) in from.zip(to..) {
                if let (Some(old), Some(new)) = (old.get_mut(row), self.rows.get_mut(to)) {
                    *new = std::mem::take(old);
                }
            }
        }
    }

    /// Takes some rows from another grid of the same size.
    pub fn take_rows(&mut self, from: &mut Self, rows: Range<usize>, shift: Shift) {
        let end = rows.end.min(self.rows.len()).min(from.rows.len());
        for index in rows.start..end {
            let mut row = std::mem::take(&mut from.rows[index]);
            for Run { look, .. } in &mut row.runs {
                shift.apply(look);
            }
            self.rows[index] = row;
        }
    }

    /// The first of some rows that is not the same in another grid, as it is in both. The functions compare what two
    /// actions, images and pictures of the terminal stand for.
    pub fn difference(
        &self,
        other: &Self,
        rows: &Range<usize>,
        (actions, images, prints): (Same<'_>, Same<'_>, Same<'_>),
    ) -> Option<(usize, String, String)> {
        let same = |same: Same<'_>, own: Option<Id>, other: Option<Id>| match (own, other) {
            (Some(own), Some(other)) => same(own, other),
            (own, other) => own == other,
        };
        let is_same = |own: &Look, other: &Look| {
            let print = |look: &Look| look.sharp.map(|sharp| sharp.print);
            let rest = |look: &Look| Look {
                action: None,
                image: None,
                piece: look.piece.map(|piece| Piece { id: 0, ..piece }),
                sharp: look.sharp.map(|sharp| Sharp { print: 0, ..sharp }),
                ..*look
            };
            same(actions, own.action, other.action)
                && same(images, own.image, other.image)
                && same(prints, print(own), print(other))
                && rest(own) == rest(other)
        };
        let end = rows.end.min(self.rows.len());
        (rows.start..end).find_map(|index| {
            let (own, new) = (self.cells(index), other.cells(index));
            let col = (own.iter().zip(&new))
                .position(|(a, b)| a.text != b.text || !is_same(&a.look, &b.look))?;
            let describe = |cells: &[Cell]| {
                let text: String = cells.iter().map(|cell| &cell.text[..]).collect();
                format!("{}\n{col}: {:?}", text.trim_end(), cells[col].look)
            };
            Some((index, describe(&own), describe(&new)))
        })
    }

    /// What the cells of the page look like that something has been drawn in.
    fn looks(&self) -> impl Iterator<Item = &Look> {
        let runs = self.rows.iter().flat_map(|row| &row.runs);
        runs.map(|run| &run.look)
    }

    /// Gives other numbers to the pieces of text. The first one is for the piece with the number 1.
    pub fn number_pieces(&mut self, numbers: &[Id]) {
        let runs = self.rows.iter_mut().flat_map(|row| &mut row.runs);
        for piece in runs.filter_map(|run| run.look.piece.as_mut()) {
            let number = (piece.id as usize).checked_sub(1);
            let number = number.and_then(|index| numbers.get(index));
            piece.id = number.copied().unwrap_or(piece.id);
        }
    }

    /// The largest number that a piece of text has.
    pub fn last_piece(&self) -> Id {
        let pieces = self.looks().filter_map(|look| look.piece);
        pieces.map(|piece| piece.id).max().unwrap_or(0)
    }

    /// Whether cells only refer to this many frames.
    pub fn has_frames(&self, count: usize) -> bool {
        let mut frames = self.looks().filter_map(Look::own_frame);
        frames.all(|frame| (frame as usize) < count)
    }

    /// Whether cells only refer to this many pictures that the terminal can draw.
    pub fn has_prints(&self, count: usize) -> bool {
        let mut prints = self.looks().filter_map(|look| look.sharp);
        prints.all(|sharp| (sharp.print as usize) < count)
    }

    /// The picture of the terminal that a cell belongs to.
    pub fn print_at(&self, row: usize, col: usize) -> Option<Id> {
        Some(self.rows.get(row)?.look(col)?.sharp?.print)
    }

    /// The part of a picture of the terminal that is in a cell.
    pub fn sharp(&self, col: i64, row: i64) -> Option<Sharp> {
        let (col, row) = self.index(col, row)?;
        self.rows[row].look(col)?.sharp
    }

    /// The cells in the given rows that the terminal can draw better, with the picture that each belongs to.
    pub fn sharp_cells(&self, rows: Range<usize>) -> impl Iterator<Item = (usize, usize, Id)> {
        let visible = self.rows.iter().enumerate().take(rows.end).skip(rows.start);
        visible.flat_map(|(index, row)| {
            let runs = row.runs(0..self.cols);
            let sharp = runs.filter_map(|(cols, look)| Some((cols, look.sharp?.print)));
            sharp.flat_map(move |(cols, print)| cols.map(move |col| (col, index, print)))
        })
    }

    /// What lies over a tile of a picture in the page.
    pub fn washes(&self, id: Id, print: &Print, tile: &Tile) -> Washes {
        let (cols, rows) = tile.cells(print.size);
        let on_page = |cells: &Range<u32>, start: i64| {
            let [first, end] = [cells.start, cells.end].map(|cell| start + i64::from(cell));
            first..end
        };
        let (left, top) = print.corner;
        let (own_cols, own_rows) = self.inside(on_page(&cols, left), on_page(&rows, top));
        let from_start =
            |cell: usize, corner: i64, start: u32| (cell as i64 - corner - i64::from(start)) as u32;
        let mut washes = Washes::default();
        for index in own_rows {
            let row = from_start(index, top, rows.start);
            for (part, look) in self.rows[index].runs(own_cols.clone()) {
                if let Some(sharp) = look.sharp.filter(|sharp| sharp.print == id) {
                    let start = from_start(part.start, left, cols.start);
                    washes.add(row, start..start + part.len() as u32, sharp.wash);
                }
            }
        }
        washes
    }

    /// Whether nothing lies over a picture of the terminal wherever one can see it.
    pub fn is_bare(&self, id: Id, print: &Print) -> bool {
        let range = |start: i64, count: u32| start..start + i64::from(count);
        let (left, top) = print.corner;
        let (cols, rows) = self.inside(range(left, print.size.0), range(top, print.size.1));
        let mut looks = self.rows[rows]
            .iter()
            .flat_map(|row| row.runs(cols.clone()));
        looks.all(|(_, look)| match look.sharp {
            Some(sharp) if sharp.print == id => look.piece.is_none() && sharp.wash.is_clear(),
            _ => true,
        })
    }

    /// Puts black or white over the pictures of the terminal in some cells, as much as a text of this color needs
    /// there. All cells get the same, or it would look like a chessboard.
    pub fn veil(&mut self, cols: Range<i64>, rows: Range<i64>, text: [f32; 4]) {
        let (places, lines) = self.inside(cols.clone(), rows.clone());
        let mut strongest: Option<[f32; 4]> = None;
        for row in &self.rows[lines] {
            let sharp = row
                .runs(places.clone())
                .filter(|(_, look)| look.sharp.is_some());
            for (col, look) in sharp.flat_map(|(cols, look)| cols.map(move |col| (col, look))) {
                let Style { fg, bg, .. } = look.style;
                // A letter or an empty cell only has one color behind it.
                let is_even = look.piece.is_some() || row.letter(col) == ' ';
                let colors = [bg, if is_even { bg } else { fg }];
                let veil = look.behind.veil(blend(text, bg), &colors);
                if veil.is_some_and(|veil| strongest.is_none_or(|other| veil[3] > other[3])) {
                    strongest = veil;
                }
            }
        }
        if let Some(veil) = strongest {
            self.change(cols, rows, |look| {
                if look.sharp.is_some() && look.behind.makes_room() {
                    look.tint(veil);
                }
            });
        }
    }

    /// Draws one cell of a picture. If it hides what was there, that cannot be picked anymore.
    pub fn put_picture(
        &mut self,
        (col, row): (i64, i64),
        c: char,
        [fg, bg]: [Rgb; 2],
        behind: Behind,
        hides: bool,
        sharp: Option<Sharp>,
    ) {
        if let Some((col, row)) = self.index(col, row) {
            let (blank, layer) = (self.blank, self.layer);
            let row = self.row_mut(row);
            row.cut(col..col + 1);
            row.set_text(col, c.encode_utf8(&mut [0; 4]));
            row.change(col..col + 1, blank, |look| {
                look.frame = None;
                look.piece = None;
                look.behind = behind;
                look.sharp = sharp;
                look.layer = layer.unwrap_or(look.layer);
                if hides {
                    look.action = None;
                    look.image = None;
                }
                look.style = Style {
                    fg,
                    bg,
                    ..blank.style
                };
            });
        }
    }

    /// Has the terminal draw a part of a picture in a cell where that is clear until it moves. If there is
    /// something in the cell, that stays.
    pub fn reserve(&mut self, (col, row): (i64, i64), print: Id) {
        let Some(blocks) = self.blocks(col, row) else {
            return;
        };
        let is_even = blocks.iter().all(|it| *it == blocks[0]);
        if let Some((col, row)) = self.index(col, row).filter(|_| is_even) {
            let blank = self.blank;
            let under = Some(blocks[0].map(|part| part.round() as u8));
            self.row_mut(row).change(col..col + 1, blank, |look| {
                if look.piece.is_none() && look.sharp.is_none() {
                    look.sharp = Some(Sharp {
                        print,
                        under,
                        wash: Wash::default(),
                    });
                }
            });
        }
    }

    /// Gives some cells without text the same color, if there is a part of a picture in them. The terminal can only draw
    /// a small icon over a single color, and it could hardly be seen over many.
    pub fn even_out(&mut self, cols: Range<i64>, rows: Range<i64>) {
        let places = rows
            .clone()
            .flat_map(|row| cols.clone().map(move |col| (col, row)));
        let blocks: Vec<_> = places
            .filter_map(|(col, row)| self.blocks(col, row))
            .flatten()
            .collect();
        if blocks.iter().all(|block| *block == blocks[0]) {
            return;
        }
        let sum = |part: usize| blocks.iter().map(|block| block[part]).sum::<f32>();
        let mean = std::array::from_fn(|part| (sum(part) / blocks.len() as f32).round() as u8);
        let blank = self.blank;
        let (cols, rows) = self.inside(cols, rows);
        for row in rows {
            let row = self.row_mut(row);
            row.clear(cols.clone());
            row.change(cols.clone(), blank, |look| {
                (look.style.fg, look.style.bg, look.sharp) = (mean, mean, None);
            });
        }
    }

    /// Draws one character, keeping the background that is already there. It only changes if the character
    /// could not be read otherwise.
    pub fn put(
        &mut self,
        col: i64,
        row: i64,
        c: char,
        mut style: Style,
        action: Option<Id>,
        piece: Piece,
    ) {
        let width = char_width(c);
        if width == 0 {
            // A combining mark belongs to the character before it.
            if !c.is_control()
                && !is_private_use(c)
                && !is_layout_control(c)
                && let Some((col, row)) = self.index(col - 1, row)
            {
                let (blank, cols) = (self.blank, self.cols);
                let row = self.row_mut(row);
                let home = row.home(col);
                // Something can have covered the letter.
                if matches!(row.letter(home), REST | PAD) {
                    return;
                }
                row.add_mark(home, c);
                let is_bare = |look: &Look| look.piece.is_none() && look.sharp.is_none();
                let next = home + 1;
                if c == AS_EMOJI
                    && next < cols
                    && row.is_rest_of_emoji(next)
                    && row.look(next).is_none_or(is_bare)
                    && let Some(look) = row.look(home).copied()
                {
                    row.change(next..next + 1, blank, |it| *it = look);
                }
            }
            return;
        }
        let Some((col, row)) = self.index(col, row) else {
            return;
        };
        let count = cells_of(c, piece.half);
        if col + count > self.cols {
            return;
        }
        let cols = col..col + count;
        let is_sharp = |look: &Look| look.sharp.is_some();
        if !c.is_whitespace() && self.rows[row].look(col).is_some_and(is_sharp) {
            let [r, g, b] = style.fg.map(|part| f32::from(part) / 255.0);
            let (col, row) = (col as i64, row as i64);
            self.veil(col..col + count as i64, row..row + 1, [r, g, b, 1.0]);
        }
        let (blank, layer) = (self.blank, self.layer);
        let mut collisions = self.collisions;
        let row = self.row_mut(row);
        let is_after_all = row.ends_before(col);
        let under = match is_after_all {
            true => blank,
            false => *row.look(col).unwrap_or(&blank),
        };
        (style.fg, style.bg) = under.behind.set_apart(style.fg, under.style.bg);
        if !is_after_all {
            row.cut(cols.clone());
            if !c.is_whitespace() && cols.clone().any(|col| row.is_text(col)) {
                collisions += 1;
            }
            row.clear(cols.clone());
        }
        // Non-breaking spaces only matter to layout, and would be a nuisance in copied text.
        row.set_letter(col, if c == '\u{a0}' { ' ' } else { c });
        if width > 1 {
            row.set_letter(col + 1, REST);
        }
        for col in col + width..col + count {
            row.set_letter(col, PAD);
        }
        let look = Look {
            style,
            action,
            image: None,
            frame: None,
            piece: Some(piece),
            behind: under.behind,
            sharp: None,
            layer: layer.unwrap_or(under.layer),
        };
        if is_after_all {
            row.add_run(cols, blank, look);
        } else {
            // Each cell shows another part of a picture.
            row.change(cols, blank, |it| {
                *it = Look {
                    sharp: it.sharp,
                    ..look
                };
            });
        }
        self.collisions = collisions;
    }

    fn index(&self, col: i64, row: i64) -> Option<(usize, usize)> {
        let (col, row) = (usize::try_from(col).ok()?, usize::try_from(row).ok()?);
        (col < self.cols && row < self.rows.len()).then_some((col, row))
    }

    /// The letters of all texts, row by row. Large ones are in the row of the small ones beside them.
    pub fn text_cells(&self) -> impl Iterator<Item = Shown<'_>> {
        self.rows.iter().enumerate().flat_map(move |(row, cells)| {
            let runs = cells.runs(0..self.cols);
            let texts = runs.filter_map(|(cols, look)| Some((cols, look.piece?)));
            let shown = move |(cols, piece): (Range<usize>, Piece)| {
                cols.filter_map(move |col| {
                    let letter = cells.letter(col);
                    let is_whole = piece.half.is_some() && self.has_other_half(row, col, piece);
                    let is_above = is_whole && piece.half == Some(Half::Upper);
                    let is_seen = !matches!(letter, REST | PAD) && !cells.is_rest_of_emoji(col);
                    (is_seen && !is_above).then(|| Shown {
                        row,
                        col,
                        piece,
                        letter,
                        height: if is_whole { 2 } else { 1 },
                        marks: cells.marks(col),
                    })
                })
            };
            texts.flat_map(shown)
        })
    }

    /// What some cells of a row show.
    pub fn text_in(&self, row: usize, cols: Range<usize>) -> String {
        let mut text = String::new();
        if let Some(row) = self.rows.get(row).filter(|_| cols.end <= self.cols) {
            row.write(&mut text, cols);
        }
        text
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            let start = out.len();
            row.write(&mut out, 0..row.letters.len());
            out.truncate(start + out[start..].trim_end().len());
            out.push('\n');
        }
        out
    }

    /// The characters alone, without the empty space around and between them. Up to two blank rows stay,
    /// because they can have a meaning, as they do in code.
    pub fn to_close_text(&self) -> String {
        const MOST_BLANK: usize = 2;
        let text = self.to_text();
        let rows = || text.lines().filter(|row| !row.is_empty());
        let margin = rows().map(|row| row.len() - row.trim_start_matches(' ').len());
        let margin = margin.min().unwrap_or(0);
        let mut close = String::new();
        let mut blank = 0;
        for row in text.lines() {
            if row.is_empty() {
                blank += 1;
                continue;
            }
            if !close.is_empty() {
                close.extend(std::iter::repeat_n('\n', blank.min(MOST_BLANK)));
            }
            blank = 0;
            close.push_str(&row[margin..]);
            close.push('\n');
        }
        close
    }

    pub fn to_ansi(&self) -> String {
        let mut out = String::new();
        for row in 0..self.height() {
            self.write_row(&mut out, row);
            out.push('\n');
        }
        out
    }

    /// Writes one row with its colors, which does not have to go to a terminal. Rows below the end of the page are
    /// empty.
    pub fn write_row(&self, out: &mut String, row: usize) {
        self.write_cells(out, row, &Marks::default(), |_, _| None, Row::write);
    }

    /// The same with other colors for some cells, and if the terminal can draw pictures itself. `seat` tells
    /// which part of which one it has for a column, or nothing if that is not there yet.
    pub fn write_row_with(
        &self,
        out: &mut String,
        row: usize,
        marks: &Marks<'_>,
        seat: impl Fn(Id, usize) -> Option<Seat>,
    ) {
        self.write_cells(out, row, marks, seat, Row::write_words);
    }

    fn write_cells(
        &self,
        out: &mut String,
        row: usize,
        marks: &Marks<'_>,
        seat: impl Fn(Id, usize) -> Option<Seat>,
        write_text: fn(&Row, &mut String, Range<usize>),
    ) {
        let index = row;
        let Some((row, large)) = self.with_large_letters(row, marks, &seat) else {
            write_style(out, &self.blank.style);
            out.extend(std::iter::repeat_n(' ', self.cols));
            out.push_str("\x1b[0m");
            return;
        };
        let mut pen = Pen { out, style: None };
        let write_plain = |pen: &mut Pen<'_>, cols: Range<usize>, look: &Look| {
            let Some(Sharp { print, under, .. }) = look.sharp else {
                if !cols.is_empty() {
                    pen.take(look.style);
                }
                return write_text(&row, pen.out, cols);
            };
            let mut next = cols.start;
            while next < cols.end {
                // Not all terminals can have a part of a picture behind a letter.
                let can_show = |seat: &Seat| look.piece.is_none() || seat.can_lie_behind();
                let seat_of = |col| seat(print, col).filter(can_show);
                let found = seat_of(next);
                let is_there = found.is_some();
                if !is_there || look.piece.is_some() {
                    let style = look.style;
                    match under {
                        _ if !is_there => pen.take(style),
                        Some(bg) => pen.take(Style { bg, ..style }),
                        None => pen.take_letters(style),
                    }
                    let mut rest = next + 1..cols.end;
                    let end = rest.find(|col| seat_of(*col).is_some() != is_there);
                    let end = end.unwrap_or(cols.end);
                    write_text(&row, pen.out, next..end);
                    next = end;
                } else if let Some(seat) = found {
                    // Nobody sees what is behind an opaque part, and it takes less to say if it is always the same.
                    let blank = self.blank.style;
                    pen.take(Style {
                        fg: seat.color(),
                        bg: under.unwrap_or(blank.bg),
                        ..blank
                    });
                    seat.write(pen.out);
                    next += 1;
                }
            }
        };
        let write_marked = |pen: &mut Pen<'_>, cols: Range<usize>, look: &Look| {
            let mut start = cols.start;
            for (part, color) in marks.own.into_iter().flat_map(|own| own.within(&cols)) {
                write_plain(pen, start..part.start, look);
                start = part.end;
                pen.take_color(color);
                write_text(&row, pen.out, part);
            }
            write_plain(pen, start..cols.end, look);
        };
        let write = |pen: &mut Pen<'_>, cols: Range<usize>| {
            let mut start = cols.start;
            for (cols, look) in row.runs(cols.clone()) {
                start = cols.end;
                write_marked(pen, cols, look);
            }
            write_marked(pen, start..cols.end, &self.blank);
        };
        let mut start = 0;
        for (cols, part) in large {
            write(&mut pen, start..cols.start);
            start = cols.end;
            part.write(&mut pen, cols);
        }
        write(&mut pen, start..self.cols);
        out.push_str("\x1b[0m");
        self.lay_pictures(out, index, marks, &seat);
    }

    /// Has the terminal draw its pictures behind the texts of a row. A cell can only have either a letter or a
    /// part of a picture, so these lie over the background of the cells. What the user has found or selected
    /// has a color of its own, and so has everything that is drawn over the page.
    fn lay_pictures(
        &self,
        out: &mut String,
        index: usize,
        marks: &Marks<'_>,
        seat: &impl Fn(Id, usize) -> Option<Seat>,
    ) {
        let is_plain = |col: &usize| marks.own.is_none_or(|own| own.color_of(*col).is_none());
        let runs = self.rows[index].runs(0..self.cols);
        let texts = runs.filter(|(_, look)| look.piece.is_some());
        let sharp = texts.filter_map(|(cols, look)| Some((cols, look.sharp?.print)));
        let cells = sharp.flat_map(|(cols, print)| cols.map(move |col| (col, print)));
        let seats = cells
            .filter(|(col, _)| is_plain(col))
            .filter_map(|(col, print)| Some((col, seat(print, col)?)))
            .filter(|(_, seat)| seat.can_lie_behind());
        let mut parts: Vec<(Range<usize>, Seat)> = Vec::new();
        for (col, seat) in seats {
            match parts.last_mut() {
                Some((cols, first)) if cols.end == col && first.after(cols.len()) == seat => {
                    cols.end += 1;
                }
                _ => parts.push((col..col + 1, seat)),
            }
        }
        for (cols, seat) in parts {
            seat.lie_behind(out, cols, index);
        }
    }

    /// How much of the text is on a light background, from 0 to 1. Without a text, it is about the page itself.
    pub fn lightness(&self) -> f32 {
        /// What comes after these rows looks alike.
        const ROWS: usize = 1000;
        let (mut light, mut all) = (0_usize, 0_usize);
        for row in self.rows.iter().take(ROWS) {
            for (cols, look) in row.runs(0..self.cols) {
                if look.piece.is_none() || look.behind.makes_room() {
                    continue;
                }
                let texts = cols.filter(|col| row.is_text(*col)).count();
                all += texts;
                light += if is_dark(look.style.bg) { 0 } else { texts };
            }
        }
        match all {
            0 => f32::from(u8::from(!is_dark(self.blank.style.bg))),
            _ => light as f32 / all as f32,
        }
    }

    /// The pictures whose clear parts all have something behind them that changes when the page is made dark, with no
    /// text in front of them.
    pub fn prints_on_light(&self) -> HashSet<Id> {
        let (mut on_light, mut others) = (HashSet::new(), HashSet::new());
        for look in self
            .rows
            .iter()
            .flat_map(|row| &row.runs)
            .map(|run| run.look)
        {
            let Some(Sharp { print, under, .. }) = look.sharp else {
                continue;
            };
            if look.piece.is_some() || under.is_some_and(|under| darkened(under) == under) {
                others.insert(print);
            } else if under.is_some() {
                on_light.insert(print);
            }
        }
        on_light.retain(|print| !others.contains(print));
        on_light
    }

    /// Gives a light page dark colors. Pictures stay as they are, and so does the text on them, except for those on
    /// light sheets. `state` tells what becomes of a picture.
    pub fn darken(&mut self, state: impl Fn(Id) -> InTheDark) {
        // Most pages only have a few colors.
        let mut known = FxHashMap::default();
        let mut darken = |style: &mut Style, are_blocks: bool| {
            let new = known
                .entry((style.fg, style.bg, are_blocks))
                .or_insert_with(|| match are_blocks {
                    true => (darkened(style.fg), darkened(style.bg)),
                    false => darkened_text(style.fg, style.bg),
                });
            (style.fg, style.bg) = *new;
        };
        darken(&mut self.blank.style, false);
        // The terminal does the same to its own picture of a sheet.
        let sheet = Filter::default().turned();
        // The last row without letters, before and after. In a PDF, most rows are like the one above.
        let mut last: Option<(Row, Row)> = None;
        for row in &mut self.rows {
            if let Some((_, after)) = last.as_ref().filter(|(before, _)| before == row) {
                row.clone_from(after);
                continue;
            }
            let before = row.letters.is_empty().then(|| row.clone());
            let runs = std::mem::take(&mut row.runs);
            let mut start = 0;
            for Run { end, mut look } in runs {
                let cols = std::mem::replace(&mut start, end as usize)..end as usize;
                let is_sheet = look.behind == Behind::Sheet;
                let turns = |sharp: Sharp| state(sharp.print) == InTheDark::Turns;
                if is_sheet || look.sharp.is_some_and(turns) {
                    if let Some(sharp) = &mut look.sharp {
                        sharp.under = sharp.under.map(darkened);
                        sharp.wash = sharp.wash.with_color(|color| sheet.rgb(color));
                    }
                    let Style { fg, bg, .. } = look.style;
                    look.style.bg = sheet.rgb(bg);
                    look.style.fg = match look.piece {
                        Some(_) => text_on(fg, bg, look.style.bg),
                        None => sheet.rgb(fg),
                    };
                    row.add_run(cols, self.blank, look);
                    continue;
                }
                let is_on_picture = look.behind.makes_room();
                let mut keeps_ground = false;
                if let Some(sharp) = &mut look.sharp {
                    // A text on a picture keeps its color, which can need the ground that it is for.
                    let is_text = is_on_picture && look.piece.is_some();
                    let fades = |under| fades_on(look.style.fg, under, darkened(under));
                    keeps_ground = state(sharp.print) == InTheDark::NeedsLight
                        || sharp.under.is_none_or(|under| is_text && fades(under));
                    if !keeps_ground {
                        sharp.under = sharp.under.map(darkened);
                    }
                    if !keeps_ground && !is_on_picture {
                        sharp.wash = sharp.wash.with_color(darkened);
                    }
                }
                if is_on_picture || keeps_ground {
                    row.add_run(cols, self.blank, look);
                    continue;
                }
                // Round corners consist of blocks. Both of their colors are backgrounds.
                let is_block = |col: usize| {
                    let letter = row.letter(col);
                    look.piece.is_none()
                        && letter != ' '
                        && blocks_of(letter, [[0; 3]; 2]).is_some()
                };
                let blocks: Vec<_> = cols.clone().map(is_block).collect();
                let mut from = cols.start;
                for part in blocks.chunk_by(|a, b| a == b) {
                    let mut look = look;
                    darken(&mut look.style, part[0]);
                    row.add_run(from..from + part.len(), self.blank, look);
                    from += part.len();
                }
            }
            if let Some(before) = before {
                last = Some((before, row.clone()));
            }
        }
    }

    /// What can be picked at a place.
    pub fn action_at(&self, row: usize, col: usize) -> Option<Id> {
        self.rows.get(row)?.look(col)?.action
    }

    /// The first cell of each action in the given rows, in reading order.
    pub fn actions_in(&self, rows: Range<usize>) -> Vec<Spot> {
        self.spots(rows, |look| look.action)
    }

    /// The first cell of each image in the given rows, in reading order.
    pub fn images_in(&self, rows: Range<usize>) -> Vec<Spot> {
        self.spots(rows, |look| look.image)
    }

    fn spots(&self, rows: Range<usize>, id: impl Fn(&Look) -> Option<Id>) -> Vec<Spot> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let visible = self.rows.iter().enumerate().take(rows.end).skip(rows.start);
        for (row, cells) in visible {
            for (cols, look) in cells.runs(0..self.cols) {
                if let Some(id) = id(look).filter(|id| seen.insert(*id)) {
                    let col = cols.start;
                    found.push(Spot { id, col, row });
                }
            }
        }
        found
    }
}

/// Writes cells, and only says what they look like if that is something new.
struct Pen<'a> {
    out: &'a mut String,
    style: Option<Style>,
}

impl Pen<'_> {
    fn take(&mut self, style: Style) {
        if self.style != Some(style) {
            write_style(self.out, &style);
            self.style = Some(style);
        }
    }

    /// The same if nobody can see the background, which is only there in case that something goes wrong.
    fn take_letters(&mut self, style: Style) {
        let last = self.style.map_or(style.bg, |last| last.bg);
        let as_before = Style { bg: last, ..style };
        let is_same = self.style == Some(as_before);
        self.take(if is_same { as_before } else { style });
    }

    fn take_color(&mut self, color: &str) {
        self.out.push_str(color);
        self.style = None;
    }
}

/// What is marked in a row of the screen. For large letters, the rows above and below it matter too. Nothing for
/// one that is not on screen.
#[derive(Clone, Copy, Default)]
pub struct Marks<'a> {
    pub above: Option<&'a Marked<'a>>,
    pub own: Option<&'a Marked<'a>>,
    pub below: Option<&'a Marked<'a>>,
}

/// Cells of a row that have other colors for a while, because the user has found or selected them. Each color
/// is a command for the terminal.
#[derive(Default)]
pub struct Marked<'a>(Vec<(Range<usize>, &'a str)>);

/// What is marked with this gets something else on top of it.
const COVERED: &str = "";

impl<'a> Marked<'a> {
    /// Notes that something will be drawn over some cells.
    pub fn cover(&mut self, cols: Range<usize>) {
        self.add(cols, COVERED);
    }

    /// Colors some cells, whatever they have been before.
    pub fn add(&mut self, cols: Range<usize>, color: &'a str) {
        let mut parts = Vec::with_capacity(self.0.len() + 2);
        for (other, its) in self.0.drain(..) {
            parts.push((other.start..other.end.min(cols.start), its));
            parts.push((other.start.max(cols.end)..other.end, its));
        }
        parts.push((cols, color));
        parts.retain(|(cols, _)| !cols.is_empty());
        parts.sort_by_key(|(cols, _)| cols.start);
        self.0 = parts;
    }

    fn within(&self, cols: &Range<usize>) -> impl Iterator<Item = (Range<usize>, &'a str)> {
        let part = |own: &Range<usize>| own.start.max(cols.start)..own.end.min(cols.end);
        let parts = self.0.iter().map(move |(own, color)| (part(own), *color));
        parts.filter(|(cols, color)| !cols.is_empty() && *color != COVERED)
    }

    fn color_of(&self, col: usize) -> Option<&'a str> {
        let mut parts = self.0.iter();
        parts
            .find(|(cols, _)| cols.contains(&col))
            .map(|(_, color)| *color)
    }
}

/// Where the cells of an action or image start.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub id: Id,
    pub col: usize,
    pub row: usize,
}

fn write_style(out: &mut String, style: &Style) {
    let ([fr, fg, fb], [br, bg, bb]) = (style.fg, style.bg);
    out.push_str("\x1b[0");
    for (on, code) in [
        (style.bold, 1),
        (style.italic, 3),
        (style.underline, 4),
        (style.strike, 9),
    ] {
        if on {
            let _ = write!(out, ";{code}");
        }
    }
    let _ = write!(out, ";38;2;{fr};{fg};{fb};48;2;{br};{bg};{bb}m");
}

/// Draws a color with transparency over an opaque one.
pub fn blend([r, g, b, alpha]: [f32; 4], under: Rgb) -> Rgb {
    let mix = |over: f32, under: u8| {
        let value = over.clamp(0.0, 1.0) * 255.0 * alpha + f32::from(under) * (1.0 - alpha);
        value.round() as u8
    };
    [mix(r, under[0]), mix(g, under[1]), mix(b, under[2])]
}

#[cfg(test)]
mod tests;
