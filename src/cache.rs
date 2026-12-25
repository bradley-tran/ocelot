//! Keeps files that servers allow to be used again, so that pages load faster the next time.
//!
//! Each site has its own copies. With shared ones, a page could find out what else the user has
//! visited from how fast a file arrives.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest::{SHA256, digest};
use reqwest::StatusCode;
use reqwest::header::{self, HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use tokio::sync::OwnedMutexGuard;
use tokio::task::spawn_blocking;
use tokio::time::timeout;
use url::Url;

use crate::files;
use crate::net::lock;

/// How much all files may take up together.
const MOST: u64 = 300 << 20;
/// Larger ones are not worth the space.
pub const LARGEST: usize = 16 << 20;
/// How long at most to use a file when the server does not say for how long it is good.
const LONGEST_GUESS: u64 = 24 * 60 * 60;
/// How long to wait for someone else who is getting the same file.
const PATIENCE: Duration = Duration::from_secs(5);

/// Without a folder, it keeps nothing.
#[derive(Default)]
pub struct Cache {
    dir: Option<PathBuf>,
    /// How much the files take up.
    size: Arc<AtomicU64>,
    /// The files that someone is getting.
    busy: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
}

/// The place for one file. Others who want the same file wait while someone has it.
pub struct Slot {
    url: String,
    file: PathBuf,
    size: Arc<AtomicU64>,
    _turn: Option<OwnedMutexGuard<()>>,
}

/// A server's answer that can be used again.
pub struct Kept {
    head: Head,
    pub body: Vec<u8>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Head {
    url: String,
    status: u16,
    headers: Vec<(String, Vec<u8>)>,
    /// What the request said that the answer depends on, in a form that gives nothing away.
    asked: Vec<(String, Option<String>)>,
    /// In seconds since 1970, like all times here.
    since: u64,
    good_until: u64,
    length: u64,
}

impl Cache {
    pub fn open(dir: PathBuf) -> Self {
        let cache = Self {
            dir: Some(dir.clone()),
            ..Self::default()
        };
        let size = cache.size.clone();
        // This only matters for the next file that is stored, so nobody has to wait for it.
        thread::spawn(move || {
            size.fetch_add(
                list(&dir).iter().map(|file| file.size).sum(),
                Ordering::Relaxed,
            );
        });
        cache
    }

    /// The place for a file. The variant tells requests apart that servers may answer in different
    /// ways without saying so.
    pub async fn slot(&self, site: &str, variant: &str, url: &Url) -> Option<Slot> {
        let name = name(site, variant, url);
        let file = self.dir.as_ref()?.join(&name);
        let turn = {
            let mut busy = lock(&self.busy);
            busy.retain(|_, turn| turn.strong_count() > 0);
            let turn = busy.get(&name).and_then(Weak::upgrade).unwrap_or_default();
            busy.insert(name, Arc::downgrade(&turn));
            turn
        };
        Some(Slot {
            url: url.to_string(),
            file,
            size: self.size.clone(),
            _turn: timeout(PATIENCE, turn.lock_owned()).await.ok(),
        })
    }

    /// Forgets a file, because the page has asked the server to change it.
    pub fn forget(&self, site: &str, variants: &[String], url: &Url) {
        for variant in variants {
            if let Some(dir) = &self.dir {
                let _ = fs::remove_file(dir.join(name(site, variant, url)));
            }
        }
    }
}

fn name(site: &str, variant: &str, url: &Url) -> String {
    hash(format!("{site}\n{variant}\n{url}").as_bytes())
}

fn hash(bytes: &[u8]) -> String {
    let digest = digest(&SHA256, bytes);
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

impl Slot {
    /// What is there, if it answers a request like this one.
    pub async fn read(&self, request: &HeaderMap) -> Option<Kept> {
        let file = self.file.clone();
        let kept = spawn_blocking(move || read(&file)).await.ok()??;
        (kept.head.url == self.url && kept.head.fits(request)).then_some(kept)
    }

    /// Stores an answer, or removes what is there if it cannot be stored. Whoever asks for the same
    /// thing next gets it from here.
    pub fn save(self, head: Option<Head>, body: Vec<u8>) {
        spawn_blocking(move || {
            // Nothing is lost if this fails, except time.
            let _ = match head {
                Some(head) if body.len() <= LARGEST => self.write(head, &body),
                _ => fs::remove_file(&self.file),
            };
        });
    }

    fn write(&self, mut head: Head, body: &[u8]) -> io::Result<()> {
        static LAST: AtomicU64 = AtomicU64::new(0);
        head.length = body.len() as u64;
        let head = postcard::to_stdvec(&head).map_err(io::Error::other)?;
        let start = u32::try_from(head.len()).map_err(io::Error::other)?;
        let dir = self.file.parent().ok_or(io::ErrorKind::NotFound)?;
        files::make_dir(dir)?;
        // Several can write the same file, and nobody should see half of one.
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let new = self
            .file
            .with_extension(format!("{}-{number}", std::process::id()));
        let mut output = files::create(&new)?;
        output.write_all(&start.to_le_bytes())?;
        output.write_all(&head)?;
        output.write_all(body)?;
        drop(output);
        let old = fs::metadata(&self.file).map_or(0, |old| old.len());
        fs::rename(new, &self.file)?;
        let new = (4 + head.len() + body.len()) as u64;
        let before = self.size.fetch_add(new, Ordering::Relaxed);
        // Another window may have made this wrong, so it is only a reason to look.
        if (before + new).saturating_sub(old) > MOST {
            self.size.store(tidy(dir, MOST), Ordering::Relaxed);
        }
        Ok(())
    }
}

fn read(path: &Path) -> Option<Kept> {
    let mut file = File::open(path).ok()?;
    let mut content = Vec::new();
    file.read_to_end(&mut content).ok()?;
    let (start, rest) = content.split_first_chunk()?;
    let start = u32::from_le_bytes(*start) as usize;
    let head: Head = postcard::from_bytes(rest.get(..start)?).ok()?;
    let body = content.split_off(4 + start);
    if body.len() as u64 != head.length {
        return None;
    }
    // The files that nobody has used for the longest time are the first to go.
    let _ = File::options()
        .append(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()));
    Some(Kept { head, body })
}

struct Listed {
    path: PathBuf,
    size: u64,
    used: SystemTime,
}

fn list(dir: &Path) -> Vec<Listed> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let about = entry.metadata().ok().filter(fs::Metadata::is_file)?;
            Some(Listed {
                path: entry.path(),
                size: about.len(),
                used: about.modified().ok()?,
            })
        })
        .collect()
}

/// Makes room if the files take up more than they should. Gives how much is left.
fn tidy(dir: &Path, most: u64) -> u64 {
    let mut files = list(dir);
    let mut size: u64 = files.iter().map(|file| file.size).sum();
    if size <= most {
        return size;
    }
    files.sort_by_key(|file| file.used);
    for file in files {
        // This leaves some space, so that it does not have to happen for every new file.
        if size <= most / 4 * 3 {
            break;
        }
        if fs::remove_file(file.path).is_ok() {
            size -= file.size;
        }
    }
    size
}

impl Kept {
    pub fn is_good(&self) -> bool {
        self.head.is_good(now())
    }

    pub fn status(&self) -> StatusCode {
        StatusCode::from_u16(self.head.status).unwrap_or_default()
    }

    pub fn headers(&self) -> HeaderMap {
        self.head.headers()
    }

    /// Lets the server say that nothing has changed instead of sending everything again.
    pub fn compare(&self, request: &mut HeaderMap) {
        let headers = self.head.headers();
        for (old, question) in [
            (header::ETAG, header::IF_NONE_MATCH),
            (header::LAST_MODIFIED, header::IF_MODIFIED_SINCE),
        ] {
            if let Some(value) = headers.get(old) {
                request.insert(question, value.clone());
            }
        }
    }

    /// Takes note that the server has said that nothing has changed. Gives what to store, if it
    /// can still be stored.
    pub fn renew(
        &mut self,
        request: &HeaderMap,
        answer: &HeaderMap,
        may_guess: bool,
    ) -> Option<Head> {
        let mut headers = self.head.headers();
        for name in answer.keys() {
            // These are about the answer that has no content.
            if !name.as_str().starts_with("content-") {
                headers.remove(name);
                for value in answer.get_all(name) {
                    headers.append(name, value.clone());
                }
            }
        }
        self.head.headers = to_list(&headers);
        let (url, status) = (&self.head.url, self.status());
        Head::new(url, request, status, &headers, now(), may_guess)
    }
}

impl Head {
    /// Describes an answer, unless it cannot be used again. Without the permission to guess, it is
    /// only used for as long as the server says.
    pub fn of(
        slot: &Slot,
        request: &HeaderMap,
        status: StatusCode,
        answer: &HeaderMap,
        may_guess: bool,
    ) -> Option<Self> {
        Self::new(&slot.url, request, status, answer, now(), may_guess)
    }

    fn new(
        url: &str,
        request: &HeaderMap,
        status: StatusCode,
        answer: &HeaderMap,
        now: u64,
        may_guess: bool,
    ) -> Option<Self> {
        let rules = Rules::of(answer);
        let varies = list_of(answer, &header::VARY);
        if rules.has("no-store") || varies.iter().any(|name| name == "*") {
            return None;
        }
        let good_until = now + good_for(status, answer, &rules, now, may_guess);
        let is_good = good_until > now;
        let can_ask =
            answer.contains_key(header::ETAG) || answer.contains_key(header::LAST_MODIFIED);
        let is_worth_it = match status.as_u16() {
            200 | 203 => is_good || can_ask,
            301 | 302 | 307 | 308 | 404 | 410 => is_good,
            _ => false,
        };
        is_worth_it.then(|| Self {
            url: url.to_owned(),
            status: status.as_u16(),
            headers: to_list(answer),
            asked: varies
                .into_iter()
                .map(|name| {
                    let value = asked(request, &name);
                    (name, value)
                })
                .collect(),
            since: now,
            good_until,
            length: 0,
        })
    }

    /// Whether the server would give the same answer to this request.
    fn fits(&self, request: &HeaderMap) -> bool {
        let mut varies = self.asked.iter();
        varies.all(|(name, value)| asked(request, name) == *value)
    }

    fn is_good(&self, now: u64) -> bool {
        // If the clock was turned back, there is no telling how old this is.
        (self.since..self.good_until).contains(&now)
    }

    fn headers(&self) -> HeaderMap {
        let headers = self.headers.iter().filter_map(|(name, value)| {
            let name = HeaderName::from_bytes(name.as_bytes()).ok()?;
            Some((name, HeaderValue::from_bytes(value).ok()?))
        });
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.append(name, value);
        }
        map
    }
}

fn to_list(headers: &HeaderMap) -> Vec<(String, Vec<u8>)> {
    /// These are only about one transfer. Cookies have been dealt with when they arrived.
    const PASSING: [HeaderName; 6] = [
        header::CONNECTION,
        header::SET_COOKIE,
        header::TE,
        header::TRAILER,
        header::TRANSFER_ENCODING,
        header::UPGRADE,
    ];
    headers
        .iter()
        .filter(|(name, _)| !PASSING.contains(name) && *name != "keep-alive")
        .map(|(name, value)| (name.to_string(), value.as_bytes().to_vec()))
        .collect()
}

/// What a request says about something. This can be a cookie, so only a hash of it is stored.
fn asked(request: &HeaderMap, name: &str) -> Option<String> {
    let mut all = Vec::new();
    for value in request.get_all(name) {
        all.extend(value.as_bytes());
        all.push(b'\n');
    }
    (!all.is_empty()).then(|| hash(&all))
}

/// What the `Cache-Control` header says.
struct Rules(Vec<(String, String)>);

impl Rules {
    fn of(headers: &HeaderMap) -> Self {
        let rules = list_of(headers, &header::CACHE_CONTROL).into_iter();
        let rules = rules.map(|rule| {
            let (name, value) = rule.split_once('=').unwrap_or((&rule, ""));
            let value = value.trim().trim_matches('"');
            (name.trim().to_owned(), value.to_owned())
        });
        Self(rules.collect())
    }

    fn get(&self, name: &str) -> Option<&str> {
        let rule = self.0.iter().find(|(other, _)| other == name);
        rule.map(|(_, value)| value.as_str())
    }

    fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

/// How many seconds from now an answer can be used without asking again.
fn good_for(
    status: StatusCode,
    answer: &HeaderMap,
    rules: &Rules,
    now: u64,
    may_guess: bool,
) -> u64 {
    let text = |name| answer.get(name).and_then(|value| value.to_str().ok());
    let time = |name| {
        let time = httpdate::parse_http_date(text(name)?).ok()?;
        Some(seconds(time))
    };
    let date = time(header::DATE).unwrap_or(now);
    let is_moved = matches!(status.as_u16(), 301 | 308);
    let lifetime = if rules.has("no-cache") {
        0
    } else if let Some(age) = rules.get("max-age") {
        // More digits than fit only mean that it is good for ever.
        let is_number = !age.is_empty() && age.bytes().all(|digit| digit.is_ascii_digit());
        age.parse().unwrap_or(if is_number { u64::MAX } else { 0 })
    } else if answer.contains_key(header::EXPIRES) {
        // Servers write things like `0` to say that it is over already.
        time(header::EXPIRES).unwrap_or(0).saturating_sub(date)
    } else if text(header::PRAGMA).is_some_and(|pragma| pragma.contains("no-cache")) || !may_guess {
        0
    } else if is_moved || rules.has("immutable") {
        LONGEST_GUESS
    } else if matches!(status.as_u16(), 200 | 203) {
        // What has not changed for a long time will not change now either.
        let changed = time(header::LAST_MODIFIED).unwrap_or(date);
        (date.saturating_sub(changed) / 10).min(LONGEST_GUESS)
    } else {
        0
    };
    // It may have been on its way for a while, or in the store of someone in between.
    let age = text(header::AGE).and_then(|age| age.trim().parse().ok());
    let age = age.unwrap_or(0).max(now.saturating_sub(date));
    // Nothing is good for more than a year.
    lifetime.min(365 * 24 * 60 * 60).saturating_sub(age)
}

/// The parts of a header that is a list, in small letters.
fn list_of(headers: &HeaderMap, name: &HeaderName) -> Vec<String> {
    let values = headers.get_all(name).iter();
    let values = values.filter_map(|value| value.to_str().ok());
    let parts = values.flat_map(|value| value.split(','));
    let parts = parts.map(|part| part.trim().to_ascii_lowercase());
    parts.filter(|part| !part.is_empty()).collect()
}

fn now() -> u64 {
    seconds(SystemTime::now())
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

#[cfg(test)]
mod tests;
