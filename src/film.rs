//! Works out the frames of pictures that move, so that the terminal can play them itself.
//!
//! The first frame is a whole picture. The others only have the part that is not the same as before. All of this
//! happens on a thread of its own, because it can take seconds.

use std::io::{self, Cursor, Read, Write};
use std::ops::Range;

use blitz_dom::node::RasterImageData;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::metadata::Orientation;
use image::{
    AnimationDecoder, DynamicImage, Frames, ImageDecoder, ImageFormat, ImageResult, Limits,
};
use kurbo::{Rect, Size};
use serde::{Deserialize, Serialize};

use crate::filters::Filter;
use crate::picture::Picture;
use crate::prints::to_bytes;

mod webp;

/// How many frames a film can have.
const MOST_FRAMES: usize = 500;
/// How many bytes the pixels of all its frames can take together, before they are packed.
const MOST_BYTES: usize = 64 << 20;
/// How many pixels a file can have in all of its frames. Reading more would take too long.
const MOST_READ: u64 = 1 << 30;
/// How many columns and rows a picture can have to become a film. Kitty can tell 297 of each apart.
pub const LARGEST: u32 = 256;
/// Files that want to be faster than this many milliseconds for each frame are slow in all browsers. They are from
/// a time when programs could not do any better.
const FASTEST: u32 = 10;
const USUAL: u32 = 100;
/// No frame is shown for longer than an hour.
const SLOWEST: u32 = 60 * 60 * 1000;

/// Says which film the viewer wants to have.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Reel {
    /// The picture that it starts with, as in [`Print::key`](crate::prints::Print).
    pub key: u64,
    /// How wide and high a cell is, in pixels.
    pub cell: (u16, u16),
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Film {
    /// How wide and high it is, in pixels. The terminal makes it as large as its place.
    pub size: (u32, u32),
    /// How often it is shown, or zero if it has no end.
    pub plays: u32,
    pub frames: Vec<Frame>,
}

/// What a page has made of a picture that could move.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Made {
    Film(Film),
    /// The picture has too much of something, or does not move.
    Nothing,
    /// The page does not have the picture anymore.
    Gone,
}

impl Made {
    /// See [`Film::is_valid`].
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Film(film) => film.is_valid(),
            Self::Nothing | Self::Gone => true,
        }
    }
}

/// What is new in a frame.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Frame {
    /// The column and row of pixels where the new part starts.
    pub corner: (u32, u32),
    pub size: (u32, u32),
    /// How long it is shown.
    pub millis: u32,
    /// Four bytes for each pixel, packed with zlib. Red, green and blue are not multiplied by alpha.
    #[serde(with = "crate::wire::bytes")]
    pub pixels: Vec<u8>,
}

/// How many bytes so many pixels take.
fn bytes((width, height): (u32, u32)) -> usize {
    (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4)
}

impl Film {
    /// Whether the process of a page may say this. This looks into all frames, which takes some time.
    pub fn is_valid(&self) -> bool {
        let whole = Frame::fills(self.size);
        let sizes = self.frames.iter().map(|frame| bytes(frame.size));
        let all = sizes.fold(0, usize::saturating_add);
        (2..=MOST_FRAMES).contains(&self.frames.len())
            && self
                .frames
                .first()
                .is_some_and(|first| (first.corner, first.size) == whole)
            && all <= MOST_BYTES
            && self.frames.iter().all(|frame| frame.fits(self.size))
    }

    /// How many bytes the terminal needs for it. Kitty keeps the parts, but makes a whole picture of a frame if it
    /// would have to go through too many parts to show it.
    pub fn weight(&self) -> usize {
        const LONGEST: usize = 5;
        let whole = bytes(self.size);
        // How many parts it takes to show the last frame, and how large they are together.
        let (mut count, mut parts) = (0, 0);
        let weights = self.frames.iter().map(|frame| {
            let own = bytes(frame.size);
            let is_long = count >= LONGEST || parts >= whole * 2;
            if count == 0 || is_long {
                (count, parts) = (1, whole);
                return whole;
            }
            (count, parts) = (count + 1, parts + own);
            own
        });
        weights.sum()
    }

    /// The same for a terminal that makes a whole picture of each frame.
    pub fn whole_weight(&self) -> usize {
        bytes(self.size).saturating_mul(self.frames.len())
    }

    /// How long it takes to show all of it once, in milliseconds.
    pub fn length(&self) -> u64 {
        self.frames
            .iter()
            .map(|frame| u64::from(frame.millis))
            .sum()
    }
}

impl Frame {
    /// The corner and size of one that has all pixels of a film.
    fn fills(size: (u32, u32)) -> ((u32, u32), (u32, u32)) {
        ((0, 0), size)
    }

    /// Whether it is a part of a film with this size, and has as many pixels as it says.
    fn fits(&self, whole: (u32, u32)) -> bool {
        let is_inside = |corner: u32, size: u32, whole: u32| {
            size > 0 && corner.checked_add(size).is_some_and(|end| end <= whole)
        };
        is_inside(self.corner.0, self.size.0, whole.0)
            && is_inside(self.corner.1, self.size.1, whole.1)
            && (1..=SLOWEST).contains(&self.millis)
            && has_length(&self.pixels, bytes(self.size) as u64)
    }
}

/// Whether something has this many bytes once it is unpacked.
fn has_length(packed: &[u8], length: u64) -> bool {
    let mut unpacked = ZlibDecoder::new(packed).take(length + 1);
    io::copy(&mut unpacked, &mut io::sink()).is_ok_and(|count| count == length)
}

pub fn packed(pixels: &[u8]) -> Vec<u8> {
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::fast());
    // Nothing can go wrong in memory.
    let _ = packer.write_all(pixels);
    packer.finish().unwrap_or_default()
}

/// Whether a picture could become a film that fills so many columns and rows.
pub fn can_be_made(image: &RasterImageData, size: (u32, u32)) -> bool {
    let is_small = [size.0, size.1]
        .iter()
        .all(|side| (1..=LARGEST).contains(side));
    let pixels = u64::from(image.width) * u64::from(image.height);
    image.moving.as_ref().is_some_and(|moving| {
        let read = pixels.saturating_mul(u64::from(moving.frames));
        is_small && moving.frames as usize <= MOST_FRAMES && read <= MOST_READ
    })
}

/// What a film is made from. It does not need anything else of its page.
pub struct Recipe {
    pub image: RasterImageData,
    /// The part of it that fills the cells, in its own coordinates.
    pub part: Rect,
    /// How many columns and rows that takes.
    pub size: (u32, u32),
    pub filter: Filter,
    /// How wide and high a cell is, in pixels.
    pub cell: (u16, u16),
}

impl Recipe {
    /// Makes the film. `is_wanted` tells whether somebody still waits for it.
    pub fn make(&self, is_wanted: impl Fn() -> bool) -> Made {
        self.film(is_wanted).map_or(Made::Nothing, Made::Film)
    }

    /// There is none if it would be too large, or if nothing in it moves.
    fn film(&self, is_wanted: impl Fn() -> bool) -> Option<Film> {
        if !can_be_made(&self.image, self.size) || self.cell.0 == 0 || self.cell.1 == 0 {
            return None;
        }
        let moving = self.image.moving.as_ref()?;
        let size = self.size_of_frames(moving.frames);
        let whole = Size::new(size.0.into(), size.1.into());
        let (mut frames, mut weight, mut before) = (Vec::<Frame>::new(), 0, None);
        let (found, orientation) = frames_of(moving.file.as_ref()).ok()?;
        for (count, frame) in found.enumerate() {
            if count >= MOST_FRAMES || !is_wanted() {
                return None;
            }
            // What is there before the mistake can still be shown.
            let Ok(frame) = frame else { break };
            let millis = millis_of(&frame);
            let mut image = DynamicImage::from(frame.into_buffer());
            image.apply_orientation(orientation);
            let image = image.into_rgba8();
            if image.dimensions() != (self.image.width, self.image.height) {
                return None;
            }
            let (width, height) = image.dimensions();
            let image = RasterImageData::new(width, height, image.into_raw().into());
            let area = match &before {
                None => Some((0..width as usize, 0..height as usize)),
                Some(before) => changed(before, &image),
            };
            let picture = Picture::from_raster(&image);
            let new = area.map(|area| picture.touched(self.part, size, &area));
            let new = new.filter(|(cols, rows)| !cols.is_empty() && !rows.is_empty());
            match (new, frames.last_mut()) {
                (Some((cols, rows)), _) => {
                    let part = (cols.len() as u32, rows.len() as u32);
                    weight += bytes(part);
                    if weight > MOST_BYTES {
                        return None;
                    }
                    let colors = picture.pixels(self.part, whole, &cols, &rows);
                    frames.push(Frame {
                        corner: (cols.start, rows.start),
                        size: part,
                        millis,
                        pixels: packed(&to_bytes(colors, &self.filter)),
                    });
                }
                // It looks the same for longer.
                (None, Some(last)) => last.millis = (last.millis + millis).min(SLOWEST),
                (None, None) => return None,
            }
            before = Some(image);
        }
        let plays = moving.plays;
        (frames.len() > 1).then_some(Film {
            size,
            plays,
            frames,
        })
    }

    /// How many pixels each frame gets. This is what the picture has on screen, unless that is too much. Then it
    /// is what is in the file if that is less, although Kitty draws something larger with soft edges.
    fn size_of_frames(&self, frames: u32) -> (u32, u32) {
        let (cols, rows) = self.size;
        let place = (cols * u32::from(self.cell.0), rows * u32::from(self.cell.1));
        let scale =
            (self.part.width() / f64::from(place.0)).max(self.part.height() / f64::from(place.1));
        if scale >= 1.0 || bytes(place).saturating_mul(frames as usize) <= MOST_BYTES {
            return place;
        }
        // Kitty leaves something clear if the sides are not in the same proportion.
        let least = ((f64::from(place.1) * scale).ceil() as u32).clamp(1, place.1);
        let sizes = (least..=place.1.min(least + least / 8)).map(|height| {
            let width = f64::from(place.0) * f64::from(height) / f64::from(place.1);
            let size = ((width.round() as u32).max(1), height);
            (size, (width - f64::from(size.0)).abs() / width)
        });
        let best = sizes.min_by(|(_, a), (_, b)| a.total_cmp(b));
        best.map_or(place, |(size, _)| size)
    }
}

/// Starts to read all frames of a file. Each of them is a whole picture, but not turned yet.
fn frames_of(bytes: &[u8]) -> ImageResult<(Frames<'_>, Orientation)> {
    let format = image::guess_format(bytes)?;
    let file = Cursor::new(bytes);
    Ok(match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(file)?;
            decoder.set_limits(Limits::default())?;
            (decoder.into_frames(), Orientation::NoTransforms)
        }
        ImageFormat::WebP => {
            let orientation = WebPDecoder::new(file)?.orientation()?;
            let frames = webp::Frames::new(bytes).into_iter().flatten();
            (Frames::new(Box::new(frames)), orientation)
        }
        // The others do not have any.
        _ => {
            let mut decoder = PngDecoder::with_limits(file, Limits::default())?;
            let orientation = decoder.orientation()?;
            (decoder.apng()?.into_frames(), orientation)
        }
    })
}

/// How long to show a frame, as browsers do it.
fn millis_of(frame: &image::Frame) -> u32 {
    let (time, parts) = frame.delay().numer_denom_ms();
    match time / parts.max(1) {
        ..=FASTEST => USUAL,
        millis => millis.min(SLOWEST),
    }
}

/// The columns and rows with all pixels that are not the same in two pictures of the same size.
fn changed(
    before: &RasterImageData,
    now: &RasterImageData,
) -> Option<(Range<usize>, Range<usize>)> {
    let length = (now.width as usize * 4).max(1);
    let (before, now): (&[u8], &[u8]) = (before.data.as_ref(), now.data.as_ref());
    let rows = before.chunks_exact(length).zip(now.chunks_exact(length));
    let mut area: Option<(Range<usize>, Range<usize>)> = None;
    for (y, (old, new)) in rows.enumerate().filter(|(_, (old, new))| old != new) {
        let pixels = old.as_chunks::<4>().0.iter().zip(new.as_chunks::<4>().0);
        let mut different = pixels.enumerate().filter(|(_, (old, new))| old != new);
        let first = different.next()?.0;
        let end = different.next_back().map_or(first, |(last, _)| last) + 1;
        area = Some(match area {
            None => (first..end, y..y + 1),
            Some((cols, rows)) => (cols.start.min(first)..cols.end.max(end), rows.start..y + 1),
        });
    }
    area
}

#[cfg(test)]
pub mod tests;
