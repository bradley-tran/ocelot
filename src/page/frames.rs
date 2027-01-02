//! Shows pages that are in other pages.
//!
//! The page in a frame is a page like any other, with a process of its own if it runs scripts. So the
//! rules for what pages may do to each other do not depend on how well these behave. The page around it
//! only leaves room for it, see [`Opening`]. What it shows is drawn in there, so that the user can read
//! and use it like the rest of the page.
//!
//! In a terminal only the page as a whole scrolls. That is why a frame is as tall as everything in it,
//! see `unfold.rs`.

use std::ops::Range;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use blitz_dom::NodeId;
use blitz_traits::net::Request;
use reqwest::header::ACCEPT;
use tokio::time::timeout;
use url::{Position, Url};

use super::{
    Html, Loaded, Loader, Manner, Markup, PAGE_TIMEOUT, PICTURE_TIMEOUT, Page, Source, Started,
    Trail, Visit, is_picture, is_readable, picture_page, picture_style, read_answer,
};
use crate::address::readable;
use crate::avif;
use crate::cell_font::char_width;
use crate::charset;
use crate::colors;
use crate::downloads::Offer;
use crate::film::Reel;
use crate::forms::{self, Control};
use crate::grid::{Grid, InTheDark, Piece, Style};
use crate::live;
use crate::net::{Jar, Response, decode_data, essence};
use crate::paint::{Action, Area, Content, Field, Ground, Opening, Painting};
use crate::policy::{Asker, BLOCKED, Ties, is_same_site};
use crate::prints::Tile;
use crate::screen::shorten_middle;
use crate::unfold::FrameRows;
use crate::wire::{
    self, Framing, FromPage, Glimpse, Open, Post, Posted, Reuse, ToPage, View, Window,
};

/// Where a frame is, or nothing if it has not left its first page or does not show that yet.
pub type FramePlace = (FrameId, Option<Url>);

/// Identifies a frame of a page, or of one of its frames. Zero is the page itself.
pub type FrameId = u32;

/// How many frames can be there at the same time, with those in other frames. Pages with more than this
/// have them for ads. The user can open the others by themselves.
const MOST_FRAMES: usize = 16;
/// How many frames can be sent somewhere before there is room for them.
const MOST_EARLY: usize = 100;
/// How many messages wait for pages that are not there yet, and how many bytes they can have.
const MOST_MAIL: (usize, usize) = (1000, 10 << 20);
/// Frames are loaded when they are this many screens away.
const REACH: usize = 2;
/// How many frames can be in each other.
const MOST_AROUND: usize = 4;

/// The color of links that have none of their own.
const LINK_COLOR: [f32; 4] = [0.0, 0.0, 0.93, 1.0];
const LINK_COLOR_IN_THE_DARK: [f32; 4] = [0.62, 0.62, 1.0, 1.0];

/// An element of a page, or of a page in one of its frames.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Element {
    pub frame: FrameId,
    pub node: NodeId,
}

/// Where to show a page that another one leads to.
#[derive(Clone, PartialEq, Debug)]
pub enum Goal {
    Frame(FrameId),
    /// A new window, or the one that has got this name before.
    New {
        /// Empty if it has none.
        name: String,
        /// Whether the page and the one in the window know each other.
        is_tied: bool,
    },
    /// The page that has opened this window.
    Opener,
}

/// What has happened to a page or in one of its frames.
pub enum News {
    /// The scripts of the page want something.
    Message(FromPage),
    /// The frame shows something else.
    Arrived,
    /// The user has gone to something in the frame that is not a page.
    File(Box<Offer>),
    /// Why the user does not get what they have gone to in the frame.
    Failed(String),
    /// The page goes to another one by itself.
    Next(Box<Request>),
    Crashed,
}

/// What a page may do in a frame. Pages can take these rights away from others.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rights {
    pub has_scripts: bool,
    /// Whether it belongs to its site.
    pub has_site: bool,
    /// Whether the page around it can be sent somewhere else if the user has just used the frame.
    pub can_leave: bool,
    pub can_open: bool,
    pub can_ask: bool,
}

impl Rights {
    pub const ALL: Self = Self {
        has_scripts: true,
        has_site: true,
        can_leave: true,
        can_open: true,
        can_ask: true,
    };

    /// What is left of these if a page puts another one in a sandbox.
    fn within(self, sandbox: Option<&str>) -> Self {
        let Some(sandbox) = sandbox else { return self };
        let has = |name: &str| {
            let mut words = sandbox.split_ascii_whitespace();
            words.any(|word| word.eq_ignore_ascii_case(name))
        };
        Self {
            has_scripts: self.has_scripts && has("allow-scripts"),
            has_site: self.has_site && has("allow-same-origin"),
            can_leave: self.can_leave
                && (has("allow-top-navigation") || has("allow-top-navigation-by-user-activation")),
            can_open: self.can_open && has("allow-popups"),
            can_ask: self.can_ask && has("allow-modals"),
        }
    }
}

/// What there is around a page in a frame.
#[derive(Clone)]
pub struct Around {
    /// The pages around it, starting with the outermost one.
    pub pages: Vec<Url>,
    pub rights: Rights,
    pub name: String,
}

/// What a page needs to load others in its frames.
#[derive(Clone)]
pub struct World {
    loader: Loader,
    /// The page as servers know it.
    asker: Asker,
    manner: Manner,
    runs_scripts: bool,
    pages: Vec<Url>,
    rights: Rights,
    /// How many frames there are in the whole window.
    count: Arc<AtomicUsize>,
}

impl World {
    pub fn new(loader: Loader, asker: Asker, manner: Manner, around: Option<&Around>) -> Self {
        Self {
            loader,
            asker,
            manner,
            runs_scripts: false,
            pages: around.map_or_else(Vec::new, |around| around.pages.clone()),
            rights: around.map_or(Rights::ALL, |around| around.rights),
            count: Arc::default(),
        }
    }
}

/// The place of a frame among the [`MOST_FRAMES`].
struct Seat(Arc<AtomicUsize>);

impl Seat {
    fn take(count: &Arc<AtomicUsize>) -> Option<Self> {
        let is_free = |taken| (taken < MOST_FRAMES).then_some(taken + 1);
        let taken = count.try_update(Ordering::Relaxed, Ordering::Relaxed, is_free);
        taken.is_ok().then(|| Self(count.clone()))
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

type Work = Pin<Box<dyn Future<Output = Result<Visit, String>>>>;

/// What to load in a frame.
#[derive(Clone)]
struct Order {
    content: Wanted,
    /// The page that wants it.
    asker: Asker,
    /// The page around the frame, with what it shares with others.
    parent: Asker,
    loader: Loader,
    own: Own,
    around: Around,
    runs_scripts: bool,
    /// Whether the user has gone there, so that they want to know what becomes of it.
    is_wanted: bool,
}

#[derive(Clone)]
enum Wanted {
    Page(Box<Request>),
    Markup(Markup),
}

/// What a frame has for itself if it belongs to another site than the page around it. Nothing of it
/// lasts, or its site would know where else the user goes.
#[derive(Clone)]
struct Own {
    jar: Arc<Jar>,
    loader: Loader,
}

/// Which rows of a page the user sees or may see soon. Frames that are nowhere near are not loaded yet.
#[derive(Clone, PartialEq, Debug, Default)]
enum Near {
    #[default]
    Unknown,
    Rows(Range<i64>),
    All,
}

impl Near {
    fn has(&self, opening: &Opening) -> bool {
        let (start, rows) = (opening.corner.1, opening.size.1 as i64);
        match self {
            _ if opening.is_unseen => true,
            Self::Unknown => false,
            Self::Rows(near) => start < near.end && start + rows > near.start,
            Self::All => true,
        }
    }

    /// The same for the page in a frame.
    fn within(&self, opening: &Opening) -> Self {
        let start = opening.corner.1;
        match self {
            Self::Rows(near) => Self::Rows(near.start - start..near.end - start),
            other => other.clone(),
        }
    }
}

/// A message for the page in a frame.
struct Mail {
    /// The element that shows the frame.
    node: NodeId,
    /// The only site that may get it, or empty if it does not matter which one does.
    site: String,
    posted: Posted,
}

struct Frame {
    id: FrameId,
    opening: Opening,
    later: Later,
    /// Whether a link or a script has sent it somewhere else than the page around it wants.
    has_left: bool,
    own: Own,
    page: Option<Box<Page>>,
    loading: Option<Work>,
    /// What is on its way, so that it can be asked for again.
    order: Option<Order>,
    /// What has arrived, but is not shown yet.
    arrived: Option<(Order, Result<Visit, String>)>,
    /// What to show if there is no page, or if there is nothing on it.
    notice: Option<Painting>,
    /// Whether the page around it has no room for it at the moment.
    is_hidden: bool,
    seat: Option<Seat>,
}

/// Whether a frame is loaded only when the user gets near it.
#[derive(Clone, Copy, PartialEq)]
enum Later {
    No,
    Yes,
    /// The scripts of the page around it know that.
    Told,
}

/// The frames of a page.
#[derive(Default)]
pub struct Frames {
    near: Near,
    /// Nothing if the page cannot have any.
    world: Option<World>,
    list: Vec<Frame>,
    /// Where scripts have sent frames before there was room for them.
    early: Vec<(NodeId, Request)>,
    /// What scripts have said to pages that are not there yet.
    mail: Vec<Mail>,
    /// What the scripts of the page know about how tall its frames are.
    told: FrameRows,
    /// Whose turn it is to say something, so that nobody has to wait for one who never stops.
    turn: usize,
}

impl Later {
    fn of(opening: &Opening) -> Self {
        match opening.content {
            Content::Nothing => Self::No,
            _ => Self::Yes,
        }
    }
}

impl Frames {
    /// Whether the page gets dark colors if it has none. Nobody knows this before it is in its place.
    pub(super) fn darkens(&self) -> bool {
        self.world
            .as_ref()
            .is_some_and(|world| world.manner.darkens)
    }

    fn at(&self, node: NodeId) -> Option<&Frame> {
        self.list.iter().find(|frame| frame.opening.node == node)
    }

    /// Keeps a message until the page has loaded.
    fn keep(&mut self, mail: Mail) {
        let size = |mail: &Mail| mail.posted.text.len() + mail.posted.bytes.len();
        let sizes = self.mail.iter().map(size).sum::<usize>() + size(&mail);
        if self.mail.len() < MOST_MAIL.0 && sizes <= MOST_MAIL.1 {
            self.mail.push(mail);
        }
    }

    /// Whether messages for the page in a frame have to wait.
    fn is_early(&self, node: NodeId) -> bool {
        let is_awaited = self.at(node).is_none_or(Frame::is_awaited);
        is_awaited || self.mail.iter().any(|mail| mail.node == node)
    }

    /// How tall the frames are whose content is known.
    pub fn rows(&self) -> FrameRows {
        let shown = self.list.iter();
        let shown = shown.filter(|frame| !frame.is_hidden && !frame.opening.is_unseen);
        let rows =
            shown.filter_map(|frame| Some((frame.opening.node, frame.shown()?.grid.height())));
        rows.collect()
    }

    /// Whether something has arrived for one of them that it does not show yet.
    pub fn are_stale(&self) -> bool {
        self.pages().any(|(_, page)| page.is_stale())
    }

    pub fn are_waiting(&self) -> bool {
        self.pages().any(|(_, page)| page.is_waiting())
    }

    /// Whether there are frames that are loaded only when the user gets near them.
    fn has_later(&self) -> bool {
        let mut list = self.list.iter();
        list.any(|frame| frame.later != Later::No && !frame.is_hidden)
    }

    fn pages(&self) -> impl Iterator<Item = (&Frame, &Page)> {
        let list = self.list.iter();
        list.filter_map(|frame| Some((frame, &**frame.page.as_ref()?)))
    }
}

impl Frame {
    /// Whether nothing was ever loaded in there.
    fn is_untouched(&self) -> bool {
        let is_coming = self.order.is_some() || self.arrived.is_some();
        self.page.is_none() && self.notice.is_none() && !is_coming
    }

    /// Whether the first page in there is still to come.
    fn is_awaited(&self) -> bool {
        let is_coming = self.later != Later::No || self.order.is_some() || self.arrived.is_some();
        self.page.is_none() && is_coming
    }

    /// Whether this is the frame with a number, or has it in there.
    fn has(&self, id: FrameId) -> bool {
        let page = self.page.as_ref();
        self.id == id || page.is_some_and(|page| page.frames.list.iter().any(|it| it.has(id)))
    }

    /// The address that the user has gone to in there, if it has not arrived yet.
    fn on_its_way(&self) -> Option<&Url> {
        match &self.order.as_ref().filter(|order| order.is_wanted)?.content {
            Wanted::Page(request) => Some(&request.url),
            Wanted::Markup(_) => None,
        }
    }

    /// Stays with what is in there instead of going where the user wanted to.
    fn stay(&mut self) {
        if self.order.take_if(|order| order.is_wanted).is_some() {
            self.loading = None;
        }
    }

    /// Empties it. It gets what the page around it wants when the user is near.
    fn start_over(&mut self) {
        (self.page, self.loading, self.order) = (None, None, None);
        (self.arrived, self.notice, self.seat) = (None, None, None);
        (self.later, self.has_left) = (Later::of(&self.opening), false);
    }

    /// What the user sees in there, unless that is not known yet.
    fn shown(&self) -> Option<&Painting> {
        let notice = self.notice.as_ref();
        let Some(page) = &self.page else {
            return notice.filter(|_| self.order.is_none());
        };
        if !page.has_view {
            return None;
        }
        let has_nothing = page.is_finished()
            && !page.is_waiting()
            && !page.frames.has_later()
            && page.painting.is_blank();
        Some(notice.filter(|_| has_nothing).unwrap_or(&page.painting))
    }

    fn start(&mut self, order: Order, world: &World) {
        let (cols, rows) = self.opening.size;
        let manner = Manner {
            cols,
            rows,
            ..world.manner
        };
        let ground = Ground {
            cols,
            color: self.opening.background,
            is_dark: self.opening.is_dark,
            has_backdrops: manner.has_backdrops,
            has_prints: manner.density.is_some(),
            has_panes: false,
            playing: None,
        };
        self.arrived = None;
        self.loading = Some(Box::pin(order.clone().load(manner, ground)));
        self.order = Some(order);
    }

    /// Goes on with what is on its way.
    fn poll_loading(&mut self, cx: &mut Context) {
        if let Some(loading) = &mut self.loading
            && let Poll::Ready(result) = loading.as_mut().poll(cx)
        {
            self.loading = None;
            self.arrived = self.order.take().map(|order| (order, result));
        }
        if let Some(page) = &mut self.page {
            page.poll_loading(cx);
        }
    }

    /// Shows what has arrived.
    fn take_arrived(&mut self, count: &Arc<AtomicUsize>, near: &Near) -> Option<News> {
        let (order, result) = self.arrived.take()?;
        let Order {
            content, is_wanted, ..
        } = order;
        let address = match &content {
            Wanted::Page(request) => Some(&request.url),
            Wanted::Markup(_) => None,
        };
        let notice = address.map(|address| notice(&self.opening, address));
        match result {
            Ok(Visit::Page(mut page)) => {
                self.notice = notice;
                if let Some(world) = &mut page.frames.world {
                    world.count = count.clone();
                }
                page.frames.near = near.within(&self.opening);
                let (cols, rows) = self.opening.size;
                if !page.fits(cols, rows) {
                    let _ = page.refit(cols, rows, 0);
                }
                page.place_frames();
                page.set_shown(!self.is_hidden);
                self.page = Some(page);
                Some(News::Arrived)
            }
            Ok(Visit::File(offer)) if is_wanted => Some(News::File(offer)),
            Ok(Visit::Locked(locked)) if is_wanted => {
                Some(News::File(Box::new(locked.into_offer())))
            }
            Err(problem) if is_wanted => {
                let address = address.map(readable).unwrap_or_default();
                Some(News::Failed(format!("Could not load {address}: {problem}")))
            }
            Err(problem) if problem == BLOCKED => {
                // There is no use in telling the user where ads would be.
                self.notice = Some(Painting::empty(self.opening.size.0));
                Some(News::Arrived)
            }
            _ => {
                self.notice = notice;
                Some(News::Arrived)
            }
        }
    }
}

impl Order {
    /// What the page at an address in the frame uses, and how servers know it.
    fn settle(&self, page: Url, is_local: bool, reuse: Reuse) -> (Loader, Asker) {
        let has_site = self.around.rights.has_site;
        let is_close = has_site && !self.parent.is_nobody && is_same_site(&self.parent.page, &page);
        let (loader, jar) = if is_close {
            (self.loader.clone(), self.parent.jar.clone())
        } else {
            (self.own.loader.clone(), Some(self.own.jar.clone()))
        };
        let asker = Asker {
            page,
            is_local,
            reuse,
            top: self.parent.top.clone(),
            jar,
            is_nobody: !has_site,
        };
        (loader, asker)
    }

    async fn load(mut self, manner: Manner, ground: Ground) -> Result<Visit, String> {
        // Pages that may not run scripts may not do this either.
        let mut trail = Trail::new(self.around.rights.has_scripts);
        while !trail.has_ended() {
            let (loader, loaded) = match self.content.clone() {
                Wanted::Page(request) => self.ask(*request, manner.reuse).await?,
                Wanted::Markup(markup) => {
                    let Asker { page, is_local, .. } = &self.asker;
                    let (loader, asker) = self.settle(page.clone(), *is_local, manner.reuse);
                    let html = Html {
                        hiding: loader.hiding(&asker).await,
                        markup,
                        problem: None,
                        login: None,
                        asker,
                        picture: None,
                        refresh: None,
                        ties: Ties::Any,
                    };
                    (loader, Loaded::Html(Box::new(html)))
                }
            };
            let html = match loaded {
                Loaded::Html(html) => *html,
                Loaded::File(offer) => return Ok(Visit::File(offer)),
                Loaded::Paper(file) => return Ok(Visit::File(Box::new(file.into_offer()))),
            };
            let asker = html.asker.clone();
            let framing = Framing {
                name: self.around.name.clone(),
                around: self.around.sites(),
                places: self.around.places(&asker),
                is_nobody: asker.is_nobody,
            };
            let referrer = forms::referer(&self.asker.page, &asker.page);
            let framing = Some((framing, referrer.unwrap_or_default()));
            let runs_scripts = self.runs_scripts;
            let started = loader.start(html, manner, ground, runs_scripts, framing, &mut trail);
            let mut page = match started.await? {
                Started::Page(page) => page,
                Started::Forward(next) => {
                    (self.content, self.asker) = (Wanted::Page(next), asker);
                    continue;
                }
            };
            let world = World::new(loader, asker, manner, Some(&self.around));
            page.frames.world = Some(World {
                runs_scripts: page.is_live(),
                ..world
            });
            page.darken();
            return Ok(Visit::Page(page));
        }
        Err("The pages keep sending each other on".into())
    }

    /// Asks for a page, and finds out whether it can be in the frame.
    async fn ask(&self, request: Request, reuse: Reuse) -> Result<(Loader, Loaded), String> {
        let url = request.url.clone();
        let (loader, goal) = self.settle(url.clone(), false, reuse);
        let mut asker = self.asker.clone();
        asker.jar = goal.jar;
        let answer = timeout(
            PAGE_TIMEOUT,
            loader.ask_for_frame(&asker, &self.around, request),
        );
        let answer = answer.await;
        let (response, bytes) =
            answer.unwrap_or_else(|_| Err("the server took too long".into()))?;
        let Some(bytes) = bytes else {
            let offer = Offer::new(response, None);
            return Ok((loader, Loaded::File(Box::new(offer))));
        };
        let png = avif::to_png(&bytes, loader.gate.shows_log).await;
        let is_drawable = picture_style(png.as_ref().unwrap_or(&bytes)).is_some();
        let mut html = if is_drawable && !is_readable(&response, &bytes) {
            picture_page(response, bytes, png, reuse)
        } else {
            read_answer(&url, response, &bytes, reuse)?
        };
        // It can have been sent to another site.
        let (loader, asker) = self.settle(html.asker.page, html.asker.is_local, reuse);
        html.hiding = loader.hiding(&asker).await;
        html.asker = asker;
        Ok((loader, Loaded::Html(Box::new(html))))
    }
}

impl Around {
    /// The sites of the pages around a frame, starting with the closest one.
    fn sites(&self) -> Vec<String> {
        let pages = self.pages.iter().rev();
        pages
            .map(|page| page.origin().ascii_serialization())
            .collect()
    }

    /// The addresses of those that a page may know.
    fn places(&self, asker: &Asker) -> Vec<Option<String>> {
        let is_known = |page: &&Url| !asker.is_nobody && page.origin() == asker.page.origin();
        let pages = self.pages.iter().rev();
        let places = pages.map(|page| Some(page).filter(is_known).map(Url::to_string));
        places.collect()
    }
}

impl Loader {
    /// One that remembers nothing.
    fn stranger(&self) -> Self {
        Self {
            gate: self.gate.clone(),
            scripts: Arc::new(self.scripts.stranger()),
            session: Arc::default(),
            light_sites: self.light_sites.clone(),
            shown_files: self.shown_files.clone(),
            passwords: self.passwords.clone(),
        }
    }

    async fn hiding(&self, asker: &Asker) -> String {
        self.gate.blocker.hiding(&asker.top, &asker.page).await
    }

    /// Asks for something that a page wants to have in a frame. Only reads all of it if it can be shown.
    async fn ask_for_frame(
        &self,
        asker: &Asker,
        around: &Around,
        mut request: Request,
    ) -> Result<(Response, Option<Vec<u8>>), String> {
        request.headers.insert(ACCEPT, super::ACCEPT_PAGE);
        let mut response = if request.url.scheme() == "file" && asker.page.scheme() == "file" {
            self.gate.client.open(request, false).await?
        } else {
            self.gate.open_frame(asker, &around.pages, request).await?
        };
        let start = response.body.start().await?.to_vec();
        let is_shown = response.problem.is_some()
            || is_readable(&response, &start)
            || is_picture(&response, &start);
        if !is_shown {
            return Ok((response, None));
        }
        let bytes = timeout(PICTURE_TIMEOUT, std::mem::take(&mut response.body).all());
        let bytes = bytes.await;
        let bytes = bytes.unwrap_or_else(|_| Err("the server took too long".into()))?;
        Ok((response, Some(bytes)))
    }
}

impl Painting {
    /// Whether there is nothing to see except colors.
    fn is_blank(&self) -> bool {
        self.grid.is_blank(0..self.grid.cols, 0..self.grid.height())
    }
}

/// Says what belongs in a frame that shows nothing, as a link that opens it by itself.
fn notice(opening: &Opening, address: &Url) -> Painting {
    let (cols, _) = opening.size;
    let place = readable(address);
    let place = place.split_once("://").map_or(&*place, |(_, rest)| rest);
    let text = if opening.title.is_empty() {
        place.to_owned()
    } else {
        format!("{} ({place})", opening.title)
    };
    let background = opening.background;
    let mut grid = Grid::new(cols, 1, background);
    let link = match opening.is_dark {
        true => LINK_COLOR_IN_THE_DARK,
        false => LINK_COLOR,
    };
    let style = Style {
        fg: colors::readable(link, background),
        bg: background,
        bold: false,
        italic: false,
        underline: true,
        strike: false,
    };
    let piece = Piece {
        id: 1,
        ..Piece::default()
    };
    let mut col = 0;
    for c in shorten_middle(&text, cols).chars() {
        grid.put(col, 0, c, style, Some(0), piece);
        col += char_width(c) as i64;
    }
    let mut painting = Painting::plain(grid);
    painting.actions = vec![Action::Open {
        address: address.to_string(),
        window: "_top".into(),
    }];
    painting
}

/// A number that no frame has had before.
pub(super) fn next_id() -> FrameId {
    static LAST: AtomicUsize = AtomicUsize::new(0);
    // Nobody opens four billion frames.
    LAST.fetch_add(1, Ordering::Relaxed) as FrameId + 1
}

/// Where a page in a frame wants the user to be.
pub struct Unmet {
    frame: FrameId,
    /// The row of the frame.
    row: usize,
    /// The area that the frame is in, and how far it has scrolled.
    area: NodeId,
    scroll: usize,
    since: Instant,
}

impl Page {
    /// Lets the page have frames.
    pub(super) fn settle_in(&mut self, mut world: World) {
        world.runs_scripts = self.is_live();
        self.frames.world = Some(world);
        self.darken();
        self.place_frames();
    }

    /// The page as servers know it now.
    fn asker(&self) -> Option<Asker> {
        let world = self.frames.world.as_ref()?;
        Some(match &self.source {
            Source::Live(live) => live.asker(),
            Source::Still(_) => world.asker.clone(),
        })
    }

    /// Looks at which frames the page has now, and loads those that are new.
    pub(super) fn place_frames(&mut self) {
        let Some(world) = self.frames.world.clone() else {
            return;
        };
        let openings = self.painting.openings.clone();
        for frame in &mut self.frames.list {
            let is_hidden = !openings.iter().any(|it| it.node == frame.opening.node);
            if frame.is_hidden != is_hidden {
                frame.is_hidden = is_hidden;
                if is_hidden && frame.opening.is_unseen {
                    // It was only there for its message.
                    frame.start_over();
                } else if let Some(page) = &mut frame.page {
                    page.set_shown(!is_hidden);
                }
            }
        }
        for opening in openings {
            self.place_frame(opening, &world);
        }
        self.wake_frames();
        self.draw_frames();
    }

    fn place_frame(&mut self, opening: Opening, world: &World) {
        let node = opening.node;
        let index = self
            .frames
            .list
            .iter()
            .position(|it| it.opening.node == node);
        let Some(index) = index else {
            self.frames.list.push(Frame {
                id: next_id(),
                later: Later::of(&opening),
                has_left: false,
                opening,
                own: Own {
                    jar: Arc::default(),
                    loader: world.loader.stranger(),
                },
                page: None,
                loading: None,
                order: None,
                arrived: None,
                notice: None,
                is_hidden: false,
                seat: None,
            });
            let index = self.frames.list.len() - 1;
            let mut early = self.frames.early.iter();
            if let Some(early) = early.position(|(other, _)| *other == node)
                && let Some(asker) = self.asker()
            {
                let (_, request) = self.frames.early.remove(early);
                let order = self.order(index, world, asker, Wanted::Page(Box::new(request)));
                self.frames.list[index].has_left = true;
                self.load_frame(index, order, world, true);
            }
            return;
        };
        let frame = &mut self.frames.list[index];
        let before = std::mem::replace(&mut frame.opening, opening);
        if before.content != frame.opening.content {
            self.frames.mail.retain(|mail| mail.node != node);
            if !frame.is_untouched() {
                return self.fill_frame(index, world);
            }
            frame.later = Later::of(&frame.opening);
            return;
        }
        if before.size != frame.opening.size
            && let Some(page) = &mut frame.page
        {
            let (cols, rows) = frame.opening.size;
            // If this fails, the frame shows what it has shown before.
            let _ = page.refit(cols, rows, 0);
        }
    }

    /// Loads the frames that the user has got near to. Tells whether there were any.
    fn wake_frames(&mut self) -> bool {
        let mut has_woken = false;
        for index in 0..self.frames.list.len() {
            let frame = &mut self.frames.list[index];
            if frame.later == Later::No || frame.is_hidden {
                continue;
            }
            if self.frames.near.has(&frame.opening) {
                frame.later = Later::No;
                if let Some(world) = self.frames.world.clone() {
                    self.fill_frame(index, &world);
                }
                has_woken = true;
                let frame = &self.frames.list[index];
                if frame.order.is_none() {
                    // There is nothing to wait for.
                    self.tell_loaded(frame.id);
                }
            } else if frame.later == Later::Yes && self.frames.near != Near::Unknown {
                frame.later = Later::Told;
                let node = frame.opening.node;
                if let Source::Live(live) = &mut self.source {
                    live.tell(ToPage::FrameWaits(node));
                    self.is_settled = false;
                }
            }
        }
        has_woken
    }

    /// Learns which part of the page the user may see soon. Tells whether this has changed anything.
    fn see(&mut self, near: Near) -> bool {
        let mut has_changed = false;
        for frame in &mut self.frames.list {
            if let Some(page) = &mut frame.page {
                has_changed |= page.see(near.within(&frame.opening));
            }
        }
        self.frames.near = near;
        has_changed |= self.wake_frames();
        if has_changed {
            self.draw_frames();
        }
        has_changed
    }

    /// Learns which rows are on screen.
    pub fn look(&mut self, top: usize, rows: usize) {
        self.scroll(top);
        if self.frames.near != Near::All {
            let (top, reach) = (top as i64, (rows * REACH) as i64);
            self.see(Near::Rows(top - reach..top + rows as i64 + reach));
        }
    }

    /// Loads all frames, no matter where they are.
    pub fn load_all_frames(&mut self) {
        if self.frames.near != Near::All {
            self.see(Near::All);
        }
    }

    /// Loads what the page wants to have in a frame.
    fn fill_frame(&mut self, index: usize, world: &World) {
        let frame = &mut self.frames.list[index];
        (frame.page, frame.loading, frame.order) = (None, None, None);
        (frame.arrived, frame.notice) = (None, None);
        frame.has_left = false;
        let (content, is_nobody) = match &self.frames.list[index].opening.content {
            Content::Nothing => return,
            Content::Markup(markup) => (self.inner_markup(markup), false),
            Content::Address(address) => match self.resolve_image(address) {
                Ok(url) if url.scheme() == "data" => match read_data(&url) {
                    Some(markup) => (Wanted::Markup(markup), true),
                    None => return,
                },
                Ok(url) => {
                    let request = forms::follow(&self.url, url);
                    (Wanted::Page(Box::new(request)), false)
                }
                Err(_) => return,
            },
        };
        let Some(asker) = self.asker() else { return };
        let mut order = self.order(index, world, asker, content);
        order.around.rights.has_site &= !is_nobody;

        let pages = &order.around.pages;
        let whole = |url: &Url| url[..Position::AfterQuery].to_owned();
        let is_in_itself = match &order.content {
            Wanted::Page(request) => pages.iter().any(|page| whole(page) == whole(&request.url)),
            Wanted::Markup(_) => false,
        };
        self.load_frame(index, order, world, !is_in_itself);
    }

    /// Loads something in a frame if there are not too many of them. Otherwise the user gets a link.
    fn load_frame(&mut self, index: usize, order: Order, world: &World, may_load: bool) {
        let can_load = may_load && order.around.pages.len() <= MOST_AROUND;
        if can_load && self.frames.list[index].seat.is_none() {
            let mut seat = Seat::take(&world.count);
            if seat.is_none() {
                // The page has maybe taken some out that nobody can see anymore.
                for frame in self.frames.list.iter_mut().filter(|frame| frame.is_hidden) {
                    frame.start_over();
                }
                seat = Seat::take(&world.count);
            }
            self.frames.list[index].seat = seat;
        }
        let frame = &mut self.frames.list[index];
        frame.later = Later::No;
        if can_load && frame.seat.is_some() {
            frame.start(order, world);
        } else if let Wanted::Page(request) = &order.content {
            frame.notice = Some(notice(&frame.opening, &request.url));
            frame.page = None;
        }
    }

    fn order(&self, index: usize, world: &World, asker: Asker, content: Wanted) -> Order {
        let frame = &self.frames.list[index];
        let rights = world.rights.within(frame.opening.sandbox.as_deref());
        let parent = self.asker().unwrap_or_else(|| world.asker.clone());
        let mut pages = world.pages.clone();
        pages.push(parent.page.clone());
        Order {
            content,
            asker,
            parent,
            loader: world.loader.clone(),
            own: frame.own.clone(),
            around: Around {
                pages,
                rights,
                name: frame.opening.name.clone(),
            },
            runs_scripts: world.runs_scripts && rights.has_scripts,
            is_wanted: false,
        }
    }

    /// A page that is a part of this one. Its addresses are relative to the same place.
    fn inner_markup(&self, markup: &str) -> Wanted {
        let mut text = markup.to_owned();
        if let Some(base) = &self.painting.base {
            // Without a doctype at the start, the page would follow the rules of very old ones.
            let start = text.len() - text.trim_start().len();
            let has_type = text[start..]
                .get(..9)
                .is_some_and(|start| start.eq_ignore_ascii_case("<!doctype"));
            let place = text.find('>').filter(|_| has_type).map_or(0, |end| end + 1);
            let base = base.replace('&', "&amp;").replace('"', "&quot;");
            text.insert_str(place, &format!("<base href=\"{base}\">"));
        }
        Wanted::Markup(Markup {
            text,
            charset: self.charset,
            is_xml: false,
            is_part: true,
        })
    }

    /// Makes room for what is in the frames, and draws it.
    pub(super) fn draw_frames(&mut self) {
        if self.frames.list.is_empty() {
            return;
        }
        let rows = self.frames.rows();
        if let Source::Live(live) = &mut self.source
            && rows != self.frames.told
        {
            let list = rows.iter().map(|(node, rows)| wire::FrameRows {
                node: *node,
                rows: *rows,
            });
            live.tell(ToPage::Frames(list.collect()));
            self.frames.told = rows;
            self.is_settled = false;
        }
        if self.is_darkened == Some(true) {
            let notices = self
                .frames
                .list
                .iter_mut()
                .filter_map(|it| it.notice.as_mut());
            for notice in notices.filter(|notice| notice.grid.lightness() > 0.5) {
                notice.grid.darken(|_| InTheDark::Fits);
            }
        }
        let openings = self.painting.openings.iter().enumerate();
        let seen = openings.filter(|(_, opening)| !opening.is_unseen);
        let nodes: Vec<_> = seen.map(|(index, opening)| (index, opening.node)).collect();
        let shown = nodes.into_iter().filter_map(|(index, node)| {
            let frame = self.frames.at(node)?;
            Some((index, frame.id, frame.shown()?))
        });
        self.painting.fill(shown);
        self.drawings += 1;
    }

    /// The page in a frame.
    pub fn part(&self, frame: FrameId) -> Option<&Self> {
        if frame == 0 {
            return Some(self);
        }
        let mut pages = self.frames.pages();
        pages.find_map(|(it, page)| page.part(if it.id == frame { 0 } else { frame }))
    }

    /// Puts back what the page in a frame has said, for someone who can do something with it.
    pub fn keep(&mut self, frame: FrameId, message: FromPage) {
        if let Some(live) = self.part_mut(frame).and_then(Self::as_live) {
            live.keep([message]);
        }
    }

    /// Tells the scripts of the page in a frame something.
    pub fn tell(&mut self, frame: FrameId, message: ToPage) {
        if let Some(live) = self.part_mut(frame).and_then(Self::as_live) {
            live.tell(message);
        }
    }

    /// Has the page in a frame work out a part of a picture. The answer comes as [`FromPage::Developed`].
    pub fn develop(&mut self, frame: FrameId, tile: Tile) {
        match self.part_mut(frame).map(|page| &mut page.source) {
            Some(Source::Still(still)) => still.develop(tile),
            Some(Source::Live(live)) => live.tell(ToPage::Develop(tile)),
            None => {}
        }
    }

    /// The same for all frames of a picture that moves. The answer comes as [`FromPage::Filmed`].
    pub fn film(&mut self, frame: FrameId, reel: Reel) {
        match self.part_mut(frame).map(|page| &mut page.source) {
            Some(Source::Still(still)) => still.film(reel),
            Some(Source::Live(live)) => live.tell(ToPage::Film(reel)),
            None => {}
        }
    }

    /// Whether the user has just used the page in a frame, and how much of what they have done its
    /// scripts have been told of. Nothing if it has none.
    pub fn live_state(&mut self, frame: FrameId) -> Option<(bool, u32)> {
        let live = self.part_mut(frame)?.as_live()?;
        Some((live.is_touched(), live.told))
    }

    /// The same to change something that nobody can see.
    fn part_mut(&mut self, frame: FrameId) -> Option<&mut Self> {
        if frame == 0 {
            return Some(self);
        }
        let mut list = self.frames.list.iter_mut();
        let found = list.find(|it| it.has(frame))?;
        let inner = if found.id == frame { 0 } else { frame };
        found.page.as_mut()?.part_mut(inner)
    }

    /// Does something with the page in a frame, and draws what is around it again.
    pub fn within<T>(&mut self, frame: FrameId, work: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if frame == 0 {
            return Some(work(self));
        }
        let mut list = self.frames.list.iter_mut();
        let found = list.find(|it| it.has(frame))?;
        let inner = if found.id == frame { 0 } else { frame };
        let result = found.page.as_mut()?.within(inner, work);
        self.draw_frames();
        result
    }

    /// The frame that a frame is in.
    fn parent_of(&self, frame: FrameId) -> Option<FrameId> {
        if self.frames.list.iter().any(|it| it.id == frame) {
            return Some(0);
        }
        self.frames.pages().find_map(|(it, page)| {
            let parent = page.parent_of(frame)?;
            Some(if parent == 0 { it.id } else { parent })
        })
    }

    /// The row where a frame starts, which can be above the page.
    pub fn row_of(&self, frame: FrameId) -> Option<i64> {
        self.row_in(&self.painting.openings, frame)
    }

    /// The same in the drawing, even if it is out of sight in its area.
    pub fn drawn_row_of(&self, frame: FrameId) -> Option<i64> {
        self.row_in(self.painting.whole_openings(), frame)
    }

    /// The frame that a cell of the page belongs to, and the row and column of the cell in there.
    pub fn cell_in(&self, row: usize, col: usize) -> (FrameId, usize, usize) {
        let inner = self.frames.list.iter().find_map(|it| {
            let mut openings = self.painting.openings.iter();
            let opening = openings.find(|other| other.node == it.opening.node)?;
            let Area { cols, rows } = &opening.area;
            let page = it
                .page
                .as_ref()
                .filter(|_| rows.contains(&row) && cols.contains(&col))?;
            let place = |cell: usize, start: i64| usize::try_from(cell as i64 - start).ok();
            let row = place(row, opening.corner.1)?;
            let (frame, row, col) = page.cell_in(row, place(col, opening.corner.0)?);
            Some((if frame == 0 { it.id } else { frame }, row, col))
        });
        inner.unwrap_or((0, row, col))
    }

    fn row_in(&self, openings: &[Opening], frame: FrameId) -> Option<i64> {
        if frame == 0 {
            return Some(0);
        }
        self.frames.list.iter().find_map(|it| {
            let opening = openings
                .iter()
                .find(|other| other.node == it.opening.node)?;
            let inner = match it.id == frame {
                true => 0,
                // Pages in frames have no areas.
                false => it.page.as_ref()?.row_of(frame)?,
            };
            Some(opening.corner.1 + inner)
        })
    }

    /// Goes on with loading frames, without showing anything new.
    pub fn poll_loading(&mut self, cx: &mut Context) {
        for frame in &mut self.frames.list {
            frame.poll_loading(cx);
        }
    }

    /// The next thing that happens to the page, or in the frame with the given number.
    pub fn poll_news(&mut self, cx: &mut Context) -> Poll<(FrameId, News)> {
        let count = self.frames.list.len() + 1;
        for step in 0..count {
            let turn = (self.frames.turn + step) % count;
            let news = match turn.checked_sub(1) {
                None => self.poll_own_news(cx).map(|news| (0, news)),
                Some(index) => self.poll_frame_news(index, cx),
            };
            if news.is_ready() {
                self.frames.turn = turn + 1;
                return news;
            }
        }
        Poll::Pending
    }

    fn poll_own_news(&mut self, cx: &mut Context) -> Poll<News> {
        match &mut self.source {
            Source::Live(live) => {
                let message = live.poll_message(cx);
                message.map(|message| message.map_or(News::Crashed, News::Message))
            }
            Source::Still(still) => still.poll_pictures(cx).map(News::Message),
        }
    }

    fn poll_frame_news(&mut self, index: usize, cx: &mut Context) -> Poll<(FrameId, News)> {
        let Some(world) = &self.frames.world else {
            return Poll::Pending;
        };
        let frame = &mut self.frames.list[index];
        frame.poll_loading(cx);
        if let Some(news) = frame.take_arrived(&world.count, &self.frames.near) {
            return Poll::Ready((frame.id, news));
        }
        let Some(page) = &mut frame.page else {
            return Poll::Pending;
        };
        let id = frame.id;
        if let Poll::Ready((inner, news)) = page.poll_news(cx) {
            return Poll::Ready((if inner == 0 { id } else { inner }, news));
        }
        let next = page.poll_next(cx);
        next.map(|request| (id, News::Next(Box::new(request))))
    }

    /// Does what is only between pages. Gives back what the user has to do with.
    pub fn take_news(&mut self, frame: FrameId, news: News) -> Option<News> {
        match news {
            News::Arrived => {
                self.redraw_around(frame);
                // If it has scripts, it says so itself.
                if self.part(frame).is_none_or(|page| !page.is_live()) {
                    self.hand_over_mail(frame);
                    self.tell_loaded(frame);
                }
            }
            News::Crashed if frame != 0 => {
                let parent = self.parent_of(frame)?;
                self.within(parent, |page| {
                    let mut list = page.frames.list.iter_mut();
                    if let Some(it) = list.find(|it| it.id == frame) {
                        it.page = None;
                    }
                    page.draw_frames();
                });
            }
            News::Message(FromPage::Settled(heard)) => {
                self.within(frame, |page| {
                    if let Some(live) = page.as_live() {
                        live.settle(heard);
                        page.is_settled = true;
                    }
                });
            }
            News::Message(FromPage::Leaves(leaves)) => {
                let page = self.part_mut(frame)?;
                if let Some(paper) = &mut page.paper {
                    paper.learn(leaves);
                    page.drawings += 1;
                }
            }
            News::Message(FromPage::Chapters(chapters)) => {
                if let Some(paper) = &mut self.part_mut(frame)?.paper {
                    paper.chapters = Some(chapters.into());
                }
            }
            News::Message(FromPage::Notes(number, notes)) => {
                if let Some(paper) = &mut self.part_mut(frame)?.paper {
                    paper.notes.insert(number, notes.into());
                }
            }
            News::Message(FromPage::Filled {
                handled,
                is_changed,
                more,
            }) => {
                if let Some(paper) = &mut self.part_mut(frame)?.paper {
                    paper.filled = handled;
                    if is_changed {
                        paper.fill_in(more);
                    }
                }
            }
            News::Message(FromPage::Loaded) => {
                self.hand_over_mail(frame);
                self.tell_loaded(frame);
            }
            News::Message(FromPage::Post(post)) => {
                let post = self.pass_on(frame, post)?;
                return Some(News::Message(FromPage::Post(post)));
            }
            News::Message(FromPage::Refresh(refresh)) => self.part_mut(frame)?.plan(refresh),
            News::Next(request) => self.send_frame(frame, frame, *request, false),
            // The address of a frame is nowhere to be seen, and going back always goes to a page that
            // the user has come from.
            News::Message(FromPage::Entry { url, .. }) if frame != 0 => {
                let url = Url::parse(&url).ok()?;
                self.part_mut(frame)?.url = url;
            }
            News::Message(FromPage::Go(_)) if frame != 0 => {}
            news => return Some(news),
        }
        None
    }

    /// Finds out where the scripts of a page want to go, and what shows that. Gives nothing if they may
    /// not do that.
    pub fn goal(&mut self, frame: FrameId, open: Open) -> Result<Option<(Goal, Request)>, String> {
        let Some(page) = self.part(frame) else {
            return Ok(None);
        };
        let window = open.window.clone();
        let request = live::request(&page.url, open)?;
        let goal = match self.goal_of(frame, &window) {
            Some(Goal::Frame(to)) => self.may_steer(frame, to).then_some(Goal::Frame(to)),
            Some(goal) => page.rights().can_open.then_some(goal),
            None => {
                if let (Window::Inside(node), Some(page)) = (window, self.part_mut(frame)) {
                    let early = &mut page.frames.early;
                    early.retain(|(other, _)| *other != node);
                    // Those that nobody ever sees could stay here for ever.
                    early.drain(..(early.len() + 1).saturating_sub(MOST_EARLY));
                    early.push((node, request));
                }
                return Ok(None);
            }
        };
        Ok(goal.map(|goal| (goal, request)))
    }

    /// What a page means by one of the windows that it knows. Gives nothing if there is no such window.
    pub fn goal_of(&self, from: FrameId, window: &Window) -> Option<Goal> {
        match (self.find_window(from, window), window) {
            (Some(frame), _) => Some(Goal::Frame(frame)),
            (None, Window::Named(name)) if name.eq_ignore_ascii_case("_blank") => Some(Goal::New {
                name: String::new(),
                is_tied: false,
            }),
            (None, Window::Named(name) | Window::Opened(name)) => Some(Goal::New {
                name: name.clone(),
                is_tied: matches!(window, Window::Opened(_)),
            }),
            // Only the page itself has been opened, and not those in its frames.
            (None, Window::Opener) if from == 0 => Some(Goal::Opener),
            _ => None,
        }
    }

    /// Whether the scripts of a page may open a window now. Without this rule, they could open one after
    /// the other.
    pub fn take_opening(&mut self, frame: FrameId) -> bool {
        let live = self.part_mut(frame).and_then(Self::as_live);
        live.is_some_and(live::Live::take_opening)
    }

    /// The page in a frame as others know it.
    pub fn asker_in(&self, frame: FrameId) -> Option<Asker> {
        self.part(frame)?.asker()
    }

    /// Puts a message away until the user looks at the page.
    pub fn hold(&mut self, frame: FrameId, message: FromPage) {
        if let Some(live) = self.part_mut(frame).and_then(Self::as_live) {
            live.hold(message);
        }
    }

    /// Gives the messages back that have waited for the user.
    pub fn release(&mut self) {
        if let Some(live) = self.as_live() {
            live.release();
        }
        for frame in &mut self.frames.list {
            if let Some(page) = &mut frame.page {
                page.release();
            }
        }
    }

    /// Tells the scripts of the page in a frame about another window if they do not know that yet.
    pub fn glimpse(&mut self, frame: FrameId, window: Window, glimpse: Glimpse) {
        if let Some(live) = self.part_mut(frame).and_then(Self::as_live) {
            live.glimpse(window, glimpse);
        }
    }

    /// Draws everything around a frame again, because it shows something else.
    fn redraw_around(&mut self, frame: FrameId) {
        if let Some(parent) = self.parent_of(frame) {
            self.within(parent, Self::draw_frames);
        }
    }

    /// Tells the page around a frame that this has loaded.
    fn tell_loaded(&mut self, frame: FrameId) {
        let Some((parent, node)) = self.place_of(frame) else {
            return;
        };
        if let Some(page) = self.part_mut(parent)
            && let Source::Live(live) = &mut page.source
        {
            live.tell(ToPage::FrameLoaded(node));
            page.is_settled = false;
        }
    }

    /// The page that a frame is in, and the element that shows it there.
    fn place_of(&self, frame: FrameId) -> Option<(FrameId, NodeId)> {
        let parent = self.parent_of(frame)?;
        let mut list = self.part(parent)?.frames.list.iter();
        let node = list.find(|it| it.id == frame)?.opening.node;
        Some((parent, node))
    }

    /// Gives a page in a frame the messages that came before it.
    fn hand_over_mail(&mut self, frame: FrameId) {
        let Some((parent, node)) = self.place_of(frame) else {
            return;
        };
        let Some(page) = self.part_mut(parent) else {
            return;
        };
        let is_for_it = |mail: &mut Mail| mail.node == node;
        let mail: Vec<_> = page.frames.mail.extract_if(.., is_for_it).collect();
        for Mail { site, posted, .. } in mail {
            self.hand_over(frame, &site, posted);
        }
    }

    /// Gives a message to the page in a frame, unless it is only for another site.
    pub fn hand_over(&mut self, frame: FrameId, site: &str, posted: Posted) {
        let Some(page) = self.part_mut(frame) else {
            return;
        };
        let origin = page.asker().map(|asker| asker.origin());
        let is_meant = site.is_empty() || origin.as_deref() == Some(site);
        if let Some(live) = page.as_live().filter(|_| is_meant) {
            live.post(posted);
            page.is_settled = false;
        }
    }

    /// Shows what a page with scripts looks like now, maybe in a frame. Takes the row at the top of the
    /// screen, and gives the row that should be there afterwards.
    pub fn show_in(&mut self, frame: FrameId, mut view: View, top: usize) -> usize {
        if frame == 0 {
            return self.show(view, top);
        }
        let start = self.row_of(frame).unwrap_or(0);
        let drawn = self.drawn_row_of(frame);
        let drawn = drawn.and_then(|row| usize::try_from(row).ok());
        let area = drawn.and_then(|row| Some((self.painting.pane_of(row)?, row)));
        let first = self.painting.first_seen(area.map(|(area, _)| area), top);
        let wanted = view.scroll.take();
        let inner = usize::try_from(first as i64 - start).unwrap_or(0);
        let shown = self.within(frame, |page| {
            let height = page.painting.grid.height();
            let is_touched = page.as_live().is_some_and(|live| live.is_touched());
            let row = page.show(view, inner);
            match wanted.filter(|_| is_touched) {
                Some(row) => Some(row),
                // Otherwise the user is not looking at it, or they see how it starts.
                None => (inner > 0 && inner < height).then_some(row),
            }
        });
        let Some(row) = shown.flatten() else {
            return top;
        };
        match area {
            Some((area, start)) => {
                let top = self.painting.show_at_top(start + row);
                let area = &self.painting.panes[area];
                let is_met = area.rows.start + area.last() >= start + row;
                self.unmet = (!is_met).then_some(Unmet {
                    frame,
                    row,
                    area: area.node,
                    scroll: area.scroll,
                    since: Instant::now(),
                });
                top
            }
            None => usize::try_from(start + row as i64).unwrap_or(0),
        }
    }

    /// Goes to where a page in a frame wants the user to be once there is enough room, unless they have gone somewhere
    /// else in the meantime. Takes and gives the row at the top of the screen.
    pub(super) fn meet(&mut self, top: usize) -> usize {
        /// What makes the page longer after this has nothing to do with the frame.
        const PATIENCE: Duration = Duration::from_secs(5);
        let unmet = self.unmet.take();
        let Some(unmet) = unmet.filter(|unmet| unmet.since.elapsed() < PATIENCE) else {
            return top;
        };
        let area = self.painting.panes.iter().find(|it| it.node == unmet.area);
        let Some(area) = area.filter(|area| area.scroll == unmet.scroll) else {
            return top;
        };
        let end = area.rows.start + area.last();
        let start = self.drawn_row_of(unmet.frame);
        let start = start.and_then(|start| usize::try_from(start).ok());
        match start.map(|start| start + unmet.row) {
            Some(row) if row <= end => self.painting.show_at_top(row),
            Some(_) => {
                self.unmet = Some(unmet);
                top
            }
            None => top,
        }
    }

    /// Tells the scripts of the page and of its frames which row is at the top of the screen.
    fn scroll(&mut self, row: usize) {
        if let Source::Live(live) = &mut self.source {
            live.scroll(row);
            live.scroll_panes(&self.painting.panes);
        }
        for frame in &mut self.frames.list {
            let mut openings = self.painting.openings.iter();
            let opening = openings.find(|it| it.node == frame.opening.node);
            let drawn = self.painting.whole_openings().iter();
            let drawn = drawn.into_iter().find(|it| it.node == frame.opening.node);
            if let (Some(opening), Some(page)) = (opening, &mut frame.page) {
                let area = drawn.and_then(|it| self.painting.pane_of(it.area.rows.start));
                let row = self.painting.first_seen(area, row);
                // They know nothing of how much more the user can see.
                let last = page.painting.grid.height().saturating_sub(opening.size.1);
                let inner = usize::try_from(row as i64 - opening.corner.1).unwrap_or(0);
                page.scroll(inner.min(last));
            }
        }
    }

    /// Pages that nobody looks at stand still.
    pub fn set_shown(&mut self, is_shown: bool) {
        if let Source::Live(live) = &mut self.source {
            live.set_shown(is_shown);
        }
        if let Some(next) = self.next.as_mut().filter(|_| !is_shown) {
            next.stop();
        }
        let world = self.frames.world.as_ref();
        for frame in &mut self.frames.list {
            let is_shown = is_shown && !frame.is_hidden;
            if let Some(page) = &mut frame.page {
                page.set_shown(is_shown);
            }
            if !is_shown {
                // Nobody would listen to the server.
                frame.loading = None;
            } else if let (None, Some(order), Some(world)) = (&frame.loading, &frame.order, world) {
                frame.start(order.clone(), world);
            }
        }
    }

    /// Which frame a page means by one of the windows that it knows.
    pub fn find_window(&self, from: FrameId, window: &Window) -> Option<FrameId> {
        let exists = |frame| frame == 0 || self.parent_of(frame).is_some();
        match window {
            Window::Own => Some(from),
            Window::Parent => Some(self.parent_of(from).unwrap_or(0)),
            Window::Top => Some(0),
            Window::Inside(node) => Some(self.part(from)?.frames.at(*node)?.id),
            Window::Other(frame) => Some(*frame).filter(|frame| exists(*frame)),
            Window::Opener => None,
            Window::Named(name) | Window::Opened(name) => {
                match name.to_ascii_lowercase().as_str() {
                    "" | "_self" => Some(from),
                    "_parent" => self.find_window(from, &Window::Parent),
                    "_top" => Some(0),
                    "_blank" => None,
                    _ => {
                        let own = self.part(from).and_then(|page| page.named(name));
                        own.or_else(|| self.named(name))
                    }
                }
            }
        }
    }

    /// Finds a frame by its name.
    fn named(&self, name: &str) -> Option<FrameId> {
        let mut list = self.frames.list.iter();
        list.find_map(|frame| match &frame.page {
            _ if frame.opening.name == name => Some(frame.id),
            Some(page) => page.named(name),
            None => None,
        })
    }

    /// Whether the scripts of one page can send another one somewhere else. Without this rule, an ad
    /// could take the user away, or change what they believe to be a part of the page.
    pub fn may_steer(&self, from: FrameId, to: FrameId) -> bool {
        let Some(page) = self.part(from) else {
            return false;
        };
        if from == to || page.frames.list.iter().any(|it| it.has(to)) || from == 0 {
            return true;
        }
        let site = |frame| self.part(frame).and_then(Self::asker).map(|it| it.origin());
        let is_same =
            |frame| site(frame) == site(from) && site(from).is_some_and(|it| it != "null");
        if to == 0 {
            let world = page.frames.world.as_ref();
            let is_touched = matches!(&page.source, Source::Live(live) if live.is_touched());
            return world.is_some_and(|it| it.rights.can_leave) && (is_touched || is_same(0));
        }
        is_same(to) || self.parent_of(to).is_some_and(is_same)
    }

    /// What the page may do.
    pub fn rights(&self) -> Rights {
        let world = self.frames.world.as_ref();
        world.map_or(Rights::ALL, |world| world.rights)
    }

    /// Whether a page in a frame belongs to the same site as everything around it.
    pub fn is_home(&self) -> bool {
        self.asker().is_none_or(|asker| asker.jar.is_none())
    }

    /// Gives a message from the scripts of one page to those of another one. Gives it back if it is for
    /// another window.
    fn pass_on(&mut self, from: FrameId, post: Post) -> Option<Post> {
        // A page that says something also listens by now.
        self.hand_over_mail(from);
        let sender = self.asker_in(from)?;
        let to = self.find_window(from, &post.to);
        let relation = match (to, self.place_of(from)) {
            (Some(to), _) if to == from => Window::Own,
            (Some(to), Some((parent, node))) if to == parent => Window::Inside(node),
            (Some(to), _) if self.parent_of(to) != Some(from) => match from {
                0 => Window::Top,
                _ => Window::Other(from),
            },
            _ => Window::Parent,
        };
        let place = match (to, post.to) {
            (Some(to), _) => self.place_of(to),
            // The page has not been laid out since it has this frame.
            (None, Window::Inside(node)) => Some((from, node)),
            (None, to @ (Window::Opened(_) | Window::Opener)) => return Some(Post { to, ..post }),
            _ => return None,
        };
        let site = post.site;
        let posted = Posted {
            from: relation,
            site: sender.origin(),
            text: post.text,
            bytes: post.bytes,
            ports: post.ports,
        };
        if let Some((parent, node)) = place
            && let Some(page) = self.part_mut(parent)
            && page.frames.is_early(node)
        {
            // Many pages only say something once, when they believe that everything has loaded.
            page.frames.keep(Mail { node, site, posted });
        } else if let Some(to) = to {
            self.hand_over(to, &site, posted);
        }
        None
    }

    /// Goes to another page in a frame, as the page in the frame `from` wants it.
    pub fn send_frame(&mut self, from: FrameId, to: FrameId, request: Request, is_wanted: bool) {
        let sender = self.part(from).and_then(Self::asker);
        let Some((sender, parent)) = sender.zip(self.parent_of(to)) else {
            return;
        };
        let Some(page) = self.part_mut(parent) else {
            return;
        };
        let index = page.frames.list.iter().position(|it| it.id == to);
        let Some((index, world)) = index.zip(page.frames.world.clone()) else {
            return;
        };
        page.frames.list[index].has_left = true;
        let content = Wanted::Page(Box::new(request));
        let mut order = page.order(index, &world, sender, content);
        order.is_wanted = is_wanted;
        page.load_frame(index, order, &world, true);
        self.redraw_around(to);
    }

    /// Whether something is about to appear in a frame.
    pub fn has_frames_on_their_way(&self) -> bool {
        self.frames.list.iter().any(|frame| {
            let page = frame.page.as_ref();
            let is_coming = frame.order.is_some() || frame.arrived.is_some();
            is_coming || page.is_some_and(|page| page.has_frames_on_their_way())
        })
    }

    /// The address that the user has gone to in a frame, if it is still on its way.
    pub fn frame_on_its_way(&self) -> Option<&Url> {
        self.frames.list.iter().find_map(|frame| {
            let in_there = || frame.page.as_ref()?.frame_on_its_way();
            frame.on_its_way().or_else(in_there)
        })
    }

    /// Stays with what is in the frames.
    pub fn stop_frames(&mut self) {
        for frame in &mut self.frames.list {
            frame.stay();
            if let Some(page) = &mut frame.page {
                page.stop_frames();
            }
        }
    }

    /// Where all frames are or are about to be, so that the user can go back to that.
    pub fn frame_places(&self) -> Vec<FramePlace> {
        let mut places = Vec::new();
        for frame in &self.frames.list {
            let page = frame.page.as_ref();
            let url = frame.on_its_way().or(page.map(|page| &page.url));
            places.push((frame.id, url.cloned()));
            places.extend(page.into_iter().flat_map(|page| page.frame_places()));
        }
        places
    }

    /// Goes back to where frames were before.
    pub fn restore_places(&mut self, places: &[FramePlace]) {
        for (frame, url) in places {
            let around = self.parent_of(*frame).and_then(|page| self.part_mut(page));
            let mut list = around.into_iter().flat_map(|page| &mut page.frames.list);
            let Some(it) = list.find(|it| it.id == *frame) else {
                continue;
            };
            let Some(url) = url else {
                if it.has_left {
                    it.start_over();
                    self.redraw_around(*frame);
                }
                continue;
            };
            let Some(now) = it.page.as_ref().map(|page| page.url.clone()) else {
                continue;
            };
            if now == *url {
                it.stay();
            } else if it.on_its_way() != Some(url) {
                self.send_frame(*frame, *frame, forms::follow(&now, url.clone()), true);
            }
        }
    }

    /// The pages on this one that can say what they are waiting for, with the numbers of their frames. It is one of them.
    pub fn parts(&self) -> Vec<(FrameId, &Url)> {
        let inner = self.frames.pages().flat_map(|(frame, page)| {
            let parts = page.parts().into_iter();
            parts.map(|(it, url)| (if it == 0 { frame.id } else { it }, url))
        });
        std::iter::once((0, &self.url)).chain(inner).collect()
    }

    /// The addresses of what has not arrived for its frames.
    pub fn frames_on_their_way(&self) -> Vec<&Url> {
        let frames = self.frames.list.iter();
        let shown = frames.filter(|frame| !frame.is_hidden);
        let urls = shown.flat_map(|frame| {
            let inner = frame
                .page
                .iter()
                .flat_map(|page| page.frames_on_their_way());
            frame.on_its_way().into_iter().chain(inner)
        });
        urls.collect()
    }

    /// Whether nothing will change anymore unless the user does something, as far as one can know.
    pub fn is_finished(&self) -> bool {
        let mut shown = self.frames.list.iter().filter(|frame| !frame.is_hidden);
        self.is_settled
            && self.knows_all()
            && shown.all(|frame| {
                frame.order.is_none()
                    && frame.arrived.is_none()
                    && frame.page.as_ref().is_none_or(|page| page.is_finished())
            })
    }

    /// Lays out the pages in frames again that have something new to show. Tells whether there were
    /// any.
    pub(super) fn renew_frames(&mut self) -> bool {
        let mut has_new = false;
        for frame in &mut self.frames.list {
            if let Some(page) = &mut frame.page
                && page.is_stale()
            {
                let (cols, rows) = frame.opening.size;
                let _ = page.refit(cols, rows, 0);
                has_new = true;
            }
        }
        has_new
    }

    /// A text field or menu that can be seen.
    fn seen_field(&self, field: Element) -> Option<&Field> {
        let mut fields = self.painting.all_fields();
        let is_it =
            |(frame, other): &(FrameId, &Field)| *frame == field.frame && other.id == field.node;
        fields.find(is_it).map(|(_, field)| field)
    }

    /// Where a text field or menu shows its value, if it can be seen.
    pub fn field_area(&self, field: Element) -> Option<&Area> {
        self.seen_field(field).map(|field| &field.area)
    }

    /// Which rows of the drawing a text field or menu is in, even if it is out of sight in its area.
    pub fn drawn_field(&self, field: Element) -> Option<Range<usize>> {
        let fields = self.painting.all_fields().map(|(_, field)| field.id);
        let mut fields = fields.zip(self.painting.whole_fields());
        let area = fields.find(|(node, (frame, _))| *node == field.node && *frame == field.frame);
        area.map(|(_, (_, area))| area.rows.clone())
    }

    /// The rows of a video or sound in the drawing, if one can see it.
    pub fn drawn_media(&self, player: Element) -> Option<Range<usize>> {
        let mut media = self.painting.whole_media();
        let found = media.find(|(frame, media)| {
            (*frame, media.node) == (player.frame, Some(player.node)) && media.seen().is_some()
        });
        found.and_then(|(_, media)| Some(media.seen()?.rows.clone()))
    }

    /// How many columns and rows a video has on the page.
    pub fn media_size(&self, player: Element) -> Option<(u32, u32)> {
        let mut media = self.painting.whole_media();
        let found = media.find(|(frame, media)| {
            (*frame, media.node) == (player.frame, Some(player.node)) && !media.is_sound
        });
        let Area { cols, rows } = found.and_then(|(_, media)| media.area.as_ref())?;
        Some((cols.len() as u32, rows.len() as u32)).filter(|(cols, rows)| *cols > 0 && *rows > 0)
    }

    /// Whether the page still has a video or sound.
    pub fn has_media(&self, player: Element) -> bool {
        let mut media = self.painting.all_media();
        media.any(|(frame, media)| (frame, media.node) == (player.frame, Some(player.node)))
    }

    /// The text fields that the user can type in, with the row of the page where they start.
    pub fn text_fields(&self) -> Vec<(Element, usize)> {
        let fields = self.painting.all_fields();
        let fields = fields.zip(self.painting.whole_fields().map(|(_, area)| area));
        let fields = fields.filter(|((_, field), area)| {
            let is_text = matches!(field.control, Control::Text { .. });
            field.is_usable && is_text && !area.is_empty()
        });
        let fields = fields.map(|((frame, field), area)| {
            let node = field.id;
            let row = self.painting.place_of(area.rows.start);
            (Element { frame, node }, usize::try_from(row).unwrap_or(0))
        });
        let mut fields: Vec<_> = fields.collect();
        if fields.iter().any(|(field, _)| field.frame != 0) {
            fields.sort_by_key(|(_, row)| *row);
        }
        fields
    }
}

/// The page in an address that starts with `data:`.
fn read_data(url: &Url) -> Option<Markup> {
    let (kind, bytes) = decode_data(url).ok()?;
    let essence = essence(&kind);
    let is_page = matches!(essence.as_str(), "text/html" | "application/xhtml+xml");
    let charset = charset::of_page(&bytes, charset::of_type(&kind), &essence, url);
    let (text, charset, _) = charset.decode(&bytes);
    is_page.then(|| Markup {
        text: text.into_owned(),
        charset,
        is_xml: false,
        is_part: true,
    })
}
