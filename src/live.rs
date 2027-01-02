//! Runs pages with scripts. Each one has a process of its own that can do nothing but talk to this
//! module, which does not trust it. See [`crate::script`] for the other side.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io;
use std::mem::discriminant;
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixStream;
use std::pin::pin;
use std::process::{Child, ExitCode};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll};
use std::thread;
use std::time::{Duration, Instant};

use blitz_dom::NodeId;
use blitz_traits::net::Request;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{Receiver, Sender, channel};
use tokio::task::AbortHandle;
use tokio::time::timeout;
use url::{Origin, Url};

use crate::databases::{Databases, Reader};
use crate::forms;
use crate::net::{USER_AGENT, lock};
use crate::page::{Markup, Place};
use crate::paint::Ground;
use crate::panes::Pane;
use crate::peers::{Mail, Peer, Peers};
use crate::policy::{Arriving, Asker, Gate};
use crate::ports::{Berth, Ports};
use crate::sandbox;
use crate::script;
use crate::sockets::{Backlog, Sockets};
use crate::storage::{Memory, Sites, Storage};
use crate::typefaces;
use crate::uploads::Sent;
use crate::wire::{
    self, Answer, DatabaseWish, Fetch, Framing, FromPage, Glimpse, MOST_UNREAD, More, Open, Opener,
    Posted, Purpose, Reuse, Start, ToPage, Window,
};

/// Tells Ocelot that it is the process of a page.
#[cfg(not(test))]
pub const PROCESS_FLAG: &str = "--page-process";
/// In tests, the program that runs is the one with the tests. One of them is a page.
#[cfg(test)]
pub const PROCESS_FLAG: &str = "live::tests::page_process";
/// Messages that wait until the viewer has time for them. A page that sends more has to wait too.
const WAITING: usize = 32;
/// How many answers a page can wait for. No useful page comes near this.
const MAX_REQUESTS: usize = 1000;
/// How many of a page's threads can use its databases at the same time. There cannot be more threads
/// unless the page is up to no good.
const MAX_READERS: usize = 200;

/// The process of a page, or of one that is still to come. That one knows nothing until it gets its page.
struct Process {
    child: Child,
    /// Nothing once its page has it.
    connection: Option<UnixStream>,
}

impl Process {
    fn start(shows_log: bool) -> io::Result<Self> {
        let (connection, theirs) = UnixStream::pair()?;
        let child = sandbox::start(PROCESS_FLAG, theirs, shows_log)?;
        let connection = Some(connection);
        Ok(Self { child, connection })
    }

    fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // This only fails if it has ended by itself.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Everything that pages with scripts share.
pub struct Scripts {
    pub gate: Arc<Gate>,
    /// Those that are open, and what they have stored.
    peers: Peers,
    ports: Arc<Ports>,
    pub databases: Databases,
    /// Where the user has turned scripts on.
    pub sites: Mutex<Sites>,
    /// For the next page. There is never more than one.
    spare: Mutex<Option<Process>>,
}

impl Scripts {
    pub fn new(gate: Arc<Gate>, storage: Storage, databases: Databases, sites: Sites) -> Self {
        Self {
            gate,
            peers: Peers::new(storage),
            ports: Arc::default(),
            databases,
            sites: Mutex::new(sites),
            spare: Mutex::default(),
        }
    }

    /// Starts a process for a page that will probably come soon. It gets everything ready that is the same for all pages.
    pub fn expect_page(&self) {
        let mut spare = lock(&self.spare);
        if !spare.as_mut().is_some_and(Process::is_running) {
            // If this goes wrong, the page will say so when it comes.
            *spare = Process::start(self.gate.shows_log).ok();
        }
    }

    fn process(&self) -> io::Result<Process> {
        let spare = lock(&self.spare).take();
        let spare = spare.and_then(|mut spare| spare.is_running().then_some(spare));
        spare.map_or_else(|| Process::start(self.gate.shows_log), Ok)
    }

    /// The same for a page that others know nothing of, unless they talk to each other. This remembers
    /// nothing.
    pub fn stranger(&self) -> Self {
        Self {
            ports: self.ports.clone(),
            ..Self::new(
                self.gate.clone(),
                Storage::default(),
                self.databases.forgetful(),
                Sites::open(None),
            )
        }
    }
}

/// A page with scripts that is running.
pub struct Live {
    process: Process,
    office: Arc<Office>,
    messages: Receiver<FromPage>,
    /// Messages that arrived when nobody could use them yet.
    kept: VecDeque<FromPage>,
    /// Those that have to wait until the user looks at the page.
    held: Vec<FromPage>,
    /// What the page has been told about other windows.
    glimpses: Vec<(Window, Glimpse)>,
    /// Whether the process has ended.
    is_over: bool,
    size: (usize, usize),
    is_shown: bool,
    row: usize,
    /// How far the areas have scrolled that do so by themselves, as the page knows it.
    panes: HashMap<NodeId, usize>,
    /// How often it has been told that.
    scrolls: u32,
    /// How many things that the user did the page has been told of.
    pub told: u32,
    /// How much of what has happened in its frames the page knew when it last had nothing left to do.
    heard: u32,
    /// When the user last clicked or typed something on the page.
    touched: Option<Instant>,
    /// Whether the user has entered something, which would be lost if the page went away.
    pub is_used: bool,
}

/// Does what a page asks for.
struct Office {
    scripts: Arc<Scripts>,
    asker: Mutex<Asker>,
    mail: Arc<Mail>,
    /// The page as others of its site know it.
    peer: Arc<Peer>,
    berth: Berth,
    requests: Mutex<HashMap<u32, Running>>,
    sockets: Arc<Sockets>,
    runtime: Handle,
    /// Whether this is a PDF, which has nothing to ask for.
    is_paper: bool,
}

/// A request that has no answer yet, or not all of it.
struct Running {
    task: AbortHandle,
    /// How much of the answer the page has not read yet.
    unread: Arc<Backlog>,
}

/// A page to run.
pub struct Source {
    pub markup: Markup,
    /// The stylesheet that hides ads.
    pub hiding: String,
    pub has_pictures: bool,
    /// Whether the user prefers dark pages.
    pub is_dark: bool,
    /// How many pixels there are for one of the page, if the terminal can draw pictures itself.
    pub density: Option<f32>,
    /// Whether the terminal can draw large letters, for titles.
    pub has_large_titles: bool,
    /// The page as others know it.
    pub asker: Asker,
    /// What the pages of the tab have stored.
    pub session: Arc<Memory>,
    pub ground: Ground,
    pub rows: usize,
    pub framing: Option<Framing>,
    pub opener: Option<Opener>,
    /// The address that the page knows the user to have come from.
    pub referrer: String,
    /// Set if this is a PDF. It can do nothing but draw itself then.
    pub paper: Option<wire::Paper>,
}

impl Live {
    pub fn start(scripts: Arc<Scripts>, source: Source) -> Result<Self, String> {
        let explain = |error: io::Error| format!("could not run the page: {error}");
        let Source {
            markup,
            hiding,
            has_pictures,
            is_dark,
            density,
            has_large_titles,
            asker,
            session,
            ground,
            rows,
            framing,
            opener,
            referrer,
            paper,
        } = source;
        let is_paper = paper.is_some();
        let known = opener.iter().map(|it| (Window::Opener, it.glimpse.clone()));
        let glimpses = known.collect();
        let cols = ground.cols;
        let shows_log = scripts.gate.shows_log;
        let mut process = scripts.process().map_err(explain)?;
        let ours = process.connection.take();
        let ours = ours.ok_or("the page is already running")?;

        let (to, outgoing) = mpsc::channel();
        let (sender, messages) = channel(WAITING);
        let mail = Arc::new(Mail::new(to.clone()));
        let page = asker.page.clone();
        let start = |local, session| Start {
            url: page.to_string(),
            markup,
            hiding,
            has_pictures,
            referrer,
            cols,
            rows,
            local,
            session,
            user_agent: USER_AGENT.into(),
            time_zone: time_zone().unwrap_or_default(),
            shows_log,
            secret: scripts.databases.secret(),
            background: ground.color,
            is_ground_dark: ground.is_dark,
            is_dark,
            has_backdrops: ground.has_backdrops,
            density,
            has_large_titles,
            has_panes: ground.has_panes,
            framing,
            opener,
            paper,
        };
        let start = |local, session| ToPage::Start(Box::new(start(local, session)));
        let peer = scripts.peers.join(&page, session, mail.clone(), start);
        let berth = scripts.ports.join(mail.clone());
        let office = Arc::new(Office {
            scripts,
            asker: Mutex::new(asker),
            sockets: Sockets::new(to),
            mail: mail.clone(),
            peer,
            berth,
            requests: Mutex::default(),
            runtime: Handle::current(),
            is_paper,
        });
        // Both threads end when the connection closes.
        let mut writing = ours.try_clone().map_err(explain)?;
        // The other one keeps the office, which has what this waits for.
        let mail = Arc::downgrade(&mail);
        thread::spawn(move || {
            while let Ok(message) = outgoing.recv() {
                if wire::write(&mut writing, &message).is_err() {
                    break;
                }
                if let Some(mail) = mail.upgrade() {
                    mail.arrived(&message);
                }
            }
        });
        let reader = office.clone();
        thread::spawn(move || {
            reader.listen(ours, &sender);
            // There may be nobody left who could talk to the servers.
            reader.sockets.set_shown(false);
            reader.stop_requests();
        });
        Ok(Self {
            process,
            office,
            messages,
            kept: VecDeque::new(),
            held: Vec::new(),
            glimpses,
            is_over: false,
            size: (cols, rows),
            is_shown: true,
            row: 0,
            panes: HashMap::new(),
            scrolls: 0,
            told: 0,
            heard: 0,
            touched: None,
            is_used: false,
        })
    }

    /// The next message from the page. Gives nothing once, when its process has ended, and never
    /// anything after that.
    pub fn poll_message(&mut self, cx: &mut Context) -> Poll<Option<FromPage>> {
        if let Some(message) = self.kept.pop_front() {
            return Poll::Ready(Some(message));
        }
        if self.is_over {
            return Poll::Pending;
        }
        let message = self.messages.poll_recv(cx);
        self.is_over = matches!(message, Poll::Ready(None));
        message
    }

    /// Whether its process has ended.
    pub fn is_over(&self) -> bool {
        self.is_over
    }

    /// Puts messages back that will be of use later.
    pub fn keep(&mut self, messages: impl IntoIterator<Item = FromPage>) {
        self.kept.extend(messages);
    }

    /// Puts a message away until the user looks at the page.
    pub fn hold(&mut self, message: FromPage) {
        /// More than this would only be noise.
        const MOST_HELD: usize = 20;
        if !matches!(message, FromPage::Say(_)) {
            // The page waits for an answer to these, so there is only one of each kind.
            let kind = discriminant(&message);
            self.held.retain(|other| discriminant(other) != kind);
        } else if self.held.len() >= MOST_HELD {
            return;
        }
        self.held.push(message);
    }

    /// Gives the messages back that have waited for the user.
    pub fn release(&mut self) {
        for message in self.held.drain(..).rev() {
            self.kept.push_front(message);
        }
    }

    /// Tells the page about another window if it does not know that yet.
    pub fn glimpse(&mut self, window: Window, glimpse: Glimpse) {
        match self.glimpses.iter_mut().find(|(other, _)| *other == window) {
            Some((_, known)) if *known == glimpse => return,
            Some((_, known)) => *known = glimpse.clone(),
            None => self.glimpses.push((window.clone(), glimpse.clone())),
        }
        self.tell(ToPage::Glimpse { window, glimpse });
    }

    pub fn tell(&mut self, message: ToPage) {
        if message.is_input() {
            self.told = self.told.wrapping_add(1);
        }
        if matches!(
            message,
            ToPage::Click(_) | ToPage::Type(_) | ToPage::Choose { .. }
        ) {
            self.touched = Some(Instant::now());
        }
        let is_entry = |message: &ToPage| {
            matches!(
                message,
                ToPage::Type(_) | ToPage::Choose { .. } | ToPage::Attach { .. }
            )
        };
        self.is_used |= is_entry(&message);
        self.office.tell(message);
    }

    /// How many rows of it are on screen.
    pub fn rows(&self) -> usize {
        self.size.1
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        if self.size != (cols, rows) {
            self.size = (cols, rows);
            self.tell(ToPage::Resize { cols, rows });
        }
    }

    /// Whether the user has just done something, so that the page may ask for a file. It can only
    /// do that once, or the user could not get away from it.
    pub fn take_touch(&mut self) -> bool {
        let is_touched = self.is_touched();
        self.touched = None;
        is_touched
    }

    /// Whether the page may open a window. It can also do that once, and it has more time, because many
    /// ask a server first. The user sees what comes of it anyway.
    pub fn take_opening(&mut self) -> bool {
        const PATIENCE: Duration = Duration::from_secs(30);
        let touched = self.touched.take();
        touched.is_some_and(|time| time.elapsed() < PATIENCE)
    }

    /// Whether the user has just done something, without using that up.
    pub fn is_touched(&self) -> bool {
        const RECENT: Duration = Duration::from_secs(5);
        self.touched.is_some_and(|time| time.elapsed() < RECENT)
    }

    /// Passes on a message from another page.
    pub fn post(&mut self, posted: Posted) {
        self.office.berth.post(posted);
    }

    /// The page has nothing left to do, and has heard of so many things in its frames.
    pub fn settle(&mut self, heard: u32) {
        self.heard = heard;
    }

    /// Whether it has said that after everything that has happened in its frames, and that other pages have
    /// said to it.
    pub fn knows_all(&self) -> bool {
        self.office.mail.sent_from_frames() == self.heard
    }

    /// The page as servers know it now.
    pub fn asker(&self) -> Asker {
        lock(&self.office.asker).clone()
    }

    /// Pages that nobody looks at stand still.
    pub fn set_shown(&mut self, is_shown: bool) {
        if self.is_shown != is_shown {
            self.is_shown = is_shown;
            self.tell(ToPage::Shown(is_shown));
            self.office.peer.set_shown(is_shown);
            self.office.sockets.set_shown(is_shown);
        }
    }

    pub fn scroll(&mut self, row: usize) {
        if self.row != row {
            self.start_at(row);
        }
    }

    /// The same for a drawing that has other rows than the last one.
    pub fn start_at(&mut self, row: usize) {
        self.row = row;
        self.tell(ToPage::Scroll(row));
    }

    /// Tells the page how far its areas have scrolled.
    pub fn scroll_panes(&mut self, panes: &[Pane]) {
        for pane in panes.iter().filter(|pane| pane.pin.is_none()) {
            if self.panes.insert(pane.node, pane.scroll) != Some(pane.scroll) {
                self.scrolls = self.scrolls.wrapping_add(1);
                self.tell(ToPage::ScrollPane {
                    node: pane.node,
                    row: pane.scroll,
                    is_end: pane.scroll == pane.last(),
                });
            }
        }
    }

    /// Learns where the areas are in a new drawing of the page. Tells whether that knows of everything that the
    /// user has done with them.
    pub fn note_panes(&mut self, panes: &[Pane], scrolls: u32) -> bool {
        let is_new = self.scrolls == scrolls;
        if is_new {
            let panes = panes.iter().map(|pane| (pane.node, pane.scroll));
            self.panes = panes.collect();
        }
        is_new
    }

    /// Goes to an address that the page has added to the history.
    pub fn visit(&mut self, entry: u32, url: &Url) {
        lock(&self.office.asker).page = url.clone();
        let url = url.to_string();
        self.tell(ToPage::Visit { entry, url });
    }

    /// Whether the page still has to get everything new.
    #[cfg(test)]
    pub fn renews(&self) -> bool {
        lock(&self.office.asker).reuse != Reuse::Allowed
    }

    /// Ends the process as if it had crashed.
    #[cfg(test)]
    pub fn crash(&mut self) {
        self.process.child.kill().unwrap();
    }

    /// The most memory that the page has used, in megabytes.
    pub fn memory(&self) -> Option<u64> {
        let file = format!("/proc/{}/status", self.process.child.id());
        let status = std::fs::read_to_string(file).ok()?;
        let line = status
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))?;
        let kilobytes: u64 = line.trim().strip_suffix(" kB")?.parse().ok()?;
        Some(kilobytes >> 10)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.office.stop_requests();
        self.office.sockets.set_shown(false);
    }
}

impl Office {
    fn tell(&self, message: ToPage) {
        self.mail.send(message);
    }

    /// Handles what the page says until it ends.
    fn listen(self: &Arc<Self>, mut from: UnixStream, viewer: &Sender<FromPage>) {
        // One can wait for another one, so each has a thread here. It ends when nobody can ask it any
        // more.
        let mut readers = HashMap::new();
        while let Ok(message) = wire::read::<FromPage>(&mut from) {
            if self.is_paper && !message.is_from_paper() {
                return;
            }
            let asker = lock(&self.asker).clone();
            let jar = asker.jar(&self.scripts.gate.client);
            let page = asker.page.clone();
            match message {
                FromPage::Fetch(fetch) => self.fetch(fetch),
                FromPage::Cancel(id) => {
                    if let Some(request) = lock(&self.requests).remove(&id) {
                        request.task.abort();
                    }
                }
                FromPage::Connect(wish) => {
                    let gate = self.scripts.gate.clone();
                    let asker = lock(&self.asker).clone();
                    self.sockets.connect(gate, asker, wish, &self.runtime);
                }
                FromPage::Listen(wish) => {
                    let gate = self.scripts.gate.clone();
                    let asker = lock(&self.asker).clone();
                    self.sockets.listen(gate, asker, wish, &self.runtime);
                }
                FromPage::Transmit { id, message } => self.sockets.transmit(id, message),
                FromPage::Heard { id, bytes } => {
                    self.sockets.heard(id, bytes);
                    if let Some(request) = lock(&self.requests).get(&id) {
                        request.unread.done(bytes);
                    }
                }
                FromPage::HangUp { id, goodbye } => self.sockets.hang_up(id, goodbye),
                FromPage::Cookies => self.tell(ToPage::Cookies(jar.for_scripts(&page))),
                FromPage::SetCookie(cookie) => jar.set_for_script(&page, &cookie),
                FromPage::Store(store) => self.scripts.peers.store(&self.peer, &page, store),
                FromPage::Broadcast(said) => self.scripts.peers.broadcast(&self.peer, &said),
                FromPage::Port(message) => self.berth.say(message),
                // Which fonts there are is none of a page's business.
                FromPage::Font(wish) if self.is_paper => {
                    self.tell(ToPage::Font(typefaces::find(&wish)))
                }
                FromPage::ClosePort(port) => self.berth.close(port),
                FromPage::Database { asker, wish } => {
                    if readers.len() >= MAX_READERS && !readers.contains_key(&asker) {
                        return;
                    }
                    let reader = readers
                        .entry(asker)
                        .or_insert_with(|| self.read(asker, page));
                    // This is only gone if something is very wrong. The page waits forever then.
                    let _ = reader.send(Some(wish));
                }
                FromPage::LeaveDatabases(asker) => {
                    if let Some(reader) = readers.get(&asker) {
                        let _ = reader.send(None);
                    }
                }
                FromPage::Gone(asker) => {
                    readers.remove(&asker);
                }
                mut message => {
                    if let FromPage::Post(post) = &mut message {
                        // What the page says to the other ends after this waits for them.
                        post.ports = self.berth.take(&post.ports);
                    }
                    if let FromPage::Entry { url, .. } = &message {
                        match own_address(&page, url) {
                            Some(url) => lock(&self.asker).page = url,
                            // The engine does not let scripts do this.
                            None => return,
                        }
                    }
                    if matches!(message, FromPage::Settled(_)) {
                        // The user only wanted everything new while the page was loading.
                        lock(&self.asker).reuse = Reuse::Allowed;
                    }
                    if !message.is_valid() || viewer.blocking_send(message).is_err() {
                        return;
                    }
                }
            }
        }
    }

    /// Starts to answer what a page or one of its workers wants with its databases. Nothing means that
    /// it does not want to change them for now.
    fn read(self: &Arc<Self>, asker: u32, page: Url) -> mpsc::SyncSender<Option<DatabaseWish>> {
        // Whoever asks waits for the answer, unless it is up to no good.
        let (sender, wishes) = mpsc::sync_channel(4);
        let office = self.clone();
        thread::spawn(move || {
            let mut reader = Reader::default();
            while let Ok(wish) = wishes.recv() {
                let Some(wish) = wish else {
                    reader.leave();
                    continue;
                };
                let databases = &office.scripts.databases;
                let reply = databases.answer(&page, &mut reader, wish);
                office.tell(ToPage::Database { asker, reply });
            }
        });
        sender
    }

    fn fetch(self: &Arc<Self>, fetch: Fetch) {
        let id = fetch.id;
        let mut requests = lock(&self.requests);
        if requests.len() >= MAX_REQUESTS {
            let result = Err("the page asks for too much at once".into());
            return self.tell(ToPage::Answer { id, result });
        }
        let office = self.clone();
        let asker = lock(&self.asker).clone();
        let unread = Arc::new(Backlog::new(MOST_UNREAD));
        let backlog = unread.clone();
        let task = self.runtime.spawn(async move {
            let last = if fetch.in_parts {
                office.pass_on(&asker, fetch, &backlog).await
            } else {
                let result = office.scripts.gate.fetch(&asker, fetch).await;
                ToPage::Answer { id, result }
            };
            // Waits until the request is in the list below.
            lock(&office.requests).remove(&id);
            office.tell(last);
        });
        let task = task.abort_handle();
        requests.insert(id, Running { task, unread });
    }

    fn stop_requests(&self) {
        for (_, request) in lock(&self.requests).drain() {
            request.task.abort();
        }
    }

    /// Gives the page an answer while it arrives, except for the last message.
    async fn pass_on(&self, asker: &Asker, fetch: Fetch, unread: &Backlog) -> ToPage {
        let id = fetch.id;
        let (answer, arriving) = match self.open(asker, fetch).await {
            Ok(opened) => opened,
            Err(error) => {
                let result = Err(error);
                return ToPage::Answer { id, result };
            }
        };
        let result = Ok(answer);
        let Some(mut arriving) = arriving else {
            return ToPage::Answer { id, result };
        };
        self.tell(ToPage::Answer { id, result });
        loop {
            unread.room().await;
            let part = match arriving.next().await {
                Ok(Some(part)) => part,
                Ok(None) => {
                    let more = More::End;
                    return ToPage::More { id, more };
                }
                Err(error) => {
                    let more = More::Lost(error);
                    return ToPage::More { id, more };
                }
            };
            unread.add(part.len());
            let more = More::Part(part.into());
            self.tell(ToPage::More { id, more });
        }
    }

    /// Asks a server for the page, and tells it from time to time how much has been sent.
    async fn open(
        &self,
        asker: &Asker,
        fetch: Fetch,
    ) -> Result<(Answer, Option<Arriving>), String> {
        const STEP: Duration = Duration::from_millis(200);
        let id = fetch.id;
        // Other requests do not need the permission of the site that gets them.
        let is_watched = fetch.is_watched && fetch.purpose == Purpose::Data;
        let sent = Sent::default();
        let mut work = pin!(self.scripts.gate.open(asker, fetch, sent.clone()));
        if !is_watched {
            return work.await;
        }
        let mut told = 0;
        loop {
            if let Ok(result) = timeout(STEP, work.as_mut()).await {
                return result;
            }
            let bytes = sent.load(Ordering::Relaxed);
            if bytes > told {
                told = bytes;
                self.tell(ToPage::Sent { id, bytes });
            }
        }
    }
}

/// An address that a page gives itself, which has to belong to the same site.
fn own_address(page: &Url, url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    let is_same = match (page.origin(), url.origin()) {
        (Origin::Opaque(_), Origin::Opaque(_)) => {
            page.scheme() == url.scheme() && page.path() == url.path()
        }
        (page, url) => page == url,
    };
    is_same.then_some(url)
}

/// The request for a page that another page wants to go to.
pub fn request(page: &Url, open: Open) -> Result<Request, String> {
    // Pages only send whole addresses, so their character set makes no difference.
    let url = Place::of(page).resolve(&open.url)?;
    Ok(match open.form {
        Some((content_type, body)) if url.scheme() != "file" => {
            forms::post(page, url, content_type, body)
        }
        _ => forms::follow(page, url),
    })
}

/// The name of the user's time zone, such as `Europe/Berlin`.
fn time_zone() -> Option<String> {
    if let Ok(name) = std::env::var("TZ") {
        return Some(name.trim_start_matches(':').to_owned()).filter(|name| !name.is_empty());
    }
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let (_, name) = link.to_str()?.split_once("zoneinfo/")?;
    Some(name.to_owned())
}

/// What the process of a page does from start to end.
pub fn run_page() -> ExitCode {
    let result = sandbox::enter().and_then(|()| {
        // SAFETY: Ocelot has put the connection there, and nothing else uses it.
        let connection = Arc::new(unsafe { File::from_raw_fd(0) });
        let run = move || script::run(connection.clone(), Box::new(connection));
        let page = thread::Builder::new().stack_size(script::STACK).spawn(run);
        let page = page.map_err(|error| error.to_string())?;
        page.join()
            .unwrap_or_else(|_| Err("the page crashed".into()))
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ocelot: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
