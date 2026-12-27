use std::sync::mpsc::{Receiver, channel};

use super::*;
use crate::wire::Window;

/// A page of which only the messages to it matter.
struct Tab {
    berth: Berth,
    messages: Receiver<ToPage>,
}

impl Tab {
    fn new(ports: &Arc<Ports>) -> Self {
        let (to, messages) = channel();
        let berth = ports.join(Arc::new(Mail::new(to)));
        Self { berth, messages }
    }

    /// Gives a port to another page, which hears its new number.
    fn give(&self, port: u32, to: &Self) -> u32 {
        let ports = self.berth.take(&[port]);
        to.get(&ports);
        let [ToPage::Posted(posted)] = &*to.messages.try_iter().take(1).collect::<Vec<_>>() else {
            panic!("there is no message");
        };
        assert_eq!(posted.ports, ports);
        ports[0]
    }

    fn get(&self, ports: &[u32]) {
        self.berth.post(Posted {
            from: Window::Parent,
            site: String::new(),
            text: String::new(),
            bytes: Vec::new(),
            ports: ports.to_vec(),
        });
    }

    fn say(&self, port: u32, text: &str, ports: &[u32]) {
        self.berth.say(PortMessage {
            port,
            text: text.into(),
            bytes: Vec::new(),
            ports: ports.to_vec(),
        });
    }

    /// What its ports have heard since the last time.
    fn news(&self) -> Vec<String> {
        let messages = self.messages.try_iter().map(|message| match message {
            ToPage::Port(PortMessage {
                port, text, ports, ..
            }) => {
                let ports: Vec<_> = ports
                    .iter()
                    .map(|port| format!(" +{}", name(*port)))
                    .collect();
                format!("{} {text}{}", name(port), ports.concat())
            }
            _ => "posted".into(),
        });
        messages.collect()
    }
}

/// A short name for a port, such as `7` for one of the page itself and `s2` for one that all know.
fn name(port: u32) -> String {
    match port.checked_sub(SHARED_PORTS) {
        Some(shared) => format!("s{shared}"),
        None => port.to_string(),
    }
}

fn count(ports: &Arc<Ports>) -> usize {
    lock(&ports.0).pairs.len()
}

/// How many numbers the pages have for ports.
fn known(ports: &Arc<Ports>) -> usize {
    let all = lock(&ports.0);
    all.pages.values().map(|page| page.names.len()).sum()
}

#[test]
fn ports_connect_pages() {
    let ports = Arc::default();
    let [one, two, three] = [(); 3].map(|()| Tab::new(&ports));
    // The page keeps port 6, and the other one gets port 7.
    let port = one.give(7, &two);
    assert_eq!(name(port), "s3");
    one.say(7, "a", &[]);
    one.say(7, "b", &[]);
    two.say(port ^ 1, "c", &[]);
    assert_eq!(two.news(), ["s3 a", "s3 b"]);
    assert_eq!(one.news(), ["6 c"]);

    // It keeps its number when it goes on. The page that had it can still pass on what it gets for it.
    assert_eq!(two.give(port, &three), port);
    one.say(7, "d", &[]);
    two.say(port, "late", &[]);
    three.say(port ^ 1, "e", &[]);
    assert_eq!(three.news(), ["s3 d", "s3 late"]);
    assert_eq!(one.news(), ["6 e"]);
    assert!(two.news().is_empty());

    // The other end can leave too, and both can meet again.
    let other = one.give(6, &three);
    assert_eq!(other, port ^ 1);
    three.say(port, "f", &[]);
    three.say(other, "g", &[]);
    assert_eq!(three.news(), ["s3 f", "s2 g"]);
    assert_eq!(three.give(port, &one), port);
    three.say(port, "h", &[]);
    assert_eq!(one.news(), ["s3 h"]);
    assert_eq!(count(&ports), 1);
}

#[test]
fn messages_wait_for_ports() {
    let ports = Arc::default();
    let [one, two, three] = [(); 3].map(|()| Tab::new(&ports));
    // Nobody has these yet, and one of them is only known from a message to the other.
    let far = one.berth.take(&[2])[0];
    one.say(2, "first", &[]);
    one.say(2, "second", &[5]);
    one.say(5, "to the inner one", &[]);
    one.say(2, "third", &[]);
    assert!(two.news().is_empty());
    two.get(&[far]);
    let inner = "s5 to the inner one";
    let wanted = ["posted", "s2 first", "s2 second +s5", "s2 third", inner];
    assert_eq!(two.news(), wanted);
    let inner = SHARED_PORTS + 5;
    two.say(inner ^ 1, "back", &[]);
    assert_eq!(one.news(), ["4 back"]);

    // A message with a port to a port that has not arrived, where both go to different pages.
    let (left, right) = (one.berth.take(&[10])[0], one.berth.take(&[12])[0]);
    one.say(10, "take it", &[11]);
    three.get(&[right]);
    two.get(&[left]);
    assert_eq!(two.news(), ["posted", "s6 take it +s7"]);
    assert_eq!(three.news(), ["posted"]);
}

#[test]
fn pages_only_reach_the_ports_of_others_that_they_talk_to() {
    let ports = Arc::default();
    let [one, two, spy] = [(); 3].map(|()| Tab::new(&ports));
    let port = one.give(3, &two);
    for number in [2, 3, port, port ^ 1, SHARED_PORTS, u32::MAX] {
        spy.say(number, "hello", &[]);
        spy.berth.close(number);
        // It gets ports of its own at best.
        let taken = spy.berth.take(&[number])[0];
        assert_ne!(taken & !1, port & !1);
        spy.get(&[port, port ^ 1]);
    }
    // All that it hears is itself.
    let news = spy.news();
    let is_own = |news: &String| news == "posted" || news.ends_with(" hello");
    assert!(news.iter().all(is_own), "{news:?}");
    assert!(one.news().is_empty() && two.news().is_empty());
    one.say(3, "still there", &[]);
    assert_eq!(two.news(), ["s3 still there"]);

    // Whoever has sent a port away no longer speaks for it.
    two.give(port, &spy);
    two.say(port ^ 1, "from nobody", &[]);
    assert!(one.news().is_empty());
    two.berth.close(port);
    one.say(3, "still open", &[]);
    assert_eq!(spy.news(), ["s3 still open"]);
    // Nobody can send the same port twice.
    let twice = one.berth.take(&[8, 8]);
    assert!(twice[0] != NOWHERE && twice[1] == NOWHERE);
}

#[test]
fn ports_end_with_their_pages() {
    let ports = Arc::default();
    let [one, two, three] = [(); 3].map(|()| Tab::new(&ports));
    let port = one.give(3, &two);
    one.say(3, "bye", &[]);
    one.berth.close(2);
    // What was said before still arrives, but nothing else.
    one.say(3, "too late", &[]);
    two.say(port ^ 1, "hello?", &[]);
    assert_eq!(two.news(), ["s3 bye"]);
    assert!(one.news().is_empty());
    assert_eq!((count(&ports), known(&ports)), (0, 0));

    // A port can close before the other one has arrived.
    let port = one.berth.take(&[5])[0];
    one.say(5, "last words", &[]);
    one.berth.close(4);
    two.get(&[port]);
    assert_eq!(two.news(), ["posted", "s5 last words"]);
    two.berth.close(port);
    assert_eq!((count(&ports), known(&ports)), (0, 0));

    let to_two = one.give(7, &two);
    let to_three = one.give(9, &three);
    one.berth.take(&[11]);
    two.give(to_two, &three);
    assert_eq!(count(&ports), 3);
    drop(three);
    // The others do not notice.
    one.say(7, "hello?", &[]);
    one.say(9, "hello?", &[]);
    assert_eq!(count(&ports), 1);
    drop(one);
    assert_eq!(count(&ports), 0);
    two.say(to_three, "hello?", &[]);
    assert!(two.news().is_empty());
    let all = lock(&ports.0);
    assert_eq!(all.pages.len(), 1);
    assert!(all.pages.values().all(|page| page.waiting == 0));
}

#[test]
fn a_page_cannot_fill_the_memory() {
    let ports = Arc::default();
    let [one, two] = [(); 2].map(|()| Tab::new(&ports));
    let numbers: Vec<_> = (0..200).map(|number| number * 2).collect();
    let taken = one.berth.take(&numbers);
    assert_eq!(count(&ports), MOST_PAIRS);
    assert_eq!(
        taken.iter().filter(|port| **port == NOWHERE).count(),
        200 - MOST_PAIRS
    );
    // Others can still make some, and so can this one when there is room again.
    let other = two.berth.take(&[2])[0];
    assert_ne!(other, NOWHERE);
    one.berth.close(1);
    two.get(&taken[..1]);
    two.berth.close(taken[0]);
    assert_ne!(one.berth.take(&[1000])[0], NOWHERE);

    let large = "x".repeat(MOST_WAITING / 4);
    for _ in 0..10 {
        one.say(2, &large, &[]);
        one.say(4, &large, &[]);
    }
    two.messages.try_iter().for_each(drop);
    two.get(&taken[1..3]);
    // The sizes of the messages count too, so there is room for less than four.
    assert_eq!(two.messages.try_iter().count(), 1 + 3);
    one.say(2, "short", &[]);
    assert_eq!(two.news(), [format!("{} short", name(taken[1]))]);
}

#[test]
fn pages_that_do_not_listen_miss_messages() {
    let ports = Arc::default();
    let [one, two] = [(); 2].map(|()| Tab::new(&ports));
    one.give(3, &two);
    let large = "x".repeat(8 << 20);
    for _ in 0..20 {
        one.say(3, &large, &[]);
    }
    let count = two.messages.try_iter().count();
    assert!((1..=8).contains(&count), "{count}");
}
