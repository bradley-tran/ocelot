//! Saves files that are not pages.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use blitz_traits::net::Request;
use encoding_rs::Encoding;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

use crate::address::percent_decode;
use crate::cell_font::{char_width, is_mark};
use crate::net::{Body, Response, lock};
use crate::policy::Gate;

/// How long a server may take to send the next part of a file.
const PATIENCE: Duration = Duration::from_secs(60);
/// Servers do not wait forever while the user thinks about saving a file. After this long, it is
/// better to ask for it again.
const FRESH: Duration = Duration::from_secs(20);
/// How many bytes a name can have. Most systems allow 255, and some more may be added to it.
const LONGEST_NAME: usize = 200;
/// How many files can have the same name but for a number.
const MOST_NUMBERS: usize = 1000;

/// A file that the user can save.
pub struct Offer {
    pub name: String,
    body: Body,
    since: Instant,
    /// Nothing if it is the answer to a form, which must not be sent again.
    origin: Option<Origin>,
}

/// How to ask for a file again.
pub struct Origin {
    pub gate: Arc<Gate>,
    pub request: Request,
    /// Whether it has to stay compressed on the way.
    pub packed: bool,
}

impl Offer {
    pub fn new(response: Response, origin: Option<Origin>) -> Self {
        Self {
            name: file_name(&response),
            body: response.body,
            since: Instant::now(),
            origin,
        }
    }

    /// A file that is here already.
    pub fn of(name: String, bytes: Vec<u8>) -> Self {
        Self {
            name,
            body: bytes.into(),
            since: Instant::now(),
            origin: None,
        }
    }

    /// How many bytes it has, if the server says so.
    pub fn size(&self) -> Option<u64> {
        self.body.size
    }

    async fn fresh_body(self) -> Result<Body, String> {
        let Some(origin) = self.origin.filter(|_| self.since.elapsed() > FRESH) else {
            return Ok(self.body);
        };
        let client = &origin.gate.client;
        let response = client.open(origin.request, origin.packed);
        let response = in_time(response).await?;
        match response.problem {
            Some(status) => Err(format!("the server answered {status}")),
            None => Ok(response.body),
        }
    }
}

async fn in_time<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let result = timeout(PATIENCE, work).await;
    result.unwrap_or_else(|_| Err("the server has stopped sending".into()))
}

/// A file that is being saved. If this is dropped before the end, nothing remains of the file.
pub struct Download {
    pub name: String,
    pub size: Option<u64>,
    saved: Arc<AtomicU64>,
    place: Arc<Place>,
    task: JoinHandle<Result<String, String>>,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.task.abort();
        self.place.give_up();
    }
}

impl Download {
    /// Starts to save a file in a folder, beside the ones that are there already.
    pub fn start(offer: Offer, dir: &Path) -> Result<Self, String> {
        let explain = |error| format!("Could not save {}: {error}", offer.name);
        fs::create_dir_all(dir).map_err(explain)?;
        let (place, file) = Place::find(dir, &offer.name).map_err(explain)?;
        let (place, saved) = (Arc::new(place), Arc::new(AtomicU64::new(0)));
        Ok(Self {
            name: numbered(&offer.name, place.number),
            size: offer.size(),
            saved: saved.clone(),
            place: place.clone(),
            task: tokio::spawn(async move {
                let name = offer.name.clone();
                let result = receive(offer, file, &saved).await;
                let result = result.and_then(|()| place.finish().map_err(|e| e.to_string()));
                result.map_err(|error| {
                    place.give_up();
                    format!("Could not save {name}: {error}")
                })
            }),
        })
    }

    /// How many bytes have been saved so far.
    pub fn saved(&self) -> u64 {
        self.saved.load(Ordering::Relaxed)
    }
}

async fn receive(offer: Offer, mut file: File, saved: &AtomicU64) -> Result<(), String> {
    let mut body = offer.fresh_body().await?;
    while let Some(part) = in_time(body.next()).await? {
        file.write_all(&part).map_err(|error| error.to_string())?;
        saved.fetch_add(part.len() as u64, Ordering::Relaxed);
    }
    // Some disks only say now that they are full, and slow ones need a while for it.
    let sync = tokio::task::spawn_blocking(move || file.sync_all()).await;
    let sync = sync.unwrap_or_else(|error| Err(error.into()));
    sync.map_err(|error| error.to_string())
}

/// Waits for the end of any download and takes it out of the list. Gives the name of the new file.
pub async fn finished(all: &mut Vec<Download>) -> Result<String, String> {
    std::future::poll_fn(|cx| {
        for index in 0..all.len() {
            if let Poll::Ready(result) = Pin::new(&mut all[index].task).poll(cx) {
                let name = all.remove(index).name.clone();
                let crash = |error| Err(format!("Could not save {name}: {error}"));
                return Poll::Ready(result.unwrap_or_else(crash));
            }
        }
        Poll::Pending
    })
    .await
}

/// Where a file goes. It has another name until it is complete.
struct Place {
    dir: PathBuf,
    name: String,
    number: usize,
    part: PathBuf,
    /// Whether the file is complete, or will never be.
    is_over: Mutex<bool>,
}

fn create_new(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

impl Place {
    /// Finds a name that no file has yet.
    fn find(dir: &Path, name: &str) -> io::Result<(Self, File)> {
        for number in 0..MOST_NUMBERS {
            let file = numbered(name, number);
            // This also finds links that lead nowhere.
            if dir.join(&file).symlink_metadata().is_ok() {
                continue;
            }
            let part = dir.join(format!("{file}.part"));
            let output = match create_new(&part) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                output => output?,
            };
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
    fn finish(&self) -> io::Result<String> {
        let mut is_over = lock(&self.is_over);
        if *is_over {
            return Err(io::Error::other("it was stopped"));
        }
        for number in self.number..MOST_NUMBERS {
            let name = numbered(&self.name, number);
            let file = self.dir.join(&name);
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
            return Ok(name);
        }
        Err(io::Error::other("there are too many files with this name"))
    }

    fn give_up(&self) {
        let mut is_over = lock(&self.is_over);
        if !*is_over {
            let _ = fs::remove_file(&self.part);
            *is_over = true;
        }
    }
}

/// A name with a number, such as `a (1).pdf`, unless that is zero.
fn numbered(name: &str, number: usize) -> String {
    let (stem, ending) = split_ending(name);
    match number {
        0 => name.to_owned(),
        _ => format!("{stem} ({number}){ending}"),
    }
}

/// A name without its ending, and the ending with its dot. Archives can have two of them.
fn split_ending(name: &str) -> (&str, &str) {
    const LONGEST: usize = 20;
    let dot = name.rfind('.').filter(|dot| *dot > 0);
    let dot = dot.filter(|dot| name.len() - dot <= LONGEST && !name[*dot..].contains(' '));
    let (stem, _) = name.split_at(dot.unwrap_or(name.len()));
    let stem = match stem.strip_suffix(".tar") {
        Some(rest) if dot.is_some() && !rest.is_empty() => rest,
        _ => stem,
    };
    name.split_at(stem.len())
}

/// Whether a server wants a file to be saved instead of shown.
pub fn is_attachment(disposition: &str) -> bool {
    let kind = disposition.trim_start().split([';', '=', ' ']).next();
    // Some servers only give a name.
    let shown = ["", "inline", "filename", "filename*"];
    !kind.is_some_and(|kind| shown.iter().any(|shown| kind.eq_ignore_ascii_case(shown)))
}

/// Whether a file was compressed before the server sent it, but no longer is. Some servers say of
/// all compressed files that they were only compressed on the way.
pub fn was_unpacked(response: &Response, start: &[u8]) -> bool {
    let name = file_name(response).to_lowercase();
    let is_packed = [".gz", ".tgz", ".svgz"]
        .iter()
        .any(|ending| name.ends_with(ending))
        || matches!(&*response.kind, "application/gzip" | "application/x-gzip");
    is_packed && !start.starts_with(b"\x1f\x8b")
}

/// What to call a file. The server may give it a name, and its address has one too.
pub fn file_name(response: &Response) -> String {
    let given = given_name(&response.disposition).map(|name| clean_name(&name));
    if let Some(name) = given.filter(|name| !name.is_empty()) {
        return with_ending(&name, &response.kind, false);
    }
    let last = response
        .url
        .path_segments()
        .and_then(|mut all| all.next_back());
    let last = last.unwrap_or_default();
    let name = String::from_utf8(percent_decode(last)).unwrap_or_else(|_| last.to_owned());
    let name = clean_name(&name);
    let name = if name.is_empty() { "download" } else { &name };
    with_ending(name, &response.kind, true)
}

/// Adds the usual ending for a type of file if there is none, or if it is the one of a program
/// that has made the file.
fn with_ending(name: &str, kind: &str, may_be_program: bool) -> String {
    const ENDINGS: [(&str, &str); 22] = [
        ("application/epub+zip", "epub"),
        ("application/gzip", "gz"),
        ("application/json", "json"),
        ("application/pdf", "pdf"),
        ("application/x-7z-compressed", "7z"),
        ("application/x-gzip", "gz"),
        ("application/x-tar", "tar"),
        ("application/x-zip-compressed", "zip"),
        ("application/zip", "zip"),
        ("audio/mpeg", "mp3"),
        ("audio/ogg", "ogg"),
        ("image/avif", "avif"),
        ("image/gif", "gif"),
        ("image/jpeg", "jpg"),
        ("image/png", "png"),
        ("image/svg+xml", "svg"),
        ("image/webp", "webp"),
        ("text/calendar", "ics"),
        ("text/csv", "csv"),
        ("text/plain", "txt"),
        ("video/mp4", "mp4"),
        ("video/webm", "webm"),
    ];
    const PROGRAMS: [&str; 9] = [
        "asp", "aspx", "cgi", "do", "htm", "html", "jsp", "php", "pl",
    ];
    let Some((_, usual)) = ENDINGS.iter().find(|(other, _)| *other == kind) else {
        return name.to_owned();
    };
    let (stem, ending) = split_ending(name);
    let ending = ending.trim_start_matches('.').to_lowercase();
    // The end of a version number is no ending.
    if !ending.contains(|c: char| c.is_alphabetic()) {
        format!("{name}.{usual}")
    } else if may_be_program && PROGRAMS.contains(&ending.as_str()) {
        format!("{stem}.{usual}")
    } else {
        name.to_owned()
    }
}

/// Makes a name safe to use. It comes from a server, so it could lead to another folder, hide the
/// file, or look like another kind of file.
fn clean_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c });
    let name: String = name.filter(|c| char_width(*c) > 0 || is_mark(*c)).collect();
    let name = name.trim_start_matches(|c| matches!(c, ' ' | '.' | '-') || is_mark(c));
    let name = name.trim_end_matches([' ', '.']);
    let (stem, ending) = split_ending(name);
    let stem = &stem[..stem.floor_char_boundary(LONGEST_NAME - ending.len())];
    format!("{stem}{ending}")
}

/// The name that a server gives a file, such as in `attachment; filename="a.pdf"`.
fn given_name(disposition: &str) -> Option<String> {
    let mut plain = None;
    let mut rest = disposition;
    while let Some((before, after)) = rest.split_once('=') {
        let name = before
            .trim_end()
            .rsplit([';', ' '])
            .next()
            .unwrap_or_default();
        let (value, after) = parameter(after.trim_start());
        if name.eq_ignore_ascii_case("filename*")
            && let Some(name) = coded_name(&value)
        {
            // This one can have all letters, so it is better.
            return Some(name);
        }
        if name.eq_ignore_ascii_case("filename") {
            // Many servers use the codes of addresses here, although they have no meaning.
            let decoded = String::from_utf8(percent_decode(&value));
            plain = plain.or(Some(decoded.unwrap_or(value)));
        }
        rest = after;
    }
    plain
}

/// A value at the start of a text, which can be in quotes, and what follows it.
fn parameter(text: &str) -> (String, &str) {
    let Some(quoted) = text.strip_prefix('"') else {
        let end = text.find(';').unwrap_or(text.len());
        return (text[..end].trim().to_owned(), &text[end..]);
    };
    let mut value = String::new();
    let mut chars = quoted.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return (value, &quoted[at + 1..]),
            '\\' => value.extend(chars.next().map(|(_, c)| c)),
            _ => value.push(c),
        }
    }
    (value, "")
}

/// A name that says how it is stored, such as `UTF-8''%C3%A0.pdf`.
fn coded_name(value: &str) -> Option<String> {
    let mut parts = value.splitn(3, '\'');
    let charset = Encoding::for_label(parts.next()?.as_bytes())?;
    let bytes = percent_decode(parts.nth(1)?);
    Some(charset.decode(&bytes).0.into_owned())
}

/// A number of bytes for people.
pub fn size_text(bytes: u64) -> String {
    let mut size = bytes as f64;
    let mut units = ["kB", "MB", "GB"].into_iter();
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let mut unit = "";
    // Rounded, 999.5 would become 1000.
    while size >= 999.5
        && let Some(next) = units.next()
    {
        (size, unit) = (size / 1000.0, next);
    }
    if size < 9.95 {
        format!("{size:.1} {unit}")
    } else {
        format!("{size:.0} {unit}")
    }
}

#[cfg(test)]
mod tests;
