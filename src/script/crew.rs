//! The threads that run the scripts of a page: its own, and one for each of its workers. They all talk
//! to Ocelot through the same connection. Nothing of a script can be in two of them, so what they send
//! each other are copies.

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::engine::{Inbox, Outbox};
use super::worker;
use crate::crypto::{Answer, Secret};
use crate::film::{Made, Recipe, Reel};
use crate::page::guarded;
use crate::wire::{
    self, Broadcast, FromPage, Kind, MAX_SENT, More, PortMessage, SocketNews, ToPage,
};

/// The number of the page's own thread. Those of workers are never used again.
pub const PAGE: u32 = 0;
/// How many workers can be there at the same time. No useful page comes near this.
const MOST_WORKERS: usize = 64;
/// How many bytes the files can have that scripts have given an address.
const MOST_KEPT: usize = 512 << 20;

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a thread is told.
pub enum News {
    Ocelot(ToPage),
    Crew(Word),
}

/// What a thread hears from another one.
pub enum Word {
    /// From the worker with this number, which this thread has started.
    Worker(u32, Parcel),
    /// From the thread that has started this worker.
    Boss(Parcel),
    /// For the port with this number.
    Port(u32, Parcel),
    /// For everyone who listens to the channel with this name.
    Channel(String, Parcel),
    /// Nobody in this worker has dealt with an error.
    Problem(u32, String),
    /// This worker could not start.
    Failed(u32, String),
    /// This worker has ended itself.
    Over(u32),
    /// The result of a calculation that this thread has asked for, by its number.
    Calculated(u32, Answer),
    /// A stylesheet or picture of the page has been read, by its address, and whether it is of any use.
    Read(String, Kind, bool),
}

/// A message as `web/workers.js` packs it.
pub struct Parcel {
    pub text: String,
    pub bytes: Vec<u8>,
    /// The numbers of the ports that go along.
    pub ports: Vec<u32>,
}

impl Parcel {
    /// Whether it is too much for another process.
    pub fn is_too_long(&self) -> bool {
        self.text.len() + self.bytes.len() > MAX_SENT
    }
}

/// What a new worker does.
pub struct Job {
    pub url: String,
    /// What the addresses in its script are relative to.
    pub base: String,
    pub name: String,
    pub is_module: bool,
    /// The script, if it does not come from a server.
    pub code: Option<String>,
}

/// What all threads know from the start.
pub struct Facts {
    pub user_agent: String,
    pub time_zone: String,
    pub shows_log: bool,
    pub secret: Secret,
}

struct Member {
    to: Sender<News>,
    boss: u32,
    status: Arc<Status>,
}

/// What others can see of a thread.
#[derive(Default)]
pub struct Status {
    is_over: AtomicBool,
    /// How much of what it was told it has not dealt with yet.
    unheard: AtomicUsize,
    /// Whether it waits for something that will come soon.
    is_waiting: AtomicBool,
    /// Since when it has had something to do, if it has.
    busy: Mutex<Option<Instant>>,
}

/// A file with an address that starts with `blob:`.
struct Kept {
    owner: u32,
    kind: String,
    content: Arc<Vec<u8>>,
}

pub struct Crew {
    pub facts: Facts,
    out: Mutex<Box<dyn Write + Send>>,
    /// The number of the last request or connection.
    last_request: AtomicU32,
    /// Which workers wait for something, by the number of the request or connection.
    askers: Mutex<HashMap<u32, u32>>,
    members: Mutex<HashMap<u32, Member>>,
    last_member: AtomicU32,
    /// How many threads there are, with those of workers that have to end. Changes are signalled.
    threads: Mutex<usize>,
    has_ended: Condvar,
    /// Which thread has each port. Nothing if it is in another page.
    ports: Mutex<HashMap<u32, Option<u32>>>,
    last_port: AtomicU32,
    files: Mutex<HashMap<String, Kept>>,
    is_hidden: AtomicBool,
    /// Workers sleep on this while the page is hidden.
    sleeping: Mutex<()>,
    wake: Condvar,
    /// Whether Ocelot no longer listens, so that everything has to end.
    is_closed: AtomicBool,
}

impl Status {
    /// Something has come up.
    fn wake(&self) {
        self.unheard.fetch_add(1, Ordering::Relaxed);
        lock(&self.busy).get_or_insert_with(Instant::now);
    }

    /// The thread has dealt with this many things, and has nothing to do for now.
    pub fn rest(&self, heard: usize, is_waiting: bool) {
        self.is_waiting.store(is_waiting, Ordering::Relaxed);
        let mut busy = lock(&self.busy);
        let before = self.unheard.fetch_sub(heard, Ordering::Relaxed);
        if before == heard && !is_waiting {
            *busy = None;
        } else {
            busy.get_or_insert_with(Instant::now);
        }
    }

    /// Whether there is a result to wait for. Some workers never have one.
    fn is_busy(&self) -> bool {
        const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
        lock(&self.busy).is_some_and(|since| since.elapsed() < PATIENCE)
    }
}

impl Crew {
    /// Gives also the inbox of the page's own thread.
    pub fn new(out: Box<dyn Write + Send>, facts: Facts) -> (Arc<Self>, Inbox) {
        let (to, news) = channel();
        let page = Member {
            to,
            boss: PAGE,
            status: Arc::default(),
        };
        let crew = Self {
            facts,
            out: Mutex::new(out),
            last_request: AtomicU32::new(0),
            askers: Mutex::default(),
            members: Mutex::new([(PAGE, page)].into()),
            last_member: AtomicU32::new(PAGE),
            threads: Mutex::new(0),
            has_ended: Condvar::new(),
            ports: Mutex::default(),
            last_port: AtomicU32::new(0),
            files: Mutex::default(),
            is_hidden: AtomicBool::new(false),
            sleeping: Mutex::new(()),
            wake: Condvar::new(),
            is_closed: AtomicBool::new(false),
        };
        (Arc::new(crew), Inbox::new(news))
    }

    pub fn send(&self, message: &FromPage) {
        if wire::write(&mut *lock(&self.out), message).is_err() {
            self.close();
        }
    }

    /// Works out how a picture moves and sends that, while the scripts of the page go on.
    pub fn film(self: &Arc<Self>, reel: Reel, recipe: Option<Recipe>) {
        let crew = self.clone();
        let work = move || {
            let is_wanted = || !crew.is_closed.load(Ordering::Relaxed);
            let made = recipe.map_or(Ok(Made::Gone), |recipe| guarded(|| recipe.make(is_wanted)));
            let made = made.unwrap_or(Made::Nothing);
            crew.send(&FromPage::Filmed { reel, made });
        };
        // Without room for another thread, the picture stands still.
        let _ = thread::Builder::new().spawn(work);
    }

    /// Ends all threads.
    pub fn close(&self) {
        self.is_closed.store(true, Ordering::Relaxed);
        // This lets go of the threads that wait for news.
        lock(&self.members).clear();
        self.wake_all();
    }

    /// A number for a request or connection.
    pub fn next_request(&self, asker: u32) -> u32 {
        let id = self.last_request.fetch_add(1, Ordering::Relaxed) + 1;
        if asker != PAGE {
            lock(&self.askers).insert(id, asker);
        }
        id
    }

    /// Nothing more will come for this request or connection.
    pub fn forget_request(&self, id: u32) {
        lock(&self.askers).remove(&id);
    }

    /// Gives what Ocelot says to the thread that it is for.
    pub fn hand_out(&self, message: ToPage) {
        let message = match message {
            ToPage::Broadcast(Broadcast { name, text, bytes }) => {
                let ports = Vec::new();
                return self.say_to_channel(None, &name, &Parcel { text, bytes, ports });
            }
            ToPage::Port(message) => {
                self.take_in(&message.ports);
                let parcel = Parcel {
                    text: message.text,
                    bytes: message.bytes,
                    ports: message.ports,
                };
                self.say_to_port(message.port, parcel);
                // The page itself counts these, whoever gets them.
                ToPage::Port(PortMessage::default())
            }
            ToPage::Posted(posted) => {
                self.take_in(&posted.ports);
                ToPage::Posted(posted)
            }
            message => message,
        };
        let (id, is_last) = match &message {
            ToPage::Answer { id, result } => {
                let is_whole = result.as_ref().is_ok_and(|answer| answer.is_whole);
                (*id, is_whole || result.is_err())
            }
            ToPage::More { id, more } => (*id, !matches!(more, More::Part(_))),
            ToPage::Socket { id, news } => {
                use SocketNews::{Closed, Lost, Refused};
                (*id, matches!(news, Closed(_) | Lost(_) | Refused(_)))
            }
            ToPage::Sent { id, .. } => (*id, false),
            ToPage::Database { asker, .. } => {
                self.tell(*asker, News::Ocelot(message));
                return;
            }
            _ => {
                if let ToPage::Shown(is_shown) = &message {
                    self.is_hidden.store(!is_shown, Ordering::Relaxed);
                    self.wake_all();
                }
                self.tell(PAGE, News::Ocelot(message));
                return;
            }
        };
        let asker = lock(&self.askers).get(&id).copied().unwrap_or(PAGE);
        self.tell(asker, News::Ocelot(message));
        if is_last {
            self.forget_request(id);
        }
    }

    fn tell(&self, member: u32, news: News) {
        if let Some(member) = lock(&self.members).get(&member) {
            member.status.wake();
            // A thread that has just ended does not need to know.
            let _ = member.to.send(news);
        }
    }

    /// Says something to another thread, and gives it the ports that go along.
    pub fn say(&self, member: u32, word: Word) {
        if let Word::Worker(_, parcel)
        | Word::Boss(parcel)
        | Word::Port(_, parcel)
        | Word::Channel(_, parcel) = &word
        {
            let mut ports = lock(&self.ports);
            for port in &parcel.ports {
                ports.insert(*port, Some(member));
            }
        }
        self.tell(member, News::Crew(word));
    }

    /// Says something to the thread that has started this one.
    pub fn say_to_boss(&self, me: u32, word: Word) {
        let boss = lock(&self.members).get(&me).map(|member| member.boss);
        if let Some(boss) = boss {
            self.say(boss, word);
        }
    }

    /// Says something to a port, wherever that is. Nobody hears it if it is closed.
    pub fn say_to_port(&self, port: u32, parcel: Parcel) {
        let place = lock(&self.ports).get(&port).copied();
        match place {
            Some(Some(member)) => self.say(member, Word::Port(port, parcel)),
            Some(None) if !parcel.is_too_long() => {
                let ports = parcel.ports.clone();
                let message = FromPage::Port(PortMessage {
                    port,
                    text: parcel.text,
                    bytes: parcel.bytes,
                    ports: parcel.ports,
                });
                self.send_away(&ports, &message);
            }
            _ => self.close_ports(&parcel.ports),
        }
    }

    /// Whether the thread `me` has a port, or will get it soon.
    pub fn has_port(&self, me: u32, port: u32) -> bool {
        lock(&self.ports).get(&port) == Some(&Some(me))
    }

    /// Sends these ports to another page with a message.
    pub fn send_away(&self, ports: &[u32], message: &FromPage) {
        let mut all = lock(&self.ports);
        all.extend(ports.iter().map(|port| (*port, None)));
        // Ocelot has to get this before anything that other threads say to the ports from now on.
        self.send(message);
    }

    /// These ports come from another page.
    fn take_in(&self, ports: &[u32]) {
        let mut all = lock(&self.ports);
        for port in ports {
            all.insert(*port, Some(PAGE));
            // The other end is somewhere else, unless it has come here before.
            all.entry(port ^ 1).or_insert(None);
        }
    }

    /// Says something to all threads, or to all others if one of them says it. Ports cannot be in more
    /// than one of them.
    pub fn say_to_channel(&self, me: Option<u32>, name: &str, parcel: &Parcel) {
        let mut others: Vec<_> = lock(&self.members).keys().copied().collect();
        others.retain(|other| Some(*other) != me);
        for other in others {
            let parcel = Parcel {
                text: parcel.text.clone(),
                bytes: parcel.bytes.clone(),
                ports: Vec::new(),
            };
            self.say(other, Word::Channel(name.to_owned(), parcel));
        }
    }

    /// Whether a worker has something to do that may change the page.
    pub fn is_busy(&self) -> bool {
        let members = lock(&self.members);
        let mut workers = members.iter().filter(|(number, _)| **number != PAGE);
        workers.any(|(_, member)| member.status.is_busy())
    }

    /// Makes two ports that belong together, and gives the number of the first one. That of the
    /// other one is higher by one.
    pub fn new_ports(&self, owner: u32) -> u32 {
        let first = self.last_port.fetch_add(2, Ordering::Relaxed) + 2;
        lock(&self.ports).extend([(first, Some(owner)), (first + 1, Some(owner))]);
        first
    }

    /// Closes ports that nobody gets.
    pub fn close_ports(&self, ports: &[u32]) {
        ports.iter().for_each(|port| self.close_port(*port));
    }

    pub fn close_port(&self, port: u32) {
        let mut ports = lock(&self.ports);
        ports.remove(&port);
        let is_far = ports.get(&(port ^ 1)) == Some(&None);
        if is_far {
            ports.remove(&(port ^ 1));
        }
        drop(ports);
        if is_far {
            self.send(&FromPage::ClosePort(port));
        }
    }

    /// Keeps a file under an address, unless there is no room.
    pub fn keep_file(&self, owner: u32, url: String, kind: String, content: Vec<u8>) -> bool {
        let mut files = lock(&self.files);
        let size: usize = files.values().map(|file| file.content.len()).sum();
        if size + content.len() > MOST_KEPT {
            return false;
        }
        let content = Arc::new(content);
        let file = Kept {
            owner,
            kind,
            content,
        };
        files.insert(url, file);
        true
    }

    /// The type and the content of a file.
    pub fn file(&self, url: &str) -> Option<(String, Arc<Vec<u8>>)> {
        let files = lock(&self.files);
        let file = files.get(url)?;
        Some((file.kind.clone(), file.content.clone()))
    }

    pub fn drop_file(&self, url: &str) {
        lock(&self.files).remove(url);
    }

    /// Starts a worker and gives its number, unless there are too many.
    pub fn hire(self: &Arc<Self>, boss: u32, job: Job) -> Option<u32> {
        self.wait_for_room()?;
        let number = self.last_member.fetch_add(1, Ordering::Relaxed) + 1;
        let (to, news) = channel();
        let status = Arc::<Status>::default();
        // It has to do its job.
        status.wake();
        let member = Member {
            to,
            boss,
            status: status.clone(),
        };
        let mut members = lock(&self.members);
        // Someone may have ended this thread in the meantime.
        if !members.contains_key(&boss) {
            return None;
        }
        members.insert(number, member);
        drop(members);
        *lock(&self.threads) += 1;
        // If the thread cannot start, this goes away again as well.
        let place = Place {
            crew: self.clone(),
            number,
        };
        let outbox = Outbox::new(self.clone(), number, status);
        let work = move || {
            let _place = place;
            worker::run(outbox, Inbox::new(news), &job);
        };
        let thread = thread::Builder::new().stack_size(worker::STACK).spawn(work);
        thread.ok().map(|_| number)
    }

    /// Waits a little for workers that are about to end, if there are too many.
    fn wait_for_room(&self) -> Option<()> {
        const PATIENCE: Duration = Duration::from_secs(1);
        if lock(&self.members).len() > MOST_WORKERS {
            return None;
        }
        let threads = lock(&self.threads);
        let is_full = |threads: &mut usize| *threads >= MOST_WORKERS;
        let result = self
            .has_ended
            .wait_timeout_while(threads, PATIENCE, is_full);
        let is_late = result.unwrap_or_else(PoisonError::into_inner).1.timed_out();
        (!is_late).then_some(())
    }

    /// Ends a worker and all those that it has started.
    pub fn dismiss(&self, number: u32) {
        if number == PAGE {
            return;
        }
        let mut members = lock(&self.members);
        let mut gone = vec![number];
        while let Some(number) = gone.pop() {
            if let Some(member) = members.remove(&number) {
                member.status.is_over.store(true, Ordering::Relaxed);
            }
            let theirs = members.iter().filter(|(_, member)| member.boss == number);
            gone.extend(theirs.map(|(number, _)| *number));
        }
        drop(members);
        self.wake_all();
    }

    fn wake_all(&self) {
        // Whoever is about to sleep has to notice this.
        let _sleeping = lock(&self.sleeping);
        self.wake.notify_all();
    }

    /// Whether this thread has to end.
    pub fn is_over(&self, status: &Status) -> bool {
        self.is_closed.load(Ordering::Relaxed) || status.is_over.load(Ordering::Relaxed)
    }

    pub fn is_hidden(&self) -> bool {
        self.is_hidden.load(Ordering::Relaxed)
    }

    /// Waits until the user can see the page again.
    pub fn sleep(&self, status: &Status) {
        let sleeping = lock(&self.sleeping);
        let still = |(): &mut ()| self.is_hidden() && !self.is_over(status);
        drop(self.wake.wait_while(sleeping, still));
    }
}

/// A worker's place in the crew. It is given up when the thread ends, whatever the reason is.
struct Place {
    crew: Arc<Crew>,
    number: u32,
}

impl Drop for Place {
    fn drop(&mut self) {
        let Self { crew, number } = self;
        crew.dismiss(*number);
        lock(&crew.askers).retain(|_, asker| asker != number);
        let ports: Vec<_> = lock(&crew.ports)
            .iter()
            .filter(|(_, owner)| **owner == Some(*number))
            .map(|(port, _)| *port)
            .collect();
        crew.close_ports(&ports);
        lock(&crew.files).retain(|_, file| file.owner != *number);
        crew.send(&FromPage::Gone(*number));
        *lock(&crew.threads) -= 1;
        crew.has_ended.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Barrier;
    use std::time::Duration;

    use super::*;
    use crate::wire::{Post, Window};

    /// Keeps what a page would send to Ocelot.
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<u8>>>);

    impl Write for Kept {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            lock(&self.0).write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn nothing_overtakes_a_port_that_leaves_the_page() {
        const ROUNDS: u32 = 3000;
        let kept = Kept::default();
        let facts = Facts {
            user_agent: String::new(),
            time_zone: String::new(),
            shows_log: false,
            secret: Secret::default(),
        };
        let (crew, _inbox) = Crew::new(Box::new(kept.clone()), facts);
        // Another thread talks to each port all the time.
        let start = Arc::new(Barrier::new(2));
        let talker = {
            let (crew, start) = (crew.clone(), start.clone());
            thread::spawn(move || {
                start.wait();
                let port = || crew.last_port.load(Ordering::Relaxed);
                while port() < 2 * ROUNDS {
                    let text = String::new();
                    let (bytes, ports) = (Vec::new(), Vec::new());
                    crew.say_to_port(port(), Parcel { text, bytes, ports });
                }
            })
        };
        start.wait();
        for round in 0..ROUNDS {
            if round % 100 == 0 {
                // A busy computer could run one of the threads after the other.
                thread::sleep(Duration::from_micros(100));
            }
            let ports = vec![crew.new_ports(PAGE)];
            let message = FromPage::Post(Post {
                to: Window::Parent,
                site: "*".into(),
                text: String::new(),
                bytes: Vec::new(),
                ports: ports.clone(),
            });
            crew.send_away(&ports, &message);
        }
        talker.join().unwrap();
        let sent = std::mem::take(&mut *lock(&kept.0));
        let (mut sent, mut gone, mut count) = (sent.as_slice(), 0, 0);
        while !sent.is_empty() {
            match wire::read(&mut sent).unwrap() {
                FromPage::Post(post) => gone = post.ports[0],
                FromPage::Port(message) => {
                    assert!(message.port <= gone, "{} after {gone}", message.port);
                    count += 1;
                }
                _ => {}
            }
        }
        assert!(count > 0);
    }
}
