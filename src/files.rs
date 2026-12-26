//! Keeps the user's data in files that only they can read.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The folder for everything that Ocelot remembers.
pub fn data_dir() -> Result<PathBuf, String> {
    user_dir("XDG_DATA_HOME", ".local/share")
}

/// The folder for what the user has decided on.
pub fn config_dir() -> Result<PathBuf, String> {
    user_dir("XDG_CONFIG_HOME", ".config")
}

/// The folder for what Ocelot can get again if it is gone.
pub fn cache_dir() -> Result<PathBuf, String> {
    user_dir("XDG_CACHE_HOME", ".cache")
}

/// Types of files and how their names end. The first ending of a type is the usual one.
pub const KINDS: [(&str, &str); 57] = [
    ("application/dash+xml", "mpd"),
    ("application/epub+zip", "epub"),
    ("application/gzip", "gz"),
    ("application/gzip", "tgz"),
    ("application/json", "json"),
    ("application/msword", "doc"),
    ("application/pdf", "pdf"),
    ("application/rtf", "rtf"),
    ("application/vnd.apple.mpegurl", "m3u8"),
    ("application/vnd.ms-excel", "xls"),
    ("application/vnd.ms-powerpoint", "ppt"),
    ("application/vnd.oasis.opendocument.presentation", "odp"),
    ("application/vnd.oasis.opendocument.spreadsheet", "ods"),
    ("application/vnd.oasis.opendocument.text", "odt"),
    (
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "pptx",
    ),
    (
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xlsx",
    ),
    (
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "docx",
    ),
    ("application/x-7z-compressed", "7z"),
    ("application/x-gzip", "gz"),
    ("application/x-tar", "tar"),
    ("application/x-zip-compressed", "zip"),
    ("application/zip", "zip"),
    ("audio/aac", "aac"),
    ("audio/flac", "flac"),
    ("audio/mp4", "m4a"),
    ("audio/mpeg", "mp3"),
    ("audio/ogg", "ogg"),
    ("audio/ogg", "oga"),
    ("audio/ogg", "opus"),
    ("audio/wav", "wav"),
    ("image/avif", "avif"),
    ("image/bmp", "bmp"),
    ("image/gif", "gif"),
    ("image/heic", "heic"),
    ("image/jpeg", "jpg"),
    ("image/jpeg", "jpeg"),
    ("image/png", "png"),
    ("image/svg+xml", "svg"),
    ("image/tiff", "tiff"),
    ("image/tiff", "tif"),
    ("image/webp", "webp"),
    ("image/x-icon", "ico"),
    ("text/calendar", "ics"),
    ("text/css", "css"),
    ("text/csv", "csv"),
    ("text/html", "html"),
    ("text/html", "htm"),
    ("text/javascript", "js"),
    ("text/markdown", "md"),
    ("text/plain", "txt"),
    ("text/xml", "xml"),
    ("video/mp4", "mp4"),
    ("video/mp4", "m4v"),
    ("video/ogg", "ogv"),
    ("video/quicktime", "mov"),
    ("video/webm", "webm"),
    ("video/x-matroska", "mkv"),
];

/// The type of a file with this name. Empty if it is not known.
pub fn kind_of(name: &str) -> &'static str {
    // These have two names, and nobody uses the other one for files.
    const OLD: [&str; 2] = ["application/x-gzip", "application/x-zip-compressed"];
    let Some((_, ending)) = name.rsplit_once('.') else {
        return "";
    };
    let mut kinds = KINDS.iter().filter(|(kind, _)| !OLD.contains(kind));
    let kind = kinds.find(|(_, other)| ending.eq_ignore_ascii_case(other));
    kind.map_or("", |(kind, _)| kind)
}

pub fn home() -> Option<PathBuf> {
    named_dir("HOME")
}

/// Where a path leads that the user has typed.
pub fn full_path(typed: &str) -> PathBuf {
    let rest = typed.strip_prefix('~');
    let rest = rest.filter(|rest| rest.is_empty() || rest.starts_with('/'));
    match (rest, home()) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
        _ => typed.into(),
    }
}

/// The folder where the user wants to have downloads. Its name depends on their language.
pub fn downloads_dir() -> Result<PathBuf, String> {
    let home = home().ok_or("there is no home folder")?;
    let config = named_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    let config = read(&config.join("user-dirs.dirs")).ok().flatten();
    let config = String::from_utf8(config.unwrap_or_default()).unwrap_or_default();
    Ok(downloads_in(&config, &home).unwrap_or_else(|| home.join("Downloads")))
}

/// What the desktop's list of folders says, which has lines like
/// `XDG_DOWNLOAD_DIR="$HOME/Downloads"`.
fn downloads_in(config: &str, home: &Path) -> Option<PathBuf> {
    let mut lines = config.lines().rev();
    let line = lines.find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    let quoted = line.strip_prefix('"')?.strip_suffix('"')?;
    let (from, rest) = match quoted.strip_prefix("$HOME") {
        Some(rest) => (home, rest.trim_start_matches('/')),
        None => (Path::new(""), quoted),
    };
    let mut path = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        // Characters with a meaning in a shell have this before them.
        path.extend(if c == '\\' { chars.next() } else { Some(c) });
    }
    Some(from.join(path)).filter(|dir| dir.is_absolute())
}

/// A path as people write it, with `~` for their home folder.
pub fn readable(path: &Path) -> String {
    match home().and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

fn user_dir(variable: &str, usual: &str) -> Result<PathBuf, String> {
    let dir = named_dir(variable).or_else(|| Some(home()?.join(usual)));
    Ok(dir.ok_or("there is no home folder")?.join("ocelot"))
}

fn named_dir(variable: &str) -> Option<PathBuf> {
    let dir = std::env::var_os(variable).map(PathBuf::from);
    dir.filter(|path| path.is_absolute())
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
        replace(file, &content).map_err(explain)?;
    }
    Ok(())
}

/// Gives a file new content in one step, so that a crash cannot leave half of it.
pub fn replace(file: &Path, content: &[u8]) -> io::Result<()> {
    let new = file.with_extension("new");
    let mut output = create(&new)?;
    output.write_all(content)?;
    output.sync_all()?;
    fs::rename(new, file)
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
        use std::sync::atomic::{AtomicUsize, Ordering};
        // Tests that run at the same time may use the same name.
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = format!("ocelot-test-{}-{count}-{name}", std::process::id());
        Self(std::env::temp_dir().join(dir))
    }
}

#[cfg(test)]
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_says_where_downloads_go() {
        let found = |config: &str| downloads_in(config, Path::new("/home/me"));
        for (config, expected) in [
            (
                r#"XDG_DOWNLOAD_DIR="$HOME/Tải xuống""#,
                "/home/me/Tải xuống",
            ),
            ("XDG_MUSIC_DIR=\"/a\"\n XDG_DOWNLOAD_DIR=\"/b/c\"\n", "/b/c"),
            (
                r#"XDG_DOWNLOAD_DIR="$HOME/a \$5 \"b\"""#,
                "/home/me/a $5 \"b\"",
            ),
            (r#"XDG_DOWNLOAD_DIR="$HOME/""#, "/home/me"),
        ] {
            assert_eq!(found(config).unwrap(), Path::new(expected), "{config}");
        }
        for config in [
            "",
            "# XDG_DOWNLOAD_DIR=\"/a\"",
            "XDG_DOWNLOAD_DIR=\"a\"",
            "XDG_DOWNLOAD_DIR=/a",
        ] {
            assert_eq!(found(config), None, "{config}");
        }
    }
}
