//! The interactive browser.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write;
use std::future::poll_fn;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use blitz_traits::net::{Method, Request};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::Notify;
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::time::{Instant, sleep, sleep_until};
use url::{Position, Url};

use crate::address::{self, Wish};
use crate::bookmarks::Bookmarks;
use crate::downloads::parts::{Shelf, Unfinished};
use crate::downloads::{self, Download, Failure, Offer, size_text};
use crate::external::{self, Exports, Programs};
use crate::files;
use crate::find::{Found, PageText};
use crate::forms::{self, Choice, Control};
use crate::gallery::{Gallery, Hung, clear_behind_texts, clear_markers};
use crate::grid::{Id, Marked, Marks, Spot};
use crate::icons;
use crate::keys::{Command, Keys};
use crate::labels::{self, Label};
use crate::logins::is_private;
use crate::net::lock;
use crate::page::frames::{Element, FrameId, FramePlace, Goal, News};
use crate::page::{Allow, Caller, Loader, Manner, Page, Visit};
use crate::paint::{Action, Area};
use crate::palette::Palette;
use crate::paper::{Paper, Zoom};
use crate::picker::{Picker, Row, Step};
use crate::player::{Inside, Out, Player};
use crate::prompt::Prompt;
use crate::refresh::Next;
use crate::saved::SavedFiles;
use crate::screen::{Clip, Screen, first_shown, fit, shorten, shorten_middle, width};
use crate::session::Session;
use crate::settings::{Colors, Settings};
use crate::storage::site_name;
use crate::terminal::Terminal;
use crate::visited::Visited;
use crate::wire::{FileWish, Focus, FromPage, Pointed, Reuse, ToPage, Typed, Upload, View, Window};
use areas::{Chosen, Places};
use leads::{Hints, Pointer};
use lists::{List, Listing};
use mouse::{Place, Press};
use notes::Reading;
use playing::{Loudness, Pick, Show, show_news, terminal_out};
use selecting::{DRAG_PAUSE, Selection};
use suggestions::Suggestions;
use tabs::{Presence, Tab, unseen_loaded};
use ties::awake_news;
use widths::Widened;

/// What the status bar says about keys.
type KeyList = &'static [(&'static [Command], &'static str)];

const KEYS: KeyList = &[
    (&[Command::Pick], "pick"),
    (&[Command::PickInTab], "in tab"),
    (&[Command::NextField], "type"),
    (&[Command::Find], "find"),
    (&[Command::Open], "open"),
    (&[Command::Scripts], "scripts"),
    (&[Command::Back], "back"),
    (&[Command::Quit], "quit"),
];
/// The same if there are several tabs.
const TAB_KEYS: KeyList = &[
    (&[Command::Pick], "pick"),
    (&[Command::PickInTab], "in tab"),
    (&[Command::NextTab, Command::PreviousTab], "switch"),
    (&[Command::CloseTab], "close"),
    (&[Command::Find], "find"),
    (&[Command::Open], "open"),
    (&[Command::Back], "back"),
    (&[Command::Quit], "quit"),
];
/// The same while the user sees only the article of a page.
const ARTICLE_KEYS: KeyList = &[
    (&[Command::Article], "whole page"),
    (&[Command::Pick], "pick"),
    (&[Command::PickInTab], "in tab"),
    (&[Command::Find], "find"),
    (&[Command::Open], "open"),
    (&[Command::Back], "back"),
    (&[Command::Quit], "quit"),
];
/// The same for a picture that the user has opened by itself.
const PICTURE_KEYS: KeyList = &[
    (&[Command::SavePicture], "save"),
    (&[Command::Image], "image viewer"),
    (&[Command::Back], "back"),
    (&[Command::Quit], "quit"),
];
/// The same for a PDF.
const PAPER_KEYS: KeyList = &[
    (&[Command::Contents], "contents"),
    (&[Command::Article], "only text"),
    (&[Command::Find], "find"),
    (&[Command::SavePicture], "save"),
    (&[Command::Image], "other program"),
    (&[Command::Back], "back"),
    (&[Command::Quit], "quit"),
];
/// The same while the user only sees its text.
const PAPER_TEXT_KEYS: KeyList = &[
    (&[Command::Article], "as printed"),
    (&[Command::Find], "find"),
    (&[Command::SavePicture], "save"),
    (&[Command::Back], "back"),
    (&[Command::Quit], "quit"),
];
/// What the user reads when the process of a page has ended.
const STOPPED: &str = "This page has stopped working";
/// How long a page waits for images before it is shown without them.
const IMAGE_PATIENCE: Duration = Duration::from_millis(100);
/// How soon those that were a bit late are added.
const FIRST_REFRESH: Duration = Duration::from_millis(250);
/// How often a page is laid out again while images arrive.
const REFRESH: Duration = Duration::from_millis(700);
/// The user waits this long at most for a new layout of a page before they go on with the old one.
const LAYOUT_PATIENCE: Duration = Duration::from_millis(100);
/// Terminals ignore or cut off what is longer than about 100,000 letters, and it takes four for three bytes.
const LONGEST_COPY: usize = 64 * 1024;
const NO_FOLDER: &str = "There is no folder to save this file in";
/// How often the status bar shows how far downloads are.
const PROGRESS: Duration = Duration::from_millis(500);
/// The tabs are written down when nothing has happened for this long.
const CALM: Duration = Duration::from_secs(1);
/// If something happens all the time, they are written down after this long.
const LONGEST_UNSAVED: Duration = Duration::from_secs(10);
/// How long it takes at most until the page around a frame has made room for what has arrived in there.
const SETTLING: Duration = Duration::from_secs(1);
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
    /// The tab that the user sees.
    tab: Tab,
    /// The tabs before and after it.
    others: Vec<Tab>,
    /// How many of these come before it.
    place: usize,
    /// How many tabs the user has opened from this one since they came here.
    opened: usize,
    /// The tabs that can be brought back, and where they were.
    closed: Vec<(usize, Tab)>,
    mode: Mode,
    /// What the user has searched for last, maybe on another page.
    last_find: String,
    /// When the user last pressed a key or used the mouse.
    last_key: Instant,
    /// When the page on screen came, or when its scripts last gave it another address.
    moved: Instant,
    press: Option<Press>,
    selection: Option<Selection>,
    /// The area that the keys scroll. Without one, they scroll the page.
    chosen: Option<Chosen>,
    widened: Option<Widened>,
    /// Where the mouse is while the user selects text with it.
    drag: Option<Place>,
    pointer: Option<Pointer>,
    /// The page that knows where the mouse is, and the frame.
    pointed: Option<(Weak<RefCell<Page>>, FrameId)>,
    /// An image or a file on its way to another program.
    export: Option<Work<()>>,
    exports: Rc<RefCell<Exports>>,
    /// The other programs of the user.
    programs: Programs,
    player: Player,
    /// Whether videos have their place on the page. If not, they have a window.
    plays_inside: bool,
    /// What plays there now.
    show: Option<Show>,
    /// Whether videos without sound play while the mouse is on them.
    moves_clips: bool,
    /// The one that the mouse is on.
    pick: Option<Pick>,
    /// A player that waits for something to play, and since when.
    spare: Option<(Inside, Instant)>,
    /// How loud that was the last time.
    loudness: Option<Loudness>,
    /// Where the frames of videos go.
    out: Out,
    /// Where files go that the user saves.
    folder: Option<PathBuf>,
    /// The file with what the user has decided on.
    settings: Option<PathBuf>,
    /// The folder where the user has last chosen a file for a page, as they would type it.
    source: String,
    /// Files that the user has not been asked about yet.
    offers: VecDeque<Box<Offer>>,
    downloads: Vec<Download>,
    /// The file that was saved last.
    saved_file: Option<PathBuf>,
    /// The files that are complete.
    saved_files: SavedFiles,
    /// Those of which only the start is here, while the user looks at the list of files.
    starts: Vec<Unfinished>,
    /// Files of which only the start is here.
    shelf: Arc<Shelf>,
    /// Those that the user has not been asked about yet.
    unfinished: VecDeque<Unfinished>,
    bookmarks: Bookmarks,
    visited: Visited,
    /// Keeps the tabs for the next time.
    session: Session,
    /// Whether the user has started Ocelot for a look at one page. That is only worth keeping if there are
    /// more tabs.
    is_quick: bool,
    /// Whether the user has pressed Enter in the text field that they are in, and nothing since.
    has_entered: bool,
    message: Option<String>,
    /// What the user wants to have on the clipboard.
    copied: Option<(Clip, String)>,
    /// A message that has to wait until the user is done with what they are typing.
    unread: Option<String>,
    /// What to do with a PDF as soon as the last thing that the user has filled in is in there.
    until_filled: Option<Command>,
    /// PDFs that are being saved: the name of each new file, and which edition of which page it has.
    filled_files: Vec<(String, Weak<RefCell<Page>>, usize)>,
    /// What the user has been asked since they last did something else than answer.
    questions: usize,
    /// How long to wait for a new layout of a page. Without a limit, nothing else happens until it is there.
    patience: Option<Duration>,
    /// Whether the user prefers dark pages.
    is_dark: bool,
    keys: Keys,
    palette: Palette,
    /// The pictures that the terminal draws itself.
    gallery: Gallery,
    /// Whether titles have letters that are two rows high.
    has_large_titles: bool,
    /// Whether some areas of a page scroll by themselves.
    has_panes: bool,
    cols: usize,
    /// All rows of the terminal.
    height: usize,
    /// Rows for the page. The status bar takes one more, and so does the bar with the tabs.
    rows: usize,
}

struct Entry {
    url: Url,
    /// Shared by neighbouring entries that show different parts of the same page.
    page: Option<Rc<RefCell<Page>>>,
    scroll: usize,
    /// Whether the page is a server's answer to a form, which must not be sent again unasked.
    is_answer: bool,
    /// Whether the list of visited pages has this one.
    is_noted: bool,
    /// What the page's scripts call this entry. The one that the page started with is zero.
    state: u32,
    /// Where the frames of the page were when the user left this entry.
    frames: Vec<FramePlace>,
    /// The same for the areas that scroll by themselves.
    areas: Places,
    /// Whether the user wants to see only the article of the page.
    is_article: bool,
}

enum Mode {
    Normal,
    Hints(Hints),
    Address {
        prompt: Prompt,
        /// Whether to open it in a new tab.
        in_tab: bool,
        suggestions: Suggestions,
    },
    /// Typing what to search for on the page.
    Find {
        prompt: Prompt,
        /// Where the page and its areas were before.
        start: Start,
    },
    /// Moving a cursor over the page to select text.
    Select,
    /// Using the player of what plays on the page.
    Play,
    /// Typing in a text field on the page.
    Edit {
        field: Element,
        prompt: Prompt,
    },
    Choose(Menu),
    /// Choosing files for the page, or for a frame of it. Shows a list of them instead of the page.
    Files(FrameId, Picker),
    /// Looking at a list instead of the page.
    List(Listing),
    /// Reading a note that somebody has put on a page of a PDF.
    Note(Reading),
    /// Answering something that the page wants to know.
    Question {
        /// Where the page is that wants to know.
        frame: FrameId,
        text: String,
        /// Nothing if it can only be yes or no.
        reply: Option<Prompt>,
    },
    /// Logging in to the server of the current page.
    Login {
        /// Nothing while this is what the user is typing. After that comes the password.
        name: Option<String>,
        prompt: Prompt,
        /// Whether the server did not accept what they have typed before.
        is_again: bool,
    },
    /// Typing the password of a PDF that the tab has got.
    Unlock(Prompt),
    /// Answering something that Ocelot wants to know.
    Confirm(Confirm),
}

/// What happens if the user says yes.
enum Confirm {
    Save(Box<Offer>),
    /// Goes on with a file of which only the start is here.
    GoOnSaving(Box<Unfinished>),
    StopSaving,
    /// Forgets which pages the user has been to.
    Forget,
    Quit {
        /// Whether to forget the tabs.
        forgets: bool,
    },
    /// Loses what the user has filled in on the PDF with this name.
    Lose(String, Loss),
}

/// What the user wants although something is lost then.
#[derive(Clone, Copy)]
pub enum Loss {
    Tab(tabs::TabId),
    Reload(Reuse),
    Switch(Switch),
}

/// Where everything was on the page before the user has typed what to search for.
#[derive(Clone)]
struct Start {
    row: usize,
    places: Places,
    /// How far the boxes have scrolled sideways that have their original width.
    slides: Vec<(blitz_dom::NodeId, usize)>,
}

/// A search on the current page.
struct Find {
    text: String,
    found: Vec<Found>,
    /// Position among these of the one that the user has got to.
    current: Option<usize>,
    /// Which drawing of the page this is about.
    drawing: usize,
    /// The letters of that drawing, while the user types.
    page_text: Option<PageText>,
    /// The row at the top of the screen when the search started.
    start: usize,
    /// Whether the user wants to know what comes of it once all frames have arrived.
    is_awaited: bool,
}

/// An open menu on the page.
struct Menu {
    select: Element,
    choices: Vec<Choice>,
    /// Only choices that contain this text are shown.
    filter: Prompt,
    /// Position among the choices that are shown.
    picked: usize,
}

/// Where the list of a menu is on screen.
struct MenuArea {
    rows: Range<usize>,
    cols: Range<usize>,
    /// Position of the first choice in it among the ones that are shown.
    first: usize,
}

/// What the user is typing in the status bar.
struct PromptLine<'a> {
    label: String,
    prompt: &'a Prompt,
    /// Whether nobody should see what it is.
    is_masked: bool,
    /// How many cells there are for it.
    space: usize,
    help: String,
}

/// What the status bar shows if the user is not typing there.
struct Status {
    left: String,
    right: String,
    /// The names of keys on the right, and where they start.
    keys: (usize, String),
    /// The columns that stand for the time of a video, from its start to its end.
    bar: Option<Range<usize>>,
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
    target: Target,
    page: Work<Visit>,
    /// Ends the loading early if the user wants to see what there is.
    wanted: Option<Rc<Notify>>,
    /// The page that has opened the tab, if the new one may know it.
    caller: Option<Caller>,
}

type Work<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;

/// What the letters on screen point to.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hint {
    Action,
    /// Links to open in a new tab.
    Tab,
    /// Links to copy the address of.
    Copy,
    Image,
    /// Videos and sounds.
    Video,
    /// Boxes that can have their original width.
    Width,
}

/// Where a page goes in the history once it has loaded.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    New,
    Existing(usize),
    /// Back to the current entry, where the user has seen it already.
    Back,
}

#[derive(PartialEq, Debug)]
enum Flow {
    Continue,
    Quit,
}

/// Runs the browser until the user quits. Without an address it starts with the tabs from the last time,
/// or by asking for an address.
pub async fn run(url: Option<Url>) -> Result<(), String> {
    let loader = Loader::open(false)?;
    let explain = |error: io::Error| format!("the terminal is not usable: {error}");
    let (cols, rows) = crossterm::terminal::size().map_err(explain)?;
    let screen = Screen::enter().map_err(explain)?;
    let terminal = Terminal::ask();
    let mut events = read_events();
    let mut viewer = Viewer::new(cols, rows, loader);
    viewer.patience = Some(LAYOUT_PATIENCE);
    let bookmarks = files::data_dir().ok().map(|dir| dir.join("bookmarks"));
    viewer.bookmarks = Bookmarks::open(bookmarks);
    viewer.folder = files::downloads_dir().ok();
    let unfinished = files::data_dir().ok().map(|dir| dir.join("downloads"));
    viewer.shelf = Arc::new(Shelf::open(unfinished));
    viewer.unfinished = viewer.shelf.free().into();
    viewer.programs = Programs::open();
    viewer.player = Player::new(viewer.programs.clone());
    viewer.settings = files::config_dir().ok().map(|dir| dir.join("settings"));
    let settings = Settings::read(viewer.settings.as_deref());
    viewer.is_dark = match settings.as_ref().map(|settings| settings.colors) {
        Ok(Colors::Light) => false,
        Ok(Colors::Dark) => true,
        Ok(Colors::Terminal) | Err(_) => terminal.is_dark(),
    };
    let wants_blocks = settings
        .as_ref()
        .is_ok_and(|settings| !settings.sharp_pictures);
    if let Some(skills) = terminal.skills().filter(|_| !wants_blocks) {
        viewer.gallery.open(skills);
    }
    let wants_window = settings.as_ref().is_ok_and(|settings| settings.windows);
    viewer.plays_inside = terminal.shows_videos() && !wants_window;
    let wants_rest = settings.as_ref().is_ok_and(|settings| !settings.motion);
    viewer.gallery.let_move(!wants_rest);
    viewer.moves_clips = !wants_rest;
    let wants_small = settings
        .as_ref()
        .is_ok_and(|settings| !settings.large_titles);
    viewer.has_large_titles = terminal.draws_large_letters() && !wants_small;
    viewer.has_panes = !settings
        .as_ref()
        .is_ok_and(|settings| !settings.areas_scroll);
    if !settings.as_ref().is_ok_and(|settings| !settings.mouse) {
        screen.listen_to_mouse().map_err(explain)?;
    }
    if !settings.as_ref().is_ok_and(|settings| !settings.remember) {
        let dir = files::data_dir().ok().map(|dir| dir.join("tabs"));
        viewer.session = Session::new(dir);
    }
    // Without knowing what the user wants, it is better not to write down where they go.
    if settings.as_ref().is_ok_and(|settings| settings.history) {
        let file = files::data_dir().ok().map(|dir| dir.join("history"));
        viewer.visited = Visited::open(file);
        let file = files::data_dir().ok().map(|dir| dir.join("saved"));
        viewer.saved_files = SavedFiles::open(file);
    }
    match settings {
        Ok(settings) => (viewer.keys, viewer.palette) = (settings.keys, settings.palette),
        Err(message) => viewer.unread = Some(message),
    }
    viewer.start(url);
    let result = browse(&mut viewer, &screen, &mut events).await;
    viewer.finish_show();
    // There may be nobody left to tell.
    let _ = screen.send(&viewer.gallery.close());
    viewer.remember();
    viewer.visited.finish();
    result
}

async fn browse(
    viewer: &mut Viewer,
    screen: &Screen,
    events: &mut UnboundedReceiver<Event>,
) -> Result<(), String> {
    let explain = |error: io::Error| format!("the terminal is not usable: {error}");
    let end = told_to_end();
    let mut refresh_at = Instant::now();
    // Since when there has been something that is not written down.
    let mut unsaved: Option<Instant> = None;
    let mut shown_frame = String::new();
    // Whether nothing else has happened since then. The mouse mostly moves over nothing new.
    let mut has_only_moved = false;
    loop {
        viewer.tend_ties();
        viewer.give_news();
        viewer.tell_scroll();
        viewer.go_on_finding();
        viewer.go_on_selecting();
        viewer.tend_clip();
        viewer.tend_show();
        let hung = viewer.hang_pictures();
        let frame = viewer.frame_with(&hung);
        let news = match has_only_moved {
            true => viewer.news_in(&frame, &shown_frame),
            false => &frame,
        };
        let pictures = viewer.gallery.take_news();
        if !pictures.is_empty() {
            screen.send(&pictures).map_err(explain)?;
        }
        if !news.is_empty() {
            screen.show(news).map_err(explain)?;
        }
        let rest = viewer.direct_show();
        if !rest.is_empty() {
            screen.send(&rest).map_err(explain)?;
        }
        shown_frame = frame;
        let page = viewer.changing_page();
        let shown_again = page.clone();
        let shown = viewer.page();
        let can_listen = page.is_some() && viewer.can_listen();
        let awake = viewer.awake_pages();
        let (can_notice, sees_files) = (viewer.can_notice(), viewer.sees_files());
        let uploads = viewer.loader.uploads();
        let has_progress = viewer.is_busy()
            || viewer.is_searching_frames()
            || viewer.next(|next| next.is_same) == Some(false)
            || viewer.awaits_article();
        let is_idle = viewer.is_idle();
        let pause = viewer.gallery.pause();
        let is_dragging = viewer.drag_direction().is_some();
        let show_pause = viewer.show_pause();
        let rest_pause = viewer.rest_pause();
        let spare_pause = viewer.spare_pause();
        let save_at = unsaved.map(|since| (Instant::now() + CALM).min(since + LONGEST_UNSAVED));
        let mut is_saved = false;
        has_only_moved = false;
        tokio::select! {
            () = end.notified() => return Ok(()),
            () = sleep_until(save_at.unwrap_or_else(Instant::now)), if save_at.is_some() => {
                viewer.remember();
                is_saved = true;
            }
            event = events.recv() => {
                // Handle everything that is waiting before drawing again, so that holding a key
                // or dragging the window's edge does not fall behind.
                let mut event = Some(event.ok_or("the terminal was closed")?);
                has_only_moved = true;
                let mut has_new_size = false;
                while let Some(next) = event {
                    has_new_size |= matches!(next, Event::Resize(..));
                    has_only_moved &= mouse::is_move(&next);
                    let flow = viewer.event(next);
                    if let Some((clip, text)) = viewer.copied.take() {
                        screen.copy(clip, &text).map_err(explain)?;
                    }
                    if flow == Flow::Quit {
                        return Ok(());
                    }
                    event = events.try_recv().ok();
                }
                if has_new_size {
                    viewer.gallery.measure();
                }
                viewer.fit_page();
            }
            result = finished(viewer.tab.loading.as_mut().map(|loading| &mut loading.page)) => {
                viewer.loaded(result);
                refresh_at = Instant::now() + FIRST_REFRESH;
            }
            (index, result) = unseen_loaded(&mut viewer.others, viewer.last_key) => {
                viewer.loaded_unseen(index, result);
            }
            result = finished(viewer.export.as_mut()) => {
                viewer.export = None;
                viewer.message = result.err();
            }
            result = downloads::finished(&mut viewer.downloads), if can_notice || sees_files => {
                viewer.saved(result);
            }
            problem = viewer.player.problem(), if can_notice => viewer.message = Some(problem),
            end = show_news(viewer.show.as_mut()) => {
                // Often only a second has passed.
                has_only_moved = end.is_none();
                viewer.follow_show(end);
            }
            () = sleep(show_pause.unwrap_or_default()), if show_pause.is_some() => {}
            () = sleep(spare_pause.unwrap_or_default()), if spare_pause.is_some() => {
                has_only_moved = true;
                viewer.spare = None;
            }
            () = sleep(rest_pause.unwrap_or_default()), if rest_pause.is_some() => {
                // The page says itself what is different then.
                has_only_moved = true;
                viewer.rest_pointer();
            }
            () = sleep(PROGRESS), if has_progress => viewer.check_article(),
            () = uploads.started() => {}
            () = sleep(pause.unwrap_or_default()), if pause.is_some() => {}
            () = sleep(DRAG_PAUSE), if is_dragging => viewer.scroll_for_drag(),
            (frame, news) = page_news(shown.clone(), can_listen) => viewer.take_news(frame, news),
            (tab, frame, news) = awake_news(awake) => {
                viewer.take_awake_news(tab, frame, news);
            }
            request = page_leaves(shown, is_idle) => viewer.go_on(request),
            () = late_images(page, refresh_at) => {
                viewer.refresh();
                refresh_at = Instant::now() + REFRESH;
            }
            () = refitted(shown_again) => {
                viewer.show_refit(Some(Duration::ZERO));
                viewer.check_article();
                refresh_at = Instant::now() + REFRESH;
            }
        }
        unsaved = match is_saved {
            true => None,
            false if has_only_moved => unsaved,
            false => unsaved.or_else(|| Some(Instant::now())),
        };
    }
}

/// Says when the terminal is closed or the computer shuts down.
fn told_to_end() -> Arc<Notify> {
    let end = Arc::new(Notify::new());
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        /// Somebody who closes a window does not want to wait for a page.
        const PATIENCE: Duration = Duration::from_secs(3);
        let end = end.clone();
        let signals = (
            signal(SignalKind::hangup()),
            signal(SignalKind::terminate()),
        );
        if let (Ok(mut hangup), Ok(mut terminate)) = signals {
            tokio::spawn(async move {
                tokio::select! {
                    _ = hangup.recv() => {}
                    _ = terminate.recv() => {}
                }
                end.notify_one();
                sleep(PATIENCE).await;
                std::process::exit(1);
            });
        }
    }
    end
}

/// Waits for something to finish, or forever if there is nothing.
async fn finished<T>(work: Option<&mut Work<T>>) -> Result<T, String> {
    match work {
        Some(work) => work.as_mut().await,
        None => std::future::pending().await,
    }
}

/// The next thing that happens to a page or in one of its frames. If the user cannot take notice of it
/// now, this only goes on with loading.
async fn page_news(page: Option<Rc<RefCell<Page>>>, can_listen: bool) -> (FrameId, News) {
    let Some(page) = page else {
        return std::future::pending().await;
    };
    poll_fn(|cx| {
        let mut page = page.borrow_mut();
        if can_listen {
            return page.poll_news(cx);
        }
        page.poll_loading(cx);
        Poll::Pending
    })
    .await
}

/// Waits until a page goes to another one by itself, as long as the user is not in the middle of something.
async fn page_leaves(page: Option<Rc<RefCell<Page>>>, is_idle: bool) -> Request {
    let Some(page) = page.filter(|_| is_idle) else {
        return std::future::pending().await;
    };
    poll_fn(|cx| page.borrow_mut().poll_next(cx)).await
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

/// Waits until a page is ready to show its new layout.
async fn refitted(page: Option<Rc<RefCell<Page>>>) {
    let Some(page) = page else {
        return std::future::pending().await;
    };
    poll_fn(|cx| page.borrow_mut().poll_refit(cx)).await;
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
pub enum Switch {
    Scripts,
    Trackers,
    Light,
}

impl Viewer {
    fn new(cols: u16, rows: u16, loader: Loader) -> Self {
        let mut viewer = Self {
            message: loader.problem(),
            copied: None,
            loader,
            tab: Tab::new(),
            others: Vec::new(),
            place: 0,
            opened: 0,
            closed: Vec::new(),
            mode: Mode::Normal,
            last_find: String::new(),
            last_key: Instant::now(),
            moved: Instant::now(),
            press: None,
            selection: None,
            chosen: None,
            widened: None,
            drag: None,
            pointer: None,
            pointed: None,
            export: None,
            exports: Rc::default(),
            programs: Programs::default(),
            player: Player::new(Programs::default()),
            plays_inside: false,
            show: None,
            moves_clips: true,
            pick: None,
            spare: None,
            loudness: None,
            out: terminal_out(),
            folder: None,
            settings: None,
            source: "~/".into(),
            offers: VecDeque::new(),
            downloads: Vec::new(),
            saved_file: None,
            saved_files: SavedFiles::open(None),
            starts: Vec::new(),
            shelf: Arc::default(),
            unfinished: VecDeque::new(),
            bookmarks: Bookmarks::open(None),
            visited: Visited::open(None),
            session: Session::default(),
            is_quick: false,
            has_entered: false,
            unread: None,
            questions: 0,
            until_filled: None,
            filled_files: Vec::new(),
            patience: None,
            is_dark: false,
            keys: Keys::default(),
            palette: Palette::default(),
            gallery: Gallery::default(),
            has_large_titles: false,
            has_panes: false,
            cols: 0,
            height: 0,
            rows: 0,
        };
        viewer.tab.presence = Presence::Shown;
        viewer.resize(cols, rows);
        viewer
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.cols = usize::from(cols).max(1);
        self.height = usize::from(rows);
        self.fit_rows();
    }

    fn event(&mut self, event: Event) -> Flow {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => return self.key(key),
            Event::Paste(text) => {
                let before = self.typed_text();
                if let Mode::Files(_, picker) = &mut self.mode {
                    picker.paste(&text);
                } else if let Some(prompt) = self.prompt() {
                    prompt.insert(&text);
                }
                self.tell_text("", before);
                self.find_typed();
                self.suggest();
            }
            Event::Resize(cols, rows) => {
                self.resize(cols, rows);
                // The labels no longer match what is on screen.
                if let Mode::Hints(_) = self.mode {
                    self.mode = Mode::Normal;
                }
            }
            Event::Mouse(event) => return self.mouse(event),
            // Nobody knows where the mouse is now. No clip should go on for somebody who is not there.
            Event::FocusLost => self.pointer = None,
            _ => {}
        }
        Flow::Continue
    }

    /// What the user is typing.
    fn prompt(&mut self) -> Option<&mut Prompt> {
        match &mut self.mode {
            Mode::Address { prompt, .. }
            | Mode::Find { prompt, .. }
            | Mode::List(Listing { filter: prompt, .. })
            | Mode::Edit { prompt, .. }
            | Mode::Login { prompt, .. }
            | Mode::Unlock(prompt)
            | Mode::Question {
                reply: Some(prompt),
                ..
            }
            | Mode::Files(_, Picker { prompt, .. })
            | Mode::Choose(Menu { filter: prompt, .. }) => Some(prompt),
            _ => None,
        }
    }

    fn key(&mut self, key: KeyEvent) -> Flow {
        self.message = None;
        self.ignore_pointer();
        self.last_key = Instant::now();
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Flow::Quit;
        }
        if !matches!(self.mode, Mode::Question { .. } | Mode::Confirm(_)) {
            self.questions = 0;
        }
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => return self.normal_key(key),
            Mode::Hints(hints) => self.hint_key(key, hints),
            Mode::Address {
                prompt,
                in_tab,
                suggestions,
            } => self.address_key(key, prompt, in_tab, suggestions),
            Mode::Find { prompt, start } => self.find_key(key, prompt, start),
            Mode::Select => self.select_key(key),
            Mode::Play => return self.play_key(key),
            Mode::Edit { field, prompt } => self.edit_key(key, field, prompt),
            Mode::Choose(menu) => self.menu_key(key, menu),
            Mode::Files(frame, picker) => self.file_key(key, frame, picker),
            Mode::List(listing) => self.key_in_list(key, listing),
            Mode::Note(reading) => return self.note_key(key, reading),
            Mode::Question { frame, text, reply } => self.question_key(key, frame, text, reply),
            Mode::Login {
                name,
                prompt,
                is_again,
            } => self.login_key(key, name, prompt, is_again),
            Mode::Unlock(prompt) => self.unlock_key(key, prompt),
            Mode::Confirm(what) => return self.confirm_key(key, what),
        }
        Flow::Continue
    }

    fn normal_key(&mut self, key: KeyEvent) -> Flow {
        let has_selection = self.selected().is_some();
        match key.code {
            KeyCode::Esc if has_selection => self.end_selection(),
            KeyCode::Char('y') | KeyCode::Enter if has_selection => self.copy_selected(),
            KeyCode::Esc if self.tab.loading.is_some() || self.export.is_some() => {
                (self.tab.loading, self.export) = (None, None);
                self.drop_empty_tab();
            }
            KeyCode::Esc if self.frame_on_its_way().is_some() => {
                if let Some(page) = self.page() {
                    page.borrow_mut().stop_frames();
                }
            }
            KeyCode::Esc if self.tab.find.is_none() && self.next(|_| ()).is_some() => self.stay(),
            KeyCode::Esc if self.tab.find.is_none() && self.chosen_area().is_some() => {
                self.leave_area();
            }
            KeyCode::Esc if self.tab.find.is_none() && !self.downloads.is_empty() => {
                self.mode = Mode::Confirm(Confirm::StopSaving);
            }
            KeyCode::Esc => self.tab.find = None,
            KeyCode::Char(number @ '1'..='9') => self.switch_tab(number as usize - '1' as usize),
            _ => {
                if let Some(command) = self.keys.command(key) {
                    return self.command(command);
                }
            }
        }
        Flow::Continue
    }

    /// Does what the user wants while they look at a page.
    fn command(&mut self, command: Command) -> Flow {
        let page = self.rows.saturating_sub(2).max(1) as isize;
        match command {
            Command::Quit => {
                self.remember();
                let is_safe = self.lost_with_tabs().is_none() && self.unsaved_paper().is_none();
                if !self.is_busy() && is_safe {
                    return Flow::Quit;
                }
                self.mode = Mode::Confirm(Confirm::Quit { forgets: false });
            }
            Command::QuitAndForget
                if !self.is_busy() && self.others.is_empty() && self.unsaved_paper().is_none() =>
            {
                self.session.forget();
                return Flow::Quit;
            }
            Command::QuitAndForget => self.mode = Mode::Confirm(Confirm::Quit { forgets: true }),
            Command::LineDown => self.move_by(1),
            Command::LineUp => self.move_by(-1),
            Command::HalfDown => self.move_by(self.rows as isize / 2),
            Command::HalfUp => self.move_by(self.rows as isize / -2),
            Command::ScreenDown => self.move_screen(page),
            Command::ScreenUp => self.move_screen(-page),
            Command::Article => self.toggle_article(),
            Command::Top => self.move_to(0),
            Command::Bottom => self.move_to(usize::MAX),
            Command::NextArea => self.next_area(),
            Command::Width => self.switch_width(),
            Command::Left => self.slide(false),
            Command::Right => self.slide(true),
            Command::ZoomIn => self.zoom(Zoom::In),
            Command::ZoomOut => self.zoom(Zoom::Out),
            Command::ZoomOff => self.zoom(Zoom::Off),
            Command::Back => self.go(-1),
            Command::Forward => self.go(1),
            Command::Reload => self.ask_to_reload(Loss::Reload(Reuse::Allowed)),
            Command::ReloadAll => self.ask_to_reload(Loss::Reload(Reuse::Renewed)),
            Command::Scripts => self.ask_to_reload(Loss::Switch(Switch::Scripts)),
            Command::Trackers => self.ask_to_reload(Loss::Switch(Switch::Trackers)),
            Command::Light if self.is_dark => self.ask_to_reload(Loss::Switch(Switch::Light)),
            Command::Light => {
                self.message = Some("Pages are light everywhere. Settings can change that".into());
            }
            Command::Open => self.ask_address(Prompt::default(), false),
            Command::OpenInTab => self.ask_address(Prompt::default(), true),
            Command::NextTab => self.step_tab(false),
            Command::PreviousTab => self.step_tab(true),
            Command::CloseTab => self.close_tab(),
            Command::ReopenTab => self.reopen_tab(),
            Command::EditAddress => {
                let url = self
                    .tab
                    .history
                    .get(self.tab.current)
                    .map(|entry| address::editable(&entry.url));
                self.ask_address(Prompt::new(url.unwrap_or_default()), false);
            }
            Command::Bookmark => self.toggle_bookmark(),
            Command::Bookmarks => self.show_list(List::Bookmarks),
            Command::History => self.show_list(List::History),
            Command::Files => self.show_list(List::Files),
            Command::Contents => self.show_contents(),
            Command::Notes => self.show_notes(),
            Command::Forget => self.ask_to_forget(),
            Command::Find => {
                if let Some(start) = self.start_of_find() {
                    self.mode = Mode::Find {
                        prompt: Prompt::default(),
                        start,
                    };
                    self.tab.find = None;
                    self.load_all_frames();
                    if let Some(page) = self.page() {
                        page.borrow_mut().catch_up();
                    }
                }
            }
            Command::FindNext => self.find_next(false),
            Command::FindPrevious => self.find_next(true),
            Command::Pick => self.show_hints(Hint::Action),
            Command::PickInTab => self.show_hints(Hint::Tab),
            Command::CopyAddress => match self.tab.history.get(self.tab.current) {
                Some(entry) => self.copy(entry.url.to_string()),
                None => self.message = Some("There is no page to copy the address of".into()),
            },
            Command::CopyLink => self.show_hints(Hint::Copy),
            Command::Select => self.start_selecting(),
            Command::Image if self.shows_file() => self.export_file(),
            Command::Image => self.show_hints(Hint::Image),
            Command::Play => self.play_here(),
            Command::SavePicture => self.save_opened_file(),
            Command::OpenFile => self.open_saved_file(),
            Command::NextField => self.next_field(None, false),
            Command::PreviousField => self.next_field(None, true),
        }
        Flow::Continue
    }

    fn edit_key(&mut self, key: KeyEvent, field: Element, mut prompt: Prompt) {
        let Some(page) = self.page() else { return };
        let before = prompt.text().to_owned();
        let is_multiline = matches!(
            self.control(field),
            Some(Control::Text {
                multiline: true,
                ..
            })
        );
        let is_live = self.look(field.frame, Page::is_live).unwrap_or(false);
        let is_paper = self.shows_paper();
        let cols = page
            .borrow()
            .field_area(field)
            .map_or(self.cols, |area| area.cols.len());
        match key.code {
            KeyCode::Up => prompt.move_line(-1, cols),
            KeyCode::Down => prompt.move_line(1, cols),
            // The page decides what this does, and the user may go on typing.
            KeyCode::Enter if !is_multiline && is_live && !is_paper => {}
            KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab => {
                self.keep_text(field, &prompt);
                if key.code != KeyCode::Esc {
                    self.next_field(Some(field), key.code == KeyCode::BackTab);
                }
                return;
            }
            KeyCode::Enter if !is_multiline => {
                self.keep_text(field, &prompt);
                if !is_paper {
                    self.submit(field);
                }
                return;
            }
            _ => prompt.key(key),
        }
        let most = self.look(field.frame, |page| page.longest_text(field.node));
        if let Some(most) = most.flatten()
            && prompt.text().chars().count() > most
        {
            self.message = Some(format!("Only {most} letters fit here"));
            // What was there already can be longer.
            let text = match before.chars().count() >= most {
                true => before.clone(),
                false => prompt.text().chars().take(most).collect(),
            };
            prompt.set_text(text);
        }
        self.mode = Mode::Edit { field, prompt };
        self.has_entered = key.code == KeyCode::Enter;
        if !self.sees_active() {
            // The user has scrolled away with the mouse.
            self.show_active();
        }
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
        let typed = Typed {
            field: field.node,
            key: key.to_owned(),
            before,
            text: prompt.text().to_owned(),
        };
        page.borrow_mut().tell(field.frame, ToPage::Type(typed));
    }

    /// Looks at the page in a frame.
    fn look<T>(&self, frame: FrameId, work: impl FnOnce(&Page) -> T) -> Option<T> {
        Some(work(self.page()?.borrow().part(frame)?))
    }

    /// Changes the page in a frame.
    fn change<T>(&self, frame: FrameId, work: impl FnOnce(&mut Page) -> T) -> Option<T> {
        self.page()?.borrow_mut().within(frame, work)
    }

    fn control(&self, element: Element) -> Option<Control> {
        self.look(element.frame, |page| page.control(element.node))?
    }

    /// Stores what the user has typed in the page.
    fn keep_text(&mut self, field: Element, prompt: &Prompt) {
        let text = prompt.text().to_owned();
        if self.look(field.frame, |page| page.text(field.node) == text) == Some(false) {
            self.catch_up(None);
        }
        let result = self.change(field.frame, |page| page.set_text(field.node, text));
        self.report(result.unwrap_or(Ok(())));
        self.follow_states(field.frame);
    }

    /// Starts typing in the text field after or before the given one. Without one, it starts with
    /// the first that is not above the screen.
    fn next_field(&mut self, from: Option<Element>, back: bool) {
        let Some(entry) = self.tab.history.get(self.tab.current) else {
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
                let is_visible = |(_, row): &(Element, usize)| *row < end;
                fields.iter().rposition(is_visible).unwrap_or(0)
            }
            None => {
                let is_visible = |(_, row): &(Element, usize)| *row >= entry.scroll;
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

    fn use_control(&mut self, control: Element) {
        let Some(page) = self.page() else { return };
        let Element { frame, node } = control;
        page.borrow_mut().tell(frame, ToPage::Click(node));
        match self.control(control) {
            Some(Control::Text { .. }) => self.edit(control),
            Some(Control::Select) => {
                let menu = self.look(frame, |page| (page.choices(node), page.chosen(node)));
                let (choices, chosen) = menu.unwrap_or_default();
                if choices.is_empty() {
                    self.message = Some("There is nothing to choose from".into());
                    return;
                }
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
                self.change(frame, |page| page.toggle(node));
                self.refresh_frame(frame);
            }
            Some(Control::Reset) => {
                self.change(frame, |page| page.reset(node));
                self.refresh_frame(frame);
            }
            Some(Control::Submit) => self.submit(control),
            Some(Control::File) => {
                if let Some(wish) = self.look(frame, |page| page.file_wish(node)).flatten() {
                    self.pick_files(frame, wish);
                }
            }
            None => {}
        }
    }

    /// Lets the user type in a text field.
    fn edit(&mut self, field: Element) {
        let text = self.look(field.frame, |page| page.text(field.node));
        let text = text.unwrap_or_default();
        let prompt = match self.control(field) {
            Some(Control::Text {
                multiline: true, ..
            }) => Prompt::multiline(text),
            Some(Control::Text { .. }) => Prompt::new(text),
            _ => return,
        };
        self.mode = Mode::Edit { field, prompt };
        self.has_entered = false;
        self.show_active();
    }

    fn submit(&mut self, control: Element) {
        let form = self.look(control.frame, |page| {
            let window = page.form_window(control.node);
            Ok((page.submit(control.node)?, window))
        });
        match form {
            Some(Ok((request, window))) => match self.goal(control.frame, window) {
                Goal::Frame(0) => self.load(request, Target::New, Reuse::Allowed),
                Goal::Frame(frame) => self.go_in_frame(control.frame, frame, request),
                Goal::New { name, .. } => self.open_window(&name, request, None, false),
                Goal::Opener => {}
            },
            Some(Err(message)) => self.message = Some(message),
            None => {}
        }
    }

    /// Where a link or form of the page in the frame `from` leads to, by the name of the window.
    fn goal(&self, from: FrameId, name: String) -> Goal {
        let page = self.page();
        let goal = page.and_then(|page| page.borrow().goal_of(from, &Window::Named(name)));
        goal.unwrap_or(Goal::Frame(0))
    }

    /// Goes to another page in a frame. The user can come back from there.
    fn go_in_frame(&mut self, from: FrameId, frame: FrameId, request: Request) {
        let Some(page) = self.page() else { return };
        let entry = &self.tab.history[self.tab.current];
        let mut scroll = entry.scroll;
        let entry = |(scroll, areas)| Entry {
            url: entry.url.clone(),
            page: Some(page.clone()),
            scroll,
            is_answer: entry.is_answer,
            is_noted: entry.is_noted,
            state: entry.state,
            frames: Vec::new(),
            areas,
            is_article: entry.is_article,
        };
        let place = |page: &mut Page| {
            let part = page.part(frame).filter(|part| !part.is_live())?;
            let is_there = request.url.fragment().is_some()
                && part.url[..Position::AfterQuery] == request.url[..Position::AfterQuery];
            let row = is_there
                .then(|| fragment_row(part, &request.url))
                .flatten()?;
            let row = usize::try_from(page.drawn_row_of(frame)? + row as i64).ok()?;
            Some(areas::aim(page, row))
        };
        let row = place(&mut page.borrow_mut());
        if let Some(row) = row {
            return self.push(entry(row));
        }
        // What follows starts at its top. It can be a long way from the link that leads there.
        let start = page.borrow().row_of(frame);
        let start = usize::try_from(start.unwrap_or(0)).unwrap_or(0);
        let mut areas = Places::of(&page.borrow());
        if scroll > start || (from != frame && scroll + self.rows / 2 < start) {
            let drawn = page.borrow().drawn_row_of(frame);
            let drawn = drawn.and_then(|row| usize::try_from(row).ok());
            (scroll, areas) = areas::aim(&mut page.borrow_mut(), drawn.unwrap_or(start));
        }
        let entry = entry((scroll, areas));
        self.push(entry);
        page.borrow_mut().send_frame(from, frame, request, true);
    }

    /// The address that the user has gone to in a frame, if it is still on its way.
    fn frame_on_its_way(&self) -> Option<Url> {
        self.page()?.borrow().frame_on_its_way().cloned()
    }

    fn menu_key(&mut self, key: KeyEvent, mut menu: Menu) {
        let count = menu.shown().len();
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Enter => {
                let option = menu.shown().get(menu.picked).map(|choice| choice.id);
                if let Some(option) = option {
                    let Element { frame, node } = menu.select;
                    self.catch_up(None);
                    let result = self.change(frame, |page| page.choose(node, option));
                    self.report(result.unwrap_or(Ok(())));
                    self.follow_states(frame);
                    if !self.takes_several(menu.select) {
                        return;
                    }
                }
            }
            _ => self.list_key(key, &mut menu.filter, &mut menu.picked, count),
        }
        self.mode = Mode::Choose(menu);
    }

    fn takes_several(&self, select: Element) -> bool {
        let takes_several = |page: &Page| page.takes_several(select.node);
        self.look(select.frame, takes_several).unwrap_or(false)
    }

    /// Lets the user look for the files that go in a field of the page, or of the page in a frame.
    fn pick_files(&mut self, frame: FrameId, wish: FileWish) {
        self.mode = Mode::Files(frame, Picker::new(wish, &self.source));
    }

    fn file_key(&mut self, key: KeyEvent, frame: FrameId, mut picker: Picker) {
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
        self.file_step(frame, picker, step);
    }

    /// Goes on with what has come of choosing a file.
    fn file_step(&mut self, frame: FrameId, picker: Picker, step: Result<Step, String>) {
        match step {
            Ok(Step::Done(files)) => {
                self.source = picker.folder().to_owned();
                let node = picker.wish.field;
                self.attach(Element { frame, node }, files);
            }
            Ok(Step::Stay) => self.mode = Mode::Files(frame, picker),
            Err(problem) => {
                self.message = Some(problem);
                self.mode = Mode::Files(frame, picker);
            }
        }
    }

    fn attach(&mut self, field: Element, files: Vec<Upload>) {
        // Many pages hide the field and only show a button.
        self.message = match &files[..] {
            [] => None,
            [file] => Some(format!("Chosen: {}", file.name)),
            several => Some(format!("Chosen: {} files", several.len())),
        };
        self.catch_up(None);
        let result = self.change(field.frame, |page| page.attach(field.node, files));
        if let Some(Err(message)) = result {
            self.message = Some(message);
        }
        self.follow_states(field.frame);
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
        let (Some(entry), Some(page)) = (self.tab.history.get(self.tab.current), self.page())
        else {
            return;
        };
        let result = self.bookmarks.toggle(&entry.url, &page.borrow().title);
        self.message = Some(match result {
            Ok(true) => format!(
                "Saved as a bookmark. {} to see all of them",
                self.keys.press(Command::Bookmarks)
            ),
            Ok(false) => format!(
                "Removed the bookmark. {} to have it back",
                self.keys.press(Command::Bookmark)
            ),
            Err(message) => message,
        });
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

    /// Where everything is now, unless there is no page.
    fn start_of_find(&self) -> Option<Start> {
        let entry = self.tab.history.get(self.tab.current)?;
        let page = entry.page.as_ref().map(|page| page.borrow());
        let page = page.as_deref();
        Some(Start {
            row: entry.scroll,
            places: page.map(Places::of).unwrap_or_default(),
            slides: page.map_or(Vec::new(), |page| page.painting.slides()),
        })
    }

    fn find_key(&mut self, key: KeyEvent, mut prompt: Prompt, start: Start) {
        match key.code {
            KeyCode::Esc => {
                self.tab.find = None;
                self.slide_back(&start.slides);
                self.go_back_to(&start);
            }
            KeyCode::Enter => self.keep_found(),
            _ => {
                prompt.key(key);
                self.mode = Mode::Find { prompt, start };
                self.find_typed();
            }
        }
    }

    /// Goes on with what the user has found.
    fn keep_found(&mut self) {
        if let Some(find) = &mut self.tab.find {
            find.page_text = None;
            self.last_find = find.text.clone();
            self.check_found();
        }
    }

    /// Goes to the first place that has what the user has typed so far, at or after the row where
    /// the search started.
    fn find_typed(&mut self) {
        if let Mode::Find { prompt, start } = &self.mode {
            let (text, start) = (prompt.text().to_owned(), start.clone());
            if self.tab.find.as_ref().map_or("", |find| &find.text) != text {
                self.go_back_to(&start);
                self.start_find(text);
                self.find_step(false);
            }
        }
    }

    /// Scrolls the page and its areas to where they were.
    fn go_back_to(&mut self, start: &Start) {
        if let Some(page) = self.page() {
            start.places.restore(&mut page.borrow_mut());
        }
        self.scroll_to(start.row);
    }

    /// Goes to the next place that has what the user has searched for, or to the previous one.
    fn find_next(&mut self, back: bool) {
        if self.tab.find.is_none() {
            if self.last_find.is_empty() {
                let press = self.keys.press(Command::Find);
                self.message = Some(format!("{press} to search for text on this page"));
                return;
            }
            self.start_find(self.last_find.clone());
        }
        self.find_step(back);
        self.check_found();
    }

    fn start_find(&mut self, text: String) {
        self.load_all_frames();
        let entry = self.tab.history.get(self.tab.current);
        let start = entry.map_or(0, |entry| entry.scroll);
        let page = self.page().map(|page| page.borrow().drawings);
        let last = self.tab.find.take();
        let last = last.filter(|find| Some(find.drawing) == page);
        let page_text = last.and_then(|find| find.page_text);
        self.tab.find = (!text.trim().is_empty()).then_some(Find {
            text,
            found: Vec::new(),
            current: None,
            drawing: 0,
            page_text,
            start,
            is_awaited: false,
        });
        self.update_find(0);
    }

    /// Loads the frames that are far away, because they can have what the user searches for.
    fn load_all_frames(&self) {
        if let Some(page) = self.page() {
            page.borrow_mut().load_all_frames();
        }
    }

    /// Whether something is about to appear in a frame.
    fn is_loading_frames(&self) -> bool {
        let page = self.page();
        let is_coming = page.is_some_and(|page| {
            let page = page.borrow();
            page.has_frames_on_their_way() || page.awaits_letters()
        });
        is_coming
            || self
                .tab
                .frame_came
                .is_some_and(|when| when.elapsed() < SETTLING)
    }

    /// Whether the user waits for a search that depends on frames.
    fn is_searching_frames(&self) -> bool {
        let find = self.tab.find.as_ref();
        find.is_some_and(|find| find.is_awaited && find.found.is_empty())
    }

    /// Searches what has arrived since.
    fn go_on_finding(&mut self) {
        self.update_find(0);
        let is_loading = self.is_loading_frames();
        let scroll = self
            .tab
            .history
            .get(self.tab.current)
            .map(|entry| entry.scroll);
        let Some(find) = &self.tab.find else { return };
        if find.found.is_empty() {
            if find.is_awaited && !is_loading {
                self.check_found();
            }
        } else if find.current.is_none() && scroll == Some(find.start) {
            self.find_step(false);
        }
    }

    /// Searches the page again if it has been drawn since. Takes how many rows its content has
    /// moved down.
    fn update_find(&mut self, moved: isize) {
        let Some(page) = self.page() else { return };
        let page = page.borrow();
        if (self.tab.find.as_ref()).is_none_or(|find| find.drawing == page.drawings) {
            return;
        }
        let letters = self.letters(&page);
        let Some(find) = &mut self.tab.find else {
            return;
        };
        // A search that has just started can have the letters from the one before it.
        let page_text = find.page_text.take().filter(|_| find.drawing == 0);
        let page_text = page_text.unwrap_or_else(|| PageText::new(&page.painting, letters));
        let found = page_text.find(&find.text);
        if matches!(self.mode, Mode::Find { .. }) {
            find.page_text = Some(page_text);
        }
        if found.len() != find.found.len() {
            // Stay near the one that the user has got to.
            let start = find.current.map(|current| find.found[current].start());
            find.current = start.and_then(|(row, col)| {
                let row = row.saturating_add_signed(moved);
                let all = found.iter().map(Found::start).enumerate();
                let nearest = all.min_by_key(|(_, it)| (it.0.abs_diff(row), it.1.abs_diff(col)));
                nearest.map(|(index, _)| index)
            });
        }
        (find.found, find.drawing) = (found, page.drawings);
    }

    fn find_step(&mut self, back: bool) {
        self.update_find(0);
        let Some(top) = self
            .tab
            .history
            .get(self.tab.current)
            .map(|entry| entry.scroll)
        else {
            return;
        };
        let shows_found = self.shows_found();
        let Some(page) = self.page() else { return };
        let page = page.borrow();
        let is_ahead = |found: &Found| page.painting.is_ahead(found.row(), top);
        let Some(find) = self.tab.find.as_mut().filter(|find| !find.found.is_empty()) else {
            return;
        };
        let (found, count) = (&find.found, find.found.len());
        // Once the user has scrolled on, the search goes on from there.
        let current = find.current.filter(|_| shows_found);
        let next = match (current, back) {
            (Some(current), false) => (current + 1) % count,
            (Some(current), true) => (current + count - 1) % count,
            (None, false) => found.iter().position(is_ahead).unwrap_or(0),
            (None, true) => {
                let before = found.iter().rposition(|found| !is_ahead(found));
                before.unwrap_or(count - 1)
            }
        };
        find.current = Some(next);
        let beside = find.found[next].beside.clone();
        let mark = find.found[next].marks.first().copied();
        drop(page);
        if let Some(mark) = mark {
            self.shift_to(&mark);
        }
        if let Some(beside) = beside {
            self.slide_to(&beside);
        }
        self.show_found();
    }

    /// The rows of the place that the search has got to.
    fn found_rows(&self) -> Option<Range<usize>> {
        let find = self.tab.find.as_ref()?;
        let found = &find.found[find.current?];
        let (last, _) = found.parts.last()?;
        Some(found.row()..last + 1)
    }

    /// The row of the page that is at the top of the screen.
    fn top(&self) -> usize {
        let entry = self.tab.history.get(self.tab.current);
        entry.map_or(0, |entry| entry.scroll)
    }

    /// Whether the place that the search has got to is on screen.
    fn shows_found(&self) -> bool {
        let rows = self.found_rows();
        rows.is_some_and(|rows| self.sees_drawn(rows.start))
    }

    /// Goes on with the search after the content of the page has moved. Takes the row that was at the
    /// top of the screen before.
    fn follow_found(&mut self, before: usize, shows_found: bool) {
        let now = self.tab.history[self.tab.current].scroll;
        self.update_find(now as isize - before as isize);
        if shows_found {
            self.show_found();
        }
    }

    fn show_found(&mut self) {
        if let Some(rows) = self.found_rows() {
            self.show_drawn(rows);
        }
    }

    /// Ends the search if the page does not have what the user searches for.
    fn check_found(&mut self) {
        let is_loading = self.is_loading_frames();
        if let Some(find) = self.tab.find.as_mut().filter(|_| is_loading) {
            find.is_awaited = true;
            return;
        }
        if let Some(find) = self.tab.find.take_if(|find| find.found.is_empty()) {
            self.message = Some(format!("This page does not have “{}”", find.text.trim()));
        }
    }

    fn show_hints(&mut self, kind: Hint) {
        let Some(entry) = self.tab.history.get(self.tab.current) else {
            return;
        };
        let Some(page) = &entry.page else { return };
        let rows = entry.scroll..entry.scroll + self.rows;
        let leads_on = |spot: &Spot| matches!(self.link(*spot), Some(Ok(_)));
        let (spots, nothing) = match kind {
            Hint::Tab => {
                let mut spots = page.borrow().painting.grid.actions_in(rows);
                spots.retain(leads_on);
                (spots, "No links on this screen")
            }
            Hint::Copy => {
                let mut spots = page.borrow().painting.grid.actions_in(rows);
                spots.retain(|spot| self.portable_link(*spot).is_some());
                (spots, "No links on this screen")
            }
            Hint::Action => (
                page.borrow().painting.grid.actions_in(rows),
                "No links or fields on this screen",
            ),
            Hint::Image => (
                page.borrow().painting.grid.images_in(rows),
                "No images on this screen",
            ),
            Hint::Video => return self.play_here(),
            Hint::Width => return self.switch_width(),
        };
        if spots.is_empty() {
            self.message = Some(nothing.into());
            return;
        }
        self.mode = Mode::Hints(Hints::new(kind, &spots, self.cols));
    }

    fn pick_label(&mut self, kind: Hint, spot: Spot) {
        match kind {
            Hint::Action => self.pick(spot),
            Hint::Tab => self.pick_in_tab(spot),
            Hint::Copy => {
                if let Some(text) = self.portable_link(spot) {
                    self.copy(text);
                }
            }
            Hint::Image => self.show_image(spot),
            Hint::Video => self.play_label(spot),
            Hint::Width => self.switch_at(spot),
        }
    }

    /// Looks at what is at a spot, together with the page that has it.
    fn look_at<T>(&self, spot: Spot, look: impl FnOnce(&Page, &Action) -> T) -> Option<T> {
        let page = self.page()?;
        let page = page.borrow();
        let (frame, action) = page.painting.action(spot.id)?;
        // A frame without a page can still say what belongs there.
        Some(look(page.part(frame).unwrap_or(&page), action))
    }

    /// The request for the page that a link leads to.
    fn link(&self, spot: Spot) -> Option<Result<Request, String>> {
        self.look_at(spot, |page, action| {
            let target = page.resolve(action.address()?);
            Some(target.map(|url| forms::follow(&page.url, url)))
        })?
    }

    /// What to copy for a link or video. It does not matter whether Ocelot can open it.
    fn portable_link(&self, spot: Spot) -> Option<String> {
        self.look_at(spot, |page, action| {
            address::portable(&page.complete(action.file()?).ok()?)
        })?
    }

    fn copy(&mut self, text: String) {
        if text.len() > LONGEST_COPY {
            self.message = Some("This address is too long to copy".into());
            return;
        }
        let shown = Url::parse(&text).map_or_else(|_| text.clone(), |url| address::readable(&url));
        self.message = Some(format!("Copied {shown}"));
        self.copied = Some((Clip::Board, text));
    }

    /// Opens a link in a tab for later.
    fn pick_in_tab(&mut self, spot: Spot) {
        match self.link(spot) {
            Some(Ok(request)) => self.open_tab(request, false, None),
            Some(Err(message)) => self.message = Some(message),
            None => {}
        }
    }

    /// Follows a link or uses a control.
    fn pick(&mut self, spot: Spot) {
        let Some(page) = self.page() else { return };
        let (frame, action) = match page.borrow().painting.action(spot.id) {
            Some((frame, action)) => (frame, action.clone()),
            None => return,
        };
        match action {
            Action::Open { window, .. } => match (self.link(spot), self.goal(frame, window)) {
                (Some(Ok(request)), Goal::Frame(0)) => self.go_to(request),
                (Some(Ok(request)), Goal::Frame(to)) => self.go_in_frame(frame, to, request),
                (Some(Ok(request)), Goal::New { name, .. }) => {
                    self.open_window(&name, request, None, false);
                }
                (Some(Ok(_)), Goal::Opener) => {}
                (Some(Err(message)), _) => self.message = Some(message),
                (None, _) => {}
            },
            Action::Use(node) => self.use_control(Element { frame, node }),
            Action::Click { node, .. } => page.borrow_mut().tell(frame, ToPage::Click(node)),
            Action::Play(source) => self.play_source(frame, &source),
            Action::Read(page, number) => self.read_note(page, number),
        }
    }

    /// Fetches an image and opens it in another program.
    fn show_image(&mut self, spot: Spot) {
        let Some(page) = self.page() else { return };
        let source = {
            let page = page.borrow();
            let image = page.painting.image(spot.id);
            image.map(|(frame, source)| page.part(frame).unwrap_or(&page).resolve_image(source))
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
        let (exports, programs) = (self.exports.clone(), self.programs.clone());
        self.export = Some(Box::pin(async move {
            let bytes = bytes.await?;
            let path = exports.borrow_mut().save(&bytes)?;
            programs.show(path).await
        }));
    }

    /// Looks at the name and the bytes of the picture or PDF that the user has opened by itself, if that is what is on
    /// screen.
    fn opened_file<T>(&self, look: impl Fn(&str, &[u8]) -> T) -> Option<T> {
        let page = self.page()?;
        let page = page.borrow();
        match (&page.picture, &page.paper) {
            (Some(picture), _) => Some(look(&picture.name, &picture.bytes)),
            (_, Some(paper)) => Some(look(&paper.file_name(), &paper.content())),
            _ => None,
        }
    }

    /// Whether what is on screen is a file that the user has opened by itself.
    fn shows_file(&self) -> bool {
        self.page().is_some_and(|page| {
            let page = page.borrow();
            page.picture.is_some() || page.paper.is_some()
        })
    }

    fn shows_paper(&self) -> bool {
        self.page()
            .is_some_and(|page| page.borrow().paper.is_some())
    }

    /// Waits if the user has just filled in something on a PDF that is not in there yet, to do something then.
    fn waits_for_paper(&mut self, command: Command) -> bool {
        let is_filling = self.page().is_some_and(|page| page.borrow().is_filling());
        self.until_filled = is_filling.then_some(command);
        is_filling
    }

    /// Does what had to wait for that.
    fn go_on_with_paper(&mut self) {
        let is_ready = self.page().is_some_and(|page| !page.borrow().is_filling());
        match self.until_filled.take_if(|_| is_ready) {
            Some(Command::SavePicture) => self.save_opened_file(),
            Some(_) => self.export_file(),
            None => {}
        }
    }

    fn export_file(&mut self) {
        if self.waits_for_paper(Command::Image) {
            return;
        }
        if let Some(bytes) = self.opened_file(|_, bytes| bytes.to_vec()) {
            self.export(async { Ok(bytes) });
        }
    }

    fn save_opened_file(&mut self) {
        let Some(page) = self.page() else { return };
        if self.waits_for_paper(Command::SavePicture) {
            return;
        }
        let url = page.borrow().url.clone();
        let offer =
            |name: &str, bytes: &[u8]| Offer::of(url.clone(), name.to_owned(), bytes.to_vec());
        match self.opened_file(offer) {
            Some(offer) if self.folder.is_some() => {
                let count = self.downloads.len();
                self.save(offer);
                let edition = page.borrow().paper.as_ref().map(Paper::edition);
                if let (Some(download), Some(edition)) = (self.downloads.get(count), edition) {
                    let file = (download.name.clone(), Rc::downgrade(&page), edition);
                    self.filled_files.push(file);
                }
            }
            Some(_) => self.message = Some(NO_FOLDER.into()),
            None => {}
        }
    }

    /// Goes to an address here or in a new tab.
    fn open_in(&mut self, mut url: Url, in_tab: bool) {
        self.loader.logins().take_from(&mut url, true);
        if in_tab {
            self.open_tab(Request::get(url), true, None);
        } else {
            // This has nothing to do with the page that has opened the tab.
            self.cut_ties(self.tab.id);
            self.open(url);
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
        let is_still = |page: &Rc<RefCell<Page>>| {
            let page = page.borrow();
            !page.is_live() || page.paper.is_some()
        };
        let same_page = self.tab.history.get(self.tab.current).filter(|entry| {
            entry.page.as_ref().is_some_and(is_still)
                && url.fragment().is_some()
                && entry.url[..Position::AfterQuery] == url[..Position::AfterQuery]
        });
        let Some(entry) = same_page else {
            return self.load(request, Target::New, Reuse::Allowed);
        };
        let (page, is_answer, is_noted) = (entry.page.clone(), entry.is_answer, entry.is_noted);
        // What the page shows can depend on where the user is in it.
        let aim = |page: &Rc<RefCell<Page>>| {
            let mut page = page.borrow_mut();
            page.aim(&url);
            page.has_new_states()
        };
        let has_changed = page.as_ref().is_some_and(aim);
        if has_changed {
            self.refresh();
            self.catch_up(None);
        }
        let find = || {
            let page = &mut *page.as_ref()?.borrow_mut();
            let row = fragment_row(page, &url)?;
            Some(areas::aim(page, row))
        };
        let mut row = find();
        if row.is_none() && self.shows_article() {
            // It can be in the rest of the page.
            self.show_article(false);
            self.catch_up(None);
            row = find();
        }
        if row.is_none() && has_changed {
            // Pages use names of parts that they do not have to close others.
            row = self
                .tab
                .history
                .get(self.tab.current)
                .map(|entry| (entry.scroll, Places::default()));
        }
        if row.is_none() && self.shows_paper() {
            // Only its process knows all names in the file.
            return self.load(request, Target::New, Reuse::Allowed);
        }
        let wants_article = |page: &Rc<RefCell<Page>>| page.borrow().wants_article();
        match row {
            Some((row, areas)) => self.push(Entry {
                is_article: page.as_ref().is_some_and(wants_article),
                url,
                page,
                scroll: row,
                is_answer,
                is_noted,
                state: 0,
                frames: Vec::new(),
                areas,
            }),
            None => {
                self.message = Some(format!(
                    "This page has no part named {}",
                    &url[Position::BeforeFragment..]
                ));
            }
        }
    }

    fn manner(&self, reuse: Reuse) -> Manner {
        Manner {
            cols: self.cols,
            rows: self.rows,
            patience: IMAGE_PATIENCE,
            scripts: Allow::Chosen,
            reuse,
            has_pictures: true,
            has_backdrops: true,
            is_dark: self.is_dark,
            darkens: self.is_dark,
            density: self.gallery.density(),
            cell: self.gallery.cell(),
            has_large_titles: self.has_large_titles,
            has_panes: self.has_panes,
        }
    }

    fn load(&mut self, request: Request, target: Target, reuse: Reuse) {
        self.tab.loading = Some(self.loading(&self.tab, request, target, reuse));
    }

    /// Loads a page for a tab.
    fn loading(&self, tab: &Tab, mut request: Request, target: Target, reuse: Reuse) -> Loading {
        // Nobody should see a password on the screen.
        self.loader.logins().take_from(&mut request.url, false);
        let (manner, caller) = (self.manner(reuse), self.caller_of(tab));
        let loader = self.loader.in_tab(&tab.session);
        Loading {
            url: request.url.clone(),
            label: if request.method == Method::POST {
                "Sending the form to"
            } else {
                "Loading"
            },
            target,
            page: Box::pin(loader.visit(request, manner, caller.clone())),
            wanted: None,
            caller,
        }
    }

    /// Loads the current page again, which everything does that changes how pages of its site are loaded. This asks first if
    /// a form would be lost.
    fn ask_to_reload(&mut self, loss: Loss) {
        let page = self.page().filter(|page| page.borrow().is_unsaved());
        let name = page.and_then(|page| Some(page.borrow().paper.as_ref()?.name.clone()));
        match name {
            Some(name) => self.ask_to_lose(name, loss),
            None => self.lose(loss),
        }
    }

    fn lose(&mut self, loss: Loss) {
        match loss {
            Loss::Tab(id) => self.close_anyway(id),
            Loss::Reload(reuse) => self.reload(reuse),
            Loss::Switch(switch) => self.toggle(switch),
        }
    }

    fn ask_to_lose(&mut self, name: String, loss: Loss) {
        self.mode = Mode::Confirm(Confirm::Lose(name, loss));
    }

    fn reload(&mut self, reuse: Reuse) {
        match self.tab.history.get(self.tab.current) {
            Some(entry) if entry.is_answer => {
                self.message =
                    Some("This page answers a form. Go back to send the form again".into());
            }
            Some(entry) => {
                let request = Request::get(entry.url.clone());
                self.load(request, Target::Existing(self.tab.current), reuse);
            }
            None => {}
        }
    }

    /// Turns something on or off for the site of the current page, and loads it again.
    fn toggle(&mut self, switch: Switch) {
        let Some(entry) = self.tab.history.get(self.tab.current) else {
            return;
        };
        let (mut url, mut is_answer) = (entry.url.clone(), entry.is_answer);
        let page = entry.page.as_ref();
        if let Switch::Scripts = switch
            && let Some(before) = page.and_then(|page| page.borrow().with_scripts.clone())
        {
            (url, is_answer) = (before, false);
        }
        let result = {
            let mut sites = lock(match switch {
                Switch::Scripts => &self.loader.scripts.sites,
                Switch::Trackers => self.loader.tracker_sites(),
                Switch::Light => &self.loader.light_sites,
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
                (Switch::Light, true) => "Pages are light",
                (Switch::Light, false) => "Pages are dark",
            };
            self.message = Some(format!(
                "{what} for {} from the next page on. This one answers a form",
                site_name(&url)
            ));
            return;
        }
        let target = Target::Existing(self.tab.current);
        self.load(Request::get(url), target, Reuse::Allowed);
        if let Some(loading) = &mut self.tab.loading {
            loading.label = match (switch, is_on) {
                (Switch::Scripts, true) => "Loading with scripts:",
                (Switch::Scripts, false) => "Loading without scripts:",
                (Switch::Trackers, true) => "Loading with ads and trackers:",
                (Switch::Trackers, false) => "Loading without ads and trackers:",
                (Switch::Light, true) => "Loading in light colors:",
                (Switch::Light, false) => "Loading in dark colors:",
            };
        }
    }

    /// Shows only the article of the page, or all of it again.
    fn toggle_article(&mut self) {
        match self.page() {
            Some(page) => {
                let is_wanted = !page.borrow().wants_article();
                self.show_article(is_wanted);
            }
            None => self.message = Some("There is no page here".into()),
        }
    }

    fn show_article(&mut self, is_wanted: bool) {
        let Some(page) = self.page() else { return };
        self.tab.note_article(is_wanted);
        page.borrow_mut().read(is_wanted);
        self.fit_page();
    }

    fn shows_article(&self) -> bool {
        self.page()
            .is_some_and(|page| page.borrow().shows_article())
    }

    fn awaits_article(&self) -> bool {
        self.page()
            .is_some_and(|page| page.borrow().awaits_article())
    }

    /// Whether the user has seen enough of the article, but the whole page is not laid out yet.
    fn leaves_article(&self) -> bool {
        self.page().is_some_and(|page| {
            let page = page.borrow();
            page.shows_article() && !page.wants_article() && page.awaits_refit()
        })
    }

    /// Goes back to the whole page if it turns out that it has no article.
    fn check_article(&mut self) {
        let Some(page) = self.page() else { return };
        if page.borrow().lacks_article() {
            self.tab.note_article(false);
            page.borrow_mut().read(false);
            self.message = Some(match page.borrow().paper {
                Some(_) => "The pages of this PDF are only pictures, without any text".into(),
                None => "Ocelot finds no article on this page".into(),
            });
        }
    }

    /// Deals with what has happened to the page or in one of its frames.
    fn take_news(&mut self, frame: FrameId, news: News) {
        let Some(page) = self.page() else { return };
        let is_other = matches!(news, News::Arrived | News::Crashed);
        if matches!(news, News::Arrived) {
            self.tab.frame_came = Some(Instant::now());
        }
        let rest = page.borrow_mut().take_news(frame, news);
        if is_other && self.active().is_some_and(|field| field.frame == frame) {
            // What the user was typing in is gone.
            self.mode = Mode::Normal;
        }
        self.drop_lost_field();
        match rest {
            Some(News::Message(message)) => self.message_from_page(frame, message),
            Some(News::File(offer)) => self.offer_from_page(offer),
            Some(News::Failed(message)) => self.message = Some(message),
            Some(News::Crashed) => {
                self.message = Some(self.advice_to_reload(STOPPED));
            }
            Some(News::Arrived | News::Next(_)) | None => self.scroll_by(0),
        }
        self.check_article();
        self.go_on_with_paper();
        let is_here = |now| Rc::ptr_eq(&page, &now);
        if self.page().is_some_and(is_here) && page.borrow().is_finished() {
            self.tab.came = None;
        }
    }

    /// Ends typing in a field of a frame that is no longer there.
    fn drop_lost_field(&mut self) {
        let is_lost = |field: Element| {
            let page = self.page();
            field.frame != 0 && page.is_none_or(|page| page.borrow().field_area(field).is_none())
        };
        if self.active().is_some_and(is_lost) {
            self.mode = Mode::Normal;
        }
    }

    /// Does what a page with scripts asks for.
    fn message_from_page(&mut self, frame: FrameId, message: FromPage) {
        let Some(page) = self.page() else { return };
        // Pages of others must not look as if they were the page that the user has opened.
        let can_ask = self.look(frame, |page| page.is_home() && page.rights().can_ask);
        match message {
            FromPage::View(view) => self.show_view(&page, frame, *view),
            FromPage::Handled { focus, handled } => self.note_handled(&page, frame, focus, handled),
            FromPage::Open(open) => {
                let is_replacement = open.is_replacement;
                let goal = page.borrow_mut().goal(frame, open);
                let state = page.borrow_mut().live_state(frame);
                let is_touched = state.is_some_and(|(is_touched, _)| is_touched);
                let target = if is_replacement {
                    Target::Existing(self.tab.current)
                } else {
                    Target::New
                };
                match goal {
                    Ok(Some((Goal::Frame(0), request))) => {
                        self.load(request, target, Reuse::Allowed);
                    }
                    // Frames can change all the time without the user having a part in it.
                    Ok(Some((Goal::Frame(to), request))) if is_replacement || !is_touched => {
                        page.borrow_mut().send_frame(frame, to, request, false);
                    }
                    Ok(Some((Goal::Frame(to), request))) => self.go_in_frame(frame, to, request),
                    Ok(Some((Goal::New { name, is_tied }, request))) => {
                        self.open_window(&name, request, Some((frame, is_tied)), is_replacement);
                    }
                    Ok(Some((Goal::Opener, request))) => {
                        self.steer_opener(self.tab.id, request, is_replacement);
                    }
                    Ok(None) => {}
                    Err(message) => self.message = Some(message),
                }
            }
            FromPage::Entry {
                entry: state,
                url,
                is_replacement,
            } => {
                self.note_moved();
                if self.tab.enter(&page, state, &url, is_replacement) {
                    self.fit_page();
                }
            }
            FromPage::Post(post) => self.deliver(self.tab.id, frame, post),
            FromPage::Developed { tile, pixels } => self.take_pixels(&page, frame, tile, pixels),
            FromPage::Filmed { reel, made } => self.take_film(&page, frame, reel, made),
            FromPage::Close(window) => self.close_window(self.tab.id, frame, &window),
            FromPage::Go(steps) => {
                let target = self.tab.current.checked_add_signed(steps as isize);
                if target.is_some_and(|target| target < self.tab.history.len()) {
                    self.go(steps as isize);
                }
            }
            FromPage::Say(text) if can_ask == Some(true) => self.message = Some(one_line(&text)),
            FromPage::Pick(wish) => {
                let was_touched = self.change(frame, Page::take_touch) == Some(true);
                if was_touched && matches!(self.mode, Mode::Normal) {
                    self.pick_files(frame, wish);
                }
            }
            FromPage::Play => self.offer_to_play(frame),
            FromPage::Ask { .. } if can_ask != Some(true) => self.reply(frame, None),
            FromPage::Ask {
                question,
                suggestion,
            } => {
                self.questions += 1;
                if self.questions > MAX_QUESTIONS {
                    self.message = Some("This page keeps asking, so the answer is no".into());
                    return self.reply(frame, None);
                }
                self.mode = Mode::Question {
                    frame,
                    text: one_line(&question),
                    reply: suggestion.map(Prompt::new),
                };
            }
            // The others are answered before they get here, or are only for people who write pages.
            _ => {}
        }
    }

    fn show_view(&mut self, page: &Rc<RefCell<Page>>, frame: FrameId, view: View) {
        let (focus, handled) = (view.focus, view.handled);
        let shows_found = (view.scroll.is_none() || frame != 0) && self.shows_found();
        let entry = &mut self.tab.history[self.tab.current];
        let before = entry.scroll;
        entry.scroll = page.borrow_mut().show_in(frame, view, before);
        self.follow_found(before, shows_found);
        self.scroll_by(0);
        self.drop_lost_field();
        self.note_handled(page, frame, focus, handled);
    }

    /// Learns what has become of what the user has done on a page with scripts.
    fn note_handled(
        &mut self,
        page: &Rc<RefCell<Page>>,
        frame: FrameId,
        focus: Focus,
        handled: u32,
    ) {
        let state = page.borrow_mut().live_state(frame);
        let Some((is_touched, told)) = state else {
            return;
        };
        if told != handled {
            // The page has yet to learn about something that the user has done since.
            return;
        }
        let is_there = |control: Element| {
            let page = page.borrow();
            let part = page.part(control.frame);
            part.is_some_and(|part| part.control(control.node).is_some())
        };
        match &mut self.mode {
            Mode::Edit { field, .. } if field.frame != frame => {}
            Mode::Choose(menu) if menu.select.frame != frame => {}
            Mode::Edit { field, prompt } if is_there(*field) => {
                // Pages change what is typed, or empty the field after using it.
                let text = page.borrow().part(frame).map(|part| part.text(field.node));
                let text = text.unwrap_or_default();
                if text != prompt.text() {
                    prompt.set_text(text);
                }
            }
            Mode::Choose(menu) if is_there(menu.select) => {}
            Mode::Edit { .. } | Mode::Choose(_) => self.mode = Mode::Normal,
            _ => {}
        }
        let active = self.active();
        let element = |node| Element { frame, node };
        match focus {
            Focus::Nothing
                if matches!(self.mode, Mode::Edit { .. })
                    && active.is_some_and(|field| field.frame == frame) =>
            {
                self.mode = Mode::Normal;
            }
            // Pages in frames only get what the user types if they have picked something there.
            Focus::Field(field)
                if active != Some(element(field))
                    && (frame == 0 || is_touched)
                    && matches!(self.mode, Mode::Normal | Mode::Edit { .. }) =>
            {
                self.edit(element(field));
            }
            _ => {}
        }
        self.show_active();
    }

    /// Answers what the page in a frame has asked.
    fn reply(&mut self, frame: FrameId, reply: Option<String>) {
        if let Some(page) = self.page() {
            page.borrow_mut().tell(frame, ToPage::Reply(reply));
        }
    }

    fn question_key(
        &mut self,
        key: KeyEvent,
        frame: FrameId,
        text: String,
        mut reply: Option<Prompt>,
    ) {
        match (&mut reply, key.code) {
            (None, _) => {
                if let Some(is_yes) = yes_or_no(key) {
                    return self.reply(frame, is_yes.then(String::new));
                }
            }
            (Some(_), KeyCode::Esc) => return self.reply(frame, None),
            (Some(prompt), KeyCode::Enter) => {
                let text = prompt.text().to_owned();
                return self.reply(frame, Some(text));
            }
            (Some(prompt), _) => prompt.key(key),
        }
        self.mode = Mode::Question { frame, text, reply };
    }

    /// Tells the user what has happened, and asks whether to save the files that they have come to, once
    /// they have time for it.
    fn give_news(&mut self) {
        if self.can_notice()
            && self.message.is_none()
            && let Some(message) = self.unread.take()
        {
            self.message = Some(message);
        }
        if let Mode::Normal = self.mode
            && let Some(mut offer) = self.offers.pop_front()
        {
            offer.look_for_start(&self.shelf);
            self.mode = Mode::Confirm(Confirm::Save(offer));
        }
        if let Mode::Normal = self.mode
            && self.tab.loading.is_none()
            && let Some(wish) = self.page().and_then(|page| page.borrow_mut().login.take())
        {
            self.message = None;
            self.mode = Mode::Login {
                name: None,
                is_again: wish.refused.is_some(),
                prompt: Prompt::new(wish.refused.unwrap_or_default()),
            };
        }
        if let Mode::Normal = self.mode
            && self.tab.loading.is_none()
            && self.tab.locked.is_some()
        {
            self.message = None;
            self.mode = Mode::Unlock(Prompt::default());
        }
        // These have time, so the user can read everything else first.
        if let Mode::Normal = self.mode
            && self.message.is_none()
            && let Some(start) = self.unfinished.pop_front()
            && self.shelf.is_free(&start)
        {
            self.mode = Mode::Confirm(Confirm::GoOnSaving(Box::new(start)));
        }
    }

    fn confirm_key(&mut self, key: KeyEvent, what: Confirm) -> Flow {
        if let Confirm::Save(offer) = &what
            && key.code == KeyCode::Char('v')
            && let Some(video) = videos::offered(offer)
        {
            self.play(&video, None);
            return Flow::Continue;
        }
        if let Confirm::Save(offer) = &what
            && key.code == KeyCode::Char('v')
            && let Some(request) = offer.paper()
        {
            self.loader.show_file(&request.url);
            self.load(request.clone(), Target::New, Reuse::Allowed);
            return Flow::Continue;
        }
        if let Confirm::GoOnSaving(start) = &what
            && key.code == KeyCode::Char('D')
        {
            self.delete_start(start);
            return Flow::Continue;
        }
        match (what, yes_or_no(key)) {
            (what, None) => self.mode = Mode::Confirm(what),
            (_, Some(false)) => {}
            (Confirm::Save(offer), _) => self.save(*offer),
            (Confirm::GoOnSaving(start), _) => self.go_on_saving(&start),
            (Confirm::StopSaving, _) => {
                if !self.downloads.is_empty() {
                    let cols = saving::LONGEST_NAME;
                    self.message = Some(format!("Stopped saving {}", self.unsaved(cols)));
                    self.downloads.drain(..).for_each(Download::stop);
                }
            }
            (Confirm::Forget, _) => self.forget_visits(),
            (Confirm::Lose(_, loss), _) => self.lose(loss),
            (Confirm::Quit { forgets }, _) => {
                if forgets {
                    self.session.forget();
                }
                return Flow::Quit;
            }
        }
        Flow::Continue
    }

    fn login_key(
        &mut self,
        key: KeyEvent,
        name: Option<String>,
        mut prompt: Prompt,
        is_again: bool,
    ) {
        let name = match (key.code, name) {
            (KeyCode::Esc, _) => {
                let problem = self.page().and_then(|page| page.borrow().problem.clone());
                return self.message = problem;
            }
            // The server could not tell where the name ends.
            (KeyCode::Enter, None) if prompt.text().contains(':') => {
                self.message = Some("Names cannot have a colon here".into());
                None
            }
            (KeyCode::Enter, None) => {
                let name = std::mem::take(&mut prompt);
                Some(name.text().to_owned())
            }
            (KeyCode::Enter, Some(name)) => {
                if let Some(entry) = self.tab.history.get(self.tab.current) {
                    let logins = self.loader.logins();
                    logins.set(&entry.url, &name, prompt.text());
                    self.reload(Reuse::Allowed);
                }
                return;
            }
            (_, name) => {
                prompt.key(key);
                name
            }
        };
        self.mode = Mode::Login {
            name,
            prompt,
            is_again,
        };
    }

    fn unlock_key(&mut self, key: KeyEvent, mut prompt: Prompt) {
        match key.code {
            KeyCode::Esc => {
                if let Some((locked, _)) = self.tab.locked.take() {
                    self.offer_from_page(Box::new(locked.into_offer()));
                    self.drop_empty_tab();
                }
            }
            KeyCode::Enter => {
                let Some((locked, target)) = self.tab.locked.take() else {
                    return;
                };
                let loader = self.loader.in_tab(&self.tab.session);
                self.tab.loading = Some(Loading {
                    url: locked.url().clone(),
                    label: "Opening",
                    target,
                    page: Box::pin(loader.unlock(locked, prompt.text().to_owned())),
                    wanted: None,
                    caller: None,
                });
            }
            _ => {
                prompt.key(key);
                self.mode = Mode::Unlock(prompt);
            }
        }
    }

    /// What the password is for, and whether the last one was wrong.
    fn unlock_text(&self) -> (String, &'static str) {
        let Some((locked, _)) = &self.tab.locked else {
            return (" Password: ".into(), "");
        };
        let name = shorten_middle(&locked.name(), (self.cols / 3).max(saving::SHORTEST_NAME));
        let help = match locked.is_again {
            false => "Enter to open it, Esc: cancel ",
            true => "That is not the password. Esc: cancel ",
        };
        (format!(" Password for {name}: "), help)
    }

    /// Whom the user is about to tell something, and what they should know before that.
    fn login_text(&self, wants_password: bool, is_again: bool) -> (String, &'static str) {
        let entry = self.tab.history.get(self.tab.current);
        let url = entry.map(|entry| &entry.url);
        let host = url.map_or("", |url| &url[Position::BeforeHost..Position::AfterPort]);
        // The end says whose server it is.
        let most = (self.cols / 2).max(20);
        let host = match host.len().checked_sub(most) {
            Some(start) if start > 0 => format!("…{}", &host[host.ceil_char_boundary(start)..]),
            _ => host.to_owned(),
        };
        let what = if wants_password { "Password" } else { "Name" };
        let help = match (url.is_some_and(is_private), is_again) {
            (true, false) => "Enter to log in, Esc: cancel ",
            (true, true) => "The server did not accept that ",
            (false, false) => "Not encrypted, so others can read it ",
            (false, true) => "Not accepted. Not encrypted, so others can read it ",
        };
        (format!(" {what} for {host}: "), help)
    }

    /// How much of what pages send is on its way, in percent. Nothing if they are not sending.
    fn sent(&self) -> Option<u64> {
        let (sent, size) = self.loader.uploads().progress()?;
        Some(sent * 100 / size)
    }

    /// What the user is asked in the status bar. Shortens the name of a file if there is too
    /// little room.
    fn confirm_text(&self, what: &Confirm, cols: usize) -> String {
        const KEYS: &str = saving::YES_OR_NO;
        let offer = match what {
            Confirm::Save(offer) => offer,
            Confirm::GoOnSaving(start) => return saving::go_on_text(start, cols),
            Confirm::StopSaving => return self.stop_text(cols),
            Confirm::Forget => {
                return format!("Forget {}?{KEYS}", self.forgettable());
            }
            Confirm::Quit { forgets } => return self.quit_text(*forgets, cols),
            Confirm::Lose(name, loss) => {
                let what = match loss {
                    Loss::Tab(_) => "Close it?",
                    Loss::Reload(_) | Loss::Switch(_) => "Reload it?",
                };
                let rest = format!(" is filled in but not saved. {what}{KEYS}");
                let space = cols.saturating_sub(width(&rest)).max(saving::SHORTEST_NAME);
                return shorten_middle(name, space) + &rest;
            }
        };
        let here = offer.start.as_ref().map_or(String::new(), |start| {
            format!(
                ", {} is here",
                saving::share_text(start.saved(), offer.size())
            )
        });
        let size = offer.size();
        let size = size.map(|size| format!(" ({}{here})", size_text(size)));
        let keys = match videos::offered(offer) {
            Some(_) => "  (y: yes, n: no, v: play it)",
            None if offer.paper().is_some() => "  (y: yes, n: no, v: look at it)",
            None => KEYS,
        };
        // Such as `It has a password.`
        let note = match offer.note.split_once(' ') {
            Some((_, rest)) => format!("It {rest}. "),
            None => String::new(),
        };
        let size = size.unwrap_or_default();
        let folder = saving::in_folder(self.folder.as_deref().unwrap_or(Path::new("")));
        let rest = format!("{size} {folder}?{keys}");
        // The keys are more important than the folder, and that is more important than the reason.
        let has_room = |note: &str, rest: &str| {
            width(note) + width("Save ") + saving::SHORTEST_NAME + width(rest) <= cols
        };
        let short = format!("{size}?{keys}");
        let (note, rest) = match note.is_empty() {
            false if has_room(&note, &rest) => (note, rest),
            false if has_room(&note, &short) => (note, short),
            _ => (String::new(), rest),
        };
        let space = cols.saturating_sub(width(&note) + width("Save ") + width(&rest));
        format!(
            "{note}Save {}{rest}",
            shorten_middle(&offer.name, space.max(saving::SHORTEST_NAME))
        )
    }

    /// Whether the user sees a message that has nothing to do with what they are doing.
    fn can_notice(&self) -> bool {
        matches!(self.mode, Mode::Normal | Mode::Edit { .. } | Mode::Play)
    }

    /// Whether the user is only reading, so that the page may go to another one by itself.
    fn is_idle(&self) -> bool {
        matches!(self.mode, Mode::Normal)
            && self.tab.find.is_none()
            && self.tab.loading.is_none()
            && self.show.is_none()
    }

    /// Looks at where the current page goes by itself.
    fn next<T>(&self, look: impl Fn(&Next) -> T) -> Option<T> {
        self.page()?.borrow().next.as_ref().map(look)
    }

    /// Goes where the current page wants to go by itself. Going back leads to the page before it, because
    /// this one would only send the user on again.
    fn go_on(&mut self, request: Request) {
        self.load(request, Target::Existing(self.tab.current), Reuse::Allowed);
    }

    /// Stops the current page from going anywhere by itself.
    fn stay(&mut self) {
        let next = self.page().and_then(|page| page.borrow_mut().next.take());
        if next.is_some_and(|next| next.is_same) {
            self.message = Some("This page no longer loads itself again".into());
        }
    }

    /// Whether the user can take notice of what a page with scripts does now.
    fn can_listen(&self) -> bool {
        // A PDF cannot do anything by itself. What it sends is only what the user waits for.
        self.shows_paper()
            || matches!(
                self.mode,
                Mode::Normal | Mode::Edit { .. } | Mode::Choose(_) | Mode::Play
            )
    }

    /// Tells a page with scripts what is on screen.
    fn tell_scroll(&mut self) {
        if let Some(entry) = self.tab.history.get(self.tab.current)
            && let Some(page) = &entry.page
        {
            page.borrow_mut().look(entry.scroll, self.rows);
        }
    }

    /// Ends what the user was doing on the page that is about to go off screen.
    fn leave_page(&mut self) {
        self.tab.find = None;
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            mode @ (Mode::Address { .. } | Mode::List(_) | Mode::Confirm(_)) => {
                self.mode = mode;
            }
            Mode::Edit { field, prompt } => self.keep_text(field, &prompt),
            Mode::Question { frame, .. } => self.reply(frame, None),
            _ => {}
        }
    }

    fn loaded(&mut self, result: Result<Visit, String>) {
        let Some(loading) = self.tab.loading.take() else {
            return;
        };
        let page = match result {
            Ok(Visit::Page(page)) => *page,
            Ok(Visit::File(offer)) => {
                self.offer_from_page(offer);
                return self.drop_empty_tab();
            }
            Ok(Visit::Locked(locked)) => {
                self.tab.locked = Some((locked, loading.target));
                return;
            }
            Err(message) => {
                self.message = Some(message);
                return self.drop_empty_tab();
            }
        };
        if loading.target == Target::Back {
            self.take_in(page, loading.target);
            return;
        }
        self.leave_page();
        if loading.target == Target::New {
            self.note_visits();
        }
        self.moved = Instant::now();
        self.questions = 0;
        if let Some(note) = self.about(&page) {
            self.message = Some(note);
        }
        self.take_in(page, loading.target);
    }

    /// Shows a page that has loaded.
    fn take_in(&mut self, page: Page, target: Target) {
        self.tab.take_in(page, target);
        self.keep_forms();
        // Its article may be on its way already.
        self.catch_up(self.patience);
        self.fit_page();
    }

    fn advice_to_reload(&self, problem: &str) -> String {
        format!(
            "{problem}. {} to load it again",
            self.keys.press(Command::Reload)
        )
    }

    /// What the user should know about a page that has loaded.
    fn about(&self, page: &Page) -> Option<String> {
        let problem = page.problem.clone();
        if problem.as_deref() == Some(STOPPED) {
            Some(self.advice_to_reload(STOPPED))
        } else if let Some(problem) = problem.or_else(|| self.loader.problem()) {
            Some(problem)
        } else if page.needs_scripts() || page.with_scripts.is_some() {
            // What a site has for browsers without scripts can be a poor copy.
            let about = if page.needs_scripts() {
                "This page needs scripts"
            } else {
                "For browsers without scripts"
            };
            let site = site_name(page.with_scripts.as_ref().unwrap_or(&page.url));
            let press = self.keys.press(Command::Scripts);
            Some(format!("{about}. {press} to turn them on for {site}"))
        } else {
            None
        }
    }

    fn offer_from_page(&mut self, offer: Box<Offer>) {
        self.questions += 1;
        if self.folder.is_none() {
            self.message = Some(NO_FOLDER.into());
        } else if self.questions > MAX_QUESTIONS {
            let message = "This page keeps offering files, so the answer is no";
            self.message = Some(message.into());
        } else {
            self.offers.push_back(offer);
        }
    }

    fn push(&mut self, entry: Entry) {
        self.tab.push(entry);
        self.keep_forms();
        self.restore_areas();
        self.fit_page();
    }

    /// Scrolls the areas of the page to where they belong in the current entry.
    fn restore_areas(&mut self) {
        if let Some(entry) = self.tab.history.get(self.tab.current)
            && let Some(page) = &entry.page
        {
            entry.areas.restore(&mut page.borrow_mut());
        }
    }

    fn go(&mut self, by: isize) {
        let target = self
            .tab
            .current
            .checked_add_signed(by)
            .filter(|i| *i < self.tab.history.len());
        let Some(index) = target else {
            if by < 0 && self.came_by_link() {
                return self.close_tab();
            }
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
        self.tab.loading = None;
        self.note_visits();
        if let Some(page) = self.tab.history[index].page.clone() {
            let is_same = self.page().is_some_and(|other| Rc::ptr_eq(&page, &other));
            if !is_same {
                self.leave_page();
            }
            self.tab.note_places();
            let entry = &self.tab.history[index];
            let mut page = page.borrow_mut();
            if page.url != entry.url
                && let Some(live) = page.as_live()
            {
                live.visit(entry.state, &entry.url);
                page.url = entry.url.clone();
            }
            let places = entry.frames.clone();
            drop(page);
            self.visit(index);
            self.restore_areas();
            if let Some(page) = self.page() {
                page.borrow_mut().restore_places(&places);
            }
        } else {
            self.load_entry(index);
        }
    }

    fn visit(&mut self, index: usize) {
        self.tab.visit(index);
        self.fit_page();
    }

    /// Loads the page of an entry again.
    fn load_entry(&mut self, index: usize) {
        if let Some(entry) = self.tab.history.get(index) {
            let request = Request::get(entry.url.clone());
            self.load(request, Target::Existing(index), Reuse::Allowed);
        }
    }

    /// Lays the current page out again if the terminal's size has changed.
    fn fit_page(&mut self) {
        let url = self.tab.history.get(self.tab.current);
        let url = url.map(|entry| entry.url.clone());
        let is_unfit = |page: Rc<RefCell<Page>>| {
            let mut page = page.borrow_mut();
            url.iter().for_each(|url| page.aim(url));
            page.is_live() || !page.fits(self.cols, self.rows)
        };
        if self.page().is_some_and(is_unfit) {
            self.refresh();
        }
        self.check_article();
        self.scroll_by(0);
    }

    /// Lays the current page out again, keeping the same content at the top of the screen. If that takes
    /// a while, the page looks as before until then.
    fn refresh(&mut self) {
        if let Some(entry) = self.tab.history.get(self.tab.current)
            && let Some(page) = &entry.page
        {
            let mut page = page.borrow_mut();
            page.begin_refit(self.cols, self.rows, entry.scroll);
            drop(page);
            self.show_refit(self.patience);
        }
    }

    /// Shows the new layout of the current page if it is ready within the limit.
    fn show_refit(&mut self, limit: Option<Duration>) {
        let Some(page) = self.page() else { return };
        let shows_found = self.shows_found();
        let sees_active = self.sees_active();
        let entry = &mut self.tab.history[self.tab.current];
        let before = entry.scroll;
        let row = page.borrow_mut().show_refit(before, limit);
        match row {
            Some(Ok(row)) => entry.scroll = row,
            Some(Err(message)) => self.message = Some(message),
            None => return,
        }
        self.follow_found(before, shows_found);
        self.scroll_by(0);
        if sees_active {
            self.show_active();
        }
    }

    /// Waits for the new layout of the current page if there is one on its way, but not longer than the
    /// limit. What the user changes has to come after it, so that is without one.
    fn catch_up(&mut self, limit: Option<Duration>) {
        if self.page().is_some_and(|page| page.borrow().awaits_refit()) {
            self.show_refit(limit);
        }
    }

    /// Lays the page in a frame out again if its styles depend on what the user has entered.
    fn follow_states(&mut self, frame: FrameId) {
        if self.look(frame, Page::has_new_states) == Some(true) {
            self.refresh_frame(frame);
        }
    }

    /// Lays the page in a frame out again after the user has changed it.
    fn refresh_frame(&mut self, frame: FrameId) {
        if frame != 0 {
            let refit = |page: &mut Page| {
                let (cols, rows) = page.size();
                page.refit(cols, rows, 0)
            };
            if let Some(Err(message)) = self.change(frame, refit) {
                self.message = Some(message);
            }
        }
        self.refresh();
    }

    /// The field or menu that the user is working in.
    fn active(&self) -> Option<Element> {
        match &self.mode {
            Mode::Edit { field, .. } => Some(*field),
            Mode::Choose(menu) => Some(menu.select),
            _ => None,
        }
    }

    /// Where the field or menu is that the user is working in, and which of its rows are on screen.
    fn active_area(&self) -> Option<(Area, Range<usize>)> {
        let page = self.page()?;
        let area = page.borrow().field_area(self.active()?)?.clone();
        let top = self.tab.history.get(self.tab.current)?.scroll;
        let rows = area.rows.start.max(top)..area.rows.end.min(top + self.rows);
        (!rows.is_empty() && !area.cols.is_empty()).then_some((area, rows))
    }

    fn sees_active(&self) -> bool {
        self.active_area().is_some()
    }

    fn is_masked(&self, field: Element) -> bool {
        matches!(
            self.control(field),
            Some(Control::Text { masked: true, .. })
        )
    }

    /// Where the list of an open menu is.
    fn menu_area(&self, menu: &Menu) -> Option<MenuArea> {
        let page = self.page()?;
        let page = page.borrow();
        let top = self.tab.history.get(self.tab.current)?.scroll;
        let area = page.field_area(menu.select)?;
        let row = area.rows.start.max(top) - top;
        if row >= self.rows || area.rows.end <= top {
            return None;
        }
        // Open towards the side that has room.
        let size = menu.shown().len();
        let below = self.rows - row - 1;
        let opens_down = below >= size.min(8) || below >= row;
        let count = size.min(if opens_down { below } else { row });
        let start = if opens_down { row + 1 } else { row - count };
        let widest = menu.choices.iter().map(|choice| width(&choice.label));
        let cols = (widest.max().unwrap_or(0) + 3).max(area.cols.len());
        let cols = cols.min(self.cols);
        let col = area.cols.start.min(self.cols - cols);
        Some(MenuArea {
            rows: start..start + count,
            cols: col..col + cols,
            first: first_shown(menu.picked, count),
        })
    }

    /// Scrolls to the field or menu that the user is working in, if it is not on screen.
    fn show_active(&mut self) {
        let rows = self.active().and_then(|control| {
            let page = self.page()?;
            page.borrow().drawn_field(control)
        });
        if let Some(rows) = rows {
            self.show_drawn(rows);
        }
    }

    /// Scrolls to some rows if they are not on screen.
    fn show_rows(&mut self, rows: Range<usize>) {
        let Some(entry) = self.tab.history.get(self.tab.current) else {
            return;
        };
        let first = entry.scroll + self.hidden_rows();
        let is_visible =
            rows.start >= first && (rows.end <= entry.scroll + self.rows || rows.start == first);
        if !is_visible {
            // Leave some of what comes before it, such as its label.
            let above = self.rows.saturating_sub(rows.len()) / 3;
            let top = rows.start.saturating_sub(above);
            self.scroll_to(top.min(self.clear_top(rows.start)));
            self.show_headers(false);
        }
    }

    /// How many rows at the top of the screen show headers instead of what is there on the page.
    fn hidden_rows(&self) -> usize {
        let page = self.page();
        page.map_or(0, |page| page.borrow().painting.hidden_rows())
    }

    /// The closest row above the given one that can be at the top of the screen without a header hiding that one.
    fn clear_top(&self, row: usize) -> usize {
        let page = self.page();
        page.map_or(row, |page| page.borrow().painting.clear_top(None, row))
    }

    /// Lets headers take room or not, depending on which way the user scrolls.
    fn show_headers(&self, is_shown: bool) {
        if let Some(page) = self.page() {
            page.borrow_mut().painting.show_headers(is_shown);
        }
    }

    /// The current page, unless it must stay as it is because its links are labelled.
    fn changing_page(&self) -> Option<Rc<RefCell<Page>>> {
        self.page().filter(|_| !matches!(self.mode, Mode::Hints(_)))
    }

    fn page(&self) -> Option<Rc<RefCell<Page>>> {
        let page = self.tab.page()?;
        // Whoever uses it already has asked for it here before.
        if let Ok(mut page) = page.try_borrow_mut() {
            page.painting.look_at(self.top(), self.rows);
        }
        Some(page)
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
        if let Some(entry) = self.tab.history.get(self.tab.current) {
            self.scroll_to(entry.scroll.saturating_add_signed(rows));
        }
    }

    fn scroll_to(&mut self, row: usize) {
        if self.page().is_none_or(|page| !page.borrow().has_view()) {
            // This is where the user was when the page was here the last time.
            return;
        }
        let row = row.min(self.last_scroll());
        if row != self.top() {
            // They come back when the user scrolls up, and not because of anything else.
            self.show_headers(false);
        }
        if let Some(entry) = self.tab.history.get_mut(self.tab.current) {
            entry.scroll = row;
        }
    }

    /// Everything on screen, as text and terminal commands, without the pictures that the terminal draws.
    #[cfg(test)]
    fn frame(&self) -> String {
        self.frame_with(&Hung::default())
    }

    /// Everything on screen, as text and terminal commands.
    fn frame_with(&self, hung: &Hung) -> String {
        let mut out = String::from("\x1b[?25l\x1b[0m");
        if self.gallery.cell().is_some() {
            // Each row brings its own.
            out.push_str(&clear_behind_texts());
            out.push_str(&clear_markers());
        }
        let entry = self.tab.history.get(self.tab.current);
        let page = self.page();
        let list = self.list_rows().or_else(|| self.file_rows());
        let list = list.or_else(|| hung.screen_rows(self.cols));
        let (marked, plain) = (self.marked(), Marked::default());
        let marks_in = |row: Option<usize>| {
            let row = row.filter(|row| *row < self.rows)?;
            Some(marked.get(&row).unwrap_or(&plain))
        };
        for row in 0..self.rows {
            let _ = write!(out, "\x1b[{};1H", row + 1);
            match (&page, entry) {
                _ if let Some(rows) = &list => {
                    out.push_str(rows.get(row).map_or("\x1b[0m\x1b[K", String::as_str));
                }
                (Some(page), Some(entry)) => {
                    let page = page.borrow();
                    let mut marks = Marks {
                        own: marks_in(Some(row)),
                        ..Marks::default()
                    };
                    if self.has_large_titles {
                        marks.above = marks_in(row.checked_sub(1));
                        marks.below = marks_in(Some(row + 1));
                    }
                    let (painting, row) = (&page.painting, entry.scroll + row);
                    painting
                        .grid
                        .write_row_with(&mut out, row, &marks, |id, col| {
                            let (_, print) = painting.print(id)?;
                            hung.seat(id, print.size, print.place(col, row)?)
                        });
                }
                _ => out.push_str("\x1b[K"),
            }
        }
        if list.is_none() {
            self.write_marks(&mut out);
            self.write_markers(&mut out, hung);
            self.write_cuts(&mut out);
        }
        self.write_suggestions(&mut out);
        self.write_note(&mut out);
        if let (Mode::Hints(hints), Some(entry)) = (&self.mode, entry) {
            for (index, label) in hints.shown() {
                let is_picked = hints.picked == Some(index);
                let style = self.palette.label(is_picked, label.is_second);
                label.write(&mut out, &hints.typed, &style, entry.scroll);
            }
        }
        let page_cursor = self.write_active(&mut out).or(self.cursor_place());
        if self.has_bar() {
            let _ = write!(out, "\x1b[{};1H{}", self.rows + 1, self.bar());
        }
        out.push_str(&self.status_start());
        let cursor = self.write_status(&mut out).or(page_cursor);
        if let Some((row, col)) = cursor {
            let _ = write!(out, "\x1b[{};{}H\x1b[?25h", row + 1, col + 1);
        }
        out
    }

    /// How the status bar starts in a frame.
    fn status_start(&self) -> String {
        format!("\x1b[{};1H\x1b[0;7m", self.status_row() + 1)
    }

    /// The part of a frame to show after another one that is on screen. Often this is only the status bar.
    fn news_in<'a>(&self, frame: &'a str, before: &str) -> &'a str {
        if frame == before {
            return "";
        }
        let start = self.status_start();
        match (frame.rfind(&start), before.rfind(&start)) {
            (Some(status), Some(other)) if frame[..status] == before[..other] => &frame[status..],
            _ => frame,
        }
    }

    /// The row of the status bar.
    fn status_row(&self) -> usize {
        self.rows + usize::from(self.has_bar())
    }

    /// The part of the list of files that is on screen, if the user is choosing one.
    fn file_rows(&self) -> Option<Vec<String>> {
        let Mode::Files(_, picker) = &self.mode else {
            return None;
        };
        let rows = picker.rows(self.cols, self.rows).into_iter().map(|row| {
            let style = match row {
                Row {
                    is_picked: true, ..
                } => &self.palette.active,
                Row { is_faint: true, .. } => "\x1b[0;2m",
                Row { .. } => "\x1b[0m",
            };
            format!("{style}{}\x1b[0m", row.text)
        });
        Some(rows.collect())
    }

    /// The colors of what the user has searched for and selected, for each row of the screen that has any.
    fn marked(&self) -> HashMap<usize, Marked<'_>> {
        let mut marked: HashMap<_, Marked<'_>> = HashMap::new();
        let top = self.top();
        let page = self.page();
        let page = page.as_ref().map(|page| page.borrow());
        let mut add = |(row, cols): (usize, Range<usize>), color| {
            // It may be out of sight in its area or box, or have something else over it.
            let seen = page.as_ref().filter(|_| !cols.is_empty());
            let seen = seen.and_then(|page| {
                let (at, cols) = page.painting.seen(row, cols)?;
                (page.painting.source(at, cols.start) == row).then_some((at, cols))
            });
            let Some((row, cols)) = seen else { return };
            if let Some(row) = row.checked_sub(top).filter(|row| *row < self.rows) {
                marked.entry(row).or_default().add(cols, color);
            }
        };
        // In a PDF, several letters can be in a cell.
        let is_exact = page.as_ref().is_some_and(|page| page.is_printed());
        if let Some(find) = self.tab.find.as_ref().filter(|_| !is_exact) {
            for (index, found) in find.found.iter().enumerate() {
                let color = match find.current == Some(index) {
                    true => &self.palette.current,
                    false => &self.palette.found,
                };
                found.parts.iter().for_each(|part| add(part.clone(), color));
            }
        }
        if let Some(selection) = self.selected().filter(|_| !is_exact) {
            let cells = selection.cells();
            cells.for_each(|cells| add(cells, &self.palette.selected));
        }
        for (row, cols) in self.covered() {
            marked.entry(row).or_default().cover(cols);
        }
        marked
    }

    /// The cells of the page on screen that something else is drawn over: a row and some of its columns.
    fn covered(&self) -> Vec<(usize, Range<usize>)> {
        let top = self.top();
        let areas = |rows: Range<usize>, cols: Range<usize>| {
            let areas = rows.map(|row| (row, cols.clone()));
            areas.collect()
        };
        match &self.mode {
            Mode::Hints(hints) => {
                let labels = hints.shown().map(|(_, label)| label);
                let cells = labels.map(|label| (label.spot.row.checked_sub(top), label.cols()));
                cells.filter_map(|(row, cols)| Some((row?, cols))).collect()
            }
            Mode::Edit { .. } => self.active_area().map_or(Vec::new(), |(area, rows)| {
                areas(rows.start - top..rows.end - top, area.cols)
            }),
            Mode::Choose(menu) => self
                .menu_area(menu)
                .map_or(Vec::new(), |list| areas(list.rows, list.cols)),
            Mode::Note(_) => self
                .note_sheet()
                .map_or(Vec::new(), |sheet| areas(sheet.rows, 0..self.cols)),
            _ => self
                .suggestion_rows()
                .map_or(Vec::new(), |(rows, _)| areas(rows, 0..self.cols)),
        }
    }

    /// Draws the field or menu that the user is working in over the page. Gives the row and column
    /// of the cursor if it belongs there.
    fn write_active(&self, out: &mut String) -> Option<(usize, usize)> {
        let page = self.page()?;
        let page = page.borrow();
        let top = self.tab.history.get(self.tab.current)?.scroll;
        let (area, rows) = self.active_area()?;
        let row = rows.start - top;
        let mut line = |row: usize, col: usize, style: &str, text: &str| {
            let _ = write!(out, "\x1b[{};{}H{style}{text}\x1b[0m", row + 1, col + 1);
        };
        match &self.mode {
            Mode::Edit { field, prompt } => {
                let cols = area.cols.len();
                let view = if self.is_masked(*field) {
                    prompt.masked().view(cols, rows.len())
                } else {
                    prompt.view(cols, rows.len())
                };
                for index in 0..rows.len() {
                    let text = view.lines.get(index).map_or("", String::as_str);
                    line(
                        row + index,
                        area.cols.start,
                        &self.palette.active,
                        &fit(text, cols),
                    );
                }
                let (cursor_row, cursor_col) = view.cursor;
                Some((row + cursor_row, area.cols.start + cursor_col))
            }
            Mode::Choose(menu) => {
                let shown = menu.shown();
                let part = page.part(menu.select.frame);
                let chosen = part.map_or(Vec::new(), |part| part.chosen(menu.select.node));
                let list = self.menu_area(menu)?;
                let shown = shown.iter().enumerate().skip(list.first);
                for (row, (index, choice)) in list.rows.zip(shown) {
                    let mark = if chosen.contains(&choice.id) {
                        '•'
                    } else {
                        ' '
                    };
                    let style = match index == menu.picked {
                        true => &self.palette.active,
                        false => &self.palette.menu,
                    };
                    let text = fit(&format!("{mark} {}", choice.label), list.cols.len());
                    line(row, list.cols.start, style, &text);
                }
                None
            }
            _ => None,
        }
    }

    /// Draws the status bar. Gives the row and column of the cursor if it belongs there.
    fn write_status(&self, out: &mut String) -> Option<(usize, usize)> {
        let Some(line) = self.prompt_line() else {
            let status = self.status();
            out.push_str(&status.left);
            out.push_str(&status.right);
            out.push_str("\x1b[0m");
            return None;
        };
        let view = match line.is_masked {
            true => line.prompt.masked().view(line.space, 1),
            false => line.prompt.view(line.space, 1),
        };
        let start = width(&line.label);
        out.push_str(&fit(&line.label, start.min(self.cols)));
        out.push_str(&fit(&view.lines[0], line.space));
        out.push_str(&line.help);
        out.push_str("\x1b[0m");
        let col = start + view.cursor.1;
        Some((self.status_row(), col.min(self.cols - 1)))
    }

    /// How much the user has found.
    fn count_text(&self) -> String {
        let count = self.tab.find.as_ref().map(|find| match find.current {
            _ if find.found.is_empty() && self.is_loading_frames() => "Still loading ".to_owned(),
            _ if find.found.is_empty() => "Not found ".to_owned(),
            Some(current) => format!("{} of {} ", current + 1, find.found.len()),
            None => format!("{} found ", find.found.len()),
        });
        count.unwrap_or_default()
    }

    /// What the user is typing in the status bar, unless there is a message.
    fn prompt_line(&self) -> Option<PromptLine<'_>> {
        if self.message.is_some() {
            return None;
        }
        let count;
        let (label, prompt, help): (String, _, _) = match &self.mode {
            Mode::Address {
                prompt,
                in_tab,
                suggestions,
            } => {
                let label = if *in_tab {
                    " In a new tab: "
                } else {
                    " Go to: "
                };
                (label.into(), prompt, suggestions.help())
            }
            Mode::Find { prompt, .. } => {
                count = self.count_text();
                (" Find: ".into(), prompt, count.as_str())
            }
            Mode::Question {
                text,
                reply: Some(prompt),
                ..
            } => {
                let question = fit(&format!(" {text} "), (width(text) + 2).min(self.cols / 2));
                (question, prompt, "")
            }
            Mode::Login {
                name,
                prompt,
                is_again,
            } => {
                let (label, help) = self.login_text(name.is_some(), *is_again);
                (label, prompt, help)
            }
            Mode::Unlock(prompt) => {
                let (label, help) = self.unlock_text();
                (label, prompt, help)
            }
            Mode::Choose(menu) => {
                let help = if self.takes_several(menu.select) {
                    "Type to search, Enter to add or remove, Esc: done "
                } else {
                    "Type to search, Enter to choose, Esc: cancel "
                };
                (" Choose: ".into(), &menu.filter, help)
            }
            Mode::Files(_, picker) => {
                let help = if picker.wish.several {
                    "Tab: complete, Enter to add or remove, Esc: done "
                } else {
                    "Tab: complete, Enter to choose, Esc: cancel "
                };
                (" File: ".into(), &picker.prompt, help)
            }
            Mode::List(Listing { list, filter, .. }) => {
                let (label, help) = match list {
                    List::Bookmarks => (
                        " Bookmarks: ",
                        "Type to search, Enter to open, Delete to remove, Esc: close ",
                    ),
                    List::History => (
                        " History: ",
                        "Type to search, Enter to open, Delete to forget, Esc: close ",
                    ),
                    List::Files => (
                        " Saved files: ",
                        "Type to search, Enter to open, Delete to remove, Esc: close ",
                    ),
                    List::Contents => (
                        " Contents: ",
                        "Type to search, Enter to go there, Esc: close ",
                    ),
                    List::Notes => (" Notes: ", "Type to search, Enter to read, Esc: close "),
                };
                (label.into(), filter, help)
            }
            _ => return None,
        };
        // What the user types is more important.
        let typed = width(&label) + width(prompt.text()) + 1;
        let help = if self.cols >= help.len() + typed.max(30) {
            help
        } else {
            ""
        };
        Some(PromptLine {
            space: self.cols.saturating_sub(width(&label) + help.len()),
            help: help.into(),
            label,
            prompt,
            is_masked: matches!(
                self.mode,
                Mode::Login { name: Some(_), .. } | Mode::Unlock(_)
            ),
        })
    }

    /// Which page of a PDF is in the middle of the screen, such as `page 3 of 15`.
    fn paper_pages(&self) -> Option<String> {
        let page = self.page()?;
        let page = page.borrow();
        let paper = page.paper.as_ref().filter(|_| page.is_printed())?;
        // The last one can be too short to get there.
        let row = match self.progress() {
            (row, last) if row == last => usize::MAX,
            (row, _) => row + self.rows / 2,
        };
        let zoom = match paper.zoom() {
            100 => String::new(),
            zoom => format!(", {zoom}%"),
        };
        let unsaved = if paper.is_unsaved() {
            ", not saved"
        } else {
            ""
        };
        Some(format!(
            "page {} of {}{zoom}{unsaved}",
            paper.page_at(row),
            paper.len()
        ))
    }

    fn status(&self) -> Status {
        let pointed = self.pointed();
        if matches!(self.mode, Mode::Play)
            && self.message.is_none()
            && pointed.is_none()
            && let Some(status) = self.show_status()
        {
            return status;
        }
        let entry = self.tab.history.get(self.tab.current);
        let position = match (entry, self.progress()) {
            // This is long, and a question is more important.
            _ if matches!(self.mode, Mode::Confirm(_)) && self.shows_paper() => String::new(),
            _ if let Some(pages) = self.paper_pages() => pages,
            (None, _) => String::new(),
            (_, (_, 0)) => "All".into(),
            (Some(_), (row, last)) => format!("{}%", row * 100 / last),
        };
        // The keys are only worth showing if they leave enough room for the title.
        let is_paper = self.shows_paper();
        let is_live = self.page().is_some_and(|page| page.borrow().is_live()) && !is_paper;
        let scripts = if is_live { " JS" } else { "" };
        let is_article = self.shows_article();
        let article = match (is_article, is_paper) {
            (true, true) => " Text",
            (true, false) => " Article",
            _ => "",
        };
        let sent = self.sent().map(|percent| format!(" ↑ {percent}%"));
        let progress = self.saved_part() + &sent.unwrap_or_default();
        let count = self.count_text();
        let show = self.show_text().unwrap_or_default();
        let mut right = format!("{show} {count}{progress}{article}{scripts} {position:>4} ");
        let is_asking = matches!(self.mode, Mode::Question { .. } | Mode::Confirm(_));
        let selection = self.selection_text();
        let (keys, enough) = match self.shows_file() {
            true if is_article => (PAPER_TEXT_KEYS, 100),
            true if is_paper => (PAPER_KEYS, 110),
            true => (PICTURE_KEYS, 80),
            false if is_article => (ARTICLE_KEYS, 110),
            false if self.has_bar() => (TAB_KEYS, 110),
            false => (KEYS, 110),
        };
        // They only do something else while there are labels. The hint for a form needs the room.
        let area = self
            .area_text()
            .filter(|_| matches!(self.mode, Mode::Normal));
        let has_room =
            pointed.is_none() && self.message.is_none() && selection.is_none() && area.is_none();
        let has_keys = self.cols >= enough
            && has_room
            && !is_asking
            && !matches!(self.mode, Mode::Hints(_) | Mode::Note(_))
            && !(is_paper && matches!(self.mode, Mode::Edit { .. }));
        let keys = match has_keys {
            true => self.keys.list(keys),
            false => String::new(),
        };
        if has_keys {
            right.insert_str(0, &format!("  {keys} "));
        }
        let space = self.cols.saturating_sub(width(&right));
        let left = if let Mode::Question { text, .. } = &self.mode {
            format!("{text}  (y: yes, n: no)")
        } else if let Mode::Confirm(what) = &self.mode {
            self.confirm_text(what, space.saturating_sub(1))
        } else if let Some(pointed) = pointed {
            shorten(&pointed, space.saturating_sub(1))
        } else if let Some(message) = &self.message {
            message.clone()
        } else if let Some(note) = self.note_text() {
            note
        } else if let Some(selection) = selection {
            selection
        } else if let Some(loading) = &self.tab.loading {
            let address = address::readable(&loading.url);
            format!("{} {address}  (Esc to stop)", loading.label)
        } else if let Some(url) = self.frame_on_its_way() {
            format!("Loading {}  (Esc to stop)", address::readable(&url))
        } else if self.export.is_some() {
            "Opening it in another program".into()
        } else if let (Mode::Normal, Some(Some(text))) = (&self.mode, self.next(next_text)) {
            text
        } else if let Mode::Hints(hints) = &self.mode {
            self.hint_text(hints, space.saturating_sub(1))
        } else if let Mode::Edit { field, .. } = self.mode {
            match self.control(field) {
                Some(Control::Text {
                    multiline: true, ..
                }) => "Type your text  (Tab: next field, Esc: done)",
                _ if self.shows_paper() => "Type your text  (Tab: next field, Enter: done)",
                _ => "Enter to send  (Tab: next field, Esc: done)",
            }
            .into()
        } else if self.awaits_article() {
            let key = self.keys.hint(Command::Article);
            let key = key.map(|key| format!("  ({key} to stop)"));
            let text = if is_paper {
                "Reading the text"
            } else {
                "Looking for the article"
            };
            text.to_owned() + &key.unwrap_or_default()
        } else if self.leaves_article() {
            "Going back to the whole page".into()
        } else if let Some(area) = area {
            area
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
            let quit = self.keys.hint(Command::Quit);
            let quit = quit.map(|key| format!(", or {key} to quit"));
            let open = self.keys.press(Command::Open);
            format!("{open} to open an address{}", quit.unwrap_or_default())
        };
        Status {
            left: fit(&format!(" {left}"), space),
            right: fit(&right, self.cols - space),
            keys: (space + 2, keys),
            bar: None,
        }
    }
}

/// Tells the user that the page goes to another one.
fn next_text(next: &Next) -> Option<String> {
    let address = address::readable(&next.url);
    let seconds = next.seconds();
    (!next.is_same).then(|| format!("Goes on in {seconds} s  (Esc to stay)  {address}"))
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

/// The row of the drawing that an address's `#fragment` points to.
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
        .or_else(|| page.paper.as_ref()?.row_of(&decoded))
}

mod areas;
mod leads;
mod lists;
mod mouse;
mod notes;
mod pictures;
mod playing;
mod saving;
mod selecting;
mod suggestions;
mod tabs;
mod ties;
mod videos;
mod widths;

#[cfg(test)]
mod area_tests;
#[cfg(test)]
mod article_tests;
#[cfg(test)]
mod behind_tests;
#[cfg(test)]
mod film_tests;
#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod paper_tests;
#[cfg(test)]
mod peer_tests;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod pin_tests;
#[cfg(test)]
mod refresh_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod title_tests;
#[cfg(test)]
mod width_tests;
