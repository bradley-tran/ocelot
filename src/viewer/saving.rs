//! Saves files for the user, and tells them how far that is.

use super::*;
use crate::saved::{SavedFile, name_of};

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
                let folder = in_folder(download.folder());
                self.message = Some(format!("Saving {} {folder}", download.name));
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
    pub(super) fn saved(&mut self, result: Result<SavedFile, Failure>) {
        let (sees_files, is_saved) = (self.sees_files(), result.is_ok());
        self.message = Some(match result {
            Ok(file) => {
                let text = self.saved_text(&file.path);
                self.note_filled(&name_of(&file.path));
                self.saved_file = Some(file.path.clone());
                if let Err(problem) = self.saved_files.add(file) {
                    self.unread.get_or_insert(problem);
                }
                text
            }
            Err(failure) => {
                self.unfinished.extend(failure.start.map(|start| *start));
                failure.message
            }
        });
        self.follow_picked_file();
        if sees_files && is_saved {
            // The user sees it there.
            self.message = None;
        }
    }

    /// Notes that a PDF is saved with what the user has filled in.
    fn note_filled(&mut self, name: &str) {
        let is_it = |file: &mut (String, _, _)| file.0 == name;
        for (_, page, edition) in self.filled_files.extract_if(.., is_it) {
            if let Some(page) = page.upgrade()
                && let Some(paper) = &mut page.borrow_mut().paper
            {
                paper.note_saved(edition);
            }
        }
    }

    fn saved_text(&self, file: &Path) -> String {
        // In a text field, the key would be a part of the text.
        let can_open = matches!(self.mode, Mode::Normal)
            && self.programs.opener().is_ok()
            && external::is_program(file).is_ok_and(|is_program| !is_program);
        let key = self.keys.hint(Command::OpenFile).filter(|_| can_open);
        let key = key.map_or(String::new(), |key| format!("  ({key}: open it)"));
        /// The position on the page is beside it, and how far other files are.
        const POSITION: usize = 7;
        let beside = POSITION + width(&self.saved_part());
        let space = self
            .cols
            .saturating_sub(width(" Saved ") + width(&key) + beside);
        let mut folder = format!(" {}", in_folder(file.parent().unwrap_or(file)));
        if space < SHORTEST_NAME + width(&folder) {
            folder.clear();
        }
        let space = space.saturating_sub(width(&folder)).max(SHORTEST_NAME);
        let name = shorten_middle(&name_of(file), space);
        format!("Saved {name}{folder}{key}")
    }

    /// Opens the file that was saved last in another program.
    pub(super) fn open_saved_file(&mut self) {
        let Some(file) = self.saved_file.clone() else {
            self.message = Some(match self.downloads.is_empty() {
                true => "No file has been saved yet".into(),
                false => format!(
                    "{} {} not saved yet",
                    self.unsaved(LONGEST_NAME),
                    self.are()
                ),
            });
            return;
        };
        self.show_file(file);
    }

    /// Opens a file in another program, unless that could run it.
    pub(super) fn show_file(&mut self, file: PathBuf) {
        let name = shorten_middle(&name_of(&file), LONGEST_NAME);
        match external::is_program(&file) {
            Ok(false) => self.export = Some(Box::pin(self.programs.clone().show(file))),
            Ok(true) => {
                self.message = Some(format!(
                    "{name} can run commands, so Ocelot does not open it"
                ));
            }
            Err(error) => self.message = Some(format!("Could not open {name}: {error}")),
        }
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

    fn are(&self) -> &'static str {
        match self.downloads.len() {
            1 => "is",
            _ => "are",
        }
    }

    pub(super) fn stop_text(&self, cols: usize) -> String {
        let rest = format!("?{YES_OR_NO}");
        let space = cols.saturating_sub(width("Stop saving ") + width(&rest));
        format!("Stop saving {}{rest}", self.unsaved(space))
    }

    /// Asks whether to quit, and says what would not be done then.
    pub(super) fn quit_text(&self, forgets: bool, cols: usize) -> String {
        let (count, are) = (self.downloads.len(), self.are());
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
            None if let Some(name) = self.unsaved_paper() => {
                let rest = " is filled in but not saved. Quit?";
                let space = cols.saturating_sub(width(rest) + width(YES_OR_NO));
                shorten_middle(&name, space.max(SHORTEST_NAME)) + rest
            }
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

/// Says where files go, such as `in ~/Downloads`.
pub fn in_folder(folder: &Path) -> String {
    format!("in {}", shorten_middle(&files::readable(folder), 24))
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
