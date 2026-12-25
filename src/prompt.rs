//! A one-line text field.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::screen::width;

#[derive(Default)]
pub struct Prompt {
    text: String,
    /// Byte position in the text.
    cursor: usize,
}

impl Prompt {
    pub fn new(text: String) -> Self {
        Self {
            cursor: text.len(),
            text,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn insert(&mut self, text: &str) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        self.text.insert_str(self.cursor, &text);
        self.cursor += text.len();
    }

    pub fn key(&mut self, key: KeyEvent) {
        let (before, after) = self.text.split_at(self.cursor);
        let previous = before.chars().next_back().map_or(0, char::len_utf8);
        let next = after.chars().next().map_or(0, char::len_utf8);
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('a') => self.cursor = 0,
                KeyCode::Char('e') => self.cursor = self.text.len(),
                KeyCode::Char('u') => self.delete(self.cursor),
                KeyCode::Char('w') => {
                    // Deletes back to the last separator, so that one press removes a path segment.
                    let kept = before
                        .trim_end_matches(is_separator)
                        .rfind(is_separator)
                        .map_or(0, |index| index + 1);
                    self.delete(before.len() - kept);
                }
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Char(c) => self.insert(c.encode_utf8(&mut [0; 4])),
            KeyCode::Backspace => self.delete(previous),
            KeyCode::Delete => {
                self.text.drain(self.cursor..self.cursor + next);
            }
            KeyCode::Left => self.cursor -= previous,
            KeyCode::Right => self.cursor += next,
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            _ => {}
        }
    }

    /// Deletes this many bytes before the cursor.
    fn delete(&mut self, bytes: usize) {
        self.text.drain(self.cursor - bytes..self.cursor);
        self.cursor -= bytes;
    }

    /// The part of the text that fits in `cols` cells with the cursor in view, and the cursor's
    /// column in it.
    pub fn view(&self, cols: usize) -> (&str, usize) {
        let mut start = 0;
        for c in self.text[..self.cursor].chars() {
            if width(&self.text[start..self.cursor]) < cols {
                break;
            }
            start += c.len_utf8();
        }
        (&self.text[start..], width(&self.text[start..self.cursor]))
    }
}

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '.' | ' ' | '?' | '&' | '=' | '#')
}
