//! The interactive browser.

use std::cell::RefCell;
use std::fmt::Write;
use std::future::poll_fn;
use std::io;
use std::ops::Range;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use blitz_dom::NodeId;
use blitz_traits::net::{Method, Request};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::time::{Instant, sleep, sleep_until};
use url::{Position, Url};

use crate::address::{self, Wish};
use crate::bookmarks::Bookmarks;
use crate::downloads::{self, Download, Offer, size_text};
use crate::external::{self, Exports};
use crate::files;
use crate::find::{self, Found};
use crate::forms::{self, Choice, Control};
use crate::grid::Spot;
use crate::icons;
use crate::live;
use crate::net::lock;
use crate::page::{Allow, Loader, Manner, Page, PictureFile, Visit};
use crate::paint::Action;
use crate::picker::{Picker, Row, Step};
use crate::prompt::Prompt;
use crate::screen::{Screen, fit, shorten_middle, width};
use crate::settings::Settings;
use crate::storage::site_name;
use crate::wire::{FileWish, Focus, FromPage, Reuse, ToPage, Typed, Upload, View};

const KEYS: &str = "f:pick  Tab:type  /:find  i:image  o:open  s:scripts  H:back  q:quit";
/// The same for a picture that the user has opened by itself.
const PICTURE_KEYS: &str = "y:save  i:image viewer  H:back  q:quit";
/// Black on light yellow, for the field or menu that the user is working in.
const ACTIVE: &str = "\x1b[0;38;2;0;0;0;48;2;255;240;170m";
/// Black on gray, for the rest of a menu.
const MENU: &str = "\x1b[0;38;2;0;0;0;48;2;215;215;215m";
/// Black on yellow, for text that the user searches for.
const FOUND: &str = "\x1b[0;38;2;0;0;0;48;2;255;225;90m";
/// Black on orange, for the one that the user has got to.
const FOUND_CURRENT: &str = "\x1b[0;38;2;0;0;0;48;2;255;150;40m";
/// How long a page waits for images before it is shown without them.
const IMAGE_PATIENCE: Duration = Duration::from_millis(500);
/// How often a page is laid out again while images arrive.
const REFRESH: Duration = Duration::from_millis(700);
const NO_FOLDER: &str = "There is no folder to save this file in";
/// How often the status bar shows how far downloads are.
const PROGRESS: Duration = Duration::from_millis(500);
/// Letters for link labels, with the ones that are easiest to reach first.
const HINT_LETTERS: &[u8] = b"sadfjklewcmpgh";
/// Pages further than this from the current one in the history are loaded again when visited,
/// because a laid-out page takes a lot of memory.
const KEPT_PAGES: usize = 5;
/// The same for pages that run scripts, which take even more.
const KEPT_LIVE: usize = 2;
/// How many entries a page can add to the history.
const MAX_ENTRIES: usize = 50;
/// After this many questions in a row, a page is not allowed to ask more.
const MAX_QUESTIONS: usize = 5;

pub struct Viewer {
    loader: Loader,
    history: Vec<Entry>,
    /// Position in the history. The history is empty until the first page has loaded.
    current: usize,
    mode: Mode,
    find: Option<Find>,
    /// What the user has searched for last, maybe on another page.
    last_find: String,
    loading: Option<Loading>,
    /// An image on its way to another program.
    export: Option<Work<()>>,
    exports: Rc<RefCell<Exports>>,
    /// Where files go that the user saves.
    folder: Option<PathBuf>,
    /// The file with what the user has decided on.
    settings: Option<PathBuf>,
    /// The folder where the user has last chosen a file for a page, as they would type it.
    source: String,
    /// A file that the user has not been asked about yet.
    offer: Option<Box<Offer>>,
    downloads: Vec<Download>,
    bookmarks: Bookmarks,
    message: Option<String>,
    /// What the user has been asked since they last did something else than answer.
    questions: usize,
    cols: usize,
    /// Rows for the page. The status bar takes one more.
    rows: usize,
}

struct Entry {
    url: Url,
    /// Shared by neighbouring entries that show different parts of the same page.
    page: Option<Rc<RefCell<Page>>>,
    scroll: usize,
    /// Whether the page is a server's answer to a form, which must not be sent again unasked.
    is_answer: bool,
    /// What the page's scripts call this entry. The one that the page started with is zero.
    state: u32,
}

enum Mode {
    Normal,
    Hints {
        kind: Hint,
        hints: Vec<(String, Spot)>,
        typed: String,
    },
    Address(Prompt),
    /// Typing what to search for on the page.
    Find {
        prompt: Prompt,
        /// Where the page was before.
        scroll: usize,
    },
    /// Typing in a text field on the page.
    Edit {
        field: NodeId,
        prompt: Prompt,
    },
    Choose(Menu),
    /// Choosing files for the page. Shows a list of them instead of the page.
    Files(Picker),
    /// Looking at the bookmarks instead of the page.
    Bookmarks {
        /// Only bookmarks with these words are shown.
        filter: Prompt,
        /// Position among the ones that are shown.
        picked: usize,
    },
    /// Answering something that the page wants to know.
    Question {
        text: String,
        /// Nothing if it can only be yes or no.
        reply: Option<Prompt>,
    },
    /// Answering something that Ocelot wants to know.
    Confirm(Confirm),
}

/// What happens if the user says yes.
enum Confirm {
    Save(Box<Offer>),
    StopSaving,
    Quit,
}

/// A search on the current page.
struct Find {
    text: String,
    found: Vec<Found>,
    /// Position among these of the one that the user has got to.
    current: Option<usize>,
    /// Which drawing of the page this is about.
    drawing: usize,
}

/// An open menu on the page.
struct Menu {
    select: NodeId,
    choices: Vec<Choice>,
    /// Only choices that contain this text are shown.
    filter: Prompt,
    /// Position among the choices that are shown.
    picked: usize,
}

impl Menu {
    fn shown(&self) -> Vec<&Choice> {
        let filter = self.filter.text().to_lowercase();
        self.choices
            .iter()
            .filter(|choice| choice.label.to_lowercase().contains(&filter))
            .collect()
    }
}

struct Loading {
    url: Url,
    /// Says what is going on, before the address.
    label: &'static str,
    /// Whether this sends a form that may change something on the server.
    is_post: bool,
    target: Target,
    page: Work<Visit>,
}

type Work<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;

/// What the letters on screen point to.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hint {
    Action,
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
    let loader = Loader::open(false)?;
    let explain = |error: io::Error| format!("the terminal is not usable: {error}");
    let (cols, rows) = crossterm::terminal::size().map_err(explain)?;
    let screen = Screen::enter().map_err(explain)?;
    let mut events = read_events();
    let mut viewer = Viewer::new(cols, rows, loader);
    let bookmarks = files::data_dir().ok().map(|dir| dir.join("bookmarks"));
    viewer.bookmarks = Bookmarks::open(bookmarks);
    viewer.folder = files::downloads_dir().ok();
    viewer.settings = files::config_dir().ok().map(|dir| dir.join("settings"));
    match url {
        Some(url) => viewer.load(Request::get(url), Target::New, Reuse::Allowed),
        None => viewer.mode = Mode::Address(Prompt::default()),
    }
    let mut refresh_at = Instant::now();
    loop {
        viewer.offer_file();
        viewer.tell_scroll();
        viewer.update_find(0);
        screen.show(&viewer.frame()).map_err(explain)?;
        let page = viewer.changing_page();
        let live = page.clone().filter(|_| viewer.can_listen());
        let can_notice = viewer.can_notice();
        let uploads = viewer.loader.uploads();
        let has_progress = viewer.is_busy();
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
            result = downloads::finished(&mut viewer.downloads), if can_notice => {
                viewer.saved(result);
            }
            () = sleep(PROGRESS), if has_progress => {}
            () = uploads.started() => {}
            message = live_message(live) => viewer.message_from_page(message),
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

/// The next message from a page that runs scripts.
async fn live_message(page: Option<Rc<RefCell<Page>>>) -> Option<FromPage> {
    let Some(page) = page.filter(|page| page.borrow().is_live()) else {
        return std::future::pending().await;
    };
    poll_fn(|cx| match page.borrow_mut().as_live() {
        Some(live) => live.poll_message(cx),
        None => Poll::Pending,
    })
    .await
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

/// What the user can decide for each site.
#[derive(Clone, Copy)]
enum Switch {
    Scripts,
    Trackers,
}

impl Viewer {
    fn new(cols: u16, rows: u16, loader: Loader) -> Self {
        let mut viewer = Self {
            message: loader.problem(),
            loader,
            history: Vec::new(),
            current: 0,
            mode: Mode::Normal,
            find: None,
            last_find: String::new(),
            loading: None,
            export: None,
            exports: Rc::default(),
            folder: None,
            settings: None,
            source: "~/".into(),
            offer: None,
            downloads: Vec::new(),
            bookmarks: Bookmarks::open(None),
            questions: 0,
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
                let before = self.typed_text();
                if let Mode::Files(picker) = &mut self.mode {
                    picker.paste(&text);
                } else if let Mode::Address(prompt)
                | Mode::Find { prompt, .. }
                | Mode::Bookmarks { filter: prompt, .. }
                | Mode::Edit { prompt, .. }
                | Mode::Question {
                    reply: Some(prompt),
                    ..
                }
                | Mode::Choose(Menu { filter: prompt, .. }) = &mut self.mode
                {
                    prompt.insert(&text);
                }
                self.tell_text("", before);
                self.find_typed();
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
        if !matches!(self.mode, Mode::Question { .. } | Mode::Confirm(_)) {
            self.questions = 0;
        }
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => return self.normal_key(key),
            Mode::Hints { kind, hints, typed } => self.hint_key(key, kind, hints, typed),
            Mode::Address(prompt) => self.address_key(key, prompt),
            Mode::Find { prompt, scroll } => self.find_key(key, prompt, scroll),
            Mode::Edit { field, prompt } => self.edit_key(key, field, prompt),
            Mode::Choose(menu) => self.menu_key(key, menu),
            Mode::Files(picker) => self.file_key(key, picker),
            Mode::Bookmarks { filter, picked } => self.bookmark_key(key, filter, picked),
            Mode::Question { text, reply } => self.question_key(key, text, reply),
            Mode::Confirm(what) => return self.confirm_key(key, what),
        }
        Flow::Continue
    }

    fn normal_key(&mut self, key: KeyEvent) -> Flow {
        let page = self.rows.saturating_sub(2).max(1) as isize;
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('q') if !self.is_busy() => return Flow::Quit,
            KeyCode::Char('q') => self.mode = Mode::Confirm(Confirm::Quit),
            KeyCode::Esc if self.loading.is_some() || self.export.is_some() => {
                (self.loading, self.export) = (None, None);
            }
            KeyCode::Esc if self.find.is_none() && !self.downloads.is_empty() => {
                self.mode = Mode::Confirm(Confirm::StopSaving);
            }
            KeyCode::Esc => self.find = None,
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
            KeyCode::Char('r') if !control => self.reload(Reuse::Allowed),
            KeyCode::Char('R') => self.reload(Reuse::Renewed),
            KeyCode::Char('s') if !control => self.toggle(Switch::Scripts),
            KeyCode::Char('t') if !control => self.toggle(Switch::Trackers),
            KeyCode::Char('o') => self.mode = Mode::Address(Prompt::default()),
            KeyCode::Char('O') => {
                let url = self
                    .history
                    .get(self.current)
                    .map(|entry| address::editable(&entry.url));
                self.mode = Mode::Address(Prompt::new(url.unwrap_or_default()));
            }
            KeyCode::Char('m') if !control => self.toggle_bookmark(),
            KeyCode::Char('M') => self.show_bookmarks(),
            KeyCode::Char('/') => {
                if let Some(entry) = self.history.get(self.current) {
                    self.mode = Mode::Find {
                        prompt: Prompt::default(),
                        scroll: entry.scroll,
                    };
                    self.find = None;
                }
            }
            KeyCode::Char('n') if !control => self.find_next(false),
            KeyCode::Char('N') => self.find_next(true),
            KeyCode::Char('f') => self.show_hints(Hint::Action),
            KeyCode::Char('i') if self.picture(|_| ()).is_some() => self.export_picture(),
            KeyCode::Char('i') => self.show_hints(Hint::Image),
            KeyCode::Char('y') if !control => self.save_picture(),
            KeyCode::Tab => self.next_field(None, false),
            KeyCode::BackTab => self.next_field(None, true),
            _ => {}
        }
        Flow::Continue
    }

    fn edit_key(&mut self, key: KeyEvent, field: NodeId, mut prompt: Prompt) {
        let Some(page) = self.page() else { return };
        let before = prompt.text().to_owned();
        let is_multiline = matches!(
            page.borrow().control(field),
            Some(Control::Text {
                multiline: true,
                ..
            })
        );
        let cols = page
            .borrow()
            .field_area(field)
            .map_or(self.cols, |area| area.cols.len());
        match key.code {
            KeyCode::Up => prompt.move_line(-1, cols),
            KeyCode::Down => prompt.move_line(1, cols),
            // The page decides what this does, and the user may go on typing.
            KeyCode::Enter if !is_multiline && page.borrow().is_live() => {}
            KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab => {
                self.keep_text(field, &prompt);
                if key.code != KeyCode::Esc {
                    self.next_field(Some(field), key.code == KeyCode::BackTab);
                }
                return;
            }
            KeyCode::Enter if !is_multiline => {
                self.keep_text(field, &prompt);
                return self.submit(field);
            }
            _ => prompt.key(key),
        }
        self.mode = Mode::Edit { field, prompt };
        self.tell_text(&key_name(key), before);
    }

    /// What is in the field that the user is typing in.
    fn typed_text(&self) -> String {
        match &self.mode {
            Mode::Edit { prompt, .. } => prompt.text().to_owned(),
            _ => String::new(),
        }
    }

    /// Tells a page with scripts which key the user has pressed in a field, and what that did.
    fn tell_text(&mut self, key: &str, before: String) {
        let (Mode::Edit { field, prompt }, Some(page)) = (&self.mode, self.page()) else {
            return;
        };
        if let Some(live) = page.borrow_mut().as_live() {
            live.tell(ToPage::Type(Typed {
                field: *field,
                key: key.to_owned(),
                before,
                text: prompt.text().to_owned(),
            }));
        }
    }

    /// Stores what the user has typed in the page.
    fn keep_text(&mut self, field: NodeId, prompt: &Prompt) {
        if let Some(page) = self.page() {
            let result = page.borrow_mut().set_text(field, prompt.text().to_owned());
            self.report(result);
        }
    }

    /// Starts typing in the text field after or before the given one. Without one, it starts with
    /// the first that is not above the screen.
    fn next_field(&mut self, from: Option<NodeId>, back: bool) {
        let Some(entry) = self.history.get(self.current) else {
            return;
        };
        let Some(page) = &entry.page else { return };
        let fields = page.borrow().text_fields();
        let current = fields.iter().position(|(field, _)| Some(*field) == from);
        let next = match current {
            Some(current) if back => current.checked_sub(1).unwrap_or(fields.len() - 1),
            Some(current) => (current + 1) % fields.len(),
            None if back => {
                let end = entry.scroll + self.rows;
                let is_visible = |(_, row): &(NodeId, usize)| *row < end;
                fields.iter().rposition(is_visible).unwrap_or(0)
            }
            None => {
                let is_visible = |(_, row): &(NodeId, usize)| *row >= entry.scroll;
                fields.iter().position(is_visible).unwrap_or(0)
            }
        };
        match fields.get(next) {
            Some((field, _)) => {
                self.edit(*field);
                self.tell_text("", self.typed_text());
            }
            None => self.message = Some("No text fields on this page".into()),
        }
    }

    fn use_control(&mut self, control: NodeId) {
        let Some(page) = self.page() else { return };
        if let Some(live) = page.borrow_mut().as_live() {
            live.tell(ToPage::Click(control));
        }
        let kind = page.borrow().control(control);
        match kind {
            Some(Control::Text { .. }) => self.edit(control),
            Some(Control::Select) => {
                let page = page.borrow();
                let choices = page.choices(control);
                if choices.is_empty() {
                    self.message = Some("There is nothing to choose from".into());
                    return;
                }
                let chosen = page.chosen(control);
                let picked = choices.iter().position(|c| chosen.contains(&c.id));
                self.mode = Mode::Choose(Menu {
                    select: control,
                    choices,
                    filter: Prompt::default(),
                    picked: picked.unwrap_or(0),
                });
                self.show_active();
            }
            Some(Control::Check | Control::Radio | Control::Summary) => {
                page.borrow_mut().toggle(control);
                self.refresh();
            }
            Some(Control::Reset) => {
                page.borrow_mut().reset(control);
                self.refresh();
            }
            Some(Control::Submit) => self.submit(control),
            Some(Control::File) => {
                let wish = page.borrow().file_wish(control);
                if let Some(wish) = wish {
                    self.pick_files(wish);
                }
            }
            None => {}
        }
    }

    /// Lets the user type in a text field.
    fn edit(&mut self, field: NodeId) {
        let Some(page) = self.page() else { return };
        let page = page.borrow();
        let prompt = match page.control(field) {
            Some(Control::Text {
                multiline: true, ..
            }) => Prompt::multiline(page.text(field)),
            Some(Control::Text { .. }) => Prompt::new(page.text(field)),
            _ => return,
        };
        self.mode = Mode::Edit { field, prompt };
        self.show_active();
    }

    fn submit(&mut self, control: NodeId) {
        let Some(page) = self.page() else { return };
        let request = page.borrow().submit(control);
        match request {
            Ok(request) => self.load(request, Target::New, Reuse::Allowed),
            Err(message) => self.message = Some(message),
        }
    }

    fn menu_key(&mut self, key: KeyEvent, mut menu: Menu) {
        let count = menu.shown().len();
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Enter => {
                let option = menu.shown().get(menu.picked).map(|choice| choice.id);
                if let (Some(option), Some(page)) = (option, self.page()) {
                    let result = page.borrow_mut().choose(menu.select, option);
                    self.report(result);
                    if !page.borrow().takes_several(menu.select) {
                        return;
                    }
                }
            }
            _ => self.list_key(key, &mut menu.filter, &mut menu.picked, count),
        }
        self.mode = Mode::Choose(menu);
    }

    /// Lets the user look for the files that go in a field of the page.
    fn pick_files(&mut self, wish: FileWish) {
        self.mode = Mode::Files(Picker::new(wish, &self.source));
    }

    fn file_key(&mut self, key: KeyEvent, mut picker: Picker) {
        let step = match key.code {
            KeyCode::Esc if picker.chosen.is_empty() => return,
            KeyCode::Esc => Ok(picker.finish()),
            KeyCode::Enter => picker.enter(),
            KeyCode::Tab => {
                picker.complete();
                Ok(Step::Stay)
            }
            _ => {
                let count = picker.shown().len();
                self.list_key(key, &mut picker.prompt, &mut picker.picked, count);
                picker.refresh();
                Ok(Step::Stay)
            }
        };
        match step {
            Ok(Step::Done(files)) => {
                self.source = picker.folder().to_owned();
                self.attach(picker.wish.field, files);
            }
            Ok(Step::Stay) => self.mode = Mode::Files(picker),
            Err(problem) => {
                self.message = Some(problem);
                self.mode = Mode::Files(picker);
            }
        }
    }

    fn attach(&mut self, field: NodeId, files: Vec<Upload>) {
        let Some(page) = self.page() else { return };
        // Many pages hide the field and only show a button.
        self.message = match &files[..] {
            [] => None,
            [file] => Some(format!("Chosen: {}", file.name)),
            several => Some(format!("Chosen: {} files", several.len())),
        };
        let result = page.borrow_mut().attach(field, files);
        if result.is_err() {
            self.report(result);
        }
    }

    /// Moves in a list, or changes what is typed to search it.
    fn list_key(&self, key: KeyEvent, filter: &mut Prompt, picked: &mut usize, count: usize) {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let step = self.rows as isize / 2;
        let by = match key.code {
            KeyCode::Up | KeyCode::BackTab => -1,
            KeyCode::Char('p') if control => -1,
            KeyCode::Down | KeyCode::Tab => 1,
            KeyCode::Char('n') if control => 1,
            KeyCode::PageUp => -step,
            KeyCode::PageDown => step,
            _ => {
                let before = filter.text().to_owned();
                filter.key(key);
                if filter.text() != before {
                    *picked = 0;
                }
                return;
            }
        };
        *picked = picked
            .saturating_add_signed(by)
            .min(count.saturating_sub(1));
    }

    fn toggle_bookmark(&mut self) {
        let (Some(entry), Some(page)) = (self.history.get(self.current), self.page()) else {
            return;
        };
        let result = self.bookmarks.toggle(&entry.url, &page.borrow().title);
        self.message = Some(match result {
            Ok(true) => "Saved as a bookmark. Press M to see all of them".into(),
            Ok(false) => "Removed the bookmark. Press m to have it back".into(),
            Err(message) => message,
        });
    }

    fn show_bookmarks(&mut self) {
        if let Err(message) = self.bookmarks.refresh() {
            self.message = Some(message);
        } else if self.bookmarks.is_empty() {
            self.message = Some("No bookmarks yet. Press m to save the page you are on".into());
        } else {
            self.mode = Mode::Bookmarks {
                filter: Prompt::default(),
                picked: 0,
            };
        }
    }

    fn bookmark_key(&mut self, key: KeyEvent, mut filter: Prompt, mut picked: usize) {
        let shown = self.bookmarks.search(filter.text());
        let (count, url) = (shown.len(), shown.get(picked).map(|mark| mark.url.clone()));
        match (key.code, url) {
            (KeyCode::Esc, _) => return,
            (KeyCode::Enter, Some(url)) => return self.open(url),
            (KeyCode::Delete, Some(url)) => {
                let result = self.bookmarks.remove(&url);
                self.report(result);
                picked = picked.min(count.saturating_sub(2));
                if self.bookmarks.is_empty() {
                    return;
                }
            }
            (KeyCode::Enter | KeyCode::Delete, None) => {}
            _ => self.list_key(key, &mut filter, &mut picked, count),
        }
        self.mode = Mode::Bookmarks { filter, picked };
    }

    fn report(&mut self, result: Result<(), String>) {
        if let Err(message) = result {
            self.message = Some(message);
        }
    }

    /// Where to go for an address or words that the user has typed.
    fn wanted(&self, text: &str) -> Result<Url, String> {
        match address::understand(text)? {
            Wish::Address(url) => Ok(url),
            Wish::Search(words) => Settings::read(self.settings.as_deref())?.search_for(&words),
        }
    }

    fn address_key(&mut self, key: KeyEvent, mut prompt: Prompt) {
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Enter => match self.wanted(prompt.text()) {
                Ok(url) => return self.open(url),
                Err(message) => self.message = Some(message),
            },
            _ => prompt.key(key),
        }
        self.mode = Mode::Address(prompt);
    }

    fn find_key(&mut self, key: KeyEvent, mut prompt: Prompt, scroll: usize) {
        match key.code {
            KeyCode::Esc => {
                self.find = None;
                self.scroll_to(scroll);
            }
            KeyCode::Enter => {
                if let Some(find) = &self.find {
                    self.last_find = find.text.clone();
                    self.check_found();
                }
            }
            _ => {
                prompt.key(key);
                self.mode = Mode::Find { prompt, scroll };
                self.find_typed();
            }
        }
    }

    /// Goes to the first place that has what the user has typed so far, at or after the row where
    /// the search started.
    fn find_typed(&mut self) {
        if let Mode::Find { prompt, scroll } = &self.mode {
            let (text, scroll) = (prompt.text().to_owned(), *scroll);
            if self.find.as_ref().map_or("", |find| &find.text) != text {
                self.scroll_to(scroll);
                self.start_find(text);
                self.find_step(false);
            }
        }
    }

    /// Goes to the next place that has what the user has searched for, or to the previous one.
    fn find_next(&mut self, back: bool) {
        if self.find.is_none() {
            if self.last_find.is_empty() {
                self.message = Some("Press / to search for text on this page".into());
                return;
            }
            self.start_find(self.last_find.clone());
        }
        self.find_step(back);
        self.check_found();
    }

    fn start_find(&mut self, text: String) {
        self.find = (!text.trim().is_empty()).then_some(Find {
            text,
            found: Vec::new(),
            current: None,
            drawing: 0,
        });
        self.update_find(0);
    }

    /// Searches the page again if it has been drawn since. Takes how many rows its content has
    /// moved down.
    fn update_find(&mut self, moved: isize) {
        let Some(page) = self.page() else { return };
        let page = page.borrow();
        let Some(find) = self.find.as_mut().filter(|f| f.drawing != page.drawings) else {
            return;
        };
        let found = find::find(&page.painting.grid, &find.text);
        if found.len() != find.found.len() {
            // Stay near the one that the user has got to.
            let row = find.current.map(|current| find.found[current].row());
            let row = row.map(|row| row.saturating_add_signed(moved));
            find.current = row.and_then(|row| {
                let all = found.iter().enumerate();
                let nearest = all.min_by_key(|(_, found)| found.row().abs_diff(row));
                nearest.map(|(index, _)| index)
            });
        }
        (find.found, find.drawing) = (found, page.drawings);
    }

    fn find_step(&mut self, back: bool) {
        self.update_find(0);
        let Some(top) = self.history.get(self.current).map(|entry| entry.scroll) else {
            return;
        };
        let shows_found = self.shows_found();
        let Some(find) = self.find.as_mut().filter(|find| !find.found.is_empty()) else {
            return;
        };
        let (found, count) = (&find.found, find.found.len());
        // Once the user has scrolled on, the search goes on from there.
        let current = find.current.filter(|_| shows_found);
        let next = match (current, back) {
            (Some(current), false) => (current + 1) % count,
            (Some(current), true) => (current + count - 1) % count,
            (None, false) => found.iter().position(|f| f.row() >= top).unwrap_or(0),
            (None, true) => {
                let before = found.iter().rposition(|found| found.row() < top);
                before.unwrap_or(count - 1)
            }
        };
        find.current = Some(next);
        self.show_found();
    }

    /// The rows of the place that the search has got to.
    fn found_rows(&self) -> Option<Range<usize>> {
        let find = self.find.as_ref()?;
        let found = &find.found[find.current?];
        let (last, _) = found.parts.last()?;
        Some(found.row()..last + 1)
    }

    /// Whether the place that the search has got to is on screen.
    fn shows_found(&self) -> bool {
        let top = self.history.get(self.current).map_or(0, |e| e.scroll);
        let rows = self.found_rows();
        rows.is_some_and(|rows| (top..top + self.rows).contains(&rows.start))
    }

    /// Goes on with the search after the content of the page has moved. Takes the row that was at the
    /// top of the screen before.
    fn follow_found(&mut self, before: usize, shows_found: bool) {
        let now = self.history[self.current].scroll;
        self.update_find(now as isize - before as isize);
        if shows_found {
            self.show_found();
        }
    }

    fn show_found(&mut self) {
        if let Some(rows) = self.found_rows() {
            self.show_rows(rows);
        }
    }

    /// Ends the search if the page does not have what the user searches for.
    fn check_found(&mut self) {
        if let Some(find) = self.find.take_if(|find| find.found.is_empty()) {
            self.message = Some(format!("This page does not have “{}”", find.text.trim()));
        }
    }

    fn show_hints(&mut self, kind: Hint) {
        let Some(entry) = self.history.get(self.current) else {
            return;
        };
        let Some(page) = &entry.page else { return };
        let rows = entry.scroll..entry.scroll + self.rows;
        let (spots, nothing) = match kind {
            Hint::Action => (
                page.borrow().painting.grid.actions_in(rows),
                "No links or fields on this screen",
            ),
            Hint::Image => (
                page.borrow().painting.grid.images_in(rows),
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
                        Hint::Action => self.pick(*spot),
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

    /// Follows a link or uses a control.
    fn pick(&mut self, spot: Spot) {
        let Some(page) = self.page() else { return };
        let action = page
            .borrow()
            .painting
            .actions
            .get(spot.id as usize)
            .cloned();
        match action {
            Some(Action::Open(href)) => {
                let target = page.borrow().resolve(&href);
                match target {
                    Ok(url) => {
                        let request = forms::follow(&page.borrow().url, url);
                        self.go_to(request);
                    }
                    Err(message) => self.message = Some(message),
                }
            }
            Some(Action::Use(control)) => self.use_control(control),
            Some(Action::Click(node)) => {
                if let Some(live) = page.borrow_mut().as_live() {
                    live.tell(ToPage::Click(node));
                }
            }
            None => {}
        }
    }

    /// Fetches an image and opens it in another program.
    fn show_image(&mut self, spot: Spot) {
        let Some(page) = self.page() else { return };
        let source = {
            let page = page.borrow();
            page.painting
                .images
                .get(spot.id as usize)
                .map(|source| page.resolve_image(source))
        };
        let url = match source {
            Some(Ok(url)) => url,
            Some(Err(message)) => return self.message = Some(message),
            None => return,
        };
        let loader = self.loader.clone();
        self.export(async move { loader.load_file(url).await });
    }

    fn export(&mut self, bytes: impl Future<Output = Result<Vec<u8>, String>> + 'static) {
        let exports = self.exports.clone();
        self.export = Some(Box::pin(async move {
            let bytes = bytes.await?;
            let path = exports.borrow_mut().save(&bytes)?;
            external::open(path).await
        }));
    }

    /// Looks at the picture that the user has opened by itself, if that is what is on screen.
    fn picture<T>(&self, look: impl Fn(&PictureFile) -> T) -> Option<T> {
        self.page()?.borrow().picture.as_ref().map(look)
    }

    fn export_picture(&mut self) {
        if let Some(bytes) = self.picture(|picture| picture.bytes.to_vec()) {
            self.export(async { Ok(bytes) });
        }
    }

    fn save_picture(&mut self) {
        let offer = |picture: &PictureFile| Offer::of(picture.name.clone(), picture.bytes.to_vec());
        match self.picture(offer) {
            Some(offer) if self.folder.is_some() => self.save(offer),
            Some(_) => self.message = Some(NO_FOLDER.into()),
            None => {}
        }
    }

    /// Goes to an address, without loading anything if it is a part of the current page.
    fn open(&mut self, url: Url) {
        self.go_to(Request::get(url));
    }

    /// Opens a page, or goes to another part of the current one.
    fn go_to(&mut self, request: Request) {
        let url = request.url.clone();
        // Pages with scripts can do anything with their address, so they start again.
        let is_still = |page: &Rc<RefCell<Page>>| !page.borrow().is_live();
        let same_page = self.history.get(self.current).filter(|entry| {
            entry.page.as_ref().is_some_and(is_still)
                && url.fragment().is_some()
                && entry.url[..Position::AfterQuery] == url[..Position::AfterQuery]
        });
        let Some(entry) = same_page else {
            return self.load(request, Target::New, Reuse::Allowed);
        };
        let (page, is_answer) = (entry.page.clone(), entry.is_answer);
        match page
            .as_ref()
            .and_then(|page| fragment_row(&page.borrow(), &url))
        {
            Some(row) => self.push(Entry {
                url,
                page,
                scroll: row,
                is_answer,
                state: 0,
            }),
            None => {
                self.message = Some(format!(
                    "This page has no part named {}",
                    &url[Position::BeforeFragment..]
                ));
            }
        }
    }

    fn load(&mut self, request: Request, target: Target, reuse: Reuse) {
        let manner = Manner {
            cols: self.cols,
            rows: self.rows,
            patience: IMAGE_PATIENCE,
            scripts: Allow::Chosen,
            reuse,
        };
        let is_post = request.method == Method::POST;
        self.loading = Some(Loading {
            url: request.url.clone(),
            label: if is_post {
                "Sending the form to"
            } else {
                "Loading"
            },
            is_post,
            target,
            page: Box::pin(self.loader.clone().visit(request, manner)),
        });
    }

    /// Loads the current page again.
    fn reload(&mut self, reuse: Reuse) {
        match self.history.get(self.current) {
            Some(entry) if entry.is_answer => {
                self.message =
                    Some("This page answers a form. Go back to send the form again".into());
            }
            Some(entry) => {
                let request = Request::get(entry.url.clone());
                self.load(request, Target::Existing(self.current), reuse);
            }
            None => {}
        }
    }

    /// Turns something on or off for the site of the current page, and loads it again.
    fn toggle(&mut self, switch: Switch) {
        let Some(entry) = self.history.get(self.current) else {
            return;
        };
        let (url, is_answer) = (entry.url.clone(), entry.is_answer);
        let result = {
            let mut sites = lock(match switch {
                Switch::Scripts => &self.loader.scripts.sites,
                Switch::Trackers => self.loader.tracker_sites(),
            });
            let is_on = !sites.contains(&url);
            sites.set(&url, is_on).map(|()| is_on)
        };
        let is_on = match result {
            Ok(is_on) => is_on,
            Err(message) => return self.message = Some(message),
        };
        if is_answer {
            let what = match (switch, is_on) {
                (Switch::Scripts, true) => "Scripts are on",
                (Switch::Scripts, false) => "Scripts are off",
                (Switch::Trackers, true) => "Ads and trackers are allowed",
                (Switch::Trackers, false) => "Ads and trackers are blocked",
            };
            self.message = Some(format!(
                "{what} for {} from the next page on. This one answers a form",
                site_name(&url)
            ));
            return;
        }
        let target = Target::Existing(self.current);
        self.load(Request::get(url), target, Reuse::Allowed);
        if let Some(loading) = &mut self.loading {
            loading.label = match (switch, is_on) {
                (Switch::Scripts, true) => "Loading with scripts:",
                (Switch::Scripts, false) => "Loading without scripts:",
                (Switch::Trackers, true) => "Loading with ads and trackers:",
                (Switch::Trackers, false) => "Loading without ads and trackers:",
            };
        }
    }

    /// Does what a page with scripts asks for. Nothing means that it has crashed.
    fn message_from_page(&mut self, message: Option<FromPage>) {
        let Some(page) = self.page() else { return };
        match message {
            Some(FromPage::View(view)) => self.show_view(&page, *view),
            Some(FromPage::Open(open)) => {
                let is_replacement = open.is_replacement;
                let request = live::request(&page.borrow().url, open);
                let target = if is_replacement {
                    Target::Existing(self.current)
                } else {
                    Target::New
                };
                match request {
                    Ok(request) => self.load(request, target, Reuse::Allowed),
                    Err(message) => self.message = Some(message),
                }
            }
            Some(FromPage::Entry {
                entry: state,
                url,
                is_replacement,
            }) => {
                let Ok(url) = Url::parse(&url) else { return };
                page.borrow_mut().url = url.clone();
                let own = self.history.iter().filter(|entry| {
                    let other = entry.page.as_ref();
                    other.is_some_and(|other| Rc::ptr_eq(other, &page))
                });
                if is_replacement || own.count() >= MAX_ENTRIES {
                    let entry = &mut self.history[self.current];
                    (entry.url, entry.state) = (url, state);
                } else {
                    let scroll = self.history[self.current].scroll;
                    self.push(Entry {
                        url,
                        page: Some(page),
                        scroll,
                        is_answer: false,
                        state,
                    });
                }
            }
            Some(FromPage::Go(steps)) => {
                let target = self.current.checked_add_signed(steps as isize);
                if target.is_some_and(|target| target < self.history.len()) {
                    self.go(steps as isize);
                }
            }
            Some(FromPage::Say(text)) => self.message = Some(one_line(&text)),
            Some(FromPage::Pick(wish)) => {
                let was_touched = page.borrow_mut().take_touch();
                if was_touched && matches!(self.mode, Mode::Normal) {
                    self.pick_files(wish);
                }
            }
            Some(FromPage::Ask {
                question,
                suggestion,
            }) => {
                self.questions += 1;
                if self.questions > MAX_QUESTIONS {
                    self.message = Some("This page keeps asking, so the answer is no".into());
                    return self.reply(None);
                }
                self.mode = Mode::Question {
                    text: one_line(&question),
                    reply: suggestion.map(Prompt::new),
                };
            }
            // The others are answered before they get here, or are only for people who write pages.
            Some(_) => {}
            None => {
                self.message =
                    Some("This page has stopped working. Press r to load it again".into());
            }
        }
    }

    fn show_view(&mut self, page: &Rc<RefCell<Page>>, view: View) {
        let (focus, handled) = (view.focus, view.handled);
        let shows_found = view.scroll.is_none() && self.shows_found();
        let entry = &mut self.history[self.current];
        let before = entry.scroll;
        entry.scroll = page.borrow_mut().show(view, before);
        self.follow_found(before, shows_found);
        self.scroll_by(0);
        let told = page.borrow_mut().as_live().map(|live| live.told);
        if told != Some(handled) {
            // The page has yet to learn about something that the user has done since.
            return;
        }
        let is_there = |control| page.borrow().control(control).is_some();
        match &mut self.mode {
            Mode::Edit { field, prompt } if is_there(*field) => {
                // Pages change what is typed, or empty the field after using it.
                let text = page.borrow().text(*field);
                if text != prompt.text() {
                    prompt.set_text(text);
                }
            }
            Mode::Choose(menu) if is_there(menu.select) => {}
            Mode::Edit { .. } | Mode::Choose(_) => self.mode = Mode::Normal,
            _ => {}
        }
        match focus {
            Focus::Nothing if matches!(self.mode, Mode::Edit { .. }) => self.mode = Mode::Normal,
            Focus::Field(field)
                if self.active() != Some(field)
                    && matches!(self.mode, Mode::Normal | Mode::Edit { .. }) =>
            {
                self.edit(field);
            }
            _ => {}
        }
        self.show_active();
    }

    /// Answers what the page has asked.
    fn reply(&mut self, reply: Option<String>) {
        if let Some(page) = self.page()
            && let Some(live) = page.borrow_mut().as_live()
        {
            live.tell(ToPage::Reply(reply));
        }
    }

    fn question_key(&mut self, key: KeyEvent, text: String, mut reply: Option<Prompt>) {
        match (&mut reply, key.code) {
            (None, _) => {
                if let Some(is_yes) = yes_or_no(key) {
                    return self.reply(is_yes.then(String::new));
                }
            }
            (Some(_), KeyCode::Esc) => return self.reply(None),
            (Some(prompt), KeyCode::Enter) => {
                let text = prompt.text().to_owned();
                return self.reply(Some(text));
            }
            (Some(prompt), _) => prompt.key(key),
        }
        self.mode = Mode::Question { text, reply };
    }

    /// Asks whether to save the file that the user has come to, once they have time for it.
    fn offer_file(&mut self) {
        if let Mode::Normal = self.mode
            && let Some(offer) = self.offer.take()
        {
            self.mode = Mode::Confirm(Confirm::Save(offer));
        }
    }

    fn confirm_key(&mut self, key: KeyEvent, what: Confirm) -> Flow {
        match (what, yes_or_no(key)) {
            (what, None) => self.mode = Mode::Confirm(what),
            (_, Some(false)) => {}
            (Confirm::Save(offer), _) => self.save(*offer),
            (Confirm::StopSaving, _) => {
                if !self.downloads.is_empty() {
                    self.message = Some(format!("Stopped saving {}", self.unsaved()));
                    self.downloads.clear();
                }
            }
            (Confirm::Quit, _) => return Flow::Quit,
        }
        Flow::Continue
    }

    fn save(&mut self, offer: Offer) {
        let Some(folder) = &self.folder else { return };
        match Download::start(offer, folder) {
            Ok(download) => {
                self.message = Some(format!("Saving {} {}", download.name, self.in_folder()));
                self.downloads.push(download);
            }
            Err(message) => self.message = Some(message),
        }
    }

    /// Tells the user about the end of a download.
    fn saved(&mut self, result: Result<String, String>) {
        let message = result.map(|name| format!("Saved {name} {}", self.in_folder()));
        self.message = Some(message.unwrap_or_else(|error| error));
    }

    /// Says where files go, such as `in ~/Downloads`.
    fn in_folder(&self) -> String {
        let folder = self.folder.as_deref().map(files::readable);
        format!("in {}", shorten_middle(&folder.unwrap_or_default(), 24))
    }

    /// Whether files are on their way that would not arrive if the user quits now.
    fn is_busy(&self) -> bool {
        !self.downloads.is_empty() || self.loader.uploads().progress().is_some()
    }

    /// What is being saved.
    fn unsaved(&self) -> String {
        match &self.downloads[..] {
            [download] => shorten_middle(&download.name, 30),
            several => format!("{} files", several.len()),
        }
    }

    /// How much of what pages send is on its way, in percent. Nothing if they are not sending.
    fn sent(&self) -> Option<u64> {
        let (sent, size) = self.loader.uploads().progress()?;
        Some(sent * 100 / size)
    }

    /// How far the downloads are, such as `↓ 45%`.
    fn saved_part(&self) -> String {
        if self.downloads.is_empty() {
            return String::new();
        }
        let saved: u64 = self.downloads.iter().map(Download::saved).sum();
        let sizes = self.downloads.iter().map(|download| download.size);
        let amount = match sizes.sum::<Option<u64>>() {
            Some(size) if size > 0 => format!("{}%", (saved * 100 / size).min(100)),
            _ => size_text(saved),
        };
        match self.downloads.len() {
            1 => format!(" ↓ {amount}"),
            count => format!(" ↓ {amount} of {count} files"),
        }
    }

    /// What the user is asked in the status bar. Shortens the name of a file if there is too
    /// little room.
    fn confirm_text(&self, what: &Confirm, cols: usize) -> String {
        /// Names stay recognizable with this many cells.
        const SHORTEST: usize = 12;
        const KEYS: &str = "  (y: yes, n: no)";
        let offer = match what {
            Confirm::Save(offer) => offer,
            Confirm::StopSaving => return format!("Stop saving {}?{KEYS}", self.unsaved()),
            Confirm::Quit => {
                let verb = if self.downloads.len() == 1 {
                    "is"
                } else {
                    "are"
                };
                let unsaved = format!("{} {verb} not saved yet", self.unsaved());
                // Either can come to its end while the user thinks about it.
                let what = match (self.downloads.is_empty(), self.sent()) {
                    (true, None) => return format!("Everything is done now. Quit?{KEYS}"),
                    (true, Some(percent)) => format!("The upload is at {percent}%"),
                    (false, None) => unsaved,
                    (false, Some(percent)) => {
                        format!("{unsaved}, and the upload is at {percent}%")
                    }
                };
                return format!("{what}. Quit anyway?{KEYS}");
            }
        };
        let size = offer.size().map(|size| format!(" ({})", size_text(size)));
        let rest = format!("{} {}?{KEYS}", size.unwrap_or_default(), self.in_folder());
        let space = cols.saturating_sub(width("Save ") + width(&rest));
        format!(
            "Save {}{rest}",
            shorten_middle(&offer.name, space.max(SHORTEST))
        )
    }

    /// Whether the user sees a message that has nothing to do with what they are doing.
    fn can_notice(&self) -> bool {
        matches!(self.mode, Mode::Normal | Mode::Edit { .. })
    }

    /// Whether the user can take notice of what a page with scripts does now.
    fn can_listen(&self) -> bool {
        matches!(
            self.mode,
            Mode::Normal | Mode::Edit { .. } | Mode::Choose(_)
        )
    }

    /// Tells a page with scripts what is on screen.
    fn tell_scroll(&mut self) {
        if let Some(entry) = self.history.get(self.current)
            && let Some(page) = &entry.page
            && let Some(live) = page.borrow_mut().as_live()
        {
            live.scroll(entry.scroll);
        }
    }

    /// Ends what the user was doing on the page that is about to go off screen.
    fn leave_page(&mut self) {
        self.find = None;
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            mode @ (Mode::Address(_) | Mode::Bookmarks { .. } | Mode::Confirm(_)) => {
                self.mode = mode;
            }
            Mode::Edit { field, prompt } => self.keep_text(field, &prompt),
            Mode::Question { .. } => self.reply(None),
            _ => {}
        }
    }

    fn loaded(&mut self, result: Result<Visit, String>) {
        let Some(loading) = self.loading.take() else {
            return;
        };
        let page = match result {
            Ok(Visit::Page(page)) => *page,
            Ok(Visit::File(_)) if self.folder.is_none() => {
                self.message = Some(NO_FOLDER.into());
                return;
            }
            Ok(Visit::File(offer)) => {
                self.questions += 1;
                if self.questions > MAX_QUESTIONS {
                    let message = "This page keeps offering files, so the answer is no";
                    self.message = Some(message.into());
                } else {
                    self.offer = Some(offer);
                }
                return;
            }
            Err(message) => {
                self.message = Some(message);
                return;
            }
        };
        self.leave_page();
        self.questions = 0;
        let problem = page.problem.clone();
        if let Some(problem) = problem.or_else(|| self.loader.problem()) {
            self.message = Some(problem);
        } else if page.needs_scripts() {
            self.message = Some(format!(
                "This page needs scripts. Press s to turn them on for {}",
                site_name(&page.url)
            ));
        }
        let url = page.url.clone();
        // Servers often answer a form by sending the browser on to an ordinary page.
        let is_answer = loading.is_post && url == loading.url;
        let row = fragment_row(&page, &url).unwrap_or(0);
        let page = Some(Rc::new(RefCell::new(page)));
        match loading.target {
            Target::Existing(index) if index < self.history.len() => {
                let entry = &mut self.history[index];
                if entry.url != url {
                    entry.scroll = row;
                }
                *entry = Entry {
                    url,
                    page,
                    scroll: entry.scroll,
                    is_answer,
                    state: 0,
                };
                self.visit(index);
            }
            _ => self.push(Entry {
                url,
                page,
                scroll: row,
                is_answer,
                state: 0,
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
        if let Some(page) = self.history[index].page.clone() {
            let is_same = self.page().is_some_and(|other| Rc::ptr_eq(&page, &other));
            if !is_same {
                self.leave_page();
            }
            let entry = &self.history[index];
            let mut page = page.borrow_mut();
            if page.url != entry.url
                && let Some(live) = page.as_live()
            {
                live.visit(entry.state, &entry.url);
                page.url = entry.url.clone();
            }
            drop(page);
            self.visit(index);
        } else {
            let request = Request::get(self.history[index].url.clone());
            self.load(request, Target::Existing(index), Reuse::Allowed);
        }
    }

    fn visit(&mut self, index: usize) {
        self.current = index;
        let current = self.page();
        let mut kept = Vec::new();
        for (other, entry) in self.history.iter().enumerate() {
            let Some(page) = &entry.page else { continue };
            let mut distance = KEPT_PAGES;
            if let Some(live) = page.borrow_mut().as_live() {
                let is_current = current.as_ref().is_some_and(|c| Rc::ptr_eq(c, page));
                live.set_shown(is_current);
                distance = KEPT_LIVE;
            }
            // The answer to a form could only be loaded again by sending the form again.
            if other.abs_diff(index) <= distance || entry.is_answer {
                kept.push(page.clone());
            }
        }
        for entry in &mut self.history {
            // All entries of a page have to stay, or going back to one would start it again.
            entry
                .page
                .take_if(|page| !kept.iter().any(|kept| Rc::ptr_eq(kept, page)));
        }
        self.fit_page();
        self.scroll_by(0);
    }

    /// Lays the current page out again if the terminal's size has changed.
    fn fit_page(&mut self) {
        let is_unfit = |page: Rc<RefCell<Page>>| {
            let page = page.borrow();
            page.is_live() || !page.fits(self.cols, self.rows)
        };
        if self.page().is_some_and(is_unfit) {
            self.refresh();
        }
        self.scroll_by(0);
    }

    /// Lays the current page out again, keeping the same content at the top of the screen.
    fn refresh(&mut self) {
        let Some(page) = self.page() else { return };
        let shows_found = self.shows_found();
        let entry = &mut self.history[self.current];
        let before = entry.scroll;
        match page.borrow_mut().refit(self.cols, self.rows, entry.scroll) {
            Ok(row) => entry.scroll = row,
            Err(message) => self.message = Some(message),
        }
        self.follow_found(before, shows_found);
        self.scroll_by(0);
        self.show_active();
    }

    /// The field or menu that the user is working in.
    fn active(&self) -> Option<NodeId> {
        match &self.mode {
            Mode::Edit { field, .. } => Some(*field),
            Mode::Choose(menu) => Some(menu.select),
            _ => None,
        }
    }

    /// Scrolls to the field or menu that the user is working in, if it is not on screen.
    fn show_active(&mut self) {
        let Some(entry) = self.history.get(self.current) else {
            return;
        };
        let rows = self.active().and_then(|control| {
            let page = entry.page.as_ref()?.borrow();
            Some(page.field_area(control)?.rows.clone())
        });
        if let Some(rows) = rows {
            self.show_rows(rows);
        }
    }

    /// Scrolls to some rows if they are not on screen.
    fn show_rows(&mut self, rows: Range<usize>) {
        let Some(entry) = self.history.get(self.current) else {
            return;
        };
        let is_visible = rows.start >= entry.scroll
            && (rows.end <= entry.scroll + self.rows || rows.start == entry.scroll);
        if !is_visible {
            // Leave some of what comes before it, such as its label.
            let above = self.rows.saturating_sub(rows.len()) / 3;
            self.scroll_to(rows.start.saturating_sub(above));
        }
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
            page.borrow()
                .painting
                .grid
                .height()
                .saturating_sub(self.rows)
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
        let list = self.bookmark_rows().or_else(|| self.file_rows());
        for row in 0..self.rows {
            let _ = write!(out, "\x1b[{};1H", row + 1);
            match (&page, entry) {
                _ if let Some(rows) = &list => {
                    out.push_str(rows.get(row).map_or("\x1b[0m\x1b[K", String::as_str));
                }
                (Some(page), Some(entry)) => {
                    let page = page.borrow();
                    page.painting.grid.write_row(&mut out, entry.scroll + row);
                }
                _ => out.push_str("\x1b[K"),
            }
        }
        self.write_found(&mut out);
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
        let field_cursor = self.write_active(&mut out);
        let _ = write!(out, "\x1b[{};1H\x1b[0;7m", self.rows + 1);
        let cursor = self.write_status(&mut out).or(field_cursor);
        if let Some((row, col)) = cursor {
            let _ = write!(out, "\x1b[{};{}H\x1b[?25h", row + 1, col + 1);
        }
        out
    }

    /// The part of the list of bookmarks that is on screen, if the user is looking at it.
    fn bookmark_rows(&self) -> Option<Vec<String>> {
        let Mode::Bookmarks { filter, picked } = &self.mode else {
            return None;
        };
        let shown = self.bookmarks.search(filter.text());
        let widest = shown.iter().map(|mark| width(&mark.title)).max();
        // Leave room for addresses, which are the only thing that some pages have.
        let space = self.cols.saturating_sub(2);
        let titles = widest.unwrap_or(0).min(space * 3 / 5);
        let first = (picked + 1).saturating_sub(self.rows);
        let rows = shown.iter().enumerate().skip(first).take(self.rows);
        let rows = rows.map(|(index, mark)| {
            let (style, faint) = if index == *picked {
                (ACTIVE, "")
            } else {
                ("\x1b[0m", "\x1b[2m")
            };
            let address = address::readable(&mark.url);
            let address = address.strip_prefix("https://").unwrap_or(&address);
            let gap = if titles == 0 { 0 } else { 2 };
            let title = fit(&icons::shorten(&mark.title, titles), titles) + &" ".repeat(gap);
            let address = fit(address, space.saturating_sub(titles + gap));
            let edge = fit("", (self.cols - space) / 2);
            format!("{style}{edge}{title}{faint}{address}{edge}\x1b[0m")
        });
        Some(rows.collect())
    }

    /// The part of the list of files that is on screen, if the user is choosing one.
    fn file_rows(&self) -> Option<Vec<String>> {
        let Mode::Files(picker) = &self.mode else {
            return None;
        };
        let rows = picker.rows(self.cols, self.rows).into_iter().map(|row| {
            let style = match row {
                Row {
                    is_picked: true, ..
                } => ACTIVE,
                Row { is_faint: true, .. } => "\x1b[0;2m",
                Row { .. } => "\x1b[0m",
            };
            format!("{style}{}\x1b[0m", row.text)
        });
        Some(rows.collect())
    }

    /// Marks what the user has searched for.
    fn write_found(&self, out: &mut String) {
        let (Some(find), Some(page)) = (&self.find, self.page()) else {
            return;
        };
        if let Mode::Bookmarks { .. } | Mode::Files(_) = self.mode {
            return;
        }
        let page = page.borrow();
        let top = self.history[self.current].scroll;
        for (index, found) in find.found.iter().enumerate() {
            let is_current = find.current == Some(index);
            let style = if is_current { FOUND_CURRENT } else { FOUND };
            for (row, cols) in &found.parts {
                if (top..top + self.rows).contains(row) {
                    let text = page.painting.grid.text_in(*row, cols.clone());
                    let (row, col) = (row - top + 1, cols.start + 1);
                    let _ = write!(out, "\x1b[{row};{col}H{style}{text}\x1b[0m");
                }
            }
        }
    }

    /// Draws the field or menu that the user is working in over the page. Gives the row and column
    /// of the cursor if it belongs there.
    fn write_active(&self, out: &mut String) -> Option<(usize, usize)> {
        let page = self.page()?;
        let page = page.borrow();
        let top = self.history.get(self.current)?.scroll;
        let area = page.field_area(self.active()?)?;
        let rows = area.rows.start.max(top)..area.rows.end.min(top + self.rows);
        if rows.is_empty() {
            return None;
        }
        let row = rows.start - top;
        let mut line = |row: usize, col: usize, style: &str, text: &str| {
            let _ = write!(out, "\x1b[{};{}H{style}{text}\x1b[0m", row + 1, col + 1);
        };
        match &self.mode {
            Mode::Edit { field, prompt } => {
                let is_masked = matches!(
                    page.control(*field),
                    Some(Control::Text { masked: true, .. })
                );
                let cols = area.cols.len();
                let view = if is_masked {
                    prompt.masked().view(cols, rows.len())
                } else {
                    prompt.view(cols, rows.len())
                };
                for index in 0..rows.len() {
                    let text = view.lines.get(index).map_or("", String::as_str);
                    line(row + index, area.cols.start, ACTIVE, &fit(text, cols));
                }
                let (cursor_row, cursor_col) = view.cursor;
                Some((row + cursor_row, area.cols.start + cursor_col))
            }
            Mode::Choose(menu) => {
                let shown = menu.shown();
                let chosen = page.chosen(menu.select);
                // Open towards the side that has room.
                let below = self.rows - row - 1;
                let opens_down = below >= shown.len().min(8) || below >= row;
                let count = shown.len().min(if opens_down { below } else { row });
                let start = if opens_down { row + 1 } else { row - count };
                let first = (menu.picked + 1).saturating_sub(count);
                let widest = menu.choices.iter().map(|choice| width(&choice.label));
                let cols = (widest.max().unwrap_or(0) + 3).max(area.cols.len());
                let cols = cols.min(self.cols);
                let col = area.cols.start.min(self.cols - cols);
                for (index, choice) in shown.iter().enumerate().skip(first).take(count) {
                    let mark = if chosen.contains(&choice.id) {
                        '•'
                    } else {
                        ' '
                    };
                    let style = if index == menu.picked { ACTIVE } else { MENU };
                    let text = fit(&format!("{mark} {}", choice.label), cols);
                    line(start + index - first, col, style, &text);
                }
                None
            }
            _ => None,
        }
    }

    /// Draws the status bar. Gives the row and column of the cursor if it belongs there.
    fn write_status(&self, out: &mut String) -> Option<(usize, usize)> {
        let question;
        let count = self.find.as_ref().map(|find| match find.current {
            _ if find.found.is_empty() => "Not found ".to_owned(),
            Some(current) => format!("{} of {} ", current + 1, find.found.len()),
            None => format!("{} found ", find.found.len()),
        });
        let count = count.unwrap_or_default();
        let prompt = match &self.mode {
            Mode::Address(prompt) => {
                Some((" Go to: ", prompt, "An address, or words to search for "))
            }
            Mode::Find { prompt, .. } => Some((" Find: ", prompt, count.as_str())),
            Mode::Question {
                text,
                reply: Some(prompt),
            } => {
                question = fit(&format!(" {text} "), (width(text) + 2).min(self.cols / 2));
                Some((question.as_str(), prompt, ""))
            }
            Mode::Choose(menu) => {
                let is_several = self
                    .page()
                    .is_some_and(|page| page.borrow().takes_several(menu.select));
                let help = if is_several {
                    "Type to search, Enter to add or remove, Esc: done "
                } else {
                    "Type to search, Enter to choose, Esc: cancel "
                };
                Some((" Choose: ", &menu.filter, help))
            }
            Mode::Files(picker) => {
                let help = if picker.wish.several {
                    "Tab: complete, Enter to add or remove, Esc: done "
                } else {
                    "Tab: complete, Enter to choose, Esc: cancel "
                };
                Some((" File: ", &picker.prompt, help))
            }
            Mode::Bookmarks { filter, .. } => Some((
                " Bookmarks: ",
                filter,
                "Type to search, Enter to open, Delete to remove, Esc: close ",
            )),
            _ => None,
        };
        if let (Some((label, prompt, help)), None) = (prompt, &self.message) {
            // What the user types is more important.
            let typed = width(label) + width(prompt.text()) + 1;
            let help = if self.cols >= help.len() + typed.max(30) {
                help
            } else {
                ""
            };
            let space = self.cols.saturating_sub(width(label) + help.len());
            let view = prompt.view(space, 1);
            out.push_str(&fit(label, width(label).min(self.cols)));
            out.push_str(&fit(&view.lines[0], space));
            out.push_str(help);
            out.push_str("\x1b[0m");
            let col = width(label) + view.cursor.1;
            return Some((self.rows, col.min(self.cols - 1)));
        }
        let entry = self.history.get(self.current);
        let position = match (entry, self.last_scroll()) {
            (None, _) => String::new(),
            (_, 0) => "All".into(),
            (Some(entry), last) => format!("{}%", entry.scroll * 100 / last),
        };
        // The keys are only worth showing if they leave enough room for the title.
        let is_live = self.page().is_some_and(|page| page.borrow().is_live());
        let scripts = if is_live { " JS" } else { "" };
        let sent = self.sent().map(|percent| format!(" ↑ {percent}%"));
        let progress = self.saved_part() + &sent.unwrap_or_default();
        let mut right = format!(" {count}{progress}{scripts} {position:>4} ");
        let is_asking = matches!(self.mode, Mode::Question { .. } | Mode::Confirm(_));
        let (keys, enough) = match self.picture(|_| ()) {
            Some(()) => (PICTURE_KEYS, 80),
            None => (KEYS, 110),
        };
        if self.cols >= enough && self.message.is_none() && !is_asking {
            right.insert_str(0, &format!("  {keys} "));
        }
        let space = self.cols.saturating_sub(width(&right));
        let left = if let Mode::Question { text, .. } = &self.mode {
            format!("{text}  (y: yes, n: no)")
        } else if let Mode::Confirm(what) = &self.mode {
            self.confirm_text(what, space.saturating_sub(1))
        } else if let Some(message) = &self.message {
            message.clone()
        } else if let Some(loading) = &self.loading {
            let address = address::readable(&loading.url);
            format!("{} {address}  (Esc to stop)", loading.label)
        } else if self.export.is_some() {
            "Opening the image in another program".into()
        } else if let Mode::Hints { kind, .. } = self.mode {
            match kind {
                Hint::Action => "Type a label to pick it  (Esc to cancel)",
                Hint::Image => "Type a label to open its image  (Esc to cancel)",
            }
            .into()
        } else if let Mode::Edit { field, .. } = self.mode {
            let page = self.page();
            match page.and_then(|page| page.borrow().control(field)) {
                Some(Control::Text {
                    multiline: true, ..
                }) => "Type your text  (Tab: next field, Esc: done)",
                _ => "Enter to send  (Tab: next field, Esc: done)",
            }
            .into()
        } else if let Some(entry) = entry {
            let title = self
                .page()
                .map(|page| page.borrow().title.clone())
                .unwrap_or_default();
            let address = address::readable(&entry.url);
            if title.is_empty() {
                address
            } else {
                format!("{title}  {address}")
            }
        } else {
            "Press o to open an address, or q to quit".into()
        };
        out.push_str(&fit(&format!(" {left}"), space));
        out.push_str(&fit(&right, self.cols - space));
        out.push_str("\x1b[0m");
        None
    }
}

/// What the user answers, if the key is an answer.
fn yes_or_no(key: KeyEvent) -> Option<bool> {
    match key.code {
        KeyCode::Char('y' | 'Y') | KeyCode::Enter => Some(true),
        KeyCode::Char('n' | 'N') | KeyCode::Esc => Some(false),
        _ => None,
    }
}

/// Text from a page for the status bar.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What scripts call a key, if they know it.
fn key_name(key: KeyEvent) -> String {
    let is_shortcut = key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let name = match key.code {
        KeyCode::Char(c) if !is_shortcut => return c.into(),
        KeyCode::Enter => "Enter",
        KeyCode::Backspace => "Backspace",
        KeyCode::Delete => "Delete",
        KeyCode::Left => "ArrowLeft",
        KeyCode::Right => "ArrowRight",
        KeyCode::Up => "ArrowUp",
        KeyCode::Down => "ArrowDown",
        KeyCode::Home => "Home",
        KeyCode::End => "End",
        _ => "",
    };
    name.into()
}

/// The row that an address's `#fragment` points to.
fn fragment_row(page: &Page, url: &Url) -> Option<usize> {
    let fragment = url.fragment()?;
    if fragment.is_empty() || fragment == "top" {
        return Some(0);
    }
    let decoded = String::from_utf8_lossy(&address::percent_decode(fragment)).into_owned();
    let anchors = &page.painting.anchors;
    anchors
        .get(fragment)
        .or_else(|| anchors.get(&decoded))
        .copied()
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
mod live_tests;
#[cfg(test)]
mod tests;
