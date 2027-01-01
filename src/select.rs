//! The text of a page for going through it letter by letter and copying a part of it.
//!
//! The letters are in the order in which people read them, and not in the order of the rows. So what is
//! selected follows a column, and does not run across what is beside it.

use std::ops::{Range, RangeInclusive};

use rustc_hash::FxHashMap;

use crate::grid::{Grid, LineStart, Shown};
use crate::paper::{self, LineId, Mark};

/// All letters of a page.
pub struct Reading {
    letters: Vec<Letter>,
    /// Accents and the like, with the index of the letter that they belong to.
    marks: Vec<(usize, char)>,
    lines: Vec<Line>,
    pieces: Vec<Piece>,
    /// The lines from the top of the page to the bottom.
    by_row: Vec<usize>,
    /// Where the letters are exactly, if this is a PDF.
    paper: Option<Paper>,
}

struct Paper {
    letters: paper::Letters,
    /// The names of the lines in there.
    lines: Vec<LineId>,
}

struct Letter {
    c: char,
    col: u32,
    width: u8,
    /// Whether it is in the row above too.
    is_tall: bool,
    before: Between,
}

/// What a copied text has between a letter and the one before it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Between {
    Nothing,
    /// The one before it is a hyphen that is only there because its line ends.
    Split,
    Space,
    /// It is in the next cell of a table.
    Tab,
    /// It is so many lines further down.
    Lines(u16),
}

/// What is in one row of a paragraph or the like.
struct Line {
    letters: Range<usize>,
    cols: Range<usize>,
    /// The one that the letters stand on.
    row: usize,
    /// Where it starts, which is another one if it has large letters.
    top: usize,
    piece: usize,
}

impl Between {
    fn is_in_word(self) -> bool {
        matches!(self, Self::Nothing | Self::Split)
    }
}

impl Line {
    fn is_in(&self, row: usize) -> bool {
        (self.top..=self.row).contains(&row)
    }
}

/// A paragraph or the like.
struct Piece {
    letters: Range<usize>,
    cols: Range<usize>,
    /// The first and the last one.
    rows: RangeInclusive<usize>,
}

/// Where the user wants to go.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Letter {
        back: bool,
    },
    /// Up or down by so many rows.
    Rows {
        count: usize,
        back: bool,
    },
    Word {
        back: bool,
    },
    WordEnd,
    LineStart,
    LineEnd,
    /// The start of this or another paragraph.
    Piece {
        back: bool,
    },
    Top,
    Bottom,
}

/// A line as it is in the grid.
struct Raw<'a> {
    row: usize,
    start: LineStart,
    cells: Vec<Shown<'a>>,
}

impl Reading {
    pub fn new(grid: &Grid) -> Self {
        let mut reading = Self::empty();
        for lines in pieces_of(grid) {
            reading.add(lines);
        }
        reading.finish();
        reading
    }

    /// The same for the letters of a PDF.
    pub fn of(letters: paper::Letters) -> Self {
        let mut reading = Self::empty();
        let mut ids = Vec::new();
        let mut piece = None;
        let mut first = (0, 0);
        let mut is_split = false;
        for (number, id, line) in letters.lines() {
            let Some(whole) = letters.mark(id, 0..line.places.len()) else {
                continue;
            };
            if piece != Some(number) {
                reading.end_piece(first);
                (piece, first) = (Some(number), (reading.letters.len(), reading.lines.len()));
            }
            let (rows, cols) = whole.cells();
            let start = reading.letters.len();
            let before = match line.start {
                _ if first.1 == reading.lines.len() => Between::Nothing,
                LineStart::New => Between::Lines(1),
                LineStart::Wrapped => Between::Space,
                LineStart::InWord if is_split => Between::Split,
                LineStart::InWord => Between::Nothing,
            };
            is_split = line.is_split;
            for (at, c) in line.text.chars().enumerate() {
                if at > 0 && paper::is_mark(c) {
                    reading.marks.push((reading.letters.len() - 1, c));
                    continue;
                }
                let own = letters.mark(id, at..at + 1).unwrap_or(whole);
                let (_, cols) = own.cells();
                reading.letters.push(Letter {
                    c,
                    col: cols.start as u32,
                    width: cols.len().min(255) as u8,
                    is_tall: false,
                    before: if at == 0 { before } else { Between::Nothing },
                });
            }
            reading.lines.push(Line {
                letters: start..reading.letters.len(),
                cols,
                row: rows.end - 1,
                top: rows.start,
                piece: reading.pieces.len(),
            });
            ids.push(id);
        }
        reading.end_piece(first);
        reading.finish();
        reading.paper = Some(Paper {
            letters,
            lines: ids,
        });
        reading
    }

    fn empty() -> Self {
        Self {
            letters: Vec::new(),
            marks: Vec::new(),
            lines: Vec::new(),
            pieces: Vec::new(),
            by_row: Vec::new(),
            paper: None,
        }
    }

    fn finish(&mut self) {
        self.join_pieces();
        self.by_row = (0..self.lines.len()).collect();
        let lines = &self.lines;
        self.by_row.sort_by_key(|index| lines[*index].row);
    }

    /// Adds a paragraph or the like.
    fn add(&mut self, lines: Vec<Raw<'_>>) {
        let first = (self.letters.len(), self.lines.len());
        for line in lines {
            let is_space = |cell: &&Shown<'_>| cell.is_space();
            let mut cells = &line.cells[..];
            cells = &cells[..cells.len() - cells.iter().rev().take_while(is_space).count()];
            if line.start != LineStart::New {
                // In other lines, this can be the indentation of code.
                cells = &cells[cells.iter().take_while(is_space).count()..];
            }
            let (Some(left), Some(right)) = (cells.first(), cells.last()) else {
                continue;
            };
            let cols = left.col..right.col + right.width();
            let height = cells.iter().map(|cell| cell.height).max().unwrap_or(1);
            let top = line.row + 1 - height;
            let start = self.letters.len();
            let above = self.lines[first.1..].last();
            let before = above.map_or(Between::Nothing, |above| match line.start {
                LineStart::New => {
                    Between::Lines(top.saturating_sub(above.row).clamp(1, 999) as u16)
                }
                LineStart::Wrapped => Between::Space,
                LineStart::InWord => Between::Nothing,
            });
            for cell in cells {
                self.add_letter(cell, start, before);
            }
            self.lines.push(Line {
                letters: start..self.letters.len(),
                cols,
                row: line.row,
                top,
                piece: self.pieces.len(),
            });
        }
        self.end_piece(first);
    }

    /// Makes a paragraph of what has come since the given letter and line.
    fn end_piece(&mut self, first: (usize, usize)) {
        let lines = &self.lines[first.1..];
        let top = lines.iter().map(|line| line.top).min();
        let bottom = lines.iter().map(|line| line.row).max();
        let (Some(top), Some(bottom)) = (top, bottom) else {
            return;
        };
        let left = lines.iter().map(|line| line.cols.start).min();
        let right = lines.iter().map(|line| line.cols.end).max();
        self.pieces.push(Piece {
            letters: first.0..self.letters.len(),
            cols: left.unwrap_or(0)..right.unwrap_or(0),
            rows: top..=bottom,
        });
    }

    /// Adds a letter of the line that starts at the given one.
    fn add_letter(&mut self, cell: &Shown<'_>, start: usize, before_line: Between) {
        let index = self.letters.len();
        let last = self.letters[start..].last();
        let before = last.map_or(before_line, |last| {
            // A line or a color can be where a space was.
            let is_after_gap = ((last.col + u32::from(last.width)) as usize) < cell.col;
            match is_after_gap && last.c != ' ' && !cell.is_space() {
                true => Between::Space,
                false => Between::Nothing,
            }
        });
        let mut text = cell.text();
        let c = text.next().filter(|_| !cell.is_space());
        self.letters.push(Letter {
            c: c.unwrap_or(' '),
            col: cell.col as u32,
            width: cell.width() as u8,
            is_tall: cell.height > 1,
            before,
        });
        self.marks.extend(text.map(|mark| (index, mark)));
    }

    /// Finds out what is between paragraphs, table cells and the like. That depends on where they are.
    fn join_pieces(&mut self) {
        let pairs = self.pieces.windows(2);
        let mut joins: Vec<_> = pairs.map(|pair| between(&pair[0], &pair[1])).collect();
        for index in 1..joins.len().saturating_sub(1) {
            // The rows of a table can have lines between them.
            if [joins[index - 1], joins[index + 1]] == [Between::Tab; 2]
                && let Between::Lines(count) = &mut joins[index]
            {
                *count = 1;
            }
        }
        for (piece, join) in self.pieces.iter().skip(1).zip(joins) {
            self.letters[piece.letters.start].before = join;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.letters.is_empty()
    }

    fn line_of(&self, letter: usize) -> &Line {
        let after = self
            .lines
            .partition_point(|line| line.letters.start <= letter);
        &self.lines[after - 1]
    }

    fn piece_of(&self, letter: usize) -> &Piece {
        &self.pieces[self.line_of(letter).piece]
    }

    /// The row and the first column of a letter.
    pub fn place(&self, letter: usize) -> (usize, usize) {
        if let Some(mark) = self.marks(letter..letter + 1, 0..usize::MAX).next() {
            let (rows, cols) = mark.cells();
            return (rows.end - 1, cols.start);
        }
        (self.line_of(letter).row, self.letters[letter].col as usize)
    }

    /// The rows of the line that a letter is in. Large letters have more than one.
    pub fn rows(&self, letter: usize) -> Range<usize> {
        let line = self.line_of(letter);
        line.top..line.row + 1
    }

    /// The paragraph or the like that a letter is in.
    pub fn around(&self, letter: usize) -> Range<usize> {
        self.piece_of(letter).letters.clone()
    }

    /// The letter that people read first of those in rows with something in common.
    pub fn first_in(&self, is_meant: impl Fn(usize) -> bool) -> Option<usize> {
        let line = self.lines.iter().find(|line| is_meant(line.row))?;
        line.letters.clone().find(|index| !self.is_space(*index))
    }

    /// The cells of some letters: a row and some of its columns for each line.
    pub fn cells(&self, letters: Range<usize>) -> impl Iterator<Item = (usize, Range<usize>)> {
        let first = self
            .lines
            .partition_point(|line| line.letters.end <= letters.start);
        let lines = self.lines[first..].iter();
        let end = letters.end;
        let lines = lines.take_while(move |line| line.letters.start < end);
        let start = letters.start;
        lines.flat_map(move |line| {
            let letters = &self.letters[line.letters.start.max(start)..line.letters.end.min(end)];
            let cols = |first: &Letter, last: &Letter| {
                first.col as usize..last.col as usize + usize::from(last.width)
            };
            let mut tall = letters.iter().filter(|letter| letter.is_tall);
            let above = tall.next().map(|first| {
                let last = tall.next_back().unwrap_or(first);
                (line.row - 1, cols(first, last))
            });
            let own = letters.first().zip(letters.last());
            let own = own.map(|(first, last)| (line.row, cols(first, last)));
            above.into_iter().chain(own)
        })
    }

    /// Exactly where some letters are, if this is a PDF: a part of each line that is in some rows.
    pub fn marks(&self, letters: Range<usize>, rows: Range<usize>) -> impl Iterator<Item = Mark> {
        let first = self
            .lines
            .partition_point(|line| line.letters.end <= letters.start);
        let end = letters.end;
        let lines = self.lines.iter().enumerate().skip(first);
        let lines = lines.take_while(move |(_, line)| line.letters.start < end);
        let paper = self.paper.iter();
        paper.flat_map(move |paper| {
            let (lines, rows) = (lines.clone(), rows.clone());
            let lines =
                lines.filter(move |(_, line)| line.top < rows.end && line.row >= rows.start);
            let letters = letters.clone();
            lines.filter_map(move |(index, line)| {
                let from = letters.start.max(line.letters.start);
                let to = letters.end.min(line.letters.end);
                // Accents count as well in there.
                let marks = |letter: usize| self.marks.partition_point(|(at, _)| *at < letter);
                let before = marks(line.letters.start);
                let place = |letter: usize| letter - line.letters.start + marks(letter) - before;
                let id = *paper.lines.get(index)?;
                paper.letters.mark(id, place(from)..place(to))
            })
        })
    }

    /// Some letters as people want to have them somewhere else. What is only on several lines because there
    /// was no room is on one line.
    pub fn text(&self, letters: Range<usize>) -> String {
        let mut text = String::new();
        let first_mark = self.marks.partition_point(|(at, _)| *at < letters.start);
        let mut marks = self.marks[first_mark..].iter().peekable();
        for index in letters.clone() {
            let letter = &self.letters[index];
            if index > letters.start {
                match letter.before {
                    Between::Nothing => {}
                    Between::Split => {
                        text.pop();
                    }
                    Between::Space => text.push(' '),
                    Between::Tab => text.push('\t'),
                    Between::Lines(count) => {
                        text.extend(std::iter::repeat_n('\n', count.into()));
                    }
                }
            }
            text.push(letter.c);
            while let Some((_, mark)) = marks.next_if(|(at, _)| *at == index) {
                text.push(*mark);
            }
        }
        text
    }

    /// The letter that the user means by a place on the page. If they have started at another one, what is in
    /// the same column as that one is meant, unless they point to something else.
    pub fn nearest(&self, (row, col): (usize, usize), start: Option<usize>) -> Option<usize> {
        let column = start.map(|start| &self.piece_of(start).cols);
        let is_meant = |line: &&Line| {
            let is_there = line.is_in(row) && line.cols.contains(&col);
            let piece = &self.pieces[line.piece];
            is_there || column.is_none_or(|column| overlap(&piece.cols, column))
        };
        let lines = self.by_row.iter().map(|index| &self.lines[*index]);
        let far = |line: &&Line| {
            let rows = distance(&(line.top..line.row + 1), row);
            (rows, distance(&line.cols, col))
        };
        let line = lines.filter(is_meant).min_by_key(far)?;
        Some(match line.row < row {
            _ if line.is_in(row) => self.nearest_in(line, col),
            true => line.letters.end - 1,
            false => line.letters.start,
        })
    }

    fn nearest_in(&self, line: &Line, col: usize) -> usize {
        let letters = &self.letters[line.letters.clone()];
        let after = letters.partition_point(|letter| letter.col as usize <= col);
        line.letters.start + after.saturating_sub(1)
    }

    /// Where a step leads to. `col` is the column that the user would like to stay in.
    pub fn go(&self, from: usize, step: Step, col: usize) -> usize {
        let last = self.letters.len() - 1;
        let line = &self.line_of(from).letters;
        let piece = self.line_of(from).piece;
        match step {
            Step::Letter { back: true } => from.saturating_sub(1),
            Step::Letter { back: false } => (from + 1).min(last),
            Step::Rows { count, back } => self.go_rows(from, count, back, col).unwrap_or(from),
            Step::Word { back: true } => {
                let mut before = (0..from).rev();
                before.find(|at| self.starts_word(*at)).unwrap_or(0)
            }
            Step::Word { back: false } => {
                let mut after = from + 1..=last;
                after.find(|at| self.starts_word(*at)).unwrap_or(last)
            }
            Step::WordEnd => {
                let mut after = from + 1..=last;
                after.find(|at| self.ends_word(*at)).unwrap_or(last)
            }
            Step::LineStart => line.start,
            Step::LineEnd => line.end - 1,
            Step::Piece { back: true } => match self.pieces[piece].letters.start {
                start if start == from => self.pieces[piece.saturating_sub(1)].letters.start,
                start => start,
            },
            Step::Piece { back: false } => {
                let next = self.pieces.get(piece + 1);
                next.map_or(last, |next| next.letters.start)
            }
            Step::Top => 0,
            Step::Bottom => last,
        }
    }

    fn go_rows(&self, from: usize, count: usize, back: bool, col: usize) -> Option<usize> {
        let row = self.line_of(from).row;
        let column = &self.piece_of(from).cols;
        let line = |index: &usize| &self.lines[*index];
        let start = self.by_row.partition_point(|index| line(index).row < row);
        let end = self.by_row.partition_point(|index| line(index).row <= row);
        let find = |is_meant: &dyn Fn(&Line) -> bool| match back {
            true => {
                let above = self.by_row[..start].iter().rev().map(line);
                nearest_line(above.filter(|line| is_meant(line)), (row, col), count)
            }
            false => {
                let below = self.by_row[end..].iter().map(line);
                nearest_line(below.filter(|line| is_meant(line)), (row, col), count)
            }
        };
        // What is beside the column that the user is in only matters if that has nothing more.
        let line = find(&|line| overlap(&self.pieces[line.piece].cols, column));
        Some(self.nearest_in(line.or_else(|| find(&|_| true))?, col))
    }

    fn is_space(&self, letter: usize) -> bool {
        self.letters[letter].c == ' '
    }

    fn starts_word(&self, letter: usize) -> bool {
        let Letter { c, before, .. } = self.letters[letter];
        let is_new =
            letter == 0 || !before.is_in_word() || kind(self.letters[letter - 1].c) != kind(c);
        is_new && c != ' '
    }

    fn ends_word(&self, letter: usize) -> bool {
        let c = self.letters[letter].c;
        let next = self.letters.get(letter + 1);
        c != ' ' && next.is_none_or(|it| !it.before.is_in_word() || kind(it.c) != kind(c))
    }

    /// Finds a letter of another drawing of the page. The text up to there has to be the same, but it can be
    /// somewhere else, and its lines can be shorter or longer.
    pub fn find_again(&self, other: &Self, letter: usize) -> Option<usize> {
        let place = other.line_of(letter).piece;
        let piece = &other.pieces[place].letters;
        let is_letter = |reading: &Self, at: &usize| !reading.is_space(*at);
        let letter = (letter..piece.end).find(|at| is_letter(other, at))?;
        let find_in = |piece: &Piece| {
            let mut own = piece.letters.clone().filter(|at| is_letter(self, at));
            let mut found = None;
            for at in (piece_start(other, letter)..=letter).filter(|at| is_letter(other, at)) {
                found = own.next();
                if self.letters[found?].c != other.letters[at].c {
                    return None;
                }
            }
            found
        };
        // It is most likely in the same place, or not far from there.
        let mut near: Vec<_> = (0..self.pieces.len()).collect();
        near.sort_by_key(|index| index.abs_diff(place));
        near.into_iter()
            .find_map(|index| find_in(&self.pieces[index]))
    }
}

fn piece_start(reading: &Reading, letter: usize) -> usize {
    reading.piece_of(letter).letters.start
}

/// The cells of each paragraph or the like, line by line, in the order in which people read them.
fn pieces_of(grid: &Grid) -> impl Iterator<Item = Vec<Raw<'_>>> {
    let mut pieces: Vec<(u32, Vec<Raw<'_>>)> = Vec::new();
    let mut places = FxHashMap::default();
    for cell in grid.text_cells() {
        let id = cell.piece.id;
        let place = *places.entry(id).or_insert_with(|| {
            pieces.push((id, Vec::new()));
            pieces.len() - 1
        });
        let lines = &mut pieces[place].1;
        match lines.last_mut().filter(|line| line.row == cell.row) {
            Some(line) => line.cells.push(cell),
            None => lines.push(Raw {
                row: cell.row,
                start: cell.piece.line,
                cells: vec![cell],
            }),
        }
    }
    pieces.sort_by_key(|(id, _)| *id);
    pieces.into_iter().map(|(_, lines)| lines)
}

fn between(one: &Piece, next: &Piece) -> Between {
    let (first, last) = (*one.rows.start(), *one.rows.end());
    match next.rows.start().checked_sub(last) {
        Some(rows @ 1..) => Between::Lines(rows.min(2) as u16),
        _ if *next.rows.end() >= first && next.cols.start >= one.cols.end => Between::Tab,
        // It goes on at the top of another column.
        _ => Between::Lines(2),
    }
}

/// The line that is `count` rows away from a place, or a bit less, or the next one if there is none. The lines
/// have to start with the nearest ones.
fn nearest_line<'a>(
    lines: impl Iterator<Item = &'a Line>,
    (row, col): (usize, usize),
    count: usize,
) -> Option<&'a Line> {
    let mut best: Option<&Line> = None;
    for line in lines {
        match best {
            Some(best) if line.row != best.row && line.row.abs_diff(row) > count => break,
            Some(best)
                if line.row == best.row
                    && distance(&line.cols, col) >= distance(&best.cols, col) => {}
            _ => best = Some(line),
        }
    }
    best
}

/// How far a column is from some others.
fn distance(cols: &Range<usize>, col: usize) -> usize {
    let before = cols.start.saturating_sub(col);
    before.max((col + 1).saturating_sub(cols.end))
}

fn overlap(one: &Range<usize>, other: &Range<usize>) -> bool {
    one.start < other.end && other.start < one.end
}

/// Letters of the same kind next to each other are a word.
fn kind(c: char) -> u8 {
    match c {
        ' ' => 0,
        '_' => 1,
        c if c.is_alphanumeric() => 1,
        _ => 2,
    }
}

#[cfg(test)]
mod tests;
