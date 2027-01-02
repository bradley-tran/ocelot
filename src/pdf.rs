//! Shows a PDF. This happens in the same kind of process as the scripts of a page, which can do nothing but talk to
//! Ocelot, because files from the web can be made to break the programs that read them.
//!
//! The drawing that it sends is only an empty place for each page. The pixels are worked out for what is on screen, as
//! for other sharp pictures. The letters follow on their own, because several of them can be in one cell.

mod changes;
mod fields;
mod letters;
mod links;
mod looks;
mod notes;
mod outline;
mod plain;
mod text;

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::ops::{Deref, DerefMut, Range};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use blitz_dom::NodeId;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{Context, InterpreterCache, InterpreterSettings, interpret_page};
use hayro::hayro_syntax::object::Dict;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf, PdfData};
use hayro::kurbo::{Affine, Rect};
use hayro::vello_cpu::color::palette::css::WHITE as PAPER;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings, render_into};
use resvg::tiny_skia::{IntSize, Pixmap as Look};

use crate::filters::Filter;
use crate::forms::{Choice, Control};
use crate::grid::{Grid, Rgb};
use crate::page::{guarded, lay_out_text};
use crate::paint::{Action, Area, Field, Ground, Painting, WHITE};
use crate::paper::{Leaf, MOST_ROWS, PAGE, ZOOMS};
use crate::prints::{Print, TILE, Tile};
use crate::sheets;
use crate::wire::{self, Extent, Focus, FromPage, Start, ToPage, View};
use changes::Book;
use fields::{Deed, Form, Input, Kind, Named, Press};
use links::{Goal, Guide, Link, Spot};
use notes::OnPage;
use text::Reader;

/// What is between two pages.
const DESK: Rgb = [200; 3];
/// How many rows are between two pages.
const GAP: usize = 1;
/// One step of the work may take this long. Then the file is broken, or there to keep the computer busy.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 20 });
/// After this time, what is known so far is shown or sent, and the rest follows.
const ROUND: Duration = Duration::from_millis(100);
/// The same for the first drawing with only the text, which looks better if it is complete.
const TEXT_ROUND: Duration = Duration::from_millis(400);
/// How many tiles are kept that nobody has asked for yet.
const MOST_READY: usize = 4;
/// After so many drawn tiles, what the library keeps for later is thrown away. It would grow without end.
const MOST_CACHED: usize = 200;
/// No page is drawn larger than this, in pixels.
const LARGEST: u32 = 1 << 24;
/// How wide a small copy of a page is that is only for finding out what is on it.
const SMALL: f64 = 500.0;
/// Pictures that are smaller than this in there are part of the page.
const SMALLEST_PHOTO: f64 = 12.0;
/// How many fields there can be on a page, so that each has a number of its own.
const MOST_FIELDS: u64 = 1 << 20;

/// Shows a file until Ocelot closes it.
pub fn run(
    mut start: Box<Start>,
    mut input: impl Read + Send + 'static,
    output: Box<dyn Write + Send>,
) -> Result<(), String> {
    let Some(paper) = start.paper.take() else {
        return Err("Ocelot did not send the file".into());
    };
    let (sender, inbox) = channel();
    let explain = |error: std::io::Error| format!("could not hear from Ocelot: {error}");
    let listen = move || {
        while let Ok(message) = wire::read(&mut input) {
            if sender.send(message).is_err() {
                break;
            }
        }
        // Nobody needs what is still being worked on.
        std::process::exit(0);
    };
    thread::Builder::new().spawn(listen).map_err(explain)?;
    let watch = Rc::new(Watch::start().map_err(explain)?);
    let desk = Desk {
        output: std::cell::RefCell::new(output),
    };
    let pdf = {
        let _work = watch.work();
        guarded(|| Pdf::new_with_password(paper.file, &paper.password))
    };
    if let Ok(Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected))) = pdf {
        desk.send(&FromPage::Locked);
        return Ok(());
    }
    let problem = match &pdf {
        Ok(Ok(pdf)) if pdf.pages().is_empty() => "it has no pages",
        Ok(Ok(_)) => "",
        Ok(Err(LoadPdfError::Decryption(_))) => {
            "it is encrypted in a way that Ocelot does not know"
        }
        Ok(Err(LoadPdfError::Invalid)) | Err(_) => "it is broken",
    };
    let (Ok(Ok(pdf)), "") = (pdf, problem) else {
        desk.send(&FromPage::Unfit(problem.into()));
        return Ok(());
    };
    let size = (start.cols, start.rows);
    let cell = paper.cell.filter(|cell| cell.0 > 0 && cell.1 > 0);
    let mut kept = Kept::new(&pdf, start, paper.password, cell, size, desk, watch);
    let mut pdf = pdf;
    // Whenever something is filled in, there is another file.
    while let Some((same, changed)) = Running::new(&pdf, kept).run(&inbox) {
        (kept, pdf) = (same, changed);
    }
    Ok(())
}

/// Ends the process if a step of its work takes too long. There is no other way to stop the library.
struct Watch {
    start: Instant,
    /// When the current step has begun, in milliseconds after the start. Zero if there is nothing to do.
    since: Arc<AtomicU64>,
}

struct Work<'a>(&'a AtomicU64);

impl Drop for Work<'_> {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

impl Watch {
    fn start() -> std::io::Result<Self> {
        let (start, since) = (Instant::now(), Arc::new(AtomicU64::new(0)));
        let seen = since.clone();
        thread::Builder::new().spawn(move || {
            loop {
                thread::sleep(PATIENCE / 8);
                let since = Duration::from_millis(seen.load(Ordering::Relaxed));
                if !since.is_zero() && start.elapsed().saturating_sub(since) > PATIENCE {
                    std::process::exit(3);
                }
            }
        })?;
        Ok(Self { start, since })
    }

    fn work(&self) -> Work<'_> {
        let now = self.start.elapsed().as_millis() as u64;
        self.since.store(now.max(1), Ordering::Relaxed);
        Work(&self.since)
    }
}

/// Sends what is ready.
struct Desk {
    output: std::cell::RefCell<Box<dyn Write + Send>>,
}

impl Desk {
    fn send(&self, message: &FromPage) {
        // If this fails, Ocelot is gone, and the process is about to end.
        let _ = wire::write(&mut *self.output.borrow_mut(), message);
    }
}

/// The text of a file, such as its title.
fn read_text(bytes: &[u8]) -> String {
    if let Some(wide) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units = wide.as_chunks::<2>().0.iter();
        let units: Vec<u16> = units.map(|pair| u16::from_be_bytes(*pair)).collect();
        return String::from_utf16_lossy(&units);
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|byte| char::from(*byte)).collect(),
    }
}

/// Where a page is in the drawing.
#[derive(Clone, Copy)]
struct Place {
    /// Its first column, if nothing is out of sight at the left.
    col: usize,
    row: usize,
    cols: usize,
    rows: usize,
    /// How many pixels there are for one unit of the page.
    scale: f64,
}

/// How to make a page dark.
#[derive(Clone)]
struct Dark {
    /// Whether the page is light, so that it changes.
    turns: bool,
    /// What does not change on it, in its own units.
    photos: Vec<Rect>,
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Change {
    Nothing,
    /// Other columns are on screen, but everything has the same pixels.
    Shifted,
    Zoomed,
}

/// What the user does to a field. The number of it says which page it is on, and where in the list of that.
#[derive(Clone)]
enum Act {
    Write(NodeId, String),
    Click(NodeId),
    Choose(NodeId, usize),
    Reset(Vec<Named>, bool),
    /// Not something of the user: draws what the file only has as a value.
    Show(Vec<Input>),
}

/// The file as it is now, and what the library knows about it.
struct Running<'a> {
    pdf: &'a Pdf,
    cache: RenderCache<'a>,
    guide: Guide<'a>,
    kept: Kept,
}

impl Deref for Running<'_> {
    type Target = Kept;

    fn deref(&self) -> &Kept {
        &self.kept
    }
}

impl DerefMut for Running<'_> {
    fn deref_mut(&mut self) -> &mut Kept {
        &mut self.kept
    }
}

/// Everything that stays when the file changes.
struct Kept {
    /// The file as it came, and the password for it.
    file: PdfData,
    password: String,
    start: Box<Start>,
    form: Option<Form>,
    /// The fields on the pages that it has looked at, with their places from the upper left corner.
    inputs: Vec<Vec<(Rect, Input)>>,
    /// What the user is typing at the moment, and in which field.
    typing: Option<(NodeId, String)>,
    /// What is still to do, in this order.
    due: VecDeque<Act>,
    /// The file after the last change, if nobody has looked at it yet.
    changed: Option<Pdf>,
    /// How much of what the user has done is in the last [`FromPage::Filled`].
    filled: u32,
    /// How often each page has changed.
    editions: Vec<u16>,
    desk: Desk,
    watch: Rc<Watch>,
    title: String,
    /// How wide and high a cell is, in pixels. Nothing if the terminal draws no pictures, so that there is only text.
    cell: Option<(u16, u16)>,
    cols: usize,
    rows: usize,
    /// How many tiles were drawn with the same cache.
    drawn: usize,
    /// Nothing for the pages that it has not looked at.
    links: Vec<Option<Vec<Link>>>,
    /// The notes on these pages.
    notes: Vec<OnPage>,
    leaves: Vec<Option<Leaf>>,
    /// Those that Ocelot does not have yet.
    unsent: Vec<u32>,
    /// How many of them to send at once.
    batch: usize,
    places: Vec<Place>,
    /// How large the user wants to see the pages, where 1 is as wide as the screen.
    zoom: f64,
    /// How many columns the widest page needs, and how many of them are out of sight at the left.
    widest: usize,
    left: usize,
    /// What the user has changed about that since the last drawing.
    change: Change,
    /// Counts the layouts, because a page can have other pixels in each of them.
    layout: u32,
    darks: HashMap<usize, Dark>,
    /// Tiles that are wanted, with the last one first.
    wanted: Vec<Tile>,
    /// Those that are probably wanted next.
    next: VecDeque<Tile>,
    ready: VecDeque<(Tile, Vec<u8>)>,
    top: usize,
    is_shown: bool,
    /// Whether the user wants to see only the text, and since when.
    wants_text: bool,
    asked_at: Instant,
    /// How many pages the last drawing with only the text had.
    written: usize,
    /// Whether the links of the last drawing with the pages are complete.
    has_links: bool,
    /// Whether Ocelot has the table of contents.
    has_chapters: bool,
    handled: Cell<u32>,
    is_settled: bool,
}

impl Kept {
    fn new(
        pdf: &Pdf,
        start: Box<Start>,
        password: String,
        cell: Option<(u16, u16)>,
        (cols, rows): (usize, usize),
        desk: Desk,
        watch: Rc<Watch>,
    ) -> Self {
        let count = pdf.pages().len();
        let title = pdf.metadata().title.as_deref().map(read_text);
        let form = {
            let _work = watch.work();
            guarded(|| read_form(pdf)).ok().flatten()
        };
        Self {
            file: pdf.data().clone(),
            password,
            start,
            form,
            inputs: vec![Vec::new(); count],
            typing: None,
            due: VecDeque::new(),
            changed: None,
            filled: 0,
            editions: vec![0; count],
            desk,
            watch,
            title: title.unwrap_or_default().trim().to_owned(),
            cell,
            cols: cols.max(1),
            rows: rows.max(1),
            drawn: 0,
            links: vec![None; count],
            notes: vec![OnPage::default(); count],
            leaves: vec![None; count],
            unsent: Vec::new(),
            batch: 4,
            places: Vec::new(),
            zoom: 1.0,
            widest: cols.max(1),
            left: 0,
            change: Change::Nothing,
            layout: 0,
            darks: HashMap::new(),
            wanted: Vec::new(),
            next: VecDeque::new(),
            ready: VecDeque::new(),
            top: 0,
            is_shown: true,
            wants_text: false,
            asked_at: Instant::now(),
            written: 0,
            has_links: false,
            has_chapters: false,
            handled: Cell::new(0),
            is_settled: false,
        }
    }
}

impl<'a> Running<'a> {
    fn new(pdf: &'a Pdf, kept: Kept) -> Self {
        Self {
            pdf,
            cache: RenderCache::new(),
            guide: Guide::new(pdf),
            kept,
        }
    }

    /// Does everything that Ocelot asks for, until that changes the file. Gives the new one then.
    fn run(mut self, inbox: &Receiver<ToPage>) -> Option<(Kept, Pdf)> {
        if self.places.is_empty() {
            self.lay_out();
        }
        if !self.is_text() {
            self.show_pages();
        }
        loop {
            if let Some(pdf) = self.changed.take() {
                self.drawn = 0;
                return Some((self.kept, pdf));
            }
            let message = match self.has_work() {
                true => match inbox.try_recv() {
                    Ok(message) => Some(message),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return None,
                },
                false => match inbox.recv() {
                    Ok(message) => Some(message),
                    Err(_) => return None,
                },
            };
            match message {
                Some(message) => self.handle(message),
                None => self.work(),
            }
        }
    }

    /// Whether the user sees only the text.
    fn is_text(&self) -> bool {
        self.wants_text || self.cell.is_none()
    }

    fn handle(&mut self, message: ToPage) {
        if message.is_input() {
            self.handled.set(self.handled.get().wrapping_add(1));
        }
        match message {
            ToPage::Develop(tile) => {
                self.wanted.retain(|other| *other != tile);
                self.wanted.push(tile);
            }
            ToPage::Resize { cols, rows } => {
                (self.cols, self.rows) = (cols.max(1), rows.max(1));
                self.show_again();
            }
            ToPage::Read(is_wanted) if is_wanted != self.wants_text => {
                self.wants_text = is_wanted;
                self.show_again();
            }
            ToPage::Zoom(percent) => {
                let most = f64::from(ZOOMS[ZOOMS.len() - 1]);
                self.zoom = f64::from(percent).clamp(ZOOMS[0].into(), most) / 100.0;
                self.change = Change::Zoomed;
            }
            ToPage::Shift(cols) => {
                let left = self.left.saturating_add_signed(cols as isize);
                let left = left.min(self.widest - self.cols);
                if left != self.left && self.change != Change::Zoomed {
                    self.change = Change::Shifted;
                }
                self.left = left;
            }
            ToPage::Scroll(row) => self.top = row,
            ToPage::Click(field) => self.click(field),
            ToPage::Type(typed) => self.take_text(typed.field, typed.text),
            ToPage::Leave(_) => self.finish_typing(),
            ToPage::Choose { select, option } => {
                self.finish_typing();
                let index = (option.as_u64() as usize).wrapping_sub(1);
                self.due.push_back(Act::Choose(select, index));
            }
            ToPage::Font(font) => {
                if let Some(form) = &mut self.form {
                    form.take_font(font.map(|font| (font.data, font.index)));
                }
            }
            ToPage::Shown(is_shown) => self.is_shown = is_shown,
            _ => {}
        }
    }

    /// Draws everything again, because its size or what the user wants has changed.
    fn show_again(&mut self) {
        self.is_settled = false;
        (self.asked_at, self.written) = (Instant::now(), 0);
        self.lay_out();
        if !self.is_text() {
            self.show_pages();
        }
    }

    fn has_work(&self) -> bool {
        self.can_act()
            || self.has_changed()
            || !self.wanted.is_empty()
            || (self.is_shown && !self.is_settled)
            || !self.next.is_empty()
    }

    /// Whether the user has to see the pages in another way. That makes no difference to the text.
    fn has_changed(&self) -> bool {
        self.change != Change::Nothing && !self.is_text()
    }

    /// Does the most important thing that is left, and not more than that.
    fn work(&mut self) {
        if self.can_act() {
            return self.act();
        }
        // The user can have done more than one thing in the meantime.
        if self.has_changed() {
            if self.change == Change::Zoomed {
                self.lay_out();
            }
            self.change = Change::Nothing;
            return self.show_pages();
        }
        if let Some(tile) = self.wanted.pop() {
            return self.answer(tile);
        }
        if let Some(tile) = self.next.pop_front() {
            if self.ready.iter().all(|(other, _)| *other != tile) {
                let pixels = self.pixels(tile);
                self.ready.push_back((tile, pixels));
                let rest = self.ready.len().saturating_sub(MOST_READY);
                self.ready.drain(..rest);
            }
            return;
        }
        if !self.is_shown || self.is_settled {
            return;
        }
        if !self.is_text() && !self.has_links {
            return self.show_pages();
        }
        if !self.has_chapters {
            self.has_chapters = true;
            let watch = self.watch.clone();
            let _work = watch.work();
            let chapters = guarded(|| outline::read(self.pdf, &mut self.guide));
            return self
                .desk
                .send(&FromPage::Chapters(chapters.unwrap_or_default()));
        }
        if let Some(page) = self.unread() {
            self.read(page);
            let count = self.leaves.iter().flatten().count();
            let is_slow = self.asked_at.elapsed() > TEXT_ROUND;
            // Each of these drawings has far more than the last one, or they would take longer than everything else.
            if self.is_text() && is_slow && count >= 4 * self.written.max(1) {
                self.show_text();
            }
            return;
        }
        self.send_leaves();
        if self.is_text() && self.written < self.leaves.len() {
            self.show_text();
        }
        self.is_settled = true;
        self.desk.send(&FromPage::Settled(0));
    }

    /// The page whose text is needed next: what is on screen comes first, but a drawing with only the text begins at
    /// the start.
    fn unread(&self) -> Option<usize> {
        let first = match self.is_text() {
            true => 0,
            false => self
                .places
                .partition_point(|place| place.row <= self.top)
                .saturating_sub(1),
        };
        let count = self.leaves.len();
        let mut pages = (first..count).chain(0..first);
        pages.find(|page| self.leaves[*page].is_none())
    }

    /// Finds the letters of a page.
    fn read(&mut self, page: usize) {
        let watch = self.watch.clone();
        let work = watch.work();
        let found = guarded(|| {
            let (reader, width) = look_through(&self.pdf.pages()[page]);
            reader.leaf(width as f32)
        });
        drop(work);
        self.leaves[page] = Some(found.unwrap_or_default());
        self.unsent.push(page as u32);
        if self.unsent.len() >= self.batch {
            self.send_leaves();
            // The viewer puts all letters in order again each time.
            self.batch *= 2;
        }
    }

    fn send_leaves(&mut self) {
        let pages = std::mem::take(&mut self.unsent);
        let leaves = pages.into_iter().filter_map(|page| {
            let leaf = self.leaves.get(page as usize)?.clone()?;
            Some((page, leaf))
        });
        let leaves: Vec<_> = leaves.collect();
        if !leaves.is_empty() {
            self.desk.send(&FromPage::Leaves(leaves));
        }
    }

    /// Gives each page its place. They are as wide as the screen, but those that are wider than high fit in it. The
    /// user can have all of them larger or smaller than that.
    fn lay_out(&mut self) {
        let Some((cell_width, cell_height)) = self.cell else {
            return;
        };
        let (cell_width, cell_height) = (f64::from(cell_width), f64::from(cell_height));
        let mut row = 0;
        let before = self.widest as f64;
        self.places.clear();
        for page in self.pdf.pages().iter() {
            let (width, height) = page.render_dimensions();
            let (width, height) = (f64::from(width).max(1.0), f64::from(height).max(1.0));
            let ratio = height / width;
            let rows = |cols: usize| cols as f64 * cell_width * ratio / cell_height;
            let mut cols = self.cols;
            if ratio < 1.0 && rows(cols) > self.rows as f64 {
                let most = self.rows as f64 * cell_height / ratio / cell_width;
                cols = (most as usize).clamp(1, self.cols);
            }
            let cols = ((cols as f64 * self.zoom).round() as usize).max(1);
            let high = (rows(cols).round() as usize).max(1);
            self.places.push(Place {
                col: 0,
                row,
                cols,
                rows: high.min(LARGEST as usize / cell_height as usize),
                scale: cols as f64 * cell_width / width,
            });
            row += high + GAP;
        }
        // The viewer does not ask for this, unless it is too quick to know how long the last size was.
        if row as f64 > MOST_ROWS && self.zoom > 1.0 {
            self.zoom = (self.zoom * MOST_ROWS / row as f64 * 0.99).max(1.0);
            return self.lay_out();
        }
        let widest = self.places.iter().map(|place| place.cols).max();
        self.widest = widest.unwrap_or(0).max(self.cols);
        let widest = self.widest;
        for place in &mut self.places {
            place.col = (widest - place.cols) / 2;
        }
        // What is in the middle of the screen stays there.
        let half = self.cols as f64 / 2.0;
        let middle = (self.left as f64 + half) / before.max(1.0) * self.widest as f64;
        self.left = ((middle - half).round().max(0.0) as usize).min(self.widest - self.cols);
        self.layout = self.layout.wrapping_add(1);
        self.next.clear();
        self.ready.clear();
    }

    /// What stands for a page in this layout, in its own colors or in dark ones.
    fn key(&self, page: usize, is_dark: bool) -> u64 {
        self.key_of(page, self.editions[page], is_dark)
    }

    fn key_of(&self, page: usize, edition: u16, is_dark: bool) -> u64 {
        let layout = u64::from(self.layout) & 0xFF_FFFF;
        layout << 40 | u64::from(edition) << 24 | (page as u64) << 1 | u64::from(is_dark)
    }

    /// Sends the places of all pages. If it takes long to find the links, this does not wait for all of them.
    fn show_pages(&mut self) {
        let begun = Instant::now();
        for page in 0..self.links.len() {
            self.look_around(page);
            if begun.elapsed() > ROUND {
                break;
            }
        }
        let was_drawn = std::mem::replace(
            &mut self.kept.has_links,
            self.kept.links.iter().all(Option::is_some),
        );
        if self.has_links && !was_drawn {
            self.check_form();
        }
        // The first one comes soon, and after that only the whole.
        if self.has_links || !was_drawn {
            let painting = self.pages();
            self.send_view(painting, Extent::Whole);
        }
    }

    /// Finds the links and notes of a page, if nobody has done that yet.
    fn look_around(&mut self, index: usize) {
        if self.links[index].is_some() {
            return;
        }
        let watch = self.watch.clone();
        let _work = watch.work();
        let page = &self.pdf.pages()[index];
        let links = guarded(|| self.guide.links(page));
        self.links[index] = Some(links.unwrap_or_default());
        self.notes[index] = guarded(|| notes::read(page, index)).unwrap_or_default();
        self.inputs[index] = guarded(|| self.inputs_on(index)).unwrap_or_default();
        let notes = self.notes[index].notes.iter();
        let notes: Vec<_> = notes.map(|(_, note)| note.clone()).collect();
        if !notes.is_empty() {
            self.desk.send(&FromPage::Notes(index as u32, notes));
        }
    }

    fn pages(&mut self) -> Painting {
        let height = self.places.last().map_or(0, |place| place.row + place.rows);
        let mut grid = Grid::new(self.cols, height, DESK);
        let (mut prints, mut actions, mut fields) = (Vec::new(), Vec::new(), Vec::new());
        let mut anchors = HashMap::new();
        for (index, place) in self.places.iter().enumerate() {
            let col = place.col as i64 - self.left as i64;
            let on_screen = |col: i64| col.clamp(0, self.cols as i64) as usize;
            grid.put_sheet(
                on_screen(col)..on_screen(col + place.cols as i64),
                place.row..place.row + place.rows,
                index as u32,
            );
            prints.push(Print {
                key: self.key(index, false),
                corner: (col, place.row as i64),
                size: (place.cols as u32, place.rows as u32),
                is_lively: false,
                is_dark: false,
                light: Some(self.key(index, true)),
                before: self.editions[index].checked_sub(1).map(|edition| {
                    [false, true].map(|is_dark| self.key_of(index, edition, is_dark))
                }),
                is_sheet: true,
                film: None,
                is_screen: false,
            });
            anchors.insert(format!("{PAGE}{}", index + 1), place.row);
            for (number, at) in self.notes[index].places().enumerate() {
                let (cols, rows) = self.cells(place, &at);
                // Links in a text that somebody has marked still work.
                grid.set_action(cols, rows, actions.len() as u32);
                actions.push(Action::Read(index as u32, number as u32));
            }
            for (number, (at, input)) in self.inputs[index].iter().enumerate() {
                let number = index as u64 * MOST_FIELDS + number as u64 + 1;
                let id = NodeId::from_u64(number);
                if input.is_read_only {
                    continue;
                }
                let (cols, rows) = self.cells(place, at);
                grid.set_action(cols.clone(), rows.clone(), actions.len() as u32);
                actions.push(Action::Use(id));
                let field = self.field(id, input, on_screen(cols.start)..on_screen(cols.end), rows);
                fields.extend(field);
            }
            let mut last: Option<&Goal> = None;
            for link in self.links[index].iter().flatten() {
                let address = plain::address(&link.goal);
                if let Goal::Spot(spot) = &link.goal {
                    anchors.insert(
                        address.trim_start_matches('#').to_owned(),
                        self.row_of(spot),
                    );
                }
                // A link that goes on in the next line is still the same.
                if last != Some(&link.goal) {
                    actions.push(Action::Open {
                        address,
                        window: String::new(),
                    });
                }
                last = Some(&link.goal);
                let (cols, rows) = self.cells(place, &link.place);
                grid.set_action(cols, rows, actions.len() as u32 - 1);
            }
        }
        if let Some((name, row)) = self.named_part() {
            anchors.insert(name, row);
        }
        let mut painting = Painting::plain(grid);
        painting.prints = prints;
        painting.actions = actions;
        painting.anchors = anchors;
        painting.fields = fields;
        painting
    }

    /// A field as Ocelot knows those of other pages. Nothing if one can only click it.
    fn field(
        &self,
        id: NodeId,
        input: &Input,
        cols: Range<usize>,
        rows: Range<i64>,
    ) -> Option<Field> {
        if self.form.as_ref().is_none_or(|form| form.problem.is_some()) || cols.is_empty() {
            return None;
        }
        let (control, longest) = match &input.kind {
            Kind::Text {
                has_lines,
                is_secret,
                longest,
                ..
            } => {
                let control = Control::Text {
                    multiline: *has_lines,
                    masked: *is_secret,
                };
                (control, *longest)
            }
            Kind::Menu { .. } => (Control::Select, None),
            Kind::Check | Kind::Radio | Kind::Button(_) => return None,
        };
        let (choices, takes_several) = match &input.kind {
            Kind::Menu {
                choices, several, ..
            } => {
                let choices = choices
                    .iter()
                    .enumerate()
                    .map(|(index, (_, label))| Choice {
                        id: NodeId::from_u64(index as u64 + 1),
                        label: label.chars().filter(|c| !c.is_control()).collect(),
                    });
                (choices.collect(), *several)
            }
            _ => (Vec::new(), false),
        };
        let typed = self.typing.as_ref().filter(|(field, _)| *field == id);
        let chosen = input.chosen.iter();
        Some(Field {
            id,
            area: Area {
                cols,
                rows: rows.start as usize..rows.end as usize,
            },
            control,
            is_usable: true,
            text: typed.map_or_else(|| input.text.clone(), |(_, text)| text.clone()),
            choices,
            chosen: chosen
                .map(|index| NodeId::from_u64(*index as u64 + 1))
                .collect(),
            takes_several,
            longest,
        })
    }

    /// Finds a field by its number.
    fn input(&self, field: NodeId) -> Option<&Input> {
        let number = field.as_u64().checked_sub(1)?;
        let page = self.inputs.get((number / MOST_FIELDS) as usize)?;
        page.get((number % MOST_FIELDS) as usize)
            .map(|(_, input)| input)
    }

    fn say(&self, text: &str) {
        self.desk.send(&FromPage::Say(text.to_owned()));
    }

    /// Tells the user if they can see a form that nobody can fill in, and shows what the file only has as a value.
    fn check_form(&mut self) {
        let inputs = self.inputs.iter().flatten().map(|(_, input)| input);
        let unseen = Form::without_look(inputs);
        if !unseen.is_empty() {
            self.due.push_back(Act::Show(unseen));
        }
        if self.form.as_ref().is_some_and(Form::is_foreign) {
            self.say("This form is in an old format that only Adobe's programs know (XFA)");
        }
    }

    fn click(&mut self, field: NodeId) {
        self.finish_typing();
        let Some(form) = &self.form else { return };
        if let Some(problem) = form.problem {
            return self.say(problem);
        }
        let Some(input) = self.input(field) else {
            return;
        };
        match input.kind.clone() {
            Kind::Check | Kind::Radio => self.due.push_back(Act::Click(field)),
            Kind::Button(Press::Reset(named, are_others)) => {
                self.due.push_back(Act::Reset(named, are_others));
            }
            Kind::Button(Press::Unable(reason)) => self.say(reason),
            Kind::Text { .. } | Kind::Menu { .. } => self.ask_for_font(field, String::new()),
        }
    }

    /// Keeps what the user is typing. This only gets into the file when they are done with the field.
    fn take_text(&mut self, field: NodeId, text: String) {
        if self
            .typing
            .as_ref()
            .is_some_and(|(other, _)| *other != field)
        {
            self.finish_typing();
        }
        if self.input(field).is_some() {
            self.ask_for_font(field, text.clone());
            self.typing = Some((field, text));
        }
    }

    fn finish_typing(&mut self) {
        let Some((field, text)) = self.typing.take() else {
            return;
        };
        if self.input(field).is_some_and(|input| input.text != text) {
            self.due.push_back(Act::Write(field, text));
        }
    }

    /// Has Ocelot look for a font before it is needed.
    fn ask_for_font(&mut self, field: NodeId, text: String) {
        let Some(input) = self.input(field).cloned() else {
            return;
        };
        let Kept { form, desk, .. } = &mut self.kept;
        if let Some(form) = form {
            form.ask(&Deed::Write(input, text), |wish| {
                desk.send(&FromPage::Font(wish))
            });
        }
    }

    /// Whether there is something to do for a form, or to say about it.
    fn can_act(&self) -> bool {
        let waits = self.form.as_ref().is_some_and(Form::waits);
        match self.due.is_empty() {
            true => self.filled != self.handled.get(),
            false => !waits,
        }
    }

    /// What is to do, for the form as it is now.
    fn deed(&self, act: Act) -> Option<Deed> {
        Some(match act {
            Act::Write(field, text) => Deed::Write(self.input(field)?.clone(), text),
            Act::Click(field) => Deed::Click(self.input(field)?.clone()),
            Act::Choose(field, index) => Deed::Choose(self.input(field)?.clone(), index),
            Act::Reset(named, are_others) => Deed::Reset(named, are_others),
            Act::Show(inputs) => Deed::Show(inputs),
        })
    }

    /// Does the next thing to the form, and tells Ocelot what has become of it.
    fn act(&mut self) {
        let Some(act) = self.due.front().cloned() else {
            let handled = self.handled.get();
            self.filled = handled;
            return self.desk.send(&FromPage::Filled {
                handled,
                is_changed: false,
                more: Vec::new(),
            });
        };
        let deed = self.deed(act);
        let watch = self.watch.clone();
        let Kept {
            form,
            desk,
            due,
            file,
            password,
            ..
        } = &mut self.kept;
        let (Some(form), Some(deed)) = (form, deed) else {
            due.pop_front();
            return;
        };
        if form.ask(&deed, |wish| desk.send(&FromPage::Font(wish))) {
            return;
        }
        due.pop_front();
        let _work = watch.work();
        let before = form.book().copy();
        let file: &[u8] = file.as_ref();
        let done = guarded(|| {
            let done = form.perform(&deed);
            let more = form.book().write(file)?;
            let whole = [file, &more].concat();
            let pdf = Pdf::new_with_password(whole, password);
            let pdf = pdf.map_err(|error| error.to_string())?;
            match pdf.pages().len() == self.pdf.pages().len() && form.agrees(pdf.xref(), &deed) {
                true => Ok((done, more, pdf)),
                false => Err("the file would be broken".to_owned()),
            }
        });
        let (done, more, pdf) = match done.unwrap_or_else(|_| Err("it is broken".into())) {
            Ok(done) => done,
            Err(reason) => {
                form.book().go_back(before);
                return self.say(&format!("Ocelot could not fill this in: {reason}"));
            }
        };
        if !matches!(deed, Deed::Show(_)) {
            self.kept.desk.send(&FromPage::Filled {
                // The rest is for the next one.
                handled: self.kept.filled,
                is_changed: true,
                more,
            });
        }
        if !done.warnings.is_empty() {
            self.kept
                .desk
                .send(&FromPage::Say(done.warnings.join(". ")));
        }
        for page in 0..self.kept.inputs.len() {
            if self.kept.inputs[page]
                .iter()
                .any(|(_, input)| done.has(input))
            {
                self.reread(page);
            }
        }
        self.changed = Some(pdf);
    }

    /// Forgets what a page was like before something has changed on it.
    fn reread(&mut self, page: usize) {
        self.inputs[page] = self.inputs_on(page);
        self.editions[page] = self.editions[page].wrapping_add(1);
        self.leaves[page] = None;
        (self.is_settled, self.written) = (false, 0);
        self.ready.clear();
        self.next.clear();
    }

    fn inputs_on(&self, page: usize) -> Vec<(Rect, Input)> {
        let Some(form) = &self.form else {
            return Vec::new();
        };
        let upright = self.pdf.pages()[page].initial_transform(true).to_kurbo();
        let inputs = form.inputs(page).into_iter().map(|input| {
            let [x0, y0, x1, y1] = input.corners;
            let place = Rect::from_points((x0, y0), (x1, y1));
            (upright.transform_rect_bbox(place), input)
        });
        inputs.collect()
    }

    /// The cells of a page that are in a place on it.
    fn cells(&self, place: &Place, on_page: &Rect) -> (Range<i64>, Range<i64>) {
        let (width, height) = self.cell.unwrap_or((1, 1));
        let range = |from: f64, to: f64, cell: u16, most: usize, start: i64| {
            let in_cells = |it: f64| it * place.scale / f64::from(cell);
            let (from, to) = (in_cells(from), in_cells(to));
            let first = (from + 0.3).floor().clamp(0.0, most as f64 - 1.0);
            let end = (to - 0.3).ceil().clamp(first + 1.0, most as f64);
            (start + first as i64)..(start + end as i64)
        };
        (
            range(
                on_page.x0,
                on_page.x1,
                width,
                place.cols,
                place.col as i64 - self.left as i64,
            ),
            range(on_page.y0, on_page.y1, height, place.rows, place.row as i64),
        )
    }

    fn row_of(&self, spot: &Spot) -> usize {
        let Some(place) = self.places.get(spot.page) else {
            return 0;
        };
        let height = f64::from(self.cell.map_or(1, |cell| cell.1));
        let down = spot.down.unwrap_or(0.0) * place.scale / height;
        // A bit of what is above makes it easier to read.
        place.row
            + (down.floor() as usize)
                .saturating_sub(1)
                .min(place.rows - 1)
    }

    /// The place that the address of the file names at its end.
    fn named_part(&mut self) -> Option<(String, usize)> {
        let (_, part) = self.kept.start.url.split_once('#')?;
        let name = part.strip_prefix("nameddest=").unwrap_or(part);
        let name = crate::address::percent_decode(name);
        let spot = guarded(|| self.guide.named(&name)).ok().flatten()?;
        Some((part.to_owned(), self.row_of(&spot)))
    }

    /// Sends the text that is known so far as a drawing of its own.
    fn show_text(&mut self) {
        let count = self.leaves.iter().take_while(|leaf| leaf.is_some()).count();
        (0..count).for_each(|page| self.look_around(page));
        self.written = count;
        let known = self.leaves[..count].iter().flatten();
        let has_text = known.clone().any(|leaf| !leaf.passages.is_empty())
            || self.notes[..count].iter().any(|its| !its.notes.is_empty());
        if !has_text {
            if count < self.leaves.len() {
                return;
            }
            // Ocelot says so, and the user still sees the pages if there is a way to show them.
            match self.cell {
                Some(_) => {
                    let painting = self.pages();
                    self.send_view(painting, Extent::NoArticle);
                }
                None => {
                    let text = "<p>The pages of this PDF are only pictures, without any text.";
                    let painting = self.drawn_text(text.into());
                    self.send_view(painting, Extent::NoArticle);
                }
            }
            return;
        }
        let around = self.links.iter().zip(&self.notes);
        let sheets = known.zip(around).zip(self.pdf.pages().iter());
        let sheets = sheets.map(|((leaf, (links, notes)), page)| plain::Sheet {
            leaf,
            links: links.as_deref().unwrap_or_default(),
            notes: notes.notes.iter().map(|(_, note)| note).collect(),
            width: page.render_dimensions().0.into(),
        });
        let html = plain::write(sheets, &self.title);
        let painting = self.drawn_text(html);
        let extent = match self.wants_text {
            true => Extent::Article,
            false => Extent::Whole,
        };
        self.send_view(painting, extent);
    }

    fn drawn_text(&self, html: String) -> Result<Painting, String> {
        // This takes long for thousands of pages, but it always ends.
        let ground = Ground {
            color: self.start.background,
            is_dark: self.start.is_ground_dark,
            ..Ground::white(self.cols, false)
        };
        guarded(|| lay_out_text(html, self.rows, ground))
    }

    fn send_view(&self, painting: impl IntoPainting, extent: Extent) {
        let painting = painting.into_painting(self.cols);
        self.desk.send(&FromPage::View(Box::new(View {
            title: self.title.clone(),
            painting,
            focus: Focus::Same,
            scroll: None,
            handled: self.handled.get(),
            scrolls: 0,
            extent,
        })));
    }

    /// Sends the pixels of a tile, and finds out which ones may be needed after it.
    fn answer(&mut self, tile: Tile) {
        if self.cell.is_some() && self.cell != Some(tile.cell) && tile.cell.0 > 0 && tile.cell.1 > 0
        {
            // The letters of the terminal have another size now.
            self.cell = Some(tile.cell);
            self.show_again();
        }
        let ready = self.ready.iter().position(|(other, _)| *other == tile);
        let pixels = match ready.and_then(|index| self.ready.remove(index)) {
            Some((_, pixels)) => pixels,
            None => self.pixels(tile),
        };
        self.desk.send(&FromPage::Developed { tile, pixels });
        self.next = self.near(tile).into();
    }

    /// The page and its colors that a tile is from.
    fn page_of(&self, tile: &Tile) -> Option<(usize, bool)> {
        let (page, is_dark) = ((tile.key as usize & 0xFF_FFFF) >> 1, tile.key & 1 == 1);
        let is_right = page < self.places.len() && tile.key == self.key(page, is_dark);
        (is_right && self.cell == Some(tile.cell)).then_some((page, is_dark))
    }

    /// The tiles below another one and above it.
    fn near(&self, tile: Tile) -> Vec<Tile> {
        let Some((page, is_dark)) = self.page_of(&tile) else {
            return Vec::new();
        };
        let last = |page: usize| {
            let rows = self.places[page].rows as u32;
            rows.div_ceil(TILE.1).saturating_sub(1)
        };
        let at = |page: usize, row: u32| Tile {
            key: self.key(page, is_dark),
            place: (tile.place.0, row),
            wash: 0,
            ..tile
        };
        let row = tile.place.1;
        let after = match row < last(page) {
            true => Some(at(page, row + 1)),
            false => (page + 1 < self.places.len()).then(|| at(page + 1, 0)),
        };
        let before = match row.checked_sub(1) {
            Some(row) => Some(at(page, row)),
            None => page.checked_sub(1).map(|page| at(page, last(page))),
        };
        after.into_iter().chain(before).collect()
    }

    /// The pixels of a tile, with four bytes for each. None if there is no such tile any more.
    fn pixels(&mut self, tile: Tile) -> Vec<u8> {
        let Some((page, is_dark)) = self.page_of(&tile) else {
            return Vec::new();
        };
        self.look_around(page);
        let place = self.places[page];
        let (cols, rows) = tile.cells((place.cols as u32, place.rows as u32));
        let on_side = |cells: &Range<u32>, cell: u16| {
            let cell = u32::from(cell);
            (cells.start * cell, cells.len() as u32 * cell)
        };
        let ((left, width), (top, height)) =
            (on_side(&cols, tile.cell.0), on_side(&rows, tile.cell.1));
        let sides = u16::try_from(width).ok().zip(u16::try_from(height).ok());
        let Some(size) = sides.filter(|(width, height)| *width > 0 && *height > 0) else {
            return Vec::new();
        };
        let dark = is_dark.then(|| self.dark(page));
        let corner = (f64::from(left), f64::from(top));
        let drawn = {
            let _work = self.watch.work();
            guarded(|| self.draw(page, place.scale, corner, size))
        };
        self.drawn += 1;
        if self.drawn >= MOST_CACHED || drawn.is_err() {
            (self.cache, self.drawn) = (RenderCache::new(), 0);
        }
        // A page that cannot be drawn stays empty.
        let all = usize::from(size.0) * usize::from(size.1) * 4;
        let mut pixels = drawn.unwrap_or_else(|_| vec![255; all]);
        if let Some(dark) = dark.filter(|dark| dark.turns) {
            let on_tile = |photo: &Rect| {
                let scaled = Affine::translate((-corner.0, -corner.1)) * Affine::scale(place.scale);
                scaled.transform_rect_bbox(*photo)
            };
            let photos: Vec<_> = dark.photos.iter().map(on_tile).collect();
            turn(&mut pixels, usize::from(size.0), &photos);
        }
        pixels
    }

    /// Draws a part of a page on white paper.
    fn draw(
        &self,
        index: usize,
        scale: f64,
        corner: (f64, f64),
        (width, height): (u16, u16),
    ) -> Vec<u8> {
        let page: &'a Page<'a> = &self.pdf.pages()[index];
        let transform = Affine::translate((-corner.0, -corner.1))
            * Affine::scale(scale)
            * page.initial_transform(true).to_kurbo();
        let mut context = RenderContext::new(width, height);
        let settings = InterpreterSettings::default();
        let how = RenderSettings::default();
        render_into(page, &self.cache, &settings, &how, &mut context, transform);
        let scaled = Affine::translate((-corner.0, -corner.1)) * Affine::scale(scale);
        self.notes[index].draw(&mut context, scaled);
        context.flush();
        let mut pixmap = Pixmap::new(width, height);
        let clear = RasterizerSettings {
            target_init: TargetInit::Clear(PAPER),
            ..RasterizerSettings::default()
        };
        context.render_with(&mut pixmap, &mut Resources::default(), clear);
        // The paper is opaque, so nothing is multiplied by alpha.
        pixmap.data_as_u8_slice().to_vec()
    }

    /// Finds out what happens to a page that is made dark.
    fn dark(&mut self, index: usize) -> Dark {
        if let Some(dark) = self.darks.get(&index) {
            return dark.clone();
        }
        let found = {
            let _work = self.watch.work();
            guarded(|| self.look_at(index)).ok().flatten()
        };
        let dark = found.unwrap_or(Dark {
            turns: true,
            photos: Vec::new(),
        });
        self.darks.insert(index, dark.clone());
        dark
    }

    fn look_at(&self, index: usize) -> Option<Dark> {
        let (width, height) = self.pdf.pages()[index].render_dimensions();
        let (width, height) = (f64::from(width).max(1.0), f64::from(height).max(1.0));
        let scale = (SMALL / width).min(4.0 * SMALL / height);
        let size = (
            (width * scale).ceil() as u16,
            (height * scale).ceil() as u16,
        );
        let pixels = self.draw(index, scale, (0.0, 0.0), size);
        let size = (usize::from(size.0), usize::from(size.1));
        let (reader, _) = look_through(&self.pdf.pages()[index]);
        let whole = Rect::new(0.0, 0.0, width, height);
        let mut photos: Vec<Rect> = Vec::new();
        for picture in reader.pictures {
            let place = picture.intersect(whole);
            let shown = Affine::scale(scale).transform_rect_bbox(place);
            if shown.width() < SMALLEST_PHOTO || shown.height() < SMALLEST_PHOTO {
                continue;
            }
            let part = cut(&pixels, size, &shown)?;
            let is_scan = place.area() > 0.8 * whole.area() && lightness(part.data()) > 0.6;
            if !is_scan && !sheets::is_sheet(&part, WHITE, false) {
                photos.push(place);
            }
        }
        let scaled: Vec<_> = photos
            .iter()
            .map(|it| Affine::scale(scale).transform_rect_bbox(*it))
            .collect();
        let rest: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(at, _)| !is_in(&scaled, at % size.0, at / size.0))
            .flat_map(|(_, pixel)| *pixel)
            .collect();
        Some(Dark {
            turns: lightness(&rest) > 0.5,
            photos,
        })
    }
}

/// The form of a file. Most have none.
fn read_form(pdf: &Pdf) -> Option<Form> {
    let xref = pdf.xref();
    let root: Dict<'_> = xref.get(xref.root_id())?;
    if !root.contains_key("AcroForm") {
        return None;
    }
    let pages = pdf.pages().iter().map(|page| page.raw().obj_id());
    Form::read(Book::new(xref), pages.collect())
}

/// Notes where the letters and pictures of a page are, in its own units. Also gives its width.
fn look_through(page: &Page) -> (Reader, f64) {
    let (width, height) = page.render_dimensions();
    let (width, height) = (f64::from(width), f64::from(height));
    let cache = InterpreterCache::new();
    let transform = page.initial_transform(true).to_kurbo();
    let area = Rect::new(0.0, 0.0, width, height);
    let settings = InterpreterSettings::default();
    let mut context = Context::new(transform, area, &cache, page.xref(), settings);
    let mut reader = Reader::default();
    interpret_page(page, &mut context, &mut reader);
    (reader, width)
}

trait IntoPainting {
    fn into_painting(self, cols: usize) -> Painting;
}

impl IntoPainting for Painting {
    fn into_painting(self, _: usize) -> Painting {
        self
    }
}

impl IntoPainting for Result<Painting, String> {
    fn into_painting(self, cols: usize) -> Painting {
        self.unwrap_or_else(|_| Painting::empty(cols))
    }
}

/// How light some pixels are, from 0 to 1.
fn lightness(pixels: &[u8]) -> f32 {
    let pixels = pixels.as_chunks::<4>().0;
    let sum: f64 = pixels
        .iter()
        .map(|[r, g, b, _]| 0.299 * f64::from(*r) + 0.587 * f64::from(*g) + 0.114 * f64::from(*b))
        .sum();
    match pixels.len() {
        0 => 1.0,
        count => (sum / count as f64 / 255.0) as f32,
    }
}

/// A part of a picture.
fn cut(pixels: &[u8], (width, height): (usize, usize), place: &Rect) -> Option<Look> {
    let (left, right) = (
        place.x0.floor() as usize,
        (place.x1.ceil() as usize).min(width),
    );
    let (top, bottom) = (
        place.y0.floor() as usize,
        (place.y1.ceil() as usize).min(height),
    );
    let rows =
        (top..bottom).map(|row| &pixels[(row * width + left) * 4..(row * width + right) * 4]);
    let part: Vec<u8> = rows.flatten().copied().collect();
    let size = IntSize::from_wh(
        right.checked_sub(left)? as u32,
        bottom.checked_sub(top)? as u32,
    )?;
    Look::from_vec(part, size)
}

fn is_in(places: &[Rect], col: usize, row: usize) -> bool {
    let (x, y) = (col as f64 + 0.5, row as f64 + 0.5);
    let is_in = |place: &Rect| place.x0 <= x && x < place.x1 && place.y0 <= y && y < place.y1;
    places.iter().any(is_in)
}

/// Makes light pixels dark and the other way around, except for those of photos.
fn turn(pixels: &mut [u8], width: usize, photos: &[Rect]) {
    let filter = Filter::default().turned();
    // Most of a page is white, and the edges of black letters are gray. Few other colors come only once in a row.
    let grays: [Rgb; 256] = std::array::from_fn(|gray| filter.rgb([gray as u8; 3]));
    let (mut last, mut known) = ([0; 3], grays[0]);
    for (at, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if !photos.is_empty() && is_in(photos, at % width, at / width) {
            continue;
        }
        let [red, green, blue, alpha] = *pixel;
        let color = [red, green, blue];
        let [red, green, blue] = if red == green && green == blue {
            grays[usize::from(red)]
        } else {
            if color != last {
                (last, known) = (color, filter.rgb(color));
            }
            known
        };
        *pixel = [red, green, blue, alpha];
    }
}

#[cfg(test)]
pub mod tests;
