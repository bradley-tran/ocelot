//! Lets the user find files of their own that they want to give to a page.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use url::Url;

use crate::downloads::size_text;
use crate::files::{home, kind_of};
use crate::find::{place_in, simplify};
use crate::prompt::Prompt;
use crate::screen::{fit, shorten_middle, width};
use crate::wire::{FileWish, Upload};

/// How large all files together can be that the user chooses at once. Pages with scripts get them
/// as one message.
const MOST_BYTES: usize = 50_000_000;

pub struct Picker {
    pub wish: FileWish,
    /// The path that the user is typing.
    pub prompt: Prompt,
    /// Position in what [`Picker::shown`] gives.
    pub picked: usize,
    /// The files that the user has decided on so far, if the page takes several.
    pub chosen: Vec<(PathBuf, Upload)>,
    folder: Folder,
}

/// What is in a folder.
#[derive(Default)]
struct Folder {
    /// The part of the typed path that names the folder.
    typed: String,
    entries: Vec<Entry>,
    problem: Option<String>,
}

pub struct Entry {
    name: String,
    is_folder: bool,
    size: u64,
    /// Whether it is a kind of file that the page has asked for.
    is_wanted: bool,
}

/// What comes of pressing Enter.
#[derive(PartialEq, Debug)]
pub enum Step {
    /// The user goes on looking.
    Stay,
    /// These are the files. There can be none.
    Done(Vec<Upload>),
}

impl Picker {
    /// Starts in a folder, which is written as the user would type it.
    pub fn new(wish: FileWish, folder: &str) -> Self {
        let mut picker = Self {
            wish,
            prompt: Prompt::new(folder.to_owned()),
            picked: 0,
            chosen: Vec::new(),
            folder: Folder::default(),
        };
        picker.folder = Folder::read(folder, &picker.wish.accept);
        picker
    }

    /// The part of the typed path that names a folder, and the rest.
    fn parts(&self) -> (&str, &str) {
        let text = self.prompt.text();
        text.split_at(text.rfind('/').map_or(0, |slash| slash + 1))
    }

    pub fn folder(&self) -> &str {
        self.parts().0
    }

    /// Looks at the folder that the user has got to by typing.
    pub fn refresh(&mut self) {
        if self.folder.typed != self.folder() {
            self.folder = Folder::read(self.folder(), &self.wish.accept);
            self.picked = 0;
        }
    }

    fn go_to(&mut self, path: String) {
        self.prompt = Prompt::new(path);
        self.picked = 0;
        self.refresh();
    }

    /// Takes text from outside. Terminals insert the path of a file that is dropped on them, some
    /// of them in quotes or with a space at the end.
    pub fn paste(&mut self, text: &str) {
        let path = text.trim();
        let unquoted = path.strip_prefix('\'').and_then(|p| p.strip_suffix('\''));
        let path = unquoted.unwrap_or(path);
        let url = Url::parse(path).ok().filter(|url| url.scheme() == "file");
        let local = url.and_then(|url| url.to_file_path().ok());
        let local = local.and_then(|path| path.into_os_string().into_string().ok());
        match local {
            Some(path) => self.go_to(path),
            None if path.starts_with(['/', '~']) => self.go_to(path.to_owned()),
            None => {
                self.prompt.insert(text);
                self.picked = 0;
                self.refresh();
            }
        }
    }

    /// What is in the folder and has a name like the one that the user is typing. The closest ones
    /// come first.
    pub fn shown(&self) -> Vec<&Entry> {
        let typed = self.parts().1;
        let distance = |entry: &Entry| {
            // Names with a dot at the start belong to files that people do not want to see.
            if entry.name.starts_with('.') && !typed.starts_with('.') {
                return None;
            }
            let (start, rest) = place_in(&entry.name, typed)?;
            let is_part = rest > 0 && !typed.is_empty();
            // Names can differ in nothing but large and small letters.
            Some((start > 0, is_part, !entry.name.starts_with(typed)))
        };
        let entries = self.folder.entries.iter();
        let mut shown: Vec<_> = entries
            .filter_map(|entry| Some((distance(entry)?, entry)))
            .collect();
        shown.sort_by_key(|(distance, _)| *distance);
        shown.into_iter().map(|(_, entry)| entry).collect()
    }

    /// The path of the entry that the user has moved to, as they would type it.
    fn picked_path(&self) -> Option<(String, bool)> {
        let shown = self.shown();
        let entry = shown.get(self.picked)?;
        let end = if entry.is_folder { "/" } else { "" };
        let path = format!("{}{}{end}", self.folder(), entry.name);
        Some((path, entry.is_folder))
    }

    /// Finishes the name that the user is typing.
    pub fn complete(&mut self) {
        if let Some((path, _)) = self.picked_path() {
            self.go_to(path);
        }
    }

    /// Gives the files that the user has decided on.
    pub fn finish(&mut self) -> Step {
        let files = std::mem::take(&mut self.chosen);
        Step::Done(files.into_iter().map(|(_, file)| file).collect())
    }

    /// Opens the folder or takes the file that the user has got to.
    pub fn enter(&mut self) -> Result<Step, String> {
        let typed = self.prompt.text().trim();
        if typed.is_empty() {
            return Ok(self.finish());
        }
        let (path, is_folder) = match self.picked_path() {
            Some(picked) => picked,
            // This has no entry if its name starts with a dot or if the folder is a secret.
            None if full_path(typed).is_file() => (typed.to_owned(), false),
            None if full_path(typed).is_dir() => {
                (format!("{}/", typed.trim_end_matches('/')), true)
            }
            None => return Err(format!("There is no file named {typed}")),
        };
        if is_folder {
            self.go_to(path);
            return Ok(Step::Stay);
        }
        let file = full_path(&path);
        // Like in a menu, this takes back what is chosen already.
        if let Some(index) = self.chosen.iter().position(|(other, _)| *other == file) {
            self.chosen.remove(index);
            return Ok(Step::Stay);
        }
        let sizes = self.chosen.iter().map(|(_, other)| other.content.len());
        let upload = read(&file, MOST_BYTES.saturating_sub(sizes.sum()))?;
        self.chosen.push((file, upload));
        if !self.wish.several {
            return Ok(self.finish());
        }
        // The user can look for the next one now.
        self.go_to(self.folder().to_owned());
        let added = path.strip_prefix(self.folder());
        let place = self.shown().iter().position(|e| Some(&*e.name) == added);
        self.picked = place.unwrap_or(0);
        Ok(Step::Stay)
    }

    /// The part of the list that is on screen, with a mark for whether the user has moved there.
    pub fn rows(&self, cols: usize, rows: usize) -> Vec<Row> {
        const SIZE: usize = 11;
        let shown = self.shown();
        if shown.is_empty() {
            let problem = self.folder.problem.as_deref();
            let text = problem.unwrap_or("There is nothing here with such a name");
            return vec![Row {
                text: fit(&format!("   {text}"), cols),
                is_picked: false,
                is_faint: true,
            }];
        }
        let widest = shown
            .iter()
            .map(|entry| width(&entry.name) + usize::from(entry.is_folder))
            .max();
        let space = cols.saturating_sub(SIZE + 5);
        let names = widest.unwrap_or(0).min(space);
        let folder = full_path(self.folder());
        let first = (self.picked + 1).saturating_sub(rows);
        let visible = shown.iter().enumerate().skip(first).take(rows);
        let visible = visible.map(|(index, entry)| {
            let mut chosen = self.chosen.iter();
            let is_chosen = chosen.any(|(file, _)| *file == folder.join(&entry.name));
            let mark = if is_chosen { '•' } else { ' ' };
            let (end, size) = if entry.is_folder {
                ("/", String::new())
            } else {
                ("", size_text(entry.size))
            };
            let name = shorten_middle(&format!("{}{end}", entry.name), names);
            Row {
                text: fit(
                    &format!(" {mark} {}  {size:>SIZE$}", fit(&name, names)),
                    cols,
                ),
                is_picked: index == self.picked,
                is_faint: !entry.is_wanted,
            }
        });
        visible.collect()
    }
}

/// A line of the list.
pub struct Row {
    pub text: String,
    pub is_picked: bool,
    pub is_faint: bool,
}

impl Folder {
    fn read(typed: &str, accept: &str) -> Self {
        let mut folder = Self {
            typed: typed.to_owned(),
            ..Self::default()
        };
        let path = full_path(if typed.is_empty() { "./" } else { typed });
        let entries = match fs::read_dir(path) {
            Ok(entries) => entries,
            Err(error) => {
                folder.problem = Some(format!("This folder cannot be read: {error}"));
                return folder;
            }
        };
        let entries = entries.flatten().filter_map(|entry| {
            // The user could not type any other name.
            let name = entry.file_name().into_string().ok()?;
            if name.contains(char::is_control) {
                return None;
            }
            // This looks at what a link leads to.
            let about = fs::metadata(entry.path()).ok()?;
            (about.is_dir() || about.is_file()).then(|| Entry {
                is_folder: about.is_dir(),
                size: about.len(),
                is_wanted: about.is_dir() || is_accepted(accept, &name),
                name,
            })
        });
        folder.entries = entries.collect();
        folder.entries.sort_by_cached_key(|entry| {
            (!entry.is_folder, simplify(&entry.name).collect::<String>())
        });
        folder
    }
}

/// Where a path leads that the user has typed.
fn full_path(typed: &str) -> PathBuf {
    let rest = typed.strip_prefix('~');
    let rest = rest.filter(|rest| rest.is_empty() || rest.starts_with('/'));
    match (rest, home()) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
        _ => typed.into(),
    }
}

/// Whether a file is what a page asks for, with a list like `.pdf, image/*`.
fn is_accepted(accept: &str, name: &str) -> bool {
    let (accept, name) = (accept.to_lowercase(), name.to_lowercase());
    let mut wanted = accept.split(',').map(str::trim);
    let kind = kind_of(&name);
    accept.trim().is_empty()
        || wanted.any(|wanted| match wanted.strip_suffix('*') {
            _ if wanted.is_empty() => false,
            Some(family) => kind.starts_with(family) || wanted == "*/*",
            None if wanted.starts_with('.') => name.ends_with(wanted),
            None => kind == wanted,
        })
}

/// Reads a file that the user has chosen.
fn read(path: &Path, limit: usize) -> Result<Upload, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let explain = |error| format!("Could not read {name}: {error}");
    // Reading anything else could take forever.
    if !fs::metadata(path).map_err(explain)?.is_file() {
        return Err(format!("{name} is not a file"));
    }
    let file = File::open(path).map_err(explain)?;
    let about = file.metadata().map_err(explain)?;
    let time = about.modified().ok();
    let time = time.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let mut content = Vec::new();
    let mut file = file.take(limit as u64 + 1);
    file.read_to_end(&mut content).map_err(explain)?;
    if content.len() > limit {
        let most = size_text(MOST_BYTES as u64);
        return Err(format!(
            "{name} is too large. Pages can get up to {most} at once"
        ));
    }
    Ok(Upload {
        kind: kind_of(&name).into(),
        name: name.into_owned(),
        modified: time.map_or(0, |time| time.as_millis() as u64),
        content,
    })
}

#[cfg(test)]
mod tests;
