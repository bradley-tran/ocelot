//! The interactive browser.

use std::cell::RefCell;
use std::fmt::Write;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::time::{Instant, sleep, sleep_until};
use url::{Position, Url};

use crate::address;
use crate::external::{self, Exports};
use crate::grid::Spot;
use crate::page::{Loader, Page};
use crate::prompt::Prompt;
use crate::screen::{Screen, fit, width};

const KEYS: &str = "f:link  i:image  o:open  H:back  q:quit";
/// How long a page waits for images before it is shown without them.
const IMAGE_PATIENCE: Duration = Duration::from_millis(500);
/// How often a page is laid out again while images arrive.
const REFRESH: Duration = Duration::from_millis(700);
/// Letters for link labels, with the ones that are easiest to reach first.
const HINT_LETTERS: &[u8] = b"sadfjklewcmpgh";
/// Pages further than this from the current one in the history are loaded again when visited,
/// because a laid-out page takes a lot of memory.
const KEPT_PAGES: usize = 5;

pub struct Viewer {
    loader: Loader,
    history: Vec<Entry>,
    /// Position in the history. The history is empty until the first page has loaded.
    current: usize,
    mode: Mode,
    loading: Option<Loading>,
    /// An image on its way to another program.
    export: Option<Work<()>>,
    exports: Rc<RefCell<Exports>>,
    message: Option<String>,
    cols: usize,
    /// Rows for the page. The status bar takes one more.
    rows: usize,
}

struct Entry {
    url: Url,
    /// Shared by neighbouring entries that show different parts of the same page.
    page: Option<Rc<RefCell<Page>>>,
    scroll: usize,
}

enum Mode {
    Normal,
    Hints {
        kind: Hint,
        hints: Vec<(String, Spot)>,
        typed: String,
    },
    Address(Prompt),
}

struct Loading {
    url: Url,
    target: Target,
    page: Work<Page>,
}

type Work<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;

/// What the letters on screen point to.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hint {
    Link,
    Image,
}

/// Where a page goes in the history once it has loaded.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    New,
    Existing(usize),
}

#[derive(PartialEq, Debug)]
enum Flow {
    Continue,
    Quit,
}

/// Runs the browser until the user quits. Without an address it starts by asking for one.
pub async fn run(url: Option<Url>) -> Result<(), String> {
    let explain = |error: io::Error| format!("the terminal is not usable: {error}");
    let (cols, rows) = crossterm::terminal::size().map_err(explain)?;
    let screen = Screen::enter().map_err(explain)?;
    let mut events = read_events();
    let mut viewer = Viewer::new(cols, rows);
    match url {
        Some(url) => viewer.load(url, Target::New),
        None => viewer.mode = Mode::Address(Prompt::default()),
    }
    let mut refresh_at = Instant::now();
    loop {
        screen.show(&viewer.frame()).map_err(explain)?;
        let page = viewer.changing_page();
        tokio::select! {
            event = events.recv() => {
                // Handle everything that is waiting before drawing again, so that holding a key
                // or dragging the window's edge does not fall behind.
                let mut event = Some(event.ok_or("the terminal was closed")?);
                while let Some(next) = event {
                    if viewer.event(next) == Flow::Quit {
                        return Ok(());
                    }
                    event = events.try_recv().ok();
                }
                viewer.fit_page();
            }
            result = finished(viewer.loading.as_mut().map(|loading| &mut loading.page)) => {
                viewer.loaded(result);
                refresh_at = Instant::now() + REFRESH;
            }
            result = finished(viewer.export.as_mut()) => {
                viewer.export = None;
                viewer.message = result.err();
            }
            () = late_images(page, refresh_at) => {
                viewer.refresh();
                refresh_at = Instant::now() + REFRESH;
            }
        }
    }
}

/// Waits for something to finish, or forever if there is nothing.
async fn finished<T>(work: Option<&mut Work<T>>) -> Result<T, String> {
    match work {
        Some(work) => work.as_mut().await,
        None => std::future::pending().await,
    }
}

/// Waits until a page has images to add, but not before the given time.
async fn late_images(page: Option<Rc<RefCell<Page>>>, not_before: Instant) {
    let Some(page) = page else {
        return std::future::pending().await;
    };
    sleep_until(not_before).await;
    loop {
        // Look at this first, because the last image can arrive in between.
        let is_waiting = page.borrow().is_waiting();
        if page.borrow().is_stale() {
            return;
        }
        if !is_waiting {
            return std::future::pending().await;
        }
        sleep(Duration::from_millis(50)).await;
    }
}

fn read_events() -> UnboundedReceiver<Event> {
    let (sender, receiver) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        while let Ok(event) = event::read() {
            if sender.send(event).is_err() {
                break;
            }
        }
    });
    receiver
}

impl Viewer {
    fn new(cols: u16, rows: u16) -> Self {
        let mut viewer = Self {
            loader: Loader::new(),
            history: Vec::new(),
            current: 0,
            mode: Mode::Normal,
            loading: None,
            export: None,
            exports: Rc::default(),
            message: None,
            cols: 0,
            rows: 0,
        };
        viewer.resize(cols, rows);
        viewer
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.cols = usize::from(cols).max(1);
        self.rows = usize::from(rows).saturating_sub(1).max(1);
    }

    fn event(&mut self, event: Event) -> Flow {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => return self.key(key),
            Event::Paste(text) => {
                if let Mode::Address(prompt) = &mut self.mode {
                    prompt.insert(&text);
                }
            }
            Event::Resize(cols, rows) => {
                self.resize(cols, rows);
                // The labels no longer match what is on screen.
                if let Mode::Hints { .. } = self.mode {
                    self.mode = Mode::Normal;
                }
            }
            _ => {}
        }
        Flow::Continue
    }

    fn key(&mut self, key: KeyEvent) -> Flow {
        self.message = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Flow::Quit;
        }
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => return self.normal_key(key),
            Mode::Hints { kind, hints, typed } => self.hint_key(key, kind, hints, typed),
            Mode::Address(prompt) => self.address_key(key, prompt),
        }
        Flow::Continue
    }

    fn normal_key(&mut self, key: KeyEvent) -> Flow {
        let page = self.rows.saturating_sub(2).max(1) as isize;
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('q') => return Flow::Quit,
            KeyCode::Esc => (self.loading, self.export) = (None, None),
            KeyCode::Char('j') | KeyCode::Down => self.scroll_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_by(-1),
            KeyCode::Char('d') => self.scroll_by(self.rows as isize / 2),
            KeyCode::Char('u') => self.scroll_by(self.rows as isize / -2),
            KeyCode::Char(' ') | KeyCode::PageDown => self.scroll_by(page),
            KeyCode::Char('b') | KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.scroll_to(0),
            KeyCode::Char('G') | KeyCode::End => self.scroll_to(usize::MAX),
            KeyCode::Char('H') | KeyCode::Backspace => self.go(-1),
            KeyCode::Char('L') => self.go(1),
            KeyCode::Left if alt => self.go(-1),
            KeyCode::Right if alt => self.go(1),
            KeyCode::Char('r') if !control => {
                if let Some(entry) = self.history.get(self.current) {
                    self.load(entry.url.clone(), Target::Existing(self.current));
                }
            }
            KeyCode::Char('o') => self.mode = Mode::Address(Prompt::default()),
            KeyCode::Char('O') => {
                let url = self
                    .history
                    .get(self.current)
                    .map(|entry| entry.url.to_string());
                self.mode = Mode::Address(Prompt::new(url.unwrap_or_default()));
            }
            KeyCode::Char('f') => self.show_hints(Hint::Link),
            KeyCode::Char('i') => self.show_hints(Hint::Image),
            _ => {}
        }
        Flow::Continue
    }

    fn address_key(&mut self, key: KeyEvent, mut prompt: Prompt) {
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Enter => match address::parse(prompt.text()) {
                Ok(url) => return self.open(url),
                Err(message) => self.message = Some(message),
            },
            _ => prompt.key(key),
        }
        self.mode = Mode::Address(prompt);
    }

    fn show_hints(&mut self, kind: Hint) {
        let Some(entry) = self.history.get(self.current) else {
            return;
        };
        let Some(page) = &entry.page else { return };
        let rows = entry.scroll..entry.scroll + self.rows;
        let (spots, nothing) = match kind {
            Hint::Link => (page.borrow().grid.links_in(rows), "No links on this screen"),
            Hint::Image => (
                page.borrow().grid.images_in(rows),
                "No images on this screen",
            ),
        };
        if spots.is_empty() {
            self.message = Some(nothing.into());
            return;
        }
        let hints = hint_labels(spots.len()).into_iter().zip(spots).collect();
        self.mode = Mode::Hints {
            kind,
            hints,
            typed: String::new(),
        };
    }

    fn hint_key(
        &mut self,
        key: KeyEvent,
        kind: Hint,
        hints: Vec<(String, Spot)>,
        mut typed: String,
    ) {
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Backspace => {
                typed.pop();
            }
            KeyCode::Char(c) => {
                typed.push(c.to_ascii_lowercase());
                if let Some((_, spot)) = hints.iter().find(|(label, _)| *label == typed) {
                    return match kind {
                        Hint::Link => self.follow(*spot),
                        Hint::Image => self.show_image(*spot),
                    };
                }
                if !hints.iter().any(|(label, _)| label.starts_with(&typed)) {
                    typed.pop();
                }
            }
            _ => {}
        }
        self.mode = Mode::Hints { kind, hints, typed };
    }

    fn follow(&mut self, spot: Spot) {
        let Some(page) = self.page() else { return };
        let target = {
            let page = page.borrow();
            page.links
                .get(spot.id as usize)
                .map(|href| page.resolve(href))
        };
        match target {
            Some(Ok(url)) => self.open(url),
            Some(Err(message)) => self.message = Some(message),
            None => {}
        }
    }

    /// Fetches an image and opens it in another program.
    fn show_image(&mut self, spot: Spot) {
        let Some(page) = self.page() else { return };
        let source = {
            let page = page.borrow();
            page.images
                .get(spot.id as usize)
                .map(|source| page.resolve_image(source))
        };
        let url = match source {
            Some(Ok(url)) => url,
            Some(Err(message)) => return self.message = Some(message),
            None => return,
        };
        let (loader, exports) = (self.loader.clone(), self.exports.clone());
        self.export = Some(Box::pin(async move {
            let bytes = loader.load_file(url).await?;
            let path = exports.borrow_mut().save(&bytes)?;
            external::open(path).await
        }));
    }

    /// Goes to an address, without loading anything if it is a part of the current page.
    fn open(&mut self, url: Url) {
        let same_page = self.history.get(self.current).filter(|entry| {
            entry.page.is_some()
                && url.fragment().is_some()
                && entry.url[..Position::AfterQuery] == url[..Position::AfterQuery]
        });
        let Some(entry) = same_page else {
            return self.load(url, Target::New);
        };
        let page = entry.page.clone();
        match page
            .as_ref()
            .and_then(|page| fragment_row(&page.borrow(), &url))
        {
            Some(row) => self.push(Entry {
                url,
                page,
                scroll: row,
            }),
            None => {
                self.message = Some(format!(
                    "This page has no part named {}",
                    &url[Position::BeforeFragment..]
                ));
            }
        }
    }

    fn load(&mut self, url: Url, target: Target) {
        let loader = self.loader.clone();
        let page = Box::pin(loader.load(url.clone(), self.cols, self.rows, IMAGE_PATIENCE));
        self.loading = Some(Loading { url, target, page });
    }

    fn loaded(&mut self, result: Result<Page, String>) {
        let Some(loading) = self.loading.take() else {
            return;
        };
        // Link labels belong to the page that was on screen.
        if let Mode::Hints { .. } = self.mode {
            self.mode = Mode::Normal;
        }
        let page = match result {
            Ok(page) => page,
            Err(message) => {
                self.message = Some(message);
                return;
            }
        };
        let url = page.url.clone();
        let row = fragment_row(&page, &url).unwrap_or(0);
        let page = Some(Rc::new(RefCell::new(page)));
        match loading.target {
            Target::Existing(index) if index < self.history.len() => {
                let entry = &mut self.history[index];
                (entry.url, entry.page) = (url, page);
                self.visit(index);
            }
            _ => self.push(Entry {
                url,
                page,
                scroll: row,
            }),
        }
        self.fit_page();
    }

    /// Adds an entry after the current one, replacing everything that came after it.
    fn push(&mut self, entry: Entry) {
        self.history.truncate(self.current + 1);
        self.history.push(entry);
        self.visit(self.history.len() - 1);
    }

    fn go(&mut self, by: isize) {
        let target = self
            .current
            .checked_add_signed(by)
            .filter(|i| *i < self.history.len());
        let Some(index) = target else {
            self.message = Some(
                if by < 0 {
                    "No page to go back to"
                } else {
                    "No page to go forward to"
                }
                .into(),
            );
            return;
        };
        self.loading = None;
        if self.history[index].page.is_some() {
            self.visit(index);
        } else {
            self.load(self.history[index].url.clone(), Target::Existing(index));
        }
    }

    fn visit(&mut self, index: usize) {
        self.current = index;
        for (other, entry) in self.history.iter_mut().enumerate() {
            if other.abs_diff(index) > KEPT_PAGES {
                entry.page = None;
            }
        }
        self.fit_page();
        self.scroll_by(0);
    }

    /// Lays the current page out again if the terminal's width has changed.
    fn fit_page(&mut self) {
        if self
            .page()
            .is_some_and(|page| page.borrow().grid.cols != self.cols)
        {
            self.refresh();
        }
        self.scroll_by(0);
    }

    /// Lays the current page out again, keeping the same content at the top of the screen.
    fn refresh(&mut self) {
        let Some(page) = self.page() else { return };
        let entry = &mut self.history[self.current];
        match page.borrow_mut().refit(self.cols, self.rows, entry.scroll) {
            Ok(row) => entry.scroll = row,
            Err(message) => self.message = Some(message),
        }
        self.scroll_by(0);
    }

    /// The current page, unless it must stay as it is because its links are labelled.
    fn changing_page(&self) -> Option<Rc<RefCell<Page>>> {
        self.page()
            .filter(|_| !matches!(self.mode, Mode::Hints { .. }))
    }

    fn page(&self) -> Option<Rc<RefCell<Page>>> {
        self.history.get(self.current)?.page.clone()
    }

    fn last_scroll(&self) -> usize {
        self.page().map_or(0, |page| {
            page.borrow().grid.height().saturating_sub(self.rows)
        })
    }

    fn scroll_by(&mut self, rows: isize) {
        if let Some(entry) = self.history.get(self.current) {
            self.scroll_to(entry.scroll.saturating_add_signed(rows));
        }
    }

    fn scroll_to(&mut self, row: usize) {
        let last = self.last_scroll();
        if let Some(entry) = self.history.get_mut(self.current) {
            entry.scroll = row.min(last);
        }
    }

    /// Everything on screen, as text and terminal commands.
    fn frame(&self) -> String {
        let mut out = String::from("\x1b[?25l\x1b[0m");
        let entry = self.history.get(self.current);
        let page = self.page();
        for row in 0..self.rows {
            let _ = write!(out, "\x1b[{};1H", row + 1);
            match (&page, entry) {
                (Some(page), Some(entry)) => {
                    page.borrow().grid.write_row(&mut out, entry.scroll + row);
                }
                _ => out.push_str("\x1b[K"),
            }
        }
        if let (Mode::Hints { hints, typed, .. }, Some(entry)) = (&self.mode, entry) {
            for (label, spot) in hints.iter().filter(|(label, _)| label.starts_with(typed)) {
                // Keep labels at the right edge from wrapping onto the next row.
                let col = spot.col.min(self.cols.saturating_sub(label.len()));
                let rest = label[typed.len()..].to_ascii_uppercase();
                let _ = write!(
                    out,
                    "\x1b[{};{}H\x1b[0;1;30;43m\x1b[2m{}\x1b[22;1m{rest}\x1b[0m",
                    spot.row - entry.scroll + 1,
                    col + 1,
                    typed.to_ascii_uppercase(),
                );
            }
        }
        let _ = write!(out, "\x1b[{};1H\x1b[0;7m", self.rows + 1);
        self.write_status(&mut out);
        out
    }

    fn write_status(&self, out: &mut String) {
        if let (Mode::Address(prompt), None) = (&self.mode, &self.message) {
            let label = " Go to: ";
            let space = self.cols.saturating_sub(label.len() + 1);
            let (text, cursor) = prompt.view(space);
            out.push_str(&fit(&format!("{label}{text}"), self.cols));
            let col = (label.len() + cursor + 1).min(self.cols);
            let _ = write!(out, "\x1b[0m\x1b[{};{col}H\x1b[?25h", self.rows + 1);
            return;
        }
        let entry = self.history.get(self.current);
        let left = if let Some(message) = &self.message {
            message.clone()
        } else if let Some(loading) = &self.loading {
            format!("Loading {}  (Esc to stop)", loading.url)
        } else if self.export.is_some() {
            "Opening the image in another program".into()
        } else if let Mode::Hints { kind, .. } = self.mode {
            match kind {
                Hint::Link => "Type a label to follow its link  (Esc to cancel)",
                Hint::Image => "Type a label to open its image  (Esc to cancel)",
            }
            .into()
        } else if let Some(entry) = entry {
            let title = self
                .page()
                .map(|page| page.borrow().title.clone())
                .unwrap_or_default();
            if title.is_empty() {
                entry.url.to_string()
            } else {
                format!("{title}  {}", entry.url)
            }
        } else {
            "Press o to open an address, or q to quit".into()
        };
        let position = match (entry, self.last_scroll()) {
            (None, _) => String::new(),
            (_, 0) => "All".into(),
            (Some(entry), last) => format!("{}%", entry.scroll * 100 / last),
        };
        // The keys are only worth showing if they leave enough room for the title.
        let mut right = format!(" {position:>4} ");
        if self.cols >= 100 && self.message.is_none() {
            right.insert_str(0, &format!("  {KEYS} "));
        }
        let space = self.cols.saturating_sub(width(&right));
        out.push_str(&fit(&format!(" {left}"), space));
        out.push_str(&fit(&right, self.cols - space));
        out.push_str("\x1b[0m");
    }
}

/// The row that an address's `#fragment` points to.
fn fragment_row(page: &Page, url: &Url) -> Option<usize> {
    let fragment = url.fragment()?;
    if fragment.is_empty() || fragment == "top" {
        return Some(0);
    }
    let decoded = percent_decode(fragment);
    page.anchors
        .get(fragment)
        .or_else(|| page.anchors.get(&decoded))
        .copied()
}

fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let escaped = tail.get(..2).filter(|_| *first == b'%');
        let value = escaped
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(value.unwrap_or(*first));
        rest = if value.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Labels of equal length, so that no label is the start of another.
fn hint_labels(count: usize) -> Vec<String> {
    let base = HINT_LETTERS.len();
    let mut length = 1;
    while base.pow(length) < count {
        length += 1;
    }
    let letter = |index: usize, place: u32| HINT_LETTERS[index / base.pow(place) % base] as char;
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
mod tests;
