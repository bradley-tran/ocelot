//! Plays videos on pages, with a stand-in for mpv and without a terminal.

use std::sync::Mutex;

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use tokio::runtime::Runtime;
use tokio::time::timeout;

use super::*;
use crate::cell_font::is_mark;
use crate::player::StandIn;
use crate::terminal::Skills;
use crate::viewer::frame_tests::{is_quiet, serve_pages};
use crate::viewer::live_tests::Session;
use crate::viewer::tests::{arrive, page, press_key, show, viewer};

/// A video of 20 columns and 5 rows, with a line of text above it and many below.
const PAGE: &str =
    "<style>* { margin: 0 } video { display: block; width: 160px; height: 80px }</style>
    <p>Above</p><video src=/cat.mp4></video><p>Below</p><div style='height:800px'>Rest</div>";
/// How the stand-in says that it has started, with a picture and a sound.
const STARTS: &str = "say 9 1; say 8 1; say 2 100.0; say 1 0.0;";

struct Theater {
    session: Session,
    stand_in: StandIn,
    /// The frames that the terminal has been told about.
    frames: Arc<Mutex<Vec<String>>>,
    /// Everything else that it has been told apart from what is on screen.
    commands: String,
}

impl Theater {
    /// A browser of 80x10 cells with a page, where a cell has 2x4 pixels. The stand-in does what `act` says.
    fn open(name: &str, html: &str, act: &str) -> Self {
        let mut this = Self::empty(name, act, viewer());
        show(&mut this.session.viewer, "https://a.test/one", html);
        this
    }

    /// The same with a page of a server, with or without its scripts.
    fn visit(name: &str, server: Url, has_scripts: bool, act: &str) -> Self {
        let mut this = Self::empty(name, act, Session::empty().viewer);
        match has_scripts {
            true => this.session.go(&server),
            false => this.session.viewer.open(server),
        }
        this.session.until("the page", is_quiet);
        this
    }

    fn empty(name: &str, act: &str, mut viewer: Viewer) -> Self {
        let stand_in = StandIn::new(&format!("playing-{name}"));
        stand_in.act(act);
        viewer.player = stand_in.player();
        viewer.plays_inside = true;
        viewer.gallery.open_with((2, 4), Skills::KITTY);
        let frames: Arc<Mutex<Vec<String>>> = Arc::default();
        let writer = frames.clone();
        viewer.out = Arc::new(move |text| lock(&writer).push(text.to_owned()));
        let runtime = Runtime::new().unwrap();
        Self {
            session: Session { runtime, viewer },
            stand_in,
            frames,
            commands: String::new(),
        }
    }

    /// The same after the user has pressed `v` and the video has started.
    fn play(name: &str, html: &str, act: &str) -> Self {
        let mut this = Self::open(name, html, &format!("{STARTS}{act}"));
        this.press("v");
        this.until("the start", |viewer| state(viewer).time.is_some());
        this
    }

    fn press(&mut self, keys: &str) {
        self.session.press(keys);
    }

    /// Draws the screen, and gives its rows. Each cell of a video is a `#`.
    fn screen(&mut self) -> Vec<String> {
        self.session.viewer.tend_clip();
        self.session.viewer.tend_show();
        let hung = self.session.viewer.hang_pictures();
        let frame = self.session.viewer.frame_with(&hung);
        self.commands += &self.session.viewer.gallery.take_news();
        self.commands += &self.session.viewer.direct_show();
        rows(&frame)
    }

    /// Lets the browser run until something is true.
    fn until(&mut self, what: &str, is_true: impl Fn(&Viewer) -> bool) {
        let start = Instant::now();
        while !is_true(&self.session.viewer) {
            let passed = start.elapsed();
            assert!(passed < Duration::from_secs(8), "{what} did not happen");
            self.screen();
            let Session { runtime, viewer } = &mut self.session;
            let news = show_news(viewer.show.as_mut());
            let news = async { timeout(Duration::from_millis(20), news).await };
            if let Ok(end) = runtime.block_on(news) {
                viewer.follow_show(end);
            }
        }
    }

    fn cells(&mut self) -> usize {
        let rows = self.screen();
        rows.iter()
            .flat_map(|row| row.chars())
            .filter(|c| *c == '#')
            .count()
    }

    fn status(&mut self) -> String {
        self.screen().pop().unwrap()
    }

    fn click(&mut self, row: usize, col: usize) {
        let button = MouseButton::Left;
        for kind in [MouseEventKind::Down(button), MouseEventKind::Up(button)] {
            let event = MouseEvent {
                kind,
                column: col as u16,
                row: row as u16,
                modifiers: KeyModifiers::NONE,
            };
            assert_eq!(
                self.session.viewer.event(Event::Mouse(event)),
                Flow::Continue
            );
        }
    }
}

impl Drop for Theater {
    fn drop(&mut self) {
        // Otherwise the stand-in could still be there after the last test.
        self.session.viewer.finish_show();
    }
}

fn state(viewer: &Viewer) -> State {
    viewer.show.as_ref().expect("nothing plays").state().clone()
}

fn has_keys(viewer: &Viewer) -> bool {
    matches!(viewer.mode, Mode::Play)
}

fn rows(frame: &str) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut parts = frame.split('\x1b');
    rows[0].push_str(parts.next().unwrap());
    for part in parts {
        let rest = match part.strip_prefix('[') {
            Some(command) => {
                let end = command.find(|c: char| c.is_ascii_alphabetic()).unwrap();
                if command.as_bytes()[end] == b'H' {
                    rows.push(String::new());
                }
                &command[end + 1..]
            }
            // The end of a command for pictures. These have no text.
            None => part.strip_prefix('\\').unwrap_or_default(),
        };
        let letters = rest.chars().filter(|c| !is_mark(*c));
        let letters = letters.map(|c| if c == '\u{10EEEE}' { '#' } else { c });
        rows.last_mut().unwrap().extend(letters);
    }
    // Nothing comes before the first row.
    rows.remove(0);
    rows
}

#[test]
fn a_video_plays_in_its_place() {
    let act = "frame 40 20; hear nothing";
    let mut theater = Theater::play("place", PAGE, act);
    let rows = theater.screen();
    assert!(rows[0].starts_with("Above"), "{rows:#?}");
    for row in &rows[1..6] {
        assert!(row.starts_with(&"#".repeat(20)), "{rows:#?}");
        assert_eq!(row.matches('#').count(), 20);
    }
    assert!(rows[6].starts_with("Below"));
    // The terminal has a black picture with 20x5 cells of 2x4 pixels.
    let wanted = "a=T,U=1,q=2,f=24,o=z,i=1,s=40,v=20,c=20,r=5,m=0;";
    assert!(theater.commands.contains(wanted), "{}", theater.commands);
    // It scrolls with the page.
    theater.press("jjj");
    let rows = theater.screen();
    assert!(
        rows[2].starts_with('#') && rows[3].starts_with("Below"),
        "{rows:#?}"
    );
    theater.press("x");
    assert!(theater.session.viewer.show.is_none() && !has_keys(&theater.session.viewer));
    assert_eq!(theater.cells(), 0);
    assert!(theater.commands.contains("\x1b_Ga=d,d=I,q=2,i=1\x1b\\"));
    theater.press("g");
    assert!(theater.screen().concat().contains("▶ Video"));
}

#[test]
fn the_terminal_gets_the_frames() {
    // The first frame can come before the page has made room.
    let act = "for i in {1..60}; do frame 40 20; sleep 0.05; done";
    let mut theater = Theater::play("frames", PAGE, act);
    let frames = theater.frames.clone();
    theater.until("a frame", |_| !lock(&frames).is_empty());
    let first = lock(&frames)[0].clone();
    assert!(
        first.starts_with("\x1b_Ga=f,r=1,N=1,q=2,i=1,f=24,t=s,s=40,v=20;"),
        "{first}"
    );
}

#[test]
fn the_player_has_keys_of_its_own() {
    let mut theater = Theater::play("keys", PAGE, "");
    assert!(has_keys(&theater.session.viewer));
    theater.press(" ");
    theater.stand_in.hears(r#"["set_property","pause",true]"#);
    assert!(theater.status().contains("❚❚ 0:00 / 1:40"));
    theater.press(" ");
    theater.stand_in.hears(r#"["set_property","pause",false]"#);
    for (key, order) in [
        (KeyCode::Right, r#"["seek",5.0,"relative"]"#),
        (KeyCode::Left, r#"["seek",-5.0,"relative"]"#),
        (KeyCode::Down, r#"["set_property","volume",95.0]"#),
        (KeyCode::Up, r#"["set_property","volume",100.0]"#),
        (KeyCode::Char('m'), r#"["set_property","mute",true]"#),
    ] {
        press_key(&mut theater.session.viewer, key);
        theater.stand_in.hears(order);
    }
    assert!(theater.status().contains(" Muted "));
    // Others do what they always do, and the player gets the next one.
    theater.press("j");
    assert_eq!(theater.session.viewer.top(), 1);
    assert!(has_keys(&theater.session.viewer));
    // The page gets the keys back, and the video goes on.
    theater.press("\x1b");
    assert!(!has_keys(&theater.session.viewer));
    assert!(theater.status().contains(" ▶ 0:00 / 1:40 "));
    theater.press(" ");
    assert_eq!(theater.session.viewer.top(), 8);
    assert!(!state(&theater.session.viewer).is_paused);
    theater.press("gv");
    assert!(has_keys(&theater.session.viewer));
    // It is still the same one.
    theater.stand_in.told();
    assert!(!theater.stand_in.is_started());
    // Something else that needs the keys ends this.
    theater.press("/");
    assert!(matches!(theater.session.viewer.mode, Mode::Find { .. }));
}

#[test]
fn the_status_bar_says_how_far_it_is() {
    let mut theater = Theater::open(
        "status",
        PAGE,
        &format!("hear go; {STARTS}say 1 25.2; hear nothing"),
    );
    theater.press("v");
    let status = theater.status();
    assert!(status.starts_with(" Loading cat.mp4 "), "{status}");
    assert_eq!(width(&status), 80);
    theater.session.viewer.resize(120, 10);
    theater.session.viewer.fit_page();
    theater
        .session
        .viewer
        .show
        .as_mut()
        .unwrap()
        .inside
        .whisper("go");
    theater.until("the time", |viewer| state(viewer).time == Some(25.2));
    let status = theater.status();
    assert!(status.starts_with(" ▶ 0:25 / 1:40  cat.mp4  ━"), "{status}");
    assert!(status.contains("(space: pause, f: whole screen, w: window, x: end, Esc: page)"));
    assert!(status.ends_with(" Volume 100% "));
    assert_eq!(width(&status), 120);
    // The bar stands for all of the time, and a click on it goes there.
    let start = width(&status[..status.find('━').unwrap()]);
    let bar = |c| status.chars().filter(|it| *it == c).count();
    let (done, left) = (bar('━'), bar('─'));
    assert_eq!(done, (done + left) / 4, "{status}");
    theater.click(9, start + (done + left) / 2);
    theater.stand_in.hears(r#","absolute-percent"]"#);
    // The names of keys can be clicked as well.
    let place = width(&status[..status.find("x: end").unwrap()]);
    theater.click(9, place);
    assert!(theater.session.viewer.show.is_none());
}

#[test]
fn narrow_windows_say_less() {
    let mut theater = Theater::play("narrow", PAGE, "");
    for cols in [200, 80, 50, 30, 12, 1] {
        theater.session.viewer.resize(cols, 10);
        theater.session.viewer.fit_page();
        let status = theater.status();
        assert_eq!(width(&status), usize::from(cols), "{status}");
    }
}

#[test]
fn a_video_out_of_sight_only_has_its_sound() {
    let mut theater = Theater::play("rest", PAGE, "");
    theater.press("G");
    assert_eq!(theater.cells(), 0);
    let rests = |viewer: &Viewer| viewer.show.as_ref().unwrap().rest.is_some();
    // A short look at something else changes nothing.
    assert!(!rests(&theater.session.viewer));
    theater.until("the rest", rests);
    theater.stand_in.hears(r#"["set_property","vid","no"]"#);
    assert!(!state(&theater.session.viewer).is_paused);
    theater.press("g");
    assert_eq!(theater.cells(), 100);
    assert!(!rests(&theater.session.viewer));
    theater.stand_in.hears(r#"["set_property","vid","auto"]"#);
}

#[test]
fn a_silent_video_waits_out_of_sight() {
    let mut theater = Theater::play("silent", PAGE, "say 8 false; hear pause");
    theater.until("the silence", |viewer| !state(viewer).has_sound);
    theater.press("G");
    theater.until("the pause", |viewer| state(viewer).is_paused);
    theater.press("g");
    theater.screen();
    assert!(!state(&theater.session.viewer).is_paused);
    // If the user has stopped it, it does not go on by itself.
    theater.press(" G");
    std::thread::sleep(REST);
    theater.screen();
    theater.press("g");
    theater.screen();
    assert!(state(&theater.session.viewer).is_paused);
}

#[test]
fn a_video_can_fill_the_screen() {
    let mut theater = Theater::play("whole", PAGE, "");
    assert_eq!(theater.cells(), 100);
    theater.press("f");
    let rows = theater.screen();
    assert_eq!(rows.len(), 10);
    assert!(
        rows[..9].iter().all(|row| *row == "#".repeat(80)),
        "{rows:#?}"
    );
    assert!(rows[9].contains("▶ 0:00"));
    assert!(theater.commands.contains("s=160,v=36,c=80,r=9,"));
    // The terminal forgets the small one.
    assert!(theater.commands.contains("a=d,d=I,q=2,i=1"));
    theater.press("f");
    assert_eq!(theater.cells(), 100);
    // The page comes back with its keys.
    theater.press("f\x1b");
    assert_eq!(theater.cells(), 100);
    assert!(!has_keys(&theater.session.viewer));
}

#[test]
fn a_video_without_a_place_fills_the_screen() {
    let html = "<p>Text</p><a href=/dog.webm>Dog</a>";
    let mut theater = Theater::open("link", html, &format!("hear go; {STARTS} hear nothing"));
    theater.press("v");
    // One can read the page until the video starts.
    assert_eq!(theater.cells(), 0);
    theater
        .session
        .viewer
        .show
        .as_mut()
        .unwrap()
        .inside
        .whisper("go");
    theater.until("the start", |viewer| state(viewer).time.is_some());
    assert_eq!(theater.cells(), 720);
    theater.press("\x1b");
    let rows = theater.screen();
    assert!(
        rows[1].starts_with(" Text") && rows[3].contains("Dog"),
        "{rows:#?}"
    );
    theater.press("v");
    assert_eq!(theater.cells(), 720);
    // The same goes for a player that the page does not show.
    let html = "<p>Text</p><video src=/cat.mp4 style='display:none'></video>";
    let mut theater = Theater::play("hidden", html, "");
    theater.until("the whole screen", Viewer::fills_screen);
    assert_eq!(theater.cells(), 720);
}

#[test]
fn sounds_only_need_the_status_bar() {
    let html = "<p>Text</p><audio controls src=/song.ogg></audio>";
    let act = "say 9 false; say 8 1; say 2 61.0; say 1 0.0";
    let mut theater = Theater::open("sound", html, act);
    theater.press("v");
    theater.until("the start", |viewer| state(viewer).time.is_some());
    std::thread::sleep(PLACE_PATIENCE);
    let rows = theater.screen();
    assert!(rows[1].starts_with(" Text"), "{rows:#?}");
    assert!(rows[9].contains("▶ 0:00 / 1:01"));
    assert_eq!(theater.cells(), 0);
    theater.press("f");
    assert_eq!(theater.cells(), 0);
}

#[test]
fn clicks_stop_the_video_and_let_it_go_on() {
    let html = format!("{PAGE}<a href=/two>Two</a>");
    let mut theater = Theater::play("click", &html, "");
    theater.press("\x1b");
    theater.screen();
    theater.click(3, 5);
    assert!(state(&theater.session.viewer).is_paused && has_keys(&theater.session.viewer));
    theater.click(3, 5);
    assert!(!state(&theater.session.viewer).is_paused);
    // Beside it is the page.
    theater.click(3, 50);
    assert!(!state(&theater.session.viewer).is_paused && !has_keys(&theater.session.viewer));
    // The first click on a player starts it.
    theater.press("vx");
    theater.screen();
    theater.click(3, 5);
    assert!(
        theater
            .session
            .viewer
            .show
            .as_ref()
            .unwrap()
            .element
            .is_some()
    );
}

#[test]
fn a_video_ends_with_its_page() {
    let mut theater = Theater::play("end", PAGE, "");
    let other = || page("https://a.test/two", "<p>Two</p>", 80);
    // It goes on in another tab.
    theater.press("Ta.test/two\n");
    arrive(&mut theater.session.viewer, other());
    theater.screen();
    let status = theater.status();
    assert!(status.contains(" cat.mp4 ▶ 0:00 / 1:40 "), "{status}");
    // The keys can be used from there.
    theater.press("v ");
    assert!(state(&theater.session.viewer).is_paused);
    theater.press("\x1b1");
    assert_eq!(theater.cells(), 100);
    theater.press("oa.test/two\n");
    arrive(&mut theater.session.viewer, other());
    theater.screen();
    assert!(theater.session.viewer.show.is_none());
}

#[test]
fn a_video_that_is_over_can_start_again() {
    let act = "say 1 99.9; say 5 true; hear seek; say 5 false; hear nothing";
    let mut theater = Theater::play("over", PAGE, act);
    theater.until("the end", |viewer| state(viewer).is_over);
    assert!(theater.status().contains("■ 1:39"));
    theater.press(" ");
    theater.stand_in.hears(r#"["seek",0.0,"absolute-percent"]"#);
    theater.until("the start", |viewer| !state(viewer).is_over);
    // Once the user does something else, there is no use in it any more.
    let mut theater = Theater::play("over-now", PAGE, "say 5 true");
    theater.until("the end", |viewer| state(viewer).is_over);
    theater.press("\x1b");
    theater.screen();
    assert!(theater.session.viewer.show.is_none());
}

#[test]
fn problems_are_reported() {
    let mut theater = Theater::open("problem", PAGE, "exit 2");
    theater.press("v");
    theater.until("the end", |viewer| viewer.show.is_none());
    let message = theater.session.viewer.message.as_deref();
    assert_eq!(message, Some("mpv could not play cat.mp4"));
    assert!(matches!(theater.session.viewer.mode, Mode::Normal));
    let mut theater = Theater::open("no-player", PAGE, "");
    theater.session.viewer.player = Player::new(Programs::default());
    theater.press("v");
    let message = theater.session.viewer.message.as_deref();
    assert_eq!(message, Some("Playing videos needs mpv"));
}

#[test]
fn a_video_can_go_on_in_a_window() {
    let mut theater = Theater::play("window", PAGE, "say 1 42.0");
    theater.until("the time", |viewer| state(viewer).time == Some(42.0));
    theater.stand_in.told();
    theater.press("w");
    let told = theater.stand_in.told();
    assert_eq!(told[0], "--no-terminal");
    assert!(told.contains(&"--start=42.0".to_owned()), "{told:?}");
    assert_eq!(told.last().unwrap(), "https://a.test/cat.mp4");
    assert!(theater.session.viewer.show.is_none());
}

#[test]
fn another_video_takes_the_place_of_the_first_one() {
    let html = format!("{PAGE}<video src=/dog.mp4></video>");
    let html = html.replace("800px", "16px");
    let mut theater = Theater::open("other", &html, STARTS);
    // Both are on screen, so each has a label.
    theater.press("v");
    let Mode::Hints(hints) = &theater.session.viewer.mode else {
        panic!("there are no labels");
    };
    let labels = hints.labels.iter().map(|label| label.text.clone());
    let labels: Vec<_> = labels.collect();
    assert_eq!(labels.len(), 2);
    theater.press(&labels[0]);
    let told = theater.stand_in.told();
    assert_eq!(told[told.len() - 2], "https://a.test/cat.mp4");
    let before = theater.session.viewer.show.as_ref().unwrap().element;
    assert_eq!(theater.cells(), 100);
    // That of what plays already only gives its player the keys.
    theater.press(&format!("\x1bv{}", labels[0]));
    assert!(has_keys(&theater.session.viewer) && !theater.stand_in.is_started());
    theater.press(&format!("v{}", labels[1]));
    // It is still the same mpv.
    theater.stand_in.hears(r#""url":"https://a.test/dog.mp4""#);
    assert_ne!(
        theater.session.viewer.show.as_ref().unwrap().element,
        before
    );
    // The first one shows its name again.
    theater.press("g");
    let rows = theater.screen();
    assert!(rows[3].contains("▶ Video"), "{rows:#?}");
}

#[test]
fn it_stays_as_loud_as_the_user_wants() {
    let act = format!("hear loadfile; start; {STARTS}");
    let mut theater = Theater::play("loud", PAGE, &act);
    for key in [KeyCode::Down, KeyCode::Down] {
        press_key(&mut theater.session.viewer, key);
    }
    theater.press("xv");
    theater.until("the start", |viewer| state(viewer).time.is_some());
    assert_eq!(state(&theater.session.viewer).volume, 90.0);
}

#[test]
fn times_can_be_read() {
    let times = [0.0, 59.9, 60.0, 3599.0, 3600.0, 36_061.0, -1.0];
    let texts = [
        "0:00", "0:59", "1:00", "59:59", "1:00:00", "10:01:01", "0:00",
    ];
    assert_eq!(times.map(time_text), texts);
}

#[test]
fn frames_are_never_larger_than_they_have_to_be() {
    assert_eq!(pixels((80, 24), (10, 20)), (800, 480));
    // This one has the same shape with fewer pixels.
    assert_eq!(pixels((200, 60), (20, 40)), (1800, 1080));
    assert_eq!(pixels((1, 256), (1, 40)), (1, 1080));
}

#[test]
fn videos_in_frames_play_in_their_place() {
    let server = serve_pages(&[
        (
            "/",
            "<style>* { margin: 0 } iframe { border: 0; display: block; width: 320px; height: 80px }</style>\
             <p>Around</p><iframe src=/inner></iframe><p>After</p>",
        ),
        (
            "/inner",
            "<body style='margin: 0'><div style='position: relative; width: 160px; height: 80px'>\
             <video style='width: 100%; height: 100%' src=/cat.mp4></video>\
             <div style='position: absolute; inset: 0; background: rgba(0, 0, 0, 0.5)'>Click</div></div>",
        ),
    ]);
    for has_scripts in [false, true] {
        let name = format!("frame-{has_scripts}");
        let act = format!("{STARTS} hear nothing");
        let mut theater = Theater::visit(&name, server.clone(), has_scripts, &act);
        theater.session.until_shown("▶ Video");
        assert_eq!(theater.cells(), 0);
        theater.press("v");
        theater.until("the start", |viewer| state(viewer).time.is_some());
        theater.session.until("its place", has_room);
        let rows = theater.screen();
        assert!(rows[0].starts_with("Around"), "{rows:#?}");
        for row in &rows[1..6] {
            assert!(row.starts_with(&"#".repeat(20)), "{rows:#?}");
            assert_eq!(row.matches('#').count(), 20);
        }
        assert!(rows[6].starts_with("After"), "{rows:#?}");
        theater.press("x");
        theater.session.until("the end", |viewer| !has_room(viewer));
        assert_eq!(theater.cells(), 0);
    }
}

#[test]
fn pages_with_scripts_make_room_too() {
    let act = format!("{STARTS} hear nothing");
    let mut theater = Theater::visit("alive", serve_pages(&[("/", PAGE)]), true, &act);
    theater.press("v");
    theater.until("the start", |viewer| state(viewer).time.is_some());
    theater.session.until("its place", has_room);
    assert_eq!(theater.cells(), 5 * 20);
    theater.press("x");
    theater.session.until("the end", |viewer| !has_room(viewer));
    assert_eq!(theater.cells(), 0);
}

/// Whether the page shows a place for a video that plays.
fn has_room(viewer: &Viewer) -> bool {
    let page = viewer.page().unwrap();
    let page = page.borrow();
    let mut cells = page.painting.grid.sharp_cells(0..12);
    cells.any(|(_, _, id)| page.painting.print(id).is_some_and(|(_, it)| it.is_screen))
}

/// Two clips beside each other with links around them, a video with sound, and something below.
const CLIPS: &str = "<style>* { margin: 0 } a { position: absolute; top: 16px; width: 160px; height: 80px }
    video { display: block; width: 160px; height: 80px }</style>
    <p>Above</p><a href=/cat style='left:0'><video muted loop><source src=/cat-360.mp4><source src=/cat-1080.mp4></video></a>
    <a href=/dog style='left:240px'><video muted src=/dog.mp4></video></a>
    <video src=/owl.mp4 style='position:absolute;top:16px;left:480px'></video><div style='height:800px'></div>";
/// On each of these, and on nothing.
const CAT: (usize, usize) = (3, 5);
const DOG: (usize, usize) = (3, 35);
const OWL: (usize, usize) = (3, 65);
const NOTHING: (usize, usize) = (3, 25);

impl Theater {
    fn clips(name: &str, act: &str) -> Self {
        Self::open(name, CLIPS, act)
    }

    fn move_to(&mut self, (row, col): (usize, usize)) {
        let event = MouseEvent {
            kind: MouseEventKind::Moved,
            column: col as u16,
            row: row as u16,
            modifiers: KeyModifiers::NONE,
        };
        self.session.viewer.event(Event::Mouse(event));
        self.screen();
    }

    /// Lets some time pass.
    fn wait(&mut self, time: Duration) {
        let start = Instant::now();
        while start.elapsed() < time {
            self.screen();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn plays(viewer: &Viewer) -> Option<&str> {
    viewer.show.as_ref().map(|show| show.cue.url.path())
}

#[test]
fn a_clip_plays_while_the_mouse_is_on_it() {
    let act = &format!("{STARTS} hear loadfile; start; {STARTS} hear nothing");
    let mut theater = Theater::clips("clip", act);
    let before = theater.screen();
    theater.move_to(CAT);
    assert!(theater.session.viewer.show.is_none(), "it waits a little");
    theater.until("the clip", |viewer| plays(viewer).is_some());
    let told = theater.stand_in.told();
    let wanted = ["--loop-file=inf", "--aid=no", "https://a.test/cat-360.mp4"];
    for wanted in wanted {
        assert!(told.iter().any(|it| it == wanted), "{told:#?}");
    }
    theater.until("the start", |viewer| state(viewer).time.is_some());
    let rows = theater.screen();
    for row in &rows[1..6] {
        assert!(
            row.starts_with(&format!("{} ", "#".repeat(20))),
            "{rows:#?}"
        );
    }
    // The page keeps the keys, and the user only sees the clip.
    assert!(!has_keys(&theater.session.viewer));
    assert!(!rows[9].contains('▶') && theater.session.viewer.message.is_none());
    assert_eq!(theater.session.viewer.loudness.map(|it| it.volume), None);
    // The next one does not need another mpv.
    theater.move_to(DOG);
    assert!(theater.session.viewer.show.is_none() && theater.cells() == 0);
    theater.stand_in.hears(r#"["stop"]"#);
    theater.until("the next one", |viewer| plays(viewer) == Some("/dog.mp4"));
    theater.stand_in.hears("loadfile");
    theater.until("the start", |viewer| state(viewer).time.is_some());
    assert!(!theater.stand_in.is_started());
    theater.move_to(NOTHING);
    assert!(theater.session.viewer.show.is_none());
    assert_eq!(theater.screen(), before);
    let pause = theater.session.viewer.spare_pause().unwrap();
    assert!(pause <= SPARE_TIME && pause > SPARE_TIME / 2);
}

#[test]
fn clips_only_play_where_the_mouse_rests() {
    let mut theater = Theater::clips("sweep", STARTS);
    for _ in 0..4 {
        for place in [CAT, NOTHING, DOG, NOTHING] {
            theater.move_to(place);
            theater.wait(CLIP_PAUSE / 6);
        }
    }
    // This one has a sound, so the user has to ask for it.
    theater.move_to(OWL);
    theater.wait(CLIP_PAUSE * 2);
    assert!(theater.session.viewer.show.is_none());
    // The mouse only happens to be there when the page moves.
    theater.press("J");
    theater.move_to(NOTHING);
    theater.press("g");
    theater.session.viewer.pointer.as_mut().unwrap().place = Place {
        row: CAT.0,
        col: CAT.1,
    };
    theater.wait(CLIP_PAUSE * 2);
    assert!(theater.session.viewer.show.is_none());
    assert!(!theater.stand_in.is_started());
    // Who does not want anything to move does not get this either.
    theater.session.viewer.moves_clips = false;
    theater.move_to(DOG);
    theater.wait(CLIP_PAUSE * 2);
    assert!(!theater.stand_in.is_started());
}

#[test]
fn clips_end_when_the_page_moves() {
    let mut theater = Theater::clips("clip-scroll", STARTS);
    theater.move_to(CAT);
    theater.until("the clip", |viewer| plays(viewer).is_some());
    theater.press("j");
    theater.screen();
    assert!(theater.session.viewer.show.is_some(), "it is still there");
    theater.press(" ");
    theater.screen();
    assert!(theater.session.viewer.show.is_none());
    // Nor does it go on while the user is in another window.
    theater.press("g");
    theater.move_to(NOTHING);
    theater.move_to(CAT);
    theater.until("the clip", |viewer| plays(viewer).is_some());
    theater.session.viewer.event(Event::FocusLost);
    theater.screen();
    assert!(theater.session.viewer.show.is_none());
    theater.move_to(CAT);
    theater.until("the clip", |viewer| plays(viewer).is_some());
    theater.press(" ");
    theater.screen();
    assert!(theater.session.viewer.show.is_none());
    // Coming back is no reason to start it again, until the mouse moves.
    theater.press("g");
    theater.wait(CLIP_PAUSE * 2);
    assert!(theater.session.viewer.show.is_none());
    theater.move_to(CAT);
    theater.until("the clip", |viewer| plays(viewer).is_some());
}

#[test]
fn a_clip_can_become_a_video() {
    let mut theater = Theater::clips("promoted", STARTS);
    theater.session.viewer.loudness = Some(Loudness {
        volume: 70.0,
        is_muted: false,
    });
    theater.move_to(CAT);
    theater.until("the start", |viewer| {
        viewer
            .show
            .as_ref()
            .is_some_and(|show| show.state().time.is_some())
    });
    theater.press("v");
    assert!(has_keys(&theater.session.viewer));
    theater.stand_in.hears(r#"["set_property","aid","auto"]"#);
    theater.stand_in.hears(r#"["set_property","panscan",0.0]"#);
    theater.stand_in.hears(r#"["set_property","volume",70.0]"#);
    assert!(theater.status().contains("▶ 0:00"));
    // It plays on wherever the mouse goes, and clips do not get in its way.
    theater.move_to(DOG);
    theater.wait(CLIP_PAUSE * 2);
    assert_eq!(plays(&theater.session.viewer), Some("/cat-360.mp4"));
    // The whole screen needs more than that. It goes on at the same time.
    theater
        .session
        .viewer
        .gallery
        .open_with((10, 100), Skills::KITTY);
    theater.press("f");
    theater.screen();
    assert_eq!(plays(&theater.session.viewer), Some("/cat-1080.mp4"));
    theater.stand_in.hears(r#""start":"0.0""#);
    assert!(theater.session.viewer.fills_screen());
    theater.press("x");
    assert!(theater.session.viewer.show.is_none());
}

#[test]
fn clicks_on_a_clip_belong_to_the_page() {
    let mut theater = Theater::clips("clip-click", STARTS);
    theater.move_to(CAT);
    theater.until("its place", |viewer| {
        viewer.show.as_ref().is_some_and(|show| show.has_place)
    });
    theater.click(CAT.0, CAT.1);
    let loading = theater.session.viewer.tab.loading.as_ref().unwrap();
    assert_eq!(loading.url.path(), "/cat");
}

#[test]
fn a_clip_that_cannot_play_says_nothing() {
    let mut theater = Theater::clips("clip-failed", "fail; hear nothing");
    theater.move_to(CAT);
    theater.until("its end", |viewer| {
        viewer.show.is_none() && viewer.pick.as_ref().is_some_and(|pick| pick.is_done)
    });
    theater.stand_in.told();
    theater.wait(CLIP_PAUSE * 2);
    assert!(theater.session.viewer.show.is_none() && theater.session.viewer.message.is_none());
    assert!(!theater.stand_in.is_started());
}

/// The page only has a picture there until the mouse comes.
#[test]
fn a_page_can_put_a_clip_there_for_the_mouse() {
    let pages: &[(&str, &str)] = &[("/", "<style>* { margin: 0 } #card { width: 160px; height: 80px; background: #888 }
        video { width: 100%; height: 100% }</style><p>Above</p><div id=card></div><p>Below</p><script>
        card.onmouseenter = () => { const video = document.createElement('video'); video.muted = true; video.src = '/cat.mp4';
            video.onplaying = () => { document.title = 'plays' }; card.append(video); video.play(); };
        card.onmouseleave = () => { card.textContent = ''; document.title = 'still' };</script>")];
    let mut theater = Theater::visit("clip-late", serve_pages(pages), true, STARTS);
    assert!(
        theater
            .session
            .viewer
            .page()
            .unwrap()
            .borrow()
            .painting
            .media
            .is_empty()
    );
    theater.move_to(CAT);
    theater
        .session
        .until("the clip", |viewer| plays(viewer) == Some("/cat.mp4"));
    let title = |viewer: &Viewer| viewer.page().unwrap().borrow().title.clone();
    theater
        .session
        .until("the title", |viewer| title(viewer) == "plays");
    theater.move_to(NOTHING);
    theater.session.until("the end", |viewer| {
        viewer.show.is_none() && title(viewer) == "still"
    });
}
