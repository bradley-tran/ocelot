//! Stands in for `inside.rs` where that does not work yet. There, videos always have a window.

use std::convert::Infallible;
use std::ffi::OsString;
use std::io;
use std::path::Path;

use super::{End, Out, Size, State};

/// There is none of these.
pub struct Inside {
    nothing: Infallible,
    pub state: State,
}

impl Inside {
    pub fn start(
        _: &Path,
        _: impl IntoIterator<Item = OsString>,
        _: Size,
        _: Out,
    ) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn load(&mut self, _: &str, _: Vec<(&'static str, String)>) {
        match self.nothing {}
    }

    pub fn stop(&mut self) {
        match self.nothing {}
    }

    pub fn is_running(&self) -> bool {
        match self.nothing {}
    }

    pub fn pause(&mut self, _: bool) {
        match self.nothing {}
    }

    pub fn skip(&mut self, _: f64) {
        match self.nothing {}
    }

    pub fn go_to(&mut self, _: f64) {
        match self.nothing {}
    }

    pub fn set_volume(&mut self, _: f64) {
        match self.nothing {}
    }

    pub fn mute(&mut self, _: bool) {
        match self.nothing {}
    }

    pub fn hear(&mut self) {
        match self.nothing {}
    }

    pub fn fill(&mut self) {
        match self.nothing {}
    }

    pub fn draw(&mut self, _: bool) {
        match self.nothing {}
    }

    pub fn resize(&mut self, _: Size) {
        match self.nothing {}
    }

    pub fn show_in(&self, _: Option<u32>) {
        match self.nothing {}
    }

    pub fn finish(self) {
        match self.nothing {}
    }

    pub async fn news(&mut self) -> Option<End> {
        match self.nothing {}
    }
}

/// Something in shared memory. There is none here.
pub struct Shared {
    nothing: Infallible,
}

impl Shared {
    pub fn code(&self) -> String {
        match self.nothing {}
    }
}

pub fn share(_: &[u8]) -> Option<Shared> {
    None
}
