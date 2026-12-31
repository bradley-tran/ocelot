//! Letters that are two rows high and twice as wide as others, for the titles of pages.
//!
//! The grid has them in both of their rows, so what happens to one of the rows does not need to care about the
//! other one. Only when they are written, it matters whether a letter is still whole. The terminal can draw it
//! large then. If something covers a part of it, or one of its rows is not on screen, it is shown in the usual
//! size in one of its cells.

use std::borrow::Cow;
use std::fmt::Write;
use std::ops::Range;

use super::{
    COVERED, Grid, Half, Id, Look, MARK, Marked, Marks, PAD, Pen, Piece, REST, Row, Style,
};
use crate::cell_font::char_width;
use crate::gallery::Seat;

/// More marks than this do not belong to any language, and the terminal only takes short texts.
const MOST_MARKS: usize = 16;

/// The parts of a row that have large letters, from left to right.
pub(super) type Parts<'a> = Vec<(Range<usize>, Part<'a>)>;

/// How to write the cells of large letters.
pub(super) enum Part<'a> {
    /// The upper halves of whole letters. The terminal draws the lower ones too.
    Letters {
        /// One of them, or several that all terminals know the width of.
        text: String,
        style: Style,
        /// Set if the user has found or selected them.
        color: Option<&'a str>,
    },
    /// The lower halves of whole letters. Writing anything there would remove the letters.
    Drawn,
}

impl Part<'_> {
    pub fn write(&self, pen: &mut Pen<'_>, cols: Range<usize>) {
        match self {
            Self::Letters { text, style, color } => {
                match color {
                    Some(color) => pen.take_color(color),
                    None => pen.take(*style),
                }
                pen.out.push_str("\x1b]66;s=2");
                if !text.is_ascii() {
                    // The terminal could have another opinion about this.
                    let _ = write!(pen.out, ":w={}", cols.len() / 2);
                }
                let _ = write!(pen.out, ";{text}\x1b\\");
            }
            Self::Drawn => {
                let _ = write!(pen.out, "\x1b[{}C", cols.len());
            }
        }
    }

    /// Adds what comes right after this, if both can be written at once.
    fn join(&mut self, next: &Self) -> bool {
        match (self, next) {
            (
                Self::Letters { text, style, color },
                Self::Letters {
                    text: more,
                    style: other,
                    color: its,
                },
            ) => {
                let is_like = style == other && color == its;
                let can_join = is_like && text.is_ascii() && more.is_ascii();
                if can_join {
                    text.push_str(more);
                }
                can_join
            }
            (Self::Drawn, Self::Drawn) => true,
            _ => false,
        }
    }
}

impl Grid {
    /// Whether a half of a large letter still has the other one above or below it.
    pub(super) fn has_other_half(&self, row: usize, col: usize, piece: Piece) -> bool {
        let (other, half) = match piece.half {
            Some(Half::Upper) => (Some(row + 1), Half::Lower),
            _ => (row.checked_sub(1), Half::Upper),
        };
        let wanted = Piece {
            half: Some(half),
            ..piece
        };
        let other = other.and_then(|other| self.rows.get(other));
        other.is_some_and(|other| {
            let is_there = |look: &Look| look.piece == Some(wanted);
            other.look(col).is_some_and(is_there) && other.letter(col) == self.rows[row].letter(col)
        })
    }

    /// A row as it is to be written, with the parts in it that have large letters. Nothing for a row below the
    /// end of the page.
    pub(super) fn with_large_letters<'a>(
        &self,
        index: usize,
        marks: &Marks<'a>,
        seat: &impl Fn(Id, usize) -> Option<Seat>,
    ) -> Option<(Cow<'_, Row>, Parts<'a>)> {
        let row = self.rows.get(index)?;
        let (mut shown, mut parts) = (Cow::Borrowed(row), Parts::new());
        let is_large = |look: &Look| Some((look.piece?, look.piece?.half?));
        let runs = row.runs(0..self.cols);
        let large = runs.filter_map(|(cols, look)| Some((cols, is_large(look)?)));
        let letters = large.flat_map(|(cols, piece)| cols.map(move |col| (col, piece)));
        for (col, (piece, half)) in letters {
            if matches!(row.letter(col), REST | PAD | MARK) {
                continue;
            }
            let (upper, marked) = match half {
                Half::Upper => (Some(index), [marks.own, marks.below]),
                Half::Lower => (index.checked_sub(1), [marks.above, marks.own]),
            };
            let sharp = row.look(col).and_then(|look| look.sharp);
            let has_picture = sharp.is_some_and(|sharp| seat(sharp.print, col).is_some());
            let whole = upper.and_then(|upper| self.whole_letter(upper, col, marked, has_picture));
            if let Some((cols, letter)) = whole {
                let part = match half {
                    Half::Upper => letter,
                    Half::Lower => Part::Drawn,
                };
                add(&mut parts, cols, part);
            } else if half == Half::Upper
                && row.letter(col) != ' '
                && self.has_other_half(index, col, piece)
                && marks
                    .below
                    .is_some_and(|below| below.color_of(col) != Some(COVERED))
            {
                // It is enough to have it once.
                let width = char_width(row.letter(col));
                let end = (col + 2 * width).min(self.cols);
                let shown = shown.to_mut();
                shown.clear(col..col + width);
                shown.change(col..end, self.blank, |look| {
                    if look.piece == Some(piece) {
                        (look.style.underline, look.style.strike) = (false, false);
                    }
                });
            }
        }
        Some((shown, parts))
    }

    /// The cells and the text of a large letter that starts in a cell, if all of it can be seen. `has_picture` says
    /// that the terminal draws what is behind it.
    fn whole_letter<'a>(
        &self,
        upper: usize,
        col: usize,
        marked: [Option<&Marked<'a>>; 2],
        has_picture: bool,
    ) -> Option<(Range<usize>, Part<'a>)> {
        let rows = [self.rows.get(upper)?, self.rows.get(upper + 1)?];
        let marked = [marked[0]?, marked[1]?];
        let (letter, first) = (rows[0].letter(col), rows[0].look(col)?);
        let is_plain = letter == ' ' && !first.style.underline && !first.style.strike;
        let width = char_width(letter);
        let cols = col..col + 2 * width;
        let own_marks = rows[0].marks(col);
        if is_plain || width == 0 || cols.end > self.cols || own_marks.len() > MOST_MARKS {
            return None;
        }
        let color = marked[0].color_of(col).filter(|color| *color != COVERED);
        let mut styles = Vec::with_capacity(2 * cols.len());
        for ((row, marked), half) in rows.into_iter().zip(marked).zip([Half::Upper, Half::Lower]) {
            let half = Some(half);
            let piece = Some(Piece {
                half,
                ..first.piece?
            });
            for at in cols.clone() {
                let wanted = match at - col {
                    0 => letter,
                    1 if width == 2 => REST,
                    _ => PAD,
                };
                let marks = if at == col { own_marks } else { &[] };
                let look = row.look(at)?;
                let is_right = look.piece == piece
                    && row.letter(at) == wanted
                    && row.marks(at) == marks
                    && marked.color_of(at) == color;
                if !is_right {
                    return None;
                }
                let under = look.sharp.and_then(|sharp| sharp.under);
                styles.push(Style {
                    bg: under.filter(|_| has_picture).unwrap_or(look.style.bg),
                    ..look.style
                });
            }
        }
        // The background can change a little from cell to cell, but the letter only has one.
        let mean = |color: fn(&Style) -> super::Rgb| {
            std::array::from_fn(|part| {
                let sum: usize = styles.iter().map(|it| usize::from(color(it)[part])).sum();
                (sum / styles.len()) as u8
            })
        };
        let style = Style {
            fg: mean(|style| style.fg),
            bg: mean(|style| style.bg),
            ..first.style
        };
        let marks = own_marks.iter().map(|(_, mark)| *mark);
        let text = std::iter::once(letter).chain(marks).collect();
        Some((cols, Part::Letters { text, style, color }))
    }
}

fn add<'a>(parts: &mut Parts<'a>, cols: Range<usize>, part: Part<'a>) {
    if let Some((before, last)) = parts.last_mut()
        && before.end == cols.start
        && last.join(&part)
    {
        before.end = cols.end;
    } else {
        parts.push((cols, part));
    }
}
