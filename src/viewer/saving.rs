//! Saves files for the user, and tells them how far that is.

use super::*;

/// Names of files stay recognizable with this many cells.
pub const SHORTEST_NAME: usize = 12;
/// More than this is not needed to know what is meant.
pub const LONGEST_NAME: usize = 30;
pub const YES_OR_NO: &str = "  (y: yes, n: no)";

impl Viewer {
    pub(super) fn save(&mut self, offer: Offer) {
        let Some(folder) = &self.folder else { return };
        self.watch_download(Download::start(offer, folder, &self.shelf));
    }

    fn watch_download(&mut self, started: Result<Download, String>) {
        match started {
            Ok(download) => {
                self.message = Some(format!("Saving {} {}", download.name, self.in_folder()));
                self.downloads.push(download);
            }
            Err(message) => self.message = Some(message),
        }
    }

    /// Adds the rest to a file.
    pub(super) fn go_on_saving(&mut self, start: &Unfinished) {
        let origin = self.loader.origin(start.request(), start.packed);
        self.watch_download(Download::go_on(start, origin, &self.shelf));
    }

    /// Throws away the start of a file, because the user does not want the rest.
    pub(super) fn delete_start(&mut self, start: &Unfinished) {
        self.shelf.delete(start);
        self.message = Some(format!("Deleted the start of {}", start.name()));
    }

    /// Tells the user about the end of a download.
    pub(super) fn saved(&mut self, result: Result<String, Failure>) {
        self.message = Some(match result {
            Ok(name) => format!("Saved {name} {}", self.in_folder()),
            Err(failure) => {
                self.unfinished.extend(failure.start.map(|start| *start));
                failure.message
            }
        });
    }

    /// Says where files go, such as `in ~/Downloads`.
    pub(super) fn in_folder(&self) -> String {
        let folder = self.folder.as_deref().map(files::readable);
        format!("in {}", shorten_middle(&folder.unwrap_or_default(), 24))
    }

    /// Whether files are on their way that would not arrive if the user quits now.
    pub(super) fn is_busy(&self) -> bool {
        !self.downloads.is_empty() || self.loader.uploads().progress().is_some()
    }

    /// What is being saved, in so many cells if that is enough to recognize it.
    pub(super) fn unsaved(&self, cols: usize) -> String {
        let cols = cols.clamp(SHORTEST_NAME, LONGEST_NAME);
        match &self.downloads[..] {
            [download] => shorten_middle(&download.name, cols),
            several => format!("{} files", several.len()),
        }
    }

    pub(super) fn stop_text(&self, cols: usize) -> String {
        let rest = format!("?{YES_OR_NO}");
        let space = cols.saturating_sub(width("Stop saving ") + width(&rest));
        format!("Stop saving {}{rest}", self.unsaved(space))
    }

    /// Asks whether to quit, and says what would not be done then.
    pub(super) fn quit_text(&self, forgets: bool, cols: usize) -> String {
        let count = self.downloads.len();
        let are = if count == 1 { "is" } else { "are" };
        // Everything can come to its end while the user thinks about it.
        let rest = match self.sent() {
            Some(percent) if count == 0 => format!("The upload is at {percent}%. Quit anyway?"),
            Some(percent) => {
                format!(" {are} not saved yet, and the upload is at {percent}%. Quit anyway?")
            }
            None if count > 0 && self.downloads.iter().all(Download::is_kept) => {
                " can go on the next time. Quit?".into()
            }
            None if count > 0 => format!(" {are} not saved yet. Quit anyway?"),
            None if forgets && !self.others.is_empty() => {
                format!("Quit and forget {} tabs?", self.others.len() + 1)
            }
            None => {
                let lost = self.lost_with_tabs();
                let lost = lost.unwrap_or_else(|| "Everything is done now".into());
                format!("{lost}. Quit?")
            }
        };
        let rest = rest + YES_OR_NO;
        match count {
            0 => rest,
            _ => self.unsaved(cols.saturating_sub(width(&rest))) + &rest,
        }
    }

    /// How far the downloads are, such as `↓ 45%`.
    pub(super) fn saved_part(&self) -> String {
        if self.downloads.is_empty() {
            return String::new();
        }
        let saved: u64 = self.downloads.iter().map(Download::saved).sum();
        let amount = share_text(saved, self.downloads.iter().map(Download::size).sum());
        let waits = match self.downloads.iter().any(Download::is_waiting) {
            true => " (waiting)",
            false => "",
        };
        match self.downloads.len() {
            1 => format!(" ↓ {amount}{waits}"),
            count => format!(" ↓ {amount} of {count} files{waits}"),
        }
    }
}

/// Asks whether to add the rest to a file.
pub fn go_on_text(start: &Unfinished, cols: usize) -> String {
    let size = start.about.size;
    let mut here = share_text(start.saved(), size);
    if let Some(size) = size {
        here += &format!(" of {}", size_text(size));
    }
    let rest = format!(" ({here})?  (y: yes, n: later, D: delete it)");
    let space = cols.saturating_sub(width("Go on saving ") + width(&rest));
    let name = shorten_middle(&start.name(), space.max(SHORTEST_NAME));
    format!("Go on saving {name}{rest}")
}

/// How much of a file is here, in percent if its size is known.
pub fn share_text(saved: u64, size: Option<u64>) -> String {
    match size {
        Some(size) if size > 0 => format!("{}%", (saved * 100 / size).min(100)),
        _ => size_text(saved),
    }
}

#[cfg(test)]
mod tests;
