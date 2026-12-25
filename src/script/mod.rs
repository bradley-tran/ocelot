//! Runs a page with its scripts. This happens in a process of its own, which can do nothing but
//! talk to Ocelot. See [`crate::wire`] for what they say to each other.

mod document;
mod engine;
mod stream;
#[cfg(test)]
mod tests;

use std::io::{Read, Write};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use rquickjs::{Ctx, IntoJs, Result as JsResult, Value};
use url::Url;

use crate::cell_font::CELL_H;
use crate::dom::plain_text;
use crate::page;
use crate::wire::{
    self, Focus, FromPage, MOST_UNHEARD, More, SocketMessage, SocketNews, ToPage, View,
};
use document::{Document, Files, text_field};
use engine::{
    Delivered, Engine, Inbox, Outbox, Progress, Resources, Shared, answer_values, item_values,
    more_values, socket_values,
};

/// Scripts and layout both call themselves for each level of a page. Memory that they do not use
/// costs nothing.
pub const STACK: usize = 256 << 20;

/// The page is not drawn more often than this.
const VIEW_PAUSE: Duration = Duration::from_millis(50);
/// Animations get to move this often.
const FRAME_PAUSE: Duration = Duration::from_millis(60);
/// The first drawing waits this long for scripts, because most of them change a lot at the start.
const START_PATIENCE: Duration = Duration::from_secs(2);
/// A page that has done nothing for this long is done.
const QUIET: Duration = Duration::from_millis(100);
/// The same if it has timers that keep going off.
const QUIET_WITH_TIMERS: Duration = Duration::from_millis(800);

/// Runs a page until Ocelot closes it.
pub fn run(
    mut input: impl Read + Send + 'static,
    output: Box<dyn Write + Send>,
) -> Result<(), String> {
    let explain = |error: std::io::Error| format!("could not hear from Ocelot: {error}");
    let ToPage::Start(start) = wire::read(&mut input).map_err(explain)? else {
        return Err("Ocelot did not say which page to run".into());
    };
    let outbox = Arc::new(Outbox::new(output));
    let (sender, messages) = channel();
    let closing = outbox.clone();
    let listen = move || {
        while let Ok(message) = wire::read(&mut input) {
            if sender.send(message).is_err() {
                break;
            }
        }
        // This also stops a script that is running.
        closing.is_closed.store(true, Ordering::Relaxed);
    };
    thread::Builder::new().spawn(listen).map_err(explain)?;

    let base = Url::parse(&start.url).map_err(|error| error.to_string())?;
    let resources = Arc::new(Resources(outbox.clone()));
    let doc = page::guarded(|| {
        page::parse(
            &start.markup,
            start.cols,
            start.rows,
            Some(start.url.clone()),
            Some(resources),
            &start.hiding,
        )
    })?;
    let shared = Shared::new(
        Document::new(doc, start.markup.charset),
        base,
        outbox,
        Inbox::new(messages),
    );
    let shared = Rc::new(shared);
    Running {
        engine: Engine::new(shared.clone(), &start)?,
        shared,
        cols: start.cols,
        is_shown: true,
        is_seen: true,
        is_urgent: false,
        was_settled: false,
        has_view: false,
        handled: 0,
        last_view: Instant::now(),
        view_pause: VIEW_PAUSE,
        last_frame: Instant::now(),
        last_change: Instant::now(),
    }
    .run()
}

struct Running {
    engine: Engine,
    shared: Rc<Shared>,
    cols: usize,
    /// Whether the user is looking at this page.
    is_shown: bool,
    /// Whether Ocelot has shown the last view.
    is_seen: bool,
    /// Whether the user has just done something, so that they wait for the result.
    is_urgent: bool,
    was_settled: bool,
    has_view: bool,
    /// How many things that the user did have been handled.
    handled: u32,
    last_view: Instant,
    /// How long to wait between views, so that drawing leaves time for scripts.
    view_pause: Duration,
    last_frame: Instant,
    last_change: Instant,
}

/// No arguments for a function of the web's interfaces.
fn nothing<'js>(_: &Ctx<'js>) -> JsResult<Vec<Value<'js>>> {
    Ok(Vec::new())
}

fn one<T: for<'js> IntoJs<'js>>(
    value: T,
) -> impl for<'js> FnOnce(&Ctx<'js>) -> JsResult<Vec<Value<'js>>> {
    move |ctx| Ok(vec![value.into_js(ctx)?])
}

impl Running {
    fn run(mut self) -> Result<(), String> {
        self.call("start");
        while !self.shared.outbox.is_closed.load(Ordering::Relaxed) {
            let patience = self.patience();
            match self.shared.inbox.next(patience) {
                Ok(message) => {
                    self.handle(message);
                    // Some servers talk without a break, and the user wants to see what they say.
                    let start = Instant::now();
                    while start.elapsed() < VIEW_PAUSE
                        && let Ok(message) = self.shared.inbox.next(Duration::ZERO)
                    {
                        self.handle(message);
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

    /// When the next timer goes off, in milliseconds since the start.
    fn next_timer(&self) -> Option<Duration> {
        let time: f64 = self.engine.call("next_timer", nothing)?;
        let time = Duration::try_from_secs_f64(time / 1000.0).ok()?;
        Some(time.saturating_sub(self.shared.start.elapsed()))
    }

    /// How long there is nothing to do unless a message arrives.
    fn patience(&self) -> Duration {
        if !self.is_shown {
            return Duration::MAX;
        }
        let mut patience = self.next_timer().unwrap_or(Duration::MAX);
        if self.shared.wants_frame.get() {
            patience = patience.min(FRAME_PAUSE.saturating_sub(self.last_frame.elapsed()));
        }
        if self.is_seen && self.shared.page.borrow().has_changed {
            let pause = if self.has_view {
                self.view_pause.saturating_sub(self.last_view.elapsed())
            } else {
                Duration::from_millis(10)
            };
            patience = patience.min(pause);
        }
        if !self.was_settled {
            patience = patience.min(QUIET / 2);
        }
        patience
    }

    fn handle(&mut self, message: ToPage) {
        if message.is_input() {
            self.handled = self.handled.wrapping_add(1);
            // Ocelot waits for a view that says so, even if nothing else is new.
            self.shared.page.borrow_mut().has_changed = true;
        }
        match message {
            ToPage::Answer { id, result } => {
                let delivered = self.shared.answer(id, result);
                self.last_change = Instant::now();
                match delivered {
                    Delivered::Script(result) => {
                        self.engine
                            .call::<_, ()>("answered", |ctx| answer_values(ctx, id, result));
                    }
                    Delivered::Module => self.call("modules"),
                    Delivered::Part(url, is_good) => {
                        let mut page = self.shared.page.borrow_mut();
                        if let Err(error) = page::guarded(|| page.doc.handle_messages()) {
                            self.shared.report(error);
                        }
                        page.touch();
                        drop(page);
                        self.engine.call::<_, ()>("part", |ctx| {
                            Ok(vec![url.into_js(ctx)?, is_good.into_js(ctx)?])
                        });
                    }
                    Delivered::Nobody => {}
                }
                return;
            }
            ToPage::More { id, more } => {
                self.last_change = Instant::now();
                if self.shared.takes(id, &more) {
                    let tell = |more| {
                        self.engine
                            .call::<_, ()>("arriving", |ctx| more_values(ctx, id, more))
                    };
                    if tell(more).is_none() {
                        // Nobody should take an answer with a hole for a good one.
                        self.shared.cancel(id);
                        tell(More::Lost("there is no room for it".into()));
                    }
                }
                return;
            }
            ToPage::Socket { id, news } => {
                self.hear(id, news);
                return;
            }
            ToPage::Sent { id, bytes } => {
                self.engine.call::<_, ()>("sending", |ctx| {
                    Ok(vec![id.into_js(ctx)?, (bytes as f64).into_js(ctx)?])
                });
            }
            ToPage::Seen => {
                self.is_seen = true;
                return;
            }
            ToPage::Shown(is_shown) => {
                self.is_shown = is_shown;
                self.engine.call::<_, ()>("showPage", one(is_shown));
            }
            ToPage::Resize { cols, rows } => {
                self.cols = cols;
                self.shared.page.borrow_mut().resize(cols, rows);
                self.call("resized");
            }
            ToPage::Scroll(row) => {
                self.shared.page.borrow_mut().scroll = row as f64 * CELL_H;
                self.call("scrolled");
                return;
            }
            ToPage::Click(node) => {
                self.engine
                    .call::<_, ()>("click", one(node.as_u64() as f64));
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
            ToPage::Visit { entry, url } => {
                self.engine.call::<_, ()>("visit", |ctx| {
                    Ok(vec![entry.into_js(ctx)?, url.into_js(ctx)?])
                });
            }
            // These only answer questions, which have waited for them.
            ToPage::Start(_) | ToPage::Database(_) | ToPage::Cookies(_) | ToPage::Reply(_) => {
                return;
            }
        }
        self.is_urgent = true;
        self.was_settled = false;
    }

    /// Tells scripts what has happened to a connection, and the server's side that there is room for
    /// more once they have dealt with it.
    fn hear(&mut self, id: u32, news: SocketNews) {
        let tell = |news| {
            self.engine
                .call::<_, ()>("hear", |ctx| socket_values(ctx, id, news));
        };
        let lines = &self.shared.lines;
        let SocketNews::Message(message) = news else {
            if !matches!(news, SocketNews::Open(_) | SocketNews::Sent(_)) {
                lines.borrow_mut().remove(&id);
            }
            return tell(news);
        };
        let weight = message.weight();
        let stream = lines
            .borrow_mut()
            .get_mut(&id)
            .and_then(|line| line.stream.take());
        match (stream, message) {
            (Some(mut stream), SocketMessage::Bytes(bytes)) => {
                for item in stream.read(&bytes) {
                    self.engine
                        .call::<_, ()>("hear", |ctx| item_values(ctx, id, item));
                }
                if stream.is_too_long() {
                    let goodbye = None;
                    self.shared.outbox.send(&FromPage::HangUp { id, goodbye });
                    lines.borrow_mut().remove(&id);
                    return tell(SocketNews::Refused("a message is too long".into()));
                }
                // The page may have closed the connection by now.
                if let Some(line) = lines.borrow_mut().get_mut(&id) {
                    line.stream = Some(stream);
                }
            }
            (_, message) => tell(SocketNews::Message(message)),
        }
        if let Some(line) = lines.borrow_mut().get_mut(&id) {
            line.heard += weight;
            // There is no need to do this for each small message.
            if line.heard >= MOST_UNHEARD / 4 {
                let bytes = std::mem::take(&mut line.heard);
                self.shared.outbox.send(&FromPage::Heard { id, bytes });
            }
        }
    }

    /// Does what is due.
    fn work(&mut self) -> Result<(), String> {
        if self.next_timer().is_some_and(|wait| wait.is_zero()) {
            self.call("run_timer");
        }
        if self.shared.page.borrow().needs_sweep() {
            self.call("startSweep");
            self.engine.collect_garbage();
            self.call("endSweep");
        }
        let has_changed = self.shared.page.borrow().has_changed;
        if has_changed {
            self.last_change = Instant::now();
            let is_watching = self.engine.call::<_, bool>("isWatching", nothing);
            if is_watching == Some(true) {
                self.shared.wants_frame.set(true);
            }
        }
        if self.shared.wants_frame.get()
            && (self.is_urgent || self.last_frame.elapsed() >= FRAME_PAUSE)
        {
            self.shared.wants_frame.set(false);
            self.last_frame = Instant::now();
            self.call("frame");
        }
        self.show()
    }

    /// Whether enough of the page is there to show it for the first time.
    fn is_ready(&self) -> bool {
        self.shared.page.borrow().has_styles()
            && (self.shared.progress.get() >= Progress::Read
                || self.shared.start.elapsed() >= START_PATIENCE)
    }

    /// Whether the page has loaded and stopped changing.
    fn is_settled(&self) -> bool {
        if self.shared.progress.get() < Progress::Loaded || self.shared.is_waiting() {
            return false;
        }
        let next = self.next_timer().unwrap_or(Duration::MAX);
        let is_busy = self.shared.wants_frame.get() || next < Duration::from_millis(400);
        let quiet = if is_busy { QUIET_WITH_TIMERS } else { QUIET };
        self.last_change.elapsed() >= quiet
    }

    /// Sends a drawing of the page if there is something new to see.
    fn show(&mut self) -> Result<(), String> {
        if !self.shared.page.borrow().has_changed {
            if !self.was_settled && self.is_settled() {
                self.was_settled = true;
                self.shared.outbox.send(&FromPage::Settled);
            }
            return Ok(());
        }
        self.was_settled = false;
        let is_due = if self.has_view {
            self.is_urgent || self.last_view.elapsed() >= self.view_pause
        } else {
            self.is_ready()
        };
        if !self.is_seen || !is_due {
            return Ok(());
        }
        let start = Instant::now();
        let mut page = self.shared.page.borrow_mut();
        let painting = page.paint(self.cols)?;
        let title = page.doc.find_title_node().map(plain_text);
        let focus = self.shared.focus.take();
        let scroll = std::mem::take(&mut page.has_scrolled).then_some(page.scroll);
        let view = View {
            title: title.unwrap_or_default(),
            painting,
            focus: focus.map_or(Focus::Same, |id| {
                text_field(&page, id).map_or(Focus::Nothing, Focus::Field)
            }),
            scroll: scroll.map(|scroll| (scroll / CELL_H).round() as usize),
            handled: self.handled,
        };
        drop(page);
        self.shared.outbox.send(&FromPage::View(Box::new(view)));
        self.view_pause = VIEW_PAUSE.max(start.elapsed() * 3);
        self.last_view = Instant::now();
        self.is_seen = false;
        self.is_urgent = false;
        self.has_view = true;
        Ok(())
    }
}
