use std::sync::mpsc::{Receiver, channel};

use super::*;

/// A page of which only the messages to it matter.
struct Page {
    url: Url,
    peer: Arc<Peer>,
    messages: Receiver<ToPage>,
}

impl Page {
    fn open(peers: &Peers, url: &str, session: &Arc<Memory>) -> Self {
        let url = Url::parse(url).unwrap();
        let (to, messages) = channel();
        let mail = Arc::new(Mail::new(to));
        let start = |local: Vec<Pair>, session: Vec<Pair>| {
            let list = |pairs: Vec<Pair>| {
                let pairs = pairs.iter().map(|(key, value)| format!("{key}={value}"));
                pairs.collect::<Vec<_>>().join(",")
            };
            ToPage::Cookies(format!("start [{}] [{}]", list(local), list(session)))
        };
        let peer = peers.join(&url, session.clone(), mail, start);
        Self {
            url,
            peer,
            messages,
        }
    }

    fn store(&self, peers: &Peers, is_lasting: bool, key: Option<&str>, value: Option<&str>) {
        let store = Store {
            is_lasting,
            key: key.map(str::to_owned),
            value: value.map(str::to_owned),
        };
        peers.store(&self.peer, &self.url, store);
    }

    fn say(&self, peers: &Peers, text: &str) {
        let said = Broadcast {
            name: "news".into(),
            text: text.into(),
            bytes: Vec::new(),
        };
        peers.broadcast(&self.peer, &said);
    }

    /// What it has been told since the last time.
    fn news(&self) -> Vec<String> {
        let messages = self.messages.try_iter().map(|message| match message {
            ToPage::Cookies(text) => text,
            ToPage::Stored(Stored { store, after, .. }) => {
                let part = |text: Option<String>| text.unwrap_or_else(|| "-".into());
                let area = if store.is_lasting { "" } else { "tab " };
                let (key, value) = (part(store.key), part(store.value));
                format!("{area}{key}={value} after {after}")
            }
            ToPage::Broadcast(said) => format!("{}: {}", said.name, said.text),
            _ => panic!("this is something else"),
        });
        messages.collect()
    }
}

#[test]
fn pages_of_a_site_know_what_others_do() {
    let peers = Peers::new(Storage::default());
    let (tab, other_tab) = (Arc::default(), Arc::default());
    let one = Page::open(&peers, "https://a.test/x", &tab);
    let two = Page::open(&peers, "https://a.test/y", &tab);
    let far = Page::open(&peers, "https://a.test/x", &other_tab);
    let foreign = ["https://b.test/", "http://a.test/", "https://a.test:81/"];
    let foreign = foreign.map(|url| Page::open(&peers, url, &tab));
    one.store(&peers, true, Some("a"), Some("1"));
    one.store(&peers, false, Some("b"), Some("2"));
    two.store(&peers, true, None, None);
    two.store(&peers, true, Some("c"), Some("3"));
    far.say(&peers, "hello");
    assert_eq!(
        one.news(),
        ["start [] []", "-=- after 2", "c=3 after 2", "news: hello"]
    );
    assert_eq!(
        two.news(),
        [
            "start [] []",
            "a=1 after 0",
            "tab b=2 after 0",
            "news: hello"
        ]
    );
    assert_eq!(
        far.news(),
        ["start [] []", "a=1 after 0", "-=- after 0", "c=3 after 0"]
    );
    for page in foreign {
        assert_eq!(page.news(), ["start [] []"]);
    }
    // Those that come later get the result.
    drop(two);
    let late = Page::open(&peers, "https://a.test/z", &tab);
    assert_eq!(late.news(), ["start [c=3] [b=2]"]);
    late.say(&peers, "bye");
    // Nobody remembers the ones that are gone.
    assert_eq!(lock(&peers.pages).len(), 3);
}

#[test]
fn pages_that_stand_still_hear_of_it_later() {
    let peers = Peers::new(Storage::default());
    let tab = Arc::default();
    let one = Page::open(&peers, "https://a.test/x", &tab);
    let two = Page::open(&peers, "https://a.test/y", &tab);
    two.news();
    two.peer.set_shown(false);
    let set = |key: &str, value: &str| one.store(&peers, true, Some(key), Some(value));
    set("a", "1");
    set("gone", "1");
    one.store(&peers, false, Some("a"), Some("tab"));
    one.store(&peers, true, None, None);
    for n in 0..1500 {
        set("a", &n.to_string());
        one.say(&peers, &n.to_string());
    }
    set("b", "1");
    one.store(&peers, true, Some("b"), None);
    // This does not know of the others yet, so it can be newer than one of them.
    two.store(&peers, true, Some("a"), Some("mine"));
    set("c", "1");
    assert_eq!(two.news(), [""; 0]);
    two.peer.set_shown(true);
    let news = two.news();
    let stored = [
        "tab a=tab after 0",
        "-=- after 0",
        "a=1499 after 0",
        "b=- after 0",
        "c=1 after 1",
    ];
    assert_eq!(news[..5], stored);
    assert_eq!((news[5].as_str(), news.len()), ("news: 500", 1005));
    set("d", "1");
    assert_eq!(two.news(), ["d=1 after 1"]);

    // Ocelot does not keep a lot for them, and nothing that is stored gets lost.
    two.peer.set_shown(false);
    let large = "x".repeat(3 << 20);
    for key in ["a", "a", "b", "c", "d"] {
        set(key, &large);
        one.say(&peers, &large);
    }
    assert_eq!(two.news(), [""; 0]);
    set("e", &large);
    set("f", &large);
    assert_eq!(two.news().len(), 6);
    two.peer.set_shown(true);
    assert_eq!(two.news().len(), 2);
}

#[test]
fn pages_cannot_drown_others() {
    let peers = Peers::new(Storage::default());
    let tab = Arc::default();
    let one = Page::open(&peers, "https://a.test/x", &tab);
    let two = Page::open(&peers, "https://a.test/y", &tab);
    two.news();
    let large = "x".repeat(20 << 20);
    for _ in 0..5 {
        one.say(&peers, &large);
    }
    let arrived: Vec<_> = two.messages.try_iter().collect();
    assert_eq!(arrived.len(), 3);
    for message in &arrived {
        two.peer.mail.arrived(message);
    }
    one.say(&peers, "more");
    assert_eq!(two.news(), ["news: more"]);
}
