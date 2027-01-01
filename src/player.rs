//! Plays videos and sounds in mpv, which has everything that a terminal lacks for them. It opens a window for that, or
//! it only makes the frames and Ocelot shows them, see `inside.rs`.

#[cfg(target_os = "linux")]
mod inside;
#[cfg(not(target_os = "linux"))]
#[path = "player/nowhere.rs"]
mod inside;

use std::ffi::OsString;
#[cfg(test)]
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use url::Url;

use crate::downloads::name_in;
use crate::external::Programs;
#[cfg(test)]
use crate::files::Temp;
use crate::net::USER_AGENT;
use crate::proxy;
use crate::reach::is_local;
use crate::screen::shorten_middle;
use crate::storage::site_name;

pub use inside::{Inside, share};

const PROGRAM: &str = "mpv";
/// With this, mpv can get the videos of many sites that only their own scripts know how to find.
const FINDER: &str = "yt-dlp";
/// Sites have videos in some heights only. With less than this, there may be none at all.
const LEAST_HEIGHT: u16 = 360;

/// What mpv should play.
#[derive(Clone, PartialEq, Debug)]
pub struct Video {
    pub url: Url,
    /// What the server learns about where the user came from.
    pub referer: Option<String>,
    /// Whether this is a page with a video somewhere.
    pub is_page: bool,
    /// Whether the page wants it to start again each time that it is over.
    pub loops: bool,
    /// Whether it fills its place on the page, even if that cuts off something at the sides.
    pub fills: bool,
    /// All versions of it that the page has, with their heights in pixels, if there are several. The lowest one comes
    /// first.
    pub versions: Vec<(u32, Url)>,
}

impl Video {
    /// Something that there is only one version of.
    pub fn new(url: Url, referer: Option<String>) -> Self {
        Self {
            url,
            referer,
            is_page: false,
            loops: false,
            fills: false,
            versions: Vec::new(),
        }
    }

    /// The version to play in a place with this height, which is the smallest one that fills it. A little less does not
    /// make a difference that anybody could see.
    pub fn version(&self, height: u16) -> Cue {
        let needed = u32::from(height) * 9 / 10;
        let found = self.versions.iter().find(|(height, _)| *height >= needed);
        let found = found.or(self.versions.last());
        Cue {
            url: found.map_or(&self.url, |(_, url)| url).clone(),
            height: found.map(|(height, _)| *height),
            start: None,
            is_clip: false,
        }
    }

    /// What to call it, such as `cat.mp4`.
    pub fn name(&self) -> String {
        const LONGEST: usize = 40;
        let name = name_in(&self.url).unwrap_or_else(|| site_name(&self.url));
        shorten_middle(&name, LONGEST)
    }

    /// What to say if this cannot be played.
    pub fn problem(&self) -> String {
        if self.is_page {
            format!("{PROGRAM} found nothing to play on this page")
        } else {
            format!("{PROGRAM} could not play {}", self.name())
        }
    }
}

/// Which version of a video to play, and how.
#[derive(Clone, PartialEq, Debug)]
pub struct Cue {
    pub url: Url,
    /// How high it is in pixels, if the page says so.
    pub height: Option<u32>,
    /// Where to start, in seconds. Nothing for the beginning.
    pub start: Option<f64>,
    /// Whether there is nothing to hear, and it is not worth much of the network.
    pub is_clip: bool,
}

/// What mpv needs to play something: options for this one, and its address.
struct Order {
    options: Vec<(&'static str, String)>,
    address: String,
}

/// Writes to the terminal, from any thread.
pub type Out = Arc<dyn Fn(&str) + Send + Sync>;

/// How many pixels the picture of a video has, across and down.
pub type Size = (u16, u16);

/// What mpv says about something that it plays for Ocelot.
#[derive(Clone, PartialEq, Debug)]
pub struct State {
    /// How far it is, in seconds. Nothing until it has started.
    pub time: Option<f64>,
    /// How long all of it takes, if that is known.
    pub length: Option<f64>,
    pub is_paused: bool,
    /// Whether it has to wait for the server.
    pub is_waiting: bool,
    pub is_over: bool,
    /// In percent.
    pub volume: f64,
    pub is_muted: bool,
    /// Whether there is anything to hear. One can only know that after it has started.
    pub has_sound: bool,
    /// Whether there is anything to see. Nothing until that is known.
    pub has_picture: Option<bool>,
    /// How many times as wide as high the picture is, once that is known.
    pub ratio: Option<f64>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            time: None,
            length: None,
            is_paused: false,
            is_waiting: false,
            is_over: false,
            volume: 100.0,
            is_muted: false,
            has_sound: true,
            has_picture: None,
            ratio: None,
        }
    }
}

/// Why something does not play any longer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    /// The user has closed it, or something has stopped it.
    Closed,
    /// It could not be played.
    Failed,
}

impl End {
    /// Reads what mpv has said when it ended.
    fn of(code: Option<i32>) -> Self {
        match code {
            Some(1 | 2) => Self::Failed,
            _ => Self::Closed,
        }
    }
}

pub struct Player {
    programs: Programs,
    /// What has gone wrong since mpv has started.
    problems: (UnboundedSender<String>, UnboundedReceiver<String>),
}

impl Player {
    pub fn new(programs: Programs) -> Self {
        Self {
            programs,
            problems: mpsc::unbounded_channel(),
        }
    }

    /// Whether it is worth handing over a page, because mpv may find the video in there.
    pub fn can_search(&self) -> bool {
        self.programs.find(FINDER).is_some()
    }

    /// Opens a window that plays something, from the start or from a time in seconds. It stays when Ocelot quits.
    pub fn play(&self, video: &Video, start: Option<f64>) -> Result<(), String> {
        let program = self.program()?;
        if !self.programs.has_desktop {
            // It could take over the whole screen here.
            return Err("Playing videos needs a desktop with windows".into());
        }
        let mut command = Command::new(program);
        let cue = Cue {
            start,
            ..video.version(u16::MAX)
        };
        command
            // The window is also there for sounds, so that the user can stop them.
            .args(["--no-terminal", "--force-window=immediate"])
            .args(order(video, &cue)?.arguments())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(cannot_run)?;
        let problem = video.problem();
        let problems = self.problems.0.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().and_then(|status| status.code());
            if End::of(code) == End::Failed {
                let _ = problems.send(problem);
            }
        });
        Ok(())
    }

    /// Plays something without a window, until what this gives is dropped. The frames have this size at first, and
    /// never need to be higher.
    pub fn play_inside(
        &self,
        video: &Video,
        cue: &Cue,
        size: Size,
        out: Out,
    ) -> Result<Inside, String> {
        let arguments = order_inside(video, cue, size)?.first_arguments();
        Inside::start(&self.program()?, arguments, size, out).map_err(cannot_run)
    }

    /// Has a player go on with something else.
    pub fn go_on(
        &self,
        inside: &mut Inside,
        video: &Video,
        cue: &Cue,
        size: Size,
    ) -> Result<(), String> {
        let Order { options, address } = order_inside(video, cue, size)?;
        inside.resize(size);
        inside.load(&address, options);
        Ok(())
    }

    fn program(&self) -> Result<PathBuf, String> {
        let program = self.programs.find(PROGRAM);
        program.ok_or_else(|| "Playing videos needs mpv".into())
    }

    /// Waits until something could not be played.
    pub async fn problem(&mut self) -> String {
        match self.problems.1.recv().await {
            Some(problem) => problem,
            None => std::future::pending().await,
        }
    }
}

fn cannot_run(error: io::Error) -> String {
    format!("Could not run {PROGRAM}: {error}")
}

/// What to play without a window, in frames of this size.
fn order_inside(video: &Video, cue: &Cue, size: Size) -> Result<Order, String> {
    /// Videos in several parts have versions of their own. This is enough for a small place, in bits each second.
    const CLIP_RATE: u32 = 2_000_000;
    /// With these heights, the graphics card saves a third of the work. Smaller ones would only start later, and
    /// larger ones would lose frames on their way back from there.
    const HARD: std::ops::Range<u32> = 721..2160;
    /// Each thread of mpv has to get a frame before the first one can be seen, and mpv has as many threads as the
    /// computer. For videos that are not higher than this, a few are fast enough.
    const LIGHT: u32 = 1080;
    const THREADS: u32 = 4;
    /// How much mpv loads before it goes on if the network was too slow, in seconds.
    const CLIP_WAIT: f64 = 0.3;
    let mut order = order(video, cue)?;
    if video.is_page {
        // More than this could not be seen, but would have to be loaded.
        let most = format!("[height<=?{}]", size.1.max(LEAST_HEIGHT));
        let format = format!("bestvideo{most}+bestaudio/best{most}/best");
        order.options.push(("ytdl-format", format));
    }
    if cue.height.is_some_and(|height| HARD.contains(&height)) {
        order.options.push(("hwdec", "auto-copy".into()));
    }
    if cue.is_clip || cue.height.is_some_and(|height| height <= LIGHT) {
        order.options.push(("vd-lavc-threads", THREADS.to_string()));
    }
    if cue.is_clip {
        order.options.push(("aid", "no".into()));
        order
            .options
            .push(("cache-pause-wait", CLIP_WAIT.to_string()));
        if video.fills {
            order.options.push(("panscan", "1.0".into()));
        }
        order.options.push(("hls-bitrate", CLIP_RATE.to_string()));
    }
    Ok(order)
}

/// What to play, and how to get it.
fn order(video: &Video, cue: &Cue) -> Result<Order, String> {
    let proxy = match is_local(&cue.url) {
        true => None,
        false => proxy::for_player()?,
    };
    let mut options = Vec::new();
    options.extend(cue.start.map(|start| ("start", format!("{start:.1}"))));
    options.extend(proxy.map(|proxy| ("http-proxy", proxy.to_string())));
    if video.loops {
        options.push(("loop-file", "inf".into()));
    }
    let address = match video.is_page {
        true => format!("ytdl://{}", cue.url),
        false => {
            options.push(("user-agent", USER_AGENT.to_owned()));
            options.extend(video.referer.clone().map(|referer| ("referrer", referer)));
            cue.url.to_string()
        }
    };
    Ok(Order { options, address })
}

impl Order {
    /// The same for the start of mpv. Nothing can come after these.
    fn arguments(self) -> Vec<OsString> {
        let mut all = self.options();
        all.extend(["--".into(), self.address.into()]);
        all
    }

    /// The same for an mpv that plays something else after this, which these options do not count for.
    fn first_arguments(self) -> Vec<OsString> {
        let mut all = self.options();
        all.insert(0, "--{".into());
        // This starts with a scheme, so mpv cannot take it for an option.
        all.extend([self.address.into(), "--}".into()]);
        all
    }

    fn options(&self) -> Vec<OsString> {
        let options = self.options.iter();
        let options = options.map(|(name, value)| format!("--{name}={value}").into());
        options.collect()
    }
}

/// A player that only writes down what it is told to play.
#[cfg(test)]
pub struct StandIn {
    dir: Temp,
}

#[cfg(test)]
impl StandIn {
    pub fn new(name: &str) -> Self {
        let dir = Temp::new(name);
        fs::create_dir_all(&dir.0).unwrap();
        let stand_in = Self { dir };
        // Nothing may write to a program while a test starts it, so this is always the same file.
        stand_in.install(PROGRAM);
        stand_in
    }

    pub fn install(&self, program: &str) {
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/src/player/stand-in");
        std::os::unix::fs::symlink(source, self.dir.0.join(program)).unwrap();
    }

    pub fn player(&self) -> Player {
        Player::new(self.programs())
    }

    pub fn programs(&self) -> Programs {
        Programs::new(vec!["/nowhere".into(), self.dir.0.clone()], true)
    }

    /// Makes it end with a code.
    pub fn fail(&self, code: i32) {
        fs::write(self.dir.0.join("code"), code.to_string()).unwrap();
    }

    /// Makes it do something, with the words that it knows.
    pub fn act(&self, script: &str) {
        fs::write(self.dir.0.join("act"), script).unwrap();
    }

    /// Waits until it has been started, and gives its arguments.
    pub fn told(&self) -> Vec<String> {
        let file = self.dir.0.join("told");
        for _ in 0..500 {
            if let Ok(text) = fs::read_to_string(&file) {
                fs::remove_file(&file).unwrap();
                return text.lines().map(str::to_owned).collect();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("nothing was played");
    }

    /// Waits until Ocelot has told it to do something while it plays. Gives everything that it was told until then.
    pub fn hears(&self, wanted: &str) -> String {
        let mut heard = String::new();
        for _ in 0..500 {
            heard = fs::read_to_string(self.dir.0.join("heard")).unwrap_or_default();
            if heard.contains(wanted) {
                return heard;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{wanted} is not in {heard}");
    }

    /// Waits until Ocelot has taken this many frames from it, or has thrown them away.
    pub fn waits_for_frames(&self, count: usize) {
        for _ in 0..1000 {
            let taken = fs::read_to_string(self.dir.0.join("taken")).unwrap_or_default();
            if taken.lines().count() >= count {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Ocelot has not taken {count} frames");
    }

    /// What it has been told to play.
    pub fn played(&self) -> String {
        self.told().pop().unwrap()
    }

    /// Whether it has been started since the last time that somebody looked.
    pub fn is_started(&self) -> bool {
        std::thread::sleep(Duration::from_millis(100));
        self.dir.0.join("told").exists()
    }
}
