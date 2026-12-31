//! Plays videos and sounds in mpv, which has everything that a terminal lacks for them.

#[cfg(test)]
use std::fs;
use std::process::{Command, Stdio};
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

const PROGRAM: &str = "mpv";
/// With this, mpv can get the videos of many sites that only their own scripts know how to find.
const FINDER: &str = "yt-dlp";

/// What mpv should play.
#[derive(Clone, PartialEq, Debug)]
pub struct Video {
    pub url: Url,
    /// What the server learns about where the user came from.
    pub referer: Option<String>,
    /// Whether this is a page with a video somewhere.
    pub is_page: bool,
}

impl Video {
    /// What to call it, such as `cat.mp4`.
    pub fn name(&self) -> String {
        const LONGEST: usize = 40;
        let name = name_in(&self.url).unwrap_or_else(|| site_name(&self.url));
        shorten_middle(&name, LONGEST)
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

    /// Opens a window that plays something. It stays when Ocelot quits.
    pub fn play(&self, video: &Video) -> Result<(), String> {
        let program = self
            .programs
            .find(PROGRAM)
            .ok_or("Playing videos needs mpv")?;
        if !self.programs.has_desktop {
            // It could take over the whole screen here.
            return Err("Playing videos needs a desktop with windows".into());
        }
        let proxy = match is_local(&video.url) {
            true => None,
            false => proxy::for_player()?,
        };
        let mut command = Command::new(program);
        if let Some(proxy) = proxy {
            command.arg(format!("--http-proxy={proxy}"));
        }
        // The window is also there for sounds, so that the user can stop them.
        command.args(["--no-terminal", "--force-window=immediate"]);
        if video.is_page {
            command.arg("--").arg(format!("ytdl://{}", video.url));
        } else {
            command.arg(format!("--user-agent={USER_AGENT}"));
            if let Some(referer) = &video.referer {
                command.arg(format!("--referrer={referer}"));
            }
            command.arg("--").arg(video.url.as_str());
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not run {PROGRAM}: {error}"))?;
        let problem = if video.is_page {
            format!("{PROGRAM} found nothing to play on this page")
        } else {
            format!("{PROGRAM} could not play {}", video.name())
        };
        let problems = self.problems.0.clone();
        std::thread::spawn(move || {
            // Others say that the user has closed it, or that something has stopped it.
            const FAILED: [i32; 2] = [1, 2];
            let code = child.wait().ok().and_then(|status| status.code());
            if code.is_some_and(|code| FAILED.contains(&code)) {
                let _ = problems.send(problem);
            }
        });
        Ok(())
    }

    /// Waits until something could not be played.
    pub async fn problem(&mut self) -> String {
        match self.problems.1.recv().await {
            Some(problem) => problem,
            None => std::future::pending().await,
        }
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
