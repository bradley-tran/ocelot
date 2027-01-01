//! Finds the letters on a page of a PDF, and how they belong together.
//!
//! A PDF only says which letter goes where. Lines, columns and paragraphs are guesses from the places and sizes, and so
//! are most spaces.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Device, DrawMode, DrawProps, Image, ImageDrawProps, SoftMask,
};
use hayro::kurbo::{BezPath, Point, Rect, Shape};
use icu_normalizer::ComposingNormalizerBorrowed;

use crate::cell_font::char_width;
use crate::grid::LineStart;
use crate::paper::{COARSE, Kind, Leaf, Line, Passage, WIDTH, is_mark};

/// A page with more letters than this has them from a mistake, or to keep others busy.
const MOST_LETTERS: usize = 200_000;
/// The space that a line can have between two of its words, in heights of its letters. Columns are further apart.
const WIDEST_SPACE: f32 = 1.2;
/// Letters that are further apart than this are in different words.
const LEAST_SPACE: f32 = 0.17;
/// How much of its height a letter has above its line and below it.
const ABOVE: f32 = 0.8;
const BELOW: f32 = 0.22;
/// Columns of a text have at least so many letters in each line. What is shorter is in a table.
const LEAST_COLUMN: usize = 18;
/// The lines of a paragraph are not further apart than this, in heights of their letters.
const WIDEST_STEP: f32 = 2.6;

/// Which way a text goes.
#[derive(Clone, Copy, Default, PartialEq, PartialOrd, Debug)]
struct Way {
    /// Up or down, and not to the side.
    is_upright: bool,
    /// Up or to the left. Places along the line are negative then, so that each letter still starts after the last one.
    is_back: bool,
    /// Whether the letters have their heads at the bottom or on the right.
    is_flipped: bool,
}

/// A letter on the page. The places are along the line that it is in, and across it.
#[derive(Clone, Copy, Debug)]
struct Letter {
    c: char,
    start: f32,
    end: f32,
    /// The line that it stands on.
    base: f32,
    size: f32,
    way: Way,
}

/// Notes the letters and photos of a page, and draws nothing.
#[derive(Default)]
pub struct Reader {
    letters: Vec<Letter>,
    /// The places of its pictures, as far as they can be seen.
    pub pictures: Vec<Rect>,
    clips: Vec<Rect>,
}

impl<'a> Device<'a> for Reader {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}

    fn push_clip_path(&mut self, path: &ClipPath) {
        let own = path.path.bounding_box();
        let clip = self.clips.last().map_or(own, |clip| clip.intersect(own));
        self.clips.push(clip);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn pop_transparency_group(&mut self) {}

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        if let Image::Raster(_) = image {
            let all = Rect::new(0.0, 0.0, image.width().into(), image.height().into());
            let place = props.transform.transform_rect_bbox(all);
            let clip = self.clips.last().copied();
            let place = clip.map_or(place, |clip| clip.intersect(place));
            if place.width() > 0.0 && place.height() > 0.0 {
                self.pictures.push(place);
            }
        }
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            if self.letters.len() >= MOST_LETTERS {
                return;
            }
            let transform = props.transform * glyph.transform();
            let advance = match &**glyph {
                Glyph::Outline(glyph) => glyph.advance_width(),
                Glyph::Type3(glyph) => glyph.advance_width(),
            };
            let advance = f64::from(advance.filter(|it| it.is_finite()).unwrap_or(500.0));
            let at = transform * Point::ZERO;
            let end = transform * Point::new(advance, 0.0);
            let up = transform * Point::new(0.0, 1000.0) - at;
            let text = match glyph.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(text)) => text,
                None => char::REPLACEMENT_CHARACTER.to_string(),
            };
            self.add(&text, (at, end), (up.x, up.y));
        }
    }
}

impl Reader {
    /// Adds a sign that can stand for several letters.
    fn add(&mut self, text: &str, (at, end): (Point, Point), up: (f64, f64)) {
        let along = end - at;
        let is_upright = along.y.abs() > along.x.abs();
        let (start, end, base, up_side) = match is_upright {
            false => (at.x, end.x, at.y, up.1),
            true => (at.y, end.y, at.x, up.0),
        };
        let is_back = end < start;
        let way = Way {
            is_upright,
            is_back,
            is_flipped: up_side > 0.0,
        };
        let (start, end) = if is_back {
            (-start, -end)
        } else {
            (start, end)
        };
        let size = match up.0.hypot(up.1) {
            size if size.is_finite() && size > 0.5 => size,
            _ => along.hypot() * 2.0,
        };
        let is_usable = [start, end, base, size].iter().all(|it| it.is_finite());
        if !is_usable || size <= 0.0 {
            return;
        }
        let letters: Vec<char> = text.chars().flat_map(apart).collect();
        let count = letters.iter().filter(|c| !is_mark(**c)).count().max(1);
        let step = (end - start) / count as f64;
        let mut next = start;
        for c in letters {
            let c = if c.is_whitespace() { ' ' } else { c };
            if c.is_control() {
                continue;
            }
            let from = next;
            if !is_mark(c) {
                next += step;
            }
            self.letters.push(Letter {
                c,
                start: from.min(next) as f32,
                end: from.max(next) as f32,
                base: base as f32,
                size: size as f32,
                way,
            });
        }
    }

    /// Puts the letters in order. `width` is the one of the page.
    pub fn leaf(&self, width: f32) -> Leaf {
        let rows = join_rows(words(&with_accents(&self.letters)));
        let body = body_size(&rows);
        let mut passages = Vec::new();
        let (turned, mut lying): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|row| row.way != Way::default());
        lying.sort_by(|a, b| a.base.total_cmp(&b.base));
        let mut count = 0;
        for part in in_order(lying, 0) {
            passages.extend(part.passages(&mut count));
        }
        // What is beside the page, such as the stamp of arXiv, is read last.
        passages.extend(turned.into_iter().map(|row| (Kind::Text, vec![row])));
        let hyphened = hyphened(&passages);
        let passages = passages.into_iter().map(|(kind, rows)| {
            let size = rows.iter().map(|row| row.size).fold(0.0, f32::max);
            let level = match size / body {
                _ if kind != Kind::Text || rows[0].way != Way::default() => None,
                1.5.. => Some(2),
                1.15.. => Some(3),
                _ => None,
            };
            Passage {
                kind: level.map_or(kind, Kind::Title),
                lines: lines(&rows, width, &hyphened),
            }
        });
        let passages = passages.filter(|passage| !passage.lines.is_empty());
        Leaf {
            passages: passages.collect(),
        }
    }
}

/// The letters that a sign stands for which has several of them, such as `ﬁ`.
fn apart(c: char) -> impl Iterator<Item = char> {
    let text = match c {
        '\u{FB00}' => "ff",
        '\u{FB01}' => "fi",
        '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi",
        '\u{FB04}' => "ffl",
        '\u{FB05}' | '\u{FB06}' => "st",
        _ => "",
    };
    let own = text.is_empty().then_some(c);
    text.chars().chain(own)
}

/// Puts accents and letters together that are drawn one over the other, as TeX does it with old fonts.
fn with_accents(letters: &[Letter]) -> Vec<Letter> {
    let mut whole: Vec<Letter> = Vec::with_capacity(letters.len());
    for letter in letters {
        let accent = whole.last().and_then(|last| {
            let mark = match last.c {
                '`' => '\u{300}',
                '´' => '\u{301}',
                'ˆ' | '^' => '\u{302}',
                '˜' | '~' => '\u{303}',
                '¯' => '\u{304}',
                '˘' => '\u{306}',
                '˙' => '\u{307}',
                '¨' => '\u{308}',
                '˚' => '\u{30A}',
                '˝' => '\u{30B}',
                'ˇ' => '\u{30C}',
                '¸' => '\u{327}',
                '˛' => '\u{328}',
                _ => return None,
            };
            let middle = f32::midpoint(last.start, last.end);
            let is_over = last.way == letter.way && letter.start < middle && middle < letter.end;
            let base = if letter.c == 'ı' { 'i' } else { letter.c };
            let composer = ComposingNormalizerBorrowed::new_nfc();
            let mut both = composer.normalize_iter([base, mark].into_iter());
            let one = both.next().filter(|_| both.next().is_none());
            one.filter(|_| is_over)
        });
        match (accent, whole.last_mut()) {
            (Some(c), Some(last)) => *last = Letter { c, ..*letter },
            _ => whole.push(*letter),
        }
    }
    whole
}

/// Letters beside each other on one line.
#[derive(Clone, Debug)]
struct Row {
    letters: Vec<Letter>,
    start: f32,
    end: f32,
    base: f32,
    size: f32,
    way: Way,
}

impl Row {
    fn new(letter: Letter) -> Self {
        let Letter {
            start,
            end,
            base,
            size,
            way,
            ..
        } = letter;
        Self {
            letters: vec![letter],
            start,
            end,
            base,
            size,
            way,
        }
    }

    /// Whether this has the same letters in the same places as a part of another one. Some programs draw texts twice to
    /// make them bold.
    fn is_copy_of(&self, other: &Self) -> bool {
        let near = 0.12 * self.size;
        let is_there = |own: &Letter| {
            let mut its = other.letters.iter();
            its.any(|its| its.c == own.c && (its.start - own.start).abs() < near)
        };
        self.way == other.way
            && (self.base - other.base).abs() < near
            && self.start > other.start - near
            && self.end < other.end + near
            && self.letters.iter().all(is_there)
    }

    fn top(&self) -> f32 {
        self.base - ABOVE * self.size
    }

    fn bottom(&self) -> f32 {
        self.base + BELOW * self.size
    }

    /// How much of the lower one of two lines is beside the other one, from 0 to 1.
    fn overlap(&self, other: &Self) -> f32 {
        let common = self.bottom().min(other.bottom()) - self.top().max(other.top());
        common / ((ABOVE + BELOW) * self.size.min(other.size))
    }

    /// Whether something that is beside this can belong to the same words. Small letters can be a bit higher or lower.
    fn goes_on_with(&self, other: &Self) -> bool {
        let size = self.size.max(other.size);
        let gap = (other.start - self.end).max(self.start - other.end);
        let is_moved = (self.base - other.base).abs() > 0.15 * size;
        let most = if is_moved { 0.4 } else { WIDEST_SPACE };
        self.way == other.way
            && self.overlap(other) >= 0.5
            && (-0.4 * size..=most * size).contains(&gap)
    }

    fn take(&mut self, other: Self) {
        let (own, its) = (self.letters.len() as f32, other.letters.len() as f32);
        if (its, other.size) > (own, self.size) {
            (self.base, self.size) = (other.base, other.size);
        }
        (self.start, self.end) = (self.start.min(other.start), self.end.max(other.end));
        self.letters.extend(other.letters);
    }

    /// Its letters from the start to the end, with spaces between words.
    fn spaced(&self) -> Vec<Letter> {
        let mut letters: Vec<Letter> = Vec::with_capacity(self.letters.len() + 8);
        let mut own = self.letters.clone();
        // What belongs to one letter stays behind it.
        own.sort_by(|a, b| a.start.total_cmp(&b.start));
        for letter in own {
            let last = letters.last().copied();
            if let Some(last) = last {
                let gap = letter.start - last.end;
                // Some programs draw letters twice to make them bold.
                let is_same = last.c == letter.c
                    && letter.c != ' '
                    && (letter.start - last.start).abs() < 0.12 * letter.size;
                if is_same || (letter.c == ' ' && last.c == ' ') {
                    continue;
                }
                let size = last.size.min(letter.size);
                let are_wide = [last.c, letter.c].map(char_width) == [2, 2];
                if last.c != ' ' && letter.c != ' ' && gap > LEAST_SPACE * size && !are_wide {
                    letters.push(Letter {
                        c: ' ',
                        start: last.end,
                        end: letter.start,
                        ..last
                    });
                }
            }
            letters.push(letter);
        }
        let is_space = |letter: &Letter| letter.c == ' ';
        letters
            .truncate(letters.len() - letters.iter().rev().take_while(|it| is_space(it)).count());
        letters.drain(..letters.iter().take_while(|it| is_space(it)).count());
        letters
    }

    fn text(&self) -> String {
        self.spaced().iter().map(|letter| letter.c).collect()
    }

    fn count(&self) -> usize {
        self.letters.iter().filter(|letter| letter.c != ' ').count()
    }
}

/// Puts letters together that follow each other in the file.
fn words(letters: &[Letter]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for letter in letters {
        let own = Row::new(*letter);
        match rows.last_mut() {
            Some(row) if is_mark(letter.c) => row.letters.push(*letter),
            Some(row) if row.goes_on_with(&own) && letter.start >= row.start => row.take(own),
            _ => rows.push(own),
        }
    }
    rows.retain(|row| row.count() > 0);
    rows
}

/// Puts the parts of a line together that are in different places of the file.
fn join_rows(mut rows: Vec<Row>) -> Vec<Row> {
    rows.sort_by(|a, b| {
        let order = (a.way, a.base).partial_cmp(&(b.way, b.base));
        order.unwrap_or(Ordering::Equal)
    });
    let mut joined: Vec<Row> = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        // Everything whose line is near this one.
        let first = &rows[index];
        let reach = first.base + 0.5 * first.size;
        let is_near = |row: &&Row| row.way == first.way && row.base <= reach;
        let count = rows[index..].iter().take_while(is_near).count();
        let mut near: Vec<Row> = rows[index..index + count].to_vec();
        near.sort_by(|a, b| a.start.total_cmp(&b.start));
        let first = joined.len();
        for row in near {
            match joined[first..].last_mut() {
                Some(last) if row.is_copy_of(last) => {}
                Some(last) if last.goes_on_with(&row) => last.take(row),
                _ => joined.push(row),
            }
        }
        index += count;
    }
    joined
}

/// The size that most letters have.
fn body_size(rows: &[Row]) -> f32 {
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for row in rows {
        *counts.entry((row.size * 4.0).round() as i32).or_default() += row.count();
    }
    let most = counts
        .into_iter()
        .max_by_key(|(size, count)| (*count, *size));
    most.map_or(1.0, |(size, _)| (size as f32 / 4.0).max(0.1))
}

/// A part of a page that is read from the top to the bottom.
struct Column(Vec<Row>);

/// Finds the columns of a page, and the order in which people read them.
fn in_order(rows: Vec<Row>, depth: usize) -> Vec<Column> {
    /// Nobody makes more columns in columns.
    const DEEPEST: usize = 4;
    let bands = bands(rows);
    let all = || bands.iter().flatten();
    let left = all().map(|row| row.start).fold(f32::MAX, f32::min);
    let right = all().map(|row| row.end).fold(f32::MIN, f32::max);
    let least = 0.9 * median(all().map(|row| row.size).collect());
    let mut columns: Vec<Column> = Vec::new();
    let mut plain: Vec<Row> = Vec::new();
    let mut start = 0;
    while start < bands.len() {
        // As many rows as there are with a common gap.
        let mut gaps = vec![(left, right)];
        let mut end = start;
        while end < bands.len() {
            let both = common(&gaps, &free(&bands[end], (left, right)), least);
            if both.is_empty() {
                break;
            }
            (gaps, end) = (both, end + 1);
        }
        let end = end.max(start + 1);
        let group = &bands[start..end];
        let gap = (depth < DEEPEST)
            .then(|| column_gap(group, &gaps))
            .flatten();
        match gap {
            Some(gap) => {
                if !plain.is_empty() {
                    columns.push(Column(std::mem::take(&mut plain)));
                }
                let rows = group.iter().flatten().cloned();
                let (one, other): (Vec<_>, Vec<_>) = rows.partition(|row| row.start < gap);
                columns.extend(in_order(one, depth + 1));
                columns.extend(in_order(other, depth + 1));
                start = end;
            }
            None => {
                // The next rows can still be in columns.
                plain.extend(bands[start].iter().cloned());
                start += 1;
            }
        }
    }
    if !plain.is_empty() {
        columns.push(Column(plain));
    }
    columns
}

/// The rows that are beside each other, from the top to the bottom, each from the left to the right.
fn bands(mut rows: Vec<Row>) -> Vec<Vec<Row>> {
    rows.sort_by(|a, b| a.base.total_cmp(&b.base));
    let mut bands: Vec<Vec<Row>> = Vec::new();
    for row in rows {
        match bands.last_mut() {
            Some(band) if band.iter().all(|other| other.overlap(&row) >= 0.5) => band.push(row),
            _ => bands.push(vec![row]),
        }
    }
    for band in &mut bands {
        band.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    bands
}

/// Where a band has nothing.
fn free(band: &[Row], (left, right): (f32, f32)) -> Vec<(f32, f32)> {
    let mut gaps = Vec::new();
    let mut at = left;
    for row in band {
        gaps.push((at, row.start));
        at = at.max(row.end);
    }
    gaps.push((at, right));
    gaps.retain(|(start, end)| start < end);
    gaps
}

/// The gaps that are in both lists and have some width.
fn common(one: &[(f32, f32)], other: &[(f32, f32)], least: f32) -> Vec<(f32, f32)> {
    let pairs = one.iter().flat_map(|a| other.iter().map(move |b| (a, b)));
    let both = pairs.map(|(a, b)| (a.0.max(b.0), a.1.min(b.1)));
    both.filter(|(start, end)| end - start >= least).collect()
}

/// The middle of a gap with a column of text on each side.
fn column_gap(group: &[Vec<Row>], gaps: &[(f32, f32)]) -> Option<f32> {
    let is_column = |rows: &[&Row]| {
        let count: usize = rows.iter().map(|row| row.count()).sum();
        rows.len() > 1 && count >= LEAST_COLUMN * rows.len()
    };
    let middles = gaps.iter().map(|(start, end)| f32::midpoint(*start, *end));
    let mut middles = middles.filter(|middle| {
        let rows = group.iter().flatten();
        let (one, other): (Vec<_>, Vec<_>) = rows.partition(|row| row.start < *middle);
        let columns = [&one, &other].into_iter().filter(|rows| is_column(rows));
        match columns.count() {
            2 => true,
            1 => !are_level(&one, &other),
            _ => false,
        }
    });
    middles.next()
}

/// Whether the rows of two columns are on the same lines, as those of a table are. A box beside a text has its own.
fn are_level(one: &[&Row], other: &[&Row]) -> bool {
    const FEWEST: usize = 4;
    let (few, many) = if one.len() < other.len() {
        (one, other)
    } else {
        (other, one)
    };
    let mut lines: Vec<f32> = many.iter().map(|row| row.base).collect();
    lines.sort_by(f32::total_cmp);
    let has_partner = |row: &&&Row| {
        let near = 0.1 * row.size;
        let next = lines.partition_point(|line| *line < row.base - near);
        lines.get(next).is_some_and(|line| *line <= row.base + near)
    };
    few.len() < FEWEST || few.iter().filter(has_partner).count() * 2 > few.len()
}

fn median(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

impl Column {
    /// Finds its paragraphs. What is beside each other in here is a table. `count` is the one of their rows so far.
    fn passages(self, count: &mut u32) -> Vec<(Kind, Vec<Row>)> {
        let left = self.0.iter().map(|row| row.start).fold(f32::MAX, f32::min);
        let right = self.0.iter().map(|row| row.end).fold(f32::MIN, f32::max);
        let steps = self.0.windows(2).filter_map(|pair| {
            let step = pair[1].base - pair[0].base;
            (0.5..WIDEST_STEP)
                .contains(&(step / pair[0].size))
                .then_some(step)
        });
        let step = median(steps.collect());
        let mut passages: Vec<(Kind, Vec<Row>)> = Vec::new();
        for mut band in bands(self.0) {
            if band.len() > 1 {
                *count += 1;
                let cells = band.into_iter().map(|row| (Kind::Cell(*count), vec![row]));
                passages.extend(cells);
                continue;
            }
            let Some(row) = band.pop() else { continue };
            match passages.last_mut() {
                Some((Kind::Text, rows)) if goes_on(rows, &row, (left, right), step) => {
                    rows.push(row);
                }
                _ => passages.push((Kind::Text, vec![row])),
            }
        }
        passages
    }
}

/// Whether a line belongs to the same paragraph as those above it.
fn goes_on(rows: &[Row], row: &Row, (left, right): (f32, f32), usual: f32) -> bool {
    let Some(last) = rows.last() else {
        return false;
    };
    let size = last.size.max(row.size);
    let step = row.base - last.base;
    let most = if usual > 0.0 { 1.3 * usual } else { 1.6 * size };
    let most = most.clamp(1.25 * size, WIDEST_STEP * size);
    if (last.size - row.size).abs() > 0.12 * size || step > most {
        return false;
    }
    let (text, next) = (last.text(), row.text());
    let is_hanging = rows.len() == 1 && starts_item(&text);
    let is_indented = row.start > last.start + 0.8 * size && !is_hanging;
    let is_short = last.end < right - 0.15 * (right - left);
    let is_end = text.ends_with(['.', ':', '!', '?', '。']) || step > 2.0 * size;
    !(is_indented || (is_short && is_end) || starts_item(&next) || is_entry(&text))
}

/// Whether a line is one of a table of contents: dots lead to the number of a page.
fn is_entry(text: &str) -> bool {
    const LEAST_DOTS: usize = 3;
    let name = text.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
    let is_dot = |c: &char| matches!(c, '.' | '…' | '·' | ' ');
    let dots = name.chars().rev().take_while(is_dot).filter(|c| *c != ' ');
    name.len() < text.len() && dots.count() >= LEAST_DOTS
}

/// Whether a line starts with what the items of lists start with, such as `•` or `12.`.
fn starts_item(text: &str) -> bool {
    let first = text.split(' ').next().unwrap_or("");
    let is_number = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    let inner = first.trim_matches(['(', ')', '[', ']', '.']);
    match first {
        "•" | "–" | "—" | "-" | "*" | "▪" | "◦" | "‣" | "·" | "●" | "○" | "■" => {
            true
        }
        _ => first != inner && inner.len() <= 3 && is_number(inner) && text.len() > first.len(),
    }
}

/// The words with hyphens that are in the middle of lines. At the end of a line, these have theirs for the same reason.
fn hyphened(passages: &[(Kind, Vec<Row>)]) -> HashSet<String> {
    let rows = passages.iter().flat_map(|(_, rows)| rows);
    let texts: Vec<_> = rows
        .map(Row::text)
        .filter(|text| text.contains('-'))
        .collect();
    let words = texts.iter().flat_map(|text| text.split(' '));
    words
        .map(plain_word)
        .filter(|word| word.contains('-'))
        .collect()
}

fn plain_word(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// Gives the letters of a paragraph their places for the viewer.
fn lines(rows: &[Row], width: f32, hyphened: &HashSet<String>) -> Vec<Line> {
    let unit = |place: f32| place / width * WIDTH;
    let mut lines: Vec<Line> = Vec::new();
    for row in rows {
        let letters = row.spaced();
        if letters.is_empty() {
            continue;
        }
        let text: String = letters.iter().map(|letter| letter.c).collect();
        let (mut start, mut is_split) = (LineStart::New, false);
        if let Some(last) = lines.last() {
            (start, is_split) = joint(&last.text, &text, hyphened);
        }
        if let Some(last) = lines.last_mut() {
            last.is_split = is_split;
        }
        let places = letters.iter().map(|letter| {
            let sign = if row.way.is_back { -1.0 } else { 1.0 };
            // Pages are often higher than wide.
            let share = if row.way.is_upright { COARSE } else { 1.0 };
            let unit = |place: f32| (unit(sign * place) / share).clamp(0.0, WIDTH) as u16;
            let ends = [letter.start, letter.end].map(unit);
            (ends[0].min(ends[1]), ends[0].max(ends[1]))
        });
        let (from, to) = match row.way.is_flipped {
            false => (row.top(), row.bottom()),
            true => (row.base - BELOW * row.size, row.base + ABOVE * row.size),
        };
        lines.push(Line {
            places: places.collect(),
            sides: (unit(from).max(0.0) as u32, unit(to).max(0.0) as u32),
            is_upright: row.way.is_upright,
            text,
            start,
            is_split: false,
        });
    }
    lines
}

/// What is between two lines of a paragraph, and whether the first one only has its hyphen because of its end.
fn joint(last: &str, next: &str, hyphened: &HashSet<String>) -> (LineStart, bool) {
    let ends = last.chars().next_back().zip(next.chars().next());
    let Some((end, first)) = ends else {
        return (LineStart::Wrapped, false);
    };
    if [end, first].map(char_width) == [2, 2] {
        return (LineStart::InWord, false);
    }
    let word = last.rsplit(' ').next().unwrap_or("");
    let has_letter = word.chars().rev().nth(1).is_some_and(char::is_alphanumeric);
    if !matches!(end, '-' | '\u{2010}' | '\u{AD}') || !has_letter {
        return (LineStart::Wrapped, false);
    }
    let whole = plain_word(&format!("{word}{}", next.split(' ').next().unwrap_or("")));
    let rest = next.split(' ').next().unwrap_or("");
    // As in `English-to-German`.
    let goes_on = rest.trim_end_matches('-').contains('-');
    let is_split = first.is_lowercase() && !goes_on && !hyphened.contains(&whole);
    (LineStart::InWord, is_split)
}

#[cfg(test)]
mod tests;
