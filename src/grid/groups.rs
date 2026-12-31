//! Draws elements that are see-through as a whole.
//!
//! What is in such an element hides each other as usual. So all of it is drawn first, and then it is mixed with
//! what was there before.

use std::ops::Range;

use rustc_hash::FxHashMap;

use super::{Grid, Look, MARK, PAD, REST, Rgb, Row, Run, Sharp, blend};
use crate::cell_font::char_width;
use crate::colors::{Behind, stay_apart};
use crate::picture::{BLOCKS, blocks_of, two_colors, two_colors_for};
use crate::shapes::Cut;

/// From here on, a color leaves nothing of a picture behind it that one could recognize.
const MOST_OF_PICTURES: f32 = 0.8;
/// Something that is less opaque than this does not hide the texts behind it.
const LEAST_THAT_HIDES: f32 = 0.5;

/// Something that is less opaque than this cannot be seen.
const LEAST_TO_SEE: f32 = 0.02;

/// Something that is drawn as a whole.
#[derive(Clone, Default)]
pub(super) struct Group {
    /// The rows that it has changed, as they were before that.
    before: FxHashMap<usize, Row>,
    /// What it loses at its edges. Only the rows in which something is missing matter then.
    cut: Option<Cut>,
}

impl Group {
    fn needs(&self, row: usize) -> bool {
        let cut = self.cut.as_ref();
        cut.is_none_or(|cut| cut.cuts_in(row as i64))
    }
}

/// How opaque the blocks of a cell are.
pub type Share = [f32; BLOCKS];

/// Which parts of a group can be seen.
pub struct Mask {
    cols: Range<usize>,
    rows: Range<usize>,
    /// The cells row by row, or only one for each row in which they are all the same.
    shares: Vec<Share>,
    purpose: Purpose,
}

/// What a mask is there for.
#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    /// It cuts out the shape of a picture. Texts in front of it are to know this.
    Shape(Behind),
    /// It lets something fade.
    Fade,
    /// The same for a color with nothing in it. Pages show like this that a list goes on.
    Hint,
}

impl Mask {
    /// Nothing if all of it is hidden.
    pub fn new(
        cols: Range<usize>,
        rows: Range<usize>,
        shares: Vec<Share>,
        purpose: Purpose,
    ) -> Option<Self> {
        let is_seen = |share: &Share| mean_of(*share) >= LEAST_TO_SEE;
        shares.iter().any(is_seen).then_some(Self {
            cols,
            rows,
            shares,
            purpose,
        })
    }

    /// Where it leaves a small picture.
    pub fn emblem(&self) -> Option<(Range<usize>, Range<usize>)> {
        let is_emblem = self.purpose == Purpose::Shape(Behind::Emblem);
        is_emblem.then(|| (self.cols.clone(), self.rows.clone()))
    }

    /// How opaque a cell is. What is beside the mask is like the nearest cell in it.
    pub fn opacity(&self, col: usize, row: usize) -> f32 {
        mean_of(self.share(col, row).0)
    }

    /// The same for its blocks, and in which column this can change.
    fn share(&self, col: usize, row: usize) -> (Share, usize) {
        let row = row.clamp(self.rows.start, self.rows.end - 1) - self.rows.start;
        if self.shares.len() == self.rows.len() {
            return (self.shares[row], usize::MAX);
        }
        let col = col.max(self.cols.start);
        let place = col.min(self.cols.end - 1) - self.cols.start;
        (self.shares[row * self.cols.len() + place], col + 1)
    }
}

/// How much can be seen of a row that has been drawn.
#[derive(Clone, Copy)]
pub(super) struct Sight<'a> {
    opacity: f32,
    mask: Option<(&'a Mask, usize)>,
    cut: Option<(&'a Cut, usize)>,
}

impl Sight<'_> {
    pub fn even(opacity: f32) -> Self {
        Self {
            opacity,
            mask: None,
            cut: None,
        }
    }

    /// What can be seen of a cell, and in which column this can change.
    fn at(&self, col: usize) -> (Share, usize) {
        if let Some((cut, row)) = self.cut {
            let (share, end) = cut.share(col as i64, row as i64);
            return (share, usize::try_from(end).unwrap_or(usize::MAX));
        }
        match self.mask {
            Some((mask, row)) => {
                let (share, end) = mask.share(col, row);
                (share.map(|share| share * self.opacity), end)
            }
            None => ([self.opacity; BLOCKS], usize::MAX),
        }
    }

    /// Whether a picture of the terminal can be seen in a cell in which nothing is left of its blocks.
    fn has_pixels(&self, col: usize) -> bool {
        self.cut
            .is_some_and(|(cut, row)| cut.has_pixels(col as i64, row as i64))
    }
}

fn mean_of(share: Share) -> f32 {
    if share.iter().all(|other| *other == share[0]) {
        return share[0];
    }
    share.iter().sum::<f32>() / share.len() as f32
}

impl Grid {
    /// Makes everything that is drawn until [`Self::end_group`] belong together.
    pub fn start_group(&mut self) {
        self.groups.push(Group::default());
    }

    /// The same for something that has round corners or another shape. The texts in it stay whole.
    pub fn start_cut(&mut self, cut: Cut) {
        self.groups.push(Group {
            cut: Some(cut),
            ..Group::default()
        });
    }

    /// What everything that is being drawn loses at its edges, as seen from a cell.
    pub fn cuts(&self, from: (i64, i64)) -> Vec<Cut> {
        let groups = self.groups.iter().skip(self.outer_groups);
        let cuts = groups.filter_map(|group| group.cut.as_ref());
        cuts.map(|cut| cut.seen_from(from)).collect()
    }

    /// Mixes what has been drawn since the start of the group with what was there before. `opacity` is how much
    /// can be seen of those parts of the group that the mask does not hide.
    pub fn end_group(&mut self, opacity: f32, mask: Option<&Mask>) {
        let Group { before, cut } = self.groups.pop().unwrap_or_default();
        for (index, before) in before {
            let sight = Sight {
                opacity,
                mask: mask.map(|mask| (mask, index)),
                cut: cut.as_ref().map(|cut| (cut, index)),
            };
            self.rows[index].let_through(&before, sight, self.blank);
            if let Some(outer) = self.groups.iter_mut().rfind(|group| group.needs(index)) {
                outer.before.entry(index).or_insert(before);
            }
        }
    }

    /// The colors of the blocks that a cell without text consists of.
    pub fn blocks(&self, col: i64, row: i64) -> Option<[[f32; 3]; BLOCKS]> {
        let (col, row) = self.index(col, row)?;
        let row = &self.rows[row];
        let style = row.look(col).unwrap_or(&self.blank);
        let is_text = style.piece.is_some() && row.letter(col) != ' ';
        let colors = [style.style.fg, style.style.bg];
        blocks_of(row.letter(col), colors).filter(|_| !is_text && row.marks(col).is_empty())
    }

    /// The background that a cell had before the group.
    pub fn background_before(&self, col: usize, row: usize) -> Rgb {
        let before = self.groups.last().and_then(|group| group.before.get(&row));
        let look = before.unwrap_or(&self.rows[row]).look(col);
        look.unwrap_or(&self.blank).style.bg
    }

    /// A row that is about to be changed.
    pub(super) fn row_mut(&mut self, index: usize) -> &mut Row {
        let row = &mut self.rows[index];
        if let Some(group) = self.groups.iter_mut().rfind(|group| group.needs(index)) {
            group.before.entry(index).or_insert_with(|| row.clone());
        }
        row
    }
}

/// Whether a cell has a picture that one can still recognize behind something see-through.
pub(super) fn shines_through(look: &Look) -> bool {
    matches!(look.behind, Behind::Picture | Behind::Sheet | Behind::Veil)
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

    fn blocks(&self) -> [[f32; 3]; BLOCKS] {
        let colors = [self.look.style.fg, self.look.style.bg];
        blocks_of(self.pattern, colors).unwrap_or([colors[1].map(f32::from); BLOCKS])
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

    /// What the cell shows if this is as opaque as `share` says, and what is under it.
    fn over(&self, under: &Self, share: Share) -> (char, Look) {
        let opacity = mean_of(share);
        let mut look = *self.look;
        if look.frame.is_some() || opacity >= 1.0 {
            return (self.pattern, look);
        }
        let is_even = share
            .iter()
            .all(|share| (share - opacity).abs() < LEAST_TO_SEE);
        look.sharp = self.sharp_over(under, opacity).filter(|_| is_even);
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
                let veil = Behind::Picture.veil(style.fg, &[style.bg]);
                if let Some((sharp, veil)) = look.sharp.as_mut().zip(veil) {
                    sharp.tint(veil);
                }
                (style.fg, style.bg) = Behind::Picture.set_apart(style.fg, style.bg);
            } else {
                style.fg = stay_apart(full, [style.fg, style.bg]);
            }
            return (' ', look);
        }
        if opacity < LEAST_TO_SEE && below.piece.is_none() {
            return (under.pattern, self.tint(under, 0.0));
        }
        if !is_even {
            if opacity <= LEAST_THAT_HIDES {
                look.action = look.action.or(below.action);
                look.image = look.image.or(below.image);
            }
            return (self.mix_blocks(under, share, &mut look), look);
        }
        match (self.pattern, under.pattern) {
            (' ', pattern) if below.piece.is_none() && opacity <= LEAST_THAT_HIDES => {
                let sharp = look.sharp;
                (
                    pattern,
                    Look {
                        sharp,
                        ..self.tint(under, opacity)
                    },
                )
            }
            (' ', pattern) if is_on_picture => {
                style.fg = mix(style.bg, below.style.fg);
                style.bg = mix(style.bg, below.style.bg);
                // A sheet can still become dark behind it.
                if below.behind != Behind::Sheet {
                    look.behind = Behind::Veil;
                } else {
                    look.behind = Behind::Sheet;
                }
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
            _ => (self.mix_blocks(under, share, &mut look), look),
        }
    }

    /// What the terminal can draw if this lets through a part of what is under it. It can only mix a picture with
    /// a color.
    fn sharp_over(&self, under: &Self, opacity: f32) -> Option<Sharp> {
        let with_color = |mut sharp: Sharp, color: Rgb, alpha: f32| {
            let [r, g, b] = color.map(|value| f32::from(value) / 255.0);
            sharp.tint([r, g, b, alpha]);
            sharp
        };
        let (own, below) = (self.look, under.look);
        match (own.sharp, below.sharp) {
            (Some(own), Some(below)) => own.mixed(below, opacity),
            (Some(sharp), None) if under.pattern == ' ' => {
                Some(with_color(sharp, below.style.bg, 1.0 - opacity))
            }
            (None, Some(sharp)) if self.pattern == ' ' && opacity < MOST_OF_PICTURES => {
                Some(with_color(sharp, own.style.bg, opacity))
            }
            _ => None,
        }
    }

    /// Gives a cell the two colors that come closest to those of its blocks, and tells the pattern for it.
    fn mix_blocks(&self, under: &Self, share: Share, look: &mut Look) -> char {
        let pattern;
        (pattern, look.style.fg, look.style.bg) = two_colors(&self.blocks_over(under, share));
        pattern
    }

    fn blocks_over(&self, under: &Self, share: Share) -> [[f32; 3]; BLOCKS] {
        let (over, below) = (self.blocks(), under.blocks());
        std::array::from_fn(|block| {
            let share = share[block];
            std::array::from_fn(|part| {
                over[block][part] * share + below[block][part] * (1.0 - share)
            })
        })
    }

    /// What a cell shows that is cut by a round corner or the edge of a shape. The background is still that of the
    /// box, for the texts that can follow. `has_pixels` is for a picture, which knows about it. These can be more
    /// exact than blocks.
    fn cut(&self, under: &Self, share: Share, has_pixels: bool) -> (char, Look) {
        // The terminal can only have one color behind it.
        let below = under.look.style.bg;
        let sharp = self
            .look
            .sharp
            .filter(|sharp| under.pattern == ' ' && sharp.under.is_none_or(|color| color == below));
        let sharp = sharp.map(|sharp| Sharp {
            under: Some(below),
            ..sharp
        });
        if mean_of(share) < LEAST_TO_SEE {
            let mut look = *under.look;
            if has_pixels && sharp.is_some() && look.sharp.is_none() {
                (look.sharp, look.behind) = (sharp, self.look.behind);
            }
            return (under.pattern, look);
        }
        let mut look = Look {
            sharp,
            ..*self.look
        };
        let own = (self.pattern == ' ').then_some(look.style.bg);
        let (pattern, fg, bg) = two_colors_for(&self.blocks_over(under, share), &share, own);
        look.style.bg = bg;
        if pattern != ' ' {
            look.style.fg = fg;
        }
        (pattern, look)
    }

    /// What is under this, which does not hide it.
    fn tint(&self, under: &Self, opacity: f32) -> Look {
        let mut look = *under.look;
        let [r, g, b] = self.mean().map(|value| f32::from(value) / 255.0);
        look.tint([r, g, b, opacity]);
        look.action = self.look.action.or(look.action);
        look.image = self.look.image.or(look.image);
        if look.behind == Behind::Color && opacity >= LEAST_TO_SEE {
            look.behind = self.look.behind;
        }
        look
    }
}

impl Row {
    /// Lets through what was in the row before something was drawn there of which only a part can be seen.
    pub(super) fn let_through(&mut self, before: &Self, sight: Sight, blank: Look) {
        let runs = std::mem::take(&mut self.runs);
        let end = self.end(&runs).max(before.end(&before.runs));
        // If there were words both behind it and in front of that, nobody could read any of them.
        let mut has_words = false;
        both(&runs, &before.runs, end, &blank, |cols, look, below| {
            let is_new = look.piece.is_some() && look.piece != below.piece;
            let letters = &self.letters[cols.start.min(self.letters.len())..];
            let mut letters = letters.iter().take(cols.len());
            has_words |= is_new && letters.any(|letter| !matches!(*letter, REST | PAD | ' '));
        });
        let purpose = sight.mask.map(|(mask, _)| mask.purpose);
        let is_cut = sight.cut.is_some();
        let shows_text = |share| {
            let opacity = mean_of(share);
            if is_cut {
                return opacity < LEAST_TO_SEE;
            }
            let is_clear = opacity <= LEAST_THAT_HIDES || purpose == Some(Purpose::Hint);
            opacity < LEAST_TO_SEE || (is_clear && !has_words)
        };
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
            let is_open = |look: &Look, letter: char, share: Share| {
                let is_gone = letter == ' ' && look.piece == below.piece;
                let is_open = (look.piece.is_none() || is_gone) && look.frame.is_none();
                is_open && letter != MARK && shows_text(share)
            };
            // Neighbors often look the same.
            let mut last: Option<(_, (char, Look))> = None;
            let mut col = cols.start;
            while col < cols.end {
                // There are only spaces after the letters.
                let (share, end) = sight.at(col);
                let next = if col < known {
                    col + 1
                } else {
                    cols.end.min(end)
                };
                let (letter, letter_below) = (self.letter(col), before.letter(col));
                let is_text = look.piece.is_some() || letter == MARK || look.frame.is_some();
                if is_cut && (is_text || share == [1.0; BLOCKS]) {
                    let mut look = *look;
                    // Even so, a few pixels can be missing.
                    if let Some(sharp) = &mut look.sharp {
                        sharp.under.get_or_insert(below.style.bg);
                    }
                    self.add_run(col..next, blank, look);
                    col = next;
                    continue;
                }
                let seen = Seen::of(letter, look);
                let under = Seen::of(letter_below, below);
                let is_whole = match letter_below {
                    REST => rest == Some(col),
                    letter if char_width(letter) > 1 => {
                        let next = runs.partition_point(|run| run.end as usize <= col + 1);
                        let next = runs.get(next).map_or(&blank, |run| &run.look);
                        is_open(next, self.letter(col + 1), sight.at(col + 1).0)
                    }
                    _ => true,
                };
                let is_new = look.piece.is_none() || letter != letter_below;
                let is_open = is_open(look, letter, share) && is_new;
                if is_open && below.piece.is_some() && is_whole {
                    self.set_letter(col, letter_below);
                    for (_, mark) in before.marks(col) {
                        self.add_mark(col, *mark);
                    }
                    rest = Some(col + 1);
                    let mut mixed = seen.tint(&under, mean_of(share));
                    if purpose == Some(Purpose::Hint) {
                        let full = [below.style.fg, below.style.bg];
                        mixed.style.fg = stay_apart(full, [mixed.style.fg, mixed.style.bg]);
                    }
                    self.add_run(col..next, blank, mixed);
                    col = next;
                    continue;
                }
                let has_pixels = look.sharp.is_some() && sight.has_pixels(col);
                let both = ([seen, under], share, has_pixels);
                let (pattern, mut mixed) = match last {
                    Some((same, mixed)) if same == both => mixed,
                    _ if is_cut => last.insert((both, seen.cut(&under, share, has_pixels))).1,
                    _ => last.insert((both, seen.over(&under, share))).1,
                };
                if let Some(Purpose::Shape(shape)) = purpose
                    && mean_of(share) >= LEAST_TO_SEE
                    && matches!(mixed.behind, Behind::Color | Behind::Shades)
                {
                    mixed.behind = shape;
                }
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
