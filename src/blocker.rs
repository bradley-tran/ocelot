//! Recognizes ads, and requests that only serve to follow people around.
//!
//! This uses the lists that most blockers have, which volunteers keep up to date.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use std::{fs, thread};

use adblock::lists::{ParseOptions, RuleTypes};
use adblock::request::Request;
use adblock::{Engine, FilterSet};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::spawn_blocking;
use url::Url;

use crate::files;
use crate::hiding::Hiding;
use crate::net::{cause, http, lock, read_body};
use crate::storage::Sites;
use crate::wire::Kind;

/// The lists, by the name of their file.
const LISTS: [(&str, &str); 2] = [
    ("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
    (
        "easyprivacy.txt",
        "https://easylist.to/easylist/easyprivacy.txt",
    ),
];
/// The lists say themselves that this is how often to look for new ones.
const MAX_AGE: Duration = Duration::from_secs(4 * 24 * 60 * 60);

/// What has been made from the lists, so that it does not have to be made again at every start.
const PREPARED: &str = "prepared";
/// Changes when older files of this kind are of no use any more.
const FORMAT: u32 = 1;

/// How long it may take to get a list.
const PATIENCE: Duration = Duration::from_secs(60);

pub struct Blocker {
    /// Where the lists are kept. Without it, nothing is blocked.
    dir: Option<PathBuf>,
    rules: watch::Sender<Rules>,
    /// Where the user wants to have ads and trackers.
    pub allowed: Mutex<Sites>,
    has_checked: AtomicBool,
    problem: Mutex<Option<String>>,
}

enum Rules {
    Loading,
    /// There are no lists yet.
    Missing,
    Ready(Arc<Lists>),
}

/// What the lists say.
struct Lists {
    engine: Engine,
    hiding: Hiding,
}

/// The same in a file.
#[derive(Serialize, Deserialize)]
struct Prepared<T, H> {
    format: u32,
    /// What it has been made from: how long each list was, and when it has changed.
    made_from: Vec<(u64, SystemTime)>,
    engine: T,
    hiding: H,
}

impl Lists {
    /// Reads what has been made from the same lists before.
    fn read(dir: &Path, made_from: &[(u64, SystemTime)]) -> Option<Self> {
        let content = fs::read(dir.join(PREPARED)).ok()?;
        let prepared: Prepared<&[u8], Hiding> = postcard::from_bytes(&content).ok()?;
        if prepared.format != FORMAT || prepared.made_from != made_from {
            return None;
        }
        let mut engine = Engine::default();
        // This finds out if the file is broken, or from another version.
        engine.deserialize(prepared.engine).ok()?;
        let hiding = prepared.hiding;
        Some(Self { engine, hiding })
    }

    fn write(&self, dir: &Path, made_from: Vec<(u64, SystemTime)>) {
        let prepared = Prepared {
            format: FORMAT,
            made_from,
            engine: &self.engine.serialize()[..],
            hiding: &self.hiding,
        };
        // Without it, the next start only takes longer.
        if let Ok(content) = postcard::to_stdvec(&prepared) {
            let _ = files::update(&dir.join(PREPARED), |_| Ok(Some(content)));
        }
    }

    fn new(lists: Vec<String>) -> Self {
        let (mut set, mut hiding) = (FilterSet::new(false), Hiding::default());
        for list in lists {
            let options = ParseOptions {
                rule_types: RuleTypes::NetworkOnly,
                ..ParseOptions::default()
            };
            hiding.add(&list);
            set.add_filter_list(list, options);
        }
        let engine = Engine::new_with_filter_set(set);
        Self { engine, hiding }
    }
}

impl Blocker {
    pub fn open(dir: Option<PathBuf>, allowed: Sites) -> Arc<Self> {
        let is_there = dir.is_some();
        let blocker = Arc::new(Self {
            dir,
            rules: watch::Sender::new(if is_there {
                Rules::Loading
            } else {
                Rules::Missing
            }),
            allowed: Mutex::new(allowed),
            has_checked: AtomicBool::new(false),
            problem: Mutex::default(),
        });
        if is_there {
            let blocker = blocker.clone();
            thread::spawn(move || blocker.load());
        }
        blocker
    }

    /// Reads the lists that are there. This takes about a tenth of a second if they are new, and otherwise a tenth
    /// of that.
    fn load(&self) {
        let Some(dir) = &self.dir else { return };
        let found = LISTS.iter().map(|(name, _)| dir.join(name));
        let found = found.filter_map(|file| {
            let about = fs::metadata(&file).ok()?;
            Some((file, (about.len(), about.modified().ok()?)))
        });
        let (found, made_from): (Vec<_>, Vec<_>) = found.unzip();
        if let Some(lists) = Lists::read(dir, &made_from) {
            self.rules.send_replace(Rules::Ready(Arc::new(lists)));
            return;
        }
        let texts = found
            .iter()
            .filter_map(|file| fs::read_to_string(file).ok());
        let texts: Vec<_> = texts.collect();
        if texts.is_empty() {
            self.rules.send_replace(Rules::Missing);
            return;
        }
        let is_all = texts.len() == made_from.len();
        let lists = Arc::new(Lists::new(texts));
        self.rules.send_replace(Rules::Ready(lists.clone()));
        if is_all {
            lists.write(dir, made_from);
        }
    }

    /// The lists, if they are there and count for this page.
    async fn lists(&self, page: &Url) -> Option<Arc<Lists>> {
        if page.scheme() == "file" || lock(&self.allowed).contains(page) {
            return None;
        }
        let mut rules = self.rules.subscribe();
        let ready = rules.wait_for(|rules| !matches!(rules, Rules::Loading));
        match ready.await.as_deref() {
            Ok(Rules::Ready(lists)) => Some(lists.clone()),
            _ => None,
        }
    }

    /// The stylesheet that hides ads on a page. Empty if nothing should be hidden.
    pub async fn hiding(&self, top: &Url, page: &Url) -> String {
        let Some(lists) = self.lists(top).await else {
            return String::new();
        };
        let about = lists.engine.url_cosmetic_resources(page.as_str());
        lists.hiding.css(page, !about.generichide)
    }

    /// Whether to keep a page from asking for something. The user decides about ads for the whole page
    /// that they look at, which is `top`.
    pub async fn blocks(&self, top: &Url, page: &Url, url: &Url, kind: Kind) -> bool {
        let Some(lists) = self.lists(top).await else {
            return false;
        };
        let kinds: &[&str] = match kind {
            Kind::Script => &["script"],
            Kind::Style => &["stylesheet"],
            Kind::Image => &["image"],
            Kind::Font => &["font"],
            Kind::Data => &["xhr"],
            // Lists mean both by this.
            Kind::Notice => &["ping", "xhr"],
            Kind::Socket => &["websocket"],
            Kind::Frame => &["subdocument"],
        };
        kinds.iter().any(|kind| {
            let request = Request::new(url.as_str(), page.as_str(), kind, "GET");
            request.is_ok_and(|request| lists.engine.check_network_request(&request).should_block())
        })
    }

    /// Gets new lists in the background if the ones that are there are too old. This only happens
    /// once, and not before the user opens a page.
    pub fn keep_up(self: &Arc<Self>) {
        if self.dir.is_some() && !self.has_checked.swap(true, Ordering::Relaxed) {
            let blocker = self.clone();
            tokio::spawn(async move {
                let result = blocker.update(&LISTS).await;
                let is_missing = matches!(*blocker.rules.borrow(), Rules::Missing);
                if let Err(error) = result
                    && is_missing
                {
                    *lock(&blocker.problem) = Some(format!(
                        "Ads and trackers are not blocked, because the lists of them are missing: {error}"
                    ));
                }
            });
        }
    }

    async fn update(self: &Arc<Self>, lists: &[(&str, &str)]) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let old = lists.iter().map(|(name, url)| (dir.join(name), *url));
        let old: Vec<_> = old.filter(|(file, _)| is_old(file)).collect();
        if old.is_empty() {
            return Ok(());
        }
        // The server learns nothing about the user except that they have a blocker.
        let http = http().timeout(PATIENCE).build();
        let http = http.map_err(|error| cause(&error))?;
        let mut result = Ok(());
        for (file, url) in old {
            if let Err(error) = update_list(&http, &file, url).await {
                result = Err(error);
            }
        }
        let blocker = self.clone();
        let _ = spawn_blocking(move || blocker.load()).await;
        result
    }

    /// What has gone wrong since the last time this was called, if the user should know.
    pub fn problem(&self) -> Option<String> {
        lock(&self.problem).take()
    }
}

async fn update_list(http: &reqwest::Client, file: &Path, url: &str) -> Result<(), String> {
    let response = http.get(url).send().await;
    let mut response = response.map_err(|error| cause(&error))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("the server answered {status}"));
    }
    let list = read_body(&mut response).await?;
    // Some networks answer everything with a page of their own.
    if !list.starts_with(b"[Adblock") {
        return Err("the server sent something else".into());
    }
    files::update(file, |_| Ok(Some(list)))
}

fn is_old(file: &Path) -> bool {
    let changed = fs::metadata(file).and_then(|about| about.modified());
    // A time in the future is as good as none.
    let age = changed.ok().and_then(|changed| changed.elapsed().ok());
    age.is_none_or(|age| age > MAX_AGE)
}

#[cfg(test)]
mod tests;
