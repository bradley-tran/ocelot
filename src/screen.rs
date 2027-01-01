//! Takes over the terminal, and gives it back however the program ends.

use std::io::{self, Write};
use std::panic;
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use crossterm::cursor::{Hide, Show};
use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use crate::cell_font::{char_width, is_mark};

static LAST_PANIC: Mutex<String> = Mutex::new(String::new());

pub struct Screen(());

impl Screen {
    pub fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let screen = Self(());
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableBracketedPaste,
            Hide
        )?;
        // A page that crashes the layout engine is reported in the status bar. The usual message
        // would be printed over the page instead.
        panic::set_hook(Box::new(|info| {
            if let Ok(mut last) = LAST_PANIC.lock() {
                *last = info.to_string();
            }
        }));
        Ok(screen)
    }

    /// Lets the user click on things, and learns where the mouse is, so that the status bar can say where a
    /// link leads. To select text, the user has to hold Shift. Terminals do not say when the mouse leaves them, so this
    /// also asks to be told when the user goes to another window.
    pub fn listen_to_mouse(&self) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(b"\x1b[?1000h\x1b[?1003h\x1b[?1006h\x1b[?1004h")?;
        out.flush()
    }

    /// Shows a frame. The terminal waits for the whole frame, so scrolling does not flicker.
    pub fn show(&self, frame: &str) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(b"\x1b[?2026h")?;
        out.write_all(frame.as_bytes())?;
        out.write_all(b"\x1b[?2026l")?;
        out.flush()
    }

    /// Tells the terminal something that does not change what is on screen.
    pub fn send(&self, commands: &str) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(commands.as_bytes())?;
        out.flush()
    }

    /// Asks the terminal to keep a text for the user. It does not say whether it has done so.
    pub fn copy(&self, clip: Clip, text: &str) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(copying(clip, text).as_bytes())?;
        out.flush()
    }
}

/// Where the terminal keeps a text for the user.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Clip {
    Board,
    /// What a middle click pastes.
    Selection,
}

/// What tells a terminal to copy a text. The text is coded, so nothing in it can end this early.
fn copying(clip: Clip, text: &str) -> String {
    let clip = match clip {
        Clip::Board => 'c',
        Clip::Selection => 'p',
    };
    format!("\x1b]52;{clip};{}\x07", BASE64.encode(text))
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = io::stdout().write_all(b"\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[?1000l");
        let _ = execute!(
            io::stdout(),
            Show,
            DisableBracketedPaste,
            LeaveAlternateScreen
        );
        let _ = disable_raw_mode();
        if !std::thread::panicking() {
            let _ = panic::take_hook();
        } else if let Ok(message) = LAST_PANIC.lock() {
            eprintln!("{message}");
        }
    }
}

/// The first entry of a list that is on screen, if there are this many rows for it. The one that the user
/// has picked can always be seen.
pub fn first_shown(picked: usize, rows: usize) -> usize {
    (picked + 1).saturating_sub(rows)
}

/// Cuts off the end of a text that is too long, and shows that.
pub fn shorten(text: &str, cols: usize) -> String {
    if width(text) <= cols {
        return text.to_owned();
    }
    format!("{}…", fit(text, cols.saturating_sub(1)).trim_end())
}

/// Shortens a name in the middle, because the end shows what kind of file it is.
pub fn shorten_middle(name: &str, cols: usize) -> String {
    if width(name) <= cols {
        return name.to_owned();
    }
    let end = cols.saturating_sub(1) / 2;
    let mut tail = name;
    while width(tail) > end {
        let mut chars = tail.chars();
        chars.next();
        tail = chars.as_str();
    }
    format!(
        "{}…{tail}",
        fit(name, cols.saturating_sub(1 + end)).trim_end()
    )
}

/// Cuts or pads text to an exact number of cells. Control characters are dropped, because titles
/// and addresses come from web pages and could otherwise send commands to the terminal.
pub fn fit(text: &str, cols: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        if used + char_width(c) > cols {
            break;
        }
        used += char_width(c);
        if char_width(c) > 0 || (used > 0 && is_mark(c)) {
            out.push(c);
        }
    }
    out.extend(std::iter::repeat_n(' ', cols - used));
    out
}

pub fn width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_texts_cannot_give_commands() {
        assert_eq!(copying(Clip::Board, "a"), "\x1b]52;c;YQ==\x07");
        assert_eq!(copying(Clip::Selection, "a"), "\x1b]52;p;YQ==\x07");
        let sequence = copying(Clip::Board, "\x07\x1b[2J;à\n");
        assert_eq!(sequence.matches(['\x07', '\x1b', '\n']).count(), 2);
    }
}
