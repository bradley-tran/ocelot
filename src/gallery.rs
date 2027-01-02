//! The pictures that the terminal has got to draw itself.
//!
//! This is the graphics protocol of Kitty with its placeholders: the terminal gets the pixels of a picture and a
//! number for it. After that, ordinary cells with a certain letter stand for the parts of the picture. So these can
//! scroll and be covered like any others.

use std::fmt::Write;
use std::io::{Read, Write as _};
use std::ops::Range;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use rustc_hash::FxHashMap;

use crate::cell_font::{CELL_H, CELL_W};
use crate::grid::{Id, Rgb};
use crate::page::PageId;
use crate::paper::Mark;
use crate::prints::{Print, Tile, tile_of};
use crate::terminal::{self, Skills};
use crate::wash::Washes;

/// How many bytes of pictures the terminal gets to keep. Kitty allows 320 MB, and forgets some of them by itself
/// if there are more.
pub const MOST: usize = if cfg!(test) { 1 << 20 } else { 128 << 20 };
/// How many base64 letters a command can have.
const CHUNK: usize = 4096;
/// A page that has not answered after this time has forgotten about it.
const PATIENCE: Duration = Duration::from_secs(10);
/// A picture that can move has to stand still for this long. Sending each step would be slow, and for nothing.
const CALM: Duration = Duration::from_millis(250);
/// How many tiles are remembered that the terminal does not have.
const MOST_NOTES: usize = 4096;

/// The letter that stands for a part of a picture. No page can have this as text.
const PLACEHOLDER: char = '\u{10EEEE}';
/// The marks that stand for the numbers from zero on, in ranges with a first one and a count. This is the file
/// `rowcolumn-diacritics.txt` of Kitty.
const MARKS: [(u32, u32); 86] = [
    (0x305, 1),
    (0x30D, 2),
    (0x310, 1),
    (0x312, 1),
    (0x33D, 3),
    (0x346, 1),
    (0x34A, 3),
    (0x350, 3),
    (0x357, 1),
    (0x35B, 1),
    (0x363, 13),
    (0x483, 5),
    (0x592, 4),
    (0x597, 3),
    (0x59C, 6),
    (0x5A8, 2),
    (0x5AB, 2),
    (0x5AF, 1),
    (0x5C4, 1),
    (0x610, 8),
    (0x657, 5),
    (0x65D, 2),
    (0x6D6, 7),
    (0x6DF, 4),
    (0x6E4, 1),
    (0x6E7, 2),
    (0x6EB, 2),
    (0x730, 1),
    (0x732, 2),
    (0x735, 2),
    (0x73A, 1),
    (0x73D, 1),
    (0x73F, 3),
    (0x743, 1),
    (0x745, 1),
    (0x747, 1),
    (0x749, 2),
    (0x7EB, 7),
    (0x7F3, 1),
    (0x816, 4),
    (0x81B, 9),
    (0x825, 3),
    (0x829, 5),
    (0x951, 1),
    (0x953, 2),
    (0xF82, 2),
    (0xF86, 2),
    (0x135D, 3),
    (0x17DD, 1),
    (0x193A, 1),
    (0x1A17, 1),
    (0x1A75, 8),
    (0x1B6B, 1),
    (0x1B6D, 7),
    (0x1CD0, 3),
    (0x1CDA, 2),
    (0x1CE0, 1),
    (0x1DC0, 2),
    (0x1DC3, 7),
    (0x1DCB, 2),
    (0x1DD1, 22),
    (0x1DFE, 1),
    (0x20D0, 2),
    (0x20D4, 4),
    (0x20DB, 2),
    (0x20E1, 1),
    (0x20E7, 1),
    (0x20E9, 1),
    (0x20F0, 1),
    (0x2CEF, 3),
    (0x2DE0, 32),
    (0xA66F, 1),
    (0xA67C, 2),
    (0xA6F0, 2),
    (0xA8E0, 18),
    (0xAAB0, 1),
    (0xAAB2, 2),
    (0xAAB7, 2),
    (0xAABE, 2),
    (0xAAC1, 1),
    (0xFE20, 7),
    (0x10A0F, 1),
    (0x10A38, 1),
    (0x1D185, 5),
    (0x1D1AA, 4),
    (0x1D242, 3),
];

fn mark(number: u32) -> char {
    let mut left = number;
    for (first, count) in MARKS {
        if left < count {
            return char::from_u32(first + left).unwrap_or(' ');
        }
        left -= count;
    }
    // Tiles do not have as many columns.
    ' '
}

/// What a cell needs to show a part of a picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Seat {
    /// What the terminal knows the picture by.
    id: u32,
    col: u32,
    row: u32,
    /// How wide and high a cell is, in pixels.
    cell: (u16, u16),
    /// Whether the terminal can draw the picture behind letters.
    lays_behind: bool,
}

impl Seat {
    /// The text color that says which picture it is.
    pub fn color(self) -> Rgb {
        let [_, r, g, b] = self.id.to_be_bytes();
        [r, g, b]
    }

    /// Whether the terminal can show it in a cell that has a letter.
    pub fn can_lie_behind(self) -> bool {
        self.lays_behind
    }

    /// Writes the text of the cell. A terminal could also take the column from the cell to the left, but there can
    /// be something else.
    pub fn write(self, out: &mut String) {
        out.extend([PLACEHOLDER, mark(self.row), mark(self.col)]);
    }

    /// What a cell needs that is so many columns further to the right.
    pub fn after(self, cols: usize) -> Self {
        Self {
            col: self.col + cols as u32,
            ..self
        }
    }

    /// Has the terminal draw the picture between the background and the letters of some cells, from this one on.
    /// They are in the row where the cursor is. `row` is their row in the page.
    pub fn lie_behind(self, out: &mut String, cols: Range<usize>, row: usize) {
        let (width, height) = self.cell;
        let (x, y) = (self.col * u32::from(width), self.row * u32::from(height));
        let (id, count) = (self.id, cols.len());
        // No two of them on a screen have the same number.
        let number = (row as u32 & 0xFFFF) << 16 | (cols.start as u32 + 1) & 0xFFFF;
        let _ = write!(
            out,
            "\x1b[{}G\x1b_Ga=p,q=2,C=1,z={BEHIND_TEXTS},i={id},p={number},x={x},y={y},w={},h={height},c={count},r=1\x1b\\",
            cols.start + 1,
            count * usize::from(width),
        );
    }
}

/// How far behind everything else a picture is that lies behind texts.
const BEHIND_TEXTS: i32 = -1;

/// Takes away the pictures that lie behind texts. The terminal still has them.
pub fn clear_behind_texts() -> String {
    format!("\x1b_Ga=d,d=z,q=2,z={BEHIND_TEXTS}\x1b\\")
}

/// How far in front of everything else a marker is.
const OVER_TEXTS: i32 = 1;
/// What is added to the number of a marker that lies under everything else, see [`Hung::write_marker`].
const UNDERLAY: u32 = 1 << 20;
/// How many pixels a marker has. What is larger needs several.
const MARKER: (u32, u32) = (1024, 128);
/// How much of the color of a marker one sees, from 0 to 255.
const STRENGTH: u8 = 105;

/// Takes away all markers. The terminal still has their pixels.
pub fn clear_markers() -> String {
    format!("\x1b_Ga=d,d=z,q=2,z={OVER_TEXTS}\x1b\\")
}

/// Where the pictures of a page are that are on screen.
#[derive(Default)]
pub struct Hung {
    /// The markers that the terminal has, by their colors.
    markers: FxHashMap<Rgb, u32>,
    ids: FxHashMap<(Id, (u32, u32)), u32>,
    /// The pictures that the terminal has as a whole, with all of their frames.
    films: FxHashMap<Id, u32>,
    /// A video in front of everything else, with its columns and rows.
    screen: Option<(u32, (u32, u32))>,
    cell: (u16, u16),
    lays_behind: bool,
}

impl Hung {
    /// Without any picture. A cell has the given size, in pixels.
    pub fn new(cell: (u16, u16), skills: Skills) -> Self {
        Self {
            ids: FxHashMap::default(),
            films: FxHashMap::default(),
            markers: FxHashMap::default(),
            screen: None,
            cell,
            lays_behind: skills.lays_behind,
        }
    }

    /// Notes that the terminal has a marker.
    pub fn add_marker(&mut self, color: Rgb, id: u32) {
        self.markers.insert(color, id);
    }

    /// Has the terminal color a part of the screen, in cells, so that one still sees what is there. `count` is how many
    /// of them there are so far.
    ///
    /// Rio forgets as many pictures under the letters as there are markers over them: it writes where the markers are
    /// over its list of these pictures. They get the same markers as their first ones, so that nothing is lost.
    pub fn write_marker(&self, out: &mut String, place: Mark, color: Rgb, count: &mut u32) {
        let Some(id) = self.markers.get(&color) else {
            return;
        };
        let pixels = |(start, end): (f32, f32), cell: u16| {
            let place = |at: f32| (at.max(0.0) * f32::from(cell)).round() as u32;
            place(start)..place(end).max(place(start) + 1)
        };
        let (width, height) = (self.cell.0.max(1), self.cell.1.max(1));
        let cols = pixels(place.cols, width);
        let rows = pixels(place.rows, height);
        for y in rows.clone().step_by(MARKER.1 as usize) {
            for x in cols.clone().step_by(MARKER.0 as usize) {
                *count += 1;
                let (w, h) = ((cols.end - x).min(MARKER.0), (rows.end - y).min(MARKER.1));
                let (col, left) = (x / u32::from(width), x % u32::from(width));
                let (row, top) = (y / u32::from(height), y % u32::from(height));
                let _ = write!(out, "\x1b[{};{}H", row + 1, col + 1);
                let under = (!self.lays_behind).then_some((BEHIND_TEXTS, *count + UNDERLAY));
                for (height, number) in [(OVER_TEXTS, *count)].into_iter().chain(under) {
                    let _ = write!(
                        out,
                        "\x1b_Ga=p,q=2,C=1,z={height},i={id},p={number},w={w},h={h},X={left},Y={top}\x1b\\",
                    );
                }
            }
        }
    }

    /// Notes that the terminal has a tile of a picture, by the position of that in the list of the page.
    pub fn add(&mut self, print: Id, tile: (u32, u32), id: u32) {
        self.ids.insert((print, tile), id);
    }

    /// Notes that the terminal has all frames of a picture.
    pub fn add_film(&mut self, print: Id, id: u32) {
        self.films.insert(print, id);
    }

    /// Notes that a video is all that there is to see. It has so many columns and rows.
    pub fn fill_screen(&mut self, id: u32, cells: (u32, u32)) {
        self.screen = Some((id, cells));
    }

    /// The rows of the screen, if there is only a video on it.
    pub fn screen_rows(&self, cols: usize) -> Option<Vec<String>> {
        let (id, (width, height)) = self.screen?;
        let left = cols.saturating_sub(width as usize) / 2;
        let rows = (0..height).map(|row| {
            let seat = |col| self.seat_in(id, col, row);
            let [r, g, b] = seat(0).color();
            let blank = "\x1b[0;48;2;0;0;0m";
            let mut out = format!("{blank}{}\x1b[38;2;{r};{g};{b}m", " ".repeat(left));
            (0..width).for_each(|col| seat(col).write(&mut out));
            out.push_str("\x1b[K\x1b[0m");
            out
        });
        Some(rows.collect())
    }

    /// What to write for a column and row of a picture of this size, if the terminal has it.
    pub fn seat(&self, print: Id, size: (u32, u32), (col, row): (u32, u32)) -> Option<Seat> {
        if let Some(id) = self.films.get(&print) {
            return Some(self.seat_in(*id, col, row));
        }
        let (cols, rows) = tile_of(size);
        let id = *self.ids.get(&(print, (col / cols, row / rows)))?;
        Some(self.seat_in(id, col % cols, row % rows))
    }

    fn seat_in(&self, id: u32, col: u32, row: u32) -> Seat {
        let (cell, lays_behind) = (self.cell, self.lays_behind);
        Seat {
            id,
            col,
            row,
            cell,
            lays_behind,
        }
    }
}

mod films;

use films::Films;
pub use films::Mover;

/// What has become of a tile.
enum State {
    /// It is on screen, but could soon be something else.
    Fresh { since: Instant },
    /// The page has been asked for its pixels.
    Asked {
        at: Instant,
        size: (u32, u32),
        washes: Washes,
    },
    /// The page did not have it, in the given one of its drawings.
    Missing { drawing: usize },
    /// The terminal has it.
    Here {
        id: u32,
        weight: usize,
        /// When it was last on screen, in the count of [`Gallery::round`].
        seen: u64,
    },
}

type Name = (PageId, Tile);

/// Knows what the terminal has.
pub struct Gallery {
    skills: Skills,
    /// How wide and high a cell is in pixels. Nothing if the terminal does not draw pictures.
    cell: Option<(u16, u16)>,
    tiles: FxHashMap<Name, State>,
    films: Films,
    /// The pictures of one color that mark something in a PDF.
    markers: FxHashMap<Rgb, u32>,
    /// How many bytes of tiles the terminal has, and how many it can have.
    weight: usize,
    room: usize,
    last_id: u32,
    /// Counts how often something was shown.
    round: u64,
    /// What to tell the terminal before the next frame.
    news: String,
    pause: Option<Duration>,
    /// How many tiles have arrived.
    #[cfg(test)]
    arrived: usize,
}

impl Default for Gallery {
    /// The terminal draws no pictures until [`Gallery::open`].
    fn default() -> Self {
        Self {
            skills: Skills::KITTY,
            cell: None,
            tiles: FxHashMap::default(),
            films: Films::default(),
            markers: FxHashMap::default(),
            weight: 0,
            room: MOST,
            last_id: 0,
            round: 0,
            news: String::new(),
            pause: None,
            #[cfg(test)]
            arrived: 0,
        }
    }
}

impl Gallery {
    /// Starts to have the terminal draw pictures, if that says how large its cells are.
    pub fn open(&mut self, skills: Skills) {
        self.skills = skills;
        self.cell = terminal::cell_size();
    }

    pub fn skills(&self) -> Skills {
        self.skills
    }

    /// Finds out whether cells have another size now.
    pub fn measure(&mut self) {
        if self.cell.is_some() {
            self.cell = terminal::cell_size().or(self.cell);
        }
    }

    /// Has the terminal draw pictures without asking it about anything.
    #[cfg(test)]
    pub fn open_with(&mut self, cell: (u16, u16), skills: Skills) {
        (self.cell, self.skills) = (Some(cell), skills);
    }

    /// Lets the terminal keep so many bytes of pictures.
    #[cfg(test)]
    pub fn set_room(&mut self, room: usize) {
        self.room = room;
    }

    pub fn cell(&self) -> Option<(u16, u16)> {
        self.cell
    }

    /// How many pixels of the terminal there are for one of a page.
    pub fn density(&self) -> Option<f32> {
        // Pictures with more pixels only take longer to arrive.
        const MOST: f64 = 2.0;
        let (width, height) = self.cell?;
        let density = (f64::from(width) / CELL_W).max(f64::from(height) / CELL_H);
        Some(density.clamp(1.0, MOST) as f32)
    }

    /// Starts to look for what is on screen.
    pub fn start_round(&mut self) {
        self.round += 1;
        self.pause = None;
        if self.tiles.len() > MOST_NOTES {
            self.tiles.retain(|_, state| match state {
                State::Here { .. } => true,
                State::Asked { at, .. } => at.elapsed() < PATIENCE,
                State::Fresh { .. } | State::Missing { .. } => false,
            });
        }
        self.tidy_films();
    }

    /// The number of a tile of a picture that is on screen, if the terminal has it. If the page has to be asked for
    /// it, `is_wanted` gets true. `washes` are the colors that lie over it, and `drawing` says which drawing of the
    /// page this is about.
    pub fn find(
        &mut self,
        name: Name,
        print: &Print,
        washes: Washes,
        drawing: usize,
        is_wanted: &mut bool,
    ) -> Option<u32> {
        let round = self.round;
        match self.tiles.get_mut(&name) {
            Some(State::Here { id, seen, .. }) => {
                *seen = round;
                return Some(*id);
            }
            Some(State::Missing { drawing: last }) if *last == drawing => return None,
            _ => {}
        }
        let now = Instant::now();
        let mut earlier = self.earlier(name);
        let has_other_colors = earlier.is_some();
        if let (None, Some([key, _])) = (earlier, print.before) {
            earlier = self.earlier((name.0, Tile { key, ..name.1 }));
        }
        match self.tiles.get(&name) {
            Some(State::Asked { at, .. }) if at.elapsed() < PATIENCE => return earlier,
            Some(State::Fresh { since }) if since.elapsed() < CALM => {
                self.wait(CALM.saturating_sub(now - *since));
                return earlier;
            }
            // Colors can move as well, when something fades.
            None if print.is_lively || has_other_colors => {
                self.tiles.insert(name, State::Fresh { since: now });
                self.wait(CALM);
                return earlier;
            }
            _ => {}
        }
        // What does not fit at all stays as it is.
        let size = print.size;
        if name.1.weight(size) <= self.room {
            let asked = State::Asked {
                at: now,
                size,
                washes,
            };
            self.tiles.insert(name, asked);
            *is_wanted = true;
        }
        earlier
    }

    /// The same tile with other colors over it, as it was on screen last. This is better to look at than blocks
    /// while the new one is on its way.
    fn earlier(&mut self, (page, tile): Name) -> Option<u32> {
        let is_same = |(other, its): &Name| {
            *other == page
                && Tile {
                    wash: tile.wash,
                    ..*its
                } == tile
        };
        let same = self.tiles.iter_mut().filter(|(name, _)| is_same(name));
        let here = same.filter_map(|(_, state)| match state {
            State::Here { id, seen, .. } => Some((id, seen)),
            _ => None,
        });
        let (id, seen) = here.max_by_key(|(_, seen)| **seen)?;
        *seen = self.round;
        Some(*id)
    }

    fn wait(&mut self, time: Duration) {
        self.pause = Some(self.pause.map_or(time, |other| other.min(time)));
    }

    /// When to look again for what is on screen, although nothing may have changed.
    pub fn pause(&self) -> Option<Duration> {
        self.pause
    }

    /// Takes the pixels of a tile. The process of a page could send anything, so this only takes what was asked
    /// for. `drawing` is the one that the page shows now.
    pub fn take(&mut self, name: Name, mut pixels: Vec<u8>, drawing: usize) {
        let Some(State::Asked { size, washes, .. }) = self.tiles.get_mut(&name) else {
            return;
        };
        let (size, washes) = (*size, std::mem::take(washes));
        #[cfg(test)]
        {
            self.arrived += 1;
        }
        let weight = name.1.weight(size);
        let is_right = weight > 0 && pixels.len() == weight;
        if !is_right || !self.make_room(weight) {
            self.tiles.insert(name, State::Missing { drawing });
            return;
        }
        let (cols, rows) = name.1.cells(size);
        washes.color(&mut pixels, (cols.len(), rows.len()), name.1.cell);
        let id = self.next_id();
        let (width, height) = name.1.cell;
        let (cols, rows) = (cols.len(), rows.len());
        let (width, height) = (cols * usize::from(width), rows * usize::from(height));
        let keys = format!("a=T,U=1,q=2,f=32,i={id},s={width},v={height},c={cols},r={rows}");
        self.send(&keys, "", &pixels);
        self.weight += weight;
        let seen = self.round;
        self.tiles.insert(name, State::Here { id, weight, seen });
    }

    /// Has the terminal forget what was not on screen for the longest time, until there is enough room. Tells
    /// whether there is.
    fn make_room(&mut self, weight: usize) -> bool {
        if self.weight + weight <= self.room {
            return true;
        }
        let round = self.round;
        let here = self.tiles.iter().filter_map(|(name, state)| match state {
            State::Here { seen, .. } if *seen < round => Some((*seen, *name)),
            _ => None,
        });
        let mut old: Vec<_> = here.collect();
        old.sort_unstable_by_key(|(seen, _)| *seen);
        for (_, name) in old {
            if self.weight + weight <= self.room {
                break;
            }
            self.forget(name);
        }
        self.weight + weight <= self.room
    }

    fn forget(&mut self, name: Name) {
        if let Some(State::Here { id, weight, .. }) = self.tiles.remove(&name) {
            self.weight -= weight;
            self.news.push_str(&removal(id));
        }
    }

    /// Has the terminal make room for a video. All of it is black until there are frames. Gives the number that the
    /// terminal knows it by.
    pub fn open_screen(&mut self, (cols, rows): (u32, u32), (width, height): (u16, u16)) -> u32 {
        let id = self.next_id();
        let count = usize::from(width) * usize::from(height) * 3;
        let mut packer = ZlibEncoder::new(Vec::new(), Compression::fast());
        // Writing into memory cannot fail.
        let _ = std::io::copy(&mut std::io::repeat(0).take(count as u64), &mut packer);
        let pixels = packer.finish().unwrap_or_default();
        let keys = format!("a=T,U=1,q=2,f=24,o=z,i={id},s={width},v={height},c={cols},r={rows}");
        self.send(&keys, "", &pixels);
        id
    }

    /// The number of a picture that has nothing but a color that one can see through.
    pub fn marker(&mut self, color: Rgb) -> u32 {
        if let Some(id) = self.markers.get(&color) {
            return *id;
        }
        let id = self.next_id();
        let [r, g, b] = color;
        let (width, height) = MARKER;
        let pixels = [r, g, b, STRENGTH].repeat((width * height) as usize);
        let mut packer = ZlibEncoder::new(Vec::new(), Compression::fast());
        let _ = packer.write_all(&pixels);
        let pixels = packer.finish().unwrap_or_default();
        let keys = format!("a=t,q=2,f=32,o=z,i={id},s={width},v={height}");
        self.send(&keys, "", &pixels);
        self.markers.insert(color, id);
        id
    }

    pub fn close_screen(&mut self, id: u32) {
        self.news.push_str(&removal(id));
    }

    /// A number for a new picture. The color of a cell has room for 24 bits, and zero is no picture.
    fn next_id(&mut self) -> u32 {
        self.last_id = self.last_id % 0xFF_FFFF + 1;
        self.last_id
    }

    /// Writes the commands that give pixels to the terminal. Only the first one has the `keys`, but each has those
    /// in `every`. They ask it not to answer.
    fn send(&mut self, keys: &str, every: &str, pixels: &[u8]) {
        let text = BASE64.encode(pixels);
        let mut start = 0;
        while start < text.len() {
            let end = (start + CHUNK).min(text.len());
            let more = u8::from(end < text.len());
            let _ = write!(self.news, "\x1b_G{every}");
            if start == 0 {
                let _ = write!(self.news, "{keys},");
            }
            let _ = write!(self.news, "m={more};{}\x1b\\", &text[start..end]);
            start = end;
        }
    }

    /// What the terminal has to know before the next frame.
    pub fn take_news(&mut self) -> String {
        std::mem::take(&mut self.news)
    }

    #[cfg(test)]
    pub fn arrived(&self) -> usize {
        self.arrived
    }

    /// Whether a page still has to answer.
    #[cfg(test)]
    pub fn is_waiting(&self) -> bool {
        let mut states = self.tiles.values();
        states.any(|state| matches!(state, State::Asked { .. })) || self.films.are_waiting()
    }

    /// Has the terminal forget everything.
    pub fn close(&mut self) -> String {
        let names: Vec<_> = self.tiles.keys().copied().collect();
        for name in names {
            self.forget(name);
        }
        self.tiles.clear();
        self.forget_films();
        for (_, id) in std::mem::take(&mut self.markers) {
            self.news.push_str(&removal(id));
        }
        self.take_news()
    }
}

/// The number that a mark stands for.
#[cfg(test)]
pub fn number_of(letter: char) -> Option<u32> {
    (0..297).find(|number| mark(*number) == letter)
}

/// Removes a picture and its pixels.
fn removal(id: u32) -> String {
    format!("\x1b_Ga=d,d=I,q=2,i={id}\x1b\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: Print = Print {
        key: 1,
        corner: (0, 0),
        size: (4, 3),
        is_lively: false,
        is_dark: false,
        light: None,
        before: None,
        is_sheet: false,
        film: None,
        is_screen: false,
    };

    fn tile(key: u64) -> Tile {
        Tile {
            key,
            place: (0, 0),
            cell: (2, 5),
            wash: 0,
        }
    }

    fn ask(
        gallery: &mut Gallery,
        name: Name,
        print: &Print,
        drawing: usize,
    ) -> (Option<u32>, bool) {
        let mut is_wanted = false;
        let found = gallery.find(name, print, Washes::default(), drawing, &mut is_wanted);
        (found, is_wanted)
    }

    #[test]
    fn marks_stand_for_numbers() {
        let count: u32 = MARKS.iter().map(|(_, count)| count).sum();
        assert_eq!(count, 297);
        assert!(crate::prints::TILE.0 <= count && crate::prints::TILE.1 <= count);
        assert_eq!(
            [0, 1, 2, 296].map(mark),
            ['\u{305}', '\u{30D}', '\u{30E}', '\u{1D244}']
        );
        assert!(MARKS.is_sorted());
    }

    #[test]
    fn only_what_was_asked_for_gets_to_the_terminal() {
        let mut gallery = Gallery::default();
        let pixels = vec![7; 4 * 2 * 3 * 5 * 4];
        gallery.take((1, tile(1)), pixels.clone(), 1);
        assert_eq!(gallery.take_news(), "");
        assert_eq!(ask(&mut gallery, (1, tile(1)), &PICTURE, 1), (None, true));
        assert_eq!(ask(&mut gallery, (1, tile(1)), &PICTURE, 1), (None, false));
        // Another page cannot answer, and neither can one with the wrong number of pixels.
        gallery.take((2, tile(1)), pixels.clone(), 1);
        assert_eq!(gallery.take_news(), "");
        gallery.take((1, tile(1)), pixels[4..].to_vec(), 1);
        assert_eq!(gallery.take_news(), "");
        // The page gets another chance when it has changed.
        assert_eq!(ask(&mut gallery, (1, tile(1)), &PICTURE, 1), (None, false));
        assert_eq!(ask(&mut gallery, (1, tile(1)), &PICTURE, 2), (None, true));
        gallery.take((1, tile(1)), pixels.clone(), 2);
        let news = gallery.take_news();
        assert!(
            news.starts_with("\x1b_Ga=T,U=1,q=2,f=32,i=1,s=8,v=15,c=4,r=3,m=0;"),
            "{news:?}"
        );
        assert_eq!(
            ask(&mut gallery, (1, tile(1)), &PICTURE, 3),
            (Some(1), false)
        );
        assert_eq!(ask(&mut gallery, (2, tile(1)), &PICTURE, 3), (None, true));
        assert_eq!(gallery.close(), "\x1b_Ga=d,d=I,q=2,i=1\x1b\\");
    }

    #[test]
    fn pictures_with_impossible_sizes_are_left_out() {
        let mut gallery = Gallery::default();
        let most = (u32::MAX, u32::MAX);
        let huge = Print {
            size: most,
            ..PICTURE
        };
        let mut far = tile(1);
        far.cell = (200, 200);
        assert_eq!(ask(&mut gallery, (1, far), &huge, 1), (None, false));
        far.place = most;
        assert_eq!(ask(&mut gallery, (1, far), &huge, 1), (None, true));
        gallery.take((1, far), Vec::new(), 1);
        assert_eq!(gallery.take_news(), "");
    }

    #[test]
    fn what_moves_is_not_sent() {
        let mut gallery = Gallery::default();
        let lively = Print {
            is_lively: true,
            ..PICTURE
        };
        let start = Instant::now();
        for step in 0..3 {
            gallery.start_round();
            assert_eq!(
                ask(&mut gallery, (1, tile(step)), &lively, 1),
                (None, false)
            );
            assert_eq!(gallery.pause(), Some(CALM));
        }
        loop {
            gallery.start_round();
            let asked = ask(&mut gallery, (1, tile(2)), &lively, 1);
            if asked.1 {
                break;
            }
            std::thread::sleep(gallery.pause().unwrap());
        }
        assert!(start.elapsed() >= CALM);
        gallery.start_round();
        assert_eq!(gallery.pause(), None);
    }
}
