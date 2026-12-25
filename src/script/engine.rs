//! Runs JavaScript.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use blitz_traits::net::{Body, Bytes, NetHandler, NetProvider, Request};
use encoding_rs::{DecoderResult, Encoding, UTF_8};
use rquickjs::context::EvalOptions;
use rquickjs::function::Rest;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{
    Array, ArrayBuffer, CatchResultExt, Context, Ctx, Error, Exception, FromJs, Function, IntoJs,
    Module, Object, Persistent, Result, Runtime, TypedArray, Value,
};
use url::Url;

use super::document::{Document, Id, Text, define};
use super::stream::{Item, Stream};
use crate::charset::{self, Charset};
use crate::net::{decode_data, for_layout};
use crate::page::guarded;
use crate::wire::{
    self, Answer, Change, Connect, Content, Credentials, DATABASE_LIMIT, DatabaseReply,
    DatabaseWish, Fetch, FromPage, Goodbye, Kind, Listen, MAX_SENT, MOST_UNREAD, MOST_UNSENT, More,
    Purpose, Refusal, Reuse, SocketMessage, SocketNews, Start, Store, ToPage,
};

/// The web's interfaces, which are one program in several files.
const WEB: &str = concat!(
    "(host) => { 'use strict';\n",
    include_str!("web/base.js"),
    include_str!("web/events.js"),
    include_str!("web/nodes.js"),
    include_str!("web/elements.js"),
    include_str!("web/styles.js"),
    include_str!("web/network.js"),
    include_str!("web/window.js"),
    include_str!("web/database.js"),
    include_str!("web/language.js"),
    include_str!("web/running.js"),
    "\n}"
);

/// How long a script may keep the page busy without a break.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });
/// How much memory the scripts of a page may use.
const MEMORY: usize = 1 << 30;
/// How deep scripts can call themselves. Layout needs the rest of [`super::STACK`].
const STACK: usize = 16 << 20;

/// Sends messages to Ocelot, and remembers who is waiting for which answer.
pub struct Outbox {
    out: Mutex<Box<dyn Write + Send>>,
    waiting: Mutex<HashMap<u32, Waiting>>,
    /// The stylesheets and images that the page has asked for, and how that went.
    parts: Mutex<HashMap<String, Option<bool>>>,
    last: AtomicU32,
    /// Whether Ocelot no longer listens, so that the page has to end.
    pub is_closed: AtomicBool,
}

enum Waiting {
    Resource(Box<dyn NetHandler>, String),
    Module(String),
    Script,
}

/// What an answer was for.
pub enum Delivered {
    /// A script asked for it.
    Script(std::result::Result<Answer, String>),
    Module,
    /// The layout asked for this address. Says whether it is of any use.
    Part(String, bool),
    Nobody,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Outbox {
    pub fn new(out: Box<dyn Write + Send>) -> Self {
        Self {
            out: Mutex::new(out),
            waiting: Mutex::default(),
            parts: Mutex::default(),
            last: AtomicU32::new(0),
            is_closed: AtomicBool::new(false),
        }
    }

    pub fn send(&self, message: &FromPage) {
        if wire::write(&mut *lock(&self.out), message).is_err() {
            self.is_closed.store(true, Ordering::Relaxed);
        }
    }

    fn next_id(&self) -> u32 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn fetch(&self, waiting: Waiting, mut fetch: Fetch) -> u32 {
        fetch.id = self.next_id();
        let id = fetch.id;
        lock(&self.waiting).insert(id, waiting);
        self.send(&FromPage::Fetch(fetch));
        id
    }
}

/// Gets stylesheets and images for the layout.
pub struct Resources(pub Arc<Outbox>);

impl NetProvider for Resources {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let address = request.url.clone();
        let url = address.to_string();
        let Some(fetch) = for_layout(request) else {
            return handler.error(url, "fonts are of no use here".into());
        };
        if address.scheme() == "data" {
            let data = decode_data(&address);
            lock(&self.0.parts).insert(url.clone(), Some(data.is_ok()));
            match data {
                Ok((_, body)) => handler.bytes(url, body.into()),
                Err(error) => handler.error(url, error),
            }
            return;
        }
        lock(&self.0.parts).insert(url.clone(), None);
        self.0.fetch(Waiting::Resource(handler, url), fetch);
    }
}

/// Messages from Ocelot. A script can wait for a certain one, and the others are kept until then.
pub struct Inbox {
    messages: Receiver<ToPage>,
    kept: RefCell<VecDeque<ToPage>>,
}

impl Inbox {
    pub fn new(messages: Receiver<ToPage>) -> Self {
        Self {
            messages,
            kept: RefCell::default(),
        }
    }

    /// The next message, if one arrives in time.
    pub fn next(&self, patience: Duration) -> std::result::Result<ToPage, RecvTimeoutError> {
        let kept = self.kept.borrow_mut().pop_front();
        kept.map_or_else(|| self.messages.recv_timeout(patience), Ok)
    }

    fn wait<T>(&self, pick: impl Fn(ToPage) -> std::result::Result<T, ToPage>) -> Option<T> {
        let mut found = None;
        for message in self.kept.take() {
            let other = if found.is_none() {
                match pick(message) {
                    Ok(wanted) => {
                        found = Some(wanted);
                        continue;
                    }
                    Err(other) => other,
                }
            } else {
                message
            };
            self.kept.borrow_mut().push_back(other);
        }
        while found.is_none() {
            match pick(self.messages.recv().ok()?) {
                Ok(wanted) => found = Some(wanted),
                Err(other) => self.kept.borrow_mut().push_back(other),
            }
        }
        found
    }
}

/// What the scripts of a page share with the rest of its process.
pub struct Shared {
    pub page: RefCell<Document>,
    pub outbox: Arc<Outbox>,
    pub inbox: Inbox,
    /// When the script that is running has to be done.
    deadline: Cell<Option<Instant>>,
    was_stopped: Cell<bool>,
    modules: RefCell<HashMap<String, Source>>,
    /// Short names for modules, from the page's import maps.
    imports: RefCell<Vec<(String, String)>>,
    base: RefCell<Url>,
    /// The field that the page wants the user to type in, or zero for none, if that is new.
    pub focus: Cell<Option<u64>>,
    /// Whether scripts want to do something before the page is drawn again.
    pub wants_frame: Cell<bool>,
    pub progress: Cell<Progress>,
    /// The connections that stay open, by their number.
    pub lines: RefCell<HashMap<u32, Line>>,
    /// The answers that scripts get in parts, by the number of the request.
    arriving: RefCell<HashMap<u32, Arriving>>,
    /// Functions that the page's process calls, by name.
    web: RefCell<Option<Persistent<Object<'static>>>>,
    pub start: Instant,
}

/// The page's side of a connection that stays open.
#[derive(Default)]
pub struct Line {
    /// How many bytes of messages have been handled since Ocelot was last told.
    pub heard: usize,
    /// The unfinished message, if only the server can talk.
    pub stream: Option<Stream>,
}

/// An answer of which only a part has arrived.
struct Arriving {
    /// How many bytes no script has taken yet.
    unread: usize,
    /// How many bytes scripts have taken since Ocelot was last told.
    taken: usize,
    /// Whether scripts can no longer get at it.
    is_let_go: bool,
    /// When something of it last arrived.
    last: Instant,
}

/// How far the page has come with its scripts.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Progress {
    Starting,
    /// All scripts that belong to the page from the start have run.
    Read,
    Loaded,
}

enum Source {
    Coming,
    Here(std::result::Result<String, String>),
}

impl Shared {
    pub fn new(page: Document, base: Url, outbox: Arc<Outbox>, inbox: Inbox) -> Self {
        Self {
            page: RefCell::new(page),
            outbox,
            inbox,
            deadline: Cell::new(None),
            was_stopped: Cell::new(false),
            modules: RefCell::default(),
            imports: RefCell::default(),
            base: RefCell::new(base),
            focus: Cell::new(None),
            wants_frame: Cell::new(false),
            progress: Cell::new(Progress::Starting),
            lines: RefCell::default(),
            arriving: RefCell::default(),
            web: RefCell::new(None),
            start: Instant::now(),
        }
    }

    pub fn report(&self, message: String) {
        self.outbox.send(&FromPage::Report(message));
    }

    /// One of the functions that the web's interfaces have for the page's process.
    fn web_function<'js>(&self, ctx: &Ctx<'js>, name: &str) -> Option<Function<'js>> {
        let web = self.web.borrow().clone()?.restore(ctx).ok()?;
        web.get(name).ok()
    }

    /// Whether the page waits for answers. One that has a longer break may never end.
    pub fn is_waiting(&self) -> bool {
        const BREAK: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 10_000 });
        let is_coming = |arriving: &Arriving| arriving.last.elapsed() < BREAK;
        !lock(&self.outbox.waiting).is_empty() || self.arriving.borrow().values().any(is_coming)
    }

    /// Notes down that more of an answer is here. Says whether a script still wants it.
    pub fn takes(&self, id: u32, more: &More) -> bool {
        let mut all = self.arriving.borrow_mut();
        let Some(arriving) = all.get_mut(&id) else {
            return false;
        };
        let is_wanted = !arriving.is_let_go;
        let More::Part(part) = more else {
            all.remove(&id);
            return is_wanted;
        };
        arriving.last = Instant::now();
        arriving.unread += part.len();
        let is_too_much = arriving.unread >= MOST_UNREAD;
        drop(all);
        if !is_wanted && is_too_much {
            self.cancel(id);
        }
        is_wanted
    }

    /// Scripts can no longer get at the rest of an answer. Ocelot can still keep it if it is short.
    fn let_go(&self, id: u32) {
        let mut all = self.arriving.borrow_mut();
        let Some(arriving) = all.get_mut(&id) else {
            return;
        };
        arriving.is_let_go = true;
        let is_too_much = arriving.unread >= MOST_UNREAD;
        drop(all);
        if is_too_much {
            self.cancel(id);
        }
    }

    pub fn cancel(&self, id: u32) {
        let was_waiting = lock(&self.outbox.waiting).remove(&id).is_some();
        let was_arriving = self.arriving.borrow_mut().remove(&id).is_some();
        if was_waiting || was_arriving {
            self.outbox.send(&FromPage::Cancel(id));
        }
    }

    /// Lets servers send more of the answers that scripts have read.
    pub fn tell_taken(&self) {
        for (id, arriving) in self.arriving.borrow_mut().iter_mut() {
            // There is no need to do this for each small part.
            if arriving.taken >= MOST_UNREAD / 4 {
                let (id, bytes) = (*id, std::mem::take(&mut arriving.taken));
                self.outbox.send(&FromPage::Heard { id, bytes });
            }
        }
    }

    /// Hands out an answer.
    pub fn answer(&self, id: u32, result: std::result::Result<Answer, String>) -> Delivered {
        let Some(waiting) = lock(&self.outbox.waiting).remove(&id) else {
            return Delivered::Nobody;
        };
        let refuse_problems = |answer: Answer| {
            if (200..300).contains(&answer.status) {
                Ok(answer)
            } else {
                Err(format!("the server answered {}", answer.status))
            }
        };
        match waiting {
            Waiting::Script => {
                if result.as_ref().is_ok_and(|answer| !answer.is_whole) {
                    let arriving = Arriving {
                        unread: 0,
                        taken: 0,
                        is_let_go: false,
                        last: Instant::now(),
                    };
                    self.arriving.borrow_mut().insert(id, arriving);
                }
                Delivered::Script(result)
            }
            Waiting::Resource(handler, url) => {
                let result = result.and_then(refuse_problems);
                let is_good = result.is_ok();
                lock(&self.outbox.parts).insert(url.clone(), Some(is_good));
                match result {
                    Ok(answer) => {
                        let charset = self.page.borrow().charset;
                        handler.bytes(answer.url.clone(), usable_part(answer, charset));
                    }
                    Err(error) => handler.error(url.clone(), error),
                }
                Delivered::Part(url, is_good)
            }
            Waiting::Module(name) => {
                let source = result.and_then(refuse_problems).map(|answer| {
                    let code = String::from_utf8_lossy(&answer.body).into_owned();
                    // Scripts ask for one module after the other, so get the next ones already.
                    for import in imported(&code) {
                        if let Some(url) = self.resolve(&answer.url, import) {
                            self.load_module(&url);
                        }
                    }
                    code
                });
                let mut modules = self.modules.borrow_mut();
                modules.insert(name, Source::Here(source));
                Delivered::Module
            }
        }
    }

    /// Starts to load a module, unless that was done before.
    fn load_module(&self, url: &str) {
        let mut modules = self.modules.borrow_mut();
        if modules.contains_key(url) {
            return;
        }
        if let Ok(data) = Url::parse(url)
            && data.scheme() == "data"
        {
            let code = decode_data(&data);
            let code = code.map(|(_, code)| String::from_utf8_lossy(&code).into_owned());
            modules.insert(url.to_owned(), Source::Here(code));
            return;
        }
        modules.insert(url.to_owned(), Source::Coming);
        let fetch = Fetch {
            id: 0,
            is_watched: false,
            in_parts: false,
            method: "GET".into(),
            url: url.to_owned(),
            headers: Vec::new(),
            body: Vec::new(),
            purpose: Purpose::Data,
            kind: Kind::Script,
            credentials: Credentials::SameOrigin,
            reuse: Reuse::Allowed,
        };
        self.outbox.fetch(Waiting::Module(url.to_owned()), fetch);
    }

    /// The code of a module. Waits for it if it has not arrived.
    fn module(&self, url: &str) -> std::result::Result<String, String> {
        self.load_module(url);
        loop {
            if let Some(Source::Here(code)) = self.modules.borrow().get(url) {
                return code.clone();
            }
            let is_module = |id: &u32| {
                let waiting = lock(&self.outbox.waiting);
                matches!(waiting.get(id), Some(Waiting::Module(_)))
            };
            let answer = self.wait(|message| match message {
                ToPage::Answer { id, result } if is_module(&id) => Ok((id, result)),
                other => Err(other),
            });
            let (id, result) = answer.ok_or("the page was closed")?;
            self.answer(id, result);
        }
    }

    /// Whether the code of a module and everything that it imports has arrived.
    fn is_ready(&self, url: &str) -> bool {
        let modules = self.modules.borrow();
        let mut seen = vec![url.to_owned()];
        let mut at = 0;
        while let Some(url) = seen.get(at).cloned() {
            at += 1;
            match modules.get(&url) {
                Some(Source::Here(Ok(code))) => {
                    for import in imported(code).filter_map(|import| self.resolve(&url, import)) {
                        if !seen.contains(&import) {
                            seen.push(import);
                        }
                    }
                }
                Some(Source::Here(Err(_))) => {}
                Some(Source::Coming) | None => return false,
            }
        }
        true
    }

    /// Waits for a message, without counting the time against the script that is running.
    fn wait<T>(&self, pick: impl Fn(ToPage) -> std::result::Result<T, ToPage>) -> Option<T> {
        let start = Instant::now();
        let found = self.inbox.wait(pick);
        let deadline = self.deadline.get();
        self.deadline
            .set(deadline.map(|time| time + start.elapsed()));
        found
    }

    /// Gives nothing if the page is about to be closed.
    fn database(&self, wish: DatabaseWish) -> Option<DatabaseReply> {
        self.outbox.send(&FromPage::Database(wish));
        self.wait(|message| match message {
            ToPage::Database(reply) => Ok(reply),
            other => Err(other),
        })
    }

    /// Why a database could not be changed, for `web/database.js`.
    fn change_database(&self, wish: DatabaseWish) -> Option<String> {
        match self.database(wish) {
            Some(DatabaseReply::Done(Ok(()))) => None,
            Some(DatabaseReply::Done(Err(refusal))) => Some(match refusal {
                Refusal::Full => "full".into(),
                Refusal::Outdated => "outdated".into(),
                Refusal::Broken(problem) => problem,
            }),
            _ => Some("the page was closed".into()),
        }
    }

    /// The address of a module that is imported by the script at the given address.
    fn resolve(&self, base: &str, name: &str) -> Option<String> {
        let url = if name.starts_with("./") || name.starts_with("../") || name.starts_with('/') {
            Url::parse(base).ok()?.join(name).ok()?.to_string()
        } else {
            Url::parse(name).map_or_else(|_| name.to_owned(), String::from)
        };
        // The longest name wins. One that ends with a slash stands for everything below it.
        let imports = self.imports.borrow();
        let matches = imports.iter().filter(|(name, _)| {
            url == *name || (name.ends_with('/') && url.starts_with(name.as_str()))
        });
        let mapped = matches.max_by_key(|(name, _)| name.len());
        let url = match mapped {
            Some((name, target)) => format!("{target}{}", &url[name.len()..]),
            None => url,
        };
        Url::parse(&url).ok().map(String::from)
    }
}

/// The content of a stylesheet or image. Blitz takes all of a page's own elements for undefined,
/// and many pages hide them until they are defined.
fn usable_part(answer: Answer, page: Charset) -> Bytes {
    let kind = answer.content_type();
    if !kind.starts_with("text/css") {
        return answer.body.into();
    }
    let css = charset::convert_style(&answer.body, kind, page);
    match std::str::from_utf8(&css) {
        Ok(css) if css.contains(":defined") => css.replace(":defined", ":is(*)").into(),
        _ => css.into_owned().into(),
    }
}

/// The names that a module imports, as far as a quick look can tell.
fn imported(code: &str) -> impl Iterator<Item = &str> {
    let after = |word: &'static str| {
        code.match_indices(word).filter_map(move |(at, _)| {
            let rest = code[at + word.len()..].trim_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let name = rest[1..].split(quote).next()?;
            (!name.is_empty() && name.len() < 500 && !name.contains(char::is_whitespace))
                .then_some(name)
        })
    };
    after("from").chain(after("import"))
}

struct Modules(Rc<Shared>);

impl Resolver for Modules {
    fn resolve<'js>(
        &mut self,
        _: &Ctx<'js>,
        base: &str,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> Result<String> {
        let page = self.0.base.borrow();
        let base = if Url::parse(base).is_ok() {
            base
        } else {
            page.as_str()
        };
        self.0
            .resolve(base, name)
            .ok_or_else(|| Error::new_resolving(base, name))
    }
}

impl Loader for Modules {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js, Declared>> {
        let code = self
            .0
            .module(name)
            .map_err(|error| Error::new_loading_message(name, error))?;
        let kind = attributes.and_then(|attributes| attributes.get_type().ok().flatten());
        let code = match kind.as_deref() {
            Some("json") => format!("export default {code};"),
            Some("css") => {
                let css = ctx.json_stringify(code)?.map(|css| css.to_string());
                let css = css.transpose()?.unwrap_or_default();
                format!("const s = new CSSStyleSheet(); s.replaceSync({css}); export default s;")
            }
            _ => code,
        };
        let module = Module::declare(ctx.clone(), name, code)?;
        module.meta()?.set("url", name)?;
        Ok(module)
    }
}

pub struct Engine {
    shared: Rc<Shared>,
    context: Context,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // QuickJS insists that nothing outside of it holds on to an object at the end.
        self.shared.web.take();
    }
}

impl Engine {
    pub fn new(shared: Rc<Shared>, page: &Start) -> std::result::Result<Self, String> {
        let explain = |error: Error| format!("could not start JavaScript: {error}");
        let runtime = Runtime::new().map_err(explain)?;
        runtime.set_memory_limit(MEMORY);
        runtime.set_max_stack_size(STACK);
        runtime.set_loader(Modules(shared.clone()), Modules(shared.clone()));
        let watched = shared.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let is_late = watched
                .deadline
                .get()
                .is_some_and(|deadline| Instant::now() > deadline);
            if is_late {
                watched.was_stopped.set(true);
            }
            is_late || watched.outbox.is_closed.load(Ordering::Relaxed)
        })));
        let watched = shared.clone();
        runtime.set_host_promise_rejection_tracker(Some(Box::new(
            move |ctx, promise, reason, is_handled| {
                if let Some(tell) = watched.web_function(&ctx, "rejected") {
                    let _ = tell.call::<_, ()>((promise, reason, is_handled));
                }
            },
        )));
        let context = Context::full(&runtime).map_err(explain)?;
        let engine = Self { shared, context };
        engine.context.with(|ctx| {
            let web = define_host(&ctx, &engine.shared, page).and_then(|host| {
                let start: Function = eval(&ctx, WEB, "ocelot")?;
                start.call::<_, Object>((host,))
            });
            let web = web.catch(&ctx).map_err(|error| error.to_string())?;
            let web = Persistent::save(&ctx, web);
            engine.shared.web.replace(Some(web));
            Ok::<_, String>(())
        })?;
        Ok(engine)
    }

    pub fn collect_garbage(&self) {
        self.context.runtime().run_gc();
    }

    /// Calls one of the functions that the web's interfaces have for the page's process.
    pub fn call<A, R>(&self, name: &str, args: A) -> Option<R>
    where
        A: for<'js> FnOnce(&Ctx<'js>) -> Result<Vec<Value<'js>>>,
        R: for<'js> FromJs<'js>,
    {
        let shared = &self.shared;
        shared.deadline.set(Some(Instant::now() + PATIENCE));
        shared.was_stopped.set(false);
        let work = |ctx: Ctx| {
            let function = shared.web_function(&ctx, name).ok_or(Error::Unknown)?;
            let result = (|| {
                let mut list = rquickjs::function::Args::new_unsized(ctx.clone());
                for arg in args(&ctx)? {
                    list.push_arg(arg)?;
                }
                function.call_arg::<R>(list)
            })();
            let result = result.catch(&ctx).map_err(|error| error.to_string());
            run_jobs(&ctx, shared);
            Ok::<_, Error>(result)
        };
        let result = guarded(|| self.context.with(work));
        shared.deadline.set(None);
        if shared.was_stopped.take() {
            shared.report("A script ran for too long and was stopped".into());
            self.context.with(|ctx| {
                if let Some(stopped) = shared.web_function(&ctx, "stopped") {
                    let _ = stopped.call::<_, ()>(());
                }
            });
        }
        let problem = match result {
            Ok(Ok(Ok(result))) => return Some(result),
            Ok(Ok(Err(error))) | Err(error) => error,
            Ok(Err(error)) => error.to_string(),
        };
        shared.report(format!("{name}: {problem}"));
        None
    }
}

/// Runs what scripts have put off until they are done, such as the parts after an `await`.
fn run_jobs(ctx: &Ctx, shared: &Shared) {
    while let Err(error) = ctx.drain_jobs() {
        if shared.was_stopped.get() || shared.outbox.is_closed.load(Ordering::Relaxed) {
            break;
        }
        if let Some(tell) = shared.web_function(ctx, "failed") {
            let _ = error
                .into_value(ctx)
                .and_then(|error| tell.call::<_, ()>((error,)));
        }
    }
}

fn eval<'js, T: FromJs<'js>>(ctx: &Ctx<'js>, code: &str, name: &str) -> Result<T> {
    let mut options = EvalOptions::default();
    options.strict = false;
    options.filename = Some(name.to_owned());
    ctx.eval_with_options(code, options)
}

fn throw(ctx: &Ctx, message: &str) -> Error {
    Exception::throw_type(ctx, message)
}

/// Everything that scripts' interfaces need from the rest of the page's process.
fn define_host<'js>(ctx: &Ctx<'js>, shared: &Rc<Shared>, page: &Start) -> Result<Object<'js>> {
    let host = Object::new(ctx.clone())?;
    define(ctx, &host, shared)?;
    let flat = |pairs: &[(String, String)]| {
        let pairs = pairs.iter().flat_map(|(name, value)| [name, value]);
        pairs.cloned().collect::<Vec<_>>()
    };
    host.set("url", &page.url)?;
    host.set("charset", page.markup.charset.name())?;
    host.set("referrer", &page.referrer)?;
    host.set("user_agent", &page.user_agent)?;
    host.set("time_zone", &page.time_zone)?;
    host.set("local", flat(&page.local))?;
    host.set("session", flat(&page.session))?;
    host.set("shows_log", page.shows_log)?;
    host.set("database_limit", DATABASE_LIMIT)?;

    macro_rules! steps {
        ($($name:ident = |$it:ident $(, $arg:ident: $kind:ty)*| $body:expr;)*) => {
            $({
                let shared = shared.clone();
                let step = move |$($arg: $kind),*| {
                    let $it = &*shared;
                    $body
                };
                host.set(stringify!($name), Function::new(ctx.clone(), step)?)?;
            })*
        };
    }
    steps! {
        report = |it, message: Text| it.report(message.0);
        now = |it| it.start.elapsed().as_secs_f64() * 1000.0;
        cookies = |it| {
            it.outbox.send(&FromPage::Cookies);
            it.wait(|message| match message {
                ToPage::Cookies(cookies) => Ok(cookies),
                other => Err(other),
            })
            .unwrap_or_default()
        };
        delete_database = |it, name: Text| it.change_database(DatabaseWish::Delete(name.0));
        leave_databases = |it| it.change_database(DatabaseWish::Leave);
        database_names = |it| match it.database(DatabaseWish::Names) {
            Some(DatabaseReply::Names(names)) => names,
            _ => Vec::new(),
        };
        database_size = |it| match it.database(DatabaseWish::Size) {
            Some(DatabaseReply::Size(size)) => size as f64,
            _ => 0.0,
        };
        set_cookie = |it, cookie: Text| it.outbox.send(&FromPage::SetCookie(cookie.0));
        store = |it, is_lasting: bool, key: Option<Text>, value: Option<Text>| {
            it.outbox.send(&FromPage::Store(Store {
                is_lasting,
                key: key.map(|key| key.0),
                value: value.map(|value| value.0),
            }));
        };
        say = |it, message: Text| it.outbox.send(&FromPage::Say(message.0));
        ask = |it, question: Text, suggestion: Option<Text>| {
            it.outbox.send(&FromPage::Ask {
                question: question.0,
                suggestion: suggestion.map(|text| text.0),
            });
            it.wait(|message| match message {
                ToPage::Reply(reply) => Ok(reply),
                other => Err(other),
            })
            .flatten()
        };
        open = |it, url: Text, is_replacement: bool| {
            it.outbox.send(&FromPage::Open(wire::Open {
                url: url.0,
                form: None,
                is_replacement,
            }));
        };
        send_form = |it, address: Text, form: Id, button: Id| {
            let request = it.page.borrow().submission(&address.0, form, button);
            let Some(request) = request else {
                return;
            };
            let body: Vec<u8> = match request.body {
                Body::Bytes(body) => body.into(),
                _ => Vec::new(),
            };
            if body.len() > MAX_SENT {
                let problem = "This form is too large to send".into();
                return it.outbox.send(&FromPage::Say(problem));
            }
            it.outbox.send(&FromPage::Open(wire::Open {
                url: request.url.into(),
                form: request.content_type.map(|kind| (kind, body)),
                is_replacement: false,
            }));
        };
        pick_file = |it, field: Id| {
            let wish = it.page.borrow().file_wish(field);
            if let Some(wish) = wish {
                it.outbox.send(&FromPage::Pick(wish));
            }
        };
        add_entry = |it, entry: u32, url: Text, is_replacement: bool| {
            if let Ok(url) = Url::parse(&url.0) {
                *it.base.borrow_mut() = url;
            }
            let url = url.0;
            it.outbox.send(&FromPage::Entry { entry, url, is_replacement });
        };
        go = |it, steps: i32| it.outbox.send(&FromPage::Go(steps));
        set_base = |it, url: Text| {
            if let Ok(url) = Url::parse(&url.0) {
                *it.base.borrow_mut() = url;
            }
        };
        focus = |it, id: f64| it.focus.set(Some(id as u64));
        want_frame = |it| it.wants_frame.set(true);
        advance = |it, progress: Text| it.progress.set(match progress.0.as_str() {
            "loaded" => Progress::Loaded,
            _ => Progress::Read,
        });
        // 0 if it was never asked for, 1 if it is on its way, 2 if it is here and 3 if it failed.
        part_state = |it, url: Text| match lock(&it.outbox.parts).get(&url.0) {
            None => 0,
            Some(None) => 1,
            Some(Some(true)) => 2,
            Some(Some(false)) => 3,
        };

        cancel = |it, id: u32| it.cancel(id);
        // A script has read this much of an answer that is still arriving.
        taken = |it, id: u32, bytes: usize| {
            if let Some(arriving) = it.arriving.borrow_mut().get_mut(&id) {
                arriving.taken += bytes;
                arriving.unread = arriving.unread.saturating_sub(bytes);
            }
        };
        let_go = |it, id: u32| it.let_go(id);
        connect = |it, url: Text, protocols: Vec<Text>| {
            let id = it.outbox.next_id();
            it.lines.borrow_mut().insert(id, Line::default());
            let protocols = protocols.into_iter().map(|protocol| protocol.0).collect();
            it.outbox.send(&FromPage::Connect(Connect { id, url: url.0, protocols }));
            id
        };
        tune_in = |it, url: Text, credentials: bool, last: Text| {
            let id = it.outbox.next_id();
            let stream = Some(Stream::after(last.0.clone()));
            it.lines.borrow_mut().insert(id, Line { heard: 0, stream });
            it.outbox.send(&FromPage::Listen(Listen {
                id,
                url: url.0,
                credentials: if credentials { Credentials::Always } else { Credentials::SameOrigin },
                last: last.0,
            }));
            id
        };
        // Tells the server why, or ends the connection at once if there is nothing to tell.
        hang_up = |it, id: u32, goodbye: bool, code: Option<u16>, reason: Text| {
            if !goodbye {
                it.lines.borrow_mut().remove(&id);
            }
            let goodbye = goodbye.then_some(Goodbye { code, reason: reason.0 });
            it.outbox.send(&FromPage::HangUp { id, goodbye });
        };
        map_import = |it, name: Text, target: Text| {
            it.imports.borrow_mut().push((name.0, target.0));
        };
        load_module = |it, url: Text| it.load_module(&url.0);
        is_ready = |it, url: Text| it.is_ready(&url.0);
        // Loads what a module inside the page imports.
        load_imports = |it, code: Text| {
            let base = it.base.borrow().to_string();
            let urls = imported(&code.0).filter_map(|name| it.resolve(&base, name));
            let urls: Vec<_> = urls.collect();
            for url in &urls {
                it.load_module(url);
            }
            urls
        };

        parse_url = |_it, url: Text, base: Text| parse_url(&url.0, &base.0, UTF_8);
        // The same for an address in the page itself.
        parse_link = |it, url: Text, base: Text| {
            parse_url(&url.0, &base.0, it.page.borrow().charset)
        };
        change_url = |_it, url: Text, part: Text, value: Text| {
            let mut url = Url::parse(&url.0).ok()?;
            // Browsers ignore values that do not fit.
            let _ = change_url(&mut url, &part.0, &value.0);
            Some(url_parts(&url))
        };
    }

    // The rest needs the engine itself.
    let set = |name: &str, step: Function<'js>| host.set(name, step);
    let it = shared.clone();
    set(
        "fetch",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let wanted = wanted(&ctx, args.0)?;
            Ok::<_, Error>(it.outbox.fetch(Waiting::Script, wanted))
        })?,
    )?;
    let it = shared.clone();
    // Sends a text or bytes through a connection, where this much is waiting already. Gives its
    // size, or nothing if that is too much.
    set(
        "transmit",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, id: u32, data: Value<'js>, unsent: f64| {
                let message = if data.is_string() {
                    SocketMessage::Text(Text::from_js(&ctx, data)?.0)
                } else {
                    SocketMessage::Bytes(bytes_of(&TypedArray::from_js(&ctx, data)?))
                };
                let size = message.len();
                if size as f64 + unsent > MOST_UNSENT as f64 {
                    return Ok(None);
                }
                it.outbox.send(&FromPage::Transmit { id, message });
                Ok::<_, Error>(Some(size as f64))
            },
        )?,
    )?;
    let it = shared.clone();
    // What is new in a database: first whether that is everything, and then the name and the content
    // of each change after each other. Other pages wait if this one wants to change something.
    set(
        "read_database",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, name: Text, to_change: bool| {
                let name = name.0;
                let news = it.database(DatabaseWish::Read { name, to_change });
                let Some(DatabaseReply::News { is_all, changes }) = news else {
                    return Ok(vec![false.into_js(&ctx)?]);
                };
                let mut values = Vec::with_capacity(1 + 2 * changes.len());
                values.push(is_all.into_js(&ctx)?);
                for Change { name, content } in changes {
                    values.push(name.into_js(&ctx)?);
                    let bytes =
                        content.map(|content| TypedArray::<u8>::new(ctx.clone(), content.0));
                    values.push(bytes.transpose()?.into_js(&ctx)?);
                }
                Ok::<_, Error>(values)
            },
        )?,
    )?;
    let it = shared.clone();
    // Takes changes in the same way, and gives the problem if there is one.
    set(
        "write_database",
        Function::new(ctx.clone(), move |name: Text, list: Array<'js>| {
            let mut changes = Vec::with_capacity(list.len() / 2);
            let mut size = 0;
            for at in (0..list.len()).step_by(2) {
                let content: Option<TypedArray<u8>> = list.get(at + 1)?;
                let content = content.map(|content| Content(bytes_of(&content)));
                size += content.as_ref().map_or(0, |content| content.0.len());
                // This would not fit in a message either.
                if size > DATABASE_LIMIT {
                    return Ok(Some("full".into()));
                }
                let name = list.get::<Text>(at)?.0;
                changes.push(Change { name, content });
            }
            let name = name.0;
            Ok::<_, Error>(it.change_database(DatabaseWish::Write { name, changes }))
        })?,
    )?;
    let it = shared.clone();
    // Holds up everything until the answer is there.
    set(
        "fetch_now",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let wanted = wanted(&ctx, args.0)?;
            let id = it.outbox.fetch(Waiting::Script, wanted);
            let result = it.wait(|message| match message {
                ToPage::Answer { id: other, result } if other == id => Ok(result),
                other => Err(other),
            });
            lock(&it.outbox.waiting).remove(&id);
            let result = result.unwrap_or_else(|| Err("the page was closed".into()));
            answer_values(&ctx, id, result).map(|values| values[1..].to_vec())
        })?,
    )?;
    set(
        "data_url",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: Text| {
            let url = Url::parse(&url.0).ok().filter(|url| url.scheme() == "data");
            let Some((kind, bytes)) = url.and_then(|url| decode_data(&url).ok()) else {
                return Ok(None);
            };
            let list = Array::new(ctx.clone())?;
            list.set(0, kind)?;
            list.set(1, TypedArray::<u8>::new(ctx, bytes)?)?;
            Ok::<_, Error>(Some(list))
        })?,
    )?;
    set(
        "digest",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, kind: Text, data: TypedArray<'js, u8>| {
                use aws_lc_rs::digest;
                let kind = match kind.0.as_str() {
                    "SHA-1" => &digest::SHA1_FOR_LEGACY_USE_ONLY,
                    "SHA-384" => &digest::SHA384,
                    "SHA-512" => &digest::SHA512,
                    _ => &digest::SHA256,
                };
                let digest = digest::digest(kind, &bytes_of(&data));
                TypedArray::<u8>::new(ctx, digest.as_ref().to_vec())
            },
        )?,
    )?;
    let it = shared.clone();
    set(
        "run",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, code: Text, name: Text| -> Result<Value<'js>> {
                let result = eval(&ctx, &code.0, &name.0);
                if result.is_err() && it.was_stopped.get() {
                    // This would also stop the code that runs the next script, so make it an
                    // ordinary error.
                    ctx.catch();
                    it.deadline.set(Some(Instant::now() + PATIENCE));
                    return Err(throw(&ctx, "the script ran for too long"));
                }
                result
            },
        )?,
    )?;
    set(
        "import",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: Text| {
            Module::import(&ctx, url.0)
        })?,
    )?;
    let it = shared.clone();
    let count = Cell::new(0);
    set(
        "run_module",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, code: Text| {
            let mut name = it.base.borrow().clone();
            count.set(count.get() + 1);
            name.set_fragment(Some(&format!("script-{}", count.get())));
            let module = Module::declare(ctx, name.as_str(), code.0)?;
            module.meta()?.set("url", it.base.borrow().as_str())?;
            module.eval().map(|(_, promise)| promise)
        })?,
    )?;
    let it = shared.clone();
    set(
        "run_jobs",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>| run_jobs(&ctx, &it))?,
    )?;
    set(
        "encode",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, text: Text| {
            TypedArray::<u8>::new(ctx, text.0.into_bytes())
        })?,
    )?;
    set(
        "decode",
        Function::new(
            ctx.clone(),
            move |bytes: TypedArray<'js, u8>, kind: Text| -> String {
                let bytes = bytes_of(&bytes);
                match kind.0.as_str() {
                    "latin1" => bytes.into_iter().map(char::from).collect(),
                    _ => String::from_utf8_lossy(&bytes).into_owned(),
                }
            },
        )?,
    )?;
    let it = shared.clone();
    // Reads a file as its content type says. If that says nothing, the given character set counts,
    // and then the one of the page.
    set(
        "read_text",
        Function::new(
            ctx.clone(),
            move |bytes: TypedArray<'js, u8>, kind: Text, charset: Text| {
                let charset = Encoding::for_label(charset.0.as_bytes());
                let charset = charset.unwrap_or(it.page.borrow().charset);
                charset::read(&bytes_of(&bytes), &kind.0, charset).into_owned()
            },
        )?,
    )?;
    set("decoder", Function::new(ctx.clone(), decoder)?)?;
    set(
        "random",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, count: usize| {
            let mut bytes = vec![0; count.min(1 << 16)];
            getrandom::fill(&mut bytes).map_err(|_| throw(&ctx, "there is no randomness"))?;
            TypedArray::<u8>::new(ctx, bytes)
        })?,
    )?;
    Ok(host)
}

/// Reads an address, which can be relative to another one. Its query is stored like the page.
fn parse_url(url: &str, base: &str, page: Charset) -> Option<Vec<String>> {
    let base = (!base.is_empty()).then(|| Url::parse(base));
    let base = base.transpose().ok()?;
    let url = Url::options()
        .base_url(base.as_ref())
        .encoding_override(Some(&|query| charset::encode_query(query, page)))
        .parse(url);
    Some(url_parts(&url.ok()?))
}

/// What a `TextDecoder` is made of: the name of the character set, and a function that takes the
/// next bytes and whether they are the last. It gives nothing for wrong bytes if it is strict.
fn decoder<'js>(
    ctx: Ctx<'js>,
    label: Text,
    is_strict: bool,
    keeps_mark: bool,
) -> Result<Option<Array<'js>>> {
    let Some(charset) = Encoding::for_label_no_replacement(label.0.as_bytes()) else {
        return Ok(None);
    };
    let fresh = move || {
        if keeps_mark {
            charset.new_decoder_without_bom_handling()
        } else {
            charset.new_decoder_with_bom_removal()
        }
    };
    let decoder = RefCell::new(fresh());
    let read = move |bytes: TypedArray<'js, u8>, is_last: bool| -> Option<String> {
        let bytes = bytes_of(&bytes);
        let mut decoder = decoder.borrow_mut();
        let mut text = String::new();
        let is_good = if is_strict {
            text.reserve(decoder.max_utf8_buffer_length_without_replacement(bytes.len())?);
            let (result, _) =
                decoder.decode_to_string_without_replacement(&bytes, &mut text, is_last);
            result == DecoderResult::InputEmpty
        } else {
            text.reserve(decoder.max_utf8_buffer_length(bytes.len())?);
            let _ = decoder.decode_to_string(&bytes, &mut text, is_last);
            true
        };
        if is_last || !is_good {
            *decoder = fresh();
        }
        is_good.then_some(text)
    };
    let parts = Array::new(ctx.clone())?;
    parts.set(0, charset.name().to_ascii_lowercase())?;
    parts.set(1, Function::new(ctx, read)?)?;
    Ok(Some(parts))
}

/// A copy of the bytes in an array.
pub fn bytes_of(array: &TypedArray<u8>) -> Vec<u8> {
    // SAFETY: no script can run and change the array before it has been copied.
    let bytes = unsafe { array.as_bytes() };
    bytes.unwrap_or_default().to_vec()
}

/// Reads the arguments for a request, in the order in which `web/network.js` gives them.
fn wanted<'js>(ctx: &Ctx<'js>, args: Vec<Value<'js>>) -> Result<Fetch> {
    let mut args = args.into_iter();
    let mut next = || {
        args.next()
            .unwrap_or_else(|| Value::new_undefined(ctx.clone()))
    };
    let text = |value| Text::from_js(ctx, value).map(|text| text.0);
    let (method, url) = (text(next())?, text(next())?);
    let headers = Array::from_js(ctx, next())?
        .iter::<Text>()
        .collect::<Result<Vec<_>>>()?;
    let (headers, _) = headers.as_chunks();
    let body = Option::<TypedArray<u8>>::from_js(ctx, next())?;
    if body.as_ref().is_some_and(|body| body.len() > MAX_SENT) {
        return Err(throw(ctx, "The request is too large"));
    }
    let (purpose, kind) = match text(next())?.as_str() {
        "script" => (Purpose::Part, Kind::Script),
        "notice" => (Purpose::Notice, Kind::Notice),
        _ => (Purpose::Data, Kind::Data),
    };
    Ok(Fetch {
        id: 0,
        method,
        url,
        headers: headers
            .iter()
            .map(|[name, value]| (name.0.clone(), value.0.clone()))
            .collect(),
        body: body.as_ref().map_or(Vec::new(), bytes_of),
        purpose,
        kind,
        credentials: match text(next())?.as_str() {
            "omit" => Credentials::Never,
            "include" => Credentials::Always,
            _ => Credentials::SameOrigin,
        },
        reuse: match text(next())?.as_str() {
            "no-cache" => Reuse::Checked,
            "reload" => Reuse::Renewed,
            "no-store" => Reuse::Never,
            _ => Reuse::Allowed,
        },
        is_watched: next().as_bool() == Some(true),
        in_parts: next().as_bool() == Some(true),
    })
}

/// Changes one part of an address.
fn change_url(url: &mut Url, part: &str, value: &str) -> std::result::Result<(), ()> {
    use url::quirks;
    match part {
        "href" => return quirks::set_href(url, value).map_err(|_| ()),
        "protocol" => return quirks::set_protocol(url, value),
        "username" => return quirks::set_username(url, value),
        "password" => return quirks::set_password(url, value),
        "host" => return quirks::set_host(url, value),
        "hostname" => return quirks::set_hostname(url, value),
        "port" => return quirks::set_port(url, value),
        "pathname" => quirks::set_pathname(url, value),
        "search" => quirks::set_search(url, value),
        "hash" => quirks::set_hash(url, value),
        _ => {}
    }
    Ok(())
}

/// The parts of an address in the order in which `web/base.js` reads them.
fn url_parts(url: &Url) -> Vec<String> {
    use url::quirks;
    [
        quirks::href(url),
        quirks::protocol(url),
        quirks::username(url),
        quirks::password(url),
        quirks::host(url),
        quirks::hostname(url),
        quirks::port(url),
        quirks::pathname(url),
        quirks::search(url),
        quirks::hash(url),
        &quirks::origin(url),
    ]
    .map(str::to_owned)
    .into()
}

/// What the web's interfaces are told about a connection that stays open.
pub fn socket_values<'js>(ctx: &Ctx<'js>, id: u32, news: SocketNews) -> Result<Vec<Value<'js>>> {
    let text = |text: &str| text.into_js(ctx);
    let mut values = vec![id.into_js(ctx)?];
    values.extend(match news {
        SocketNews::Open(protocol) => [text("open")?, text(&protocol)?].to_vec(),
        SocketNews::Message(SocketMessage::Text(message)) => {
            [text("message")?, text(&message)?].to_vec()
        }
        SocketNews::Message(SocketMessage::Bytes(bytes)) => {
            let bytes = ArrayBuffer::new(ctx.clone(), bytes)?.into_js(ctx)?;
            [text("message")?, bytes].to_vec()
        }
        SocketNews::Sent(bytes) => [text("sent")?, (bytes as f64).into_js(ctx)?].to_vec(),
        SocketNews::Closed(Goodbye { code, reason }) => {
            [text("closed")?, code.into_js(ctx)?, text(&reason)?].to_vec()
        }
        SocketNews::Lost(problem) => [text("lost")?, text(&problem)?].to_vec(),
        SocketNews::Refused(problem) => [text("refused")?, text(&problem)?].to_vec(),
    });
    Ok(values)
}

/// The same for what a server says on a connection where only it can talk.
pub fn item_values<'js>(ctx: &Ctx<'js>, id: u32, item: Item) -> Result<Vec<Value<'js>>> {
    let text = |text: &str| text.into_js(ctx);
    let mut values = vec![id.into_js(ctx)?];
    values.extend(match item {
        Item::Event { kind, data, id } => {
            [text("event")?, text(&id)?, text(&kind)?, text(&data)?].to_vec()
        }
        Item::Id(id) => [text("id")?, text(&id)?].to_vec(),
        Item::Retry(delay) => [text("retry")?, delay.into_js(ctx)?].to_vec(),
    });
    Ok(values)
}

/// What the rest of an answer looks like to the web's interfaces: a part of it, or nothing at the
/// end. An error comes after that.
pub fn more_values<'js>(ctx: &Ctx<'js>, id: u32, more: More) -> Result<Vec<Value<'js>>> {
    let id = id.into_js(ctx)?;
    let nothing = Value::new_null(ctx.clone());
    Ok(match more {
        // Scripts can keep these, so they count as their memory.
        More::Part(part) => vec![id, ArrayBuffer::new_copy(ctx.clone(), part)?.into_js(ctx)?],
        More::End => vec![id, nothing],
        More::Lost(error) => vec![id, nothing, error.into_js(ctx)?],
    })
}

/// What an answer looks like to the web's interfaces: an error, or its status, address, headers
/// and content, and whether that is all of it.
pub fn answer_values<'js>(
    ctx: &Ctx<'js>,
    id: u32,
    result: std::result::Result<Answer, String>,
) -> Result<Vec<Value<'js>>> {
    let id = id.into_js(ctx)?;
    match result {
        Err(error) => Ok(vec![id, error.into_js(ctx)?]),
        Ok(answer) => {
            let headers = answer.headers.into_iter();
            let headers: Vec<_> = headers.flat_map(|(name, value)| [name, value]).collect();
            Ok(vec![
                id,
                Value::new_null(ctx.clone()),
                answer.status.into_js(ctx)?,
                answer.url.into_js(ctx)?,
                headers.into_js(ctx)?,
                ArrayBuffer::new(ctx.clone(), answer.body)?.into_js(ctx)?,
                answer.is_whole.into_js(ctx)?,
            ])
        }
    }
}
