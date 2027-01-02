//! Selects text on the page to copy it: with a cursor that the keys move, or by dragging the mouse.

use std::rc::Weak;

use super::mouse::SHAKING;
use super::*;
use crate::paper::{Letters, Mark};
use crate::screen::Clip;
use crate::select::{Reading, Step};

/// How often the page scrolls by a row while the user drags the mouse out of it.
pub const DRAG_PAUSE: Duration = Duration::from_millis(50);

/// The part of the page that the user selects.
pub struct Selection {
    page: Weak<RefCell<Page>>,
    /// Which drawing of the page the letters are from.
    drawing: usize,
    reading: Reading,
    /// The letter where the user is.
    cursor: usize,
    /// The letter at the other end, once the user has started to select.
    start: Option<usize>,
    /// The column that the cursor stays in when it goes up and down.
    col: usize,
}

impl Selection {
    /// The letters that are selected, if there are any.
    fn letters(&self) -> Option<Range<usize>> {
        let start = self.start?;
        Some(start.min(self.cursor)..start.max(self.cursor) + 1)
    }

    fn go_to(&mut self, letter: usize) {
        self.cursor = letter;
        self.col = self.reading.place(letter).1;
    }

    /// Where the cursor and what is selected are in a PDF, as far as that is in some rows.
    pub fn marks(&self, rows: Range<usize>) -> (Option<Mark>, impl Iterator<Item = Mark>) {
        let cursor = self
            .reading
            .marks(self.cursor..self.cursor + 1, rows.clone())
            .next();
        let letters = self.letters().into_iter();
        let marks = letters.flat_map(move |letters| self.reading.marks(letters, rows.clone()));
        (cursor, marks)
    }

    /// The row and the columns of what is selected, for each line.
    pub fn cells(&self) -> impl Iterator<Item = (usize, Range<usize>)> {
        let letters = self.letters().into_iter();
        letters.flat_map(|letters| self.reading.cells(letters))
    }
}

impl Viewer {
    /// Shows a cursor on the page, or lets the keys change what the user has selected with the mouse.
    pub(super) fn start_selecting(&mut self) {
        if self.selected().is_none() {
            let rows = self.top()..self.top() + self.rows;
            let Some(mut selection) = self.read_page() else {
                self.message = Some("There is no text on this page".into());
                return;
            };
            let found = self.tab.find.as_ref().filter(|_| self.shows_found());
            let found = found.and_then(|find| find.found[find.current?].parts.first());
            let found = found.and_then(|(row, cols)| {
                let reading = &selection.reading;
                reading.nearest((*row, cols.start), None)
            });
            let first = || {
                let page = self.page()?;
                let page = page.borrow();
                let reading = &selection.reading;
                reading.first_in(|row| page.painting.sees(row, &rows))
            };
            let Some(cursor) = found.or_else(first) else {
                self.message = Some("There is no text on this screen".into());
                return;
            };
            selection.go_to(cursor);
            self.selection = Some(selection);
        }
        self.mode = Mode::Select;
    }

    /// The text of the current page, unless it has none.
    fn read_page(&self) -> Option<Selection> {
        let page = self.page()?;
        let (drawing, reading) = {
            let page = page.borrow();
            (page.drawings, self.reading_of(&page))
        };
        (!reading.is_empty()).then(|| Selection {
            page: Rc::downgrade(&page),
            drawing,
            reading,
            cursor: 0,
            start: None,
            col: 0,
        })
    }

    fn reading_of(&self, page: &Page) -> Reading {
        match self.letters(page) {
            Some(letters) => Reading::of(letters),
            None => Reading::new(page.painting.whole()),
        }
    }

    /// The letters of a PDF, if the user sees it as it is printed.
    pub(super) fn letters(&self, page: &Page) -> Option<Letters> {
        let paper = page.paper.as_ref()?;
        paper.letters(&page.painting, self.gallery.cell()?)
    }

    /// What the user has selected on the page that they see.
    pub(super) fn selected(&self) -> Option<&Selection> {
        let page = Rc::downgrade(&self.page()?);
        self.selection
            .as_ref()
            .filter(|selection| selection.page.ptr_eq(&page))
    }

    /// Finds the text again if the page has been drawn since. Ends the selection if it is gone.
    pub(super) fn go_on_selecting(&mut self) {
        if self.selection.is_none() {
            return;
        }
        if self.selected().is_none() {
            self.end_selection();
            return;
        }
        let Some(page) = self.page() else { return };
        let drawing = page.borrow().drawings;
        let (top, rows) = (self.top(), self.rows);
        if (self.selection.as_ref()).is_none_or(|it| it.drawing == drawing) {
            return;
        }
        let reading = self.reading_of(&page.borrow());
        let Some(selection) = &mut self.selection else {
            return;
        };
        let old = std::mem::replace(&mut selection.reading, reading);
        selection.drawing = drawing;
        let find = |letter| selection.reading.find_again(&old, letter);
        let start = selection.start.map(find);
        match (find(selection.cursor), start) {
            (Some(cursor), None) => selection.cursor = cursor,
            (Some(cursor), Some(Some(start))) => {
                (selection.cursor, selection.start) = (cursor, Some(start));
            }
            // Nothing is lost yet, so the user can start somewhere else.
            (None, None)
                if let Some(cursor) = selection
                    .reading
                    .first_in(|row| page.borrow().painting.sees(row, &(top..top + rows))) =>
            {
                selection.go_to(cursor);
            }
            _ => {
                self.end_selection();
                self.message = Some("The page has changed, and the text is gone".into());
            }
        }
    }

    pub(super) fn end_selection(&mut self) {
        (self.selection, self.drag) = (None, None);
        if let Mode::Select = self.mode {
            self.mode = Mode::Normal;
        }
    }

    /// Handles a key while the user moves the cursor over the page.
    pub(super) fn select_key(&mut self, key: KeyEvent) {
        if self.selected().is_none() {
            return;
        }
        self.mode = Mode::Select;
        let half = (self.rows / 2).max(1);
        let screen = self.rows.saturating_sub(2).max(1);
        let rows = |count, back| Some(Step::Rows { count, back });
        let has_control = key.modifiers.contains(KeyModifiers::CONTROL);
        let step = match key.code {
            KeyCode::Char('d') if has_control => rows(half, false),
            KeyCode::Char('u') if has_control => rows(half, true),
            _ if has_control => None,
            KeyCode::Char('h') | KeyCode::Left => Some(Step::Letter { back: true }),
            KeyCode::Char('l') | KeyCode::Right => Some(Step::Letter { back: false }),
            KeyCode::Char('j') | KeyCode::Down => rows(1, false),
            KeyCode::Char('k') | KeyCode::Up => rows(1, true),
            KeyCode::PageDown => rows(screen, false),
            KeyCode::PageUp => rows(screen, true),
            KeyCode::Char('w') => Some(Step::Word { back: false }),
            KeyCode::Char('b') => Some(Step::Word { back: true }),
            KeyCode::Char('e') => Some(Step::WordEnd),
            KeyCode::Char('0') | KeyCode::Home => Some(Step::LineStart),
            KeyCode::Char('$') | KeyCode::End => Some(Step::LineEnd),
            KeyCode::Char('{') => Some(Step::Piece { back: true }),
            KeyCode::Char('}') => Some(Step::Piece { back: false }),
            KeyCode::Char('g') => Some(Step::Top),
            KeyCode::Char('G') => Some(Step::Bottom),
            _ => None,
        };
        let Some(selection) = &mut self.selection else {
            return;
        };
        let Selection {
            cursor, start, col, ..
        } = *selection;
        match (key.code, step) {
            (_, Some(step)) => {
                let letter = selection.reading.go(cursor, step, col);
                match step {
                    Step::Rows { .. } => selection.cursor = letter,
                    _ => selection.go_to(letter),
                }
            }
            (KeyCode::Char('v'), _) => selection.start = Some(cursor),
            (KeyCode::Char('V'), _) => {
                let other = start.unwrap_or(cursor);
                let first = selection.reading.around(other.min(cursor)).start;
                let last = selection.reading.around(other.max(cursor)).end - 1;
                let is_backwards = cursor < other;
                let ends = if is_backwards {
                    (last, first)
                } else {
                    (first, last)
                };
                selection.start = Some(ends.0);
                selection.go_to(ends.1);
            }
            (KeyCode::Char('o'), _) => {
                if let Some(other) = start {
                    selection.start = Some(cursor);
                    selection.go_to(other);
                }
            }
            (KeyCode::Char('y') | KeyCode::Enter, _) => return self.copy_selected(),
            (KeyCode::Esc, _) => return self.end_selection(),
            _ => return,
        }
        self.show_cursor();
    }

    /// Scrolls to the cursor, but not further than that takes.
    fn show_cursor(&mut self) {
        let Some(selection) = &self.selection else {
            return;
        };
        let rows = selection.reading.rows(selection.cursor);
        let (mark, _) = selection.marks(rows.clone());
        if let Some(mark) = mark {
            self.shift_to(&mark);
        }
        let Some(page) = self.page() else { return };
        let start = page.borrow_mut().painting.reveal(rows.clone());
        let end = start + rows.len();
        let top = self.top();
        if page.borrow().painting.is_stuck(rows.start) && self.sees_drawn(rows.start) {
            return;
        }
        if start < top + self.hidden_rows() {
            self.scroll_to(self.clear_top(start));
            self.show_headers(false);
        } else if end > top + self.rows {
            self.scroll_to(end - self.rows);
        }
    }

    /// The row and column of the screen where the cursor is.
    pub(super) fn cursor_place(&self) -> Option<(usize, usize)> {
        let selection = self
            .selected()
            .filter(|_| matches!(self.mode, Mode::Select))?;
        let (row, col) = selection.reading.place(selection.cursor);
        let page = self.page()?;
        if page.borrow().is_printed() {
            // A marker shows it, because several letters can be in a cell.
            return None;
        }
        let (row, _) = page.borrow().painting.seen(row, col..col + 1)?;
        let row = row.checked_sub(self.top()).filter(|row| *row < self.rows)?;
        Some((row, col))
    }

    /// The text that the user has selected, and how many letters it has. Gives an error if the terminal would
    /// not take all of it.
    fn selected_text(&self) -> Option<Result<(String, usize), String>> {
        let selection = self.selected()?;
        let letters = selection.letters()?;
        let count = letters.len();
        let text = selection.reading.text(letters);
        Some(match text.len() {
            0..=LONGEST_COPY => Ok((text, count)),
            _ => Err("This is too much text to copy at once".into()),
        })
    }

    pub(super) fn copy_selected(&mut self) {
        match self.selected_text() {
            Some(Ok((text, count))) => {
                self.message = Some(format!("Copied {}", count_text(count)));
                self.copied = Some((Clip::Board, text));
                self.end_selection();
            }
            Some(Err(message)) => self.message = Some(message),
            None => self.message = Some("Press v first, and go to where the text ends".into()),
        }
    }

    /// What the status bar says about the selection.
    pub(super) fn selection_text(&self) -> Option<String> {
        let is_moving = matches!(self.mode, Mode::Select);
        let selection = self
            .selected()
            .filter(|_| is_moving || matches!(self.mode, Mode::Normal))?;
        let count = selection.letters().map(|letters| count_text(letters.len()));
        Some(match count {
            Some(count) if is_moving => format!("{count}  (y: copy, o: other end, Esc: end)"),
            Some(count) => format!("{count}  (y: copy, Esc: end)"),
            None => "Select text  (v: from here, V: paragraph, Esc: end)".into(),
        })
    }

    /// The user moves the mouse with the button down. This selects text, unless they do that somewhere else.
    pub(super) fn drag(&mut self, place: Place) {
        if self.drag.is_none() {
            let Some(press) = self.press.as_ref() else {
                return;
            };
            let is_shaking = press.is_on_action()
                && press.place.row == place.row
                && press.place.col.abs_diff(place.col) <= SHAKING;
            let from = press.place;
            if is_shaking || place == from || from.row >= self.rows || !self.can_drag(from) {
                return;
            }
            self.leave_mode();
            self.end_selection();
            let Some(mut selection) = self.read_page() else {
                return;
            };
            let from = self.drawn_place(from, None);
            let Some(start) = selection.reading.nearest(from, None) else {
                return;
            };
            selection.start = Some(start);
            selection.go_to(start);
            self.selection = Some(selection);
            self.message = None;
            // It is no click any more.
            self.press = None;
        }
        self.drag = Some(place);
        self.select_to(place);
    }

    /// Whether the user can start to select text at a place, because they see the page there.
    fn can_drag(&self, place: Place) -> bool {
        match self.mode {
            Mode::Normal | Mode::Select | Mode::Hints(_) | Mode::Find { .. } => true,
            Mode::Edit { .. } => {
                let row = self.top() + place.row;
                let area = self.active_area();
                area.is_none_or(|(area, rows)| {
                    !rows.contains(&row) || !area.cols.contains(&place.col)
                })
            }
            _ => false,
        }
    }

    fn select_to(&mut self, place: Place) {
        let place = self.drawn_place(place, self.dragged_area());
        if let Some(selection) = &mut self.selection
            && let Some(letter) = selection.reading.nearest(place, selection.start)
        {
            selection.go_to(letter);
        }
    }

    /// The area that the user has started to select text in with the mouse.
    fn dragged_area(&self) -> Option<usize> {
        let selection = self.selection.as_ref()?;
        let (row, _) = selection.reading.place(selection.start?);
        self.page()?.borrow().painting.pane_of(row)
    }

    /// The row and column of the drawing at a place on the screen. If an area is given, it is the closest place
    /// in that.
    fn drawn_place(&self, place: Place, area: Option<usize>) -> (usize, usize) {
        let mut row = self.top() + place.row.min(self.rows.saturating_sub(1));
        let mut col = place.col;
        let Some(page) = self.page() else {
            return (row, col);
        };
        let page = page.borrow();
        let window = area.and_then(|area| page.painting.window(area));
        if let Some(window) = window.filter(|window| !window.is_empty()) {
            row = row.clamp(window.rows.start, window.rows.end - 1);
            col = col.clamp(window.cols.start, window.cols.end - 1);
        }
        (page.painting.source(row, col), col)
    }

    /// Which way the area has to scroll that the user selects text in, because they have dragged the mouse to its
    /// edge or beyond.
    fn area_direction(&self) -> Option<(usize, isize)> {
        let row = self.top() + self.drag?.row;
        let area = self.dragged_area()?;
        let page = self.page()?;
        let painting = &page.borrow().painting;
        let (window, pane) = (painting.window(area)?, &painting.panes[area]);
        match pane.scroll {
            scroll if row <= window.rows.start && scroll > 0 => Some((area, -1)),
            scroll if row + 1 >= window.rows.end && scroll < pane.last() => Some((area, 1)),
            _ => None,
        }
    }

    /// The direction to scroll in because the user has dragged the mouse to the edge of the page.
    pub(super) fn drag_direction(&self) -> Option<isize> {
        if let Some((_, direction)) = self.area_direction() {
            return Some(direction);
        }
        let Place { row, .. } = self.drag?;
        let last = self.last_scroll();
        match self.top() {
            top if row == 0 && top > 0 => Some(-1),
            top if row >= self.rows && top < last => Some(1),
            _ => None,
        }
    }

    pub(super) fn scroll_for_drag(&mut self) {
        if let (Some(direction), Some(place)) = (self.drag_direction(), self.drag) {
            match self.area_direction() {
                Some((area, _)) => {
                    self.scroll_area(area, direction);
                }
                None => self.scroll_by(direction),
            }
            self.select_to(place);
        }
    }

    /// The user has let go of the mouse. Terminals paste what is selected with a middle click, so Ocelot tells
    /// them. What the user has copied stays as it is. Says whether they have been dragging.
    pub(super) fn end_drag(&mut self) -> bool {
        if self.drag.take().is_none() {
            return false;
        }
        match self.selected_text() {
            Some(Ok((text, _))) => self.copied = Some((Clip::Selection, text)),
            Some(Err(message)) => self.message = Some(message),
            None => {}
        }
        true
    }
}

fn count_text(letters: usize) -> String {
    match letters {
        1 => "1 letter".into(),
        count => format!("{count} letters"),
    }
}

#[cfg(test)]
mod tests;
