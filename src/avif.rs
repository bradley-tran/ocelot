//! Shows pictures in the AVIF format, which some servers send even if a browser does not ask for it.
//!
//! The decoder is large and has code that the compiler cannot check. A picture that finds a mistake in
//! there should not get at anything, so each one is decoded by a process of its own, which is locked in
//! like the process of a page. It gives back the same picture as a PNG file.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixStream as Connection;
use std::process::{Child, ExitCode};
use std::time::{Duration, Instant};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::net::MAX_BODY;
use crate::sandbox;
use file::{Colors, Contents};
use frame::Frame;
use raster::Raster;

pub use file::is_avif;

mod file;
mod frame;
mod raster;

/// Tells Ocelot that it is a process that decodes a picture.
#[cfg(not(test))]
pub const PROCESS_FLAG: &str = "--picture-process";
/// In tests, the program that runs is the one with the tests. One of them decodes pictures.
#[cfg(test)]
pub const PROCESS_FLAG: &str = "avif::tests::picture_process";

/// Larger pictures than this would take too long, and too much memory.
const MOST_PIXELS: usize = 64 << 20;
/// Pictures with more pixels than this are decoded by several threads. Smaller ones are done before
/// the threads have started.
const LARGE: usize = 1 << 19;
const THREADS: usize = 4;
/// How long it may take to decode one.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });
/// How many are decoded at the same time.
static PLACES: Semaphore = Semaphore::const_new(4);

/// Turns a picture that is in this format into one that everything else here can draw. Gives nothing
/// if it is something else, or broken.
pub async fn to_png(file: &[u8], shows_log: bool) -> Option<Vec<u8>> {
    if !is_avif(file) {
        return None;
    }
    // This only fails for a semaphore that was closed, and nothing closes this one.
    let _place = PLACES.acquire().await;
    let start = Instant::now();
    let result = timeout(PATIENCE, convert(file, shows_log)).await;
    let result = result.unwrap_or_else(|_| Err("it takes too long".into()));
    if shows_log {
        let (time, size) = (start.elapsed().as_millis(), file.len() >> 10);
        match &result {
            Ok(png) => eprintln!("avif: {time} ms, {size} kB became {} kB", png.len() >> 10),
            Err(error) => eprintln!("avif: {time} ms, {size} kB, {error}"),
        }
    }
    result.ok()
}

/// A process that decodes a picture. It ends when nobody waits for it any more.
struct Helper(Child);

impl Drop for Helper {
    fn drop(&mut self) {
        // This only fails if it has ended by itself.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn convert(file: &[u8], shows_log: bool) -> Result<Vec<u8>, String> {
    let explain = |error: io::Error| format!("could not decode it: {error}");
    let (ours, theirs) = Connection::pair().map_err(explain)?;
    ours.set_nonblocking(true).map_err(explain)?;
    let mut ours = UnixStream::from_std(ours).map_err(explain)?;
    let _helper = Helper(sandbox::start(PROCESS_FLAG, theirs, shows_log).map_err(explain)?);
    ours.write_all(file).await.map_err(explain)?;
    ours.shutdown().await.map_err(explain)?;
    let mut png = Vec::new();
    let mut answer = ours.take(MAX_BODY as u64 + 1);
    answer.read_to_end(&mut png).await.map_err(explain)?;
    match png.len() {
        0 => Err("it is broken".into()),
        1..=MAX_BODY => Ok(png),
        _ => Err("it is too large".into()),
    }
}

/// What a process that decodes a picture does from start to end.
pub fn run() -> ExitCode {
    let result = sandbox::enter().and_then(|()| {
        // SAFETY: Ocelot has put the connection there, and nothing else uses it.
        let mut connection = unsafe { File::from_raw_fd(0) };
        let explain = |error: io::Error| error.to_string();
        let mut file = Vec::new();
        connection.read_to_end(&mut file).map_err(explain)?;
        let png = pack(&decode(&file)?)?;
        connection.write_all(&png).map_err(explain)
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("avif: {message}");
            ExitCode::FAILURE
        }
    }
}

fn decode(file: &[u8]) -> Result<Raster, String> {
    let contents = Contents::read(file).ok_or("the file is broken")?;
    let mut raster = draw(&contents, contents.main, None, true)?;
    for property in contents.properties(contents.main) {
        raster = raster.change(property)?;
    }
    Ok(raster)
}

/// Draws a part of a file. It may only consist of others if that `can_have_tiles`.
fn draw(
    contents: &Contents,
    part: u32,
    colors: Option<Colors>,
    can_have_tiles: bool,
) -> Result<Raster, String> {
    let colors = contents.colors(part).or(colors);
    let mut raster = match &contents.kind(part) {
        b"av01" => {
            let data = contents.data(part).ok_or("the file has no data")?;
            let is_large = contents.size(part) > Some(LARGE);
            let threads = if is_large { THREADS } else { 1 };
            Raster::mix(&Frame::decode(&data, threads)?, colors)?
        }
        b"grid" if can_have_tiles => {
            let (tiles, parts) = contents.tiles(part).ok_or("the tiles are broken")?;
            let mut raster = Raster::new(tiles.width, tiles.height)?;
            for (index, part) in parts.iter().enumerate() {
                let tile = draw(contents, *part, colors, false)?;
                let (col, row) = (index % tiles.cols, index / tiles.cols);
                raster.put(&tile, col * tile.width, row * tile.height);
            }
            raster
        }
        kind => {
            return Err(format!(
                "it is made in another way: {}",
                kind.escape_ascii()
            ));
        }
    };
    if let Some((alpha, is_done)) = contents.alpha(part)
        // Otherwise parts could lead to each other forever.
        && contents.alpha(alpha).is_none()
    {
        raster.fade(&draw(contents, alpha, None, can_have_tiles)?, is_done);
    }
    Ok(raster)
}

fn pack(raster: &Raster) -> Result<Vec<u8>, String> {
    let (width, height) = (raster.width as u32, raster.height as u32);
    let is_solid = raster.pixels.iter().all(|[.., alpha]| *alpha == 255);
    let mut png = Vec::new();
    // It only goes from one process to another, so a small file is not worth the time.
    let encoder = PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Up);
    let result = if is_solid {
        let colors = raster.pixels.iter().flat_map(|[colors @ .., _]| colors);
        let colors: Vec<u8> = colors.copied().collect();
        encoder.write_image(&colors, width, height, ExtendedColorType::Rgb8)
    } else {
        let pixels = raster.pixels.as_flattened();
        encoder.write_image(pixels, width, height, ExtendedColorType::Rgba8)
    };
    result.map_err(|error| error.to_string())?;
    Ok(png)
}

#[cfg(test)]
pub mod tests;
