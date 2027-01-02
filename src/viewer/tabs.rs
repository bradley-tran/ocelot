//! Keeps several pages open. The user looks at one of them, and the others are a key away.
//!
//! What is in the others stands still, but they go on loading. That happens on the same thread as
//! everything else, so it waits while the user is busy.

use std::cmp::Reverse;
use std::future::{pending, ready};
use std::sync::atomic::{AtomicU32, Ordering};

use tokio::sync::Notify;
use tokio::time::timeout;

use super::ties::Opening;
use super::*;
use crate::page::{Caller, Locked, MAX_FORWARDS};
use crate::policy::Stance;
use crate::session::{Saved, SavedPlace, SavedTab};
use crate::storage::Memory;
use crate::visited;

/// How many tabs beside the one that the user sees keep pages with scripts, each of which needs a
/// process of its own. The others load them again.
const KEPT_TABS: usize = if cfg!(test) { 3 } else { 8 };
/// How many closed tabs can be brought back.
const MOST_CLOSED: usize = 10;
/// How many places of a tab are written down for the next time, and how many of these can come after the
/// current one.
const MOST_PLACES: usize = 50;
const MOST_AFTER: usize = 10;
/// Longer addresses hold whole files.
const LONGEST_ADDRESS: usize = 10_000;
/// How long a page that nobody has seen yet can go on loading. Some never end.
const UNSEEN_PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 15 });
/// How often to look for pictures that have arrived in there.
const LATE_PARTS: Duration = Duration::from_millis(50);
/// Loading in the background goes on when the user has not pressed a key for this long.
const QUIET: Duration = Duration::from_millis(300);
/// After this much work, somebody else gets a turn.
const TURN: Duration = Duration::from_millis(10);

/// How many messages for others a page can have that nobody has seen yet.
const MOST_UNHEARD: usize = 1000;

/// How many cells a tab has in the bar, depending on how many there are.
const LEAST_COLS: usize = 14;
const MOST_COLS: usize = 30;

pub type TabId = u32;

/// How close a tab is to the user.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Presence {
    /// It is on screen.
    Shown,
    /// Its page runs, because it and the one on screen know each other.
    Awake,
    /// Its page stands still once it has loaded.
    Asleep,
}

/// A page that is open, with those that the user has seen there before.
pub struct Tab {
    pub id: TabId,
    pub presence: Presence,
    pub history: Vec<Entry>,
    /// Position in the history, which is empty until the first page has loaded.
    pub current: usize,
    pub loading: Option<Loading>,
    /// A PDF that has arrived, but needs a password.
    pub locked: Option<(Box<Locked>, Target)>,
    pub find: Option<Find>,
    /// When something last arrived in a frame.
    pub frame_came: Option<Instant>,
    /// When the current page came, if it is still loading other things.
    pub came: Option<Instant>,
    /// The title of the current page, if that has been given up.
    title: String,
    /// What to tell the user when they come here.
    pub note: Option<String>,
    /// Where the user came from, so that they get back there when they close this one.
    pub opener: Option<TabId>,
    /// Nothing if the user has opened it.
    pub opening: Option<Opening>,
    /// The page that it shows or has shown last.
    pub stance: Option<Stance>,
    /// What its pages have stored for as long as it is there.
    pub session: Arc<Memory>,
    /// When the user was here, or when it was opened.
    seen: Instant,
    /// Forms that are not saved, from the part of the history that is gone. They get a tab of their own.
    forms: Vec<Entry>,
}

impl Tab {
    pub fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        Self {
            id: LAST.fetch_add(1, Ordering::Relaxed),
            presence: Presence::Asleep,
            history: Vec::new(),
            current: 0,
            loading: None,
            locked: None,
            find: None,
            frame_came: None,
            came: None,
            title: String::new(),
            note: None,
            opener: None,
            opening: None,
            stance: None,
            session: Arc::default(),
            seen: Instant::now(),
            forms: Vec::new(),
        }
    }

    /// A tab that the user had open the last time. Its page is loaded when they go there.
    pub(super) fn from_saved(saved: SavedTab) -> Self {
        let places = saved.places.into_iter();
        let history = places.map(|place| Entry {
            url: place.url,
            page: None,
            scroll: place.row,
            is_answer: false,
            is_noted: true,
            state: 0,
            frames: Vec::new(),
            areas: Places::of_main(place.main),
            is_article: place.is_article,
        });
        Self {
            history: history.collect(),
            current: saved.current,
            title: saved.title,
            ..Self::new()
        }
    }

    /// What is needed to load the pages again. Gives nothing if there is nothing to load.
    pub(super) fn to_saved(&self) -> Option<SavedTab> {
        let mut places: Vec<SavedPlace> = Vec::new();
        let mut current = 0;
        for (index, entry) in self.history.iter().enumerate() {
            // Nobody wants to send a form again by accident.
            if entry.is_answer || entry.url.as_str().len() > LONGEST_ADDRESS {
                continue;
            }
            // Something has changed in a frame there.
            let is_same = places.last().is_some_and(|place| place.url == entry.url);
            if is_same && index <= self.current {
                places.pop();
            } else if is_same || places.len() > current + MOST_AFTER {
                continue;
            }
            if index <= self.current {
                current = places.len();
            }
            places.push(SavedPlace {
                url: entry.url.clone(),
                row: entry.scroll,
                main: match &entry.page {
                    Some(page) if index == self.current => page.borrow().painting.main_scroll(),
                    _ => entry.areas.main,
                },
                is_article: entry.is_article,
            });
        }
        let extra = places.len().saturating_sub(MOST_PLACES);
        places.drain(..extra);
        current = current.saturating_sub(extra);
        if self.history.is_empty()
            && let Some(loading) = &self.loading
        {
            places.push(SavedPlace {
                url: loading.url.clone(),
                row: 0,
                main: 0,
                is_article: false,
            });
        }
        let entry = self.history.get(self.current);
        let is_current = entry.is_some_and(|entry| {
            places
                .get(current)
                .is_some_and(|place| place.url == entry.url)
        });
        (!places.is_empty()).then(|| SavedTab {
            title: if is_current {
                self.title()
            } else {
                String::new()
            },
            places,
            current,
        })
    }

    pub fn page(&self) -> Option<Rc<RefCell<Page>>> {
        self.history.get(self.current)?.page.clone()
    }

    /// Whether there is nothing in it, and nothing on its way.
    fn is_empty(&self) -> bool {
        self.history.is_empty() && self.loading.is_none() && self.locked.is_none()
    }

    /// Notes where the frames and areas of the current page are, so that the user can come back to that.
    pub fn note_places(&mut self) {
        if let Some(page) = self.page() {
            let page = page.borrow();
            let entry = &mut self.history[self.current];
            entry.frames = page.frame_places();
            entry.areas = Places::of(&page);
        }
    }

    /// Puts a page that has loaded into the history.
    pub fn take_in(&mut self, mut page: Page, target: Target) {
        let is_running = self.presence != Presence::Asleep;
        let came = (is_running && !page.is_finished()).then(Instant::now);
        let (url, is_answer) = (page.url.clone(), page.is_answer);
        let row = fragment_row(&page, &url);
        let row = row.map_or(0, |row| page.painting.show_at_top(row));
        let areas = Places::of(&page);
        let mut entry = Entry {
            url,
            page: Some(Rc::new(RefCell::new(page))),
            scroll: row,
            is_answer,
            is_noted: false,
            state: 0,
            frames: Vec::new(),
            areas,
            is_article: false,
        };
        match target {
            Target::Back => {
                self.history[self.current].page = entry.page;
                self.visit(self.current);
            }
            Target::Existing(index) if index < self.history.len() => {
                if index == self.current {
                    self.note_places();
                }
                let old = &self.history[index];
                if old.url == entry.url {
                    entry.scroll = old.scroll;
                    let main = old.areas.main;
                    if let Some(page) = &entry.page {
                        page.borrow_mut().start_in_main(main);
                    }
                    entry.areas = Places::of_main(main);
                }
                let is_same = is_same_place(&old.url, &entry.url);
                entry.is_noted = old.is_noted && is_same;
                entry.is_article = old.is_article && is_same;
                if let Some(page) = entry.page.as_ref().filter(|_| entry.is_article) {
                    page.borrow_mut().open_article(entry.scroll);
                }
                self.history[index] = entry;
                self.visit(index);
            }
            _ => self.push(entry),
        }
        self.came = came;
    }

    /// Lets the page run or puts it to sleep, now that the user is somewhere else.
    pub fn rest(&mut self, presence: Presence, loader: &Loader, manner: Manner) {
        if self.presence == presence {
            return;
        }
        self.presence = presence;
        if presence == Presence::Asleep {
            if let Some(page) = self.page() {
                page.borrow_mut().release();
            }
            self.load_on(loader, manner);
        }
        self.visit(self.current);
    }

    /// Lets what is still loading go on while the user is somewhere else.
    pub fn load_on(&mut self, loader: &Loader, manner: Manner) {
        if self.loading.is_none() {
            self.loading = self.unfinished();
        }
        if let Some(loading) = &mut self.loading {
            let wanted = Rc::new(Notify::new());
            loading.wanted = Some(wanted.clone());
            let page = std::mem::replace(&mut loading.page, Box::pin(pending()));
            let is_new = loading.target != Target::Back;
            let caller = loading.caller.clone();
            let loader = loader.in_tab(&self.session);
            let page = load_unseen(loader, page, is_new, manner, caller, wanted);
            loading.page = Box::pin(page);
        }
    }

    /// Takes the current page away if it has not loaded completely.
    fn unfinished(&mut self) -> Option<Loading> {
        let is_recent = self.came.take()?.elapsed() < UNSEEN_PATIENCE;
        let title = self.title();
        let entry = self.history.get_mut(self.current)?;
        let page = entry
            .page
            .take_if(|page| is_recent && !page.borrow().is_used())?;
        match Rc::try_unwrap(page) {
            Ok(page) => {
                self.title = title;
                Some(Loading {
                    url: entry.url.clone(),
                    label: "Loading",
                    target: Target::Back,
                    page: Box::pin(ready(Ok(Visit::Page(Box::new(page.into_inner()))))),
                    wanted: None,
                    caller: None,
                })
            }
            Err(page) => {
                // Other entries show it as well.
                entry.page = Some(page);
                None
            }
        }
    }

    /// Notes that the scripts of the current page have given it another address. Tells whether there is a
    /// new entry for that.
    pub fn enter(
        &mut self,
        page: &Rc<RefCell<Page>>,
        state: u32,
        url: &str,
        is_replacement: bool,
    ) -> bool {
        let Ok(url) = Url::parse(url) else {
            return false;
        };
        page.borrow_mut().url = url.clone();
        let own = self.history.iter().filter(|entry| {
            let other = entry.page.as_ref();
            other.is_some_and(|other| Rc::ptr_eq(other, page))
        });
        if is_replacement || own.count() >= MAX_ENTRIES {
            let entry = &mut self.history[self.current];
            (entry.url, entry.state) = (url, state);
            return false;
        }
        let areas = Places::of(&page.borrow());
        let before = &self.history[self.current];
        self.push(Entry {
            is_noted: before.is_noted && is_same_place(&before.url, &url),
            url,
            page: Some(page.clone()),
            scroll: before.scroll,
            is_answer: false,
            state,
            frames: Vec::new(),
            areas,
            is_article: before.is_article,
        });
        true
    }

    /// Notes whether the user wants to see only the article of the current page.
    pub fn note_article(&mut self, is_wanted: bool) {
        let current = self.page();
        for entry in &mut self.history {
            let page = entry.page.as_ref().zip(current.as_ref());
            if page.is_some_and(|(page, current)| Rc::ptr_eq(page, current)) {
                entry.is_article = is_wanted;
            }
        }
    }

    /// Adds an entry after the current one, replacing everything that came after it.
    pub fn push(&mut self, entry: Entry) {
        self.note_places();
        let gone = self
            .history
            .split_off((self.current + 1).min(self.history.len()));
        self.history.push(entry);
        for entry in gone {
            let Some(page) = entry
                .page
                .as_ref()
                .filter(|page| page.borrow().is_unsaved())
            else {
                continue;
            };
            // A page can have several entries, such as one for each chapter.
            let is_it = |other: &Entry| other.page.as_ref().is_some_and(|it| Rc::ptr_eq(it, page));
            if !self.history.iter().chain(&self.forms).any(is_it) {
                self.forms.push(entry);
            }
        }
        self.visit(self.history.len() - 1);
    }

    /// Goes to an entry. If nobody sees the tab, it only keeps the page of this one.
    pub fn visit(&mut self, index: usize) {
        self.current = index;
        let is_running = self.presence != Presence::Asleep;
        let current = self.page();
        let mut kept = Vec::new();
        for (other, entry) in self.history.iter().enumerate() {
            let Some(page) = &entry.page else { continue };
            let is_current = current.as_ref().is_some_and(|c| Rc::ptr_eq(c, page));
            page.borrow_mut().set_shown(is_current && is_running);
            let distance = match page.borrow().is_live() {
                _ if self.presence != Presence::Shown => 0,
                true => KEPT_LIVE,
                false => KEPT_PAGES,
            };
            // The answer to a form could only be loaded again by sending the form again.
            // What somebody has filled in would be gone.
            let is_needed = entry.is_answer || page.borrow().is_unsaved();
            if other.abs_diff(index) <= distance || is_needed {
                kept.push(page.clone());
            }
        }
        for entry in &mut self.history {
            // All entries of a page have to stay, or going back to one would start it again.
            entry
                .page
                .take_if(|page| !kept.iter().any(|kept| Rc::ptr_eq(kept, page)));
        }
    }

    /// The name of a PDF in its history with something filled in that is not saved.
    pub fn unsaved_paper(&self) -> Option<String> {
        self.history.iter().find_map(|entry| {
            let page = entry.page.as_ref()?.borrow();
            let paper = page.paper.as_ref().filter(|_| page.is_unsaved())?;
            Some(paper.name.clone())
        })
    }

    /// Gives up the pages that can be loaded again without losing anything.
    fn forget_pages(&mut self) {
        self.title = self.title();
        for entry in &mut self.history {
            let is_answer = entry.is_answer;
            entry
                .page
                .take_if(|page| !is_answer && !page.borrow().is_used());
        }
    }

    /// Notes that the user has been to the current page. It does not count if it could not be loaded, or if
    /// going there again would give something else.
    fn note_visit(&mut self, visited: &mut Visited) {
        let entry = self.history.get(self.current);
        if let Some(entry) = entry.filter(|entry| !entry.is_noted && !entry.is_answer)
            && let Some(page) = entry.page.clone()
            && page.borrow().problem.is_none()
        {
            let url = entry.url.clone();
            visited.add(&url, &page.borrow().title, visited::now());
            // The user can have been to several parts of it by now.
            for entry in &mut self.history {
                let other = entry.page.as_ref();
                entry.is_noted |= other.is_some_and(|other| Rc::ptr_eq(other, &page))
                    && is_same_place(&entry.url, &url);
            }
        }
        self.note_title(visited);
    }

    /// Notes what the current page is called now. Scripts can change that at any time until the user leaves.
    fn note_title(&self, visited: &mut Visited) {
        let entry = self.history.get(self.current);
        if let Some(entry) = entry.filter(|entry| entry.is_noted)
            && let Some(page) = &entry.page
        {
            visited.rename(&entry.url, &page.borrow().title);
        }
    }

    fn title(&self) -> String {
        let page = self.page();
        page.map_or_else(|| self.title.clone(), |page| page.borrow().title.clone())
    }

    /// What to call it, and whether it is about to show something else.
    fn name(&self) -> (String, bool) {
        let title = Some(self.title()).filter(|title| !title.trim().is_empty());
        let loading = self.loading.as_ref().map(|loading| &loading.url);
        let locked = self.locked.as_ref().map(|(locked, _)| locked.url());
        let entry = self.history.get(self.current).map(|entry| &entry.url);
        let address = || {
            let address = address::readable(entry.or(loading).or(locked)?);
            let start = address.find("://").map_or(0, |scheme| scheme + 3);
            let short = address[start..].trim_start_matches("www.");
            Some(short.trim_end_matches('/').to_owned())
        };
        let name = title.or_else(address).unwrap_or_default();
        (name, loading.is_some())
    }
}

/// Whether two addresses are for the same page in the list of visited ones.
fn is_same_place(one: &Url, other: &Url) -> bool {
    visited::address(one) == visited::address(other)
}

/// Which tabs the bar shows, and how many cells each of them has.
pub struct BarLayout {
    pub count: usize,
    pub size: usize,
    pub first: usize,
    pub fitting: usize,
}

impl BarLayout {
    /// The tab at a place, and whether its name is there. An arrow stands for the next one behind it.
    pub fn at(&self, col: usize) -> Option<(usize, bool)> {
        let has_arrows = self.fitting < self.count;
        let end = self.first + self.fitting;
        let Some(col) = col.checked_sub(has_arrows.into()) else {
            return Some((self.first.checked_sub(1)?, false));
        };
        match self.first + col / self.size {
            place if place < end => Some((place, true)),
            _ if has_arrows && end < self.count && col == self.fitting * self.size => {
                Some((end, false))
            }
            _ => None,
        }
    }
}

/// Works on what is on its way in the tabs that the user does not see. Gives the place of one that has
/// it, and what that is.
pub async fn unseen_loaded(
    others: &mut [Tab],
    last_key: Instant,
) -> (usize, Result<Visit, String>) {
    sleep_until(last_key + QUIET).await;
    poll_fn(|cx| {
        let start = Instant::now();
        for (index, tab) in others.iter_mut().enumerate() {
            let Some(loading) = &mut tab.loading else {
                continue;
            };
            if let Poll::Ready(result) = loading.page.as_mut().poll(cx) {
                return Poll::Ready((index, result));
            }
            if start.elapsed() > TURN {
                // The user may have pressed a key in the meantime.
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
        }
        Poll::Pending
    })
    .await
}

/// Waits for a page that nobody sees, and for everything that belongs to it. If the user goes there
/// before that, they get what there is. If the page is new to them, it can go to another one by itself.
async fn load_unseen(
    loader: Loader,
    mut visit: Work<Visit>,
    is_new: bool,
    manner: Manner,
    caller: Option<Caller>,
    wanted: Rc<Notify>,
) -> Result<Visit, String> {
    for _ in 0..MAX_FORWARDS {
        let mut page = match visit.await? {
            Visit::Page(page) => page,
            file => return Ok(file),
        };
        let mut unheard = Vec::new();
        let next = tokio::select! {
            biased;
            () = wanted.notified() => None,
            next = complete(&mut page, is_new, manner.rows, &mut unheard) => next,
            () = sleep(UNSEEN_PATIENCE) => None,
        };
        match next {
            Some(next) => visit = Box::pin(loader.clone().visit(next, manner, caller.clone())),
            None => {
                for (frame, message) in unheard {
                    page.keep(frame, message);
                }
                return Ok(Visit::Page(page));
            }
        }
    }
    Err("The pages keep sending each other on".into())
}

/// Waits until a page has loaded. Gives a request if it goes to another one instead, and keeps the
/// messages that are for the user.
async fn complete(
    page: &mut Page,
    is_new: bool,
    rows: usize,
    unheard: &mut Vec<(FrameId, FromPage)>,
) -> Option<Request> {
    loop {
        page.look(0, rows);
        if page.is_finished() && !page.is_waiting() {
            if page.is_stale() {
                let cols = page.painting.grid.cols;
                page.begin_refit(cols, rows, 0);
                if page.awaits_refit() {
                    poll_fn(|cx| page.poll_refit(cx)).await;
                }
                page.show_refit(0, None)?.ok()?;
                continue;
            }
            return None;
        }
        let news = timeout(LATE_PARTS, poll_fn(|cx| page.poll_news(cx)));
        let Ok((frame, news)) = news.await else {
            continue;
        };
        match page.take_news(frame, news) {
            Some(News::Message(FromPage::View(view))) => {
                page.show_in(frame, *view, 0);
            }
            Some(News::Message(FromPage::Open(open))) if is_new => match page.goal(frame, open) {
                Ok(Some((Goal::Frame(0), request))) => return Some(request),
                Ok(Some((Goal::Frame(to), request))) => page.send_frame(frame, to, request, false),
                _ => {}
            },
            Some(News::Message(message)) => {
                // Nothing more happens until the user comes, because its scripts wait for the answer.
                let is_last = matches!(
                    message,
                    FromPage::Ask { .. } | FromPage::Open(_) | FromPage::Close(_)
                );
                unheard.push((frame, message));
                if is_last || unheard.len() >= MOST_UNHEARD {
                    return None;
                }
            }
            Some(News::Crashed) => {
                page.problem = Some(STOPPED.into());
                return None;
            }
            _ => {}
        }
    }
}

impl Viewer {
    /// Goes to an address, or to the tabs from the last time.
    pub(super) fn start(&mut self, url: Option<Url>) {
        self.is_quick = url.is_some();
        if let Some(url) = url {
            return self.load(Request::get(url), Target::New, Reuse::Allowed);
        }
        let saved = self.session.take().unwrap_or_else(|problem| {
            self.unread = Some(problem);
            Saved::default()
        });
        let count = saved.tabs.len();
        self.others = saved.tabs.into_iter().map(Tab::from_saved).collect();
        if self.others.is_empty() {
            return self.ask_address(Prompt::default(), false);
        }
        self.place = saved.front;
        self.tab = self.others.remove(self.place);
        self.tab.presence = Presence::Shown;
        self.fit_rows();
        self.load_entry(self.tab.current);
        // Problems are more important, and the user sees the tabs anyway.
        if self.message.is_none() && self.unread.is_none() {
            self.message = Some(match count {
                1 => {
                    let press = self.keys.press(Command::Open);
                    format!("This page is from last time. {press} to go to another one")
                }
                _ => {
                    let key = self.keys.hint(Command::QuitAndForget);
                    let key = key.map(|key| format!(". {key} quits and forgets them"));
                    format!("{count} tabs are from last time{}", key.unwrap_or_default())
                }
            });
        }
    }

    /// Writes down the tabs, so that the user finds them again the next time.
    pub(super) fn remember(&mut self) {
        let mut saved = Saved::default();
        if !self.is_quick || !self.others.is_empty() {
            let (before, after) = self.others.split_at(self.place);
            let before: Vec<_> = before.iter().filter_map(Tab::to_saved).collect();
            saved.front = before.len();
            saved.tabs = before;
            let rest = [&self.tab].into_iter().chain(after);
            saved.tabs.extend(rest.filter_map(Tab::to_saved));
        }
        if let Err(problem) = self.session.save(&saved) {
            self.unread = Some(problem);
        }
        self.note_visits();
        if let Err(problem) = self.visited.save() {
            self.unread = Some(problem);
        }
    }

    /// Notes where the user has been before scripts give the page another address. If the user has done nothing
    /// since the last one, they do that by themselves, and only the last one counts.
    pub(super) fn note_moved(&mut self) {
        if self.last_key > self.moved {
            self.tab.note_visit(&mut self.visited);
        }
        self.moved = Instant::now();
    }

    /// Notes which pages the user has been to. Pages count once they stay for a moment, because some only
    /// lead to others, and scripts often say what a page is called a little later.
    pub(super) fn note_visits(&mut self) {
        for tab in self.others.iter_mut().chain([&mut self.tab]) {
            tab.note_visit(&mut self.visited);
        }
    }

    /// Tells the user what is gone if they quit now, although the pages may come back. A single page is
    /// not worth a question.
    pub(super) fn lost_with_tabs(&self) -> Option<String> {
        let is_used = |tab: &Tab| tab.page().is_some_and(|page| page.borrow().is_used());
        match self.count() {
            1 => None,
            count if !self.session.is_kept() => Some(format!("{count} tabs are open")),
            _ if is_used(&self.tab) || self.others.iter().any(is_used) => {
                Some("What you have entered on a page will be lost".into())
            }
            _ => None,
        }
    }

    /// The name of a PDF with something filled in that is not saved, in any tab.
    pub(super) fn unsaved_paper(&self) -> Option<String> {
        let mut tabs = std::iter::once(&self.tab).chain(&self.others);
        tabs.find_map(Tab::unsaved_paper)
    }

    /// How many tabs there are, and which one comes first.
    pub(super) fn count(&self) -> usize {
        self.others.len() + 1
    }

    /// Whether the user sees a list of the tabs. It is above the status bar, so that nothing on the page
    /// moves when they open the second one.
    pub(super) fn has_bar(&self) -> bool {
        /// With less than this, the page needs the row more.
        const LEAST_ROWS: usize = 4;
        !self.others.is_empty() && self.height >= LEAST_ROWS
    }

    /// Finds out how many rows are left for the page.
    pub(super) fn fit_rows(&mut self) {
        let below = 1 + usize::from(self.has_bar());
        self.rows = self.height.saturating_sub(below).max(1);
    }

    /// Opens a page in a new tab, next to the current one and behind those that were opened from it
    /// before. If the current page has asked for that, it says how.
    pub(super) fn open_tab(&mut self, request: Request, is_shown: bool, opening: Option<Opening>) {
        if is_shown && self.tab.is_empty() {
            return self.load(request, Target::New, Reuse::Allowed);
        }
        let mut tab = Tab::new();
        tab.opener = is_shown.then_some(self.tab.id);
        if opening.as_ref().is_some_and(|opening| opening.is_tied) {
            // The new page starts with the same things, but from then on, each has its own.
            tab.session = Arc::new(self.tab.session.copy());
        }
        tab.opening = opening;
        tab.loading = Some(self.loading(&tab, request, Target::New, Reuse::Allowed));
        tab.load_on(&self.loader, self.manner(Reuse::Allowed));
        self.opened += 1;
        let place = self.place + self.opened;
        self.others.insert(place - 1, tab);
        if is_shown {
            self.show_tab(place);
        } else {
            self.rest_others();
            self.fit_rows();
            self.fit_page();
        }
    }

    /// Opens a tab for each form that is not saved and that nobody could go back to anymore.
    pub(super) fn keep_forms(&mut self) {
        let tabs = self.others.iter_mut().chain([&mut self.tab]);
        let forms: Vec<Entry> = tabs.flat_map(|tab| tab.forms.drain(..)).collect();
        for entry in forms {
            let mut tab = Tab::new();
            tab.history.push(entry);
            tab.visit(0);
            let name = tab.unsaved_paper().unwrap_or_default();
            self.message = Some(format!("{name} is not saved, so it has its own tab now"));
            self.opened += 1;
            self.others.insert(self.place + self.opened - 1, tab);
            self.fit_rows();
        }
    }

    /// Whether the user is here because of a link on a page in another tab, and has not been anywhere else
    /// since.
    pub(super) fn came_by_link(&self) -> bool {
        let is_opener = |tab: &Tab| Some(tab.id) == self.tab.opener;
        self.tab.opening.is_some() && self.others.iter().any(is_opener)
    }

    /// Goes to another tab because the user wants to be there.
    pub(super) fn switch_tab(&mut self, place: usize) {
        if place >= self.count() {
            self.message = Some(match self.count() {
                1 => {
                    let press = self.keys.press(Command::PickInTab);
                    format!("There are no other tabs. {press} to open a link in one")
                }
                count => format!("There are only {count} tabs"),
            });
        } else if place != self.place {
            self.tab.opener = None;
            self.show_tab(place);
        }
    }

    /// Goes to the next tab, or to the previous one. After the last one comes the first.
    pub(super) fn step_tab(&mut self, back: bool) {
        let count = self.count();
        let step = if back { count - 1 } else { 1 };
        self.switch_tab(match count {
            1 => 1,
            _ => (self.place + step) % count,
        });
    }

    pub(super) fn show_tab(&mut self, place: usize) {
        let index = if place > self.place { place - 1 } else { place };
        let tab = self.others.remove(index);
        let old = std::mem::replace(&mut self.tab, tab);
        let index = if place < self.place {
            self.place - 1
        } else {
            self.place
        };
        self.others.insert(index, old);
        self.place = place;
        self.arrive();
    }

    /// Shows the tab that the user has come to.
    fn arrive(&mut self) {
        self.opened = 0;
        self.tab.presence = Presence::Shown;
        self.rest_others();
        self.fit_rows();
        self.tab.seen = Instant::now();
        if let Some(page) = self.page() {
            page.borrow_mut().release();
        }
        if let Some(note) = self.tab.note.take() {
            self.message = Some(note);
        }
        if let Some(loading) = &mut self.tab.loading {
            if let Some(wanted) = loading.wanted.take() {
                wanted.notify_one();
            }
            // What there is should come at once, or the screen would be empty for a moment.
            let mut cx = Context::from_waker(Waker::noop());
            if let Poll::Ready(result) = loading.page.as_mut().poll(&mut cx) {
                self.loaded(result);
            }
        } else if self.tab.page().is_none() {
            self.load_entry(self.tab.current);
        }
        // The page may have been laid out again since the user was here.
        self.catch_up(self.patience);
        self.visit(self.tab.current);
        if self.page().is_some_and(|page| page.borrow().is_stale()) {
            // Pictures have arrived since.
            self.refresh();
        }
        self.save_memory();
    }

    /// Closes the current tab. The user gets to where they have come from, or else to the next one.
    pub(super) fn close_tab(&mut self) {
        if self.others.is_empty() {
            let press = self.keys.press(Command::Quit);
            self.message = Some(format!("This is the only tab. {press} to quit"));
            return;
        }
        if let Some(name) = self.tab.unsaved_paper() {
            return self.ask_to_lose(name, Loss::Tab(self.tab.id));
        }
        self.drop_tab();
    }

    /// Closes the current tab without asking.
    fn drop_tab(&mut self) {
        self.cut_ties(self.tab.id);
        let opener = self.tab.opener;
        let mut tabs = self.others.iter();
        let index = tabs.position(|tab| Some(tab.id) == opener);
        let index = index.unwrap_or(self.place.min(self.others.len() - 1));
        let next = self.others.remove(index);
        let tab = std::mem::replace(&mut self.tab, next);
        self.put_away(tab, self.place);
        self.place = index;
        self.arrive();
    }

    /// Closes any tab. The user stays where they are if it is another one.
    pub(super) fn close_tab_at(&mut self, place: usize) {
        if place == self.place {
            return self.close_tab();
        }
        let index = if place > self.place { place - 1 } else { place };
        if let Some(name) = self.others[index].unsaved_paper() {
            let id = self.others[index].id;
            return self.ask_to_lose(name, Loss::Tab(id));
        }
        self.drop_other(index);
    }

    fn drop_other(&mut self, index: usize) {
        let place = if index >= self.place {
            index + 1
        } else {
            index
        };
        self.cut_ties(self.others[index].id);
        let tab = self.remove_other(index);
        self.put_away(tab, place);
        self.fit_page();
    }

    /// Closes a tab although something in it is lost then.
    pub(super) fn close_anyway(&mut self, id: TabId) {
        if self.tab.id == id {
            if !self.others.is_empty() {
                self.drop_tab();
            }
        } else if let Some(index) = self.others.iter().position(|tab| tab.id == id) {
            self.drop_other(index);
        }
    }

    /// Keeps a closed tab in case the user wants it back.
    fn put_away(&mut self, mut tab: Tab, place: usize) {
        if tab.history.is_empty() {
            return;
        }
        tab.note_visit(&mut self.visited);
        tab.presence = Presence::Asleep;
        tab.visit(tab.current);
        tab.forget_pages();
        (tab.loading, tab.find, tab.opener) = (None, None, None);
        tab.locked = None;
        self.closed.push((place, tab));
        let extra = self.closed.len().saturating_sub(MOST_CLOSED);
        self.closed.drain(..extra);
    }

    /// Brings back the tab that the user has closed last.
    pub(super) fn reopen_tab(&mut self) {
        let Some((place, tab)) = self.closed.pop() else {
            self.message = Some("There is no closed tab to bring back".into());
            return;
        };
        let place = place.min(self.count());
        if place <= self.place {
            self.others.insert(place, tab);
            self.place += 1;
        } else {
            self.others.insert(place - 1, tab);
        }
        self.show_tab(place);
    }

    /// Closes a tab if nothing has come of what the user wanted to have there.
    pub(super) fn drop_empty_tab(&mut self) {
        if !self.others.is_empty() && self.tab.is_empty() {
            self.close_tab();
        }
    }

    /// Takes in what has loaded in a tab that the user does not see.
    pub(super) fn loaded_unseen(&mut self, index: usize, result: Result<Visit, String>) {
        let Some(loading) = self.others[index].loading.take() else {
            return;
        };
        match result {
            Ok(Visit::Page(page)) => {
                let note = self.about(&page);
                let tab = &mut self.others[index];
                tab.take_in(*page, loading.target);
                tab.note = note;
                self.keep_forms();
                self.save_memory();
            }
            Ok(Visit::File(offer)) => self.offers.push_back(offer),
            Ok(Visit::Locked(locked)) => self.others[index].locked = Some((locked, loading.target)),
            Err(message) => self.unread = Some(message),
        }
        if self.others[index].is_empty() {
            self.cut_ties(self.others[index].id);
            self.remove_other(index);
        }
    }

    /// Takes away a tab that the user does not see.
    fn remove_other(&mut self, index: usize) -> Tab {
        let tab = self.others.remove(index);
        if index < self.place {
            self.place -= 1;
        } else if index < self.place + self.opened {
            self.opened -= 1;
        }
        self.fit_rows();
        tab
    }

    /// Ends the pages with scripts in tabs where the user has not been for a long time.
    fn save_memory(&mut self) {
        let is_live = |tab: &&mut Tab| {
            let is_asleep = tab.presence == Presence::Asleep;
            is_asleep && tab.page().is_some_and(|page| page.borrow().is_live())
        };
        let mut tabs: Vec<_> = self.others.iter_mut().filter(is_live).collect();
        tabs.sort_by_key(|tab| Reverse(tab.seen));
        for tab in tabs.into_iter().skip(KEPT_TABS) {
            tab.forget_pages();
        }
    }

    /// How the bar with the tabs is divided.
    pub(super) fn bar_layout(&self) -> BarLayout {
        let count = self.count();
        let size = (self.cols / count).clamp(LEAST_COLS, MOST_COLS);
        // The arrows at both ends say that there are more.
        let fitting = match self.cols / size {
            all if all >= count => count,
            _ => (self.cols.saturating_sub(2) / size).max(1),
        };
        BarLayout {
            count,
            size: size.min(self.cols),
            first: self.place.saturating_sub(fitting / 2).min(count - fitting),
            fitting,
        }
    }

    /// The names of the tabs, as far as there is room for them.
    pub(super) fn bar(&self) -> String {
        let BarLayout {
            count,
            size,
            first,
            fitting,
        } = self.bar_layout();
        let mut out = String::from("\x1b[0m");
        let edge = |has_more: bool, arrow: &'static str| match has_more {
            _ if fitting == count => "",
            true => arrow,
            false => " ",
        };
        out.push_str(edge(first > 0, "‹"));
        let (before, after) = self.others.split_at(self.place);
        let tabs = before.iter().chain([&self.tab]).chain(after);
        for (place, tab) in tabs.enumerate().skip(first).take(fitting) {
            let (name, is_loading) = tab.name();
            let mark = if is_loading { "… " } else { "" };
            let start = format!(" {} {mark}", place + 1);
            let space = size.saturating_sub(width(&start) + 1);
            let name = fit(&icons::shorten(&one_line(&name), space), space);
            let style = if place == self.place {
                "\x1b[0;7m"
            } else {
                "\x1b[0m"
            };
            let text = fit(&format!("{start}{name} "), size);
            let _ = write!(out, "{style}{text}");
        }
        out.push_str("\x1b[0m");
        out.push_str(edge(first + fitting < count, "›"));
        out.push_str("\x1b[K");
        out
    }
}

#[cfg(test)]
mod tests;
