//! Files of which only the start is here. They stay when the connection breaks or when Ocelot ends, and a list
//! says how to get the rest.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use blitz_traits::net::Request;
use reqwest::StatusCode;
use reqwest::header::{
    ACCEPT_RANGES, CONTENT_ENCODING, CONTENT_RANGE, DATE, ETAG, HeaderMap, HeaderName,
    LAST_MODIFIED, REFERER,
};
use url::Url;

use super::numbered;
use crate::files;
use crate::net::{Response, lock};

/// How many files can have the same name but for a number.
const MOST_NUMBERS: usize = 1000;

/// Tells one version of a file from the others, so that only parts of the same one come together.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Edition {
    /// The name of the version, such as `"5f3a"`. Empty if the server gives it none.
    pub tag: String,
    /// When the file last changed. Empty if the server does not say, or if it may have changed again since.
    pub date: String,
    /// How it is compressed on the way.
    pub encoding: String,
}

impl Edition {
    pub fn of(headers: &HeaderMap) -> Self {
        /// Within this time, a file can change twice without another date.
        const UNSURE: Duration = Duration::from_secs(60);
        let text = |name: HeaderName| {
            let value = headers.get(name).and_then(|value| value.to_str().ok());
            value.unwrap_or_default().trim().to_owned()
        };
        let mut edition = Self {
            encoding: text(CONTENT_ENCODING).to_ascii_lowercase(),
            ..Self::default()
        };
        if text(ACCEPT_RANGES).eq_ignore_ascii_case("none") {
            return edition;
        }
        // The others start with `W/`, and only say that a person would not see a difference.
        edition.tag = Some(text(ETAG))
            .filter(|tag| tag.starts_with('"'))
            .unwrap_or_default();
        let (date, now) = (text(LAST_MODIFIED), text(DATE));
        if let (Ok(changed), Ok(now)) = (
            httpdate::parse_http_date(&date),
            httpdate::parse_http_date(&now),
        ) && now.duration_since(changed).is_ok_and(|time| time >= UNSURE)
        {
            edition.date = date;
        }
        edition
    }

    /// How a server knows this version when it is asked for a part of it.
    pub fn mark(&self) -> Option<&str> {
        [&self.tag, &self.date]
            .into_iter()
            .map(String::as_str)
            .find(|mark| !mark.is_empty())
    }

    /// Whether nothing speaks against this being the same edition.
    pub fn fits(&self, other: &Self) -> bool {
        let differs = |a: &str, b: &str| !a.is_empty() && !b.is_empty() && a != b;
        self.encoding == other.encoding
            && !differs(&self.tag, &other.tag)
            && !differs(&self.date, &other.date)
    }
}

/// Which part of a file an answer has: the position of its first byte, and the size of the whole file if the
/// server says so. Gives nothing for whole files.
pub fn range(status: StatusCode, headers: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let range = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let (range, size) = range.trim().strip_prefix("bytes ")?.split_once('/')?;
    let start = range.trim().split_once('-')?.0.parse().ok()?;
    (status == StatusCode::PARTIAL_CONTENT).then(|| (start, size.trim().parse().ok()))
}

/// What a server has said about a file.
#[derive(Clone, PartialEq, Debug)]
pub struct About {
    /// Where it came from in the end. Others that have the same file may have another version of it.
    pub url: Url,
    pub edition: Edition,
    pub size: Option<u64>,
    pub kind: String,
}

impl About {
    pub fn of(response: &Response) -> Self {
        Self {
            url: response.url.clone(),
            edition: response.edition.clone(),
            size: response.body.size,
            kind: response.kind.clone(),
        }
    }
}

/// A file of which only the start is here, and how to get the rest.
#[derive(Clone, PartialEq, Debug)]
pub struct Unfinished {
    folder: PathBuf,
    name: String,
    number: usize,
    /// What the user has opened.
    pub address: Url,
    referer: Option<String>,
    /// Whether it has to stay compressed on the way.
    pub packed: bool,
    pub about: About,
}

impl Unfinished {
    /// Gives nothing if the server could not tell later which version of the file this is.
    pub fn new(place: &Place, request: &Request, packed: bool, about: &About) -> Option<Self> {
        about.edition.mark()?;
        let referer = request.headers.get(REFERER);
        Some(Self {
            folder: place.dir.clone(),
            name: place.name.clone(),
            number: place.number,
            address: request.url.clone(),
            referer: referer.and_then(|it| it.to_str().ok()).map(str::to_owned),
            packed,
            about: about.clone(),
        })
    }

    pub fn request(&self) -> Request {
        let mut request = Request::get(self.address.clone());
        if let Some(referer) = self.referer.as_ref().and_then(|it| it.parse().ok()) {
            request.headers.insert(REFERER, referer);
        }
        request
    }

    /// What the file will be called.
    pub fn name(&self) -> String {
        numbered(&self.name, self.number)
    }

    /// Where it will be.
    pub fn path(&self) -> PathBuf {
        self.folder.join(self.name())
    }

    fn part(&self) -> PathBuf {
        part(&self.folder, &self.name, self.number)
    }

    /// How many bytes are here.
    pub fn saved(&self) -> u64 {
        self.part().metadata().map_or(0, |about| about.len())
    }

    fn to_text(&self) -> Option<String> {
        let folder = self.folder.to_str().filter(|path| !path.contains('\n'))?;
        let About {
            url,
            edition,
            size,
            kind,
        } = &self.about;
        let size = size.map(|size| size.to_string());
        let lines = [
            ("name", format!("{} {}", self.number, self.name)),
            ("folder", folder.to_owned()),
            ("address", self.address.to_string()),
            ("referer", self.referer.clone().unwrap_or_default()),
            ("packed", if self.packed { "yes" } else { "" }.to_owned()),
            ("from", url.to_string()),
            ("tag", edition.tag.clone()),
            ("date", edition.date.clone()),
            ("encoding", edition.encoding.clone()),
            ("size", size.unwrap_or_default()),
            ("kind", kind.clone()),
        ];
        let lines = lines.iter().filter(|(_, value)| !value.is_empty());
        Some(
            lines
                .map(|(key, value)| format!("{key} {value}\n"))
                .collect(),
        )
    }

    /// Reads the lines about one file.
    fn parse(lines: &[(&str, &str)]) -> Option<Self> {
        let value = |wanted: &str| {
            let mut lines = lines.iter();
            Some(lines.find(|(key, _)| *key == wanted)?.1)
        };
        let text = |key: &str| value(key).unwrap_or_default().to_owned();
        let (number, name) = value("name")?.split_once(' ')?;
        let edition = Edition {
            tag: text("tag"),
            date: text("date"),
            encoding: text("encoding"),
        };
        edition.mark()?;
        Some(Self {
            folder: value("folder")?.into(),
            name: name.into(),
            number: number.parse().ok()?,
            address: Url::parse(value("address")?).ok()?,
            referer: value("referer").map(str::to_owned),
            packed: value("packed").is_some(),
            about: About {
                url: Url::parse(value("from")?).ok()?,
                edition,
                size: value("size").and_then(|size| size.parse().ok()),
                kind: text("kind"),
            },
        })
    }
}

/// Which files are not complete. All windows share the list, and each keeps the files locked that it is saving.
#[derive(Default)]
pub struct Shelf {
    /// Several lines for each file, and the first one has its name. Without it, nothing is kept.
    file: Option<PathBuf>,
}

impl Shelf {
    pub fn open(file: Option<PathBuf>) -> Self {
        Self { file }
    }

    /// Those that no window is saving now.
    pub fn free(&self) -> Vec<Unfinished> {
        let mut all = self.all().unwrap_or_default();
        all.retain(|one| lock_part(&one.part()).is_ok());
        all
    }

    /// Whether a file is still on the list, and no window is saving it.
    pub fn is_free(&self, one: &Unfinished) -> bool {
        self.free().iter().any(|other| other.part() == one.part())
    }

    /// The start of a file that the user has come to again, if it has not changed since.
    pub fn find(&self, address: &Url, packed: bool, about: &About) -> Option<Unfinished> {
        let is_same = |one: &Unfinished| {
            one.address == *address
                && one.packed == packed
                && one.about.size == about.size
                && one.about.edition == about.edition
        };
        self.free().into_iter().find(is_same)
    }

    fn all(&self) -> Option<Vec<Unfinished>> {
        Some(parse(files::read(self.file.as_ref()?).ok()?))
    }

    /// Puts a file on the list, in place of what that has said about it before.
    pub(super) fn keep(&self, one: &Unfinished) -> bool {
        one.to_text().is_some() && self.change(one, true)
    }

    pub(super) fn forget(&self, one: &Unfinished) {
        self.change(one, false);
    }

    /// Throws away what is here of a file, unless another window is saving it.
    pub fn delete(&self, one: &Unfinished) {
        if let Ok(_file) = lock_part(&one.part()) {
            let _ = fs::remove_file(one.part());
            self.forget(one);
        }
    }

    fn change(&self, one: &Unfinished, stays: bool) -> bool {
        let Some(file) = &self.file else { return false };
        let result = files::update(file, |content| {
            let mut all = parse(content);
            // The user can delete the files too.
            all.retain(|other| other.part() != one.part() && other.part().exists());
            all.extend(stays.then(|| one.clone()));
            let text = all.iter().filter_map(Unfinished::to_text);
            Ok(Some(text.collect::<String>().into_bytes()))
        });
        result.is_ok()
    }

    /// Opens a file to add the rest, and tells where that goes.
    pub(super) fn take(&self, one: &Unfinished) -> Result<(Place, File), String> {
        let mut file = lock_part_soon(&one.part())?;
        // Another window may have completed it just before it was locked here.
        let all = self.all().unwrap_or_default();
        if !all.iter().any(|other| other.part() == one.part()) {
            return Err("it is already complete".into());
        }
        file.seek(SeekFrom::End(0))
            .map_err(|error| error.to_string())?;
        let place = Place {
            dir: one.folder.clone(),
            name: one.name.clone(),
            number: one.number,
            part: one.part(),
            is_over: Mutex::new(false),
        };
        Ok((place, file))
    }
}

/// Leaves out whatever makes no sense.
fn parse(content: Option<Vec<u8>>) -> Vec<Unfinished> {
    let content = content.unwrap_or_default();
    let content = String::from_utf8_lossy(&content);
    let lines: Vec<_> = content
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect();
    let files = lines.chunk_by(|_, (key, _)| *key != "name");
    files.filter_map(Unfinished::parse).collect()
}

/// Opens an incomplete file. Fails if any window is saving it. The lock ends with the file that this gives.
fn lock_part(part: &Path) -> Result<File, String> {
    let file = OpenOptions::new().write(true).open(part);
    let file = file.map_err(|error| error.to_string())?;
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => Err("another window is saving it".into()),
        // Some disks in networks know no locks.
        _ => Ok(file),
    }
}

/// The same, but tries it for a moment. Programs that Ocelot starts have its locks until they really run, even
/// if Ocelot itself has only looked at the file.
fn lock_part_soon(part: &Path) -> Result<File, String> {
    const PAUSE: Duration = Duration::from_millis(5);
    const TRIES: usize = 20;
    for _ in 1..TRIES {
        if let Ok(file) = lock_part(part) {
            return Ok(file);
        }
        std::thread::sleep(PAUSE);
    }
    lock_part(part)
}

/// Where a file goes. It has another name until it is complete.
pub struct Place {
    pub(super) dir: PathBuf,
    name: String,
    pub(super) number: usize,
    part: PathBuf,
    /// Whether the file is complete, or will never be.
    is_over: Mutex<bool>,
}

fn part(dir: &Path, name: &str, number: usize) -> PathBuf {
    dir.join(format!("{}.part", numbered(name, number)))
}

fn create_new(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

impl Place {
    /// Finds a name that no file has yet.
    pub(super) fn find(dir: &Path, name: &str) -> io::Result<(Self, File)> {
        for number in 0..MOST_NUMBERS {
            let part = part(dir, name, number);
            let output = match create_new(&part) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                output => output?,
            };
            // Only from now on, no other download can take the name. This also finds links that lead nowhere.
            if dir.join(numbered(name, number)).symlink_metadata().is_ok() {
                let _ = fs::remove_file(&part);
                continue;
            }
            // Nobody else knows this file yet, so this only fails where there are no locks.
            let _ = output.try_lock();
            let place = Self {
                dir: dir.to_owned(),
                name: name.to_owned(),
                number,
                part,
                is_over: Mutex::new(false),
            };
            return Ok((place, output));
        }
        Err(io::Error::other("there are too many files with this name"))
    }

    /// Gives the complete file its name.
    pub(super) fn finish(&self) -> io::Result<PathBuf> {
        let mut is_over = lock(&self.is_over);
        if *is_over {
            return Err(io::Error::other("it was stopped"));
        }
        for number in self.number..MOST_NUMBERS {
            let file = self.dir.join(numbered(&self.name, number));
            // Another program may have taken the name by now, and renaming would replace its file.
            match create_new(&file) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                created => created?,
            };
            if let Err(error) = fs::rename(&self.part, &file) {
                let _ = fs::remove_file(&file);
                return Err(error);
            }
            *is_over = true;
            return Ok(file);
        }
        Err(io::Error::other("there are too many files with this name"))
    }

    pub(super) fn give_up(&self) {
        let mut is_over = lock(&self.is_over);
        if !*is_over {
            let _ = fs::remove_file(&self.part);
            *is_over = true;
        }
    }
}

#[cfg(test)]
mod tests;
