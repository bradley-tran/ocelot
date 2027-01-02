//! A PDF as the viewer knows it: its file, and the letters on its pages with their places. The pages themselves are
//! sharp pictures, which its process draws. See `pdf.rs` for that side.

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::cell_font::char_width;
use crate::grid::LineStart;
use crate::paint::Painting;

/// The width of a page in the units that places on it have. They are the same across and down.
pub const WIDTH: f32 = 65535.0;
/// How much larger the units are along a line that goes up or down.
pub const COARSE: f32 = 8.0;

/// The start of the name that the address of a page in the file ends with, as in `#page=3`.
pub const PAGE: &str = "page=";
/// The same for how far down something is on its page, from 0 to 1.
const PART: &str = "part=";

/// How large the user can see the pages, in percent of the width of the screen.
pub const ZOOMS: [u16; 11] = [50, 67, 80, 100, 125, 150, 200, 250, 300, 350, 400];
/// How many rows the pages can have together. More take long to pass on, and a lot of memory.
pub const MOST_ROWS: f64 = 1_000_000.0;
/// The one that a file has at first.
const NORMAL: u16 = 100;

/// All letters of one page, in the order in which people read them.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
pub struct Leaf {
    pub passages: Vec<Passage>,
}

/// A paragraph, a title or what is in one cell of a table.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
pub struct Passage {
    pub lines: Vec<Line>,
    /// What only the process of the PDF has to know.
    #[serde(skip)]
    pub kind: Kind,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Kind {
    #[default]
    Text,
    /// Has larger letters than most of the page. The number is the one of an HTML title.
    Title(u8),
    /// Belongs to the row of a table with this number.
    Cell(u32),
}

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    /// Where each of its characters starts and ends, along the line. See [`COARSE`] for lines that go up or down.
    pub places: Vec<(u16, u16)>,
    /// Where the line starts and ends in the other direction.
    pub sides: (u32, u32),
    /// Whether its characters stand on each other instead of beside each other.
    pub is_upright: bool,
    pub start: LineStart,
    /// Whether the last character is a hyphen that is only there because the line ends.
    pub is_split: bool,
}

impl Leaf {
    /// Whether this can be true. The process of the PDF could send anything.
    pub fn is_valid(&self) -> bool {
        let mut lines = self.passages.iter().flat_map(|passage| &passage.lines);
        lines.all(|line| {
            !line.text.is_empty()
                && line.text.chars().count() == line.places.len()
                && !line.text.chars().any(char::is_control)
                && line.places.iter().all(|(start, end)| start <= end)
                && line.sides.0 <= line.sides.1
        })
    }
}

/// A line in the table of contents.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    /// How many others it is in.
    pub depth: u8,
    /// The number of the page where it starts, beginning with zero.
    pub page: u32,
    /// How far down it is on that page, from 0 to 1.
    pub down: f32,
}

impl Chapter {
    pub fn is_valid(&self) -> bool {
        !self.title.chars().any(char::is_control) && (0.0..=1.0).contains(&self.down)
    }

    /// The end of an address that leads there.
    pub fn address(&self) -> String {
        address_of(self.page, self.down)
    }
}

/// The end of an address that leads to a place on a page.
fn address_of(page: u32, down: f32) -> String {
    match down {
        0.0 => format!("{PAGE}{}", page + 1),
        down => format!("{PAGE}{}&{PART}{down:.3}", page + 1),
    }
}

/// What people have written at one place of a page: a note, and the answers to it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Note {
    /// The number of its page, beginning with zero.
    pub page: u32,
    /// How far down it is on that page, from 0 to 1.
    pub down: f32,
    /// Everything that somebody has said there, which is at least one thing.
    pub said: Vec<Said>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Said {
    /// How many others this is an answer to.
    pub depth: u8,
    /// Who and when, if the file says so.
    pub author: String,
    pub time: String,
    pub text: String,
}

impl Note {
    pub fn is_valid(&self) -> bool {
        let is_plain = |text: &str| !text.chars().any(char::is_control);
        let is_right = |said: &Said| {
            is_plain(&said.author) && is_plain(&said.time) && said.text.split('\n').all(is_plain)
        };
        (0.0..=1.0).contains(&self.down) && !self.said.is_empty() && self.said.iter().all(is_right)
    }

    /// The end of an address that leads there.
    pub fn address(&self) -> String {
        address_of(self.page, self.down)
    }
}

impl Said {
    /// Who has said it and when, such as `Anna, 15 Mar 2024, 10:30`.
    pub fn head(&self) -> String {
        let name = match (self.author.is_empty(), self.depth) {
            (false, _) => &self.author,
            (true, 0) => "Note",
            (true, _) => "Answer",
        };
        match self.time.is_empty() {
            true => name.to_owned(),
            false => format!("{name}, {}", self.time),
        }
    }
}

/// A part of a page that has another color for a while. In cells of the drawing, which it does not have to fill.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    pub cols: (f32, f32),
    pub rows: (f32, f32),
}

impl Mark {
    /// The cells that it is in, by their rows. Those of which it only has a small part do not count.
    pub fn cells(&self) -> (Range<usize>, Range<usize>) {
        let range = |(start, end): (f32, f32)| {
            let first = (start + 0.3).floor().max(0.0);
            first as usize..(end - 0.3).ceil().max(first + 1.0) as usize
        };
        (range(self.rows), range(self.cols))
    }
}

/// Where a page is in the drawing.
#[derive(Clone, Copy, Debug)]
struct Spread {
    corner: (f32, f32),
    /// How many columns and rows the width of the page has.
    width: (f32, f32),
}

impl Spread {
    fn mark(&self, line: &Line, letters: Range<usize>) -> Option<Mark> {
        let places = line.places.get(letters)?;
        let along = places.iter().fold((u16::MAX, 0), |(start, end), place| {
            (start.min(place.0), end.max(place.1))
        });
        let along = (f32::from(along.0), f32::from(along.1));
        let sides = (line.sides.0 as f32, line.sides.1 as f32);
        let (across, down) = match line.is_upright {
            false => (along, sides),
            true => (sides, (along.0 * COARSE, along.1 * COARSE)),
        };
        let place = |(start, end): (f32, f32), corner: f32, width: f32| {
            (corner + start / WIDTH * width, corner + end / WIDTH * width)
        };
        Some(Mark {
            cols: place(across, self.corner.0, self.width.0),
            rows: place(down, self.corner.1, self.width.1),
        })
    }
}

/// A line of the file, by the numbers of its page, its passage, and itself in there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LineId {
    page: u32,
    passage: u32,
    line: u32,
}

/// The letters of a PDF and where they are in its drawing.
#[derive(Clone, Default)]
pub struct Letters {
    leaves: Arc<Vec<Option<Leaf>>>,
    spreads: Vec<Spread>,
}

impl Letters {
    /// Goes through all lines, with the number of their passage in the whole file.
    pub fn lines(&self) -> impl Iterator<Item = (usize, LineId, &Line)> {
        let pages = self.leaves.iter().enumerate();
        let passages = pages.flat_map(|(page, leaf)| {
            let passages = leaf.iter().flat_map(|leaf| &leaf.passages).enumerate();
            passages.map(move |(index, passage)| (page, index, passage))
        });
        passages
            .enumerate()
            .flat_map(|(number, (page, passage, its))| {
                its.lines.iter().enumerate().map(move |(line, its)| {
                    let id = LineId {
                        page: page as u32,
                        passage: passage as u32,
                        line: line as u32,
                    };
                    (number, id, its)
                })
            })
    }

    /// Where some letters of a line are.
    pub fn mark(&self, id: LineId, letters: Range<usize>) -> Option<Mark> {
        let leaf = self.leaves.get(id.page as usize)?.as_ref()?;
        let passage = leaf.passages.get(id.passage as usize)?;
        let line = passage.lines.get(id.line as usize)?;
        self.spreads.get(id.page as usize)?.mark(line, letters)
    }
}

/// How a character counts in a text: whether it is a mark that belongs to the one before it.
pub fn is_mark(c: char) -> bool {
    char_width(c) == 0
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Zoom {
    In,
    Out,
    Off,
}

/// How many columns of the pages are out of sight at the left and at the right.
pub fn out_of_sight(painting: &Painting) -> (usize, usize) {
    let sides = painting.prints.iter().map(|print| {
        let end = print.corner.0 + i64::from(print.size.0);
        (-print.corner.0, end - painting.grid.cols as i64)
    });
    let most = sides.fold((0, 0), |most, it| (most.0.max(it.0), most.1.max(it.1)));
    (most.0 as usize, most.1 as usize)
}

/// A PDF that the user has opened.
pub struct Paper {
    pub name: String,
    pub bytes: Bytes,
    /// Nothing for the pages whose letters are still on their way.
    leaves: Arc<Vec<Option<Leaf>>>,
    /// The row where each page starts, in the drawing that the user sees.
    starts: Vec<usize>,
    /// How many rows the drawing has.
    height: usize,
    /// The table of contents. Nothing as long as its process looks for one.
    pub chapters: Option<Rc<[Chapter]>>,
    /// The notes that are known so far, by the numbers of their pages.
    pub notes: BTreeMap<u32, Rc<[Note]>>,
    zoom: u16,
    /// What comes after the end of the file with what the user has filled in.
    more: Vec<u8>,
    /// How much of what the user has done its process has dealt with.
    pub filled: u32,
    /// How often something has been filled in, and how often that was so when the user has saved it.
    edition: usize,
    saved: usize,
}

impl Paper {
    pub fn new(name: String, bytes: Bytes) -> Self {
        Self {
            name,
            bytes,
            leaves: Arc::default(),
            starts: Vec::new(),
            height: 0,
            chapters: None,
            notes: BTreeMap::new(),
            zoom: NORMAL,
            more: Vec::new(),
            filled: 0,
            edition: 0,
            saved: 0,
        }
    }

    /// The file with everything that the user has filled in. The original is always at its start.
    pub fn content(&self) -> Vec<u8> {
        [&self.bytes[..], &self.more].concat()
    }

    /// What to call the file when it is saved.
    pub fn file_name(&self) -> String {
        if self.edition == 0 {
            return self.name.clone();
        }
        let end = self.name.len().saturating_sub(4);
        let stem = match self.name.get(end..) {
            Some(kind) if kind.eq_ignore_ascii_case(".pdf") => &self.name[..end],
            _ => &self.name,
        };
        format!("{stem}-filled.pdf")
    }

    /// Takes what the user has filled in since.
    pub fn fill_in(&mut self, more: Vec<u8>) {
        self.more = more;
        self.edition += 1;
    }

    pub fn edition(&self) -> usize {
        self.edition
    }

    /// Notes that the user has saved this edition.
    pub fn note_saved(&mut self, edition: usize) {
        self.saved = self.saved.max(edition);
    }

    /// Whether something would be lost if the file was closed now.
    pub fn is_unsaved(&self) -> bool {
        self.edition > self.saved
    }

    /// How many pages it has. This is not known before the first drawing.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// How large the user wants to see the pages, in percent.
    pub fn zoom(&self) -> u16 {
        self.zoom
    }

    /// Takes the next larger or smaller size, or the usual one. Tells whether it is another one than before.
    pub fn take_zoom(&mut self, zoom: Zoom) -> bool {
        let wanted = match zoom {
            Zoom::In => ZOOMS.into_iter().find(|it| *it > self.zoom),
            Zoom::Out => ZOOMS.into_iter().rfind(|it| *it < self.zoom),
            Zoom::Off => Some(NORMAL),
        };
        let wanted = wanted.unwrap_or(self.zoom);
        let height = self.height as f64 * f64::from(wanted) / f64::from(self.zoom);
        if wanted > self.zoom && height > MOST_ROWS {
            return false;
        }
        std::mem::replace(&mut self.zoom, wanted) != wanted
    }

    /// Learns where the pages are in a new drawing. Gives the row in it that is at the top of the screen if the other
    /// one is there in the last one. The screen has so many rows.
    pub fn follow(&mut self, old: &Painting, new: &Painting, top: usize, rows: usize) -> usize {
        // If the pages get larger, the middle of the screen stays where it is.
        let width = |painting: &Painting| painting.prints.first().map(|print| print.size.0);
        let is_same_screen = old.grid.cols == new.grid.cols && old.grid.height() > 0;
        let widths = width(old).zip(width(new));
        let middle = match widths {
            Some((old, new)) if is_same_screen && old != new => rows / 2,
            _ => 0,
        };
        let row = self.follow_row(old, new, top + middle);
        row.saturating_sub(middle)
    }

    fn follow_row(&mut self, old: &Painting, new: &Painting, row: usize) -> usize {
        let count = new.anchors.len();
        let starts = (1..=count).map_while(|page| new.anchors.get(&format!("{PAGE}{page}")));
        let starts: Vec<usize> = starts.copied().collect();
        let before = std::mem::replace(&mut self.starts, starts);
        self.height = new.grid.height();
        if self.leaves.len() != self.starts.len() {
            self.leaves = Arc::new(vec![None; self.starts.len()]);
        }
        let Some(page) = before.partition_point(|start| *start <= row).checked_sub(1) else {
            return row;
        };
        let rows = |starts: &[usize], height: usize| {
            let start = *starts.get(page)?;
            let end = starts.get(page + 1).copied().unwrap_or(height);
            Some(start..end.max(start + 1))
        };
        let was = rows(&before, old.grid.height());
        let now = rows(&self.starts, new.grid.height());
        was.zip(now).map_or(0, |(was, now)| {
            let share = (row - was.start) as f64 / was.len() as f64;
            now.start + (share * now.len() as f64).round() as usize
        })
    }

    /// Takes the letters of some pages.
    pub fn learn(&mut self, leaves: Vec<(u32, Leaf)>) {
        let own = Arc::make_mut(&mut self.leaves);
        for (page, leaf) in leaves {
            if let Some(place) = own.get_mut(page as usize) {
                *place = Some(leaf);
            }
        }
    }

    /// Whether the letters of all pages are there.
    pub fn is_read(&self) -> bool {
        self.leaves.iter().all(Option::is_some)
    }

    /// The number of the page that is in a row, starting with one.
    pub fn page_at(&self, row: usize) -> usize {
        self.starts.partition_point(|start| *start <= row).max(1)
    }

    /// The row where a page starts, or something on it, by the end of an address such as `page=3&zoom=100`.
    pub fn row_of(&self, part: &str) -> Option<usize> {
        let find = |name: &str| part.split('&').find_map(|part| part.strip_prefix(name));
        let page = find(PAGE)?.parse::<usize>().ok()?;
        let index = page.clamp(1, self.len().max(1)) - 1;
        let start = *self.starts.get(index)?;
        let end = self.starts.get(index + 1).copied().unwrap_or(self.height);
        let down = find(PART).and_then(|down| down.parse::<f32>().ok());
        let down = down.unwrap_or(0.0).clamp(0.0, 1.0);
        let rows = (down * end.saturating_sub(start) as f32) as usize;
        // A bit of what is above makes it easier to read.
        Some(start + rows.saturating_sub(1))
    }

    /// The last chapter that starts before a row. The numbers are those in the list.
    pub fn chapter_at(&self, row: usize) -> Option<usize> {
        let chapters = self.chapters.as_ref()?;
        let starts = |chapter: &Chapter| self.row_of(&chapter.address());
        chapters
            .iter()
            .rposition(|chapter| starts(chapter).is_some_and(|start| start <= row))
    }

    /// The letters with their places in a drawing that shows the pages as they are printed. A cell has the given size,
    /// in pixels.
    pub fn letters(&self, painting: &Painting, cell: (u16, u16)) -> Option<Letters> {
        if painting.prints.len() != self.leaves.len() {
            return None;
        }
        let ratio = f32::from(cell.0) / f32::from(cell.1.max(1));
        let spread = painting.prints.iter().map(|print| {
            let cols = print.size.0 as f32;
            Spread {
                corner: (print.corner.0 as f32, print.corner.1 as f32),
                width: (cols, cols * ratio),
            }
        });
        Some(Letters {
            leaves: self.leaves.clone(),
            spreads: spread.collect(),
        })
    }
}
