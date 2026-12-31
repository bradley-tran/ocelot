//! Finds text on a page in the way that it is shown.
//!
//! Capital letters and marks make no difference, except that marks which the user types have to be
//! there. So `e` finds `é`, but `é` does not find `e`.

use std::collections::HashMap;
use std::ops::Range;

use icu_normalizer::DecomposingNormalizerBorrowed;

use crate::cell_font::char_width;
use crate::grid::{Grid, Id, LineStart};

/// Where some text is on the page.
#[derive(PartialEq, Debug)]
pub struct Found {
    /// A row and some of its cells, for each line that the text is on.
    pub parts: Vec<(usize, Range<usize>)>,
}

impl Found {
    /// The row where it starts.
    pub fn row(&self) -> usize {
        self.parts[0].0
    }
}

/// A character of the page. Marks are on their own, after the letter that they belong to. There can be
/// millions, so these are small.
struct Letter {
    c: char,
    row: u32,
    col: u32,
    width: u8,
    /// How many rows it is in. The others are above that one.
    height: u8,
}

/// All letters of a page, for finding something in it more than once.
pub struct PageText {
    /// The text of each paragraph and the like, with one space between words.
    pieces: Vec<Vec<Letter>>,
}

impl PageText {
    pub fn new(grid: &Grid) -> Self {
        let mut pieces: Vec<Vec<Letter>> = Vec::new();
        let mut places: HashMap<Id, usize> = HashMap::new();
        // Most letters belong to the same piece as the one before them.
        let mut last = None;
        for shown in grid.text_cells() {
            let piece = shown.piece;
            let index = match last {
                Some((id, index)) if id == piece.id => index,
                _ => *places.entry(piece.id).or_insert_with(|| {
                    pieces.push(Vec::new());
                    pieces.len() - 1
                }),
            };
            last = Some((piece.id, index));
            let letters = &mut pieces[index];
            let letter = |c| Letter {
                c,
                row: shown.row as u32,
                col: shown.col as u32,
                width: shown.width() as u8,
                height: shown.height as u8,
            };
            let is_new_line = letters
                .last()
                .is_some_and(|last| last.row != shown.row as u32);
            // A line or a color can be where a space was.
            let is_after_gap = letters.last().is_some_and(|last| {
                last.row == shown.row as u32 && last.col + u32::from(last.width) < shown.col as u32
            });
            let is_space = shown.is_space();
            if is_space || is_after_gap || (is_new_line && piece.line != LineStart::InWord) {
                if letters.last().is_some_and(|last| last.c != ' ') {
                    letters.push(letter(' '));
                }
                if is_space {
                    continue;
                }
            }
            match shown.only_ascii() {
                Some(c) => letters.push(letter(c.to_ascii_lowercase())),
                None => letters.extend(simplify_letters(shown.text()).map(letter)),
            }
        }
        Self { pieces }
    }

    /// Finds all places that have a text, from the top of the page to the bottom.
    pub fn find(&self, text: &str) -> Vec<Found> {
        let words: Vec<_> = text.split_whitespace().collect();
        let wanted: Vec<char> = simplify(&words.join(" ")).collect();
        if wanted.is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for letters in &self.pieces {
            let mut start = 0;
            while start < letters.len() {
                let text = letters[start..].iter().map(|letter| letter.c);
                if let Some(length) = match_length(text, &wanted) {
                    found.push(place(&letters[start..start + length]));
                    start += length;
                } else {
                    start += 1;
                }
            }
        }
        found.sort_by_key(|found: &Found| (found.row(), found.parts[0].1.start));
        found
    }
}

/// Whether a text has all of these words, or words that they are a part of.
pub fn has_words(text: &str, words: &str) -> bool {
    let mut words = words.split_whitespace();
    words.all(|word| place_in(text, word).is_some())
}

/// Where a part of a text starts, and how much of the text comes after it.
pub fn place_in(text: &str, part: &str) -> Option<(usize, usize)> {
    let text: Vec<char> = simplify(text).collect();
    let part: Vec<char> = simplify(part).collect();
    if part.is_empty() {
        return Some((0, text.len()));
    }
    (0..text.len()).find_map(|start| {
        let length = match_length(text[start..].iter().copied(), &part)?;
        Some((start, text.len() - start - length))
    })
}

/// A text for finding something in it many times.
#[derive(Clone, Debug)]
pub struct Letters(Vec<char>);

impl Letters {
    pub fn new(text: &str) -> Self {
        Self(simplify(text).collect())
    }

    pub fn starts_with(&self, part: &Self) -> bool {
        match_length(self.0.iter().copied(), &part.0).is_some()
    }

    /// Whether this has a part. If so, tells whether one of its words starts with that.
    pub fn place_of(&self, part: &Self) -> Option<bool> {
        let mut found = None;
        for start in 0..self.0.len() {
            if match_length(self.0[start..].iter().copied(), &part.0).is_some() {
                let before = start.checked_sub(1).map(|index| self.0[index]);
                if before.is_none_or(|c| !c.is_alphanumeric() && char_width(c) > 0) {
                    return Some(true);
                }
                found = Some(false);
            }
        }
        found
    }
}

/// How many letters at the start of a text are what the user wants, if they are.
fn match_length(text: impl Iterator<Item = char>, wanted: &[char]) -> Option<usize> {
    let mut rest = wanted.iter().peekable();
    for (index, c) in text.enumerate() {
        if rest.next_if_eq(&&c).is_none() && (index == 0 || char_width(c) > 0) {
            return None;
        }
        if rest.peek().is_none() {
            return Some(index + 1);
        }
    }
    None
}

fn place(letters: &[Letter]) -> Found {
    let mut parts: Vec<(usize, Range<usize>)> = Vec::new();
    for letter in letters.iter().filter(|letter| letter.c != ' ') {
        let (row, start) = (letter.row as usize, letter.col as usize);
        let end = start + usize::from(letter.width);
        for row in row + 1 - usize::from(letter.height)..=row {
            // The other rows of this line are right before this one.
            let known = parts.iter_mut().rev().take(2);
            match known.into_iter().find(|(other, _)| *other == row) {
                Some((_, cols)) => {
                    cols.start = cols.start.min(start);
                    cols.end = cols.end.max(end);
                }
                None => parts.push((row, start..end)),
            }
        }
    }
    parts.sort_by_key(|(row, _)| *row);
    Found { parts }
}

/// Takes letters apart into a small letter and its marks. Characters that keyboards do not have
/// become the ones that people type instead.
pub fn simplify(text: &str) -> impl Iterator<Item = char> {
    simplify_letters(text.chars())
}

fn simplify_letters(text: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    /// Strokes are not marks in Unicode, but people leave them out in the same way.
    const STROKE: Option<char> = Some('\u{335}');
    let small = text.flat_map(char::to_lowercase);
    DecomposingNormalizerBorrowed::new_nfd()
        .normalize_iter(small)
        .flat_map(|c| {
            let (c, mark) = match c {
                'đ' => ('d', STROKE),
                'ł' => ('l', STROKE),
                'ø' => ('o', STROKE),
                '‘' | '’' | '‚' | '‛' | 'ʼ' | '′' => ('\'', None),
                '“' | '”' | '„' | '‟' | '″' => ('"', None),
                '‐' | '‑' | '‒' | '–' | '—' | '−' => ('-', None),
                c => (c, None),
            };
            [Some(c), mark].into_iter().flatten()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::render;

    fn find(grid: &Grid, text: &str) -> Vec<Found> {
        PageText::new(grid).find(text)
    }

    /// What is found on a page of 20 cells, with `|` between the lines that it is on.
    fn found(html: &str, text: &str) -> Vec<String> {
        let grid = render(html, 20);
        let found = find(&grid, text);
        let shown = |found: &Found| {
            let parts = found.parts.iter();
            let parts = parts.map(|(row, cols)| grid.text_in(*row, cols.clone()));
            parts.collect::<Vec<_>>().join("|")
        };
        found.iter().map(shown).collect()
    }

    #[test]
    fn small_letters_and_plain_letters_find_all_others() {
        let html = "Tiếng Việt <b>TIẾNG</b> tieng Đông";
        assert_eq!(found(html, "tieng"), ["Tiếng", "TIẾNG", "tieng"]);
        assert_eq!(found(html, "TIENG v"), ["Tiếng V"]);
        // Marks count when the user types them, also if not all of them.
        assert_eq!(found(html, "tiếng"), ["Tiếng", "TIẾNG"]);
        assert_eq!(found(html, "tiêng"), ["Tiếng", "TIẾNG"]);
        assert_eq!(found(html, "dong"), ["Đông"]);
        assert_eq!(found(html, "đong"), ["Đông"]);
        assert_eq!(found("Dong", "đong"), Vec::<String>::new());
        // The page can have its marks on their own.
        assert_eq!(found("Cafe\u{301} noir", "café n"), ["Cafe\u{301} n"]);
        assert_eq!(
            found("It’s “so” – so", "it's \"so\" - s"),
            ["It’s “so” – s"]
        );
    }

    #[test]
    fn text_is_found_across_lines_but_not_across_columns() {
        let html = "<p>One two three four five six";
        assert_eq!(found(html, "four  five"), ["four|five"]);
        assert_eq!(found(html, "fourfive"), Vec::<String>::new());
        let html = "<p style='width:80px; overflow-wrap:anywhere'>Donaudampfschiff ahoi";
        assert_eq!(found(html, "dampfschiff a"), ["dampf|schiff|a"]);
        let html = "<p style='width:80px'>A <b>well-known</b><br>name";
        assert_eq!(found(html, "well-known name"), ["well-|known|name"]);
        let html =
            "<table cellspacing=0 cellpadding=0><tr><td>One<br>two<td>&nbsp;big<br>small</table>";
        assert_eq!(found(html, "one two"), ["One|two"]);
        assert_eq!(found(html, "one big"), Vec::<String>::new());
        // Characters that are two cells wide have no spaces between them.
        let html = "<p style='width:48px'>日本語の文章";
        assert_eq!(found(html, "語の文"), ["語|の文"]);
    }

    #[test]
    fn only_text_that_can_be_seen_is_found() {
        assert_eq!(
            found("a<i hidden>a</i><i style='display:none'>a</i>", "a"),
            ["a"]
        );
        let cover = "position:absolute; left:0; top:0; width:80px; height:20px; background:red";
        let html = format!("Hidden text<div style='{cover}'>Shown</div>");
        assert_eq!(found(&html, "hidden"), Vec::<String>::new());
        assert_eq!(found(&html, "shown"), ["Shown"]);
        assert_eq!(found("aaaa", "aa"), ["aa", "aa"]);
        assert_eq!(found("text", " "), Vec::<String>::new());
    }

    #[test]
    fn places_are_in_reading_order() {
        let html = "<style>*{margin:0}</style><div style='float:right'>x1<br>x3</div><p>x0<p>x2";
        assert_eq!(found(html, "x"), ["x", "x", "x", "x"]);
        let rows: Vec<_> = find(&render(html, 20), "x")
            .iter()
            .map(Found::row)
            .collect();
        assert_eq!(rows, [0, 0, 1, 1]);
    }
}
