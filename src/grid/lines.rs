//! The borders of boxes, and other lines that are thinner than a cell.
//!
//! No layout leaves cells for them, so they can only be drawn where nothing else is. Only at the end it is known
//! where that is. Until then, this keeps them as what they are: lines between cells, which can be seen as long as
//! nothing covers the cells on both sides.

use std::collections::BTreeMap;
use std::ops::Range;

use rustc_hash::FxHashSet;

use super::{Grid, PAD, REST, Rgb, Row, Style, blend};

/// A shorter line is a part of an icon, or what is left of one that something covers.
const LEAST_LENGTH: usize = 3;
/// How little the colors of a line and of what is behind it can differ, out of 255.
const FAINT: u8 = 5;

const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stroke {
    Solid,
    Dashed,
    Double,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Line {
    pub color: [f32; 4],
    /// In pixels of the page.
    pub width: f64,
    pub stroke: Stroke,
    /// Whether it is a shadow of the box, which must not be drawn on the box itself.
    pub is_outside: bool,
}

/// A box with lines around it, or on some of its sides.
#[derive(Clone, Debug)]
pub struct Frame {
    pub cols: Range<i64>,
    /// Empty for a box that is itself no more than a line.
    pub rows: Range<i64>,
    /// At the top, right, bottom and left.
    pub sides: [Option<Line>; 4],
    pub is_round: bool,
    /// The row that a line goes through the middle of.
    pub middle: Option<i64>,
    /// Whether it is around a part of a text, rather than a box with a place of its own.
    pub is_in_text: bool,
}

impl Frame {
    /// Whether a border is on all of its sides. Shadows do not need each other.
    fn is_closed(&self) -> bool {
        let is_border = |line: Line| !line.is_outside;
        self.sides.iter().all(|line| line.is_some_and(is_border))
    }
}

/// A part of a line that nothing has covered.
#[derive(Clone, Copy, Debug)]
struct Part {
    end: usize,
    frame: usize,
    side: usize,
}

/// The lines between two rows or two columns, each with its first column or row. They never overlap.
type Track = BTreeMap<usize, Part>;

#[derive(Clone, Default, Debug)]
pub struct Lines {
    frames: Vec<Frame>,
    /// Those above each row.
    across: Vec<Track>,
    /// Those in front of each column.
    upright: Vec<Track>,
    /// The frames that share a part of a line with another one.
    shared: Vec<bool>,
}

impl Lines {
    /// Removes the lines that something covers. Those around it are still there.
    pub fn cover(&mut self, cols: &Range<usize>, rows: &Range<usize>) {
        if self.frames.is_empty() || cols.is_empty() || rows.is_empty() {
            return;
        }
        for row in rows.start + 1..rows.end.min(self.across.len()) {
            cut(&mut self.across[row], cols);
        }
        for col in cols.start + 1..cols.end.min(self.upright.len()) {
            cut(&mut self.upright[col], rows);
        }
    }

    fn add(&mut self, side: usize, at: usize, along: Range<usize>) {
        let is_across = side == TOP || side == BOTTOM;
        let tracks = match is_across {
            true => &mut self.across,
            false => &mut self.upright,
        };
        if tracks.len() <= at {
            tracks.resize_with(at + 1, Track::new);
        }
        let frame = self.frames.len() - 1;
        for other in cut(&mut tracks[at], &along) {
            (self.shared[other], self.shared[frame]) = (true, true);
        }
        let Range { start, end } = along;
        tracks[at].insert(start, Part { end, frame, side });
    }

    /// Removes the lines above and below parts of texts, and says which of these had all of both.
    fn take_in_text(&mut self) -> Vec<usize> {
        let frames = &self.frames;
        let mut seen: BTreeMap<usize, i64> = BTreeMap::new();
        for track in &mut self.across {
            track.retain(|start, part| {
                let is_in_text = frames[part.frame].is_in_text;
                if is_in_text {
                    *seen.entry(part.frame).or_default() += (part.end - start) as i64;
                }
                !is_in_text
            });
        }
        let is_whole = |(index, count): &(usize, i64)| {
            let Frame { cols, .. } = &frames[*index];
            frames[*index].is_closed() && *count == 2 * (cols.end - cols.start)
        };
        let whole = seen.into_iter().filter(is_whole);
        whole.map(|(index, _)| index).collect()
    }
}

/// Removes a piece from the lines at one place, and says which frames these belong to.
fn cut(track: &mut Track, piece: &Range<usize>) -> Vec<usize> {
    let before = track.range(..piece.start).next_back();
    let before = before.filter(|(_, part)| part.end > piece.start);
    let inside = track.range(piece.clone());
    let parts: Vec<_> = before
        .into_iter()
        .chain(inside)
        .map(|(start, part)| (*start, *part))
        .collect();
    for (start, part) in &parts {
        track.remove(start);
        if *start < piece.start {
            track.insert(
                *start,
                Part {
                    end: piece.start,
                    ..*part
                },
            );
        }
        if part.end > piece.end {
            track.insert(piece.end, *part);
        }
    }
    parts.into_iter().map(|(_, part)| part.frame).collect()
}

/// What a cell has to offer for a line.
#[derive(Clone, Copy, PartialEq)]
enum Room {
    Free,
    /// It shows the edge of a round corner, or another line. That can stay.
    Edge,
    Taken,
}

/// A line that can belong to several boxes, such as the one below a row of a table.
struct Run {
    /// The row below a line across, or the column after one from top to bottom.
    at: usize,
    along: Range<usize>,
    line: Line,
    frames: Vec<usize>,
    side: usize,
}

/// Which part of a cell a line is in.
#[derive(Clone, Copy)]
enum Edge {
    Top,
    Right,
    Bottom,
    Left,
    Middle,
}

impl Grid {
    /// Notes the lines around a box, as far as they are in the given columns and rows.
    pub fn add_frame(&mut self, frame: Frame, cols: Range<i64>, rows: Range<i64>) {
        let (seen_cols, seen_rows) = (cols, rows);
        let clamp = |range: &Range<i64>, seen: &Range<i64>, end: usize| {
            let at = |it: i64| it.clamp(0, end as i64) as usize;
            at(range.start.max(seen.start))..at(range.end.min(seen.end))
        };
        let cols = clamp(&frame.cols, &seen_cols, self.cols);
        let rows = clamp(&frame.rows, &seen_rows, self.rows.len());
        let (cols_of, rows_of, sides) = (frame.cols.clone(), frame.rows.clone(), frame.sides);
        let height = self.rows.len() as i64;
        let lines = &mut self.lines;
        lines.frames.push(frame);
        lines.shared.push(false);
        // A box that begins where the last row ends is not seen, and neither is its line.
        // The other way round for a shadow, which is beyond the box.
        let is_in = |at: i64, seen: &Range<i64>, side: usize, is_start: bool| {
            let is_outside = sides[side].is_some_and(|line| line.is_outside);
            match is_start != is_outside {
                true => seen.contains(&at),
                false => seen.start < at && at <= seen.end,
            }
        };
        for (side, row) in [(TOP, rows_of.start), (BOTTOM, rows_of.end)] {
            let is_seen = is_in(row, &seen_rows, side, side == TOP)
                || (rows_of.is_empty() && is_in(row, &seen_rows, side, side != TOP));
            if sides[side].is_some() && is_seen && (0..=height).contains(&row) && !cols.is_empty() {
                lines.add(side, row as usize, cols.clone());
            }
        }
        for (side, col) in [(LEFT, cols_of.start), (RIGHT, cols_of.end)] {
            let is_seen = is_in(col, &seen_cols, side, side == LEFT);
            let is_there = (0..=self.cols as i64).contains(&col) && !rows.is_empty();
            if sides[side].is_some() && is_seen && is_there {
                lines.add(side, col as usize, rows.clone());
            }
        }
    }

    /// Draws all lines that there is room for.
    pub fn draw_lines(&mut self) {
        let mut lines = std::mem::take(&mut self.lines);
        if lines.frames.is_empty() {
            return;
        }
        let is_drawn = self.draw_frames(&lines);
        for track in lines.across.iter_mut().chain(&mut lines.upright) {
            track.retain(|_, part| !is_drawn[part.frame]);
        }
        self.draw_upright(&lines);
        let in_text = lines.take_in_text();
        self.draw_across(&lines);
        self.draw_in_text(&lines, in_text);
    }

    /// Draws the lines above and below parts of texts, if there is room for both. Only a few have it.
    fn draw_in_text(&mut self, lines: &Lines, frames: Vec<usize>) {
        let mut places = Vec::new();
        for index in frames {
            let Frame { cols, rows, .. } = &lines.frames[index];
            let Some(above) = (rows.start as usize).checked_sub(1) else {
                continue;
            };
            let (cols, below) = (cols.start as usize..cols.end as usize, rows.end as usize);
            let is_free = |row: usize| {
                let is_free = |col| self.rows[row].room(col) == Room::Free;
                row < self.rows.len() && cols.clone().all(is_free)
            };
            if is_free(above) && is_free(below) {
                places.push((above, cols.clone(), index, Edge::Bottom));
                places.push((below, cols, index, Edge::Top));
            }
        }
        places.sort_by_key(|(row, cols, ..)| (*row, cols.start));
        // A cell has no room for two of them. Then neither gets it, so that things that belong together look alike.
        let mut without = FxHashSet::default();
        let mut last: Option<(usize, usize, usize)> = None;
        for (row, cols, index, _) in &places {
            if let Some((_, end, other)) = last.filter(|(on, ..)| on == row)
                && end > cols.start
            {
                without.extend([other, *index]);
                last = Some((*row, end.max(cols.end), *index));
            } else {
                last = Some((*row, cols.end, *index));
            }
        }
        for (row, cols, index, edge) in places {
            let (side, inside) = match edge {
                Edge::Bottom => (TOP, row + 1),
                _ => (BOTTOM, row - 1),
            };
            let line = lines.frames[index].sides[side].filter(|_| !without.contains(&index));
            for (col, line) in cols.zip(line.into_iter().cycle()) {
                let beyond = self.background(col as i64, inside as i64);
                let (letter, is_turned) = letter_at(edge, line);
                self.put_line(col, row, letter, is_turned, line.color, Some(beyond));
            }
        }
    }

    /// Draws the frames of boxes that have an empty cell on all sides, and says which ones these are.
    fn draw_frames(&mut self, lines: &Lines) -> Vec<bool> {
        let mut seen = vec![[0; 4]; lines.frames.len()];
        for (start, part) in lines.across.iter().chain(&lines.upright).flatten() {
            seen[part.frame][part.side] += part.end - start;
        }
        let mut is_drawn = vec![false; lines.frames.len()];
        for (index, frame) in lines.frames.iter().enumerate() {
            let Frame {
                cols, rows, sides, ..
            } = frame;
            let [Some(top), Some(right), Some(bottom), Some(left)] = *sides else {
                continue;
            };
            let (width, height) = (cols.end - cols.start, rows.end - rows.start);
            let is_thin = |line: &Line| line.width <= 4.0;
            let (across, down) = (width as usize, height as usize);
            let is_whole = seen[index] == [across, down, across, down];
            if height < 2
                || !is_whole
                || lines.shared[index]
                || ![top, right, bottom, left].iter().all(is_thin)
            {
                continue;
            }
            let (first, last) = (rows.start as usize, rows.end as usize - 1);
            let (start, end) = (cols.start as usize, cols.end as usize - 1);
            let mut ring = Vec::with_capacity(2 * (across + down));
            for (row, line, corners) in [(first, top, [0, 1]), (last, bottom, [2, 3])] {
                let [across, _, ..] = letters_of(line);
                ring.extend((start + 1..end).map(|col| (col, row, line, across)));
                let corner = |index| corner_of(line, frame.is_round, index);
                ring.push((start, row, line, corner(corners[0])));
                ring.push((end, row, line, corner(corners[1])));
            }
            for row in first + 1..last {
                ring.push((start, row, left, letters_of(left)[1]));
                ring.push((end, row, right, letters_of(right)[1]));
            }
            let is_taken = |(col, row, ..): &(usize, usize, Line, char)| {
                self.rows[*row].room(*col) == Room::Taken
            };
            if ring.iter().any(is_taken) {
                continue;
            }
            // In a box of another color, the line has to be at the edge of that.
            let beside = start
                .checked_sub(1)
                .or(Some(end + 1).filter(|col| *col < self.cols));
            let outside = |row: usize| beside.map(|col| self.background(col as i64, row as i64));
            let is_inside = |(col, row, ..): &(usize, usize, Line, char)| {
                let color = self.background(*col as i64, *row as i64);
                outside(*row).is_none_or(|outside| is_like(color, outside))
            };
            if !ring.iter().all(is_inside) {
                continue;
            }
            is_drawn[index] = true;
            for (col, row, line, letter) in ring {
                if self.rows[row].room(col) == Room::Free {
                    self.put_line(col, row, letter, false, line.color, None);
                }
            }
        }
        is_drawn
    }

    fn draw_across(&mut self, lines: &Lines) {
        let runs = runs_of(&lines.across, lines);
        let mut is_open = vec![false; lines.frames.len()];
        for run in &runs {
            if self.place_across(run, lines).is_none() {
                run.frames.iter().for_each(|frame| is_open[*frame] = true);
            }
        }
        for run in &runs {
            // One without the other would not look like a box.
            let is_half = |frame: &usize| {
                is_open[*frame] && !lines.shared[*frame] && lines.frames[*frame].is_closed()
            };
            if run.frames.iter().all(is_half) {
                continue;
            }
            let Some((row, edge)) = self.place_across(run, lines) else {
                continue;
            };
            let beyond = match edge {
                Edge::Top => row.checked_sub(1),
                Edge::Bottom => Some(row + 1).filter(|row| *row < self.rows.len()),
                _ => None,
            };
            for col in run.along.clone() {
                if self.rows[row].room(col) == Room::Free {
                    let beyond = beyond.map(|row| self.background(col as i64, row as i64));
                    let (letter, is_turned) = letter_at(edge, run.line);
                    self.put_line(col, row, letter, is_turned, run.line.color, beyond);
                }
            }
        }
    }

    fn place_across(&self, run: &Run, lines: &Lines) -> Option<(usize, Edge)> {
        let frame = &lines.frames[run.frames[0]];
        let is_flat = frame.rows.is_empty();
        if run.along.len() < LEAST_LENGTH {
            return None;
        }
        let above = run.at.checked_sub(1).map(|row| (row, Edge::Bottom));
        let below = Some((run.at, Edge::Top)).filter(|(row, _)| *row < self.rows.len());
        let has_room = |place: &(usize, Edge)| {
            let mut cols = run.along.clone();
            cols.all(|col| self.rows[place.0].room(col) != Room::Taken)
        };
        if is_flat {
            let middle = frame.middle.and_then(|row| usize::try_from(row).ok());
            let middle = middle.filter(|row| *row < self.rows.len());
            let middle = middle.map(|row| (row, Edge::Middle)).filter(has_room);
            if middle.is_some() {
                return middle;
            }
        }
        // Beside its box, a line meets those at the left and right, which are in the box.
        let has_sides = frame.sides[LEFT].is_some() || frame.sides[RIGHT].is_some();
        let is_above_first = is_flat || (run.side == TOP) == has_sides;
        let places = match is_above_first {
            _ if run.line.is_outside && run.side == TOP => [above, None],
            _ if run.line.is_outside => [below, None],
            true => [above, below],
            false => [below, above],
        };
        // Another line can already be at the other edge of the same cells.
        let is_empty = |place: &(usize, Edge)| {
            let mut cols = run
                .along
                .clone()
                .skip(1)
                .take(run.along.len().saturating_sub(2));
            cols.all(|col| self.rows[place.0].room(col) == Room::Free)
        };
        let mut free = places.map(|place| place.filter(has_room));
        let is_only = free.iter().flatten().count() == 1;
        if let [Some(first), Some(second)] = free
            && !is_empty(&first)
            && is_empty(&second)
        {
            free[0] = None;
        }
        let is_plain = run.line.stroke == Stroke::Solid;
        match free {
            [Some((row, _)), _] | [None, Some((row, _))] if is_flat && (is_only || !is_plain) => {
                Some((row, Edge::Middle))
            }
            [Some(place), _] | [None, Some(place)] => Some(place),
            [None, None] => {
                // Such as a word in the middle of a line, or a cell of a table with more text than the others.
                let is_single = run.frames.iter().all(|frame| *frame == run.frames[0]);
                // A box that stays in sight never has room below it, because the page scrolls there.
                let is_clear = |place: &(usize, Edge)| self.is_clear(place.0, run.along.start);
                let has_page_beside = places.iter().flatten().any(is_clear);
                if !is_flat && is_single && (frame.is_closed() || !has_page_beside) {
                    return None;
                }
                let is_around_text = |place: &(usize, Edge)| {
                    let is_taken = |col: &usize| self.rows[place.0].room(*col) == Room::Taken;
                    let first = run.along.clone().find(is_taken);
                    let last = run.along.clone().rev().find(is_taken);
                    let [Some(first), Some(last)] = [first, last] else {
                        return false;
                    };
                    first > run.along.start
                        && last + 1 < run.along.end
                        && last - first < run.along.len() / 2
                };
                let mut places = places.into_iter().flatten();
                places.find(is_around_text)
            }
        }
    }

    fn draw_upright(&mut self, lines: &Lines) {
        for run in runs_of(&lines.upright, lines) {
            let before = run.at.checked_sub(1).map(|col| (col, Edge::Right));
            let after = Some((run.at, Edge::Left)).filter(|(col, _)| *col < self.cols);
            let places = match run.side {
                RIGHT if run.line.is_outside => [after, None],
                _ if run.line.is_outside => [before, None],
                RIGHT => [before, after],
                _ => [after, before],
            };
            let taken = |col: usize| {
                let is_taken = |row: &usize| self.rows[*row].room(col) == Room::Taken;
                run.along.clone().filter(is_taken).count()
            };
            // The first one of those with the most room.
            let place = places
                .into_iter()
                .flatten()
                .min_by_key(|place| taken(place.0));
            let Some((col, edge)) = place.filter(|place| taken(place.0) * 2 <= run.along.len())
            else {
                continue;
            };
            let beyond = match edge {
                Edge::Left => col.checked_sub(1),
                _ => Some(col + 1).filter(|col| *col < self.cols),
            };
            for row in run.along.clone() {
                if self.rows[row].room(col) == Room::Free {
                    let beyond = beyond.map(|col| self.background(col as i64, row as i64));
                    let (letter, is_turned) = letter_at(edge, run.line);
                    self.put_line(col, row, letter, is_turned, run.line.color, beyond);
                }
            }
        }
    }

    /// Draws a part of a line in an empty cell, unless it looks like what is behind it or beyond it.
    fn put_line(
        &mut self,
        col: usize,
        row: usize,
        letter: char,
        is_turned: bool,
        color: [f32; 4],
        beyond: Option<Rgb>,
    ) {
        let under = self.background(col as i64, row as i64);
        let color = blend(color, under);
        if is_like(color, under) || beyond.is_some_and(|beyond| is_like(color, beyond)) {
            return;
        }
        let blank = self.blank;
        let row = &mut self.rows[row];
        row.set_letter(col, letter);
        row.change(col..col + 1, blank, |look| {
            let [fg, bg] = if is_turned {
                [under, color]
            } else {
                [color, under]
            };
            look.style = Style {
                fg,
                bg,
                ..blank.style
            };
            look.piece = None;
            look.sharp = None;
        });
    }
}

/// Puts the parts of lines together that continue each other.
fn runs_of(tracks: &[Track], lines: &Lines) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (at, track) in tracks.iter().enumerate() {
        for (start, part) in track {
            let Some(line) = lines.frames[part.frame].sides[part.side] else {
                continue;
            };
            let last = runs.last_mut().filter(|run| {
                let is_next = run.at == at && run.along.end == *start;
                is_next && run.line == line
            });
            match last {
                Some(run) => {
                    run.along.end = part.end;
                    run.frames.push(part.frame);
                }
                None => runs.push(Run {
                    at,
                    along: *start..part.end,
                    line,
                    frames: vec![part.frame],
                    side: part.side,
                }),
            }
        }
    }
    runs
}

/// What a line through the middle of cells looks like, across and from top to bottom.
fn letters_of(line: Line) -> [char; 2] {
    match (line.stroke, line.width >= 2.5) {
        (Stroke::Double, true) => ['═', '║'],
        (Stroke::Dashed, true) => ['┅', '┇'],
        (Stroke::Dashed, false) => ['┄', '┆'],
        (_, true) => ['━', '┃'],
        (_, false) => ['─', '│'],
    }
}

/// The corners of a frame, from left to right and top to bottom.
fn corner_of(line: Line, is_round: bool, index: usize) -> char {
    match (line.stroke, line.width >= 2.5) {
        (Stroke::Double, true) => ['╔', '╗', '╚', '╝'][index],
        (_, true) => ['┏', '┓', '┗', '┛'][index],
        (_, false) if is_round => ['╭', '╮', '╰', '╯'][index],
        (_, false) => ['┌', '┐', '└', '┘'][index],
    }
}

/// The letter that looks like a line at the edge of a cell, and whether it is the rest of the cell that has the
/// color of the letter.
fn letter_at(edge: Edge, line: Line) -> (char, bool) {
    let part = |of: f64| ((line.width / of * 8.0).round() as u32).clamp(1, 8);
    let lower = |parts: u32| char::from_u32(0x2580 + parts).unwrap_or('█');
    let left = |parts: u32| char::from_u32(0x2590 - parts).unwrap_or('█');
    match edge {
        Edge::Middle => (letters_of(line)[0], false),
        Edge::Bottom => (lower(part(16.0)), false),
        Edge::Left => (left(part(8.0)), false),
        Edge::Top => match part(16.0) {
            1 => ('▔', false),
            4 => ('▀', false),
            8 => ('█', false),
            parts => (lower(8 - parts), true),
        },
        Edge::Right => match part(8.0) {
            1 => ('▕', false),
            4 => ('▐', false),
            8 => ('█', false),
            parts => (left(8 - parts), true),
        },
    }
}

fn is_like(a: Rgb, b: Rgb) -> bool {
    a.into_iter().zip(b).all(|(a, b)| a.abs_diff(b) <= FAINT)
}

/// Whether this is a letter that lines are drawn with, except for those that pictures use too.
pub(super) fn is_line(letter: char) -> bool {
    matches!(letter, '\u{2500}'..='\u{2595}') && !matches!(letter, '▌' | '▐')
}

impl Row {
    fn room(&self, col: usize) -> Room {
        let letter = self.letter(col);
        let look = self.look(col);
        // What a frame shows is drawn later.
        let has_other = |it: &super::Look| it.frame.is_some() || it.behind.makes_room();
        if matches!(letter, REST | PAD)
            || !self.marks(col).is_empty()
            || look.is_some_and(has_other)
        {
            return Room::Taken;
        }
        let is_written = look.is_some_and(|look| look.piece.is_some());
        if letter != ' ' {
            let is_edge = !is_written && (is_line(letter) || !self.is_text(col));
            return if is_edge { Room::Edge } else { Room::Taken };
        }
        // A space within a text.
        let is_between = || {
            let before = col.checked_sub(1).is_some_and(|col| self.has_letter(col));
            before && self.has_letter(col + 1)
        };
        match is_written && is_between() {
            true => Room::Taken,
            false => Room::Free,
        }
    }

    fn has_letter(&self, col: usize) -> bool {
        self.letter(col) == REST || self.is_text(col)
    }
}
