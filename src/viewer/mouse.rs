//! Clicks and the wheel. They do what keys and labels do, at the place that the user points to.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

use super::*;
use crate::keys::key_at;

/// How far a step of the wheel scrolls. Terminals do the same for programs that do not use the mouse.
const WHEEL: usize = 3;
/// A hand moves a little during a click. If this is the same link, it still counts.
pub const SHAKING: usize = 2;

/// Where the user has pressed a button that they have not let go of.
pub struct Press {
    button: MouseButton,
    pub place: Place,
    /// What was there.
    action: Option<(FrameId, Action)>,
}

impl Press {
    /// Whether there is a link or the like, which the user may only want to click.
    pub fn is_on_action(&self) -> bool {
        self.action.is_some()
    }
}

/// A cell of the screen.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    pub row: usize,
    pub col: usize,
}

/// Whether the user has only moved the mouse, without pressing anything.
pub fn is_move(event: &Event) -> bool {
    matches!(event, Event::Mouse(event) if event.kind == MouseEventKind::Moved)
}

impl Viewer {
    pub(super) fn mouse(&mut self, event: MouseEvent) -> Flow {
        let place = Place {
            row: event.row.into(),
            col: event.column.into(),
        };
        if event.kind == MouseEventKind::Moved {
            // The user can also let go of the button outside of the terminal.
            self.end_drag();
            self.hover(place);
            return Flow::Continue;
        }
        self.last_key = Instant::now();
        self.ignore_pointer();
        match event.kind {
            MouseEventKind::ScrollUp => self.wheel(KeyCode::Up, place),
            MouseEventKind::ScrollDown => self.wheel(KeyCode::Down, place),
            MouseEventKind::ScrollLeft => self.wheel_sideways(place, false),
            MouseEventKind::ScrollRight => self.wheel_sideways(place, true),
            MouseEventKind::Down(button) => {
                let action = self.action_at(place);
                self.press = Some(Press {
                    button,
                    place,
                    action,
                });
            }
            MouseEventKind::Drag(MouseButton::Left) => self.drag(place),
            MouseEventKind::Up(button) => {
                if button == MouseButton::Left && self.end_drag() {
                    return Flow::Continue;
                }
                let press = self.press.take();
                let Some(press) = press.filter(|press| press.button == button) else {
                    return Flow::Continue;
                };
                // Scripts and pictures can move the page in the meantime.
                let is_same = press.action == self.action_at(place);
                let is_near = press.action.is_some()
                    && press.place.row == place.row
                    && press.place.col.abs_diff(place.col) <= SHAKING;
                if is_same && (press.place == place || is_near) {
                    let in_tab = event.modifiers.contains(KeyModifiers::CONTROL);
                    match button {
                        MouseButton::Left => return self.click(place, in_tab),
                        MouseButton::Middle => return self.click(place, true),
                        MouseButton::Right => {}
                    }
                }
            }
            _ => {}
        }
        Flow::Continue
    }

    /// The link or control at a place, if the page can be seen there.
    fn action_at(&self, place: Place) -> Option<(FrameId, Action)> {
        let spot = self.spot_at(place)?;
        let page = self.page()?;
        let page = page.borrow();
        let (frame, action) = page.painting.action(spot.id)?;
        Some((frame, action.clone()))
    }

    pub(super) fn spot_at(&self, Place { row, col }: Place) -> Option<Spot> {
        if row >= self.rows || matches!(self.mode, Mode::List(_) | Mode::Files(..)) {
            return None;
        }
        if self
            .note_sheet()
            .is_some_and(|sheet| sheet.rows.contains(&row))
        {
            return None;
        }
        let row = self.tab.history.get(self.tab.current)?.scroll + row;
        let id = self.page()?.borrow().painting.grid.action_at(row, col)?;
        Some(Spot { id, col, row })
    }

    fn wheel(&mut self, direction: KeyCode, place: Place) {
        match self.mode {
            Mode::Choose(_) | Mode::Files(..) | Mode::List(_) => {
                for _ in 0..WHEEL {
                    self.key(direction.into());
                }
                return;
            }
            Mode::Note(_) => {
                let down = if direction == KeyCode::Up { -1 } else { 1 };
                let is_on_it = self
                    .note_sheet()
                    .is_some_and(|sheet| sheet.rows.contains(&place.row));
                if is_on_it {
                    self.scroll_note(down * WHEEL as isize);
                    return;
                }
                self.mode = Mode::Normal;
            }
            // What the user has been asked stays where they can read it.
            Mode::Question { .. } | Mode::Confirm(_) => {}
            // The labels would no longer be where they belong.
            Mode::Hints(_) => self.mode = Mode::Normal,
            _ => self.message = None,
        }
        let rows = match direction {
            KeyCode::Up => -(WHEEL as isize),
            _ => WHEEL as isize,
        };
        self.scroll_at(place, rows);
        self.hover_again(place);
    }

    fn click(&mut self, place: Place, in_tab: bool) -> Flow {
        if place.row == self.status_row() {
            return self.click_status(place.col);
        }
        if matches!(self.mode, Mode::Question { .. } | Mode::Confirm(_)) {
            return Flow::Continue;
        }
        // The text of a note stays there until the user clicks somewhere else.
        if self
            .note_sheet()
            .is_some_and(|sheet| sheet.rows.contains(&place.row))
        {
            return Flow::Continue;
        }
        self.message = None;
        self.questions = 0;
        if !in_tab && self.click_show(place) {
            return Flow::Continue;
        }
        self.end_selection();
        if self.click_suggestion(place.row, in_tab) {
            return Flow::Continue;
        }
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            // A menu closes when the user clicks somewhere else, and does nothing more.
            Mode::Choose(menu) => self.click_menu(menu, place),
            Mode::Files(frame, picker) => self.click_file(frame, picker, place),
            Mode::List(listing) if place.row < self.rows => {
                self.click_list(listing, place, in_tab);
            }
            Mode::Hints(hints) if place.row < self.rows => {
                let scroll = self.tab.history[self.tab.current].scroll;
                let mut shown = hints.shown();
                match shown.find(|(_, label)| label.covers(scroll + place.row, place.col)) {
                    Some((_, label)) if !in_tab => self.pick_label(hints.kind, label.spot),
                    _ => self.click_page(place, in_tab),
                }
            }
            mode => {
                self.mode = mode;
                if place.row >= self.rows {
                    self.click_bar(place.col, in_tab);
                } else if in_tab || !self.point(place) {
                    self.leave_mode();
                    self.click_page(place, in_tab);
                }
            }
        }
        Flow::Continue
    }

    fn click_page(&mut self, place: Place, in_tab: bool) {
        if !in_tab {
            self.choose_at(place);
        }
        let Some(spot) = self.spot_at(place) else {
            return;
        };
        if in_tab {
            return self.pick_in_tab(spot);
        }
        let scroll = |viewer: &Self| viewer.tab.history[viewer.tab.current].scroll;
        let before = scroll(self);
        self.pick(spot);
        // The page moves if only a part of the field was on screen.
        if let Some(row) = (before + place.row).checked_sub(scroll(self)) {
            self.point(Place { row, ..place });
        }
    }

    /// Puts the cursor where the user points to, if they are typing in a field there.
    fn point(&mut self, place: Place) -> bool {
        let Some((area, rows)) = self.active_area() else {
            return false;
        };
        let row = self.tab.history[self.tab.current].scroll + place.row;
        if !rows.contains(&row) || !area.cols.contains(&place.col) {
            return false;
        }
        let Mode::Edit { field, .. } = self.mode else {
            return false;
        };
        let is_masked = self.is_masked(field);
        if let Mode::Edit { prompt, .. } = &mut self.mode {
            let size = (area.cols.len(), rows.len());
            let place = (row - rows.start, place.col - area.cols.start);
            prompt.point(size, place, is_masked);
        }
        true
    }

    /// Ends what the user has been typing, because they do something else now.
    pub(super) fn leave_mode(&mut self) {
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Edit { field, prompt } => self.keep_text(field, &prompt),
            Mode::Find { .. } => self.keep_found(),
            _ => {}
        }
    }

    fn click_menu(&mut self, mut menu: Menu, place: Place) {
        let Some(area) = self.menu_area(&menu) else {
            return;
        };
        if !area.rows.contains(&place.row) || !area.cols.contains(&place.col) {
            return;
        }
        let before = menu.picked;
        menu.picked = area.first + place.row - area.rows.start;
        self.menu_key(KeyCode::Enter.into(), menu);
        if let Mode::Choose(menu) = &mut self.mode {
            // The list would move away from under the mouse.
            menu.picked = before;
        }
    }

    fn click_file(&mut self, frame: FrameId, mut picker: Picker, place: Place) {
        let index = first_shown(picker.picked, self.rows) + place.row;
        if place.row >= self.rows || index >= picker.shown().len() {
            self.mode = Mode::Files(frame, picker);
            return;
        }
        let before = (picker.picked, picker.prompt.text().to_owned());
        picker.picked = index;
        let step = picker.take();
        if picker.prompt.text() == before.1 {
            picker.picked = before.0;
        }
        self.file_step(frame, picker, step);
    }

    fn click_bar(&mut self, col: usize, closes: bool) {
        self.leave_mode();
        match self.bar_layout().at(col) {
            Some((place, true)) if closes => self.close_tab_at(place),
            Some((place, _)) if !closes => self.switch_tab(place),
            _ => {}
        }
    }

    /// The names of keys in the status bar do what the keys do. The rest of it is the address.
    fn click_status(&mut self, col: usize) -> Flow {
        if let Some(line) = self.prompt_line() {
            let (start, space, is_masked) = (width(&line.label), line.space, line.is_masked);
            if let Some(col) = col.checked_sub(start).filter(|col| *col < space)
                && let Some(prompt) = self.prompt()
            {
                prompt.point((space, 1), (0, col), is_masked);
            }
            return Flow::Continue;
        }
        let status = self.status();
        if let Some(bar) = status.bar.filter(|bar| bar.contains(&col)) {
            // The first cell leads to the start, and the last one almost to the end.
            self.go_to_part((col - bar.start) as f64 / bar.len() as f64);
            return Flow::Continue;
        }
        if let Some(col) = col.checked_sub(status.keys.0)
            && let Some(key) = key_at(&status.keys.1, "  ", col)
        {
            self.leave_mode();
            return self.key(key.into());
        }
        if let Some((start, help)) = help_in(&status.left)
            && let Some(col) = col.checked_sub(start)
            && let Some(key) = key_at(help, ", ", col)
        {
            return self.key(key.into());
        }
        if self.message.take().is_none() && matches!(self.mode, Mode::Normal) {
            return self.command(Command::EditAddress);
        }
        Flow::Continue
    }
}

/// The part of the status bar that names keys, such as `y: yes, n: no`, and where it starts.
fn help_in(text: &str) -> Option<(usize, &str)> {
    const START: &str = "  (";
    let start = text.rfind(START)? + START.len();
    let help = &text[start..];
    let end = help.find(')').unwrap_or(help.len());
    Some((width(&text[..start]), &help[..end]))
}

#[cfg(test)]
mod tests;
