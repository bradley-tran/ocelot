//! A PDF as the viewer knows it: its file, and the letters on its pages with their places. The pages themselves are
//! sharp pictures, which its process draws. See `pdf.rs` for that side.

use std::ops::Range;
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

/// A PDF that the user has opened.
pub struct Paper {
    pub name: String,
    pub bytes: Bytes,
    /// Nothing for the pages whose letters are still on their way.
    leaves: Arc<Vec<Option<Leaf>>>,
    /// The row where each page starts, in the drawing that the user sees.
    starts: Vec<usize>,
}

impl Paper {
    pub fn new(name: String, bytes: Bytes) -> Self {
        Self {
            name,
            bytes,
            leaves: Arc::default(),
            starts: Vec::new(),
        }
    }

    /// How many pages it has. This is not known before the first drawing.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// Learns where the pages are in a new drawing. Gives the row in it that shows the same as another row of the last
    /// one.
    pub fn follow(&mut self, old: &Painting, new: &Painting, row: usize) -> usize {
        let count = new.anchors.len();
        let starts = (1..=count).map_while(|page| new.anchors.get(&format!("{PAGE}{page}")));
        let starts: Vec<usize> = starts.copied().collect();
        let before = std::mem::replace(&mut self.starts, starts);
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

    /// The row where a page starts, by the end of an address such as `page=3&zoom=100`.
    pub fn row_of(&self, part: &str) -> Option<usize> {
        let mut parts = part.split('&');
        let page = parts.find_map(|part| part.strip_prefix(PAGE))?;
        let page = page.parse::<usize>().ok()?.clamp(1, self.len().max(1));
        self.starts.get(page - 1).copied()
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
