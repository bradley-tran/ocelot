//! Packs and unpacks data for scripts, for `CompressionStream` and `DecompressionStream`.

use std::io::{self, ErrorKind, Write};

use brotli::enc::StandardAlloc;
use brotli::{BrotliDecompressStream, BrotliResult, BrotliState, CompressorWriter};
use flate2::Compression;
use flate2::write::{
    DeflateDecoder, DeflateEncoder, GzDecoder, GzEncoder, ZlibDecoder, ZlibEncoder,
};

/// About how much a step gives. Little data can become very much, so it has to come in pieces.
const PIECE: usize = 64 << 10;

/// Packs or unpacks what arrives in parts.
pub struct Packing {
    machine: Box<dyn Machine>,
    is_packing: bool,
}

/// Something that turns what is written to it into something else. It may only take a part of that,
/// and it takes nothing if the packed data has already ended.
trait Machine: Write {
    fn output(&mut self) -> &mut Vec<u8>;
    /// Gives the rest of the output, unless something is missing at the end.
    fn finish(self: Box<Self>) -> io::Result<Vec<u8>>;
}

impl Packing {
    /// Starts to pack or unpack if the format is known. The names are those of the web, where
    /// "deflate" has a few bytes around it.
    pub fn new(format: &str, is_packing: bool) -> Option<Self> {
        let (output, level) = (Vec::new(), Compression::default());
        let machine: Box<dyn Machine> = match (format, is_packing) {
            ("deflate", true) => Box::new(ZlibEncoder::new(output, level)),
            ("deflate", false) => Box::new(ZlibDecoder::new(output)),
            ("deflate-raw", true) => Box::new(DeflateEncoder::new(output, level)),
            ("deflate-raw", false) => Box::new(DeflateDecoder::new(output)),
            ("gzip", true) => Box::new(GzEncoder::new(output, level)),
            ("gzip", false) => Box::new(GzDecoder::new(output)),
            // Higher levels are very slow.
            ("brotli", true) => Box::new(CompressorWriter::new(output, PIECE, 5, 22)),
            ("brotli", false) => Box::new(Unbrotli::new()),
            _ => return None,
        };
        Some(Self {
            machine,
            is_packing,
        })
    }

    /// Works on a part of the input. Says how much of it is done, and what came out. More can follow
    /// without any input until nothing comes out.
    pub fn step(&mut self, input: &[u8]) -> io::Result<(usize, Vec<u8>)> {
        let mut done = 0;
        while done < input.len() && self.machine.output().len() < PIECE {
            match self.machine.write(&input[done..])? {
                // First hand out what came before this.
                0 if done > 0 || !self.machine.output().is_empty() => break,
                0 => {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "it goes on after its end",
                    ));
                }
                count => done += count,
            }
        }
        // Readers should not have to wait for the next part to get what is in this one. When packing,
        // that would only make the result longer.
        if !self.is_packing && done == input.len() {
            self.machine.flush()?;
        }
        Ok((done, std::mem::take(self.machine.output())))
    }

    /// Gives the rest after all the input is done.
    pub fn finish(self) -> io::Result<Vec<u8>> {
        self.machine.finish()
    }
}

/// These have the same functions, but share no trait for them.
macro_rules! machines {
    ($($kind:ident)*) => {
        $(impl Machine for $kind<Vec<u8>> {
            fn output(&mut self) -> &mut Vec<u8> {
                self.get_mut()
            }

            fn finish(self: Box<Self>) -> io::Result<Vec<u8>> {
                (*self).finish()
            }
        })*
    };
}
machines! { DeflateDecoder DeflateEncoder GzDecoder GzEncoder ZlibDecoder ZlibEncoder }

impl Machine for CompressorWriter<Vec<u8>> {
    fn output(&mut self) -> &mut Vec<u8> {
        self.get_mut()
    }

    fn finish(self: Box<Self>) -> io::Result<Vec<u8>> {
        Ok(self.into_inner())
    }
}

/// Unpacks Brotli. The library's own writer unpacks everything at once, however much it is.
struct Unbrotli {
    state: BrotliState<StandardAlloc, StandardAlloc, StandardAlloc>,
    output: Vec<u8>,
    is_over: bool,
}

impl Unbrotli {
    fn new() -> Self {
        let memory = StandardAlloc::default;
        Self {
            state: BrotliState::new_strict(memory(), memory(), memory()),
            output: Vec::new(),
            is_over: false,
        }
    }
}

impl Write for Unbrotli {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        let (mut left, mut done) = (input.len(), 0);
        while !self.is_over && self.output.len() < PIECE {
            let start = self.output.len();
            self.output.resize(start + PIECE, 0);
            let (mut room, mut end, mut total) = (PIECE, start, 0);
            let result = BrotliDecompressStream(
                &mut left,
                &mut done,
                input,
                &mut room,
                &mut end,
                &mut self.output,
                &mut total,
                &mut self.state,
            );
            self.output.truncate(end);
            match result {
                BrotliResult::ResultSuccess => self.is_over = true,
                BrotliResult::NeedsMoreInput => break,
                BrotliResult::NeedsMoreOutput => {}
                BrotliResult::ResultFailure => {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "corrupt brotli stream",
                    ));
                }
            }
        }
        Ok(done)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.write(&[]).map(|_| ())
    }
}

impl Machine for Unbrotli {
    fn output(&mut self) -> &mut Vec<u8> {
        &mut self.output
    }

    fn finish(self: Box<Self>) -> io::Result<Vec<u8>> {
        if self.is_over {
            Ok(self.output)
        } else {
            Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "incomplete brotli stream",
            ))
        }
    }
}
