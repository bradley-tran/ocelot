//! Draws elements that are see-through as a whole.
//!
//! What is in such an element hides each other as usual. So all of it is drawn first, and then it is mixed with
//! what was there before.

use std::ops::Range;

use rustc_hash::FxHashMap;

use super::{Grid, Look, MARK, REST, Rgb, Row, Run, blend};
use crate::cell_font::char_width;
use crate::colors::{Behind, stay_apart};
use crate::picture::{blocks_of, two_colors};

/// From here on, a color leaves nothing of a picture behind it that one could recognize.
const MOST_OF_PICTURES: f32 = 0.8;
/// Something that is less opaque than this does not hide the texts behind it.
const LEAST_THAT_HIDES: f32 = 0.5;

/// The rows that something in a group has changed, as they were before that.
pub(super) type Before = FxHashMap<usize, Row>;

impl Grid {
    /// Makes everything that is drawn until [`Self::end_group`] belong together.
    pub fn start_group(&mut self) {
        self.groups.push(Before::default());
    }

    /// Mixes what has been drawn since the start of the group with what was there before. `opacity` is how much
    /// can be seen of the group.
    pub fn end_group(&mut self, opacity: f32) {
        for (index, before) in self.groups.pop().unwrap_or_default() {
            self.rows[index].let_through(&before, opacity, self.blank);
            if let Some(outer) = self.groups.last_mut() {
                outer.entry(index).or_insert(before);
            }
        }
    }

    /// The colors of the blocks that a cell without text consists of.
    pub fn blocks(&self, col: i64, row: i64) -> Option<[[f32; 3]; 6]> {
        let (col, row) = self.index(col, row)?;
        let row = &self.rows[row];
        let style = row.look(col).unwrap_or(&self.blank);
        let is_text = style.piece.is_some() && row.letter(col) != ' ';
        let colors = [style.style.fg, style.style.bg];
        blocks_of(row.letter(col), colors).filter(|_| !is_text && row.marks(col).is_empty())
    }

    /// The background that a cell had before the group.
    pub fn background_before(&self, col: usize, row: usize) -> Rgb {
        let before = self.groups.last().and_then(|group| group.get(&row));
        let look = before.unwrap_or(&self.rows[row]).look(col);
        look.unwrap_or(&self.blank).style.bg
    }

    /// A row that is about to be changed.
    pub(super) fn row_mut(&mut self, index: usize) -> &mut Row {
        let row = &mut self.rows[index];
        if let Some(group) = self.groups.last_mut() {
            group.entry(index).or_insert_with(|| row.clone());
        }
        row
    }
}

/// Whether a cell has a picture that one can still recognize behind something see-through.
pub(super) fn shines_through(look: &Look) -> bool {
    matches!(look.behind, Behind::Picture | Behind::Veil)
}

/// What can be seen in a cell.
#[derive(Clone, Copy, PartialEq)]
struct Seen<'a> {
    look: &'a Look,
    /// The character that makes the pattern of a picture, or a space.
    pattern: char,
}

impl<'a> Seen<'a> {
    fn of(letter: char, look: &'a Look) -> Self {
        let is_pattern = look.piece.is_none() && blocks_of(letter, [look.style.bg; 2]).is_some();
        Self {
            look,
            pattern: if is_pattern { letter } else { ' ' },
        }
    }

    fn blocks(&self) -> [[f32; 3]; 6] {
        let colors = [self.look.style.fg, self.look.style.bg];
        blocks_of(self.pattern, colors).unwrap_or([colors[1].map(f32::from); 6])
    }

    /// The color of the cell without its text.
    fn mean(&self) -> Rgb {
        if self.pattern == ' ' {
            return self.look.style.bg;
        }
        let blocks = self.blocks();
        std::array::from_fn(|part| {
            let sum: f32 = blocks.iter().map(|block| block[part]).sum();
            (sum / blocks.len() as f32).round() as u8
        })
    }

    /// What the cell shows if this is as opaque as `opacity` says, and what is under it.
    fn over(&self, under: &Self, opacity: f32) -> (char, Look) {
        let mut look = *self.look;
        if look.frame.is_some() {
            return (self.pattern, look);
        }
        let mix = |color, under| mix(color, under, opacity);
        let below = under.look;
        let style = &mut look.style;
        if look.piece.is_some() && look.piece == below.piece {
            style.fg = mix(style.fg, below.style.fg);
            style.bg = mix(style.bg, below.style.bg);
            return (' ', look);
        }
        let is_on_picture = shines_through(below) && opacity < MOST_OF_PICTURES;
        if look.piece.is_some() {
            let full = [style.fg, style.bg];
            style.bg = mix(style.bg, under.mean());
            if !is_on_picture {
                style.fg = mix(style.fg, under.mean());
            }
            if is_on_picture || look.behind.makes_room() {
                (style.fg, style.bg) = Behind::Picture.set_apart(style.fg, style.bg);
            } else {
                style.fg = stay_apart(full, [style.fg, style.bg]);
            }
            return (' ', look);
        }
        match (self.pattern, under.pattern) {
            (' ', pattern) if below.piece.is_none() && opacity <= LEAST_THAT_HIDES => {
                (pattern, self.tint(under, opacity))
            }
            (' ', pattern) if is_on_picture => {
                style.fg = mix(style.bg, below.style.fg);
                style.bg = mix(style.bg, below.style.bg);
                look.behind = Behind::Veil;
                (pattern, look)
            }
            (pattern, ' ') => {
                style.fg = mix(style.fg, below.style.bg);
                style.bg = mix(style.bg, below.style.bg);
                (pattern, look)
            }
            (' ', _) => {
                style.bg = mix(style.bg, under.mean());
                (' ', look)
            }
            _ => {
                let (over, below) = (self.blocks(), under.blocks());
                let blocks = std::array::from_fn(|block| {
                    std::array::from_fn(|part| {
                        over[block][part] * opacity + below[block][part] * (1.0 - opacity)
                    })
                });
                let pattern;
                (pattern, style.fg, style.bg) = two_colors(&blocks);
                (pattern, look)
            }
        }
    }

    /// What is under this, which does not hide it.
    fn tint(&self, under: &Self, opacity: f32) -> Look {
        let mut look = *under.look;
        let [r, g, b] = self.mean().map(|value| f32::from(value) / 255.0);
        look.tint([r, g, b, opacity]);
        look.action = self.look.action.or(look.action);
        look.image = self.look.image.or(look.image);
        if look.behind == Behind::Color {
            look.behind = self.look.behind;
        }
        look
    }
}

impl Row {
    /// Lets through what was in the row before something was drawn there that is only as opaque as `opacity`
    /// says.
    pub(super) fn let_through(&mut self, before: &Self, opacity: f32, blank: Look) {
        let runs = std::mem::take(&mut self.runs);
        let end = self.end(&runs).max(before.end(&before.runs));
        // If there were words both behind it and in front of that, nobody could read any of them.
        let mut shows_texts = opacity <= LEAST_THAT_HIDES;
        both(&runs, &before.runs, end, &blank, |cols, look, below| {
            let is_new = look.piece.is_some() && look.piece != below.piece;
            let letters = &self.letters[cols.start.min(self.letters.len())..];
            let mut letters = letters.iter().take(cols.len());
            shows_texts &= !is_new || letters.all(|letter| *letter == REST || *letter == ' ');
        });
        // The right half of a wide letter only comes with the left one.
        let mut rest = None;
        both(&runs, &before.runs, end, &blank, |cols, look, below| {
            let known = self.letters.len().max(before.letters.len());
            let known = known.clamp(cols.start, cols.end);
            let mut each = cols.clone().take(known - cols.start);
            if look == below && each.all(|col| self.letter(col) == before.letter(col)) {
                return self.add_run(cols, blank, *look);
            }
            // A wide letter is gone as a whole when something covers one half of it.
            let is_open = |look: &Look, letter: char| {
                let is_gone = letter == ' ' && look.piece == below.piece;
                (look.piece.is_none() || is_gone) && look.frame.is_none() && letter != MARK
            };
            let mut last: Option<([Seen<'_>; 2], (char, Look))> = None;
            let mut col = cols.start;
            while col < cols.end {
                // There are only spaces after the letters.
                let next = if col < known { col + 1 } else { cols.end };
                let (letter, letter_below) = (self.letter(col), before.letter(col));
                let seen = Seen::of(letter, look);
                let under = Seen::of(letter_below, below);
                let is_whole = match letter_below {
                    REST => rest == Some(col),
                    letter if char_width(letter) > 1 => {
                        let next = runs.partition_point(|run| run.end as usize <= col + 1);
                        let next = runs.get(next).map_or(&blank, |run| &run.look);
                        is_open(next, self.letter(col + 1))
                    }
                    _ => true,
                };
                let is_new = look.piece.is_none() || letter != letter_below;
                let is_open = is_open(look, letter) && is_new;
                if shows_texts && is_open && below.piece.is_some() && is_whole {
                    self.set_letter(col, letter_below);
                    for (_, mark) in before.marks(col) {
                        self.add_mark(col, *mark);
                    }
                    rest = Some(col + 1);
                    self.add_run(col..next, blank, seen.tint(&under, opacity));
                    col = next;
                    continue;
                }
                let both = [seen, under];
                let (pattern, mixed) = match last {
                    Some((same, mixed)) if same == both => mixed,
                    _ => last.insert((both, seen.over(&under, opacity))).1,
                };
                if look.piece.is_none() && letter != MARK {
                    self.set_letter(col, pattern);
                }
                self.add_run(col..next, blank, mixed);
                col = next;
            }
        });
        self.runs.pop_if(|run| run.look == blank);
    }

    /// The first column after everything that has been drawn, if these are the runs of the row.
    fn end(&self, runs: &[Run]) -> usize {
        let end = runs.last().map_or(0, |run| run.end as usize);
        self.letters.len().max(end)
    }
}

/// Goes through two rows at the same time, from one place where one of them starts to look different to the next.
fn both(
    first: &[Run],
    second: &[Run],
    end: usize,
    blank: &Look,
    mut see: impl FnMut(Range<usize>, &Look, &Look),
) {
    let (mut first, mut second) = (first.iter().peekable(), second.iter().peekable());
    let mut start = 0;
    while start < end {
        while first.next_if(|run| run.end as usize <= start).is_some() {}
        while second.next_if(|run| run.end as usize <= start).is_some() {}
        let runs = [first.peek(), second.peek()];
        let ends = runs.into_iter().flatten().map(|run| run.end as usize);
        let stop = ends.min().unwrap_or(end);
        let [first, second] = runs.map(|run| run.map_or(blank, |run| &run.look));
        see(start..stop, first, second);
        start = stop;
    }
}

/// A color that is as opaque as `opacity` says, in front of another one.
pub fn mix(color: Rgb, under: Rgb, opacity: f32) -> Rgb {
    let [r, g, b] = color.map(|value| f32::from(value) / 255.0);
    blend([r, g, b, opacity], under)
}
