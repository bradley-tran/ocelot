//! Shows pages above the address that the user is typing, so that they can pick one instead.

use super::lists::{page_row, title_cols};
use super::*;
use crate::suggest::{Suggestion, suggest};
use crate::visited::now;

/// More would hide too much of the page, and take longer to read than to type on.
const MOST_SHOWN: usize = 8;
/// Dark gray on the same background as a menu.
const FAINT: &str = "\x1b[38;2;90;90;90m";

pub struct Suggestions {
    /// What these are for. There are none for what was in the prompt from the start.
    typed: String,
    found: Vec<Suggestion>,
    /// Position of the one that the user wants. Usually that is what they have typed.
    picked: Option<usize>,
}

impl Suggestions {
    fn none_for(typed: &str) -> Self {
        Self {
            typed: typed.to_owned(),
            found: Vec::new(),
            picked: None,
        }
    }

    /// Goes to the next or previous one. What the user has typed is after the last.
    fn step(&mut self, by: isize) {
        let places = self.found.len() as isize + 1;
        let typed = places - 1;
        let place = self.picked.map_or(typed, |picked| picked as isize);
        let next = (place + by).rem_euclid(places);
        self.picked = (next != typed).then_some(next as usize);
    }

    fn picked(&self) -> Option<&Suggestion> {
        self.found.get(self.picked?)
    }

    pub fn help(&self) -> &'static str {
        match self.picked {
            Some(_) => "Enter to open, Tab to edit, Delete to forget ",
            None if self.found.is_empty() => "An address, or words to search for ",
            None => "Enter to go there, Up or Down to pick a page ",
        }
    }
}

impl Viewer {
    pub(super) fn ask_address(&mut self, prompt: Prompt, in_tab: bool) {
        // If this does not work, the user can still type the whole address.
        let _ = self.bookmarks.refresh();
        let _ = self.visited.refresh();
        self.mode = Mode::Address {
            suggestions: Suggestions::none_for(prompt.text()),
            prompt,
            in_tab,
        };
    }

    pub(super) fn address_key(
        &mut self,
        key: KeyEvent,
        mut prompt: Prompt,
        in_tab: bool,
        mut suggestions: Suggestions,
    ) {
        let in_new_tab = in_tab || key.modifiers.contains(KeyModifiers::ALT);
        match (key.code, suggestions.picked()) {
            (KeyCode::Esc, _) => return,
            (KeyCode::Enter, Some(page)) => return self.open_in(page.url.clone(), in_new_tab),
            (KeyCode::Enter, None) => match self.wanted(prompt.text()) {
                Ok(url) => return self.open_in(url, in_new_tab),
                Err(message) => self.message = Some(message),
            },
            (KeyCode::Down, _) => suggestions.step(1),
            (KeyCode::Up, _) => suggestions.step(-1),
            (KeyCode::Tab, picked) => {
                if let Some(page) = picked.or(suggestions.found.first()) {
                    prompt = Prompt::new(address::editable(&page.url));
                    suggestions = Suggestions::none_for(prompt.text());
                }
            }
            (KeyCode::Delete, Some(page)) => {
                let url = page.url.clone();
                if page.is_bookmark {
                    let press = self.keys.press(Command::Bookmarks);
                    self.message =
                        Some(format!("Its bookmark is still there. {press} to remove it"));
                }
                let result = self.visited.forget(url.as_str());
                self.report(result);
                suggestions = self.suggestions(prompt.text(), suggestions.picked);
            }
            _ => prompt.key(key),
        }
        self.mode = Mode::Address {
            prompt,
            in_tab,
            suggestions,
        };
        self.suggest();
    }

    /// Finds other pages if the user has changed what they have typed.
    pub(super) fn suggest(&mut self) {
        if let Mode::Address {
            prompt,
            suggestions,
            ..
        } = &self.mode
            && prompt.text() != suggestions.typed
        {
            let found = self.suggestions(prompt.text(), None);
            if let Mode::Address { suggestions, .. } = &mut self.mode {
                *suggestions = found;
            }
        }
    }

    fn suggestions(&self, typed: &str, picked: Option<usize>) -> Suggestions {
        let found = suggest(typed, &self.bookmarks, &self.visited, now(), MOST_SHOWN);
        Suggestions {
            typed: typed.to_owned(),
            picked: picked
                .map(|picked| picked.min(found.len().saturating_sub(1)))
                .filter(|_| !found.is_empty()),
            found,
        }
    }

    /// The rows of the screen that have suggestions, and which one is the first.
    pub(super) fn suggestion_rows(&self) -> Option<(Range<usize>, usize)> {
        let Mode::Address { suggestions, .. } = &self.mode else {
            return None;
        };
        let count = suggestions.found.len().min(self.rows / 2);
        let first = first_shown(suggestions.picked.unwrap_or(0), count);
        (count > 0).then_some((self.rows - count..self.rows, first))
    }

    pub(super) fn write_suggestions(&self, out: &mut String) {
        let (Mode::Address { suggestions, .. }, Some((rows, first))) =
            (&self.mode, self.suggestion_rows())
        else {
            return;
        };
        let titles = suggestions.found.iter().map(|page| page.title.as_str());
        let titles = title_cols(titles, self.cols);
        let shown = suggestions.found.iter().enumerate().skip(first);
        for (row, (index, page)) in rows.zip(shown) {
            let style = if suggestions.picked == Some(index) {
                (self.palette.active.as_str(), "")
            } else {
                (self.palette.menu.as_str(), FAINT)
            };
            let mark = if page.is_bookmark { "★" } else { " " };
            let text = page_row(mark, &page.title, &page.url, titles, self.cols, style);
            let _ = write!(out, "\x1b[{};1H{text}", row + 1);
        }
    }

    /// Goes to the page that the user has clicked on. Tells whether there was one.
    pub(super) fn click_suggestion(&mut self, row: usize, in_new_tab: bool) -> bool {
        let rows = self.suggestion_rows();
        let Some((rows, first)) = rows.filter(|(rows, _)| rows.contains(&row)) else {
            return false;
        };
        let Mode::Address {
            suggestions,
            in_tab,
            ..
        } = &self.mode
        else {
            return false;
        };
        let (page, in_tab) = (&suggestions.found[first + row - rows.start], *in_tab);
        let url = page.url.clone();
        if in_new_tab && !self.tab.history.is_empty() {
            // The user can go on with the others.
            self.open_tab(Request::get(url), false, None);
        } else {
            self.mode = Mode::Normal;
            self.open_in(url, in_tab);
        }
        true
    }

    /// Asks before it forgets which pages the user has been to.
    pub(super) fn ask_to_forget(&mut self) {
        self.note_visits();
        let result = self.visited.refresh();
        self.report(result);
        let result = self.saved_files.refresh();
        self.report(result);
        if self.visited.all().is_empty() && self.saved_files.all().is_empty() {
            self.message
                .get_or_insert_with(|| "There are no visited pages to forget".into());
        } else {
            self.mode = Mode::Confirm(Confirm::Forget);
        }
    }

    /// What there is to forget. The files themselves are not a part of it.
    pub(super) fn forgettable(&self) -> String {
        let has_files = !self.saved_files.all().is_empty();
        match (self.visited.all().len(), has_files) {
            (0, _) => "the list of files that you have saved".into(),
            (1, false) => "the page that you have been to".into(),
            (count, false) => format!("all {count} pages that you have been to"),
            (1, true) => "the page and the list of saved files".into(),
            (count, true) => format!("all {count} pages and the list of saved files"),
        }
    }

    pub(super) fn forget_visits(&mut self) {
        let has_files = !self.saved_files.all().is_empty();
        let result = self.visited.forget_all();
        let result = result.and_then(|()| match has_files {
            true => self.saved_files.forget_all(),
            false => Ok(()),
        });
        self.message = Some(match result {
            Ok(()) if has_files => {
                "Forgot them. Your bookmarks, tabs and files are still there".into()
            }
            Ok(()) => "Forgot them. Your bookmarks and tabs are still there".into(),
            Err(message) => message,
        });
    }
}

#[cfg(test)]
mod tests;
