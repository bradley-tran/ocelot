//! The ports that connect scripts of different pages (`MessagePort`).
//!
//! Each page gives numbers to its own ports. When one of them leaves the page, that one and the one at its
//! other end get numbers here, which all pages understand. As in the pages, these only differ in the last
//! bit. A port keeps its number when it goes on to the next page.

use std::collections::{HashMap, VecDeque};
use std::mem;
use std::sync::{Arc, Mutex};

use crate::net::lock;
use crate::peers::Mail;
use crate::wire::{PortMessage, Posted, SHARED_PORTS, ToPage};

/// How many pairs of ports a page can connect to others at the same time. No useful page comes near this.
const MOST_PAIRS: usize = if cfg!(test) { 50 } else { 1 << 16 };
/// How many bytes of messages can wait for the ports that a page has sent away.
const MOST_WAITING: usize = 8 << 20;
/// Stands for all ports that do not exist.
const NOWHERE: u32 = SHARED_PORTS;

/// The ports of all pages that have left the page where they were made, and those at their other ends.
#[derive(Default)]
pub struct Ports(Mutex<All>);

/// What a page can do with them. Its ports end with this.
pub struct Berth {
    ports: Arc<Ports>,
    page: u32,
    mail: Arc<Mail>,
}

#[derive(Default)]
struct All {
    last_page: u32,
    last_pair: u32,
    pages: HashMap<u32, Page>,
    /// The first port of each pair is the one with the even number.
    pairs: HashMap<u32, Pair>,
}

struct Page {
    mail: Arc<Mail>,
    /// The numbers that the page has for ports, and those that they have here. It can only say something
    /// to a port with such a name: to the other ends of its own ports, and to those that it has sent away,
    /// because it may still get messages for these.
    names: HashMap<u32, u32>,
    /// How many of the pairs it has made.
    pairs: usize,
    /// How many bytes wait for ports that it has sent away.
    waiting: usize,
}

struct Pair {
    maker: u32,
    ends: [End; 2],
}

enum End {
    /// A page has it, and knows it by this number.
    At {
        page: u32,
        name: u32,
    },
    /// A page has sent it away, but nobody has it yet, because the page that gets it still has to load.
    Sent {
        by: u32,
        waiting: Vec<PortMessage>,
    },
    Closed,
}

impl Ports {
    pub fn join(self: &Arc<Self>, mail: Arc<Mail>) -> Berth {
        let mut all = lock(&self.0);
        all.last_page += 1;
        let page = Page {
            mail: mail.clone(),
            names: HashMap::new(),
            pairs: 0,
            waiting: 0,
        };
        let number = all.last_page;
        all.pages.insert(number, page);
        Berth {
            ports: self.clone(),
            page: number,
            mail,
        }
    }
}

impl Berth {
    /// The page sends these ports away. Gives the numbers that others know them by.
    pub fn take(&self, ports: &[u32]) -> Vec<u32> {
        let mut all = lock(&self.ports.0);
        ports
            .iter()
            .map(|port| all.take(self.page, *port))
            .collect()
    }

    /// Gives the page a message with its ports, unless there is no room for it.
    pub fn post(&self, posted: Posted) {
        let mut all = lock(&self.ports.0);
        let ports = posted.ports.clone();
        if self.mail.post(ToPage::Posted(Box::new(posted))) {
            let waiting = all.arrive(self.page, &ports);
            all.pass_on(waiting);
        }
    }

    /// The page says something to a port.
    pub fn say(&self, mut message: PortMessage) {
        let mut all = lock(&self.ports.0);
        let Some(port) = all.known(self.page, message.port) else {
            return;
        };
        message.port = port;
        for port in &mut message.ports {
            *port = all.take(self.page, *port);
        }
        all.pass_on([message].into());
    }

    /// The page has closed one of its ports.
    pub fn close(&self, port: u32) {
        let mut all = lock(&self.ports.0);
        if let Some(known) = all.known(self.page, port)
            && all.is_at(self.page, known)
        {
            all.end(known);
        }
    }
}

impl Drop for Berth {
    fn drop(&mut self) {
        let mut all = lock(&self.ports.0);
        all.pages.remove(&self.page);
        let is_mine = |end: &End| match end {
            End::At { page, .. } => *page == self.page,
            End::Sent { by, .. } => *by == self.page,
            End::Closed => false,
        };
        let pairs = all.pairs.iter();
        let mine = pairs.flat_map(|(first, pair)| {
            let ends = pair.ends.iter().zip(*first..);
            ends.filter(|(end, _)| is_mine(end)).map(|(_, port)| port)
        });
        for port in mine.collect::<Vec<_>>() {
            all.end(port);
        }
    }
}

impl PortMessage {
    pub fn weight(&self) -> usize {
        self.text.len() + self.bytes.len() + 64
    }
}

impl All {
    /// The port that a page calls by this number.
    fn known(&self, page: u32, name: u32) -> Option<u32> {
        self.pages.get(&page)?.names.get(&name).copied()
    }

    fn end_of(&mut self, port: u32) -> Option<&mut End> {
        let pair = self.pairs.get_mut(&(port & !1))?;
        Some(&mut pair.ends[(port & 1) as usize])
    }

    fn is_at(&mut self, place: u32, port: u32) -> bool {
        let end = self.end_of(port);
        end.is_some_and(|end| matches!(end, End::At { page, .. } if *page == place))
    }

    /// Takes a port from a page that sends it away.
    fn take(&mut self, page: u32, name: u32) -> u32 {
        let known = self.known(page, name);
        let Some(port) = known.or_else(|| self.connect(page, name)) else {
            return NOWHERE;
        };
        if !self.is_at(page, port) {
            return NOWHERE;
        }
        if let Some(end) = self.end_of(port) {
            let waiting = Vec::new();
            *end = End::Sent { by: page, waiting };
        }
        // From now on, others speak for this port.
        if !self.is_at(page, port ^ 1)
            && let Some(page) = self.pages.get_mut(&page)
        {
            page.names.remove(&(name ^ 1));
        }
        port
    }

    /// Gives numbers to a port that was only known in its own page, and to its other end.
    fn connect(&mut self, maker: u32, name: u32) -> Option<u32> {
        let page = self.pages.get_mut(&maker)?;
        let number = self.last_pair + 2;
        if page.pairs >= MOST_PAIRS || number >= SHARED_PORTS {
            return None;
        }
        self.last_pair = number;
        page.pairs += 1;
        let (first, first_name) = (SHARED_PORTS + number, name & !1);
        let ends = [0, 1].map(|bit| {
            page.names.insert(first_name + bit, first + bit);
            End::At {
                page: maker,
                name: first_name + bit,
            }
        });
        self.pairs.insert(first, Pair { maker, ends });
        Some(first + (name & 1))
    }

    /// A page has got these ports. Gives what was said to them in the meantime.
    fn arrive(&mut self, place: u32, ports: &[u32]) -> VecDeque<PortMessage> {
        let mut said = VecDeque::new();
        for &port in ports {
            let Some(end @ End::Sent { .. }) = self.end_of(port) else {
                continue;
            };
            let here = End::At {
                page: place,
                name: port,
            };
            if let End::Sent { by, waiting } = mem::replace(end, here) {
                if let Some(sender) = self.pages.get_mut(&by) {
                    let weight: usize = waiting.iter().map(PortMessage::weight).sum();
                    sender.waiting -= weight;
                }
                said.extend(waiting);
            }
            if let Some(page) = self.pages.get_mut(&place) {
                page.names.extend([(port, port), (port ^ 1, port ^ 1)]);
            }
        }
        said
    }

    /// Gives messages to the pages that have the ports. These messages have the numbers from here.
    fn pass_on(&mut self, mut said: VecDeque<PortMessage>) {
        while let Some(mut message) = said.pop_front() {
            match self.end_of(message.port) {
                Some(&mut End::At { page: place, name }) => {
                    message.port = name;
                    let ports = message.ports.clone();
                    let page = self.pages.get(&place);
                    if page.is_some_and(|page| page.mail.post(ToPage::Port(message))) {
                        said.extend(self.arrive(place, &ports));
                    }
                }
                Some(&mut End::Sent { by, .. }) => {
                    let weight = message.weight();
                    let Some(sender) = self.pages.get_mut(&by) else {
                        continue;
                    };
                    if sender.waiting + weight > MOST_WAITING {
                        continue;
                    }
                    sender.waiting += weight;
                    if let Some(End::Sent { waiting, .. }) = self.end_of(message.port) {
                        waiting.push(message);
                    }
                }
                Some(End::Closed) | None => {}
            }
        }
    }

    /// Closes a port. The other one can go too, unless there still are messages on their way to it.
    fn end(&mut self, port: u32) {
        let Some(end) = self.end_of(port) else {
            return;
        };
        let here = mem::replace(end, End::Closed);
        self.forget_name(&here);
        if let Some(End::Sent { .. }) = self.end_of(port ^ 1) {
            return;
        }
        if let Some(pair) = self.pairs.remove(&(port & !1)) {
            pair.ends.iter().for_each(|end| self.forget_name(end));
            if let Some(maker) = self.pages.get_mut(&pair.maker) {
                maker.pairs -= 1;
            }
        }
    }

    fn forget_name(&mut self, end: &End) {
        if let End::At { page, name } = end
            && let Some(page) = self.pages.get_mut(page)
        {
            page.names.remove(name);
            page.names.remove(&(name ^ 1));
        }
    }
}

#[cfg(test)]
mod tests;
