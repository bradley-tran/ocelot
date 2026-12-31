use super::*;
use crate::player::StandIn;
use crate::tests::serve_with;
use crate::viewer::frame_tests::{is_quiet, open_plain, serve_pages};
use crate::viewer::live_tests::{Session, screen};
use crate::viewer::tests::{loading, press, show, viewer};

const STYLE: &str =
    "<style>* { margin: 0 } video { display: block; width: 160px; height: 48px }</style>";

/// A browser of 80x10 cells with a page at `https://a.test/one`, and what it plays videos with.
fn player(name: &str, html: &str) -> (Viewer, StandIn) {
    let stand_in = StandIn::new(name);
    let mut viewer = viewer();
    viewer.player = stand_in.player();
    show(&mut viewer, "https://a.test/one", &format!("{STYLE}{html}"));
    (viewer, stand_in)
}

fn message(viewer: &Viewer) -> &str {
    viewer.message.as_deref().unwrap_or_default()
}

#[test]
fn a_video_on_screen_is_played_at_once() {
    let html = "<video><source src='/v/a%20b.mp4?key=1#t=5'></video><a href=/v/a%20b.mp4?key=1#t=5>Download</a>";
    let (mut viewer, stand_in) = player("video", html);
    press(&mut viewer, "v");
    assert_eq!(message(&viewer), "Playing a b.mp4 in mpv");
    assert_eq!(
        stand_in.told(),
        [
            "--no-terminal",
            "--force-window=immediate",
            &format!("--user-agent={}", crate::net::USER_AGENT),
            "--referrer=https://a.test/one",
            "--",
            "https://a.test/v/a%20b.mp4?key=1#t=5",
        ]
    );
    // Other sites only learn which site it is, and connections that others can read learn nothing.
    for (source, referer) in [
        ("https://b.test/a.mp4", Some("--referrer=https://a.test/")),
        ("http://a.test/a.mp4", None),
    ] {
        let html = format!("<video src={source}></video>");
        show(&mut viewer, "https://a.test/one", &html);
        press(&mut viewer, "v");
        let told = stand_in.told();
        let told = told.iter().find(|part| part.starts_with("--referrer"));
        assert_eq!(told.map(String::as_str), referer);
    }
}

#[test]
fn labels_tell_several_videos_apart() {
    let html = "<video src=/a.mp4></video><video src=/a.mp4></video><video style='height: 16px'></video>\
                <p><a href=/page>Page</a> <a href=/b.mp3>Sound</a> <a href=/c.WEBM?x>Film</a></p>\
                <div style='height: 200px'></div><video src=/below.mp4></video>";
    let (mut viewer, stand_in) = player("several", html);
    press(&mut viewer, "v");
    assert_eq!(message(&viewer), "");
    let status = "Type a label to play it  (Tab: where they lead, Esc to cancel)";
    assert!(viewer.status().left.contains(status));
    let Mode::Hints(Hints { labels: hints, .. }) = &viewer.mode else {
        panic!("there are no labels");
    };
    let places: Vec<_> = (hints.iter())
        .map(|label| (label.spot.row, label.spot.col, label.text.as_str()))
        .collect();
    assert_eq!(places, [(0, 0, "s"), (7, 5, "a"), (7, 11, "d")]);
    press(&mut viewer, "a");
    assert_eq!(stand_in.played(), "https://a.test/b.mp3");
    press(&mut viewer, "vd");
    assert_eq!(stand_in.played(), "https://a.test/c.WEBM?x");
    press(&mut viewer, "vs");
    assert_eq!(stand_in.played(), "https://a.test/a.mp4");
    press(&mut viewer, "v\x1b");
    assert!(!stand_in.is_started());
    // They are in the order of the screen.
    let html = format!("{STYLE}<a href=/a.mp3>A</a><video src=/b.mp4></video>");
    show(&mut viewer, "https://a.test/one", &html);
    press(&mut viewer, "v");
    let Mode::Hints(Hints { labels: hints, .. }) = &viewer.mode else {
        panic!("there are no labels");
    };
    let rows: Vec<_> = hints.iter().map(|label| label.spot.row).collect();
    assert_eq!(rows, [0, 1]);
    press(&mut viewer, "sH");
    assert_eq!(stand_in.played(), "https://a.test/a.mp3");
    // Labels are where a video can be seen, even if it starts further up.
    press(&mut viewer, "jv");
    let Mode::Hints(Hints { labels: hints, .. }) = &viewer.mode else {
        panic!("there are no labels");
    };
    assert_eq!((hints[0].spot.row, hints[0].spot.col), (1, 0));
    press(&mut viewer, "s");
    assert_eq!(stand_in.played(), "https://a.test/a.mp4");
}

#[test]
fn videos_that_are_not_on_screen_are_found() {
    let far = "<div style='height: 400px'>Text</div>";
    let (mut viewer, stand_in) = player("elsewhere", "");
    let mut played = |html: &str| {
        let html = format!("{STYLE}{html}");
        show(&mut viewer, "https://a.test/one", &html);
        press(&mut viewer, "v");
        match message(&viewer) {
            text if text.starts_with("Playing") => stand_in.played(),
            text => text.to_owned(),
        }
    };
    let several = "There is something to play further up or down";
    let nothing = "No video found. If you install yt-dlp, mpv can look for one";
    for (html, result) in [
        ("<video src=/a.mp4></video>", "https://a.test/a.mp4"),
        ("<a href=/a.mp4>File</a>", "https://a.test/a.mp4"),
        // One that can be seen counts more than one that cannot.
        (
            "<video style='display: none' src=/h.mp4></video><video src=/a.mp4></video>",
            "https://a.test/a.mp4",
        ),
        (
            "<video style='display: none' src=/h.mp4></video>",
            "https://a.test/h.mp4",
        ),
        (
            "<video src=/a.mp4></video><video src=/b.mp4></video>",
            several,
        ),
        (
            "<video style='display: none' src=/h.mp4></video><video src=/a.mp4></video><video src=/b.mp4></video>",
            several,
        ),
        ("<a href=/a.mp4>A</a><a href=/b.mp4>B</a>", several),
        // Pages like that offer other versions of what they are about.
        (
            "<meta property=og:video content=/m.mp4><a href=/a.mp4>A</a><a href=/b.mp4>B</a>",
            "https://a.test/m.mp4",
        ),
        (
            "<a href=http://nas:8080/a.mp4>File</a>",
            "http://nas:8080/a.mp4",
        ),
        // Wikis have pages about files, and archives have the address of the original in theirs.
        ("<a href=/wiki/File:Cat.webm>Cat</a>", nothing),
        ("<a href=/wiki/Special:Links/Cat.ogg>Links</a>", nothing),
        (
            "<a href=/web/2020/https://b.test/a.mp4>Old</a>",
            "https://a.test/web/2020/https://b.test/a.mp4",
        ),
        ("<video></video>", nothing),
        ("<video src='blob:https://a.test/1'></video>", nothing),
        ("Words", nothing),
    ] {
        assert_eq!(played(&format!("{far}{html}")), result, "{html}");
    }
    // The user means the player that they see, not another one further down.
    let html = format!("<video></video>{far}<video src=/a.mp4></video>");
    assert_eq!(played(&html), nothing);
    let html = format!("<meta property=og:video content=/m.mp4>{html}");
    assert_eq!(
        played(&html.replace("src=/a.mp4", "")),
        "https://a.test/m.mp4"
    );
    // Pages from the web cannot get files of the user played.
    assert_eq!(played("<video src=file:///etc/passwd></video>"), nothing);
}

#[test]
fn mpv_can_look_for_the_video_of_a_page() {
    let (mut viewer, stand_in) = player("search", "<video></video>");
    stand_in.install("yt-dlp");
    press(&mut viewer, "v");
    assert_eq!(message(&viewer), "mpv looks for a video on this page");
    let told = ["--no-terminal", "--force-window=immediate", "--"];
    assert_eq!(
        stand_in.told(),
        [&told[..], &["ytdl://https://a.test/one"]].concat()
    );
    show(&mut viewer, "file:///home/me/page.html", "<video></video>");
    press(&mut viewer, "v");
    assert_eq!(message(&viewer), "There is nothing to play on this page");
    show(
        &mut viewer,
        "file:///home/me/page.html",
        "<video src=a.mp4></video>",
    );
    press(&mut viewer, "v");
    assert_eq!(stand_in.played(), "file:///home/me/a.mp4");
}

#[test]
fn videos_can_be_picked_like_links() {
    let html = "<video controls src=/a.mp4></video><a href=/x><video src=/b.mp4></video></a>\
                <video src=file:///etc/passwd></video>";
    let (mut viewer, stand_in) = player("pick", html);
    press(&mut viewer, "fs");
    assert_eq!(stand_in.played(), "https://a.test/a.mp4");
    press(&mut viewer, "Cs");
    assert_eq!(viewer.copied.take().unwrap().1, "https://a.test/a.mp4");
    // Only the link leads somewhere that can be shown in a tab.
    press(&mut viewer, "F");
    assert!(matches!(&viewer.mode, Mode::Hints(Hints { labels: hints, .. }) if hints.len() == 1));
    press(&mut viewer, "\x1bfd");
    assert_eq!(message(&viewer), "Cannot open file: links");
    press(&mut viewer, "fa");
    assert_eq!(loading(&viewer), Some(("https://a.test/x", Target::New)));
    assert!(!stand_in.is_started());
}

#[test]
fn the_user_learns_why_nothing_plays() {
    let (mut viewer, stand_in) = player("problems", "<video src=/a.mp4></video>");
    viewer.player = Player::new(Programs::new(vec!["/nowhere".into()], true));
    press(&mut viewer, "v");
    assert_eq!(message(&viewer), "Playing videos needs mpv");
    let mut programs = stand_in.programs();
    programs.has_desktop = false;
    viewer.player = Player::new(programs);
    press(&mut viewer, "v");
    let text = "Playing videos needs a desktop with windows";
    assert_eq!(message(&viewer), text);
    assert!(!stand_in.is_started());
}

#[test]
fn the_user_learns_that_mpv_has_failed() {
    let server = serve_pages(&[
        ("/", "<video controls src=/a.mp4></video>"),
        ("/none", "<video></video>"),
    ]);
    let mut session = open_plain(&server);
    let stand_in = StandIn::new("failed");
    stand_in.install("yt-dlp");
    session.viewer.player = stand_in.player();
    session.until("the page", is_quiet);
    stand_in.fail(2);
    session.press("v");
    stand_in.told();
    session.until_shown("mpv could not play a.mp4");
    // This is what it says if the user closes it.
    for code in [0, 4] {
        stand_in.fail(code);
        session.press("v");
        stand_in.told();
        let problem = session.viewer.player.problem();
        let problem = async { tokio::time::timeout(Duration::from_millis(200), problem).await };
        assert!(session.runtime.block_on(problem).is_err(), "{code}");
    }
    session.viewer.open(server.join("/none").unwrap());
    session.until("the other page", |viewer| {
        is_quiet(viewer) && viewer.tab.current == 1
    });
    stand_in.fail(2);
    session.press("v");
    stand_in.told();
    session.until_shown("mpv found nothing to play on this page");
}

#[test]
fn a_file_can_be_played_instead_of_saved() {
    let (server, _) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        match path {
            "/" => "200 OK\r\nContent-Type: text/html\r\n\r\n<a href=/film>Film</a> <a href=/zip>Zip</a>"
                .to_owned(),
            "/film" => "200 OK\r\nContent-Type: video/mp4\r\n\r\n\0\0\0\x20ftypisom\0\0".to_owned(),
            _ => "200 OK\r\nContent-Type: application/zip\r\n\r\nPK\x03\x04\0\0\0".to_owned(),
        }
    });
    let mut session = open_plain(&server);
    let (stand_in, folder) = (StandIn::new("offer"), crate::files::Temp::new("offer-down"));
    session.viewer.player = stand_in.player();
    session.viewer.folder = Some(folder.0.clone());
    session.until("the page", is_quiet);
    session.pick("Zip");
    session.until_shown("Save zip.zip");
    assert!(screen(&session.viewer).contains("(y: yes, n: no)"));
    session.press("v");
    assert!(matches!(session.viewer.mode, Mode::Confirm(_)));
    session.press("n");
    session.pick("Film");
    session.until_shown("Save film.mp4");
    assert!(screen(&session.viewer).contains("(y: yes, n: no, v: play it)"));
    session.press("v");
    let told = stand_in.told();
    assert_eq!(told.last().unwrap(), &format!("{server}film"));
    assert!(told.contains(&format!("--referrer={server}")), "{told:?}");
    assert!(matches!(session.viewer.mode, Mode::Normal));
    assert!(session.viewer.downloads.is_empty() && !folder.0.exists());
}

#[test]
fn pages_say_what_to_play_but_cannot_start_it() {
    let server = serve_pages(&[(
        "/",
        "<div id=player><video id=v width=160 height=16></video></div><button id=quiet>Quiet</button><button id=late>Late</button>\
         <p id=out>none</p><script>\
         const clip = v; const start = () => clip.play().then(() => {}, (e) => { out.textContent = `${e.name} ${clip.currentSrc.split('/').pop()}`; });\
         player.onclick = () => { clip.muted = false; clip.src = '/a.mp4'; start(); };\
         quiet.onclick = () => { clip.muted = true; clip.src = '/b.mp4'; start(); };\
         late.onclick = () => { clip.remove(); clip.muted = false; clip.src = '/c.mp4'; start(); };\
         start();</script>",
    )]);
    let mut session = Session::open(&server);
    let stand_in = StandIn::new("scripts");
    session.viewer.player = stand_in.player();
    // Without the user, it does not even say anything.
    session.until_shown("NotAllowedError ");
    assert_eq!(message(&session.viewer), "");
    session.pick("Quiet");
    session.until_shown("NotAllowedError b.mp4");
    assert_eq!(message(&session.viewer), "");
    session.pick("▶ Video");
    session.until_shown("Press v to play this in mpv");
    session.until_shown("NotAllowedError a.mp4");
    assert!(!stand_in.is_started());
    session.press("v");
    assert_eq!(stand_in.played(), format!("{server}a.mp4"));
    // This one is not part of the page anymore, so there would be nothing to play.
    session.press("j");
    session.pick("Late");
    session.until_shown("NotAllowedError c.mp4");
    assert_eq!(message(&session.viewer), "");
}

#[test]
fn videos_in_frames_are_played() {
    let server = serve_pages(&[
        (
            "/",
            "<p>Around</p><iframe src=FAR/inner height=64 width=320></iframe><p>After</p>",
        ),
        (
            "/inner",
            "<video controls width=160 height=160 src=/in.mp4></video><video src=/below.mp4></video>",
        ),
    ]);
    let mut session = open_plain(&server);
    let stand_in = StandIn::new("frame");
    session.viewer.player = stand_in.player();
    session.until("the frame", |viewer| {
        is_quiet(viewer) && !viewer.page().unwrap().borrow().painting.media.is_empty()
    });
    let page = session.viewer.page().unwrap();
    let far = server.as_str().replace("127.0.0.1", "localhost");
    let areas: Vec<_> = (page.borrow().painting.media.iter())
        .map(|media| media.area.clone().unwrap())
        .collect();
    let rows = page.borrow().painting.grid.height();
    assert!(areas.iter().all(|area| area.rows.end <= rows), "{areas:?}");
    session.press("v");
    let told = stand_in.told();
    assert_eq!(told.last().unwrap(), &format!("{far}in.mp4"));
    assert!(told.contains(&format!("--referrer={far}inner")), "{told:?}");
}

#[test]
fn scripts_can_change_the_preview_picture() {
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(40, 40)
        .write_to(&mut picture, image::ImageFormat::Png)
        .unwrap();
    let (server, _) = serve_with(move |request| {
        let is_page = request.starts_with("GET / ");
        let html = "<video id=v width=160 height=64></video><button id=add>Add</button><button id=end>End</button><script>\
                    add.onclick = () => { v.poster = '/new.png'; }; end.onclick = () => v.removeAttribute('poster');</script>";
        let (kind, body) = match is_page {
            true => ("text/html", html.as_bytes()),
            false => ("image/png", picture.get_ref().as_slice()),
        };
        let head = format!("200 OK\r\nContent-Type: {kind}\r\n\r\n");
        [head.as_bytes(), body].concat()
    });
    let mut session = Session::open(&server);
    let pictures = |viewer: &Viewer| {
        let page = viewer.page()?;
        let page = page.borrow();
        let spots = page.painting.grid.images_in(0..12);
        let sources = spots.iter().map(|spot| page.painting.image(spot.id));
        Some(
            sources
                .map(|it| it.unwrap().1.to_owned())
                .collect::<Vec<_>>(),
        )
    };
    let color = |viewer: &Viewer| {
        let page = viewer.page().unwrap();
        page.borrow().painting.grid.background(10, 1)
    };
    session.until_shown("▶ Video");
    assert_eq!(pictures(&session.viewer).unwrap(), [""; 0]);
    assert_eq!(color(&session.viewer), [51; 3]);
    session.pick("Add");
    session.until("the picture", |viewer| {
        pictures(viewer).is_some_and(|all| all.len() == 1 && all[0].ends_with("/new.png"))
    });
    assert_eq!(color(&session.viewer), [0; 3]);
    session.until_shown("▶ Video");
    session.pick("End");
    session.until("no picture", |viewer| pictures(viewer).unwrap().is_empty());
    assert_eq!(color(&session.viewer), [51; 3]);
}

#[test]
fn frames_that_change_have_their_videos_only_once() {
    let server = serve_pages(&[
        (
            "/",
            "<div style='height: 32px; overflow: hidden'><iframe src=/inner height=320 width=320></iframe></div>",
        ),
        (
            "/inner",
            "<video style='display: block' width=160 height=16 src=/a.mp4></video><button id=b>Add</button><b id=p></b>\
             <div id=far style='position: absolute; top: 240px'><video width=160 height=16 src=/far.mp4></video></div>\
             <script>b.onclick = () => { p.textContent += '+'; };</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("Add");
    for signs in ["+", "++", "+++"] {
        session.pick("Add");
        session.until_shown(signs);
    }
    let page = session.viewer.page().unwrap();
    let page = page.borrow();
    let found: Vec<_> = (page.painting.media.iter())
        .map(|media| (media.source.as_deref().unwrap(), media.area.clone()))
        .collect();
    // The page cuts the frame off above the second one.
    let area = Area {
        cols: 0..20,
        rows: 0..1,
    };
    assert_eq!(found, [("/a.mp4", Some(area)), ("/far.mp4", None)]);
}
