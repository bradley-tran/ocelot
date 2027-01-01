//! Remembers the tabs of windows, so that the user finds them again when they start Ocelot the next time.
//!
//! Each window has a file of its own, and another one that it keeps locked. That lock ends with the window,
//! whatever happens to it. Only then can another window take over the tabs.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

use url::Url;

use crate::bookmarks::one_line;
use crate::files;

/// The tabs of a window.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Saved {
    /// Position of the tab that the user was looking at.
    pub front: usize,
    pub tabs: Vec<SavedTab>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct SavedTab {
    pub title: String,
    /// Where the user has been there.
    pub places: Vec<SavedPlace>,
    /// Position of the one that the user was at.
    pub current: usize,
}

#[derive(Clone, PartialEq, Debug)]
pub struct SavedPlace {
    pub url: Url,
    /// The one that was at the top.
    pub row: usize,
    /// How far the area had scrolled that the page is about.
    pub main: usize,
    /// Whether the user saw only the article of the page, which has other rows.
    pub is_article: bool,
}

impl SavedPlace {
    fn to_text(&self) -> String {
        let article = if self.is_article { "article " } else { "" };
        let main = match self.main {
            0 => String::new(),
            main => format!("+{main}"),
        };
        format!("{article}{}{main} {}", self.row, self.url)
    }

    fn parse(text: &str) -> Option<Self> {
        let article = text.strip_prefix("article ");
        let (rows, url) = article.unwrap_or(text).split_once(' ')?;
        let (row, main) = rows.split_once('+').unwrap_or((rows, "0"));
        Some(Self {
            url: Url::parse(url).ok()?,
            row: row.parse::<u32>().ok()? as usize,
            main: main.parse::<u32>().ok()? as usize,
            is_article: article.is_some(),
        })
    }
}

impl Saved {
    /// Starts each tab with a line that has its title, and one for each address follows.
    fn to_text(&self) -> String {
        let mut out = String::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            let kind = if index == self.front { "front" } else { "tab" };
            out.push_str(format!("{kind} {}", one_line(&tab.title)).trim_end());
            out.push('\n');
            for (index, place) in tab.places.iter().enumerate() {
                let kind = if index == tab.current { "here" } else { "page" };
                out.push_str(&format!("{kind} {}\n", place.to_text()));
            }
        }
        out
    }

    /// Leaves out whatever makes no sense.
    fn parse(text: &str) -> Self {
        let mut saved = Self::default();
        for line in text.lines() {
            let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
            match kind {
                "tab" | "front" => {
                    if kind == "front" {
                        saved.front = saved.tabs.len();
                    }
                    saved.tabs.push(SavedTab {
                        title: rest.to_owned(),
                        places: Vec::new(),
                        current: 0,
                    });
                }
                "page" | "here" => {
                    let place = SavedPlace::parse(rest);
                    if let (Some(tab), Some(place)) = (saved.tabs.last_mut(), place) {
                        if kind == "here" {
                            tab.current = tab.places.len();
                        }
                        tab.places.push(place);
                    }
                }
                _ => {}
            }
        }
        let front = saved.tabs.iter().take(saved.front);
        saved.front = front.filter(|tab| !tab.places.is_empty()).count();
        saved.tabs.retain(|tab| !tab.places.is_empty());
        saved.front = saved.front.min(saved.tabs.len().saturating_sub(1));
        saved
    }
}

/// The files of a window.
struct Window {
    file: PathBuf,
    /// Locked for as long as this is open.
    _lock: File,
}

impl Window {
    /// Gives nothing if another window has them.
    fn lock(file: PathBuf) -> Result<Option<Self>, String> {
        let lock = files::create(&lock_file(&file)).map_err(|error| error.to_string())?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self { file, _lock: lock })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.to_string()),
        }
    }

    fn delete(self) {
        let _ = fs::remove_file(&self.file);
        let _ = fs::remove_file(lock_file(&self.file));
    }
}

fn lock_file(file: &Path) -> PathBuf {
    file.with_extension("open")
}

/// Keeps the tabs of this window in a file.
#[derive(Default)]
pub struct Session {
    /// Nothing if nothing should be remembered.
    dir: Option<PathBuf>,
    own: Option<Window>,
    /// Windows whose tabs are in this one now. Their files stay until its own file has them.
    before: Vec<Window>,
    /// What the file has.
    written: String,
    problem: Option<String>,
}

impl Session {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            ..Self::default()
        }
    }

    /// Takes over the tabs of all windows that are gone. The ones from the last window are at the end, and
    /// the user goes on where they were in that one.
    pub fn take(&mut self) -> Result<Saved, String> {
        let mut all = Saved::default();
        let Some(dir) = self.dir.as_ref().filter(|dir| dir.exists()) else {
            return Ok(all);
        };
        let explain = |error: String| format!("Could not read the tabs from last time: {error}");
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).map_err(|error| explain(error.to_string()))? {
            let Ok(entry) = entry else { continue };
            let file = entry.path();
            if file.extension().is_none_or(|end| end != "tabs") {
                continue;
            }
            let time = entry.metadata().and_then(|about| about.modified()).ok();
            found.push((time, file));
        }
        found.sort();
        for (_, file) in found {
            let Some(window) = Window::lock(file).map_err(explain)? else {
                continue;
            };
            // Another window can have taken it over a moment ago.
            let Some(content) = files::read(&window.file).map_err(explain)? else {
                continue;
            };
            let saved = Saved::parse(&String::from_utf8_lossy(&content));
            if !saved.tabs.is_empty() {
                all.front = all.tabs.len() + saved.front;
                all.tabs.extend(saved.tabs);
                self.before.push(window);
            }
        }
        Ok(all)
    }

    /// Writes down the tabs if something has changed. The same problem is only reported once.
    pub fn save(&mut self, saved: &Saved) -> Result<(), String> {
        let text = saved.to_text();
        if self.dir.is_none() || (self.written == text && self.problem.is_none()) {
            return Ok(());
        }
        let result = if text.is_empty() {
            self.own.take().into_iter().for_each(Window::delete);
            Ok(())
        } else {
            self.write(&text)
        };
        let before = std::mem::replace(&mut self.problem, result.err());
        match &self.problem {
            None => {
                self.before.drain(..).for_each(Window::delete);
                self.written = text;
                Ok(())
            }
            problem if *problem == before => Ok(()),
            Some(problem) => Err(format!("Could not remember your tabs: {problem}")),
        }
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let explain = |error: std::io::Error| error.to_string();
        files::make_dir(dir).map_err(explain)?;
        if self.own.is_none() {
            let time = SystemTime::now().duration_since(UNIX_EPOCH);
            let time = time.map_or(0, |time| time.as_millis());
            let name = format!("{time}-{}.tabs", process::id());
            self.own = Window::lock(dir.join(name))?;
        }
        let own = self
            .own
            .as_ref()
            .ok_or("another window has the same name")?;
        files::replace(&own.file, text.as_bytes()).map_err(explain)
    }

    /// Whether the tabs of this window will be there the next time.
    pub fn is_kept(&self) -> bool {
        self.own.is_some() && self.problem.is_none()
    }

    /// Forgets the tabs of this window for good.
    pub fn forget(&mut self) {
        let windows = self.own.take().into_iter().chain(self.before.drain(..));
        windows.for_each(Window::delete);
        self.dir = None;
    }
}

/// Waits until no window has these tabs anymore. Other tests start processes at the same time, and these
/// have a copy of every lock for a moment.
#[cfg(test)]
pub fn wait_for_locks(dir: &Path) {
    use std::os::unix::fs::MetadataExt;
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(about) = entry.metadata() else {
            continue;
        };
        // Taking the lock to find out would make another one that such a process can get a copy of. Lines are like
        // `1: FLOCK ADVISORY WRITE <process> <device>:<file> 0 EOF`.
        let (own, end) = (process::id().to_string(), format!(":{}", about.ino()));
        let is_locked = |line: &str| {
            let mut parts = line.split_whitespace().skip(4);
            parts.next() == Some(&own) && parts.next().is_some_and(|file| file.ends_with(&end))
        };
        while fs::read_to_string("/proc/locks").is_ok_and(|locks| locks.lines().any(is_locked)) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    fn tab(title: &str, places: &[&str], current: usize) -> SavedTab {
        let places = places.iter().enumerate();
        SavedTab {
            title: title.into(),
            places: places
                .map(|(index, url)| SavedPlace {
                    url: Url::parse(url).unwrap(),
                    row: index * 7,
                    main: index * 3,
                    is_article: index == 1,
                })
                .collect(),
            current,
        }
    }

    fn window(title: &str) -> Saved {
        Saved {
            front: 0,
            tabs: vec![tab(title, &["https://a.test/"], 0)],
        }
    }

    fn titles(saved: &Saved) -> Vec<&str> {
        saved.tabs.iter().map(|tab| tab.title.as_str()).collect()
    }

    fn count(dir: &Path) -> usize {
        fs::read_dir(dir).map_or(0, Iterator::count)
    }

    #[test]
    fn tabs_become_text_and_come_back() {
        let saved = Saved {
            front: 1,
            tabs: vec![
                tab("Hà Nội", &["https://a.test/", "https://a.test/b#c"], 1),
                tab("", &["file:///tmp/x"], 0),
            ],
        };
        let text = "tab Hà Nội\npage 0 https://a.test/\nhere article 7+3 https://a.test/b#c\n\
                    front\nhere 0 file:///tmp/x\n";
        assert_eq!(saved.to_text(), text);
        assert_eq!(Saved::parse(text), saved);
        // A title cannot add lines of its own.
        let bad = Saved {
            front: 0,
            tabs: vec![tab("a\nfront b\u{1b}[2J", &["https://a.test/"], 0)],
        };
        assert_eq!(titles(&Saved::parse(&bad.to_text())), ["a front b [2J"]);
    }

    #[test]
    fn nonsense_is_left_out() {
        assert_eq!(Saved::parse("").tabs, []);
        let text = "page 0 https://lost.test/\ntab empty\ntab bad\nhere x https://a.test/\nhere 1 nowhere\n\
                    here -1 https://a.test/\npage article\npage article https://a.test/\nfront good\nwhat\n\
                    page 5 https://b.test/\nhere\n";
        let saved = Saved::parse(text);
        assert_eq!((saved.front, titles(&saved)), (0, vec!["good"]));
        assert_eq!(saved.tabs[0].places.len(), 1);
    }

    #[test]
    fn windows_take_over_the_tabs_of_others_that_are_gone() {
        let temp = Temp::new("session");
        let dir = temp.0.join("tabs");
        let start = || Session::new(Some(dir.clone()));
        let (mut first, mut second) = (start(), start());
        assert_eq!(first.take(), Ok(Saved::default()));
        first.save(&window("one")).unwrap();
        // Usually each window is a process of its own, and their files have other names for that alone.
        let wait = || std::thread::sleep(std::time::Duration::from_millis(20));
        wait();
        second.save(&window("two")).unwrap();
        assert!(first.is_kept() && second.is_kept());

        // Open windows keep what they have.
        let mut third = start();
        assert_eq!(third.take(), Ok(Saved::default()));
        assert!(!third.is_kept());
        drop((first, second));
        wait_for_locks(&dir);
        let taken = third.take().unwrap();
        assert_eq!((taken.front, titles(&taken)), (1, vec!["one", "two"]));
        // If this window came to its end now, nothing would be lost.
        assert_eq!(start().take(), Ok(Saved::default()));
        drop(third);
        wait_for_locks(&dir);
        let mut fourth = start();
        assert_eq!(fourth.take().unwrap(), taken);
        wait();
        fourth.save(&taken).unwrap();
        assert_eq!(count(&dir), 2, "one window with its lock");
        drop(fourth);
        wait_for_locks(&dir);
        assert_eq!(start().take().unwrap(), taken);

        wait_for_locks(&dir);
        let mut last = start();
        last.take().unwrap();
        last.forget();
        assert_eq!(count(&dir), 0);
        last.save(&taken).unwrap();
        assert_eq!(count(&dir), 0);
    }

    #[test]
    fn windows_without_tabs_leave_nothing() {
        let temp = Temp::new("session-empty");
        let mut session = Session::new(Some(temp.0.clone()));
        session.save(&Saved::default()).unwrap();
        assert_eq!(count(&temp.0), 0);
        session.save(&window("one")).unwrap();
        session.save(&Saved::default()).unwrap();
        assert!(count(&temp.0) == 0 && !session.is_kept());
        session.save(&window("one")).unwrap();
        assert_eq!(count(&temp.0), 2);
        Session::default().save(&window("one")).unwrap();
    }

    #[test]
    fn problems_are_reported_once() {
        let temp = Temp::new("session-problem");
        fs::write(&temp.0, b"a file").unwrap();
        let mut session = Session::new(Some(temp.0.join("tabs")));
        let problem = session.save(&window("one")).unwrap_err();
        assert!(problem.starts_with("Could not remember your tabs: "));
        assert_eq!(session.save(&window("two")), Ok(()));
        assert!(!session.is_kept());
        fs::remove_file(&temp.0).unwrap();
        assert_eq!(session.save(&window("two")), Ok(()));
        assert!(session.is_kept());

        // Going back to what is in the file already ends the problem, too.
        let (dir, moved) = (temp.0.join("tabs"), temp.0.join("moved"));
        fs::rename(&dir, &moved).unwrap();
        fs::write(&dir, b"a file").unwrap();
        assert!(session.save(&window("three")).is_err());
        assert!(!session.is_kept());
        fs::remove_file(&dir).unwrap();
        fs::rename(&moved, &dir).unwrap();
        assert_eq!(session.save(&window("two")), Ok(()));
        assert!(session.is_kept());
    }
}
