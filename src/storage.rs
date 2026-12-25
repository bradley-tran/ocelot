//! What the scripts of pages store, and what the user has decided for whole sites.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use url::{Origin, Url};

use crate::files;
use crate::wire::Store;

/// How much a site can store. This is the same in all browsers.
const LIMIT: usize = 5 << 20;
/// Pages often store many things in a row, which are written to the disk together.
const WRITE_PAUSE: Duration = Duration::from_millis(200);

type Pairs = BTreeMap<String, String>;

/// What sites keep in the browser. Each one only gets to see its own.
#[derive(Default)]
pub struct Storage {
    /// What is gone when Ocelot quits.
    session: Mutex<HashMap<String, Pairs>>,
    lasting: Option<Lasting>,
}

struct Lasting {
    dir: PathBuf,
    /// Nothing once Ocelot is about to quit.
    orders: Option<Sender<Order>>,
    writer: Option<JoinHandle<()>>,
}

enum Order {
    Change {
        file: PathBuf,
        key: Option<String>,
        value: Option<String>,
    },
    /// Asks for a sign that everything has been written.
    Finish(Sender<()>),
}

impl Storage {
    /// Keeps things in this folder.
    pub fn open(dir: PathBuf) -> Self {
        let (orders, receiver) = channel();
        Self {
            session: Mutex::default(),
            lasting: Some(Lasting {
                dir,
                orders: Some(orders),
                writer: Some(thread::spawn(move || write(&receiver))),
            }),
        }
    }

    pub fn lasting(&self, page: &Url) -> Vec<(String, String)> {
        let file = self.lasting.as_ref().and_then(|lasting| {
            let file = lasting.file(page)?;
            let (sender, done) = channel();
            lasting.orders.as_ref()?.send(Order::Finish(sender)).ok()?;
            done.recv().ok()?;
            Some(file)
        });
        let Some(file) = file else {
            return self.session(&format!("lasting {}", owner(page)));
        };
        // Whatever is wrong with the file, the page can do without it.
        let pairs = files::read(&file).ok().flatten().map(parse);
        pairs.unwrap_or_default().into_iter().collect()
    }

    pub fn for_session(&self, page: &Url) -> Vec<(String, String)> {
        self.session(&owner(page))
    }

    fn session(&self, owner: &str) -> Vec<(String, String)> {
        let session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        let pairs = session.get(owner).into_iter().flatten();
        pairs
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    pub fn change(&self, page: &Url, store: Store) {
        let Store {
            is_lasting,
            key,
            value,
        } = store;
        let mut owner = owner(page);
        if is_lasting {
            if let Some(lasting) = &self.lasting
                && let Some(file) = lasting.file(page)
            {
                if let Some(orders) = &lasting.orders {
                    let _ = orders.send(Order::Change { file, key, value });
                }
                return;
            }
            owner.insert_str(0, "lasting ");
        }
        let mut session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        apply(session.entry(owner).or_default(), key, value);
    }
}

/// Who a page's things belong to. A local file only shares them with itself.
fn owner(page: &Url) -> String {
    match page.origin() {
        Origin::Opaque(_) => page.path().to_owned(),
        origin @ Origin::Tuple(..) => origin.ascii_serialization(),
    }
}

impl Lasting {
    /// Where to keep things for a page, if they should be kept at all.
    fn file(&self, page: &Url) -> Option<PathBuf> {
        Some(self.dir.join(format!("{}.data", origin_name(page)?)))
    }
}

/// A name for the files of a page's site. Local pages have none, because nothing of theirs is kept.
pub fn origin_name(page: &Url) -> Option<String> {
    let Origin::Tuple(scheme, host, port) = page.origin() else {
        return None;
    };
    // Addresses like `[::1]` have characters that not all systems allow in names.
    let host = host.to_string().replace(['[', ']', ':'], "_");
    Some(format!("{scheme}_{host}_{port}"))
}

impl Drop for Lasting {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

fn apply(pairs: &mut Pairs, key: Option<String>, value: Option<String>) {
    let Some(key) = key else {
        return pairs.clear();
    };
    let Some(value) = value else {
        pairs.remove(&key);
        return;
    };
    let others = pairs.iter().filter(|(other, _)| **other != key);
    let used: usize = others.map(|(key, value)| key.len() + value.len()).sum();
    // The page knows about the limit, but a broken one may not keep to it. Text can take three
    // times as many bytes as the page has counted.
    if used + key.len() + value.len() <= 3 * LIMIT {
        pairs.insert(key, value);
    }
}

fn parse(content: Vec<u8>) -> Pairs {
    postcard::from_bytes(&content).unwrap_or_default()
}

/// Writes changes to the disk until there will be no more.
fn write(orders: &Receiver<Order>) {
    while let Ok(first) = orders.recv() {
        let mut waiting = Vec::new();
        let mut changes: HashMap<PathBuf, Vec<_>> = HashMap::new();
        let mut take = |order| match order {
            Order::Change { file, key, value } => {
                changes.entry(file).or_default().push((key, value));
                false
            }
            Order::Finish(sender) => {
                waiting.push(sender);
                true
            }
        };
        if !take(first) {
            while let Ok(next) = orders.recv_timeout(WRITE_PAUSE) {
                if take(next) {
                    break;
                }
            }
        }
        for (file, changes) in changes {
            // A site that cannot store something only finds out the next time, like when the user
            // has cleaned up.
            let _ = files::update(&file, |content| {
                let mut pairs = content.map(parse).unwrap_or_default();
                for (key, value) in changes {
                    apply(&mut pairs, key, value);
                }
                Ok(postcard::to_stdvec(&pairs).ok())
            });
        }
        for sender in waiting {
            let _ = sender.send(());
        }
    }
}

/// The sites where the user has turned something on, such as scripts.
pub struct Sites {
    /// One site per line.
    file: Option<PathBuf>,
    names: BTreeSet<String>,
}

impl Sites {
    pub fn open(file: Option<PathBuf>) -> Self {
        let mut sites = Self {
            file,
            names: BTreeSet::new(),
        };
        if let Some(file) = &sites.file
            && let Ok(Some(content)) = files::read(file)
        {
            sites.names = lines(&content);
        }
        sites
    }

    pub fn contains(&self, page: &Url) -> bool {
        self.names.contains(&site_name(page))
    }

    /// Turns it on or off for the site of a page.
    pub fn set(&mut self, page: &Url, is_on: bool) -> Result<(), String> {
        let name = site_name(page);
        let change = |names: &mut BTreeSet<String>| {
            if is_on {
                names.insert(name.clone());
            } else {
                names.remove(&name);
            }
        };
        change(&mut self.names);
        let Some(file) = &self.file else {
            return Ok(());
        };
        let names = &mut self.names;
        files::update(file, |content| {
            // Another window may have changed other sites.
            *names = lines(&content.unwrap_or_default());
            change(names);
            let content: String = names.iter().map(|name| format!("{name}\n")).collect();
            Ok(Some(content.into_bytes()))
        })
        .map_err(|error| format!("Could not save this for the next time: {error}"))
    }
}

fn lines(content: &[u8]) -> BTreeSet<String> {
    let content = String::from_utf8_lossy(content);
    let lines = content.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The name of the site that a page is part of, such as `example.co.uk`. Local files are on their
/// own.
pub fn site_name(page: &Url) -> String {
    match page.host() {
        Some(url::Host::Domain(host)) => psl::domain_str(host).unwrap_or(host).to_owned(),
        Some(host) => host.to_string(),
        None => page.path().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    fn url(url: &str) -> Url {
        Url::parse(url).unwrap()
    }

    fn store(storage: &Storage, page: &str, is_lasting: bool, key: &str, value: Option<&str>) {
        let store = Store {
            is_lasting,
            key: (!key.is_empty()).then(|| key.to_owned()),
            value: value.map(str::to_owned),
        };
        storage.change(&url(page), store);
    }

    fn pairs(pairs: &[(String, String)]) -> String {
        let pairs = pairs.iter().map(|(key, value)| format!("{key}={value}"));
        pairs.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn sites_only_see_what_they_have_stored() {
        let temp = Temp::new("storage");
        let storage = Storage::open(temp.0.clone());
        let (one, two) = ("https://a.test/x", "https://b.test/x");
        store(&storage, one, true, "b", Some("2"));
        store(&storage, one, true, "a", Some("1"));
        store(&storage, one, false, "s", Some("3"));
        assert_eq!(pairs(&storage.lasting(&url("https://a.test/y"))), "a=1 b=2");
        assert_eq!(pairs(&storage.for_session(&url(one))), "s=3");
        for other in [two, "http://a.test/x", "https://a.test:81/", "file:///a"] {
            assert_eq!(storage.lasting(&url(other)), []);
            assert_eq!(storage.for_session(&url(other)), []);
        }
        store(&storage, one, true, "a", None);
        // Everything is written before Ocelot quits.
        drop(storage);
        let storage = Storage::open(temp.0.clone());
        assert_eq!(pairs(&storage.lasting(&url(one))), "b=2");
        assert_eq!(storage.for_session(&url(one)), []);
        store(&storage, one, true, "", None);
        assert_eq!(storage.lasting(&url(one)), []);
        // Local files keep nothing on the disk.
        store(&storage, "file:///a", true, "f", Some("1"));
        assert_eq!(pairs(&storage.lasting(&url("file:///a"))), "f=1");
        assert_eq!(storage.lasting(&url("file:///b")), []);
        assert_eq!(std::fs::read_dir(&temp.0).unwrap().count(), 2);
    }

    #[test]
    fn sites_cannot_fill_the_disk() {
        let storage = Storage::default();
        let large = "x".repeat(2 * LIMIT);
        store(&storage, "https://a.test/", true, "a", Some(&large));
        store(&storage, "https://a.test/", true, "b", Some(&large));
        store(&storage, "https://a.test/", true, "c", Some("1"));
        let keys = storage.lasting(&url("https://a.test/"));
        let keys: Vec<_> = keys.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["a", "c"]);
    }

    #[test]
    fn scripts_are_on_for_whole_sites() {
        let temp = Temp::new("sites");
        let file = Some(temp.0.join("sites"));
        let (mut one, mut two) = (Sites::open(file.clone()), Sites::open(file.clone()));
        assert!(!one.contains(&url("https://www.a.co.uk/")));
        one.set(&url("https://www.a.co.uk/"), true).unwrap();
        two.set(&url("http://127.0.0.1:80/"), true).unwrap();
        two.set(&url("file:///home/me/a.html"), true).unwrap();
        let mut sites = Sites::open(file);
        for on in [
            "http://a.co.uk/x",
            "https://b.a.co.uk",
            "http://127.0.0.1:9/",
            "file:///home/me/a.html",
        ] {
            assert!(sites.contains(&url(on)), "{on}");
        }
        for off in ["https://b.co.uk", "https://co.uk", "file:///home/me/b.html"] {
            assert!(!sites.contains(&url(off)), "{off}");
        }
        sites.set(&url("https://a.co.uk"), false).unwrap();
        assert!(!sites.contains(&url("https://www.a.co.uk/")));
    }
}
