//! The labels that the user types to pick something on screen.
//!
//! Links can be narrower than their labels and close to each other, like the arrows for votes in front
//! of titles. Their labels move a little, so that all of them can be read.

use std::fmt::Write;
use std::ops::Range;

use crate::grid::Spot;

/// Letters for the labels, with the ones that are easiest to reach first.
const LETTERS: &[u8] = b"sadfjklewcmpgh";

/// What it costs to move a label by one cell. To the right it covers more of what it belongs to.
const LEFT: usize = 2;
const RIGHT: usize = 3;
/// What it costs to have no space before a label, so that only the color tells it from the last one.
const TOUCHING: usize = 4;

pub struct Label {
    pub text: String,
    pub spot: Spot,
    /// Where the label is, which can be next to the spot.
    col: usize,
    /// Whether it needs another color than the one before it.
    pub is_second: bool,
}

impl Label {
    /// The columns of the page that are under the label. They are in the row of its spot.
    pub fn cols(&self) -> Range<usize> {
        self.col..self.col + self.text.len()
    }

    /// Whether a cell of the page is under the label.
    pub fn covers(&self, row: usize, col: usize) -> bool {
        self.spot.row == row && self.cols().contains(&col)
    }

    /// Draws the label. What the user has typed of it already is faint.
    pub fn write(&self, out: &mut String, typed: &str, style: &str, scroll: usize) {
        let _ = write!(
            out,
            "\x1b[{};{}H{style}\x1b[2m{}\x1b[22;1m{}\x1b[0m",
            self.spot.row - scroll + 1,
            self.col + 1,
            typed.to_ascii_uppercase(),
            self.text[typed.len()..].to_ascii_uppercase(),
        );
    }
}

/// Labels what is at these spots, which are in reading order.
pub fn label(spots: &[Spot], cols: usize) -> Vec<Label> {
    let mut texts = texts(spots.len()).into_iter();
    let mut labels: Vec<Label> = Vec::with_capacity(spots.len());
    for row in spots.chunk_by(|a, b| a.row == b.row) {
        let texts: Vec<_> = texts.by_ref().take(row.len()).collect();
        let length = texts[0].len();
        let wanted: Vec<_> = row.iter().map(|spot| spot.col).collect();
        let places = arrange(&wanted, length, cols).unwrap_or_else(|| {
            let last = cols.saturating_sub(length);
            wanted.iter().map(|col| *col.min(&last)).collect()
        });
        let mut before: Option<(usize, bool)> = None;
        for ((text, spot), col) in texts.into_iter().zip(row).zip(places) {
            let is_second = before.is_some_and(|(end, is_second)| end >= col && !is_second);
            before = Some((col + length, is_second));
            labels.push(Label {
                text,
                spot: *spot,
                col,
                is_second,
            });
        }
    }
    labels
}

/// Finds places for the labels in a row, as close as possible to where they should be. Gives nothing if
/// there is no room for all of them.
fn arrange(wanted: &[usize], length: usize, cols: usize) -> Option<Vec<usize>> {
    const NEVER: usize = usize::MAX;
    let last = cols.checked_sub(length)?;
    // What the labels so far cost if the last of them is at a place, and where the one before it is then.
    let mut costs = Vec::new();
    let mut before: Vec<Vec<usize>> = Vec::with_capacity(wanted.len());
    for (index, &wanted) in wanted.iter().enumerate() {
        let mut apart = (NEVER, 0);
        let choices = (0..=last).map(|col| {
            if index == 0 {
                return (0, 0);
            }
            if let Some(place) = col.checked_sub(length + 1) {
                apart = apart.min((costs[place], place));
            }
            let touching = col.checked_sub(length).map_or((NEVER, 0), |place| {
                let cost: usize = costs[place];
                (cost.saturating_add(TOUCHING), place)
            });
            apart.min(touching)
        });
        let (rest, places): (Vec<_>, Vec<_>) = choices.unzip();
        let own = |col: usize| match col < wanted {
            true => (wanted - col) * LEFT,
            false => (col - wanted) * RIGHT,
        };
        let rest = rest.into_iter().enumerate();
        costs = rest
            .map(|(col, rest)| rest.saturating_add(own(col)))
            .collect();
        before.push(places);
    }
    let (mut col, cost) = costs
        .into_iter()
        .enumerate()
        .min_by_key(|(_, cost)| *cost)?;
    if cost == NEVER {
        return None;
    }
    let mut places = Vec::with_capacity(wanted.len());
    for before in before.iter().rev() {
        places.push(col);
        col = before[col];
    }
    places.reverse();
    Some(places)
}

/// Texts of equal length, so that none is the start of another.
fn texts(count: usize) -> Vec<String> {
    let base = LETTERS.len();
    let mut length = 1;
    while base.pow(length) < count {
        length += 1;
    }
    let letter = |index: usize, place: u32| LETTERS[index / base.pow(place) % base] as char;
    (0..count)
        .map(|index| {
            (0..length)
                .rev()
                .map(|place| letter(index, place))
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_unique_and_the_same_length() {
        for count in [1, 14, 15, 196, 197, 500] {
            let texts = texts(count);
            let unique: std::collections::HashSet<_> = texts.iter().collect();
            assert_eq!((texts.len(), unique.len()), (count, count));
            assert!(texts.iter().all(|text| text.len() == texts[0].len()));
        }
    }

    /// Where labels of two letters are.
    fn places(cols: usize, wanted: &[usize]) -> Vec<usize> {
        arrange(wanted, 2, cols).unwrap()
    }

    #[test]
    fn labels_stay_where_they_can_be_read() {
        assert_eq!(places(80, &[0, 3, 20]), [0, 3, 20]);
        // The last cell of the row is not enough for one.
        assert_eq!(places(80, &[79]), [78]);
    }

    #[test]
    fn labels_make_room_for_each_other() {
        // An arrow and a title right behind it.
        assert_eq!(places(80, &[15, 16]), [13, 16]);
        // There is nothing on the left.
        assert_eq!(places(80, &[0, 1]), [0, 3]);
        assert_eq!(places(80, &[1, 2, 40]), [0, 3, 40]);
        assert_eq!(places(80, &[70, 79]), [70, 78]);
        assert_eq!(places(80, &[78, 79]), [75, 78]);
        // If there are too many for spaces between all of them, they stay close to their links.
        let numbers: Vec<_> = (10..30).step_by(2).collect();
        let places = places(80, &numbers);
        let moved = numbers.iter().zip(&places).map(|(a, b)| a.abs_diff(*b));
        assert!(moved.max() <= Some(2), "{places:?}");
    }

    #[test]
    fn labels_never_cover_each_other() {
        let mut seed = 7_usize;
        let mut random = |limit: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % limit
        };
        for _ in 0..2000 {
            let (cols, length) = (1 + random(40), 1 + random(3));
            let mut wanted: Vec<_> = (0..=random(12)).map(|_| random(cols)).collect();
            wanted.sort_unstable();
            wanted.dedup();
            let Some(places) = arrange(&wanted, length, cols) else {
                assert!(wanted.len() * length > cols);
                continue;
            };
            assert_eq!(places.len(), wanted.len());
            assert!(places.windows(2).all(|pair| pair[0] + length <= pair[1]));
            assert!(places.iter().all(|col| col + length <= cols));
        }
    }

    #[test]
    fn labels_without_a_space_between_them_have_different_colors() {
        let spot = |row, col| Spot { id: 0, row, col };
        let mut spots: Vec<_> = (0..5).map(|index| spot(3, index * 2)).collect();
        spots.extend((0..12).map(|index| spot(4, index * 5)));
        let labels = label(&spots, 10);
        let row: Vec<_> = labels[..5]
            .iter()
            .map(|label| (label.col, label.is_second))
            .collect();
        let expected = [(0, false), (2, true), (4, false), (6, true), (8, false)];
        assert_eq!(row, expected);
        // Even if there is no room for all of them, they are on the screen.
        assert!(labels[5..].iter().all(|label| label.col <= 8));

        let mut out = String::new();
        labels[1].write(&mut out, "s", "\x1b[0;1;30;46m", 2);
        assert!(
            out.starts_with("\x1b[2;3H") && out.contains(";46m"),
            "{out:?}"
        );
    }
}
