//! Asks the terminal what it looks like.
//!
//! This has to happen before anything else reads what the user types. The answers arrive in the same way, and
//! would be taken for keys.

use crate::colors::is_dark;
use crate::grid::Rgb;

/// Asks for the color of the background, for the name of the terminal, and then for something that all
/// terminals answer.
const QUESTIONS: &[u8] = b"\x1b]11;?\x1b\\\x1b[>q\x1b[c";
/// The first version of Kitty where letters can stand for the parts of a picture.
const LEAST_KITTY: (u32, u32) = (0, 28);
/// The first one that can draw letters over several cells.
const LEAST_FOR_LARGE_LETTERS: (u32, u32) = (0, 40);

/// What is known about the terminal.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Terminal {
    /// Nothing if it does not say.
    background: Option<Rgb>,
    /// The version of Kitty, if it is that.
    kitty: Option<(u32, u32)>,
}

impl Terminal {
    /// Waits for the answers, but not for long. The terminal has to be in raw mode.
    pub fn ask() -> Self {
        Self::parse(&answers(QUESTIONS))
    }

    pub fn is_dark(&self) -> bool {
        self.background.is_some_and(is_dark)
    }

    /// Whether it can draw pictures in the way that `gallery.rs` needs. Others that know the same commands do not
    /// know everything about them.
    pub fn draws_pictures(&self) -> bool {
        self.kitty.is_some_and(|version| version >= LEAST_KITTY)
    }

    /// Whether it can draw letters that are two rows high.
    pub fn draws_large_letters(&self) -> bool {
        (self.kitty).is_some_and(|version| version >= LEAST_FOR_LARGE_LETTERS)
    }

    fn parse(answers: &[u8]) -> Self {
        let text = String::from_utf8_lossy(answers);
        let commands = || text.split('\x1b');
        let background = commands().filter_map(|command| command.strip_prefix("]11;"));
        Self {
            background: background.filter_map(color).next_back(),
            kitty: commands().find_map(kitty_version),
        }
    }
}

/// Reads a color like `rgb:1e1e/1e1e/2e2e`. Each part can have one to four digits.
fn color(text: &str) -> Option<Rgb> {
    let text = text.trim_end_matches('\x07');
    let (_, parts) = text.split_once(':')?;
    let part = |text: &str| {
        let most = 16_u32.checked_pow(u32::try_from(text.len()).ok()?)? - 1;
        let value = u32::from_str_radix(text, 16).ok()?;
        u8::try_from((value * 255).checked_div(most)?).ok()
    };
    let mut parts = parts.split('/').map(part);
    // Some also say how opaque it is.
    Some([parts.next()??, parts.next()??, parts.next()??])
}

/// Reads an answer like `P>|kitty(0.51.1)`.
fn kitty_version(answer: &str) -> Option<(u32, u32)> {
    let version = answer.strip_prefix("P>|kitty(")?;
    let mut parts = version.split(['.', ')']).map(|part| part.parse().ok());
    Some((parts.next()??, parts.next()??))
}

/// How wide and high a cell is in pixels, if the terminal says so.
pub fn cell_size() -> Option<(u16, u16)> {
    let size = crossterm::terminal::window_size().ok()?;
    let cell = (
        size.width.checked_div(size.columns)?,
        size.height.checked_div(size.rows)?,
    );
    (cell.0 > 0 && cell.1 > 0).then_some(cell)
}

/// Whether the last question is answered, with `ESC [ ? … c`.
fn is_complete(answers: &[u8]) -> bool {
    let start = answers.windows(3).rposition(|part| part == b"\x1b[?");
    start.is_some_and(|start| answers[start..].contains(&b'c'))
}

#[cfg(target_os = "linux")]
fn answers(questions: &[u8]) -> Vec<u8> {
    use std::io::Write;
    use std::time::{Duration, Instant};

    /// Almost all terminals answer the last question, but those that have only just started take a while.
    const PATIENCE: Duration = Duration::from_secs(1);
    let mut out = std::io::stdout().lock();
    let mut found = Vec::new();
    if out.write_all(questions).and_then(|()| out.flush()).is_err() {
        return found;
    }
    let end = Instant::now() + PATIENCE;
    while !is_complete(&found) {
        let left = end.saturating_duration_since(Instant::now());
        let mut wait = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut part = [0; 1024];
        // SAFETY: Both calls get a valid pointer, and the size of what is there.
        let read = unsafe {
            if libc::poll(&raw mut wait, 1, left.as_millis() as libc::c_int) < 1 {
                break;
            }
            libc::read(libc::STDIN_FILENO, part.as_mut_ptr().cast(), part.len())
        };
        match usize::try_from(read) {
            Ok(read @ 1..) => found.extend_from_slice(&part[..read]),
            _ => break,
        }
    }
    found
}

#[cfg(not(target_os = "linux"))]
fn answers(_: &[u8]) -> Vec<u8> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_say_how_dark_they_are() {
        let is_dark = |answers: &str| Terminal::parse(answers.as_bytes()).is_dark();
        assert!(is_dark("\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\\x1b[?62;c"));
        assert!(is_dark("\x1b]11;rgb:00/00/00\x07\x1b[?62;c"));
        assert!(is_dark("\x1b]11;rgba:0000/0000/0000/8080\x1b\\\x1b[?62;c"));
        assert!(!is_dark("\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b[?62;c"));
        // Many do not answer, or somebody types in between.
        assert!(!is_dark("\x1b[?62;c"));
        assert!(is_dark("jj\x1b]11;rgb:2/2/2\x1b\\k\x1b[?6c"));
        for odd in [
            "rgb:",
            "rgb:1/2",
            "rgb:xx/00/00",
            "rgb:/0/0",
            "rgb:123456789/0/0",
            "0",
        ] {
            assert!(!is_dark(&format!("\x1b]11;{odd}\x07")), "{odd}");
        }
    }

    #[test]
    fn the_last_answer_ends_the_wait() {
        assert!(is_complete(b"\x1b]11;rgb:0/0/0\x1b\\\x1b[?62;52;c"));
        assert!(!is_complete(b"\x1b]11;rgb:cc/cc/cc\x1b\\"));
        assert!(!is_complete(b"\x1b[?62;"));
    }

    #[test]
    fn only_new_versions_of_kitty_draw_pictures() {
        let draws = |answers: &str| Terminal::parse(answers.as_bytes()).draws_pictures();
        assert!(draws(
            "\x1b]11;rgb:0/0/0\x1b\\\x1bP>|kitty(0.51.1)\x1b\\\x1b[?62;52;c"
        ));
        assert!(draws("\x1bP>|kitty(1.0)\x1b\\\x1b[?62;c"));
        assert!(draws("\x1bP>|kitty(0.28.0)\x1b\\\x1b[?62;c"));
        for other in [
            "kitty(0.27.9)",
            "WezTerm 20240203",
            "tmux 3.5a",
            "kitty",
            "kitty(x.y)",
        ] {
            assert!(
                !draws(&format!("\x1bP>|{other}\x1b\\\x1b[?62;c")),
                "{other}"
            );
        }
        assert!(!draws(""));
    }

    #[test]
    fn newer_ones_draw_large_letters_too() {
        let draws = |version: &str| {
            let answers = format!("\x1bP>|kitty({version})\x1b\\\x1b[?62;c");
            Terminal::parse(answers.as_bytes()).draws_large_letters()
        };
        assert!(draws("0.40.0"));
        assert!(draws("0.51.1"));
        assert!(!draws("0.39.1"));
        assert!(!Terminal::parse(b"\x1b[?62;c").draws_large_letters());
    }
}
