//! Asks the terminal what it looks like.
//!
//! This has to happen before anything else reads what the user types. The answers arrive in the same way, and
//! would be taken for keys.

use crate::colors::is_dark;
use crate::grid::Rgb;

/// Asks for the color of the background, and then for something that all terminals answer.
const QUESTIONS: &[u8] = b"\x1b]11;?\x1b\\\x1b[c";

/// What is known about the terminal.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Terminal {
    /// Nothing if it does not say.
    background: Option<Rgb>,
}

impl Terminal {
    /// Waits for the answers, but not for long. The terminal has to be in raw mode.
    pub fn ask() -> Self {
        Self::parse(&answers(QUESTIONS))
    }

    pub fn is_dark(&self) -> bool {
        self.background.is_some_and(is_dark)
    }

    fn parse(answers: &[u8]) -> Self {
        let text = String::from_utf8_lossy(answers);
        let commands = text.split('\x1b');
        let background = commands.filter_map(|command| command.strip_prefix("]11;"));
        Self {
            background: background.filter_map(color).last(),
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
}
