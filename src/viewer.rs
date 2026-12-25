//! The interactive browser.

use std::cell::RefCell;
use std::fmt::Write;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use blitz_dom::NodeId;
use blitz_traits::net::{Method, Request};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::time::{Instant, sleep, sleep_until};
use url::{Position, Url};

use crate::address;
use crate::external::{self, Exports};
use crate::forms::{Choice, Control};
use crate::grid::Spot;
use crate::net::Jar;
use crate::page::{Loader, Page};
use crate::paint::Action;
use crate::prompt::Prompt;
use crate::screen::{Screen, fit, width};

const KEYS: &str = "f:pick  Tab:type  i:image  o:open  H:back  q:quit";
/// Black on light yellow, for the field or menu that the user is working in.
const ACTIVE: &str = "\x1b[0;38;2;0;0;0;48;2;255;240;170m";
/// Black on gray, for the rest of a menu.
const MENU: &str = "\x1b[0;38;2;0;0;0;48;2;215;215;215m";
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
    /// Whether the page is a server's answer to a form, which must not be sent again unasked.
    is_answer: bool,
}

enum Mode {
    Normal,
    Hints {
        kind: Hint,
        hints: Vec<(String, Spot)>,
        typed: String,
    },
    Address(Prompt),
    /// Typing in a text field on the page.
    Edit {
        field: NodeId,
        prompt: Prompt,
    },
    Choose(Menu),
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
    /// Whether this sends a form that may change something on the server.
    is_post: bool,
    target: Target,
    page: Work<Page>,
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
    let loader = Loader::new(Jar::open_default())?;
    let explain = |error: io::Error| format!("the terminal is not usable: {error}");
    let (cols, rows) = crossterm::terminal::size().map_err(explain)?;
    let screen = Screen::enter().map_err(explain)?;
    let mut events = read_events();
    let mut viewer = Viewer::new(cols, rows, loader);
    match url {
        Some(url) => viewer.load(Request::get(url), Target::New),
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
    fn new(cols: u16, rows: u16, loader: Loader) -> Self {
        let mut viewer = Self {
            message: loader.cookie_problem(),
            loader,
            history: Vec::new(),
            current: 0,
            mode: Mode::Normal,
            loading: None,
            export: None,
            exports: Rc::default(),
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
                if let Mode::Address(prompt)
                | Mode::Edit { prompt, .. }
                | Mode::Choose(Menu { filter: prompt, .. }) = &mut self.mode
                {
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
            Mode::Edit { field, prompt } => self.edit_key(key, field, prompt),
            Mode::Choose(menu) => self.menu_key(key, menu),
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
            KeyCode::Char('r') if !control => match self.history.get(self.current) {
                Some(entry) if entry.is_answer => {
                    self.message =
                        Some("This page answers a form. Go back to send the form again".into());
                }
                Some(entry) => {
                    let request = Request::get(entry.url.clone());
                    self.load(request, Target::Existing(self.current));
                }
                None => {}
            },
            KeyCode::Char('o') => self.mode = Mode::Address(Prompt::default()),
            KeyCode::Char('O') => {
                let url = self
                    .history
                    .get(self.current)
                    .map(|entry| entry.url.to_string());
                self.mode = Mode::Address(Prompt::new(url.unwrap_or_default()));
            }
            KeyCode::Char('f') => self.show_hints(Hint::Action),
            KeyCode::Char('i') => self.show_hints(Hint::Image),
            KeyCode::Tab => self.next_field(None, false),
            KeyCode::BackTab => self.next_field(None, true),
            _ => {}
        }
        Flow::Continue
    }

    fn edit_key(&mut self, key: KeyEvent, field: NodeId, mut prompt: Prompt) {
        let Some(page) = self.page() else { return };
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
            Some((field, _)) => self.use_control(*field),
            None => self.message = Some("No text fields on this page".into()),
        }
    }

    fn use_control(&mut self, control: NodeId) {
        let Some(page) = self.page() else { return };
        let kind = page.borrow().control(control);
        match kind {
            Some(Control::Text { multiline, .. }) => {
                let text = page.borrow().text(control);
                let prompt = if multiline {
                    Prompt::multiline(text)
                } else {
                    Prompt::new(text)
                };
                self.mode = Mode::Edit {
                    field: control,
                    prompt,
                };
                self.show_active();
            }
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
            Some(Control::File) => self.message = Some("Files cannot be uploaded yet".into()),
            None => {}
        }
    }

    fn submit(&mut self, control: NodeId) {
        let Some(page) = self.page() else { return };
        let request = page.borrow().submit(control);
        match request {
            Ok(request) => self.load(request, Target::New),
            Err(message) => self.message = Some(message),
        }
    }

    fn menu_key(&mut self, key: KeyEvent, mut menu: Menu) {
        let last = menu.shown().len().saturating_sub(1);
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Up | KeyCode::BackTab => menu.picked = menu.picked.saturating_sub(1),
            KeyCode::Char('p') if control => menu.picked = menu.picked.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => menu.picked = (menu.picked + 1).min(last),
            KeyCode::Char('n') if control => menu.picked = (menu.picked + 1).min(last),
            KeyCode::PageUp => menu.picked = menu.picked.saturating_sub(self.rows / 2),
            KeyCode::PageDown => menu.picked = (menu.picked + self.rows / 2).min(last),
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
            _ => {
                let before = menu.filter.text().to_owned();
                menu.filter.key(key);
                if menu.filter.text() != before {
                    menu.picked = 0;
                }
            }
        }
        self.mode = Mode::Choose(menu);
    }

    fn report(&mut self, result: Result<(), String>) {
        if let Err(message) = result {
            self.message = Some(message);
        }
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
                    Ok(url) => self.open(url),
                    Err(message) => self.message = Some(message),
                }
            }
            Some(Action::Use(control)) => self.use_control(control),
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
            return self.load(Request::get(url), Target::New);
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
            }),
            None => {
                self.message = Some(format!(
                    "This page has no part named {}",
                    &url[Position::BeforeFragment..]
                ));
            }
        }
    }

    fn load(&mut self, request: Request, target: Target) {
        let loader = self.loader.clone();
        self.loading = Some(Loading {
            url: request.url.clone(),
            is_post: request.method == Method::POST,
            target,
            page: Box::pin(loader.load(request, self.cols, self.rows, IMAGE_PATIENCE)),
        });
    }

    fn loaded(&mut self, result: Result<Page, String>) {
        let Some(loading) = self.loading.take() else {
            return;
        };
        let page = match result {
            Ok(page) => page,
            Err(message) => {
                self.message = Some(message);
                return;
            }
        };
        // Everything but the address prompt belongs to the page that was on screen.
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Address(prompt) => self.mode = Mode::Address(prompt),
            Mode::Edit { field, prompt } => self.keep_text(field, &prompt),
            _ => {}
        }
        let problem = page.problem.clone();
        if let Some(problem) = problem.or_else(|| self.loader.cookie_problem()) {
            self.message = Some(problem);
        }
        let url = page.url.clone();
        // Servers often answer a form by sending the browser on to an ordinary page.
        let is_answer = loading.is_post && url == loading.url;
        let row = fragment_row(&page, &url).unwrap_or(0);
        let page = Some(Rc::new(RefCell::new(page)));
        match loading.target {
            Target::Existing(index) if index < self.history.len() => {
                let entry = &mut self.history[index];
                (entry.url, entry.page, entry.is_answer) = (url, page, is_answer);
                self.visit(index);
            }
            _ => self.push(Entry {
                url,
                page,
                scroll: row,
                is_answer,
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
            let request = Request::get(self.history[index].url.clone());
            self.load(request, Target::Existing(index));
        }
    }

    fn visit(&mut self, index: usize) {
        self.current = index;
        for (other, entry) in self.history.iter_mut().enumerate() {
            // The answer to a form could only be loaded again by sending the form again.
            if other.abs_diff(index) > KEPT_PAGES && !entry.is_answer {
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
            .is_some_and(|page| page.borrow().painting.grid.cols != self.cols)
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
        let Some(rows) = rows else { return };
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
        for row in 0..self.rows {
            let _ = write!(out, "\x1b[{};1H", row + 1);
            match (&page, entry) {
                (Some(page), Some(entry)) => {
                    let page = page.borrow();
                    page.painting.grid.write_row(&mut out, entry.scroll + row);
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
        let field_cursor = self.write_active(&mut out);
        let _ = write!(out, "\x1b[{};1H\x1b[0;7m", self.rows + 1);
        let cursor = self.write_status(&mut out).or(field_cursor);
        if let Some((row, col)) = cursor {
            let _ = write!(out, "\x1b[{};{}H\x1b[?25h", row + 1, col + 1);
        }
        out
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
        let prompt = match &self.mode {
            Mode::Address(prompt) => Some((" Go to: ", prompt, "")),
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
            _ => None,
        };
        if let (Some((label, prompt, help)), None) = (prompt, &self.message) {
            let help = if self.cols >= 80 { help } else { "" };
            let space = self.cols.saturating_sub(label.len() + help.len());
            let view = prompt.view(space, 1);
            out.push_str(&fit(label, label.len().min(self.cols)));
            out.push_str(&fit(&view.lines[0], space));
            out.push_str(help);
            out.push_str("\x1b[0m");
            let col = label.len() + view.cursor.1;
            return Some((self.rows, col.min(self.cols - 1)));
        }
        let entry = self.history.get(self.current);
        let left = if let Some(message) = &self.message {
            message.clone()
        } else if let Some(loading) = &self.loading {
            let what = if loading.is_post {
                "Sending the form to"
            } else {
                "Loading"
            };
            format!("{what} {}  (Esc to stop)", loading.url)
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
        None
    }
}

/// The row that an address's `#fragment` points to.
fn fragment_row(page: &Page, url: &Url) -> Option<usize> {
    let fragment = url.fragment()?;
    if fragment.is_empty() || fragment == "top" {
        return Some(0);
    }
    let decoded = percent_decode(fragment);
    let anchors = &page.painting.anchors;
    anchors
        .get(fragment)
        .or_else(|| anchors.get(&decoded))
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
