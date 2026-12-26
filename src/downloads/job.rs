//! Receives a file. When the connection breaks, it asks for the rest.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use blitz_traits::net::Request;
use reqwest::StatusCode;
use reqwest::header::{HeaderValue, IF_RANGE, RANGE, REFERER};
use tokio::time::sleep;
use url::Url;

use super::parts::{About, Place, Shelf, Unfinished};
use super::{Origin, in_time};
use crate::net::{Body, Response, lock};

/// How often to ask for the rest while nothing arrives. Together with the waiting in between, this takes about
/// seven minutes.
pub const TRIES: u32 = 12;
/// How long to wait before the first try. Each time it is twice as long, up to a minute.
const FIRST_WAIT: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });
/// With less than this, it is easier to start again the next time.
pub const WORTH_KEEPING: u64 = if cfg!(test) { 4 } else { 1_000_000 };

/// How far a file is.
#[derive(Default)]
pub struct Progress {
    pub saved: u64,
    /// How many bytes the file has, if the server says so.
    pub size: Option<u64>,
    /// Whether the connection is broken.
    pub is_waiting: bool,
    /// What is on the list of incomplete files. Without it, the start of this one is worth nothing.
    pub kept: Option<Unfinished>,
}

/// Why no more of a file arrives.
enum Trouble {
    /// This can be over in a moment.
    Passing(String),
    Lasting(String),
}

use Trouble::{Lasting, Passing};

pub struct Job {
    /// Nothing if the file must not be asked for again.
    pub origin: Option<Origin>,
    pub about: About,
    pub file: File,
    pub place: Arc<Place>,
    pub progress: Arc<Mutex<Progress>>,
    pub shelf: Arc<Shelf>,
}

impl Job {
    /// Saves the whole file, and tells where it is. Asks for whatever is not in the `body`.
    pub async fn run(mut self, mut body: Option<Body>) -> Result<PathBuf, String> {
        let mut tries = 0;
        let mut most = self.saved();
        loop {
            let result = match body.take() {
                Some(body) => Ok(body),
                None => self.ask().await,
            };
            let result = match result {
                Ok(body) => self.write(body).await,
                Err(trouble) => Err(trouble),
            };
            let problem = match result {
                Ok(()) => break,
                Err(Lasting(problem)) => return Err(problem),
                Err(Passing(problem)) => problem,
            };
            // Some servers always stop at the same place.
            if self.saved() > most {
                (most, tries) = (self.saved(), 0);
            }
            if self.origin.is_none() || tries == TRIES {
                return Err(problem);
            }
            lock(&self.progress).is_waiting = true;
            sleep(FIRST_WAIT * 2_u32.pow(tries).min(60)).await;
            tries += 1;
        }
        self.finish().await.map_err(|error| error.to_string())
    }

    fn saved(&self) -> u64 {
        lock(&self.progress).saved
    }

    async fn write(&mut self, mut body: Body) -> Result<(), Trouble> {
        while let Some(part) = in_time(body.next()).await.map_err(Passing)? {
            let write = self.file.write_all(&part);
            write.map_err(|error| Lasting(error.to_string()))?;
            let mut progress = lock(&self.progress);
            progress.is_waiting = false;
            let before = progress.saved;
            progress.saved += part.len() as u64;
            let is_worth = before < WORTH_KEEPING && progress.saved >= WORTH_KEEPING;
            drop(progress);
            if is_worth {
                self.keep();
            }
        }
        match self.about.size {
            Some(size) if self.saved() < size => {
                Err(Passing("the server has stopped too early".into()))
            }
            _ => Ok(()),
        }
    }

    /// Makes sure that somebody can get the rest later, whatever happens to this window.
    fn keep(&self) {
        let one = self.origin.as_ref().and_then(|origin| {
            Unfinished::new(&self.place, &origin.request, origin.packed, &self.about)
        });
        let kept = one.filter(|one| self.shelf.keep(one));
        lock(&self.progress).kept = kept;
    }

    /// Asks for what is missing. That is the whole file if the server has another version of it now, or if it
    /// can only send all of it.
    async fn ask(&mut self) -> Result<Body, Trouble> {
        let Some(origin) = &self.origin else {
            return Err(Lasting("it cannot be asked for again".into()));
        };
        let saved = self.saved();
        if saved > 0 && self.about.size == Some(saved) {
            return Ok(Body::default());
        }
        let address = &origin.request.url;
        // The server that had the first part may know the file under a mark that others do not know. But its
        // address can be one that only works for a while.
        let other = (self.about.url != *address).then_some(address);
        for url in [&self.about.url].into_iter().chain(other) {
            let Some(request) = self.request_for_rest(&origin.request, url, saved) else {
                break;
            };
            let response = in_time(origin.gate.client.open(request, true)).await;
            let response = response.map_err(Passing)?;
            if let Some(status) = response.problem.filter(may_pass) {
                return Err(Passing(answered(status)));
            }
            if self.is_rest(&response, saved) {
                let (_, size) = response.part.unwrap_or_default();
                self.about.size = self.about.size.or(size);
                lock(&self.progress).size = self.about.size;
                return Ok(response.body);
            }
        }
        let request = origin.request.clone();
        let response = in_time(origin.gate.client.open(request, origin.packed)).await;
        let response = response.map_err(Passing)?;
        match response.problem {
            Some(status) if may_pass(&status) => return Err(Passing(answered(status))),
            Some(status) => return Err(Lasting(answered(status))),
            None => {}
        }
        // Networks in hotels do that too, and sites where the user is no longer logged in.
        if response.kind == "text/html" && self.about.kind != response.kind {
            return Err(Lasting("the server now sends a page instead".into()));
        }
        self.start_over(&response)
            .map_err(|error| Lasting(error.to_string()))?;
        Ok(response.body)
    }

    /// Gives nothing if there is no way to be sure that the rest fits to what is here.
    fn request_for_rest(&self, first: &Request, url: &Url, saved: u64) -> Option<Request> {
        let mark = self.about.edition.mark().filter(|_| saved > 0)?;
        let mut request = first.clone();
        let headers = &mut request.headers;
        headers.insert(
            RANGE,
            HeaderValue::from_str(&format!("bytes={saved}-")).ok()?,
        );
        headers.insert(IF_RANGE, HeaderValue::from_str(mark).ok()?);
        if *url != first.url {
            // Other sites have not learned it the first time either.
            let page = headers.get(REFERER).and_then(|page| page.to_str().ok());
            let page = page.and_then(|page| Url::parse(page).ok());
            if page.is_none_or(|page| page.origin() != url.origin()) {
                headers.remove(REFERER);
            }
            request.url = url.clone();
        }
        Some(request)
    }

    fn is_rest(&self, response: &Response, saved: u64) -> bool {
        let Some((start, size)) = response.part else {
            return false;
        };
        let is_same_size = size.is_none() || self.about.size.is_none() || size == self.about.size;
        start == saved && is_same_size && self.about.edition.fits(&response.edition)
    }

    fn start_over(&mut self, response: &Response) -> std::io::Result<()> {
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.about = About::of(response);
        let mut progress = lock(&self.progress);
        (progress.saved, progress.size) = (0, self.about.size);
        // What the list says about it is no longer true.
        if let Some(kept) = progress.kept.take() {
            self.shelf.forget(&kept);
        }
        Ok(())
    }

    async fn finish(self) -> std::io::Result<PathBuf> {
        // Some disks only say now that they are full, and slow ones need a while for it.
        let file = self.file.try_clone()?;
        let sync = tokio::task::spawn_blocking(move || file.sync_all()).await;
        sync.unwrap_or_else(|error| Err(error.into()))?;
        let path = self.place.finish()?;
        // The file stays locked until this is done, so that no other window adds anything to it.
        if let Some(kept) = lock(&self.progress).kept.take() {
            self.shelf.forget(&kept);
        }
        Ok(path)
    }
}

/// Whether a server may give another answer in a moment.
fn may_pass(status: &StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 425 | 429 | 500 | 502..=504)
}

fn answered(status: StatusCode) -> String {
    format!("the server answered {status}")
}

#[cfg(test)]
mod tests;
