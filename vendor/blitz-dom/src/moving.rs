//! Ocelot: finds out which picture files have several frames, without decoding any of them.

use std::ops::Range;
use std::sync::Arc;

use blitz_traits::net::Bytes;
use linebender_resource_handle::Blob;

/// A file with a picture that moves.
#[derive(Debug, Clone, PartialEq)]
pub struct MovingFile {
    pub file: Blob<u8>,
    /// How many frames it says that it has
    pub frames: u32,
    /// How often all of them are shown, or zero if there is no end
    pub plays: u32,
}

impl MovingFile {
    /// Gives nothing for all other files.
    pub fn of(file: &Bytes) -> Option<Self> {
        let (frames, plays) = match file.get(..12)? {
            [b'G', b'I', b'F', ..] => in_gif(file),
            [0x89, b'P', b'N', b'G', ..] => in_png(file),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => in_webp(file),
            _ => None,
        }?;
        (frames > 1).then(|| Self {
            file: Blob::new(Arc::new(file.clone())),
            frames,
            plays,
        })
    }
}

/// How many frames and plays a GIF has. What is missing at the end of a file is left out.
fn in_gif(file: &[u8]) -> Option<(u32, u32)> {
    const EXTENSION: u8 = 0x21;
    const APPLICATION: u8 = 0xFF;
    const IMAGE: u8 = 0x2C;
    // Without a word about it, all frames are shown once.
    let (mut frames, mut plays) = (0, 1);
    let mut at = 13 + colors(*file.get(10)?);
    loop {
        match (file.get(at), file.get(at + 1)) {
            (Some(&EXTENSION), Some(&kind)) => {
                let name = file.get(at + 3..at + 14);
                let is_loop = kind == APPLICATION
                    && matches!(name, Some(b"NETSCAPE2.0" | b"ANIMEXTS1.0"));
                if let Some(&[3, 1, low, high]) = file.get(at + 14..at + 18).filter(|_| is_loop) {
                    // This is how often they are shown again.
                    plays = match u32::from(u16::from_le_bytes([low, high])) {
                        0 => 0,
                        again => again + 1,
                    };
                }
                at = after_blocks(file, at + 2);
            }
            (Some(&IMAGE), _) => {
                let Some(flags) = file.get(at + 9) else { break };
                frames += 1;
                at = after_blocks(file, at + 11 + colors(*flags));
            }
            _ => break,
        }
    }
    Some((frames, plays))
}

/// How many bytes the list of colors has that these flags of a GIF tell of.
fn colors(flags: u8) -> usize {
    match flags & 0x80 {
        0 => 0,
        _ => 3 << ((flags & 7) + 1),
    }
}

/// Where a list of blocks in a GIF ends that starts at this place. An empty one is the last.
fn after_blocks(file: &[u8], mut at: usize) -> usize {
    while let Some(&length) = file.get(at) {
        at += 1 + usize::from(length);
        if length == 0 {
            break;
        }
    }
    at
}

/// The same for a PNG.
fn in_png(file: &[u8]) -> Option<(u32, u32)> {
    const START: usize = 8;
    let mut at = START;
    loop {
        let length = u32::from_be_bytes(*file.get(at..at + 4)?.as_array()?) as usize;
        let content = at + 8..(at + 8).checked_add(length)?;
        match file.get(at + 4..at + 8)? {
            b"acTL" => return numbers(file, content).map(|[frames, plays]| (frames, plays)),
            // It has to come before the pixels.
            b"IDAT" => return None,
            _ => at = content.end.checked_add(4)?,
        }
    }
}

fn numbers(file: &[u8], content: Range<usize>) -> Option<[u32; 2]> {
    let (numbers, _) = file.get(content)?.as_chunks::<4>();
    let [first, second] = *numbers.first_chunk()?;
    Some([first, second].map(u32::from_be_bytes))
}

/// The same for a WebP.
fn in_webp(file: &[u8]) -> Option<(u32, u32)> {
    let (mut frames, mut plays) = (0, 0);
    let mut at = 12;
    while let Some([a, b, c, d]) = file.get(at + 4..at + 8) {
        let length = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        match &file[at..at + 4] {
            b"ANIM" => {
                let count = file.get(at + 12..at + 14)?;
                plays = u32::from(u16::from_le_bytes([count[0], count[1]]));
            }
            b"ANMF" => frames += 1,
            _ => {}
        }
        // Each part has an even length.
        at = (at + 8).checked_add(length.checked_next_multiple_of(2)?)?;
    }
    Some((frames, plays))
}
