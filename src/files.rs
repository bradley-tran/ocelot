//! Keeps the user's data in files that only they can read.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The folder for everything that Ocelot remembers.
pub fn data_dir() -> Result<PathBuf, String> {
    user_dir("XDG_DATA_HOME", ".local/share")
}

/// The folder for what Ocelot can get again if it is gone.
pub fn cache_dir() -> Result<PathBuf, String> {
    user_dir("XDG_CACHE_HOME", ".cache")
}

fn user_dir(variable: &str, usual: &str) -> Result<PathBuf, String> {
    let dir = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let dir = dir(variable).or_else(|| Some(dir("HOME")?.join(usual)));
    Ok(dir.ok_or("there is no home folder")?.join("ocelot"))
}

/// The content of a file, or nothing if there is no such file.
pub fn read(file: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(file) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Changes a file. It is read again first, because another window may have changed it, and
/// replaced as a whole, so that a crash cannot leave half of it. Nothing happens if the change
/// gives nothing.
pub fn update(
    file: &Path,
    change: impl FnOnce(Option<Vec<u8>>) -> Result<Option<Vec<u8>>, String>,
) -> Result<(), String> {
    let explain = |error: io::Error| error.to_string();
    let dir = file.parent().ok_or("it has no folder")?;
    make_dir(dir).map_err(explain)?;
    // Held until this function returns.
    let guard = create(&file.with_extension("lock")).map_err(explain)?;
    guard.lock().map_err(explain)?;

    if let Some(content) = change(read(file)?)? {
        let new = file.with_extension("new");
        let mut output = create(&new).map_err(explain)?;
        output.write_all(&content).map_err(explain)?;
        output.sync_all().map_err(explain)?;
        fs::rename(new, file).map_err(explain)?;
    }
    Ok(())
}

/// Makes a folder that nobody else can look into, unless it is there already.
pub fn make_dir(dir: &Path) -> io::Result<()> {
    if dir.exists() {
        return Ok(());
    }
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// These files give access to the user's accounts, so nobody else may read them.
pub fn create(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// A path in a new folder that is deleted at the end of a test.
#[cfg(test)]
pub struct Temp(pub PathBuf);

#[cfg(test)]
impl Temp {
    pub fn new(name: &str) -> Self {
        let dir = format!("ocelot-test-{}-{name}", std::process::id());
        Self(std::env::temp_dir().join(dir))
    }
}

#[cfg(test)]
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
