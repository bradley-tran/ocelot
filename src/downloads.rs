//! Saves files that are not pages.

use std::fmt::Display;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Poll;
use std::time::Duration;

use blitz_traits::net::Request;
use encoding_rs::Encoding;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};
use url::Url;

use crate::address::percent_decode;
use crate::cell_font::{char_width, is_mark};
use crate::files::KINDS;
use crate::net::{Body, MAX_BODY, Response, lock};
use crate::policy::Gate;
use crate::saved::SavedFile;
use crate::visited::now;

mod job;
pub mod parts;

use job::{Job, Progress};
use parts::{About, Edition, Place, Shelf, Unfinished};

/// How long a server may take to send the next part of a file.
const PATIENCE: Duration = Duration::from_secs(60);
/// Servers do not wait forever while the user thinks about saving a file. After this long, it is
/// better to ask for it again.
const FRESH: Duration = Duration::from_secs(20);
/// How many bytes a name can have. Most systems allow 255, and some more may be added to it.
const LONGEST_NAME: usize = 200;

/// A file that the user can save.
pub struct Offer {
    pub name: String,
    about: About,
    body: Body,
    since: Instant,
    /// Nothing if it is the answer to a form, which must not be sent again.
    origin: Option<Origin>,
    /// The start of it, if that is here from an earlier time.
    pub start: Option<Unfinished>,
    /// Why Ocelot cannot show it, if it is a kind of file that it knows.
    pub note: String,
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
            about: About::of(&response),
            body: response.body,
            since: Instant::now(),
            origin,
            start: None,
            note: String::new(),
        }
    }

    /// A file that is here already, from the page at an address.
    pub fn of(url: Url, name: String, bytes: Vec<u8>) -> Self {
        let body = Body::from(bytes);
        let about = About {
            url,
            edition: Edition::default(),
            size: body.size,
            kind: String::new(),
        };
        Self {
            name,
            about,
            body,
            since: Instant::now(),
            origin: None,
            start: None,
            note: String::new(),
        }
    }

    /// How many bytes it has, if the server says so.
    pub fn size(&self) -> Option<u64> {
        self.about.size
    }

    /// The request that it is the answer to, if that can be sent again.
    pub fn request(&self) -> Option<&Request> {
        Some(&self.origin.as_ref()?.request)
    }

    /// How to ask for it if it is a PDF that Ocelot may be able to show.
    pub fn paper(&self) -> Option<&Request> {
        let is_paper = self.about.kind == "application/pdf"
            || self.name.to_ascii_lowercase().ends_with(".pdf");
        let has_room = self.size().is_none_or(|size| size <= MAX_BODY as u64);
        let can_show = is_paper && has_room && self.note.is_empty();
        self.request().filter(|_| can_show)
    }

    /// Looks for the start of this file among those that are not complete.
    pub fn look_for_start(&mut self, shelf: &Shelf) {
        let origin = self.origin.as_ref();
        self.start = origin.and_then(|it| shelf.find(&it.request.url, it.packed, &self.about));
    }
}

async fn in_time<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let result = timeout(PATIENCE, work).await;
    result.unwrap_or_else(|_| Err("the server has stopped sending".into()))
}

/// A file that is being saved. If this is dropped before the end, nothing remains of the file, unless the rest
/// can be added later.
pub struct Download {
    pub name: String,
    /// Where it comes from.
    pub address: Url,
    progress: Arc<Mutex<Progress>>,
    place: Arc<Place>,
    shelf: Arc<Shelf>,
    task: JoinHandle<Result<PathBuf, String>>,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.task.abort();
        if self.progress().kept.is_none() {
            self.place.give_up();
        }
    }
}

/// A file that could not be saved.
#[derive(Debug)]
pub struct Failure {
    pub message: String,
    /// What is here of it, if the rest can be added later.
    pub start: Option<Box<Unfinished>>,
}

impl Download {
    /// Starts to save a file in a folder, beside the ones that are there already. Goes on with it if the start
    /// is here.
    pub fn start(mut offer: Offer, dir: &Path, shelf: &Arc<Shelf>) -> Result<Self, String> {
        if let Some(start) = &offer.start
            && let Some(origin) = offer.origin.take()
        {
            return Self::go_on(start, origin, shelf);
        }
        let explain = |error| could_not_save(&offer.name, error);
        fs::create_dir_all(dir).map_err(explain)?;
        let (place, file) = Place::find(dir, &offer.name).map_err(explain)?;
        let name = numbered(&offer.name, place.number);
        // Servers do not wait forever.
        let is_old = offer.origin.is_some() && offer.since.elapsed() > FRESH;
        let body = (!is_old).then_some(offer.body);
        let new = New {
            name,
            about: offer.about,
            origin: offer.origin,
            place,
            file,
        };
        Ok(new.run(Progress::default(), body, shelf))
    }

    /// Adds the rest to a file.
    pub fn go_on(start: &Unfinished, origin: Origin, shelf: &Arc<Shelf>) -> Result<Self, String> {
        let name = start.name();
        let (place, file) = shelf
            .take(start)
            .map_err(|error| could_not_save(&name, error))?;
        let progress = Progress {
            saved: start.saved(),
            kept: Some(start.clone()),
            ..Progress::default()
        };
        let new = New {
            name,
            about: start.about.clone(),
            origin: Some(origin),
            place,
            file,
        };
        Ok(new.run(progress, None, shelf))
    }

    /// Stops to save the file, and throws away what is here.
    pub fn stop(self) {
        self.task.abort();
        self.place.give_up();
        let kept = self.progress().kept.take();
        if let Some(kept) = kept {
            self.shelf.forget(&kept);
        }
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        lock(&self.progress)
    }

    /// How many bytes have been saved so far.
    pub fn saved(&self) -> u64 {
        self.progress().saved
    }

    pub fn size(&self) -> Option<u64> {
        self.progress().size
    }

    /// Where the file will be, unless something else is there by then.
    pub fn path(&self) -> PathBuf {
        self.folder().join(&self.name)
    }

    /// The folder of the file.
    pub fn folder(&self) -> &Path {
        &self.place.dir
    }

    /// Whether the connection is broken, so that the rest has to wait.
    pub fn is_waiting(&self) -> bool {
        self.progress().is_waiting
    }

    /// Whether the rest can still be added after Ocelot has ended.
    pub fn is_kept(&self) -> bool {
        self.progress().kept.is_some()
    }
}

/// A download that has not started yet.
struct New {
    name: String,
    about: About,
    origin: Option<Origin>,
    place: Place,
    file: File,
}

impl New {
    fn run(self, mut progress: Progress, body: Option<Body>, shelf: &Arc<Shelf>) -> Download {
        progress.size = self.about.size;
        // What the user has opened is what they know, and not where that leads to.
        let origin = self.origin.as_ref();
        let address = origin.map_or(&self.about.url, |origin| &origin.request.url);
        let address = address.clone();
        let (place, progress) = (Arc::new(self.place), Arc::new(Mutex::new(progress)));
        let job = Job {
            origin: self.origin,
            about: self.about,
            file: self.file,
            place: place.clone(),
            progress: progress.clone(),
            shelf: shelf.clone(),
        };
        Download {
            name: self.name,
            address,
            progress,
            place,
            shelf: shelf.clone(),
            task: tokio::spawn(job.run(body)),
        }
    }
}

fn could_not_save(name: &str, error: impl Display) -> String {
    format!("Could not save {name}: {error}")
}

/// Waits for the end of any download and takes it out of the list. Tells where the new file is.
pub async fn finished(all: &mut Vec<Download>) -> Result<SavedFile, Failure> {
    std::future::poll_fn(|cx| {
        for index in 0..all.len() {
            if let Poll::Ready(result) = Pin::new(&mut all[index].task).poll(cx) {
                let download = all.remove(index);
                let result = result.unwrap_or_else(|crash| Err(crash.to_string()));
                return Poll::Ready(match result {
                    Ok(path) => {
                        let size = download.saved();
                        Ok(SavedFile::new(path, &download.address, size, now()))
                    }
                    Err(error) => Err(Failure {
                        message: could_not_save(&download.name, error),
                        start: download.progress().kept.clone().map(Box::new),
                    }),
                });
            }
        }
        Poll::Pending
    })
    .await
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
    let name = name_in(&response.url);
    let name = name.as_deref().unwrap_or("download");
    with_ending(name, &response.kind, true)
}

/// The name of the file at an address.
pub fn name_in(url: &Url) -> Option<String> {
    let last = url.path_segments()?.next_back()?;
    let name = String::from_utf8(percent_decode(last)).unwrap_or_else(|_| last.to_owned());
    let name = clean_name(&name);
    (!name.is_empty()).then_some(name)
}

/// Adds the usual ending for a type of file if there is none, or if it is the one of a program
/// that has made the file.
fn with_ending(name: &str, kind: &str, may_be_program: bool) -> String {
    const PROGRAMS: [&str; 9] = [
        "asp", "aspx", "cgi", "do", "htm", "html", "jsp", "php", "pl",
    ];
    let Some((_, usual)) = KINDS.iter().find(|(other, _)| *other == kind) else {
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
