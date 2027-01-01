//! Runs JavaScript.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use encoding_rs::{DecoderResult, Encoding, UTF_8};
use rquickjs::context::EvalOptions;
use rquickjs::convert::Coerced;
use rquickjs::function::{Opt, Rest};
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{
    Array, CatchResultExt, Context, Ctx, Error, Exception, FromJs, Function, IntoJs, Module,
    Object, Persistent, Result, Runtime, TypedArray, Value, qjs,
};
use url::{Origin, Url};

use super::canvas;
use super::crew::{Crew, Job, News, PAGE, Parcel, Status, Word, lock};
use super::crypto::{self, Calculator};
use super::document::Text;
use super::news::answer_values;
use super::packing::Packing;
use super::parts::{Part, Readers};
use super::programs::{self, Programs};
use super::sorting::Sortings;
use super::stream::Stream;
use super::{languages, zones};
use crate::charset::{self, Charset};
use crate::drawing::Memory;
use crate::net::{decode_data, for_layout};
use crate::page::guarded;
use crate::wire::{
    Answer, Broadcast, Change, Connect, Content, Credentials, DATABASE_LIMIT, DatabaseReply,
    DatabaseWish, Fetch, FromPage, Goodbye, Kind, Listen, MAX_SENT, MOST_UNREAD, MOST_UNSENT, More,
    Purpose, Refusal, Reuse, SocketMessage, ToPage,
};

/// Sends messages for a thread, and remembers what it is waiting for.
pub struct Outbox {
    pub crew: Arc<Crew>,
    /// The number of the thread.
    pub me: u32,
    status: Arc<Status>,
    /// Whether the thread wants to end after what it is doing now.
    pub is_finishing: AtomicBool,
    waiting: Mutex<HashMap<u32, Waiting>>,
    /// The stylesheets and images that the page has asked for, and how that went.
    pub parts: Mutex<HashMap<String, Option<bool>>>,
    /// Where those of them came from that the servers have sent elsewhere.
    pub sources: Mutex<HashMap<String, String>>,
}

enum Waiting {
    /// Something for the layout.
    Resource(Box<dyn NetHandler>, String, Kind),
    Module(String),
    /// A script, which has asked for this address.
    Script(String),
}

impl Waiting {
    fn url(&self) -> &str {
        match self {
            Self::Resource(_, url, _) | Self::Module(url) | Self::Script(url) => url,
        }
    }
}

/// What an answer was for.
pub enum Delivered {
    /// A script asked for it.
    Script(std::result::Result<Answer, String>),
    Module,
    /// The layout asked for it. It hears of this once it has been read.
    Later,
    /// The layout asked for this address, and gets nothing.
    Nothing(String),
    Nobody,
}

impl Outbox {
    pub fn new(crew: Arc<Crew>, me: u32, status: Arc<Status>) -> Self {
        Self {
            crew,
            me,
            status,
            is_finishing: AtomicBool::new(false),
            waiting: Mutex::default(),
            parts: Mutex::default(),
            sources: Mutex::default(),
        }
    }

    pub fn send(&self, message: &FromPage) {
        self.crew.send(message);
    }

    /// Whether the thread has to end.
    pub fn is_over(&self) -> bool {
        self.crew.is_over(&self.status)
    }

    /// Lets a worker stand still while the user cannot see the page.
    pub fn rest_if_hidden(&self) {
        if self.me != PAGE && self.crew.is_hidden() {
            // Other windows should not have to wait for it.
            self.send(&FromPage::LeaveDatabases(self.me));
            self.crew.sleep(&self.status);
        }
    }

    pub fn next_id(&self) -> u32 {
        self.crew.next_request(self.me)
    }

    fn fetch(&self, waiting: Waiting, mut fetch: Fetch) -> u32 {
        fetch.id = self.next_id();
        let id = fetch.id;
        lock(&self.waiting).insert(id, waiting);
        self.send(&FromPage::Fetch(fetch));
        id
    }
}

/// Gets stylesheets, images and fonts with icons for the layout.
pub struct Resources(pub Arc<Outbox>);

impl NetProvider for Resources {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let address = request.url.clone();
        let url = address.to_string();
        let fetch = for_layout(request);
        let data = match address.scheme() {
            "data" => Some(decode_data(&address).map(|(_, body)| body)),
            // The page has made these itself.
            "blob" => {
                let file = self.0.crew.file(&url);
                let body = file.map(|(_, body)| body.to_vec());
                Some(body.ok_or_else(|| "this file is gone".into()))
            }
            _ => None,
        };
        if let Some(data) = data {
            lock(&self.0.parts).insert(url.clone(), Some(data.is_ok()));
            match data {
                Ok(body) => handler.bytes(url, body.into()),
                Err(error) => handler.error(url, error),
            }
            return;
        }
        lock(&self.0.parts).insert(url.clone(), None);
        let kind = fetch.kind;
        self.0.fetch(Waiting::Resource(handler, url, kind), fetch);
    }
}

/// What a thread is told. A script can wait for something certain, and the rest is kept until then.
pub struct Inbox {
    news: Receiver<News>,
    kept: RefCell<VecDeque<News>>,
    /// How many of the news have been handed out since the thread last had nothing to do.
    heard: Cell<usize>,
}

impl Inbox {
    pub fn new(news: Receiver<News>) -> Self {
        Self {
            news,
            kept: RefCell::default(),
            heard: Cell::new(0),
        }
    }

    /// Notes down that something is about to be dealt with.
    pub fn count(&self) {
        self.heard.set(self.heard.get() + 1);
    }

    /// What is next, if there is something in time.
    pub fn next(&self, patience: Duration) -> std::result::Result<News, RecvTimeoutError> {
        let kept = self.kept.borrow_mut().pop_front();
        let news = kept.map_or_else(|| self.news.recv_timeout(patience), Ok)?;
        self.count();
        Ok(news)
    }

    fn wait<T>(&self, pick: impl Fn(ToPage) -> std::result::Result<T, ToPage>) -> Option<T> {
        let pick = |news| match news {
            News::Ocelot(message) => pick(message).map_err(News::Ocelot),
            other => Err(other),
        };
        let mut found = None;
        for news in self.kept.take() {
            let other = if found.is_none() {
                match pick(news) {
                    Ok(wanted) => {
                        found = Some(wanted);
                        continue;
                    }
                    Err(other) => other,
                }
            } else {
                news
            };
            self.kept.borrow_mut().push_back(other);
        }
        while found.is_none() {
            match pick(self.news.recv().ok()?) {
                Ok(wanted) => found = Some(wanted),
                Err(other) => self.kept.borrow_mut().push_back(other),
            }
        }
        self.count();
        found
    }
}

/// What the scripts of a thread share with everything else in it.
pub struct Shared {
    pub outbox: Arc<Outbox>,
    pub inbox: Inbox,
    /// The character set of the page.
    pub charset: Charset,
    /// How long a script may keep the thread busy without a break, if there is a limit.
    patience: Option<Duration>,
    /// When the script that is running has to be done.
    deadline: Cell<Option<Instant>>,
    was_stopped: Cell<bool>,
    modules: RefCell<HashMap<String, Source>>,
    /// The addresses of modules that turned out to be elsewhere, with the places where they are.
    moved_modules: RefCell<HashMap<String, String>>,
    /// Whether modules have arrived without the scripts that wait for them knowing it.
    has_new_modules: Cell<bool>,
    /// Short names for modules, from the page's import maps.
    pub imports: RefCell<Vec<(String, String)>>,
    url: Url,
    /// Tells what addresses in scripts inside the page are relative to, if that is not just `url`.
    pub find_base: OnceCell<Box<dyn Fn() -> String>>,
    /// The site that the scripts belong to.
    pub origin: Origin,
    /// The memory of canvases and the like.
    pub drawings: Memory,
    /// The connections that stay open, by their number.
    pub lines: RefCell<HashMap<u32, Line>>,
    /// The answers that scripts get in parts, by the number of the request.
    arriving: RefCell<HashMap<u32, Arriving>>,
    /// Functions that the thread calls, by name.
    web: RefCell<Option<Persistent<Object<'static>>>>,
    pub programs: Programs,
    pub sortings: Sortings,
    pub calculator: Calculator,
    pub readers: Readers,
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

enum Source {
    Coming,
    Here(std::result::Result<String, String>),
}

impl Shared {
    pub fn new(
        url: Url,
        charset: Charset,
        patience: Option<Duration>,
        outbox: Outbox,
        inbox: Inbox,
    ) -> Self {
        Self {
            outbox: Arc::new(outbox),
            inbox,
            charset,
            patience,
            deadline: Cell::new(None),
            was_stopped: Cell::new(false),
            modules: RefCell::default(),
            moved_modules: RefCell::default(),
            has_new_modules: Cell::new(false),
            imports: RefCell::default(),
            origin: url.origin(),
            url,
            find_base: OnceCell::new(),
            drawings: Memory::default(),
            lines: RefCell::default(),
            arriving: RefCell::default(),
            web: RefCell::new(None),
            programs: Programs::default(),
            sortings: Sortings::default(),
            calculator: Calculator::default(),
            readers: Readers::default(),
            start: Instant::now(),
        }
    }

    fn base(&self) -> String {
        let find = self.find_base.get();
        find.map_or_else(|| self.url.to_string(), |find| find())
    }

    /// Lets a script run for as long as it may.
    fn give_time(&self) {
        let deadline = self.patience.map(|patience| Instant::now() + patience);
        self.deadline.set(deadline);
    }

    /// Whether what is running now has to stop. Workers rest in here while the page is hidden.
    pub fn has_to_stop(&self) -> bool {
        self.outbox.rest_if_hidden();
        let deadline = self.deadline.get();
        let is_late = deadline.is_some_and(|deadline| Instant::now() > deadline);
        if is_late {
            self.was_stopped.set(true);
        }
        is_late || self.outbox.is_over()
    }

    pub fn report(&self, message: String) {
        self.outbox.send(&FromPage::Report(message));
    }

    /// Tells others that the thread has dealt with everything that it got, and whether it is waiting
    /// for something that will come soon.
    pub fn rest(&self, is_waiting: bool) {
        let heard = self.inbox.heard.take();
        self.outbox.status.rest(heard, is_waiting);
    }

    /// Ends everything that is still going on.
    pub fn cancel_all(&self) {
        let waiting: Vec<_> = lock(&self.outbox.waiting).keys().copied().collect();
        let arriving: Vec<_> = self.arriving.borrow().keys().copied().collect();
        for id in waiting.into_iter().chain(arriving) {
            self.cancel(id);
        }
        for (id, _) in self.lines.borrow_mut().drain() {
            let goodbye = None;
            self.outbox.send(&FromPage::HangUp { id, goodbye });
        }
    }

    /// One of the functions that the web's interfaces have for the thread.
    pub fn web_function<'js>(&self, ctx: &Ctx<'js>, name: &str) -> Option<Function<'js>> {
        let web = self.web.borrow().clone()?.restore(ctx).ok()?;
        web.get(name).ok()
    }

    /// Whether scripts wait for answers. One that has a longer break may never end.
    pub fn is_waiting(&self) -> bool {
        const BREAK: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 1_500 });
        let is_coming = |arriving: &Arriving| arriving.last.elapsed() < BREAK;
        !lock(&self.outbox.waiting).is_empty()
            || self.arriving.borrow().values().any(is_coming)
            || self.calculator.is_busy()
            || self.readers.open() > 0
    }

    /// Whether there are stylesheets on their way.
    pub fn waits_for_styles(&self) -> bool {
        let is_style = |it: &Waiting| matches!(it, Waiting::Resource(_, _, Kind::Style));
        self.readers.has_styles() || lock(&self.outbox.waiting).values().any(is_style)
    }

    /// The addresses that the answers have to come from, and what else scripts wait for.
    pub fn waits(&self) -> Vec<String> {
        let waiting = lock(&self.outbox.waiting);
        let mut waits: Vec<_> = waiting.values().map(|it| it.url().to_owned()).collect();
        waits.sort_unstable();
        let parts = self.arriving.borrow();
        let parts = parts.values().filter(|it| !it.is_let_go);
        waits.extend(parts.map(|_| "the rest of an answer".to_owned()));
        if self.calculator.is_busy() {
            waits.push("a calculation".into());
        }
        match self.readers.open() {
            0 => {}
            1 => waits.push("a stylesheet or picture that is being read".into()),
            count => waits.push(format!(
                "{count} stylesheets or pictures that are being read"
            )),
        }
        waits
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
            self.outbox.crew.forget_request(id);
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
            Waiting::Script(_) => {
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
            Waiting::Resource(handler, url, kind) => match result.and_then(refuse_problems) {
                Ok(answer) => {
                    if answer.url != url {
                        lock(&self.outbox.sources).insert(url.clone(), answer.url.clone());
                    }
                    let part = Part {
                        handler,
                        url,
                        place: answer.url.clone(),
                        body: usable_part(answer, self.charset),
                        kind,
                    };
                    self.readers.read(&self.outbox.crew, part);
                    Delivered::Later
                }
                Err(error) => {
                    lock(&self.outbox.parts).insert(url.clone(), Some(false));
                    handler.error(url.clone(), error);
                    Delivered::Nothing(url)
                }
            },
            Waiting::Module(name) => {
                let source = result.and_then(refuse_problems).map(|answer| {
                    if answer.url != name {
                        let mut moved = self.moved_modules.borrow_mut();
                        moved.insert(name.clone(), answer.url.clone());
                    }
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
            // A script is running, so the others hear of it later.
            self.has_new_modules.set(true);
        }
    }

    /// Whether the code of a module and everything that it imports has arrived. Asks for what is missing.
    fn is_ready(&self, url: &str) -> bool {
        let mut seen = vec![url.to_owned()];
        let mut at = 0;
        let mut is_ready = true;
        while let Some(url) = seen.get(at).cloned() {
            at += 1;
            self.load_module(&url);
            match self.modules.borrow().get(&url) {
                Some(Source::Here(Ok(code))) => {
                    for import in imported(code).filter_map(|import| self.resolve(&url, import)) {
                        if !seen.contains(&import) {
                            seen.push(import);
                        }
                    }
                }
                Some(Source::Here(Err(_))) => {}
                Some(Source::Coming) | None => is_ready = false,
            }
        }
        is_ready
    }

    /// Where a module really is, which is what its imports and the module itself go by.
    fn place_of_module(&self, url: &str) -> String {
        let moved = self.moved_modules.borrow();
        moved.get(url).map_or(url, String::as_str).to_owned()
    }

    /// Waits for a message, without counting the time against the script that is running.
    pub fn wait<T>(&self, pick: impl Fn(ToPage) -> std::result::Result<T, ToPage>) -> Option<T> {
        let start = Instant::now();
        let found = self.inbox.wait(pick);
        let deadline = self.deadline.get();
        self.deadline
            .set(deadline.map(|time| time + start.elapsed()));
        found
    }

    /// Gives nothing if the page is about to be closed.
    fn database(&self, wish: DatabaseWish) -> Option<DatabaseReply> {
        let asker = self.outbox.me;
        self.outbox.send(&FromPage::Database { asker, wish });
        self.wait(|message| match message {
            ToPage::Database { reply, .. } => Ok(reply),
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
        let base = &self.place_of_module(base);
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
        let page;
        let base = if Url::parse(base).is_ok() {
            base
        } else {
            page = self.0.base();
            &page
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
        describe_module(ctx, &module, &self.0, self.0.place_of_module(name))?;
        Ok(module)
    }
}

/// Fills `import.meta`, which tells a module where it is, and where others are for it.
fn describe_module<'js>(
    ctx: &Ctx<'js>,
    module: &Module<'js, Declared>,
    shared: &Rc<Shared>,
    url: String,
) -> Result<()> {
    let meta = module.meta()?;
    meta.set("url", url.as_str())?;
    let shared = shared.clone();
    let resolve = move |ctx: Ctx<'js>, name: Coerced<String>| {
        let found = shared.resolve(&url, &name.0);
        found.ok_or_else(|| {
            let problem = format!("There is no module with the name \"{}\"", name.0);
            Exception::throw_type(&ctx, &problem)
        })
    };
    meta.set(
        "resolve",
        Function::new(ctx.clone(), resolve)?.with_name("resolve")?,
    )
}

/// No arguments for a function of the web's interfaces.
pub fn nothing<'js>(_: &Ctx<'js>) -> Result<Vec<Value<'js>>> {
    Ok(Vec::new())
}

/// An engine that does not know yet what it is for. Reading our own program takes longer than anything else at the start.
pub struct Blank {
    // QuickJS insists that this goes first.
    start: Persistent<Function<'static>>,
    context: Context,
}

impl Blank {
    /// Reads the web's interfaces without running them.
    pub fn new(web: &str, limits: &Limits) -> std::result::Result<Self, String> {
        let explain = |error: Error| format!("could not start JavaScript: {error}");
        let runtime = Runtime::new().map_err(explain)?;
        runtime.set_memory_limit(limits.memory);
        runtime.set_max_stack_size(limits.stack);
        let context = Context::full(&runtime).map_err(explain)?;
        let start = context.with(|ctx| {
            let start = eval::<Function>(&ctx, web, OWN_CODE).catch(&ctx);
            let start = start.map_err(|error| error.to_string())?;
            Ok::<_, String>(Persistent::save(&ctx, start))
        })?;
        Ok(Self { start, context })
    }
}

pub struct Engine {
    pub shared: Rc<Shared>,
    context: Context,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // QuickJS insists that nothing outside of it holds on to an object at the end.
        self.shared.web.take();
    }
}

/// How much the scripts of a thread can use.
pub struct Limits {
    pub memory: usize,
    /// How deep scripts can call themselves.
    pub stack: usize,
}

impl Engine {
    /// Runs the web's interfaces, which get what `define` adds to what all threads have.
    pub fn new(
        blank: Blank,
        shared: Rc<Shared>,
        define_more: impl for<'js> FnOnce(&Ctx<'js>, &Object<'js>) -> Result<()>,
    ) -> std::result::Result<Self, String> {
        let Blank { start, context } = blank;
        let runtime = context.runtime();
        runtime.set_loader(Modules(shared.clone()), Modules(shared.clone()));
        let watched = shared.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || watched.has_to_stop())));
        let watched = shared.clone();
        runtime.set_host_promise_rejection_tracker(Some(Box::new(
            move |ctx, promise, reason, is_handled| {
                if let Some(tell) = watched.web_function(&ctx, "rejected") {
                    let _ = tell.call::<_, ()>((promise, reason, is_handled));
                }
            },
        )));
        let engine = Self { shared, context };
        engine.context.with(|ctx| {
            let web = Object::new(ctx.clone()).and_then(|host| {
                define(&ctx, &host, &engine.shared)?;
                define_more(&ctx, &host)?;
                start.restore(&ctx)?.call::<_, Object>((host,))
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

    /// When the next timer goes off.
    pub fn next_timer(&self) -> Option<Duration> {
        let time: f64 = self.call("next_timer", nothing)?;
        let time = Duration::try_from_secs_f64(time / 1000.0).ok()?;
        Some(time.saturating_sub(self.shared.start.elapsed()))
    }

    /// Calls one of the functions that the web's interfaces have for the thread.
    pub fn call<A, R>(&self, name: &str, args: A) -> Option<R>
    where
        A: for<'js> FnOnce(&Ctx<'js>) -> Result<Vec<Value<'js>>>,
        R: for<'js> FromJs<'js>,
    {
        let shared = &self.shared;
        shared.give_time();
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
        if shared.has_new_modules.take() {
            self.call::<_, ()>("modules", nothing);
        }
        let problem = match result {
            Ok(Ok(Ok(result))) => return Some(result),
            Ok(Ok(Err(error))) | Err(error) => error,
            Ok(Err(error)) => error.to_string(),
        };
        if !shared.outbox.is_over() {
            shared.report(format!("{name}: {problem}"));
        }
        None
    }
}

/// Runs what scripts have put off until they are done, such as the parts after an `await`.
fn run_jobs(ctx: &Ctx, shared: &Shared) {
    while let Err(error) = ctx.drain_jobs() {
        if shared.was_stopped.get() || shared.outbox.is_over() {
            break;
        }
        if let Some(tell) = shared.web_function(ctx, "failed") {
            let _ = error
                .into_value(ctx)
                .and_then(|error| tell.call::<_, ()>((error,)));
        }
    }
}

/// The name of the file that our own scripts are from.
const OWN_CODE: &str = "ocelot";

/// Whether the function that has called ours belongs to the page. Those of the engine do not count.
fn is_page_asking(ctx: &Ctx) -> bool {
    // Ours comes first. The engine has only a few between that and the one that asks.
    const FIRST: isize = 1;
    const MOST: isize = 10;
    let mut callers = (FIRST..MOST).filter_map(|level| ctx.script_or_module_name(level));
    let name = callers.next().and_then(|name| name.to_string().ok());
    name.is_some_and(|name| name != OWN_CODE)
}

fn eval<'js, T: FromJs<'js>>(ctx: &Ctx<'js>, code: &str, name: &str) -> Result<T> {
    let mut options = EvalOptions::default();
    options.strict = false;
    options.filename = Some(name.to_owned());
    ctx.eval_with_options(code, options)
}

pub fn throw(ctx: &Ctx, message: &str) -> Error {
    Exception::throw_type(ctx, message)
}

/// Defines functions that get something shared before what a script gives them.
macro_rules! host_steps {
    ($ctx:ident, $host:ident, $shared:ident;
     $($name:ident = |$it:ident $(, $arg:ident: $kind:ty)*| $body:expr;)*) => {
        $({
            let shared = $shared.clone();
            let step = move |$($arg: $kind),*| {
                let $it = &*shared;
                $body
            };
            let name = stringify!($name);
            debug_assert!(!$host.contains_key(name)?, "there are two {name}");
            $host.set(name, Function::new($ctx.clone(), step)?)?;
        })*
    };
}
pub(super) use host_steps;

/// Something that scripts can hold but not look into.
macro_rules! handles {
    ($($name:ident($inside:ty);)*) => {
        $(
            #[derive(Clone)]
            pub struct $name(pub $inside);

            // SAFETY: There is nothing in it that belongs to the engine.
            unsafe impl rquickjs::JsLifetime<'_> for $name {
                type Changed<'to> = $name;
            }

            impl<'js> rquickjs::class::Trace<'js> for $name {
                fn trace<'a>(&self, _: rquickjs::class::Tracer<'a, 'js>) {}
            }

            impl<'js> rquickjs::class::JsClass<'js> for $name {
                const NAME: &'static str = stringify!($name);
                type Mutable = rquickjs::class::Readable;

                fn constructor(
                    _: &rquickjs::Ctx<'js>,
                ) -> rquickjs::Result<Option<rquickjs::function::Constructor<'js>>> {
                    Ok(None)
                }
            }

            impl<'js> rquickjs::FromJs<'js> for $name {
                fn from_js(
                    _: &rquickjs::Ctx<'js>,
                    value: rquickjs::Value<'js>,
                ) -> rquickjs::Result<Self> {
                    Ok(rquickjs::Class::<Self>::from_value(&value)?.borrow().clone())
                }
            }

            impl<'js> rquickjs::IntoJs<'js> for $name {
                fn into_js(self, ctx: &rquickjs::Ctx<'js>) -> rquickjs::Result<rquickjs::Value<'js>> {
                    rquickjs::Class::instance(ctx.clone(), self)?.into_js(ctx)
                }
            }
        )*
    };
}
pub(super) use handles;

/// What the web's interfaces need from any thread.
fn define<'js>(ctx: &Ctx<'js>, host: &Object<'js>, shared: &Rc<Shared>) -> Result<()> {
    let facts = &shared.outbox.crew.facts;
    host.set("user_agent", &facts.user_agent)?;
    host.set("time_zone", &facts.time_zone)?;
    host.set("shows_log", facts.shows_log)?;
    host.set("database_limit", DATABASE_LIMIT)?;

    host_steps! { ctx, host, shared;
        report = |it, message: Text| it.report(message.0);
        now = |it| it.start.elapsed().as_secs_f64() * 1000.0;
        look = |_it, name: Text| languages::look(&name.0);
        naming = |_it, language: Text| languages::naming(&language.0);
        sorting = |it, language: Text, sensitivity: Text, ignores_punctuation: Option<bool>| {
            it.sortings.add(&language.0, &sensitivity.0, ignores_punctuation)
        };
        compare = |it, sorting: usize, one: Text, other: Text| {
            it.sortings.compare(sorting, &one.0, &other.0)
        };
        zone_name = |_it, name: Text| zones::name_of(&name.0);
        zone_names = |_it| zones::all();
        zone_clocks = |_it, name: Text, time: f64| {
            zones::clocks_in(&name.0, time).map(|(ahead, is_summer)| vec![ahead, is_summer.into()])
        };
        delete_database = |it, name: Text| it.change_database(DatabaseWish::Delete(name.0));
        leave_databases = |it| it.outbox.send(&FromPage::LeaveDatabases(it.outbox.me));
        database_names = |it| match it.database(DatabaseWish::Names) {
            Some(DatabaseReply::Names(names)) => names,
            _ => Vec::new(),
        };
        database_size = |it| match it.database(DatabaseWish::Size) {
            Some(DatabaseReply::Size(size)) => size as f64,
            _ => 0.0,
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
                it.outbox.crew.forget_request(id);
            }
            let goodbye = goodbye.then_some(Goodbye { code, reason: reason.0 });
            it.outbox.send(&FromPage::HangUp { id, goodbye });
        };
        load_module = |it, url: Text| it.load_module(&url.0);
        waits_for_styles = |it| it.waits_for_styles();
        is_ready = |it, url: Text| it.is_ready(&url.0);
        // Loads what a module inside the page imports.
        load_imports = |it, code: Text| {
            let base = it.base();
            let urls = imported(&code.0).filter_map(|name| it.resolve(&base, name));
            let urls: Vec<_> = urls.collect();
            for url in &urls {
                it.load_module(url);
            }
            urls
        };

        parse_url = |_it, url: Text, base: Text| parse_url(&url.0, &base.0, UTF_8);
        // The same for an address in the page itself.
        parse_link = |it, url: Text, base: Text| parse_url(&url.0, &base.0, it.charset);
        change_url = |_it, url: Text, part: Text, value: Text| {
            let mut url = Url::parse(&url.0).ok()?;
            // Browsers ignore values that do not fit.
            let _ = change_url(&mut url, &part.0, &value.0);
            Some(url_parts(&url))
        };

        // Gives nothing if there cannot be another worker.
        hire = |it, url: Text, base: Text, name: Text, is_module: bool, code: Option<Text>| {
            let job = Job {
                url: url.0,
                base: base.0,
                name: name.0,
                is_module,
                code: code.map(|code| code.0),
            };
            it.outbox.crew.hire(it.outbox.me, job)
        };
        dismiss = |it, worker: u32| it.outbox.crew.dismiss(worker);
        tell_worker = |it, worker: u32, parcel: Parcel| {
            it.outbox.crew.say(worker, Word::Boss(parcel));
        };
        tell_port = |it, port: u32, parcel: Parcel| it.outbox.crew.say_to_port(port, parcel);
        has_port = |it, port: u32| it.outbox.crew.has_port(it.outbox.me, port);
        tell_channel = |it, name: Text, parcel: Parcel| {
            it.outbox.crew.say_to_channel(Some(it.outbox.me), &name.0, &parcel);
            if !parcel.is_too_long() {
                let Parcel { text, bytes, .. } = parcel;
                let said = Broadcast { name: name.0, text, bytes };
                it.outbox.send(&FromPage::Broadcast(said));
            }
        };
        new_ports = |it| it.outbox.crew.new_ports(it.outbox.me);
        close_port = |it, port: u32| it.outbox.crew.close_port(port);
        drop_file = |it, url: Text| it.outbox.crew.drop_file(&url.0);
    }

    // The rest needs the engine itself.
    let is_page_asking = Function::new(ctx.clone(), |ctx: Ctx| is_page_asking(&ctx))?;
    host.set("is_page_asking", is_page_asking)?;
    let set = |name: &str, step: Function<'js>| host.set(name, step);
    let it = shared.clone();
    set(
        "fetch",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let wanted = wanted(&ctx, args.0)?;
            Ok::<_, Error>(it.outbox.fetch(Waiting::Script(wanted.url.clone()), wanted))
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
            let id = it.outbox.fetch(Waiting::Script(wanted.url.clone()), wanted);
            let result = it.wait(|message| match message {
                ToPage::Answer { id: other, result } if other == id => Ok(result),
                other => Err(other),
            });
            lock(&it.outbox.waiting).remove(&id);
            let result = result.unwrap_or_else(|| Err("the page was closed".into()));
            answer_values(&ctx, id, result).map(|values| values[1..].to_vec())
        })?,
    )?;
    let it = shared.clone();
    set(
        "keep_file",
        Function::new(
            ctx.clone(),
            move |url: Text, kind: Text, content: TypedArray<'js, u8>| {
                let Outbox { crew, me, .. } = &*it.outbox;
                crew.keep_file(*me, url.0, kind.0, bytes_of(&content))
            },
        )?,
    )?;
    let it = shared.clone();
    set(
        "file",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: Text| {
            let Some((kind, content)) = it.outbox.crew.file(&url.0) else {
                return Ok(None);
            };
            file_values(&ctx, kind, TypedArray::new_copy(ctx.clone(), &*content)?).map(Some)
        })?,
    )?;
    set(
        "data_url",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: Text| {
            let url = Url::parse(&url.0).ok().filter(|url| url.scheme() == "data");
            let Some((kind, bytes)) = url.and_then(|url| decode_data(&url).ok()) else {
                return Ok(None);
            };
            file_values(&ctx, kind, TypedArray::new(ctx.clone(), bytes)?).map(Some)
        })?,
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
                    it.give_time();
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
            let base = it.base();
            count.set(count.get() + 1);
            let start = base.split('#').next().unwrap_or_default();
            let name = format!("{start}#script-{}", count.get());
            let module = Module::declare(ctx.clone(), name, code.0)?;
            describe_module(&ctx, &module, &it, base)?;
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
                let charset = charset.unwrap_or(it.charset);
                charset::read(&bytes_of(&bytes), &kind.0, charset).into_owned()
            },
        )?,
    )?;
    set("decoder", Function::new(ctx.clone(), decoder)?)?;
    set("packing", Function::new(ctx.clone(), packing)?)?;
    set("deny", Function::new(ctx.clone(), deny)?)?;
    crypto::define(ctx, host, shared)?;
    programs::define(ctx, host, shared)?;
    canvas::define(ctx, host, shared)?;
    set(
        "random",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, count: usize| {
            let mut bytes = vec![0; count.min(1 << 16)];
            getrandom::fill(&mut bytes).map_err(|_| throw(&ctx, "there is no randomness"))?;
            TypedArray::<u8>::new(ctx, bytes)
        })?,
    )?;
    Ok(())
}

/// A file as `web/network.js` gets it.
fn file_values<'js>(
    ctx: &Ctx<'js>,
    kind: String,
    content: TypedArray<'js, u8>,
) -> Result<Array<'js>> {
    let list = Array::new(ctx.clone())?;
    list.set(0, kind)?;
    list.set(1, content)?;
    Ok(list)
}

/// Reads what `web/workers.js` makes of a message: a text, a list with bytes, and the ports.
impl<'js> FromJs<'js> for Parcel {
    fn from_js(_: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        let parts = Array::from_value(value)?;
        let mut bytes = Vec::new();
        for part in parts.get::<Array>(1)?.iter::<TypedArray<u8>>() {
            bytes.append(&mut bytes_of(&part?));
        }
        Ok(Self {
            text: parts.get::<Text>(0)?.0,
            bytes,
            ports: parts.get(2)?,
        })
    }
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

/// What packs or unpacks data in a format, if it is known. This is a function that takes the next bytes,
/// and says how many of them it has used and what came out. Without bytes, it gives the rest and ends.
fn packing<'js>(ctx: Ctx<'js>, format: Text, is_packing: bool) -> Result<Option<Function<'js>>> {
    let Some(packing) = Packing::new(&format.0, is_packing) else {
        return Ok(None);
    };
    // It takes up memory that the engine knows nothing about, so it goes as soon as it can.
    let packing = RefCell::new(Some(packing));
    let work = move |ctx: Ctx<'js>, bytes: Opt<TypedArray<'js, u8>>| {
        let mut packing = packing.borrow_mut();
        let result = match (bytes.0, packing.as_mut()) {
            (_, None) => Ok((0, Vec::new())),
            (Some(bytes), Some(packing)) => packing.step(&bytes_of(&bytes)),
            (None, Some(_)) => packing
                .take()
                .map_or(Ok(Vec::new()), Packing::finish)
                .map(|rest| (0, rest)),
        };
        let (done, piece) = result.map_err(|error| {
            *packing = None;
            throw(&ctx, &format!("The data cannot be read: {error}"))
        })?;
        let list = Array::new(ctx.clone())?;
        list.set(0, done)?;
        // A copy counts as memory of the script, so one that keeps too much gets an error.
        list.set(1, TypedArray::<u8>::new_copy(ctx, piece)?)?;
        Ok::<_, Error>(list)
    };
    Function::new(ctx, work).map(Some)
}

/// Makes an object claim that it is `undefined`, as `document.all` has to. Only `===` can tell that it is there.
fn deny<'js>(ctx: Ctx<'js>, object: Object<'js>) -> Object<'js> {
    // SAFETY: Both belong to the same engine, which only notes this in the object.
    unsafe { qjs::JS_SetIsHTMLDDA(ctx.as_raw().as_ptr(), object.as_raw()) };
    object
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
        "image" => (Purpose::Part, Kind::Image),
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
