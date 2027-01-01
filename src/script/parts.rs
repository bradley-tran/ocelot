//! Reads stylesheets and pictures on threads of their own, so that the page can go on. A large photo takes longer to
//! unpack than most things that scripts do.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use blitz_traits::net::{Bytes, NetHandler};

use super::crew::{Crew, PAGE, Word, lock};
use crate::page::guarded;
use crate::wire::Kind;

/// A stylesheet or picture that has arrived.
pub struct Part {
    /// Passes on to the page what comes out.
    pub handler: Box<dyn NetHandler>,
    /// The address that the page has asked for.
    pub url: String,
    /// Where it was in the end.
    pub place: String,
    pub body: Bytes,
    pub kind: Kind,
}

impl Part {
    /// Tells whether the page can use it.
    fn read(self, crew: &Crew) {
        let Self {
            handler,
            url,
            place,
            body,
            kind,
        } = self;
        let result = guarded(|| handler.bytes(place, body));
        crew.say(PAGE, Word::Read(url, kind, result.is_ok()));
    }
}

/// The threads that read.
#[derive(Default)]
pub struct Readers {
    /// Gives them something to read. Nothing if there are none.
    to: OnceCell<Option<Sender<Part>>>,
    open: Cell<usize>,
    /// How many of these are stylesheets.
    styles: Cell<usize>,
    /// Whether pictures have to wait, because there is something to read first.
    holds_pictures: Cell<bool>,
    held: RefCell<Vec<Part>>,
}

impl Readers {
    /// How many parts the page does not know of yet.
    pub fn open(&self) -> usize {
        self.open.get()
    }

    pub fn has_styles(&self) -> bool {
        self.styles.get() > 0
    }

    /// Notes down that the page knows of one.
    pub fn count(&self, kind: Kind) {
        self.open.set(self.open.get().saturating_sub(1));
        if kind == Kind::Style {
            self.styles.set(self.styles.get().saturating_sub(1));
        }
    }

    /// Leaves pictures alone until they are let go.
    pub fn hold_pictures(&self) {
        self.holds_pictures.set(true);
    }

    pub fn let_pictures_go(&self, crew: &Arc<Crew>) {
        if self.holds_pictures.replace(false) {
            for part in self.held.take() {
                self.send(crew, part);
            }
        }
    }

    pub fn read(&self, crew: &Arc<Crew>, part: Part) {
        self.open.set(self.open.get() + 1);
        if part.kind == Kind::Style {
            self.styles.set(self.styles.get() + 1);
        }
        if part.kind == Kind::Image && self.holds_pictures.get() {
            self.held.borrow_mut().push(part);
        } else {
            self.send(crew, part);
        }
    }

    fn send(&self, crew: &Arc<Crew>, part: Part) {
        let unread = match self.to.get_or_init(|| start(crew)) {
            Some(to) => to.send(part).err().map(|unsent| unsent.0),
            None => Some(part),
        };
        if let Some(part) = unread {
            part.read(crew);
        }
    }
}

/// Starts threads that end when nobody has anything more for them.
fn start(crew: &Arc<Crew>) -> Option<Sender<Part>> {
    const MOST: usize = 4;
    let (to, parts) = channel::<Part>();
    let parts = Arc::new(Mutex::new(parts));
    // The page itself needs one as well.
    let count = thread::available_parallelism().map_or(1, |count| count.get() - 1);
    let started = (0..count.clamp(1, MOST)).filter(|_| {
        let (crew, parts) = (crew.clone(), parts.clone());
        let work = move || {
            loop {
                let part = lock(&parts).recv();
                let Ok(part) = part else {
                    break;
                };
                part.read(&crew);
            }
        };
        thread::Builder::new().spawn(work).is_ok()
    });
    (started.count() > 0).then_some(to)
}
