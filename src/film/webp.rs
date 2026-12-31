//! Puts the frames of a WebP together. The `image` crate only decodes each part here. Its own way to put them together
//! leaves the parts of older frames in the picture that should be gone.

use image::{Delay, Frame, ImageError, ImageFormat, ImageResult, Rgba, RgbaImage, imageops};

/// How many pixels a picture can have. The `image` crate has the same limit for a file that does not move.
const MOST_PIXELS: u64 = 1 << 27;

/// Goes through all frames. Each of them is a whole picture.
pub struct Frames<'a> {
    /// The part of the file that has not been read.
    rest: &'a [u8],
    picture: RgbaImage,
    /// The corner and size of what has to be cleared before the next frame.
    old: Option<[u32; 4]>,
}

/// Where a frame goes, and what it consists of.
struct Part<'a> {
    /// Its corner and size.
    area: [u32; 4],
    millis: u32,
    /// Whether one sees what was there before through the clear parts.
    is_over: bool,
    /// Whether it is cleared before the next frame.
    goes_away: bool,
    content: &'a [u8],
}

impl<'a> Frames<'a> {
    pub fn new(file: &'a [u8]) -> Option<Self> {
        let (name, head, rest) = chunk(file.get(12..)?)?;
        let (width, height) = (number(head, 4)? + 1, number(head, 7)? + 1);
        let is_small = u64::from(width) * u64::from(height) <= MOST_PIXELS;
        (name == b"VP8X" && is_small).then(|| Self {
            rest,
            picture: RgbaImage::new(width, height),
            old: None,
        })
    }

    fn next_part(&mut self) -> Option<Part<'a>> {
        loop {
            let (name, content, rest) = chunk(self.rest)?;
            self.rest = rest;
            if name == b"ANMF" {
                let flags = content.get(15)?;
                return Some(Part {
                    area: [
                        number(content, 0)? * 2,
                        number(content, 3)? * 2,
                        number(content, 6)? + 1,
                        number(content, 9)? + 1,
                    ],
                    millis: number(content, 12)?,
                    is_over: flags & 2 == 0,
                    goes_away: flags & 1 != 0,
                    content: &content[16..],
                });
            }
        }
    }

    fn put(&mut self, part: &Part<'_>) -> ImageResult<()> {
        let [left, top, width, height] = part.area;
        let file = part.as_file();
        let pixels = image::load_from_memory_with_format(&file, ImageFormat::WebP)?.into_rgba8();
        let (whole_width, whole_height) = self.picture.dimensions();
        if pixels.dimensions() != (width, height)
            || left + width > whole_width
            || top + height > whole_height
        {
            return Err(ImageError::IoError(std::io::ErrorKind::InvalidData.into()));
        }
        if let Some([left, top, width, height]) = self.old.take() {
            let clear = RgbaImage::new(width, height);
            imageops::replace(&mut self.picture, &clear, left.into(), top.into());
        }
        for (x, y, color) in pixels.enumerate_pixels() {
            let below = self.picture.get_pixel_mut(left + x, top + y);
            *below = match part.is_over {
                true => over(*color, *below),
                false => *color,
            };
        }
        self.old = part.goes_away.then_some(part.area);
        Ok(())
    }
}

impl Iterator for Frames<'_> {
    type Item = ImageResult<Frame>;

    fn next(&mut self) -> Option<Self::Item> {
        let part = self.next_part()?;
        let delay = Delay::from_numer_denom_ms(part.millis, 1);
        let result = self.put(&part);
        Some(result.map(|()| Frame::from_parts(self.picture.clone(), 0, 0, delay)))
    }
}

impl Part<'_> {
    /// A file with only this part as a picture that does not move.
    fn as_file(&self) -> Vec<u8> {
        const HAS_ALPHA: u8 = 0x10;
        let mut file = b"RIFF\0\0\0\0WEBP".to_vec();
        if self.content.starts_with(b"ALPH") {
            let [_, _, width, height] = self.area.map(|side| side.wrapping_sub(1).to_le_bytes());
            file.extend(b"VP8X\x0a\0\0\0");
            file.extend([HAS_ALPHA, 0, 0, 0]);
            file.extend(&width[..3]);
            file.extend(&height[..3]);
        }
        file.extend(self.content);
        let length = (file.len() - 8) as u32;
        file[4..8].copy_from_slice(&length.to_le_bytes());
        file
    }
}

/// The first part of a file, with its name and content, and what comes after it.
fn chunk(file: &[u8]) -> Option<(&[u8; 4], &[u8], &[u8])> {
    let (name, rest) = file.split_first_chunk()?;
    let (length, rest) = rest.split_first_chunk()?;
    let length = u32::from_le_bytes(*length) as usize;
    let content = rest.get(..length)?;
    // Each part takes an even number of bytes.
    let next = rest.get(length + length % 2..).unwrap_or_default();
    Some((name, content, next))
}

/// A number with three bytes.
fn number(content: &[u8], at: usize) -> Option<u32> {
    let [a, b, c] = *content.get(at..at + 3)?.first_chunk()?;
    Some(u32::from_le_bytes([a, b, c, 0]))
}

/// A color in front of another one.
fn over(front: Rgba<u8>, back: Rgba<u8>) -> Rgba<u8> {
    match (front.0[3], back.0[3]) {
        (255, _) | (_, 0) => front,
        (0, _) => back,
        (alpha, below) => {
            // How much one sees of each, in parts of 255 * 255.
            let own = u32::from(alpha) * 255;
            let below = u32::from(below) * (255 - u32::from(alpha));
            let all = own + below;
            let part = |index: usize| {
                let sum = u32::from(front.0[index]) * own + u32::from(back.0[index]) * below;
                ((sum + all / 2) / all) as u8
            };
            Rgba([part(0), part(1), part(2), ((all + 127) / 255) as u8])
        }
    }
}
