//! The pages of a site that are open at the same time, in tabs or in frames. They see the same things that
//! are stored, and can say something to all others through channels.
//!
//! The process of each page has a copy of what is stored. Ocelot tells it about all changes of others in the
//! order in which it hears of them itself, so in the end all copies are the same.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};

use url::Url;

use crate::net::lock;
use crate::storage::{Memory, Pair, Storage, owner};
use crate::wire::{Broadcast, Store, Stored, ToPage};

/// The way to the process of a page.
pub struct Mail {
    pub to: mpsc::Sender<ToPage>,
    /// How many bytes of messages from other pages are still on the way.
    waiting: AtomicUsize,
    /// How many messages the page was sent for which [`ToPage::is_from_frames`] says yes.
    from_frames: AtomicU32,
}

/// All pages that can know of each other, if they belong to the same site.
pub struct Peers {
    storage: Storage,
    pages: Mutex<Vec<Weak<Peer>>>,
}

/// One of these pages.
pub struct Peer {
    owner: String,
    /// What the pages of its tab have stored.
    session: Arc<Memory>,
    mail: Arc<Mail>,
    line: Mutex<Line>,
}

/// What a page has to know.
struct Line {
    /// How many changes to what is stored the page has made itself.
    changes: u32,
    /// Pages that nobody looks at stand still, so they only get their messages later.
    is_shown: bool,
    /// The last change of each key, and whether that is kept when Ocelot quits. A change without a key
    /// comes first, because it has replaced all those before it.
    stored: BTreeMap<(bool, Option<String>), Stored>,
    /// How many bytes these take up.
    size: usize,
    said: VecDeque<Broadcast>,
}

impl Mail {
    pub fn new(to: mpsc::Sender<ToPage>) -> Self {
        Self {
            to,
            waiting: AtomicUsize::new(0),
            from_frames: AtomicU32::new(0),
        }
    }

    pub fn send(&self, message: ToPage) {
        if message.is_from_frames() {
            self.from_frames.fetch_add(1, Ordering::Relaxed);
        }
        // A page that has ended does not need to know.
        let _ = self.to.send(message);
    }

    /// Passes on a message from another page. That page can send more than this one has time for, so
    /// what is too much gets lost. Tells whether it was not.
    pub fn post(&self, message: ToPage) -> bool {
        const MOST_WAITING: usize = 64 << 20;
        let weight = weight(&message);
        let has_room = self.waiting.load(Ordering::Relaxed) + weight <= MOST_WAITING;
        if has_room {
            self.waiting.fetch_add(weight, Ordering::Relaxed);
            self.send(message);
        }
        has_room
    }

    pub fn sent_from_frames(&self) -> u32 {
        self.from_frames.load(Ordering::Relaxed)
    }

    /// The page has got this.
    pub fn arrived(&self, message: &ToPage) {
        self.waiting.fetch_sub(weight(message), Ordering::Relaxed);
    }
}

/// How much room a message from another page takes up.
fn weight(message: &ToPage) -> usize {
    match message {
        ToPage::Posted(posted) => posted.text.len() + posted.bytes.len() + 64,
        ToPage::Port(message) => message.weight(),
        ToPage::Broadcast(said) => said.weight(),
        _ => 0,
    }
}

impl Broadcast {
    fn weight(&self) -> usize {
        self.name.len() + self.text.len() + self.bytes.len() + 64
    }
}

impl Stored {
    fn weight(&self) -> usize {
        let len = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        len(&self.store.key) + len(&self.store.value) + self.url.len() + 64
    }
}

impl Peers {
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            pages: Mutex::default(),
        }
    }

    /// Adds a page. The first message to it comes from a function that gets what its site has stored: what
    /// lasts, and what belongs to the tab.
    pub fn join(
        &self,
        page: &Url,
        session: Arc<Memory>,
        mail: Arc<Mail>,
        start: impl FnOnce(Vec<Pair>, Vec<Pair>) -> ToPage,
    ) -> Arc<Peer> {
        // Nobody can change anything until the page is there to hear of it.
        let mut pages = lock(&self.pages);
        mail.send(start(self.storage.lasting(page), session.pairs(page)));
        let line = Line {
            changes: 0,
            is_shown: true,
            stored: BTreeMap::new(),
            size: 0,
            said: VecDeque::new(),
        };
        let peer = Arc::new(Peer {
            owner: owner(page),
            session,
            mail,
            line: Mutex::new(line),
        });
        pages.push(Arc::downgrade(&peer));
        peer
    }

    /// Stores something for a page, and tells the others about it.
    pub fn store(&self, from: &Arc<Peer>, page: &Url, store: Store) {
        self.tell_others(from, |other| {
            if store.is_lasting || Arc::ptr_eq(&other.session, &from.session) {
                other.learn(store.clone(), page);
            }
        });
        lock(&from.line).changes += 1;
        let Store {
            is_lasting,
            key,
            value,
        } = store;
        if is_lasting {
            self.storage.change(page, key, value);
        } else {
            from.session.change(page, key, value);
        }
    }

    /// Tells the other pages of a site what one of them has to say.
    pub fn broadcast(&self, from: &Arc<Peer>, said: &Broadcast) {
        self.tell_others(from, |other| other.hear(said.clone()));
    }

    fn tell_others(&self, from: &Arc<Peer>, tell: impl Fn(&Peer)) {
        lock(&self.pages).retain(|page| {
            let Some(page) = page.upgrade() else {
                return false;
            };
            if page.owner == from.owner && !Arc::ptr_eq(&page, from) {
                tell(&page);
            }
            true
        });
    }

    #[cfg(test)]
    pub fn storage(&self) -> &Storage {
        &self.storage
    }
}

impl Peer {
    /// Another page has stored something.
    fn learn(&self, store: Store, page: &Url) {
        /// If there are more, the page gets them even if nobody looks at it. None may get lost.
        const MOST_BYTES: usize = 16 << 20;
        let mut line = lock(&self.line);
        let key = (store.is_lasting, store.key.clone());
        let stored = Stored {
            store,
            url: page.to_string(),
            after: line.changes,
        };
        if key.1.is_none() {
            line.stored
                .retain(|(is_lasting, _), _| *is_lasting != key.0);
            line.size = line.stored.values().map(Stored::weight).sum();
        }
        line.size += stored.weight();
        if let Some(old) = line.stored.insert(key, stored) {
            line.size -= old.weight();
        }
        if line.is_shown || line.size > MOST_BYTES {
            self.tell_stored(&mut line);
        }
    }

    fn tell_stored(&self, line: &mut Line) {
        line.size = 0;
        for stored in std::mem::take(&mut line.stored).into_values() {
            self.mail.send(ToPage::Stored(stored));
        }
    }

    /// Another page has said something.
    fn hear(&self, said: Broadcast) {
        /// Only the last of the messages are kept for a page that nobody looks at.
        const MOST_KEPT: usize = 1000;
        const MOST_BYTES: usize = 8 << 20;
        let mut line = lock(&self.line);
        if line.is_shown {
            self.mail.post(ToPage::Broadcast(said));
            return;
        }
        line.said.push_back(said);
        let mut size: usize = line.said.iter().map(Broadcast::weight).sum();
        while line.said.len() > MOST_KEPT || size > MOST_BYTES {
            let Some(first) = line.said.pop_front() else {
                break;
            };
            size -= first.weight();
        }
    }

    /// Whether the user can see the page. If they can, it gets what has happened in the meantime.
    pub fn set_shown(&self, is_shown: bool) {
        let mut line = lock(&self.line);
        line.is_shown = is_shown;
        if is_shown {
            self.tell_stored(&mut line);
            for said in line.said.drain(..) {
                self.mail.post(ToPage::Broadcast(said));
            }
        }
    }
}

#[cfg(test)]
mod tests;
