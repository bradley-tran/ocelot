use url::Url;

use super::*;
use crate::player::{Cue, StandIn, Video, order_inside};

const SIZE: Size = (4, 2);

/// Something that plays in the stand-in, and what the terminal has been told so far.
struct Show {
    stand_in: StandIn,
    inside: Inside,
    told: Arc<Mutex<Vec<String>>>,
}

impl Show {
    /// The file `act` of the stand-in says what it does.
    fn new(name: &str, act: &str) -> Self {
        let stand_in = StandIn::new(name);
        stand_in.act(act);
        let told = Arc::new(Mutex::new(Vec::new()));
        let writer = told.clone();
        let out: Out = Arc::new(move |text| lock(&writer).push(text.to_owned()));
        let video = video();
        let cue = video.version(SIZE.1);
        let inside = (stand_in.player()).play_inside(&video, &cue, SIZE, out);
        let inside = inside.unwrap();
        Self {
            stand_in,
            inside,
            told,
        }
    }

    /// Waits until the terminal has been told about this many frames. Gives their names.
    fn frames(&self, count: usize) -> Vec<PathBuf> {
        wait_until(|| lock(&self.told).len() >= count);
        let told = lock(&self.told);
        assert_eq!(told.len(), count);
        told.iter().map(|command| shared(command)).collect()
    }

    async fn end(&mut self) -> End {
        loop {
            if let Some(end) = self.inside.news().await {
                return end;
            }
        }
    }
}

fn video() -> Video {
    let url = Url::parse("http://127.0.0.1/cat.mp4").unwrap();
    Video::new(url, Some("http://127.0.0.1/".into()))
}

fn wait_until(is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < Duration::from_secs(10), "it never was so");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Where the frame is that a command for the terminal names.
fn shared(command: &str) -> PathBuf {
    let name = command.split_once(';').unwrap().1;
    let name = BASE64.decode(name.trim_end_matches("\x1b\\")).unwrap();
    PathBuf::from(format!("{SHARED}{}", String::from_utf8(name).unwrap()))
}

/// How many frames the stand-in with this process has left behind.
fn has_frame_of(child: &Mutex<Child>) -> bool {
    let name = format!("{FRAMES}{}", lock(child).id());
    Path::new(SHARED).join(name).exists()
}

#[test]
fn the_terminal_gets_each_frame_for_the_picture_that_is_there() {
    let show = Show::new("inside-frames", "hear go; frame 4 2; hear go; frame 4 2");
    show.inside.show_in(Some((7, Frames::Change)));
    let mut inside = show.inside.control.try_clone().unwrap();
    inside.write_all(b"go\n").unwrap();
    let first = show.frames(1).remove(0);
    let command = lock(&show.told)[0].clone();
    assert!(
        command.starts_with("\x1b_Ga=f,r=1,N=1,q=2,i=7,f=24,t=s,s=4,v=2;"),
        "{command:?}"
    );
    assert!(command.ends_with("\x1b\\"));
    assert_eq!(fs::read(&first).unwrap(), [0; 4 * 2 * 3]);
    // mpv uses the same name again, so this one has another.
    assert!(!has_frame_of(&show.inside.child));
    inside.write_all(b"go\n").unwrap();
    let frames = show.frames(2);
    assert_ne!(frames[0], frames[1]);
    // Nothing stays behind.
    drop(show);
    assert!(!frames.iter().any(|frame| frame.exists()));
}

#[test]
fn a_terminal_without_frames_gets_the_picture_again() {
    let show = Show::new("inside-again", "hear go; frame 4 2");
    show.inside.show_in(Some((7, Frames::Replace)));
    let mut inside = show.inside.control.try_clone().unwrap();
    inside.write_all(b"go\n").unwrap();
    show.frames(1);
    let command = lock(&show.told)[0].clone();
    assert!(
        command.starts_with("\x1b_Ga=t,q=2,i=7,f=24,t=s,s=4,v=2;"),
        "{command:?}"
    );
}

#[test]
fn frames_that_nobody_can_see_are_removed() {
    let mut show = Show::new(
        "inside-hidden",
        "for size in 4 8 4 4; do hear go; frame $size $((size == 8 ? 8 : 2)); taken; done",
    );
    let mut control = show.inside.control.try_clone().unwrap();
    let mut count = 0;
    let mut go = |show: &Show| {
        control.write_all(b"go\n").unwrap();
        count += 1;
        show.stand_in.waits_for_frames(count);
    };
    // Nothing says where it goes.
    go(&show);
    show.frames(0);
    // This has another size.
    show.inside.show_in(Some((7, Frames::Change)));
    go(&show);
    show.frames(0);
    go(&show);
    show.frames(1);
    // The picture for the last size is of no use for the next one.
    show.inside.resize((8, 8));
    go(&show);
    show.frames(1);
}

#[test]
fn a_slow_terminal_gets_fewer_frames() {
    let show = Show::new(
        "inside-slow",
        "hear go; for i in 1 2 3 4 5; do frame 4 2; taken; done; hear go; frame 4 2",
    );
    show.inside.show_in(Some((7, Frames::Change)));
    let mut control = show.inside.control.try_clone().unwrap();
    control.write_all(b"go\n").unwrap();
    show.stand_in.waits_for_frames(5);
    let frames = show.frames(MOST_WAITING);
    // It takes one of them.
    fs::remove_file(&frames[0]).unwrap();
    control.write_all(b"go\n").unwrap();
    show.frames(MOST_WAITING + 1);
}

#[test]
fn a_terminal_that_takes_nothing_does_not_stop_the_video_forever() {
    let show = Show::new(
        "inside-stuck",
        "hear go; frame 4 2; taken; frame 4 2; hear go; frame 4 2",
    );
    show.inside.show_in(Some((7, Frames::Change)));
    let mut control = show.inside.control.try_clone().unwrap();
    control.write_all(b"go\n").unwrap();
    let old = show.frames(2);
    thread::sleep(LONGEST_WAIT);
    control.write_all(b"go\n").unwrap();
    show.frames(3);
    assert!(!old.iter().any(|frame| frame.exists()));
}

#[test]
fn only_frames_get_to_the_terminal() {
    let show = Show::new(
        "inside-codes",
        r#"hear go
        printf 'a title \033]2;evil\007 \033[2J \033_Ga=d;\033\\ \033_Ga=T,f=24,s=4,v=2;AAAA\033\\'
        echo secret > "$here/secret"; command "../..$here/secret" 4 2
        head -c 24 /dev/zero > /dev/shm/other-$$; command "other-$$" 4 2
        command "mpv-kitty-nothing" 4 2
        head -c 5 /dev/zero > /dev/shm/mpv-kitty-$$; command "mpv-kitty-$$" 4 2
        taken
        frame 4 2; say 1 1; hear go; rm "/dev/shm/other-$$" && say 1 2"#,
    );
    show.inside.show_in(Some((7, Frames::Change)));
    let mut control = show.inside.control.try_clone().unwrap();
    control.write_all(b"go\n").unwrap();
    show.frames(1);
    assert!(lock(&show.told)[0].starts_with("\x1b_Ga=f,r=1,"));
    // What it named is still there.
    control.write_all(b"go\n").unwrap();
    show.stand_in.hears("go");
}

#[test]
fn commands_can_come_in_parts() {
    let name = BASE64.encode("/mpv-kitty-0x55d0c8a7b2a0");
    let command = format!("\x1b_Ga=T,t=s,f=24,s=640,v=360,C=1,q=2,m=1;{name}\x1b\\");
    let wanted = Frame {
        name: "mpv-kitty-0x55d0c8a7b2a0".into(),
        size: (640, 360),
    };
    let text = format!("\x1b[?25l{command}\x1b[0;0f{command}");
    for size in [1, 2, 3, 7, 50, text.len()] {
        let mut scanner = Scanner::default();
        let parts = text.as_bytes().chunks(size);
        let frames: Vec<_> = parts.flat_map(|part| scanner.read(part)).collect();
        assert_eq!(frames, [wanted.clone(), wanted.clone()], "{size}");
        assert!(scanner.rest.len() < 3);
    }
    // One that never ends does not fill the memory, and does not hide the next one.
    let mut scanner = Scanner::default();
    assert!(scanner.read(b"\x1b_Ga=T,").is_empty());
    for _ in 0..100 {
        assert!(scanner.read(&[b'x'; 500]).is_empty());
        assert!(scanner.rest.len() <= 2 * LONGEST_COMMAND);
    }
    assert_eq!(scanner.read(text.as_bytes()).len(), 2);
}

#[test]
fn odd_commands_are_no_frames() {
    let name = |name: &str| BASE64.encode(name);
    let good = name("/mpv-kitty-1");
    let start = "a=T,t=s,f=24,s=4,v=2";
    assert!(frame(&format!("{start};{good}")).is_some());
    for odd in [
        String::new(),
        start.into(),
        format!("{start};"),
        format!("{start};!"),
        format!("{start};{}", name("/mpv-kitty-../../etc/passwd")),
        format!("{start};{}", name("/mpv-kitty-1\n")),
        format!("{start};{}", name("//mpv-kitty-1")),
        format!("{start};{}", name("/etc/passwd")),
        format!("a=T,t=f,f=24,s=4,v=2;{good}"),
        format!("a=T,t=s,f=32,s=4,v=2;{good}"),
        format!("a=T,t=s,f=24,s=4;{good}"),
        format!("a=T,t=s,f=24,s=-4,v=2;{good}"),
        format!("a=T,t=s,f=24,s=99999999999,v=2;{good}"),
    ] {
        assert_eq!(frame(&odd), None, "{odd}");
    }
}

#[tokio::test]
async fn mpv_says_how_far_it_is() {
    let act = r#"say 1 null; say 1 0.0; say 2 12.5; say 1 0.5; say 1 1.02; say 6 40.0; say 3 true
        say 7 true; say 8 false; say 4 true; echo '{"event":"file-loaded"}' >&"$control"
        echo 'no json' >&"$control"; say 99 1; say 5 true"#;
    let mut show = Show::new("inside-state", act);
    assert_eq!(show.inside.state, State::default());
    let mut times = Vec::new();
    while !show.inside.state.is_over {
        assert_eq!(show.inside.news().await, None);
        times.push(show.inside.state.time);
    }
    // Only full seconds count as news.
    times.dedup();
    assert_eq!(times, [Some(0.0), Some(1.02)]);
    let state = State {
        time: Some(1.02),
        length: Some(12.5),
        is_paused: true,
        is_waiting: true,
        is_over: true,
        volume: 40.0,
        is_muted: true,
        has_sound: false,
        has_picture: None,
        ratio: None,
    };
    assert_eq!(show.inside.state, state);
}

#[test]
fn mpv_does_what_it_is_told() {
    let mut show = Show::new("inside-orders", "");
    let told = show.stand_in.told();
    let arguments: Vec<_> = told.iter().map(String::as_str).collect();
    assert!(arguments.contains(&"--vo=kitty"), "{arguments:?}");
    // These only count for this video, and not for the next one.
    let at = arguments.iter().position(|it| *it == "--{").unwrap();
    assert!(arguments[at + 1].starts_with("--user-agent="));
    assert_eq!(
        arguments[at + 2..],
        [
            "--referrer=http://127.0.0.1/",
            "http://127.0.0.1/cat.mp4",
            "--}"
        ]
    );
    show.stand_in
        .hears(r#"{"command":["observe_property",1,"time-pos"]}"#);
    show.stand_in
        .hears(r#"{"command":["observe_property",8,"aid"]}"#);
    show.inside.pause(true);
    assert!(show.inside.state.is_paused);
    show.inside.skip(-5.0);
    show.inside.go_to(0.25);
    show.inside.set_volume(140.0);
    show.inside.mute(true);
    show.inside.draw(false);
    show.inside.draw(true);
    for order in [
        r#"["set_property","pause",true]"#,
        r#"["seek",-5.0,"relative"]"#,
        r#"["seek",25.0,"absolute-percent"]"#,
        r#"["set_property","volume",100.0]"#,
        r#"["set_property","mute",true]"#,
        r#"["set_property","vid","no"]"#,
        r#"["set_property","vid","auto"]"#,
    ] {
        show.stand_in.hears(order);
    }
}

#[test]
fn pages_are_searched_for_videos_that_are_not_too_large() {
    let stand_in = StandIn::new("inside-page");
    let page = Video {
        is_page: true,
        ..Video::new(Url::parse("http://127.0.0.1/watch?v=1").unwrap(), None)
    };
    let play = |height| {
        let player = stand_in.player();
        let inside = player.play_inside(
            &page,
            &page.version(height),
            (640, height),
            Arc::new(|_| {}),
        );
        drop(inside.unwrap());
        stand_in.told()
    };
    let told = play(720);
    let format = "--ytdl-format=bestvideo[height<=?720]+bestaudio/best[height<=?720]/best";
    assert!(told.contains(&format.to_owned()), "{told:?}");
    assert_eq!(
        told[told.len() - 2..],
        ["ytdl://http://127.0.0.1/watch?v=1", "--}"]
    );
    assert!(play(100).iter().any(|it| it.contains("[height<=?360]")));
}

#[tokio::test]
async fn it_says_why_it_ended() {
    for (code, wanted) in [(0, End::Closed), (2, End::Failed), (4, End::Closed)] {
        let mut show = Show::new(&format!("inside-end-{code}"), &format!("exit {code}"));
        assert_eq!(show.end().await, wanted, "{code}");
    }
    let mut show = Show::new("inside-killed", "kill -9 $$");
    assert_eq!(show.end().await, End::Closed);
}

#[test]
fn it_ends_with_ocelot() {
    let show = Show::new("inside-closed", "");
    show.stand_in.hears("aid");
    let child = show.inside.child.clone();
    drop(show.inside);
    let start = Instant::now();
    wait_until(|| lock(&child).try_wait().unwrap().is_some());
    assert!(start.elapsed() < PATIENCE);
}

#[test]
fn nothing_is_left_when_ocelot_ends() {
    // This one does not clean up after itself.
    let show = Show::new("inside-finish", "hear go; frame 4 2; frame 4 2; exit 0");
    show.inside.show_in(None);
    let child = show.inside.child.clone();
    let mut control = show.inside.control.try_clone().unwrap();
    control.write_all(b"go\n").unwrap();
    wait_until(|| lock(&show.inside.stage).source.is_some());
    wait_until(|| lock(&child).try_wait().unwrap().is_some());
    let name = format!("{FRAMES}{}", lock(&child).id());
    fs::write(Path::new(SHARED).join(name), "").unwrap();
    show.inside.finish();
    assert!(!has_frame_of(&child));
}

#[test]
fn it_does_not_go_on_if_it_does_not_listen() {
    let show = Show::new("inside-deaf", "echo > \"$here/heard\"; exec sleep 60");
    show.stand_in.hears("\n");
    let child = show.inside.child.clone();
    drop(show.inside);
    wait_until(|| lock(&child).try_wait().unwrap().is_some());
}

#[tokio::test]
async fn it_has_a_terminal_of_its_own() {
    // This would be the one of the user otherwise, which mpv also reads keys from.
    let act = r#"[ "$(tty < /dev/tty)" = /dev/tty ] && [ "$(readlink /proc/$$/fd/1)" = "$(ps -o tty= -p $$ |
        sed 's|^|/dev/|')" ] && say 2 "$(stty size < /dev/tty | sed 's/ .*//')""#;
    let mut show = Show::new("inside-terminal", act);
    assert_eq!(show.inside.news().await, None);
    assert_eq!(show.inside.state.length, Some(24.0));
}

#[test]
fn frames_of_a_crashed_ocelot_are_removed() {
    // No process has this number.
    let old = Path::new(SHARED).join(format!("{OWN_FRAMES}4294967295-1"));
    let own = Path::new(SHARED).join(format!("{OWN_FRAMES}{}-old", std::process::id()));
    fs::write(&old, "").unwrap();
    fs::write(&own, "").unwrap();
    clean_up();
    assert!(!old.exists());
    assert!(own.exists());
    fs::remove_file(own).unwrap();
}

#[tokio::test]
async fn it_goes_on_with_something_else() {
    let act = "say 2 9.5; say 1 3.0; say 5 true; hear stop; hear loadfile; say 1 4.0; fail; start; say 2 20.0; \
               say 1 0.5; hear nothing";
    let mut show = Show::new("inside-next", act);
    while !show.inside.state.is_over {
        assert_eq!(show.inside.news().await, None);
    }
    show.inside.set_volume(40.0);
    show.inside.stop();
    assert!(show.inside.is_running());
    let next = Video {
        loops: true,
        ..Video::new(Url::parse("http://127.0.0.1/dog.mp4").unwrap(), None)
    };
    let cue = Cue {
        is_clip: true,
        ..next.version(100)
    };
    let player = show.stand_in.player();
    player.go_on(&mut show.inside, &next, &cue, SIZE).unwrap();
    let fresh = State {
        volume: 40.0,
        ..State::default()
    };
    assert_eq!(show.inside.state, fresh);
    // What it still says about the first one does not count.
    while show.inside.state.time.is_none() {
        assert_eq!(show.inside.news().await, None);
    }
    assert_eq!(show.inside.state.time, Some(0.5));
    assert_eq!(show.inside.state.length, Some(20.0));
    for part in [
        r#"{"command":["stop"]}"#,
        r#"{"command":["unobserve_property",10]}"#,
        r#""url":"http://127.0.0.1/dog.mp4""#,
        r#""request_id":1"#,
        r#""aid":"no""#,
        r#""loop-file":"inf""#,
        r#"{"command":["observe_property",11,"time-pos"]}"#,
    ] {
        show.stand_in.hears(part);
    }
}

#[tokio::test]
async fn mpv_can_wait_even_if_it_could_not_play_something() {
    let mut show = Show::new("inside-failed", "fail; hear nothing");
    assert_eq!(show.end().await, End::Failed);
    assert!(show.inside.is_running());
}

#[tokio::test]
async fn small_black_bars_can_be_cut_off() {
    // The place is twice as wide as high.
    for (ratio, fills) in [("1.7778", true), ("2.3", true), ("1.0", false)] {
        let act = format!("say 10 {ratio}; say 1 0.0");
        let mut show = Show::new("inside-bars", &act);
        while show.inside.state.time.is_none() {
            assert!(show.inside.news().await.is_none());
        }
        show.inside.fill();
        show.inside.fill();
        show.inside.mute(true);
        let heard = show.stand_in.hears(r#""mute",true"#);
        let count = heard.matches(r#"["set_property","panscan",1.0]"#).count();
        assert_eq!(count, usize::from(fills), "{ratio}");
    }
}

#[test]
fn the_smallest_version_that_fills_its_place_is_played() {
    let url = |height: u32| Url::parse(&format!("http://127.0.0.1/{height}.mp4")).unwrap();
    let video = Video {
        versions: [240, 720, 1080, 2160].map(|it| (it, url(it))).to_vec(),
        ..Video::new(url(2160), None)
    };
    for (place, wanted) in [
        (100, 240),
        (250, 240),
        (300, 720),
        (1080, 1080),
        (4000, 2160),
    ] {
        let cue = video.version(place);
        assert_eq!(
            (cue.height, &cue.url),
            (Some(wanted), &url(wanted)),
            "{place}"
        );
    }
    let only = Video::new(url(5), None).version(100);
    assert_eq!((only.height, only.url), (None, url(5)));
    let has = |video: &Video, cue: &Cue, wanted: &str| {
        let order = order_inside(video, cue, SIZE).unwrap();
        order.options.iter().any(|(name, _)| *name == wanted)
    };
    // The graphics card only helps with some of them.
    let has_card = |place| has(&video, &video.version(place), "hwdec");
    assert_eq!(
        [100, 300, 1080, 4000].map(has_card),
        [false, false, true, false]
    );
    // Few threads are enough for most, and start sooner.
    let has_few = |place| has(&video, &video.version(place), "vd-lavc-threads");
    assert_eq!([100, 1080, 4000].map(has_few), [true, true, false]);
    // Clips take all of their place if the page wants that. Other videos do not lose anything of their picture.
    let video = Video {
        fills: true,
        ..video
    };
    for is_clip in [true, false] {
        let cue = Cue {
            is_clip,
            ..video.version(100)
        };
        assert_eq!(has(&video, &cue, "panscan"), is_clip);
    }
}
