//! A text field that the user is typing in.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::cell_font::char_width;
use crate::screen::{first_shown, width};

#[derive(Default)]
pub struct Prompt {
    text: String,
    /// Byte position in the text.
    cursor: usize,
    /// Whether the text can have several lines.
    multiline: bool,
}

/// The part of a prompt that fits on screen.
#[derive(PartialEq, Debug)]
pub struct View {
    pub lines: Vec<String>,
    /// Where the cursor is, as a line and column of the view.
    pub cursor: (usize, usize),
}

impl Prompt {
    pub fn new(text: String) -> Self {
        Self {
            cursor: text.len(),
            text,
            multiline: false,
        }
    }

    pub fn multiline(text: String) -> Self {
        Self {
            multiline: true,
            ..Self::new(text)
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the text. The cursor stays at the end if it was there.
    pub fn set_text(&mut self, text: String) {
        self.cursor = if self.cursor == self.text.len() {
            text.len()
        } else {
            text.floor_char_boundary(self.cursor)
        };
        self.text = text;
    }

    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let is_allowed = |c: &char| !c.is_control() || (*c == '\n' && self.multiline);
        let text: String = text.chars().filter(is_allowed).collect();
        self.text.insert_str(self.cursor, &text);
        self.cursor += text.len();
    }

    pub fn key(&mut self, key: KeyEvent) {
        let (before, after) = self.text.split_at(self.cursor);
        let previous = before.chars().next_back().map_or(0, char::len_utf8);
        let next = after.chars().next().map_or(0, char::len_utf8);
        let line_start = before.rfind('\n').map_or(0, |index| index + 1);
        let line_end = self.cursor + after.find('\n').unwrap_or(after.len());
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('a') => self.cursor = line_start,
                KeyCode::Char('e') => self.cursor = line_end,
                KeyCode::Char('u') => self.delete(self.cursor - line_start),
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
            KeyCode::Enter => self.insert("\n"),
            KeyCode::Backspace => self.delete(previous),
            KeyCode::Delete => {
                self.text.drain(self.cursor..self.cursor + next);
            }
            KeyCode::Left => self.cursor -= previous,
            KeyCode::Right => self.cursor += next,
            KeyCode::Home => self.cursor = line_start,
            KeyCode::End => self.cursor = line_end,
            _ => {}
        }
    }

    /// Deletes this many bytes before the cursor.
    fn delete(&mut self, bytes: usize) {
        self.text.drain(self.cursor - bytes..self.cursor);
        self.cursor -= bytes;
    }

    /// Moves the cursor up or down by a line, in a field that is this many cells wide.
    pub fn move_line(&mut self, by: isize, cols: usize) {
        let lines = wrap(&self.text, cols);
        let current = self.line_of_cursor(&lines);
        let target = current.checked_add_signed(by).and_then(|i| lines.get(i));
        let Some(target) = target else { return };
        let col = width(&self.text[lines[current].start..self.cursor]);
        self.cursor = self.place_in(target, col);
    }

    /// The place in the text that belongs to a column of a line.
    fn place_in(&self, target: &Range<usize>, col: usize) -> usize {
        // Stay before the space that a long line was broken at, as the next line starts after it.
        let is_broken = self.text[target.end..].starts_with(|c| c != '\n');
        let line = &self.text[target.clone()];
        let end = match line.char_indices().next_back() {
            Some((last, _)) if is_broken => last,
            _ => line.len(),
        };
        let mut used = 0;
        let offset = line[..end].char_indices().find_map(|(index, c)| {
            used += char_width(c);
            (used > col).then_some(index)
        });
        target.start + offset.unwrap_or(end)
    }

    /// Puts the cursor in a cell, given as a line and column of a view of this size.
    pub fn point(&mut self, size: (usize, usize), place: (usize, usize), is_masked: bool) {
        if is_masked {
            let mut masked = self.masked();
            masked.point(size, place, false);
            let count = masked.text[..masked.cursor].chars().count();
            let mut chars = self.text.char_indices();
            self.cursor = chars.nth(count).map_or(self.text.len(), |(index, _)| index);
            return;
        }
        let (cols, rows) = (size.0.max(1), size.1.max(1));
        let line = if self.multiline {
            let lines = wrap(&self.text, cols);
            let first = first_shown(self.line_of_cursor(&lines), rows);
            lines[(first + place.0).min(lines.len() - 1)].clone()
        } else {
            self.start_of_view(cols)..self.text.len()
        };
        self.cursor = self.place_in(&line, place.1);
    }

    /// Where the part of a single line starts that has the cursor in view.
    fn start_of_view(&self, cols: usize) -> usize {
        let mut start = 0;
        for c in self.text[..self.cursor].chars() {
            if width(&self.text[start..self.cursor]) < cols {
                break;
            }
            start += c.len_utf8();
        }
        start
    }

    fn line_of_cursor(&self, lines: &[Range<usize>]) -> usize {
        let line = lines.iter().rposition(|line| line.start <= self.cursor);
        line.unwrap_or(0)
    }

    /// The part of the text that fits in an area with the cursor in view.
    pub fn view(&self, cols: usize, rows: usize) -> View {
        let (cols, rows) = (cols.max(1), rows.max(1));
        if !self.multiline {
            let start = self.start_of_view(cols);
            return View {
                lines: vec![self.text[start..].to_owned()],
                cursor: (0, width(&self.text[start..self.cursor])),
            };
        }
        let lines = wrap(&self.text, cols);
        let current = self.line_of_cursor(&lines);
        let first = first_shown(current, rows);
        let col = width(&self.text[lines[current].start..self.cursor]);
        View {
            lines: lines
                .into_iter()
                .skip(first)
                .take(rows)
                .map(|line| self.text[line].to_owned())
                .collect(),
            cursor: (current - first, col.min(cols - 1)),
        }
    }

    /// The same prompt with every character hidden, for passwords.
    pub fn masked(&self) -> Self {
        Self {
            text: mask(&self.text),
            cursor: mask(&self.text[..self.cursor]).len(),
            multiline: self.multiline,
        }
    }
}

pub fn mask(text: &str) -> String {
    "•".repeat(text.chars().count())
}

/// Breaks text into lines of at most `cols` cells, after a space where there is one. Gives the
/// bytes in each line, without the line break at its end.
pub fn wrap(text: &str, cols: usize) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let (mut start, mut used, mut after_space) = (0, 0, None);
    for (index, c) in text.char_indices() {
        if c == '\n' {
            lines.push(start..index);
            (start, used, after_space) = (index + 1, 0, None);
            continue;
        }
        if used + char_width(c) > cols && used > 0 {
            let end = after_space.unwrap_or(index);
            lines.push(start..end);
            (start, used, after_space) = (end, width(&text[end..index]), None);
        }
        used += char_width(c);
        if c == ' ' {
            after_space = Some(index + 1);
        }
    }
    lines.push(start..text.len());
    lines
}

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '.' | ' ' | '?' | '&' | '=' | '#' | '\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, cols: usize) -> Vec<&str> {
        wrap(text, cols)
            .into_iter()
            .map(|line| &text[line])
            .collect()
    }

    #[test]
    fn long_lines_break_after_spaces() {
        assert_eq!(lines("one two\nthree", 5), ["one ", "two", "three"]);
        assert_eq!(lines("abcdefg", 3), ["abc", "def", "g"]);
        assert_eq!(lines("日本語", 3), ["日", "本", "語"]);
        assert_eq!(lines("", 3), [""]);
        assert_eq!(lines("a\n", 3), ["a", ""]);
        assert_eq!(lines("日本", 1), ["日", "本"]);
    }

    #[test]
    fn the_cursor_moves_between_lines() {
        let mut prompt = Prompt::multiline("one two\nthree".into());
        let at = |prompt: &Prompt| prompt.view(5, 9).cursor;
        assert_eq!(at(&prompt), (2, 4));
        prompt.move_line(-1, 5);
        assert_eq!(at(&prompt), (1, 3));
        prompt.move_line(-1, 5);
        assert_eq!(at(&prompt), (0, 3), "it stays on the line that was broken");
        prompt.move_line(-1, 5);
        assert_eq!(at(&prompt), (0, 3));
        prompt.key(KeyCode::End.into());
        assert_eq!(at(&prompt), (1, 3));
        prompt.insert("\r\nx");
        assert_eq!(prompt.text(), "one two\nx\nthree");
    }

    #[test]
    fn the_cursor_goes_where_the_user_points() {
        let point = |prompt: &mut Prompt, size, place, is_masked| {
            prompt.point(size, place, is_masked);
            prompt.text()[..prompt.cursor].to_owned()
        };
        let mut prompt = Prompt::new("margay cat".into());
        assert_eq!(point(&mut prompt, (20, 1), (0, 3), false), "mar");
        assert_eq!(point(&mut prompt, (20, 1), (0, 15), false), "margay cat");
        // Only the end of it is in view now.
        assert_eq!(point(&mut prompt, (5, 1), (0, 0), false), "margay");
        let mut secret = Prompt::new("日本đó".into());
        assert_eq!(point(&mut secret, (20, 1), (0, 3), true), "日本đ");
        assert_eq!(point(&mut secret, (20, 1), (0, 9), true), "日本đó");
        let mut lines = Prompt::multiline("one two\nthree\n日本".into());
        assert_eq!(point(&mut lines, (5, 2), (0, 2), false), "one two\nth");
        assert_eq!(
            point(&mut lines, (5, 9), (3, 3), false),
            "one two\nthree\n日"
        );
        assert_eq!(point(&mut lines, (5, 9), (8, 0), false), "one two\nthree\n");
    }

    #[test]
    fn the_cursor_stays_in_view() {
        let view = |prompt: &Prompt, cols, rows| {
            let View { lines, cursor } = prompt.view(cols, rows);
            (lines.join("|"), cursor)
        };
        let prompt = Prompt::new("abcdef".into());
        assert_eq!(view(&prompt, 4, 1), ("def".into(), (0, 3)));
        assert_eq!(view(&prompt.masked(), 4, 1), ("•••".into(), (0, 3)));
        let prompt = Prompt::multiline("a\nb\nc".into());
        assert_eq!(view(&prompt, 4, 2), ("b|c".into(), (1, 1)));
    }
}
