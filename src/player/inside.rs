//! Plays videos and sounds without another window. mpv works out the frames and plays the sound, and the terminal
//! gets each frame for a picture that is already on the page.
//!
//! For this, mpv believes that it draws in a Kitty of its own. It puts the pixels of a frame into shared memory and
//! writes a short command with the name of that. Ocelot only takes the name from there. Nothing else that mpv writes
//! gets any further, because a file could have commands for the terminal in its title.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::{End, Out, Size, State};
use crate::net::lock;
use crate::terminal::Frames;

/// Where programs share memory. It looks like a folder with files.
const SHARED: &str = "/dev/shm";
/// How the names start that Ocelot gives to frames. After that comes the number of its process.
const OWN_FRAMES: &str = "ocelot-video-";
/// The same for those that come from mpv.
const FRAMES: &str = "mpv-kitty-";
/// How many frames the terminal can have in front of it. If it does not keep up, others are left out.
const MOST_WAITING: usize = 2;
/// No command with the name of a frame is longer.
const LONGEST_COMMAND: usize = 1024;
/// How long a frame can wait there. The terminal does not take it any more after this.
const LONGEST_WAIT: Duration = Duration::from_secs(1);
/// How long mpv gets to end by itself.
const PATIENCE: Duration = Duration::from_secs(2);

/// How many frames have been passed on. Two videos can overlap when the user goes from one to the other.
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Something to play, for as long as this is there.
pub struct Inside {
    /// What mpv takes for its terminal.
    terminal: File,
    size: Size,
    control: UnixStream,
    stage: Arc<Mutex<Stage>>,
    child: Arc<Mutex<Child>>,
    news: UnboundedReceiver<News>,
    /// How many things it has been told to play after the first one.
    round: u64,
    /// Whether it fills its place because it almost does so anyway.
    is_filled: bool,
    pub state: State,
}

/// Where frames go.
struct Stage {
    out: Out,
    /// The number that the terminal has for the picture, while it can be seen, and how that gets new frames.
    picture: Option<(u32, Frames)>,
    size: Size,
    /// The frames that the terminal has been told about. It removes them once it has them.
    waiting: VecDeque<(PathBuf, Instant)>,
    /// Where mpv puts its frames. It should remove this itself, but that does not always happen.
    source: Option<PathBuf>,
}

/// What mpv says. Most of it is about what it was told to play in some round.
#[derive(Clone, PartialEq, Debug)]
enum News {
    Changed(u64, &'static str, Value),
    /// It could not play it.
    Failed(u64),
    Ended(End),
}

/// How many numbers there are for these in each round.
const WATCHES: u64 = 10;
/// What Ocelot wants to know about all the time.
const WATCHED: [&str; WATCHES as usize] = [
    "time-pos",
    "duration",
    "pause",
    "paused-for-cache",
    "eof-reached",
    "volume",
    "mute",
    "aid",
    "vid",
    "video-params/aspect",
];

impl Inside {
    /// Starts mpv with these arguments besides those that it needs to draw for Ocelot.
    pub fn start(
        program: &Path,
        arguments: impl IntoIterator<Item = OsString>,
        size: Size,
        out: Out,
    ) -> io::Result<Self> {
        clean_up();
        let (terminal, inner) = open_terminal(size)?;
        let (control, theirs) = UnixStream::pair()?;
        let mut command = Command::new(program);
        command
            .args(["--vo=kitty", "--vo-kitty-use-shm=yes", "--profile=sw-fast"])
            // The other library for this has many threads, which mostly wait for each other. That takes three times
            // as much of the processor.
            .arg("--sws-allow-zimg=no")
            // It only finds out how large that is if it uses the terminal. But there are no keys from there.
            .args(["--terminal=yes", "--really-quiet", "--input-terminal=no"])
            // Ocelot shows all of this itself, and scripts of the user would do so too.
            .args(["--no-osc", "--osd-level=0", "--load-scripts=no"])
            // The last frame stays, so that the user can go back from there.
            .args(["--keep-open=yes", "--idle=yes", "--audio-display=no"])
            .arg(format!("--input-ipc-client=fd://{}", theirs.as_raw_fd()))
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(inner)
            .stderr(Stdio::null());
        let theirs_number = theirs.as_raw_fd();
        // SAFETY: This only calls functions that are allowed between a fork and the new program.
        unsafe {
            command.pre_exec(move || settle(theirs_number));
        }
        let child = command.spawn()?;
        // Ocelot can only notice the end of mpv if nobody else has these. The command has the other one.
        drop((command, theirs));

        let child = Arc::new(Mutex::new(child));
        let stage = Arc::new(Mutex::new(Stage {
            out,
            picture: None,
            size,
            waiting: VecDeque::new(),
            source: None,
        }));
        let (sender, news) = mpsc::unbounded_channel();
        let (frames, for_frames) = (terminal.try_clone()?, stage.clone());
        thread::spawn(move || pass_frames_on(frames, &for_frames));
        let (reader, for_reader) = (control.try_clone()?, child.clone());
        thread::spawn(move || listen(reader, &for_reader, &sender));
        let mut this = Self {
            terminal,
            size,
            control,
            stage,
            child,
            news,
            round: 0,
            is_filled: false,
            state: State::default(),
        };
        // A program that does not listen must not stop Ocelot.
        this.control.set_write_timeout(Some(PATIENCE / 10))?;
        this.watch(true);
        Ok(this)
    }

    /// Wants to know how this round goes, or no longer.
    fn watch(&mut self, is_on: bool) {
        for (number, name) in (self.round * WATCHES + 1..).zip(WATCHED) {
            self.tell(&match is_on {
                true => json!(["observe_property", number, name]),
                false => json!(["unobserve_property", number]),
            });
        }
    }

    /// Plays something else, with these options.
    pub fn load(&mut self, address: &str, options: Vec<(&'static str, String)>) {
        self.watch(false);
        self.round += 1;
        self.is_filled = false;
        // These could still be like the user wanted them for the last one.
        self.pause(false);
        let usual = [("vid", "auto"), ("aid", "auto")];
        let usual = usual.map(|(name, value)| (name, value.to_owned()));
        let options: Map<_, _> = (usual.into_iter().chain(options))
            .map(|(name, value)| (name.to_owned(), Value::from(value)))
            .collect();
        let command = json!({
            "name": "loadfile", "url": address, "flags": "replace", "options": options,
        });
        self.send(&json!({ "command": command, "request_id": self.round }));
        self.state = State {
            volume: self.state.volume,
            is_muted: self.state.is_muted,
            ..State::default()
        };
        self.watch(true);
    }

    /// Stops what plays, and waits for something else to play.
    pub fn stop(&mut self) {
        self.show_in(None);
        self.tell(&json!(["stop"]));
    }

    /// Whether mpv is still there.
    pub fn is_running(&self) -> bool {
        matches!(lock(&self.child).try_wait(), Ok(None))
    }

    /// Has mpv do something, see its manual. If it cannot any more, it is about to end.
    fn tell(&mut self, command: &Value) {
        self.send(&json!({ "command": command }));
    }

    fn send(&mut self, line: &Value) {
        let _ = self.control.write_all(format!("{line}\n").as_bytes());
    }

    fn set(&mut self, name: &str, value: Value) {
        self.tell(&json!(["set_property", name, value]));
    }

    pub fn pause(&mut self, is_paused: bool) {
        self.state.is_paused = is_paused;
        self.set("pause", is_paused.into());
    }

    /// Goes forward by some seconds, or back.
    pub fn skip(&mut self, seconds: f64) {
        self.tell(&json!(["seek", seconds, "relative"]));
    }

    /// Goes to a part of all that there is, from 0 to 1.
    pub fn go_to(&mut self, part: f64) {
        self.tell(&json!(["seek", part * 100.0, "absolute-percent"]));
    }

    pub fn set_volume(&mut self, volume: f64) {
        self.state.volume = volume.clamp(0.0, 100.0);
        self.set("volume", self.state.volume.into());
    }

    pub fn mute(&mut self, is_muted: bool) {
        self.state.is_muted = is_muted;
        self.set("mute", is_muted.into());
    }

    /// Lets one hear something that was started without its sound, and see all of its picture.
    pub fn hear(&mut self) {
        self.set("aid", "auto".into());
        self.set("panscan", 0.0.into());
    }

    /// Cuts off a little at two sides if there would be black bars at the others otherwise. A place only has whole
    /// cells, so it is often a bit higher or wider than the page wants it to be.
    pub fn fill(&mut self) {
        const MOST: f64 = 1.2;
        let Some(ratio) = self.state.ratio.filter(|_| !self.is_filled) else {
            return;
        };
        let place = f64::from(self.size.0) / f64::from(self.size.1);
        if (1.0 / MOST..=MOST).contains(&(ratio / place)) {
            self.is_filled = true;
            self.set("panscan", 1.0.into());
        }
    }

    /// Whether mpv has to work out any frames. If not, there still is the sound.
    pub fn draw(&mut self, is_drawn: bool) {
        self.set("vid", if is_drawn { "auto" } else { "no" }.into());
    }

    /// Changes how many pixels the frames have. Those that are on their way in another size are left out.
    pub fn resize(&mut self, size: Size) {
        if self.size == size {
            return;
        }
        self.size = size;
        let mut stage = lock(&self.stage);
        // With another size, the picture has another number too.
        (stage.size, stage.picture) = (size, None);
        drop(stage);
        // If this fails, there are no frames to see, but the rest works.
        let _ = set_size(&self.terminal, size);
    }

    /// Decides which picture of the terminal gets the frames. It has to be there already, in the size of the frames.
    pub fn show_in(&self, picture: Option<(u32, Frames)>) {
        lock(&self.stage).picture = picture;
    }

    /// Tells the stand-in something that mpv would not know.
    #[cfg(test)]
    pub fn whisper(&mut self, text: &str) {
        let _ = self.control.write_all(format!("{text}\n").as_bytes());
    }

    /// Ends it, and waits until nothing is left of it. That is for when Ocelot ends too.
    pub fn finish(self) {
        let (child, stage) = (self.child.clone(), self.stage.clone());
        drop(self);
        clear_away(&child, &stage);
    }

    /// Waits until something is different, which is in the state then. Gives something only at the end.
    pub async fn news(&mut self) -> Option<End> {
        loop {
            match self.news.recv().await {
                // This is about something that plays no longer.
                Some(News::Changed(round, ..) | News::Failed(round)) if round != self.round => {}
                Some(News::Changed(_, name, value)) => {
                    change(&mut self.state, name, &value);
                    return None;
                }
                Some(News::Failed(_)) => return Some(End::Failed),
                Some(News::Ended(end)) => return Some(end),
                None => return Some(End::Closed),
            }
        }
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        // This tells mpv to end, and then it cleans up after itself.
        let _ = self.control.shutdown(Shutdown::Both);
        let mut stage = lock(&self.stage);
        stage.picture = None;
        for (frame, _) in stage.waiting.drain(..) {
            let _ = fs::remove_file(frame);
        }
        drop(stage);
        let (child, stage) = (self.child.clone(), self.stage.clone());
        thread::spawn(move || clear_away(&child, &stage));
    }
}

/// Waits until mpv has ended, and removes its last frame.
fn clear_away(child: &Mutex<Child>, stage: &Mutex<Stage>) {
    wait_for(child);
    if let Some(source) = lock(stage).source.take() {
        let _ = fs::remove_file(source);
    }
}

/// Waits for the end of a program that has been told to end, but not forever.
fn wait_for(child: &Mutex<Child>) -> End {
    let start = Instant::now();
    loop {
        let mut child = lock(child);
        match child.try_wait() {
            Ok(Some(status)) => return End::of(status.code()),
            Ok(None) if start.elapsed() < PATIENCE => {}
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return End::Closed;
            }
        }
        drop(child);
        thread::sleep(Duration::from_millis(10));
    }
}

/// Reads what mpv says until it ends.
fn listen(from: UnixStream, child: &Mutex<Child>, news: &UnboundedSender<News>) {
    let (mut last_second, mut round) = (None, 0);
    for line in BufReader::new(from).split(b'\n') {
        let Ok(line) = line else { break };
        let Some(said) = read(&line, &mut round) else {
            continue;
        };
        if let News::Changed(round, "time-pos", value) = &said {
            // This comes with each frame, but nobody looks at it that often.
            let second = value.as_f64().map(|time| (*round, time.floor()));
            if second.is_none() || std::mem::replace(&mut last_second, second) == second {
                continue;
            }
        }
        if news.send(said).is_err() {
            break;
        }
    }
    let _ = news.send(News::Ended(wait_for(child)));
}

/// Remembers something that mpv has said.
fn change(state: &mut State, name: &str, value: &Value) {
    let is_true = value.as_bool() == Some(true);
    match name {
        "time-pos" => state.time = value.as_f64().or(state.time),
        "duration" => state.length = value.as_f64().filter(|length| *length > 0.0),
        "pause" => state.is_paused = is_true,
        "paused-for-cache" => state.is_waiting = is_true,
        "eof-reached" => state.is_over = is_true,
        "volume" => state.volume = value.as_f64().unwrap_or(state.volume),
        "mute" => state.is_muted = is_true,
        // This is the number of a track, or no.
        "aid" => state.has_sound = value.is_number(),
        "video-params/aspect" => state.ratio = value.as_f64().or(state.ratio),
        "vid" if value.is_number() => state.has_picture = Some(true),
        // Ocelot also wants no frames when nobody can see them.
        "vid" if value.as_bool() == Some(false) => {
            state.has_picture.get_or_insert(false);
        }
        _ => {}
    }
}

/// What a line from mpv says about something that Ocelot wants to know. `round` is what it plays, which it also says.
fn read(line: &[u8], round: &mut u64) -> Option<News> {
    let mut line: Value = serde_json::from_slice(line).ok()?;
    let Some(event) = line.get("event") else {
        // This is the answer to something that Ocelot wants. Only what it should play has a number.
        *round = line.get("request_id")?.as_u64()?.max(*round);
        return None;
    };
    match event.as_str()? {
        "property-change" => {
            let number = line.get("id")?.as_u64()?.checked_sub(1)?;
            let name = WATCHED[usize::try_from(number % WATCHES).ok()?];
            let value = line.get_mut("data").map_or(Value::Null, Value::take);
            Some(News::Changed(number / WATCHES, name, value))
        }
        "end-file" if line.get("reason")? == "error" => Some(News::Failed(*round)),
        _ => None,
    }
}

/// A frame in shared memory.
#[derive(Clone, PartialEq, Debug)]
struct Frame {
    name: String,
    size: (u32, u32),
}

/// Finds the frames in what mpv writes to its terminal.
#[derive(Default)]
struct Scanner {
    /// The start of a command that has not ended yet.
    rest: Vec<u8>,
}

impl Scanner {
    fn read(&mut self, bytes: &[u8]) -> Vec<Frame> {
        const START: &[u8] = b"\x1b_G";
        const END: &[u8] = b"\x1b\\";
        let find = |text: &[u8], part: &[u8]| text.windows(part.len()).position(|it| it == part);
        self.rest.extend_from_slice(bytes);
        let mut frames = Vec::new();
        loop {
            let Some(start) = find(&self.rest, START) else {
                // The start of one can be at the end.
                let kept = self.rest.len().min(START.len() - 1);
                self.rest.drain(..self.rest.len() - kept);
                return frames;
            };
            self.rest.drain(..start);
            let Some(end) = find(&self.rest, END) else {
                if self.rest.len() > LONGEST_COMMAND {
                    self.rest.clear();
                }
                return frames;
            };
            let command = String::from_utf8_lossy(&self.rest[START.len()..end]);
            frames.extend(frame(&command));
            self.rest.drain(..end + END.len());
        }
    }
}

/// Reads a command like `a=T,t=s,f=24,s=640,v=360,C=1,q=2,m=1;` with a coded name after it.
fn frame(command: &str) -> Option<Frame> {
    let (keys, name) = command.split_once(';')?;
    let key = |wanted: &str| {
        let mut keys = keys.split(',').filter_map(|key| key.split_once('='));
        keys.find(|(name, _)| *name == wanted)
            .map(|(_, value)| value)
    };
    if (key("a"), key("t"), key("f")) != (Some("T"), Some("s"), Some("24")) {
        return None;
    }
    let name = String::from_utf8(BASE64.decode(name).ok()?).ok()?;
    let name = name.strip_prefix('/').unwrap_or(&name);
    let is_frame = |rest: &str| rest.chars().all(|c| c.is_ascii_alphanumeric());
    if !name.strip_prefix(FRAMES).is_some_and(is_frame) {
        return None;
    }
    Some(Frame {
        name: name.to_owned(),
        size: (key("s")?.parse().ok()?, key("v")?.parse().ok()?),
    })
}

/// Gives the terminal the frames that mpv makes, until that ends. This has a thread of its own, so that a video goes
/// on while Ocelot is busy with something else.
fn pass_frames_on(mut from: File, stage: &Mutex<Stage>) {
    let mut scanner = Scanner::default();
    let mut bytes = [0; 4096];
    // Reading fails once nobody has the other side any more.
    while let Ok(count @ 1..) = from.read(&mut bytes) {
        for frame in scanner.read(&bytes[..count]) {
            lock(stage).pass_on(&frame);
        }
    }
}

impl Stage {
    fn pass_on(&mut self, frame: &Frame) {
        let path = Path::new(SHARED).join(&frame.name);
        // It has another one for each video.
        let old = self.source.replace(path.clone());
        if let Some(old) = old.filter(|old| *old != path) {
            let _ = fs::remove_file(old);
        }
        let (width, height) = frame.size;
        let weight = u64::from(width) * u64::from(height) * 3;
        let has_size = (width, height) == (self.size.0.into(), self.size.1.into());
        let is_whole = || fs::metadata(&path).is_ok_and(|file| file.len() == weight);
        self.waiting.retain(|(frame, start)| {
            let is_late = start.elapsed() > LONGEST_WAIT;
            if is_late {
                let _ = fs::remove_file(frame);
            }
            !is_late && frame.exists()
        });
        let Some((picture, frames)) = self
            .picture
            .filter(|_| has_size && self.waiting.len() < MOST_WAITING && is_whole())
        else {
            // Otherwise mpv would write the next one over it.
            let _ = fs::remove_file(path);
            return;
        };
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{OWN_FRAMES}{}-{count}", std::process::id());
        let own = Path::new(SHARED).join(&name);
        // It needs another name, because mpv uses the same one for all.
        if fs::rename(&path, &own).is_err() {
            return;
        }
        self.waiting.push_back((own, Instant::now()));
        let name = BASE64.encode(format!("/{name}"));
        let how = match frames {
            // The hint says that it is not worth keeping.
            Frames::Change => "a=f,r=1,N=1",
            Frames::Replace => "a=t",
        };
        (self.out)(&format!(
            "\x1b_G{how},q=2,i={picture},f=24,t=s,s={width},v={height};{name}\x1b\\"
        ));
    }
}

/// Something in shared memory that is there for as long as this, unless the terminal takes it.
pub struct Shared {
    name: String,
}

impl Shared {
    /// How the terminal gets to know its name.
    pub fn code(&self) -> String {
        BASE64.encode(format!("/{}", self.name))
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = fs::remove_file(Path::new(SHARED).join(&self.name));
    }
}

/// Puts something small into shared memory.
pub fn share(bytes: &[u8]) -> Option<Shared> {
    let shared = Shared {
        name: format!("{OWN_FRAMES}{}-test", std::process::id()),
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(Path::new(SHARED).join(&shared.name))
        .ok()?;
    file.write_all(bytes).ok()?;
    Some(shared)
}

/// Removes the frames of another Ocelot that has crashed.
fn clean_up() {
    let files = fs::read_dir(SHARED).into_iter().flatten().flatten();
    for file in files {
        let name = file.file_name();
        let process = (name.to_str())
            .and_then(|name| name.strip_prefix(OWN_FRAMES)?.split('-').next())
            .and_then(|process| process.parse::<u32>().ok());
        if process.is_some_and(|process| !Path::new(&format!("/proc/{process}")).exists()) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Opens a terminal that nobody sees: the side of Ocelot, and the one for a program.
fn open_terminal(size: Size) -> io::Result<(File, File)> {
    // SAFETY: This does not take any pointers.
    let number = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if number < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Nobody else has this one yet.
    let outer = unsafe { File::from_raw_fd(number) };
    let mut index: libc::c_uint = 0;
    let unlocked: libc::c_int = 0;
    // SAFETY: Both calls get a pointer to a number of the size that they want.
    let is_ready = unsafe {
        libc::ioctl(number, libc::TIOCSPTLCK, &raw const unlocked) == 0
            && libc::ioctl(number, libc::TIOCGPTN, &raw mut index) == 0
    };
    if !is_ready {
        return Err(io::Error::last_os_error());
    }
    set_size(&outer, size)?;
    let inner = OpenOptions::new()
        .read(true)
        .write(true)
        // It must not become the terminal of Ocelot.
        .custom_flags(libc::O_NOCTTY)
        .open(format!("/dev/pts/{index}"))?;
    Ok((outer, inner))
}

/// Tells the program in a terminal how large that is. Only the pixels matter here.
fn set_size(terminal: &File, (width, height): Size) -> io::Result<()> {
    let size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: width,
        ws_ypixel: height,
    };
    // SAFETY: The pointer is valid during the call.
    match unsafe { libc::ioctl(terminal.as_raw_fd(), libc::TIOCSWINSZ, &raw const size) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Prepares the process that becomes mpv. It gets the terminal at its output as its own. Without that, it would find
/// the one of the user and change how that works.
fn settle(control: RawFd) -> io::Result<()> {
    // SAFETY: These calls only take numbers, and they are allowed between a fork and the new program.
    let is_settled = unsafe {
        libc::setsid() >= 0
            && libc::ioctl(libc::STDOUT_FILENO, libc::TIOCSCTTY, 0) == 0
            // The control tells it when to end, and then it cleans up. This would end it at once.
            && libc::signal(libc::SIGHUP, libc::SIG_IGN) != libc::SIG_ERR
            && libc::fcntl(control, libc::F_SETFD, 0) == 0
    };
    match is_settled {
        true => Ok(()),
        false => Err(io::Error::last_os_error()),
    }
}

#[cfg(test)]
mod tests;
