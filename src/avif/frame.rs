//! Decodes the pictures in AVIF files, which are single frames of AV1 videos.
//!
//! The decoder is a translation of a C library and is still used like one, so all code that the
//! compiler cannot check is here. It only runs in a process that can do nothing else.

use std::ffi::{c_int, c_uint, c_void};
use std::mem::MaybeUninit;
use std::ptr::NonNull;

use rav1d::Dav1dResult;
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I444,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture,
    dav1d_open, dav1d_picture_unref, dav1d_send_data,
};

use super::MOST_PIXELS;
use super::file::Colors;

/// What the decoder gives: for each pixel its brightness, and for each group of pixels two numbers
/// that say how far its color is from gray.
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// How many bits each number has.
    pub bits: u32,
    pub colors: Colors,
    pub brightness: Vec<u16>,
    /// Nothing if all of it is gray.
    pub tints: Option<Tints>,
}

pub struct Tints {
    /// How many pixels share a number in each direction, as a power of two.
    pub shared: (u32, u32),
    /// How many numbers there are in a row.
    pub width: usize,
    pub blue: Vec<u16>,
    pub red: Vec<u16>,
}

impl Frame {
    /// Decodes a picture. If the data has several, each one is a better version of the one before.
    pub fn decode(data: &[u8], threads: usize) -> Result<Self, String> {
        let mut best = None;
        let result =
            Decoder::open(threads)?.decode(Data::copy(data)?, |picture| best = Some(picture));
        // What comes after a picture does not have to make sense.
        match best {
            Some(picture) => picture.read(),
            None => Err(result.err().unwrap_or("there is nothing in it".into())),
        }
    }
}

struct Decoder(Option<Dav1dContext>);

impl Decoder {
    fn open(threads: usize) -> Result<Self, String> {
        let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
        // SAFETY: This fills in all of the settings.
        let mut settings = unsafe {
            dav1d_default_settings(NonNull::from(&mut settings).cast());
            settings.assume_init()
        };
        settings.n_threads = threads as c_int;
        // Nothing comes after the picture that could be decoded at the same time.
        settings.max_frame_delay = 1;
        // Only the best version of each picture.
        settings.all_layers = 0;
        settings.frame_size_limit = MOST_PIXELS as c_uint;
        let mut context = None;
        // SAFETY: Both are valid until this returns.
        check(unsafe {
            dav1d_open(
                Some(NonNull::from(&mut context)),
                Some(NonNull::from(&mut settings)),
            )
        })?;
        Ok(Self(context))
    }

    fn decode(&mut self, mut data: Data, mut show: impl FnMut(Picture)) -> Result<(), String> {
        loop {
            let is_done = self.take(&mut data)?;
            let mut is_stuck = !is_done;
            while let Some(picture) = self.next()? {
                show(picture);
                is_stuck = false;
            }
            if is_stuck {
                return Err("the decoder does not go on".into());
            }
            if is_done {
                return Ok(());
            }
        }
    }

    /// Whether the decoder has taken all of the data. If not, it first has to get rid of a picture.
    fn take(&mut self, data: &mut Data) -> Result<bool, String> {
        // SAFETY: The decoder is open, and the data is valid. What is taken is no longer in there.
        let result = unsafe { dav1d_send_data(self.0, Some(NonNull::from(&mut data.0))) };
        if is_waiting(&result) {
            return Ok(false);
        }
        check(result).map(|()| true)
    }

    /// The next picture that is ready.
    fn next(&mut self) -> Result<Option<Picture>, String> {
        let mut picture = Picture(Dav1dPicture::default());
        // SAFETY: The decoder is open, and the picture is empty.
        let result = unsafe { dav1d_get_picture(self.0, Some(NonNull::from(&mut picture.0))) };
        if is_waiting(&result) {
            return Ok(None);
        }
        check(result)?;
        Ok(Some(picture))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: Nothing uses the decoder after this. Pictures do not need it.
        unsafe { dav1d_close(Some(NonNull::from(&mut self.0))) }
    }
}

/// What the decoder has not read yet.
struct Data(Dav1dData);

impl Data {
    fn copy(bytes: &[u8]) -> Result<Self, String> {
        let mut data = Self(Dav1dData::default());
        // SAFETY: The data is empty, and gets room for this many bytes.
        let room = unsafe { dav1d_data_create(Some(NonNull::from(&mut data.0)), bytes.len()) };
        if room.is_null() {
            return Err("there is not enough memory".into());
        }
        // SAFETY: The room is as large as asked for, and nothing else knows it.
        unsafe { room.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        Ok(data)
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        // SAFETY: Nothing uses it after this.
        unsafe { dav1d_data_unref(Some(NonNull::from(&mut self.0))) }
    }
}

struct Picture(Dav1dPicture);

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: Nothing uses it after this.
        unsafe { dav1d_picture_unref(Some(NonNull::from(&mut self.0))) }
    }
}

impl Picture {
    fn read(&self) -> Result<Frame, String> {
        let about = &self.0.p;
        let length = |length: c_int| usize::try_from(length).unwrap_or(0);
        let (width, height) = (length(about.w), length(about.h));
        let shared = match about.layout {
            DAV1D_PIXEL_LAYOUT_I400 => None,
            DAV1D_PIXEL_LAYOUT_I420 => Some((1, 1)),
            DAV1D_PIXEL_LAYOUT_I444 => Some((0, 0)),
            _ => Some((1, 0)),
        };
        let tints = shared.map(|(across, down)| {
            let width = width.div_ceil(1 << across);
            let height = height.div_ceil(1 << down);
            Ok::<_, String>(Tints {
                shared: (across, down),
                width,
                blue: self.numbers(1, width, height)?,
                red: self.numbers(2, width, height)?,
            })
        });
        let header = self.0.seq_hdr.ok_or("it says nothing about its colors")?;
        // SAFETY: This belongs to the picture, which is still there.
        let header = unsafe { header.as_ref() };
        Ok(Frame {
            width,
            height,
            bits: about.bpc as u32,
            colors: Colors {
                matrix: header.mtrx as u16,
                is_full: header.color_range != 0,
            },
            brightness: self.numbers(0, width, height)?,
            tints: tints.transpose()?,
        })
    }

    /// Copies one of the three kinds of numbers that a picture has.
    fn numbers(&self, index: usize, width: usize, height: usize) -> Result<Vec<u16>, String> {
        let start: NonNull<c_void> = self.0.data[index].ok_or("a part of it is missing")?;
        let stride = self.0.stride[index.min(1)];
        let mut numbers = Vec::with_capacity(width * height);
        for y in 0..height {
            // SAFETY: The picture has this many rows, which are this far apart.
            let row = unsafe { start.byte_offset(stride * y as isize) };
            // SAFETY: Each row has at least this many numbers, which take one byte if they fit.
            // Nothing changes them as long as the picture is there.
            unsafe {
                if self.0.p.bpc == 8 {
                    let row = NonNull::slice_from_raw_parts(row.cast::<u8>(), width);
                    numbers.extend(row.as_ref().iter().copied().map(u16::from));
                } else {
                    let row = NonNull::slice_from_raw_parts(row.cast::<u16>(), width);
                    numbers.extend_from_slice(row.as_ref());
                }
            }
        }
        Ok(numbers)
    }
}

/// Whether the decoder has nothing to give before it gets more, or the other way round.
fn is_waiting(result: &Dav1dResult) -> bool {
    result.0 == -libc::EAGAIN
}

fn check(result: Dav1dResult) -> Result<(), String> {
    match result.0 {
        0 => Ok(()),
        code => Err(std::io::Error::from_raw_os_error(-code).to_string()),
    }
}
