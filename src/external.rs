//! Opens images in the desktop's image viewer.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use tokio::time::sleep;

const OPENER: &str = if cfg!(target_os = "macos") {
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
        let extension = image_type(bytes).ok_or("This image has an unknown format")?;
        let explain = |error: std::io::Error| format!("Could not save the image: {error}");
        let dir = match &self.dir {
            Some(dir) => dir.clone(),
            None => {
                let dir = std::env::temp_dir().join(format!("ocelot-{}", std::process::id()));
                let mut builder = DirBuilder::new();
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
                // This fails if the name is taken, so nobody else can prepare the folder.
                builder.create(&dir).map_err(explain)?;
                self.dir.insert(dir).clone()
            }
        };
        self.count += 1;
        let path = dir.join(format!("image-{}.{extension}", self.count));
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
    if let Ok(format) = image::guess_format(bytes) {
        return format.extensions_str().first().copied();
    }
    let start = &bytes[..bytes.len().min(4096)];
    start
        .windows(4)
        .any(|window| window == b"<svg")
        .then_some("svg")
}

/// Starts the desktop's viewer for a file, and reports it if that fails right away.
pub async fn open(path: PathBuf) -> Result<(), String> {
    let mut command = Command::new(OPENER);
    command
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // The viewer should stay open when the terminal closes.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not run {OPENER}: {error}"))?;
    for _ in 0..20 {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(format!("{OPENER} found no program to show this image")),
            _ => sleep(Duration::from_millis(50)).await,
        }
    }
    // Some openers run until the viewer closes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
