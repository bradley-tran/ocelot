//! Keeps the databases of sites, which scripts know as `IndexedDB`.
//!
//! The process of a page works with a copy of its own, and nobody else knows what is in it. Here, a
//! database is only a list of names with some bytes each. Its file has all changes in a row, so that
//! a small one does not take long. A file with too much that is out of date is written anew.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{SHA256, digest};
use url::Url;

use crate::crypto::{Secret, new_secret};
use crate::files;
use crate::storage::origin_name;
use crate::wire::{Change, Content, DATABASE_LIMIT, DatabaseReply, DatabaseWish, Refusal};

/// What files of this kind start with.
const MARK: [u8; 8] = *b"OcelotD1";
/// Smaller files are not worth the trouble of cleaning up.
const WORTH_TIDYING: u64 = if cfg!(test) { 1 << 10 } else { 1 << 20 };
/// What the smallest file takes up on the disk.
const LEAST: u64 = 4 << 10;
/// How long a page waits until others are done with their changes. They can be stuck.
const PATIENCE: Duration = Duration::from_secs(2);

/// Without a folder, it keeps nothing. Pages then only have their own copies.
#[derive(Default)]
pub struct Databases {
    dir: Option<PathBuf>,
    secret: OnceLock<Secret>,
}

/// What a page knows and does.
#[derive(Default)]
pub struct Reader {
    /// How far it has read its databases, by their names.
    places: HashMap<String, Place>,
    /// Nobody else makes changes as long as this is there, unless they are tired of waiting.
    turn: Option<File>,
}

impl Reader {
    /// Lets others make changes.
    pub fn leave(&mut self) {
        self.turn = None;
    }
}

/// How far a page has read a database.
#[derive(Clone, Copy, Default)]
pub struct Place {
    /// Zero as long as there is no such database.
    id: u64,
    /// How many times the file has been written anew.
    edition: u64,
    end: u64,
    /// How much of the file was not out of date when it was last read as a whole.
    good: u64,
}

struct Database {
    file: File,
    id: u64,
    edition: u64,
    /// Where the last edition ended. The first changes here are what was left of it.
    before: u64,
    /// Where the changes start.
    start: u64,
    size: u64,
}

impl Databases {
    pub fn open(dir: PathBuf) -> Self {
        let dir = Some(dir);
        Self {
            dir,
            secret: OnceLock::new(),
        }
    }

    /// Others that keep nothing. Their pages can still read the keys that these ones send them.
    pub fn forgetful(&self) -> Self {
        Self {
            dir: None,
            secret: self.secret().into(),
        }
    }

    /// What the keys of scripts are sealed with. Otherwise, scripts could find out what is in a key by
    /// keeping it, even if they are not allowed to. It lasts as long as the databases.
    pub fn secret(&self) -> Secret {
        let make = || {
            let kept = self
                .dir
                .as_deref()
                .map(|dir| kept_secret(&dir.join("secret")));
            // Without this, keys can still be used for as long as Ocelot runs.
            kept.and_then(Result::ok).or_else(|| new_secret().ok())
        };
        *self.secret.get_or_init(|| make().unwrap_or_default())
    }

    /// Does what a page wants with the databases of its site.
    pub fn answer(&self, page: &Url, reader: &mut Reader, wish: DatabaseWish) -> DatabaseReply {
        let dir = self.dir.as_ref();
        let dir = dir.and_then(|dir| Some(dir.join(origin_name(page)?)));
        let path = |name: &str| {
            let digest = digest(&SHA256, name.as_bytes());
            let digest = digest.as_ref().iter().take(20);
            let name: String = digest.map(|byte| format!("{byte:02x}")).collect();
            Some(dir.as_ref()?.join(name).with_extension("db"))
        };
        match wish {
            DatabaseWish::Read { name, to_change } => {
                if to_change && reader.turn.is_none() {
                    reader.turn = dir.as_deref().and_then(|dir| wait(dir).ok()?);
                }
                let place = reader.places.entry(name.clone()).or_default();
                let news = path(&name).map(|path| read(&path, place));
                // A page can go on with what it has.
                let (is_all, changes) = news.and_then(Result::ok).unwrap_or_default();
                DatabaseReply::News { is_all, changes }
            }
            DatabaseWish::Write { name, changes } => {
                let result = path(&name).map_or(Ok(()), |path| {
                    let place = reader.places.entry(name.clone()).or_default();
                    write(&path, &name, place, &changes)
                });
                DatabaseReply::Done(result)
            }
            DatabaseWish::Delete(name) => {
                let result = path(&name).map_or(Ok(()), |path| {
                    reader.places.remove(&name);
                    delete(&path)
                });
                DatabaseReply::Done(result.map_err(Refusal::from))
            }
            DatabaseWish::Names => {
                let dir = dir.as_deref();
                DatabaseReply::Names(dir.map_or_else(Vec::new, names))
            }
            DatabaseWish::Size => DatabaseReply::Size(dir.as_deref().map_or(0, size_of)),
        }
    }
}

/// The secret in a file, which is made if there is none.
fn kept_secret(path: &Path) -> io::Result<Secret> {
    let _lock = lock(path)?;
    if let Ok(content) = fs::read(path)
        && let Ok(secret) = content.try_into()
    {
        return Ok(secret);
    }
    let secret = new_secret()?;
    files::replace(path, &secret)?;
    Ok(secret)
}

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Self {
        Self::Broken(error.to_string())
    }
}

/// The database in a file, and its name. Gives nothing if there is none.
fn open(path: &Path) -> io::Result<Option<(Database, String)>> {
    let mut file = match OpenOptions::new().read(true).write(true).open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => file?,
    };
    let mut start = [0; 36];
    // Files get their name when this is complete, so anything else is not from here.
    if file.read_exact(&mut start).is_err() || !start.starts_with(&MARK) {
        return Ok(None);
    }
    let number = |at: usize| {
        let bytes = start[at..at + 8].first_chunk().copied();
        u64::from_le_bytes(bytes.unwrap_or_default())
    };
    let length = start.last_chunk().copied().unwrap_or_default();
    let length = u64::from(u32::from_le_bytes(length));
    let mut name = String::new();
    (&file).take(length).read_to_string(&mut name)?;
    let database = Database {
        id: number(8),
        edition: number(16),
        before: number(24),
        start: start.len() as u64 + length,
        size: file.metadata()?.len(),
        file,
    };
    Ok(Some((database, name)))
}

impl Database {
    /// Where the changes start that a page does not know, unless it has to read everything again.
    fn news_for(&mut self, place: &Place) -> io::Result<Option<u64>> {
        if self.id != place.id {
            return Ok(None);
        }
        if self.edition == place.edition {
            return Ok(Some(place.end));
        }
        if self.edition != place.edition + 1 || self.before != place.end {
            return Ok(None);
        }
        let mut length = [0; 4];
        self.file.seek(SeekFrom::Start(self.start))?;
        self.file.read_exact(&mut length)?;
        let length = u64::from(u32::from_le_bytes(length));
        Ok(Some(self.start + 8 + length))
    }

    /// The changes from here on, and where the last one ends.
    fn changes(&mut self, from: u64) -> io::Result<(Vec<Change>, u64)> {
        let mut content = Vec::new();
        self.file.seek(SeekFrom::Start(from))?;
        self.file.read_to_end(&mut content)?;
        let (mut all, mut end) = (Vec::new(), 0);
        // The last ones can be incomplete, because someone is writing them or could not finish.
        while let Some((mut changes, length)) = unpack(&content[end..]) {
            all.append(&mut changes);
            end += length;
        }
        Ok((all, from + end as u64))
    }

    /// Whether so much of it is out of date that it should be written anew.
    fn needs_tidying(&self, good: u64) -> bool {
        self.size > WORTH_TIDYING && self.size > 2 * good
    }
}

/// Changes that belong together, as they are in a file: their length, a sum to check them, and then
/// the changes themselves.
fn pack(changes: &[Change]) -> io::Result<Vec<u8>> {
    let mut bytes = postcard::to_extend(changes, vec![0; 8]).map_err(io::Error::other)?;
    let content = &bytes[8..];
    let length = u32::try_from(content.len()).map_err(io::Error::other)?;
    let sum = crc32fast::hash(content);
    bytes[..4].copy_from_slice(&length.to_le_bytes());
    bytes[4..8].copy_from_slice(&sum.to_le_bytes());
    Ok(bytes)
}

/// The first changes in these bytes, and how many bytes they take, unless there is something wrong.
fn unpack(bytes: &[u8]) -> Option<(Vec<Change>, usize)> {
    let (length, rest) = bytes.split_first_chunk()?;
    let (sum, rest) = rest.split_first_chunk()?;
    let length = u32::from_le_bytes(*length) as usize;
    let content = rest.get(..length)?;
    if crc32fast::hash(content) != u32::from_le_bytes(*sum) {
        return None;
    }
    Some((postcard::from_bytes(content).ok()?, 8 + length))
}

/// What is left of all changes, and how much space it needs.
fn result_of(changes: Vec<Change>) -> (Vec<Change>, u64) {
    let mut last: BTreeMap<String, Content> = BTreeMap::new();
    for Change { name, content } in changes {
        match content {
            Some(content) => last.insert(name, content),
            None => last.remove(&name),
        };
    }
    let mut size = 0;
    let changes = last.into_iter().map(|(name, content)| {
        size += (name.len() + content.0.len()) as u64;
        Change {
            name,
            content: Some(content),
        }
    });
    (changes.collect(), size)
}

/// What is new since a page last read a database, and whether that is all there is, so that the page
/// has to forget what it knows.
fn read(path: &Path, place: &mut Place) -> io::Result<(bool, Vec<Change>)> {
    let Some((mut database, name)) = open(path)? else {
        let was_there = place.id != 0;
        *place = Place::default();
        return Ok((was_there, Vec::new()));
    };
    if let Some(start) = database.news_for(place)? {
        let (changes, end) = database.changes(start)?;
        (place.edition, place.end) = (database.edition, end);
        return Ok((false, changes));
    }
    let (changes, end) = database.changes(database.start)?;
    let (changes, good) = result_of(changes);
    *place = Place {
        id: database.id,
        edition: database.edition,
        end,
        good,
    };
    if database.needs_tidying(good) {
        let _lock = lock(path)?;
        // Someone else may have changed it since.
        if let Some((now, _)) = open(path)?
            && (now.id, now.edition, now.size) == (database.id, database.edition, database.size)
        {
            *place = replace(path, &name, place, &changes)?;
        }
    }
    Ok((true, changes))
}

/// Waits until no other page is about to change the databases of this site, but not forever.
fn wait(dir: &Path) -> io::Result<Option<File>> {
    files::make_dir(dir)?;
    let end = Instant::now() + PATIENCE;
    let lock = |name| -> io::Result<Option<File>> {
        let file = files::create(&dir.join(name))?;
        while file.try_lock().is_err() {
            if Instant::now() > end {
                return Ok(None);
            }
            thread::sleep(Duration::from_micros(200));
        }
        Ok(Some(file))
    };
    // Whoever is in the queue is next, even if the one before wants to go on at once.
    let _queue = lock("queue")?;
    lock("turn")
}

/// Waits until no other window writes to the databases of this site. Nobody else can as long as the
/// result is there.
fn lock(path: &Path) -> io::Result<File> {
    let dir = path.parent().ok_or(io::ErrorKind::NotFound)?;
    files::make_dir(dir)?;
    let file = files::create(&dir.join("lock"))?;
    file.lock()?;
    Ok(file)
}

fn write(path: &Path, name: &str, place: &mut Place, changes: &[Change]) -> Result<(), Refusal> {
    let batch = pack(changes)?;
    let _lock = lock(path)?;
    let dir = path.parent().unwrap_or(path);
    let new = batch.len() as u64;
    let has_room = || size_of(dir) + new <= DATABASE_LIMIT as u64;
    // This may be only because of what is out of date.
    if !has_room() {
        for path in list(dir) {
            tidy(&path)?;
        }
        if !has_room() {
            return Err(Refusal::Full);
        }
    }

    let Some((mut database, _)) = open(path)? else {
        if place.id != 0 {
            return Err(Refusal::Outdated);
        }
        let mut id = [0; 8];
        getrandom::fill(&mut id).map_err(io::Error::other)?;
        let new = Place {
            id: u64::from_le_bytes(id).max(1),
            ..Place::default()
        };
        *place = replace(path, name, &new, changes)?;
        return Ok(());
    };
    // What the page wants to change may be based on something that is not true any more.
    let start = database.news_for(place)?.ok_or(Refusal::Outdated)?;
    let (missed, end) = database.changes(start)?;
    if !missed.is_empty() {
        return Err(Refusal::Outdated);
    }
    // Nobody else is writing now, so anything after this is what someone could not finish.
    database.file.set_len(end)?;
    database.file.seek(SeekFrom::Start(end))?;
    database.file.write_all(&batch)?;
    database.size = end + new;
    (place.edition, place.end) = (database.edition, database.size);
    if database.needs_tidying(2 * place.good)
        && let Some(tidied) = tidy(path)?
    {
        *place = tidied;
    }
    Ok(())
}

/// Writes a file anew without what is out of date, if there is enough of that. Only for those whose
/// turn it is.
fn tidy(path: &Path) -> io::Result<Option<Place>> {
    let Some((mut database, name)) = open(path)? else {
        return Ok(None);
    };
    let (changes, end) = database.changes(database.start)?;
    let (changes, good) = result_of(changes);
    let place = Place {
        id: database.id,
        edition: database.edition,
        end,
        good,
    };
    Ok(Some(if database.needs_tidying(good) {
        replace(path, &name, &place, &changes)?
    } else {
        place
    }))
}

/// Writes a new edition for someone who has read the last one until its end. A crash cannot leave
/// half of it.
fn replace(path: &Path, name: &str, last: &Place, changes: &[Change]) -> io::Result<Place> {
    let new = path.with_extension("new");
    let mut file = files::create(&new)?;
    let length = u32::try_from(name.len()).map_err(io::Error::other)?;
    let mut content = Vec::from(MARK);
    let edition = last.edition + 1;
    for number in [last.id, edition, last.end] {
        content.extend(number.to_le_bytes());
    }
    content.extend(length.to_le_bytes());
    content.extend(name.as_bytes());
    content.extend(pack(changes)?);
    file.write_all(&content)?;
    // This takes a while, so it is only for files that take the place of another one.
    if path.exists() {
        file.sync_all()?;
    }
    fs::rename(new, path)?;
    Ok(Place {
        edition,
        end: content.len() as u64,
        ..*last
    })
}

fn delete(path: &Path) -> io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let _lock = lock(path)?;
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The files of a site's databases.
fn list(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let paths = entries.map(|entry| entry.path());
    paths
        .filter(|path| path.extension().is_some_and(|kind| kind == "db"))
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    let databases = list(dir).into_iter().filter_map(|path| open(&path).ok()?);
    let mut names: Vec<_> = databases.map(|(_, name)| name).collect();
    names.sort();
    names
}

/// How much the databases of a site take up.
fn size_of(dir: &Path) -> u64 {
    let files = list(dir).into_iter();
    let sizes = files.filter_map(|path| Some(fs::metadata(path).ok()?.len().max(LEAST)));
    sizes.sum()
}

#[cfg(test)]
mod tests;
