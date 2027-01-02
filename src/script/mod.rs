//! Runs a page with its scripts. This happens in a process of its own, which can do nothing but
//! talk to Ocelot. See [`crate::wire`] for what they say to each other.

mod canvas;
mod crew;
mod crypto;
mod diary;
mod document;
mod engine;
mod excerpt;
mod languages;
mod news;
mod packing;
mod parts;
mod programs;
mod scroll;
mod shapes;
mod sorting;
mod stage;
mod stream;
mod styles;
#[cfg(test)]
mod tests;
mod worker;
mod zones;

use std::io::{Read, Write};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::{Duration, Instant};

use rquickjs::convert::List;
use rquickjs::{ArrayBuffer, Ctx, IntoJs, Result as JsResult, Value};
use url::Url;

use crate::formulas;
use crate::page;
use crate::paint::{Ground, Painting, Playing};
use crate::pdf;
use crate::wire::{self, Focus, FromPage, Stored, ToPage, View, Window};
use crew::{Crew, Facts, News, PAGE};
use diary::Diary;
use document::{Document, Files, Motion, text_field};
use engine::{Blank, Engine, Limits, Outbox, Resources, Shared, nothing};
use news::Rest;
use stage::{Progress, Stage};

/// Scripts and layout both call themselves for each level of a page. Memory that they do not use
/// costs nothing.
pub const STACK: usize = 256 << 20;

const LIMITS: Limits = Limits {
    memory: 1 << 30,
    // Layout needs the rest.
    stack: 16 << 20,
};
/// How long a script may keep the page busy without a break.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });

/// The page is not drawn more often than this.
const VIEW_PAUSE: Duration = Duration::from_millis(50);
/// For this long after the user has done something in the page, it is drawn as often as it can be. The answer often
/// comes in several steps.
const ANSWER_TIME: Duration = Duration::from_secs(1);
/// After a drawing with only a part of the page, the rest follows once nothing has changed for this long,
const PART_QUIET: Duration = Duration::from_millis(200);
/// and after this time at the latest, unless drawing takes a lot of time.
const PART_TIME: Duration = Duration::from_secs(1);
/// Animations get to move this often.
const FRAME_PAUSE: Duration = Duration::from_millis(60);
/// The first drawing waits this long for scripts, because most of them change a lot at the start.
const START_PATIENCE: Duration = Duration::from_secs(2);
/// The next drawing after an early one waits this long for them at most.
const NEXT_PATIENCE: Duration = Duration::from_millis(700);
/// Pages with fewer words than this are only worth a look once their scripts have run.
const ENOUGH_WORDS: usize = 30;
/// A page that has done nothing for this long is done.
const QUIET: Duration = Duration::from_millis(100);
/// The same if it has timers that keep going off.
const QUIET_WITH_TIMERS: Duration = Duration::from_millis(800);
/// Timers that go off later than this do not count for that.
const SOON: Duration = Duration::from_millis(400);
/// Charts often grow for a moment, which is worth waiting for. What goes on for longer than this never
/// ends.
const ANIMATION: Duration = Duration::from_secs(3);
/// The same for everything else that a page changes by itself, while nothing new arrives. Its scripts can be slow.
const ENDLESS: Duration = Duration::from_secs(5);

/// Runs a page until Ocelot closes it.
pub fn run(
    mut input: impl Read + Send + 'static,
    output: Box<dyn Write + Send>,
) -> Result<(), String> {
    let explain = |error: std::io::Error| format!("could not hear from Ocelot: {error}");
    // The server may still be working on the page.
    let blank = Blank::new(stage::WEB, &LIMITS)?;
    let ToPage::Start(start) = wire::read(&mut input).map_err(explain)? else {
        return Err("Ocelot did not say which page to run".into());
    };
    if start.paper.is_some() {
        drop(blank);
        return pdf::run(start, input, output);
    }
    let facts = Facts {
        user_agent: start.user_agent.clone(),
        time_zone: start.time_zone.clone(),
        shows_log: start.shows_log,
        secret: start.secret,
    };
    let (crew, inbox) = Crew::new(output, facts);
    let desk = crew.clone();
    let listen = move || {
        while let Ok(message) = wire::read(&mut input) {
            desk.hand_out(message);
        }
        // This also stops scripts that are running.
        desk.close();
    };
    thread::Builder::new().spawn(listen).map_err(explain)?;

    let base = Url::parse(&start.url).map_err(|error| error.to_string())?;
    let outbox = Outbox::new(crew, PAGE, Arc::default());
    let charset = start.markup.charset;
    let shared = Rc::new(Shared::new(base, charset, Some(PATIENCE), outbox, inbox));
    let resources = Arc::new(Resources(shared.outbox.clone()));
    let (doc, formulas) = page::guarded(|| {
        let viewport = page::viewport_in(start.cols, start.rows, start.is_dark);
        let mut doc = page::parse_live(
            &start.markup,
            page::Pane::new(viewport, start.density, start.has_large_titles),
            Some(start.url.clone()),
            Some(resources),
            &start.hiding,
        );
        let formulas = formulas::draft_in_text(&mut doc);
        (doc, formulas)
    })?;
    let ground = Ground {
        cols: start.cols,
        color: start.background,
        is_dark: start.is_ground_dark,
        has_backdrops: start.has_backdrops,
        has_prints: start.density.is_some(),
        has_panes: start.has_panes,
        playing: None,
    };
    let is_framed = start.framing.is_some();
    let stage = Rc::new(Stage::new(
        shared.clone(),
        Document::new(
            doc,
            formulas,
            charset,
            shared.drawings.clone(),
            start.has_pictures,
        ),
    ));
    let page = Rc::downgrade(&stage);
    let find_base = move || page.upgrade().map(|stage| stage.base()).unwrap_or_default();
    let _ = shared.find_base.set(Box::new(find_base));
    let engine = Engine::new(blank, shared.clone(), |ctx, host| {
        stage::define(ctx, host, &stage, &start)
    })?;
    Running {
        engine,
        shared,
        stage,
        ground,
        is_framed,
        has_loaded: false,
        has_told_refresh: false,
        is_shown: true,
        is_seen: true,
        is_urgent: false,
        was_settled: false,
        has_view: false,
        has_early_view: None,
        handled: 0,
        owes_answer: false,
        scrolls: 0,
        heard: 0,
        last_view: Instant::now(),
        partial_since: Instant::now(),
        whole_time: Duration::ZERO,
        view_pause: VIEW_PAUSE,
        last_input: None,
        last_frame: Instant::now(),
        last_change: Instant::now(),
        changing_since: Instant::now(),
        last_drawing: Instant::now(),
        animated_since: Instant::now(),
        diary: Diary::new(start.shows_log),
    }
    .run()
}

struct Running {
    engine: Engine,
    shared: Rc<Shared>,
    stage: Rc<Stage>,
    ground: Ground,
    /// Whether this page is in a frame of another one.
    is_framed: bool,
    /// Whether Ocelot knows that the page has loaded.
    has_loaded: bool,
    /// Whether Ocelot knows what the page wants to do by itself.
    has_told_refresh: bool,
    /// Whether the user is looking at this page.
    is_shown: bool,
    /// Whether Ocelot has shown the last view.
    is_seen: bool,
    /// Whether the user has just done something, so that they wait for the result.
    is_urgent: bool,
    was_settled: bool,
    has_view: bool,
    /// Whether the page was shown before its scripts have run. Nothing if that is not decided.
    has_early_view: Option<bool>,
    /// How many things that the user did have been handled.
    handled: u32,
    /// Whether Ocelot still has to learn that.
    owes_answer: bool,
    /// How often they have scrolled an area.
    scrolls: u32,
    /// The same for what has happened in frames.
    heard: u32,
    last_view: Instant,
    /// Since when only parts of the page have been drawn.
    partial_since: Instant,
    /// How long it took to draw all of it.
    whole_time: Duration,
    /// How long to wait between views, so that drawing leaves time for scripts.
    view_pause: Duration,
    /// When the user has last done something in the page.
    last_input: Option<Instant>,
    last_frame: Instant,
    last_change: Instant,
    /// When the page has begun to change without a break and without anything from outside.
    changing_since: Instant,
    /// When a canvas has changed.
    last_drawing: Instant,
    /// The same for the first of the changes that have followed each other without a break.
    animated_since: Instant,
    diary: Diary,
}

fn one<T: for<'js> IntoJs<'js>>(
    value: T,
) -> impl for<'js> FnOnce(&Ctx<'js>) -> JsResult<Vec<Value<'js>>> {
    move |ctx| Ok(vec![value.into_js(ctx)?])
}

impl Running {
    fn run(mut self) -> Result<(), String> {
        if !self.is_framed {
            self.shared.readers.hold_pictures();
        }
        self.call("start");
        while !self.shared.outbox.is_over() {
            // The text comes first.
            if self.has_view || self.has_early_view.is_some() || self.is_ready() {
                let crew = &self.shared.outbox.crew;
                self.shared.readers.let_pictures_go(crew);
            }
            let patience = self.patience();
            match self.shared.inbox.next(patience) {
                Ok(news) => {
                    self.handle(news);
                    // Some servers and workers talk without a break, and the user wants to see what
                    // they say.
                    let start = Instant::now();
                    while start.elapsed() < VIEW_PAUSE
                        && let Ok(news) = self.shared.inbox.next(Duration::ZERO)
                    {
                        self.handle(news);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if self.is_shown {
                self.work()?;
                // Servers that send a lot have to wait while nobody looks at the page.
                self.shared.tell_taken();
            }
        }
        Ok(())
    }

    fn call(&self, name: &str) {
        self.engine.call::<_, ()>(name, nothing);
    }

    /// How long there is nothing to do unless a message arrives.
    fn patience(&self) -> Duration {
        if !self.is_shown {
            return Duration::MAX;
        }
        let mut patience = self.engine.next_timer().unwrap_or(Duration::MAX);
        if self.stage.wants_frame.get() {
            patience = patience.min(FRAME_PAUSE.saturating_sub(self.last_frame.elapsed()));
        }
        if self.is_seen && self.stage.page.borrow().is_new() {
            let pause = if self.has_view && !self.waits_for_scripts() {
                self.pause().saturating_sub(self.last_view.elapsed())
            } else {
                Duration::from_millis(10)
            };
            patience = patience.min(pause);
        }
        let page = self.stage.page.borrow();
        if self.is_seen && page.is_partial() {
            patience = patience.min(self.time_for_rest(page.is_new()));
        }
        drop(page);
        if !self.was_settled {
            patience = patience.min(QUIET / 2);
        }
        patience
    }

    fn handle(&mut self, news: News) {
        match &news {
            News::Crew(_) | News::Ocelot(ToPage::Answer { .. } | ToPage::More { .. }) => {
                self.last_change = Instant::now();
                self.changing_since = Instant::now();
                self.diary.note(|| "an answer arrived".into());
            }
            News::Ocelot(ToPage::Sent { .. }) => {
                self.is_urgent = true;
                self.was_settled = false;
            }
            News::Ocelot(message) if message.is_input() => {
                self.changing_since = Instant::now();
                self.last_input = Some(Instant::now());
                self.handled = self.handled.wrapping_add(1);
                // Ocelot waits for an answer, even if nothing else is new.
                self.owes_answer = true;
                if let Some(node) = message.used() {
                    self.stage.page.borrow_mut().note_use(node);
                }
            }
            News::Ocelot(message) if message.is_from_frames() => {
                self.heard = self.heard.wrapping_add(1);
                self.last_change = Instant::now();
                self.changing_since = Instant::now();
                self.diary.note(|| "a frame said something".into());
            }
            News::Ocelot(_) => {}
        }
        let message = match self.engine.hear(news) {
            None => return,
            Some(Rest::Part(url, is_good)) => {
                let mut page = self.stage.page.borrow_mut();
                if let Err(error) = page::guarded(|| page.doc.handle_messages()) {
                    self.shared.report(error);
                }
                page.touch();
                drop(page);
                self.engine.call::<_, ()>("part", |ctx| {
                    Ok(vec![url.into_js(ctx)?, is_good.into_js(ctx)?])
                });
                return;
            }
            Some(Rest::Message(message)) => message,
        };
        match message {
            ToPage::Seen => {
                self.is_seen = true;
                return;
            }
            ToPage::Shown(is_shown) => {
                self.is_shown = is_shown;
                // A lot can have waited for this.
                self.last_change = Instant::now();
                self.engine.call::<_, ()>("showPage", one(is_shown));
            }
            ToPage::Resize { cols, rows } => {
                self.ground.cols = cols;
                self.stage.page.borrow_mut().resize(cols, rows);
                self.call("resized");
            }
            ToPage::Read(is_wanted) => {
                let mut page = self.stage.page.borrow_mut();
                page.reads = is_wanted;
                page.has_changed = true;
            }
            ToPage::Whole => {
                self.stage.page.borrow_mut().needs_all = true;
                return;
            }
            ToPage::Explain => {
                self.shared.outbox.send(&FromPage::Waits(self.waits()));
                return;
            }
            ToPage::Develop(tile) => {
                let page = self.stage.page.borrow();
                let pixels = page::guarded(|| page.develop(tile)).unwrap_or_default();
                let answer = FromPage::Developed { tile, pixels };
                self.shared.outbox.send(&answer);
                return;
            }
            ToPage::Film(reel) => {
                let recipe = self.stage.page.borrow().recipe(reel);
                self.shared.outbox.crew.film(reel, recipe);
                return;
            }
            ToPage::Scroll(row) => {
                let moved = self.stage.page.borrow_mut().follow(row);
                if let Some((areas, has_page)) = moved {
                    self.engine.call::<_, ()>("scrolled", |ctx| {
                        let areas: Vec<_> = areas.iter().map(|id| id.as_u64() as f64).collect();
                        Ok(vec![areas.into_js(ctx)?, has_page.into_js(ctx)?])
                    });
                }
                return;
            }
            ToPage::ScrollPane { node, row, is_end } => {
                self.scrolls = self.scrolls.wrapping_add(1);
                let mut page = self.stage.page.borrow_mut();
                let has_moved = page.follow_pane(node, row, is_end);
                drop(page);
                if has_moved {
                    self.engine.call::<_, ()>("scrolled", |ctx| {
                        let areas = vec![node.as_u64() as f64];
                        Ok(vec![areas.into_js(ctx)?, false.into_js(ctx)?])
                    });
                }
                return;
            }
            ToPage::Widen { node, is_wide } => {
                self.stage.page.borrow_mut().widen(node, is_wide);
            }
            ToPage::Play {
                node,
                is_on,
                is_clip,
            } => {
                self.ground.playing = is_on.then_some(Playing { node, is_clip });
                self.stage.page.borrow_mut().has_changed = true;
                if is_clip {
                    self.engine.call::<_, ()>("playClip", |ctx| {
                        let node = (node.as_u64() as f64).into_js(ctx)?;
                        Ok(vec![node, is_on.into_js(ctx)?])
                    });
                }
            }
            ToPage::Slide { node, col } => {
                let has_moved = self.stage.page.borrow_mut().slide(node, col);
                if has_moved {
                    self.engine.call::<_, ()>("scrolled", |ctx| {
                        let areas = vec![node.as_u64() as f64];
                        Ok(vec![areas.into_js(ctx)?, false.into_js(ctx)?])
                    });
                }
            }
            ToPage::Click(node) => {
                self.engine
                    .call::<_, ()>("click", one(node.as_u64() as f64));
            }
            ToPage::Point(place) => {
                let found = self.stage.page.borrow_mut().point(place);
                // What opens then should be there soon.
                self.last_input = Some(Instant::now());
                let can_play = place.is_some_and(|place| place.plays_clips);
                self.engine.call::<_, ()>("rest", |ctx| {
                    let (node, x, y) =
                        found.map_or((0.0, 0.0, 0.0), |(node, x, y)| (node.as_u64() as f64, x, y));
                    let numbers = [node, x, y].map(|number| number.into_js(ctx));
                    let all = numbers.into_iter().chain([can_play.into_js(ctx)]);
                    all.collect()
                });
            }
            ToPage::Type(typed) => {
                self.engine.call::<_, ()>("type", |ctx| {
                    Ok(vec![
                        (typed.field.as_u64() as f64).into_js(ctx)?,
                        typed.key.into_js(ctx)?,
                        typed.before.into_js(ctx)?,
                        typed.text.into_js(ctx)?,
                    ])
                });
            }
            ToPage::Leave(node) => {
                self.engine
                    .call::<_, ()>("leave", one(node.as_u64() as f64));
            }
            ToPage::Choose { select, option } => {
                self.engine.call::<_, ()>("pick", |ctx| {
                    let ids = [select, option].map(|id| (id.as_u64() as f64).into_js(ctx));
                    ids.into_iter().collect()
                });
            }
            ToPage::Attach { field, files } => {
                self.engine.call::<_, ()>("attach", |ctx| {
                    let field = (field.as_u64() as f64).into_js(ctx)?;
                    Ok(vec![field, Files(files).into_js(ctx)?])
                });
            }
            ToPage::Frames(rows) => {
                let rows = rows.iter().map(|frame| (frame.node, frame.rows));
                self.stage.page.borrow_mut().fit_frames(rows.collect());
            }
            ToPage::FrameLoaded(node) => {
                let frame = node.as_u64() as f64;
                self.engine.call::<_, ()>("frameLoaded", one(frame));
            }
            ToPage::FrameWaits(node) => {
                let frame = node.as_u64() as f64;
                self.engine.call::<_, ()>("frameWaits", one(frame));
            }
            ToPage::Posted(posted) => {
                let posted = *posted;
                self.engine.call::<_, ()>("posted", |ctx| {
                    let (kind, name) = match posted.from {
                        Window::Own | Window::Named(_) => ("own", String::new()),
                        Window::Parent => ("parent", String::new()),
                        Window::Top => ("top", String::new()),
                        Window::Inside(node) => ("inside", node.as_u64().to_string()),
                        Window::Other(number) => ("other", number.to_string()),
                        Window::Opener => ("opener", String::new()),
                        Window::Opened(name) => ("opened", name),
                    };
                    Ok(vec![
                        kind.into_js(ctx)?,
                        name.into_js(ctx)?,
                        posted.site.into_js(ctx)?,
                        posted.text.into_js(ctx)?,
                        ArrayBuffer::new(ctx.clone(), posted.bytes)?.into_js(ctx)?,
                        posted.ports.into_js(ctx)?,
                    ])
                });
                // Pages say a lot to each other that nobody can see.
                self.was_settled = false;
                return;
            }
            // Whoever has the port knows it by now, or still has a lot to do.
            ToPage::Port(_) => {
                self.was_settled = false;
                return;
            }
            ToPage::Stored(Stored { store, url, after }) => {
                self.engine.call::<_, ()>("stored", |ctx| {
                    Ok(vec![
                        store.is_lasting.into_js(ctx)?,
                        store.key.into_js(ctx)?,
                        store.value.into_js(ctx)?,
                        after.into_js(ctx)?,
                        url.into_js(ctx)?,
                    ])
                });
                self.was_settled = false;
                return;
            }
            ToPage::Glimpse { window, glimpse } => {
                let (kind, name) = match window {
                    Window::Opened(name) => ("opened", name),
                    _ => ("opener", String::new()),
                };
                self.engine.call::<_, ()>("glimpse", |ctx| {
                    let [state, address] = stage::glimpse(&glimpse);
                    let words = [kind, &name, state, address];
                    words.into_iter().map(|word| word.into_js(ctx)).collect()
                });
                self.was_settled = false;
                return;
            }
            ToPage::Visit { entry, url } => {
                self.engine.call::<_, ()>("visit", |ctx| {
                    Ok(vec![entry.into_js(ctx)?, url.into_js(ctx)?])
                });
            }
            // The engine has dealt with the first ones, and the others only answer questions, which
            // have waited for them.
            ToPage::Answer { .. }
            | ToPage::More { .. }
            | ToPage::Sent { .. }
            | ToPage::Socket { .. }
            | ToPage::Broadcast(_)
            | ToPage::Start(_)
            | ToPage::Zoom(_)
            | ToPage::Shift(_)
            | ToPage::Font(_)
            | ToPage::Database { .. }
            | ToPage::Cookies(_)
            | ToPage::Reply(_) => return,
        }
        self.is_urgent = true;
        self.was_settled = false;
    }

    /// Does what is due.
    fn work(&mut self) -> Result<(), String> {
        if self.engine.next_timer().is_some_and(|wait| wait.is_zero()) {
            self.call("run_timer");
        }
        // What the early drawing has started is over before any script can listen.
        let motions = match self.is_early() {
            true => Vec::new(),
            false => self.stage.page.borrow_mut().take_motions(),
        };
        if !motions.is_empty() {
            self.engine.call::<_, ()>("animated", |ctx| {
                let to_values = |motion: Motion| {
                    let (node, name) = (motion.node.as_u64() as f64, motion.name);
                    List((node, motion.kind, name, motion.seconds, motion.pseudo))
                };
                let motions: Vec<_> = motions.into_iter().map(to_values).collect();
                Ok(vec![motions.into_js(ctx)?])
            });
        }
        if self.stage.page.borrow().needs_sweep() {
            self.call("startSweep");
            self.engine.collect_garbage();
            self.call("endSweep");
        }
        let has_changed = self.stage.page.borrow().has_changed;
        if has_changed {
            if self.last_change.elapsed() > QUIET_WITH_TIMERS {
                self.changing_since = Instant::now();
            }
            self.last_change = Instant::now();
            if let Some(change) = self.stage.page.borrow_mut().change() {
                self.diary.note(|| change);
            }
            let is_watching = self.engine.call::<_, bool>("isWatching", nothing);
            if is_watching == Some(true) {
                self.stage.wants_frame.set(true);
            }
        }
        if self.stage.wants_frame.get()
            && (self.is_urgent || self.last_frame.elapsed() >= FRAME_PAUSE)
        {
            self.stage.wants_frame.set(false);
            self.last_frame = Instant::now();
            self.call("frame");
        }
        self.show()
    }

    /// Whether enough of the page is there to show it for the first time.
    fn is_ready(&self) -> bool {
        let enough = if self.stage.leaves_at_once() {
            Progress::Loaded
        } else {
            Progress::Read
        };
        self.stage.page.borrow().has_styles()
            && (self.stage.progress.get() >= enough
                || self.shared.start.elapsed() >= START_PATIENCE)
    }

    /// Whether to look if there is something to read before the scripts of the page run.
    fn is_time_for_early_view(&mut self) -> bool {
        if self.has_view
            || self.is_framed
            || self.has_early_view.is_some()
            || self.stage.progress.get() != Progress::Styled
        {
            return false;
        }
        let is_worth_it =
            !self.stage.leaves_at_once() && self.stage.page.borrow().has_words(ENOUGH_WORDS);
        if !is_worth_it {
            self.has_early_view = Some(false);
        }
        is_worth_it
    }

    /// Whether the user can read something although the scripts from the start have not run.
    fn is_early(&self) -> bool {
        self.has_early_view == Some(true) && !self.is_ready()
    }

    /// How long to wait now between views.
    fn pause(&self) -> Duration {
        let is_waiting = (self.last_input).is_some_and(|input| input.elapsed() < ANSWER_TIME);
        match is_waiting {
            true => self.view_pause.min(VIEW_PAUSE),
            false => self.view_pause,
        }
    }

    /// Where the page wants the user to type now, if that is new.
    fn take_focus(&self) -> Focus {
        let page = self.stage.page.borrow();
        let focus = self.stage.focus.take();
        focus.map_or(Focus::Same, |id| {
            text_field(&page, id).map_or(Focus::Nothing, Focus::Field)
        })
    }

    /// How long to wait until what the user cannot see is drawn as well, because the last drawing is only a part of
    /// the page.
    fn time_for_rest(&self, is_new: bool) -> Duration {
        let longest = PART_TIME.max(self.whole_time * 10);
        let longest = longest.saturating_sub(self.partial_since.elapsed());
        match is_new {
            true => longest,
            false => longest.min(PART_QUIET.saturating_sub(self.last_change.elapsed())),
        }
    }

    /// Whether the next drawing waits for these scripts, because they change a lot.
    fn waits_for_scripts(&self) -> bool {
        self.is_early() && self.last_view.elapsed() < NEXT_PATIENCE
    }

    /// Whether the page has loaded and stopped changing.
    fn is_settled(&self) -> bool {
        let is_waiting = self.shared.is_waiting() || self.shared.outbox.crew.is_busy();
        if self.stage.progress.get() < Progress::Loaded || is_waiting {
            return false;
        }
        if self.changing_since.elapsed() >= ENDLESS {
            return true;
        }
        let next = self.engine.next_timer().unwrap_or(Duration::MAX);
        let is_busy = self.stage.wants_frame.get() || next < SOON;
        let quiet = if is_busy { QUIET_WITH_TIMERS } else { QUIET };
        self.last_change.elapsed() >= quiet
    }

    /// Everything that keeps the page from coming to rest.
    fn waits(&self) -> Vec<String> {
        let mut waits = self.shared.waits();
        if self.stage.progress.get() < Progress::Loaded {
            waits.push("scripts and styles that belong to its start".into());
        }
        if self.shared.outbox.crew.is_busy() {
            waits.push("a worker".into());
        }
        waits.extend(self.diary.sum_up());
        if self.stage.wants_frame.get() {
            waits.push("an animation".into());
        }
        if let Some(wait) = self.engine.next_timer().filter(|wait| *wait < SOON) {
            waits.push(format!("a timer that goes off in {} ms", wait.as_millis()));
        }
        waits
    }

    /// Looks at what scripts have done to canvases.
    fn notice_drawings(&mut self) {
        if !self.stage.page.borrow_mut().notice_drawings() {
            return;
        }
        let now = Instant::now();
        if self.last_drawing.elapsed() > QUIET_WITH_TIMERS {
            self.animated_since = now;
        }
        self.last_drawing = now;
        if self.animated_since.elapsed() < ANIMATION {
            self.last_change = now;
            self.diary.note(|| "a canvas changed".into());
        }
    }

    /// Sends a drawing of the page if there is something new to see.
    fn show(&mut self) -> Result<(), String> {
        if self.is_framed && !self.has_loaded && self.stage.progress.get() == Progress::Loaded {
            self.has_loaded = true;
            self.shared.outbox.send(&FromPage::Loaded);
        }
        if !self.has_told_refresh
            && self.stage.progress.get() == Progress::Loaded
            && let Some(refresh) = &*self.stage.refresh.borrow()
        {
            self.has_told_refresh = true;
            self.shared.outbox.send(&FromPage::Refresh(refresh.clone()));
        }
        self.notice_drawings();
        let (is_new, has_changed, is_partial) = {
            let mut page = self.stage.page.borrow_mut();
            if self.owes_answer {
                page::guarded(|| page.settle())?;
            }
            (page.is_new(), page.has_changed, page.is_partial())
        };
        if self.owes_answer && self.has_view && !is_new {
            self.owes_answer = false;
            self.is_urgent = false;
            let answer = FromPage::Handled {
                focus: self.take_focus(),
                handled: self.handled,
            };
            self.shared.outbox.send(&answer);
        }
        let is_whole = is_partial && self.time_for_rest(is_new).is_zero();
        // Something that moves all the time is always new.
        let is_endless = match has_changed {
            true => self.changing_since.elapsed() >= ENDLESS,
            false => is_new && self.animated_since.elapsed() >= ANIMATION,
        };
        let is_complete = !is_new && !is_partial;
        if !self.was_settled && (is_complete || is_endless) && self.is_settled() {
            self.was_settled = true;
            self.shared.outbox.send(&FromPage::Settled(self.heard));
        }
        if !is_new && !is_whole {
            return Ok(());
        }
        self.was_settled &= is_endless;
        let is_ready = self.is_ready();
        let is_due = if self.has_view {
            self.is_urgent || !self.waits_for_scripts() && self.last_view.elapsed() >= self.pause()
        } else {
            is_ready
        };
        let is_early = !is_ready && self.is_time_for_early_view();
        if !self.is_seen || !is_due && !is_early {
            return Ok(());
        }
        let start = Instant::now();
        let mut page = self.stage.page.borrow_mut();
        let can_be_part = self.has_view && !self.is_framed && !is_whole && is_ready;
        let (painting, scroll) = page.paint(self.ground, can_be_part)?;
        let is_part = painting.part.is_some();
        if is_early {
            // Many pages hide their text until their scripts have run.
            let has_words = has_words(&painting);
            self.has_early_view = Some(has_words);
            if !has_words {
                page.has_changed = true;
                page.close()?;
                return Ok(());
            }
        }
        let title = page.title();
        drop(page);
        let focus = self.take_focus();
        let page = self.stage.page.borrow();
        let view = View {
            title,
            painting,
            focus,
            scroll,
            handled: self.handled,
            scrolls: self.scrolls,
            extent: page.extent,
        };
        drop(page);
        self.shared.outbox.send(&FromPage::View(Box::new(view)));
        self.stage.page.borrow_mut().close()?;
        if !is_part {
            self.whole_time = start.elapsed();
        } else if !is_partial {
            self.partial_since = start;
        }
        // The next drawing is the first one with what scripts have done, so it does not have to wait.
        self.view_pause = match is_early {
            true => Duration::ZERO,
            false => VIEW_PAUSE.max(start.elapsed() * 3),
        };
        self.last_view = Instant::now();
        self.is_seen = false;
        self.is_urgent = false;
        self.owes_answer = false;
        self.has_view = true;
        Ok(())
    }
}

/// Whether a drawing has enough text to read.
fn has_words(painting: &Painting) -> bool {
    let grid = &painting.grid;
    let words = (0..grid.height()).flat_map(|row| {
        let text = grid.text_in(row, 0..grid.cols);
        let words = text.split_whitespace();
        0..words
            .filter(|word| word.contains(char::is_alphabetic))
            .count()
    });
    words.take(ENOUGH_WORDS).count() == ENOUGH_WORDS
}
