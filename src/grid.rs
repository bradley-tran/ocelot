//! A page drawn as terminal cells.

use std::collections::HashSet;
use std::fmt::Write;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::cell_font::{char_width, is_layout_control, is_private_use};
use crate::screen::width;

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

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Cell {
    /// The character and any combining marks. Empty for the right half of a wide character.
    text: String,
    style: Style,
    action: Option<Id>,
    image: Option<Id>,
    /// The frame that is seen here.
    frame: Option<Id>,
    /// Nothing if the cell has no text, or only had it before something covered it.
    piece: Option<Piece>,
}

/// Text that belongs together, such as a paragraph.
#[derive(Clone, Copy, PartialEq, Default, Debug, Serialize, Deserialize)]
pub struct Piece {
    pub id: Id,
    /// Whether this line starts in the middle of a word.
    pub goes_on: bool,
}

/// What [`Grid::mark`] puts in cells. No page can have this as text.
const MARK: char = '\0';

impl Cell {
    fn is_wide(&self) -> bool {
        // Most cells have a simple letter or a space.
        self.text.len() > 1 && width(&self.text) > 1
    }

    fn is_text(&self) -> bool {
        // The blocks that pictures are made of are not text.
        let is_blank = |c| matches!(c, ' ' | MARK | '▌' | '\u{1FB00}'..='\u{1FB3B}');
        !self.text.chars().all(is_blank)
    }
}

/// Identifies an action, image or frame by its position in the page's list of them.
pub type Id = u32;

/// How much to add to the numbers in a frame, because the page around it has numbers of its own.
#[derive(Clone, Copy)]
pub struct Shift {
    pub action: Id,
    pub image: Id,
    pub piece: Id,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Grid {
    pub cols: usize,
    blank: Cell,
    rows: Vec<Vec<Cell>>,
    /// Characters drawn over other characters, which means the page's layout did not fit the grid.
    pub collisions: usize,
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
        let blank = Cell {
            text: " ".into(),
            style,
            action: None,
            image: None,
            frame: None,
            piece: None,
        };
        Self {
            cols,
            rows: vec![vec![blank.clone(); cols]; rows],
            blank,
            collisions: 0,
        }
    }

    /// Whether a grid from the process of a page can be shown. That process runs the page's scripts,
    /// so it could be made to send terminal commands as text, or rows that do not fit.
    pub fn is_valid(&self) -> bool {
        let fits = |cell: &Cell| {
            let is_text = |c: char| !c.is_control() && !is_layout_control(c);
            width(&cell.text) <= 2 && cell.text.chars().all(is_text)
        };
        let is_row = |row: &Vec<Cell>| {
            row.len() == self.cols
                && row.iter().all(fits)
                && row.iter().map(|cell| width(&cell.text)).sum::<usize>() == self.cols
        };
        // No terminal is wider than this, and rows below the page are filled with this many cells.
        let is_real = self.cols <= usize::from(u16::MAX);
        is_real && fits(&self.blank) && self.rows.iter().all(is_row)
    }

    /// Puts any text in a cell, as only the process of a page that has been taken over would.
    #[cfg(test)]
    pub fn smuggle(&mut self, text: &str) {
        self.rows[0][0].text = text.into();
    }

    pub fn height(&self) -> usize {
        self.rows.len()
    }

    pub fn background(&self, col: i64, row: i64) -> Rgb {
        self.index(col, row)
            .map_or(self.blank.style.bg, |(c, r)| self.rows[r][c].style.bg)
    }

    /// Paints a background over an area, hiding whatever was drawn there.
    pub fn fill(&mut self, cols: Range<i64>, rows: Range<i64>, color: [f32; 4]) {
        self.color(cols.clone(), rows.clone(), color);
        if color[3] > 0.5 {
            for row in rows.start.max(0)..rows.end.min(self.rows.len() as i64) {
                self.cut(cols.clone(), row as usize);
                for col in cols.start.max(0)..cols.end.min(self.cols as i64) {
                    let cell = &mut self.rows[row as usize][col as usize];
                    cell.text = " ".into();
                    cell.action = None;
                    cell.image = None;
                    cell.frame = None;
                    cell.piece = None;
                    cell.style.underline = false;
                    cell.style.strike = false;
                }
            }
        }
    }

    /// Removes the wide characters of a row that are only partly in the given columns, which are about
    /// to get something else.
    fn cut(&mut self, cols: Range<i64>, row: usize) {
        let cells = &mut self.rows[row];
        let end = cols.end.clamp(0, cells.len() as i64) as usize;
        let start = cols.start.max(0) as usize;
        if start >= end {
            return;
        }
        if start > 0 && cells[start].text.is_empty() {
            cells[start - 1].text = " ".into();
        }
        if let Some(rest) = cells.get_mut(end).filter(|cell| cell.text.is_empty()) {
            rest.text = " ".into();
        }
    }

    /// Paints a background behind what is in an area.
    pub fn color(&mut self, cols: Range<i64>, rows: Range<i64>, color: [f32; 4]) {
        for row in rows.start.max(0)..rows.end.min(self.rows.len() as i64) {
            for col in cols.start.max(0)..cols.end.min(self.cols as i64) {
                let cell = &mut self.rows[row as usize][col as usize];
                cell.style.bg = blend(color, cell.style.bg);
            }
        }
    }

    /// Makes an area do something when it is picked.
    pub fn set_action(&mut self, cols: Range<i64>, rows: Range<i64>, action: Id) {
        for row in rows.start.max(0)..rows.end.min(self.rows.len() as i64) {
            for col in cols.start.max(0)..cols.end.min(self.cols as i64) {
                self.rows[row as usize][col as usize].action = Some(action);
            }
        }
    }

    /// Marks cells that should get something later if nothing covers them until then. Gives back their
    /// text, for [`Self::unmark`].
    pub fn mark(&mut self, cols: Range<i64>, row: i64) -> Vec<String> {
        let mark = |col| {
            let (col, row) = self.index(col, row)?;
            Some(std::mem::replace(
                &mut self.rows[row][col].text,
                MARK.into(),
            ))
        };
        cols.map(mark).map(Option::unwrap_or_default).collect()
    }

    /// Puts the text back where nothing has covered the marks, and says whether that is everywhere.
    pub fn unmark(&mut self, cols: Range<i64>, row: i64, texts: Vec<String>) -> bool {
        let mut is_free = true;
        for (col, text) in cols.zip(texts) {
            let cell = self.index(col, row).map(|(c, r)| &mut self.rows[r][c]);
            match cell.filter(|cell| cell.text.contains(MARK)) {
                Some(cell) => cell.text = text,
                None => is_free = false,
            }
        }
        is_free
    }

    pub fn has_text(&self, col: i64, row: i64) -> bool {
        self.index(col, row)
            .is_some_and(|(col, row)| self.rows[row][col].is_text())
    }

    /// Whether an area has nothing to see except its background.
    pub fn is_blank(&self, cols: Range<usize>, rows: Range<usize>) -> bool {
        self.rows[rows]
            .iter()
            .flat_map(|row| &row[cols.clone()])
            .all(|cell| cell.image.is_none() && cell.text.trim().is_empty())
    }

    /// Whether a cell shows only the given background, and does nothing when it is picked.
    pub fn is_free(&self, col: usize, row: usize, background: Rgb) -> bool {
        let cell = self.rows.get(row).and_then(|cells| cells.get(col));
        cell.is_some_and(|cell| cell.action.is_none() && cell.style.bg == background)
            && self.is_blank(col..col + 1, row..row + 1)
    }

    /// Marks an area as showing an image.
    pub fn set_image(&mut self, cols: Range<i64>, rows: Range<i64>, image: Id) {
        for row in rows.start.max(0)..rows.end.min(self.rows.len() as i64) {
            for col in cols.start.max(0)..cols.end.min(self.cols as i64) {
                self.rows[row as usize][col as usize].image = Some(image);
            }
        }
    }

    /// Leaves room for a frame.
    pub fn set_frame(&mut self, cols: Range<usize>, rows: Range<usize>, frame: Id) {
        for row in rows {
            self.cut(cols.start as i64..cols.end as i64, row);
            for cell in &mut self.rows[row][cols.clone()] {
                *cell = Cell {
                    frame: Some(frame),
                    ..self.blank.clone()
                };
            }
        }
    }

    /// Removes what a frame has shown.
    pub fn empty_frame(&mut self, frame: Id, (cols, rows): (&Range<usize>, &Range<usize>)) {
        let rows = self.rows.iter_mut().take(rows.end).skip(rows.start);
        let cells = rows.flat_map(|row| row.iter_mut().take(cols.end).skip(cols.start));
        for cell in cells.filter(|cell| cell.frame == Some(frame)) {
            *cell = Cell {
                frame: Some(frame),
                ..self.blank.clone()
            };
        }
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
        for row in rows.clone() {
            let from = usize::try_from(row as i64 - top).ok();
            let from = from.and_then(|row| content.rows.get(row));
            let Some(cells) = self.rows.get_mut(row) else {
                break;
            };
            let end = cols.end.min(cells.len());
            for (col, place) in cells.iter_mut().enumerate().take(end).skip(cols.start) {
                if place.frame != Some(frame) {
                    continue;
                }
                let cell = usize::try_from(col as i64 - left).ok();
                let cell = cell.and_then(|col| from?.get(col));
                let mut cell = cell.unwrap_or(&content.blank).clone();
                cell.action = cell.action.map(|id| id + shift.action);
                cell.image = cell.image.map(|id| id + shift.image);
                if let Some(piece) = &mut cell.piece {
                    piece.id += shift.piece;
                }
                cell.frame = Some(frame);
                *place = cell;
            }
            // Something can cover a half of a wide character.
            for col in cols.start..end {
                let is_ours = |cell: &Cell| cell.frame == Some(frame);
                let next = cells.get(col + 1).filter(|cell| is_ours(cell));
                let has_rest = next.is_some_and(|cell| cell.text.is_empty());
                let before = col.checked_sub(1).map(|before| &cells[before]);
                let is_rest = before.is_some_and(|cell| is_ours(cell) && cell.is_wide());
                let cell = &cells[col];
                let is_half = (cell.is_wide() && !has_rest) || (cell.text.is_empty() && !is_rest);
                if is_ours(cell) && is_half {
                    cells[col].text = " ".into();
                }
            }
        }
    }

    /// The largest number that a piece of text has.
    pub fn last_piece(&self) -> Id {
        let pieces = self.rows.iter().flatten().filter_map(|cell| cell.piece);
        pieces.map(|piece| piece.id).max().unwrap_or(0)
    }

    /// Whether cells only refer to this many frames.
    pub fn has_frames(&self, count: usize) -> bool {
        let mut frames = self.rows.iter().flatten().filter_map(|cell| cell.frame);
        frames.all(|frame| (frame as usize) < count)
    }

    /// Draws one cell of a picture.
    pub fn put_picture(&mut self, col: i64, row: i64, c: char, fg: Rgb, bg: Rgb) {
        if let Some((col, row)) = self.index(col, row) {
            self.cut(col as i64..col as i64 + 1, row);
            let cell = &mut self.rows[row][col];
            cell.text = c.into();
            cell.frame = None;
            cell.piece = None;
            cell.style = Style {
                fg,
                bg,
                ..self.blank.style
            };
        }
    }

    /// Draws one character, keeping the background that is already there.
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
                let start = if self.rows[row][col].text.is_empty() {
                    col.saturating_sub(1)
                } else {
                    col
                };
                self.rows[row][start].text.push(c);
            }
            return;
        }
        let Some((col, row)) = self.index(col, row) else {
            return;
        };
        if col + width > self.cols {
            return;
        }
        self.cut(col as i64..(col + width) as i64, row);
        let cells = &mut self.rows[row][col..col + width];
        if !c.is_whitespace() && cells.iter().any(Cell::is_text) {
            self.collisions += 1;
        }
        style.bg = cells[0].style.bg;
        for cell in cells.iter_mut() {
            *cell = Cell {
                text: String::new(),
                style,
                action,
                image: None,
                frame: None,
                piece: Some(piece),
            };
        }
        // Non-breaking spaces only matter to layout, and would be a nuisance in copied text.
        cells[0].text.push(if c == '\u{a0}' { ' ' } else { c });
    }

    fn index(&self, col: i64, row: i64) -> Option<(usize, usize)> {
        let (col, row) = (usize::try_from(col).ok()?, usize::try_from(row).ok()?);
        (col < self.cols && row < self.rows.len()).then_some((col, row))
    }

    /// The row, column and text of each cell that has text, in reading order, with the piece that it
    /// belongs to.
    pub fn text_cells(&self) -> impl Iterator<Item = (usize, usize, Piece, &str)> {
        self.rows.iter().enumerate().flat_map(|(row, cells)| {
            let cells = cells.iter().enumerate();
            cells
                .filter(|(_, cell)| !cell.text.is_empty())
                .filter_map(move |(col, cell)| Some((row, col, cell.piece?, cell.text.as_str())))
        })
    }

    /// What some cells of a row show.
    pub fn text_in(&self, row: usize, cols: Range<usize>) -> String {
        let cells = self.rows.get(row).and_then(|cells| cells.get(cols));
        let cells = cells.unwrap_or_default().iter();
        cells.map(|cell| cell.text.as_str()).collect()
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            let line: String = row.iter().map(|cell| cell.text.as_str()).collect();
            out.push_str(line.trim_end());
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

    /// Writes one row with its colors. Rows below the end of the page are empty.
    pub fn write_row(&self, out: &mut String, row: usize) {
        let Some(cells) = self.rows.get(row) else {
            write_style(out, &self.blank.style);
            out.extend(std::iter::repeat_n(' ', self.cols));
            out.push_str("\x1b[0m");
            return;
        };
        let mut current = None;
        for cell in cells {
            if current != Some(cell.style) {
                write_style(out, &cell.style);
                current = Some(cell.style);
            }
            out.push_str(&cell.text);
        }
        out.push_str("\x1b[0m");
    }

    /// What can be picked at a place.
    pub fn action_at(&self, row: usize, col: usize) -> Option<Id> {
        self.rows.get(row)?.get(col)?.action
    }

    /// The first cell of each action in the given rows, in reading order.
    pub fn actions_in(&self, rows: Range<usize>) -> Vec<Spot> {
        self.spots(rows, |cell| cell.action)
    }

    /// The first cell of each image in the given rows, in reading order.
    pub fn images_in(&self, rows: Range<usize>) -> Vec<Spot> {
        self.spots(rows, |cell| cell.image)
    }

    fn spots(&self, rows: Range<usize>, id: impl Fn(&Cell) -> Option<Id>) -> Vec<Spot> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let visible = self.rows.iter().enumerate().take(rows.end).skip(rows.start);
        for (row, cells) in visible {
            for (col, cell) in cells.iter().enumerate() {
                if let Some(id) = id(cell).filter(|id| seen.insert(*id)) {
                    found.push(Spot { id, col, row });
                }
            }
        }
        found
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
