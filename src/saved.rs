//! The files that the user has saved, so that they can find them again.

use std::path::{Path, PathBuf};

use url::Url;

use crate::files;
use crate::visited;

/// If there are more files, the oldest ones go from the list.
const MOST_FILES: usize = if cfg!(test) { 5 } else { 500 };
/// What the list has for files that nobody could get again by an address.
const NOWHERE: &str = "-";

/// A file that is complete.
#[derive(Clone, PartialEq, Debug)]
pub struct SavedFile {
    pub path: PathBuf,
    /// Where it came from, if that is a server.
    pub address: Option<Url>,
    /// How many bytes it had then.
    pub size: u64,
    /// When that was, in seconds since 1970.
    pub time: u64,
    /// Whether the user or a program has taken it away since.
    pub is_gone: bool,
}

impl SavedFile {
    pub fn new(path: PathBuf, address: &Url, size: u64, time: u64) -> Self {
        let address = Some(address).filter(|url| matches!(url.scheme(), "http" | "https"));
        let address = address.and_then(visited::address);
        Self {
            path,
            address: address.and_then(|address| Url::parse(&address).ok()),
            size,
            time,
            is_gone: false,
        }
    }

    pub fn name(&self) -> String {
        name_of(&self.path)
    }

    /// Paths can have any letters, so they are written like addresses. Nothing if that is not possible.
    fn to_line(&self) -> Option<String> {
        let path = Url::from_file_path(&self.path).ok()?;
        let address = self.address.as_ref().map_or(NOWHERE, Url::as_str);
        Some(format!("{} {} {address} {path}\n", self.time, self.size))
    }

    fn parse(line: &str) -> Option<Self> {
        let mut parts = line.splitn(4, ' ');
        let mut next = || parts.next();
        let (time, size) = (next()?.parse().ok()?, next()?.parse().ok()?);
        let address = match next()? {
            NOWHERE => None,
            address => Some(Url::parse(address).ok()?),
        };
        let path = Url::parse(next()?).ok()?.to_file_path().ok()?;
        Some(Self {
            is_gone: !path.exists(),
            path,
            address,
            size,
            time,
        })
    }
}

/// What a file is called, without its folder.
pub fn name_of(file: &Path) -> String {
    file.file_name().unwrap_or_default().display().to_string()
}

pub struct SavedFiles {
    /// One per line: when it was saved, its size, the address, and the path. The latest ones are at the end.
    file: Option<PathBuf>,
    all: Vec<SavedFile>,
}

impl SavedFiles {
    /// Without a file, the list is gone when Ocelot quits.
    pub fn open(file: Option<PathBuf>) -> Self {
        let all = Vec::new();
        Self { file, all }
    }

    /// Reads the list again, because another window may have changed it. Also looks which files are still there.
    pub fn refresh(&mut self) -> Result<(), String> {
        match &self.file {
            Some(file) => self.all = parse(files::read(file)?),
            None => (self.all.iter_mut()).for_each(|file| file.is_gone = !file.path.exists()),
        }
        Ok(())
    }

    pub fn all(&self) -> &[SavedFile] {
        &self.all
    }

    pub fn add(&mut self, new: SavedFile) -> Result<(), String> {
        self.change(|all| {
            // It has taken the place of one that was gone.
            all.retain(|file| file.path != new.path);
            all.push(new);
        })
    }

    /// Takes a file off the list. The file itself stays.
    pub fn forget(&mut self, path: &Path) -> Result<(), String> {
        self.change(|all| all.retain(|file| file.path != path))
    }

    pub fn forget_all(&mut self) -> Result<(), String> {
        self.change(Vec::clear)
    }

    fn change(&mut self, change: impl FnOnce(&mut Vec<SavedFile>)) -> Result<(), String> {
        let change = |all: &mut Vec<SavedFile>| {
            change(all);
            all.drain(..all.len().saturating_sub(MOST_FILES));
        };
        let Some(file) = &self.file else {
            change(&mut self.all);
            return Ok(());
        };
        let mut all = Vec::new();
        files::update(file, |content| {
            all = parse(content);
            change(&mut all);
            let lines = all.iter().filter_map(SavedFile::to_line);
            Ok(Some(lines.collect::<String>().into_bytes()))
        })
        .map_err(|error| format!("Could not change the list of saved files: {error}"))?;
        self.all = all;
        Ok(())
    }
}

/// Leaves out whatever makes no sense.
fn parse(content: Option<Vec<u8>>) -> Vec<SavedFile> {
    let content = content.unwrap_or_default();
    let content = String::from_utf8_lossy(&content);
    content.lines().filter_map(SavedFile::parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    fn saved(path: &Path, address: &str, time: u64) -> SavedFile {
        SavedFile::new(path.to_owned(), &Url::parse(address).unwrap(), 10, time)
    }

    fn names(files: &SavedFiles) -> Vec<String> {
        files.all().iter().map(SavedFile::name).collect()
    }

    #[test]
    fn saved_files_can_be_found_the_next_time() {
        let temp = Temp::new("saved");
        let list = temp.0.join("saved");
        let mut files = SavedFiles::open(Some(list.clone()));
        files.refresh().unwrap();
        assert!(files.all().is_empty() && !list.exists());
        let odd = temp.0.join("Hà Nội 100%\n#1.pdf");
        std::fs::create_dir_all(&temp.0).unwrap();
        std::fs::write(&odd, "x").unwrap();
        // Nobody else learns passwords from the list.
        let address = "https://me:secret@a.test/x?y=1#z";
        files.add(saved(&odd, address, 5)).unwrap();
        let gone = temp.0.join("gone");
        files.add(saved(&gone, "data:,x", 6)).unwrap();
        let mut again = SavedFiles::open(Some(list.clone()));
        again.refresh().unwrap();
        assert_eq!(names(&again), ["Hà Nội 100%\n#1.pdf", "gone"]);
        let [one, two] = again.all() else { panic!() };
        assert_eq!((&one.path, one.size, one.time), (&odd, 10, 5));
        let address = one.address.as_ref().map(Url::as_str);
        assert_eq!(address, Some("https://a.test/x?y=1"));
        assert_eq!((one.is_gone, two.is_gone), (false, true));
        assert_eq!(two.address, None);
        // Lines that make no sense do no harm.
        std::fs::write(
            &list,
            "x\n1 2 -\n1 2 - /a\n1 2 nowhere file:///a\n3 4 - file:///b\n",
        )
        .unwrap();
        again.refresh().unwrap();
        assert_eq!(names(&again), ["b"]);
    }

    #[test]
    fn windows_share_the_list_of_saved_files() {
        let temp = Temp::new("saved-windows");
        let list = temp.0.join("saved");
        let [mut one, mut two] = [(); 2].map(|()| SavedFiles::open(Some(list.clone())));
        let path = |name: &str| temp.0.join(name);
        one.add(saved(&path("a"), "https://a.test/", 1)).unwrap();
        two.add(saved(&path("b"), "https://a.test/", 2)).unwrap();
        assert_eq!(names(&two), ["a", "b"]);
        one.forget(&path("a")).unwrap();
        assert_eq!(names(&one), ["b"]);
        // The same file again is only there once, and the oldest ones go.
        for (time, name) in ["c", "d", "b", "e", "f", "g"].iter().enumerate() {
            let file = saved(&path(name), "https://a.test/", time as u64);
            two.add(file).unwrap();
        }
        assert_eq!(names(&two), ["d", "b", "e", "f", "g"]);
        two.forget_all().unwrap();
        one.refresh().unwrap();
        assert!(one.all().is_empty());
    }

    #[test]
    fn without_a_file_the_list_is_only_remembered() {
        let temp = Temp::new("saved-memory");
        let mut files = SavedFiles::open(None);
        let file = saved(&temp.0.join("a"), "https://a.test/", 1);
        files.add(file).unwrap();
        files.refresh().unwrap();
        assert!(files.all()[0].is_gone);
        files.forget(&temp.0.join("a")).unwrap();
        assert!(files.all().is_empty());
    }
}
