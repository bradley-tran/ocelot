//! Opens images and files in other programs of the user.

use std::env;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use tokio::time::sleep;

use crate::avif::is_avif;

pub const OPENER: &str = if cfg!(target_os = "macos") {
    "open"
} else {
    "xdg-open"
};

/// Images handed to other programs. They are deleted when the browser quits.
#[derive(Default)]
pub struct Exports {
    dir: Option<PathBuf>,
    count: usize,
}

impl Exports {
    /// Saves an image under a new name that ends in its real type, whatever the page called it, so
    /// that a page cannot get another kind of file opened.
    pub fn save(&mut self, bytes: &[u8]) -> Result<PathBuf, String> {
        let (name, extension) = match image_type(bytes) {
            Some(extension) => ("image", extension),
            None if bytes.starts_with(b"%PDF-") => ("document", "pdf"),
            None => return Err("This image has an unknown format".into()),
        };
        let explain = |error: io::Error| format!("Could not save the {name}: {error}");
        let dir = match &self.dir {
            Some(dir) => dir.clone(),
            None => {
                let dir = env::temp_dir().join(format!("ocelot-{}", std::process::id()));
                let mut builder = DirBuilder::new();
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
                // This fails if the name is taken, so nobody else can prepare the folder.
                builder.create(&dir).map_err(explain)?;
                self.dir.insert(dir).clone()
            }
        };
        self.count += 1;
        let path = dir.join(format!("{name}-{}.{extension}", self.count));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(explain)?;
        file.write_all(bytes).map_err(explain)?;
        Ok(path)
    }
}

impl Drop for Exports {
    fn drop(&mut self) {
        if let Some(dir) = &self.dir {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if is_avif(bytes) {
        return Some("avif");
    }
    if let Ok(format) = image::guess_format(bytes) {
        return format.extensions_str().first().copied();
    }
    let start = &bytes[..bytes.len().min(4096)];
    start
        .windows(4)
        .any(|window| window == b"<svg")
        .then_some("svg")
}

/// The programs that the user could start in this terminal.
#[derive(Clone, Default)]
pub struct Programs {
    /// Where they are.
    folders: Vec<PathBuf>,
    /// Whether there can be windows.
    pub has_desktop: bool,
}

impl Programs {
    pub fn new(folders: Vec<PathBuf>, has_desktop: bool) -> Self {
        Self {
            folders,
            has_desktop,
        }
    }

    pub fn open() -> Self {
        let folders = env::var_os("PATH").map(|path| env::split_paths(&path).collect());
        let is_set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
        let has_desktop =
            cfg!(target_os = "macos") || is_set("WAYLAND_DISPLAY") || is_set("DISPLAY");
        Self::new(folders.unwrap_or_default(), has_desktop)
    }

    /// Looks each time, because the user can install something in between.
    pub fn find(&self, program: &str) -> Option<PathBuf> {
        let mut places = self.folders.iter().map(|folder| folder.join(program));
        places.find(|place| place.is_file())
    }

    /// Finds what opens files in the programs that the user has chosen for them.
    pub fn opener(&self) -> Result<PathBuf, String> {
        // Without a desktop, it could start something that takes over this terminal.
        if !self.has_desktop {
            return Err("Opening files needs a desktop with windows".into());
        }
        let opener = self.find(OPENER);
        opener.ok_or_else(|| format!("Opening files needs {OPENER}"))
    }

    /// Opens a file in another program, and reports it if that fails right away.
    pub async fn show(self, path: PathBuf) -> Result<(), String> {
        let mut command = Command::new(self.opener()?);
        command
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // The program should stay open when the terminal closes.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not run {OPENER}: {error}"))?;
        for _ in 0..20 {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) => return Err(format!("{OPENER} found no program for this file")),
                _ => sleep(Duration::from_millis(50)).await,
            }
        }
        // Some openers run until the program closes.
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

/// Whether opening a file could run something in it. Sites choose how a file is called and how it starts, and
/// either can decide which program opens it.
pub fn is_program(path: &Path) -> io::Result<bool> {
    const ENDINGS: [&str; 38] = [
        "action",
        "app",
        "appimage",
        "application",
        "bash",
        "bat",
        "class",
        "cmd",
        "com",
        "command",
        "csh",
        "desktop",
        "exe",
        "fish",
        "hta",
        "jar",
        "jnlp",
        "jse",
        "ksh",
        "lnk",
        "msi",
        "pif",
        "pl",
        "ps1",
        "py",
        "pyc",
        "pyw",
        "rb",
        "run",
        "scpt",
        "scr",
        "sh",
        "tool",
        "url",
        "vbe",
        "vbs",
        "workflow",
        "zsh",
    ];
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    if ENDINGS.contains(&&*ending.to_ascii_lowercase()) {
        return Ok(true);
    }
    let mut start = Vec::new();
    File::open(path)?.take(4096).read_to_end(&mut start)?;
    let is_script = [&b"#!"[..], b"\x7fELF", b"MZ"];
    const MENU_ENTRY: &[u8] = b"Desktop Entry]";
    Ok(is_script.iter().any(|sign| start.starts_with(sign))
        || start
            .windows(MENU_ENTRY.len())
            .any(|part| part == MENU_ENTRY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_can_run_something_are_known() {
        let temp = crate::files::Temp::new("programs");
        fs::create_dir_all(&temp.0).unwrap();
        for (name, content, expected) in [
            ("a.pdf", "%PDF-1.7", false),
            ("a.html", "<!doctype html><script>go()</script>", false),
            ("notes", "sh is a program", false),
            ("empty", "", false),
            ("a.SH", "", true),
            ("a.pdf.desktop", "", true),
            ("a.jar", "PK", true),
            ("a.txt", "#!/bin/sh\nrm -r ~", true),
            ("invoice.pdf", "# Hello\n[Desktop Entry]\nExec=sh", true),
            ("photo", "\x7fELF", true),
            ("setup", "MZ", true),
        ] {
            let file = temp.0.join(name);
            fs::write(&file, content).unwrap();
            assert_eq!(is_program(&file).unwrap(), expected, "{name}");
        }
        assert!(is_program(&temp.0.join("gone.pdf")).is_err());
    }

    #[test]
    fn only_images_are_saved_and_they_are_deleted_afterwards() {
        let mut exports = Exports::default();
        assert!(exports.save(b"#!/bin/sh\necho hello").is_err());
        assert!(exports.save(b"[Desktop Entry]\nExec=true").is_err());
        assert!(exports.dir.is_none());
        let png = exports.save(b"\x89PNG\r\n\x1a\n").unwrap();
        let svg = exports.save(b"<?xml version='1.0'?><svg/>").unwrap();
        assert_eq!(png.extension().unwrap(), "png");
        assert_eq!(svg.extension().unwrap(), "svg");
        assert!(png.exists() && svg.exists());
        drop(exports);
        assert!(!png.parent().unwrap().exists());
    }
}
