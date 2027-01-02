//! Shows a note of a PDF above the status bar, with the answers to it.

use super::*;
use crate::paper::Note;
use crate::prompt::wrap;

/// A note that the user reads.
pub struct Reading {
    /// The numbers of its page and of itself on there.
    pub page: u32,
    pub number: u32,
    /// The first line on screen. Long ones do not fit.
    first: usize,
}

/// Where a note is on screen, and what is in it.
pub struct Sheet {
    pub rows: Range<usize>,
    lines: Vec<Line>,
    first: usize,
}

struct Line {
    text: String,
    /// Whether it says who has written what follows.
    is_head: bool,
}

impl Sheet {
    /// How many lines there are out of sight below it.
    fn below(&self) -> usize {
        self.lines.len() - self.first - self.rows.len()
    }
}

/// Everything that is in a note, in lines for a screen that is so wide.
fn lines(note: &Note, cols: usize) -> Vec<Line> {
    let mut lines = Vec::new();
    for (index, said) in note.said.iter().enumerate() {
        // Deep answers still need some room.
        let edge = 1 + (2 * usize::from(said.depth)).min(cols / 3);
        let space = cols.saturating_sub(edge + 1).max(1);
        let mut add = |text: &str, is_head: bool| {
            lines.push(Line {
                text: " ".repeat(edge) + text,
                is_head,
            });
        };
        if index > 0 {
            add("", false);
        }
        add(&shorten(&said.head(), space), true);
        for line in wrap(&said.text, space) {
            add(said.text[line].trim_end(), false);
        }
    }
    lines
}

impl Viewer {
    /// Shows a note, unless the page does not have it anymore.
    pub(super) fn read_note(&mut self, page: u32, number: u32) {
        if self.note(page, number).is_some() {
            self.mode = Mode::Note(Reading {
                page,
                number,
                first: 0,
            });
        }
    }

    fn note(&self, page: u32, number: u32) -> Option<Note> {
        let current = self.page()?;
        let current = current.borrow();
        let notes = current.paper.as_ref()?.notes.get(&page)?;
        notes.get(number as usize).cloned()
    }

    /// The note that the user reads, if there is one.
    pub(super) fn note_sheet(&self) -> Option<Sheet> {
        let Mode::Note(reading) = &self.mode else {
            return None;
        };
        let lines = lines(&self.note(reading.page, reading.number)?, self.cols);
        let count = lines.len().min((self.rows / 2).max(1));
        Some(Sheet {
            rows: self.rows - count..self.rows,
            first: reading.first.min(lines.len() - count),
            lines,
        })
    }

    pub(super) fn write_note(&self, out: &mut String) {
        let Some(sheet) = self.note_sheet() else {
            return;
        };
        let shown = sheet.lines.iter().skip(sheet.first);
        for (row, line) in sheet.rows.clone().zip(shown) {
            let bold = if line.is_head { "\x1b[1m" } else { "" };
            let (style, text) = (&self.palette.menu, fit(&line.text, self.cols));
            let _ = write!(out, "\x1b[{};1H{style}{bold}{text}\x1b[0m", row + 1);
        }
    }

    /// What the status bar says while the user reads a note.
    pub(super) fn note_text(&self) -> Option<String> {
        let sheet = self.note_sheet()?;
        Some(match (sheet.below(), sheet.first) {
            (0, 0) => "A note  (Esc: close)".into(),
            (0, _) => "The end of the note  (k: up, Esc: close)".into(),
            (1, _) => "A note, and one more line  (j: down, Esc: close)".into(),
            (more, _) => format!("A note, and {more} more lines  (j: down, Esc: close)"),
        })
    }

    /// Scrolls a note that is too long for the screen. Everything else belongs to the page again.
    pub(super) fn note_key(&mut self, key: KeyEvent, reading: Reading) -> Flow {
        let down = match self.keys.command(key) {
            _ if key.code == KeyCode::Esc => return Flow::Continue,
            Some(Command::LineDown) => 1,
            Some(Command::LineUp) => -1,
            Some(Command::HalfDown | Command::ScreenDown) => self.rows as isize / 2 - 1,
            Some(Command::HalfUp | Command::ScreenUp) => 1 - self.rows as isize / 2,
            _ => return self.normal_key(key),
        };
        self.mode = Mode::Note(reading);
        if !self.scroll_note(down) {
            self.mode = Mode::Normal;
            return self.normal_key(key);
        }
        Flow::Continue
    }

    /// Scrolls the note on screen. Tells whether it is long enough for that.
    pub(super) fn scroll_note(&mut self, down: isize) -> bool {
        let Some(sheet) = self.note_sheet() else {
            return false;
        };
        let last = sheet.lines.len() - sheet.rows.len();
        if let Mode::Note(reading) = &mut self.mode {
            reading.first = sheet.first.saturating_add_signed(down).min(last);
        }
        last > 0
    }
}
