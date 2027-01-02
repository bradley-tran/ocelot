//! Asks the terminal what it looks like.
//!
//! This has to happen before anything else reads what the user types. The answers arrive in the same way, and
//! would be taken for keys.

use crate::colors::is_dark;
use crate::grid::Rgb;
use crate::player;

/// Asks for the color of the background, for the name of the terminal, and then for something that all
/// terminals answer.
const QUESTIONS: &[u8] = b"\x1b]11;?\x1b\\\x1b[>q\x1b[c";
/// Asks the terminal to have a look at a pixel in shared memory. That only works on the same computer, and Kitty also
/// has to know how to change frames without keeping them. After that comes the last question again.
const VIDEO_QUESTION: (&str, &str) = ("\x1b_Gi=1,a=q,N=1,t=s,f=24,s=1,v=1;", "\x1b\\\x1b[c");
const VIDEO_ANSWER: &[u8] = b"\x1b_Gi=1;OK\x1b\\";
/// The terminals that can draw pictures in the way that `gallery.rs` needs. Others that know the same commands do not
/// know everything about them.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Kitty,
    Ghostty,
    Rio,
}

impl Kind {
    /// How each of them starts its answer, and the first version where letters can stand for the parts of a picture.
    /// Ghostty could do this before, but that is the first one with pictures that move.
    const ALL: [(Self, &str, (u32, u32)); 3] = [
        (Self::Kitty, "kitty(", (0, 28)),
        (Self::Ghostty, "ghostty ", (1, 4)),
        (Self::Rio, "Rio ", (0, 6)),
    ];

    fn skills(self) -> Skills {
        match self {
            Self::Kitty => Skills::KITTY,
            Self::Ghostty => Skills::GHOSTTY,
            Self::Rio => Skills::RIO,
        }
    }
}

/// The first version of Kitty that can draw letters over several cells.
const LEAST_FOR_LARGE_LETTERS: (u32, u32) = (0, 40);

/// What a terminal can do with pictures, beyond showing them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Skills {
    /// Whether pictures can lie between the background and the letters of cells.
    pub lays_behind: bool,
    pub films: Films,
    pub frames: Frames,
}

/// Whether a terminal can play pictures with several frames by itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Films {
    Never,
    /// It has a lot of room for the changes in the frames.
    Changes,
    /// It keeps whole frames, in the same room as all other pictures.
    Whole,
}

/// How a picture on screen gets the next frame of a video.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Frames {
    /// Its first frame changes.
    Change,
    /// The whole picture is sent again. All pictures with the same number change then.
    Replace,
}

impl Skills {
    pub const KITTY: Self = Self {
        lays_behind: true,
        films: Films::Changes,
        frames: Frames::Change,
    };
    pub const GHOSTTY: Self = Self {
        films: Films::Whole,
        ..Self::KITTY
    };
    /// It says that it can do this as well, but draws such pictures over the letters.
    pub const RIO: Self = Self {
        lays_behind: false,
        films: Films::Never,
        frames: Frames::Replace,
    };
}

/// What is known about the terminal.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Terminal {
    /// Nothing if it does not say.
    background: Option<Rgb>,
    /// Which one it is and its version, if it can draw pictures.
    kind: Option<(Kind, (u32, u32))>,
    /// Whether it can show the frames that mpv makes.
    shows_videos: bool,
}

impl Terminal {
    /// Waits for the answers, but not for long. The terminal has to be in raw mode.
    pub fn ask() -> Self {
        let mut this = Self::parse(&answers(QUESTIONS));
        // Others could show this question to the user.
        this.shows_videos = this.kind.is_some() && can_share_frames();
        this
    }

    pub fn is_dark(&self) -> bool {
        self.background.is_some_and(is_dark)
    }

    /// What it can do with pictures. Nothing if it cannot draw any.
    pub fn skills(&self) -> Option<Skills> {
        self.kind.map(|(kind, _)| kind.skills())
    }

    /// Whether videos can be on the page. This does not work if the terminal is on another computer.
    pub fn shows_videos(&self) -> bool {
        self.shows_videos
    }

    /// Whether it can draw letters that are two rows high.
    pub fn draws_large_letters(&self) -> bool {
        (self.kind).is_some_and(|(kind, version)| {
            kind == Kind::Kitty && version >= LEAST_FOR_LARGE_LETTERS
        })
    }

    fn parse(answers: &[u8]) -> Self {
        let text = String::from_utf8_lossy(answers);
        let commands = || text.split('\x1b');
        let background = commands().filter_map(|command| command.strip_prefix("]11;"));
        Self {
            background: background.filter_map(color).next_back(),
            kind: commands().find_map(kind),
            shows_videos: false,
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

/// Reads an answer like `P>|kitty(0.51.1)` or `P>|ghostty 1.4.0-arch2.1`. Gives nothing for a version that is too old.
fn kind(answer: &str) -> Option<(Kind, (u32, u32))> {
    let answer = answer.strip_prefix("P>|")?;
    Kind::ALL.into_iter().find_map(|(kind, start, least)| {
        let version = answer.strip_prefix(start)?;
        let mut parts = version
            .split(|c: char| !c.is_ascii_digit())
            .map(|part| part.parse().ok());
        let version = (parts.next()??, parts.next()??);
        (version >= least).then_some((kind, version))
    })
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

fn can_share_frames() -> bool {
    let Some(pixel) = player::share(&[0; 3]) else {
        return false;
    };
    let (start, end) = VIDEO_QUESTION;
    let question = format!("{start}{}{end}", pixel.code());
    let answers = answers(question.as_bytes());
    (answers.windows(VIDEO_ANSWER.len())).any(|part| part == VIDEO_ANSWER)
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
    fn only_some_terminals_draw_pictures() {
        let skills = |answers: &str| Terminal::parse(answers.as_bytes()).skills();
        let named = |name: &str| skills(&format!("\x1bP>|{name}\x1b\\\x1b[?62;c"));
        assert_eq!(
            skills("\x1b]11;rgb:0/0/0\x1b\\\x1bP>|kitty(0.51.1)\x1b\\\x1b[?62;52;c"),
            Some(Skills::KITTY)
        );
        for (name, its) in [
            ("kitty(1.0)", Skills::KITTY),
            ("kitty(0.28.0)", Skills::KITTY),
            ("ghostty 1.4.0-arch2.1", Skills::GHOSTTY),
            ("ghostty 1.10.0", Skills::GHOSTTY),
            ("Rio 0.6.0", Skills::RIO),
        ] {
            assert_eq!(named(name), Some(its), "{name}");
        }
        for other in [
            "kitty(0.27.9)",
            "ghostty 1.3.1",
            "Rio 0.5.32",
            "WezTerm 20240203",
            "Konsole 26.12.0",
            "tmux 3.5a",
            "kitty",
            "kitty(x.y)",
            "ghostty",
        ] {
            assert_eq!(named(other), None, "{other}");
        }
        assert_eq!(skills(""), None);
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
        assert!(!Terminal::parse(b"\x1bP>|ghostty 1.4.0\x1b\\\x1b[?62;c").draws_large_letters());
        assert!(!Terminal::parse(b"\x1b[?62;c").draws_large_letters());
    }
}
