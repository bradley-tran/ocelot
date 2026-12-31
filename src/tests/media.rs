//! Videos and sounds, and what a page looks like with them.

use super::*;
use crate::media::Media;
use crate::paint::Area;

/// The addresses of everything to play on a page.
fn sources(html: &str) -> Vec<Option<String>> {
    let media = open(html, 80).painting.media;
    media.into_iter().map(|media| media.source).collect()
}

fn source(html: &str) -> Option<String> {
    let sources = sources(html);
    assert_eq!(sources.len(), 1, "{sources:?}");
    sources.into_iter().next().unwrap()
}

#[test]
fn the_best_version_of_a_video_is_played() {
    for (html, best) in [
        ("<video src=' a.mp4 '></video>", "a.mp4"),
        (
            "<video src=a.mp4><source src=b.mp4 size=2000></video>",
            "a.mp4",
        ),
        (
            "<video><source src=a.webm><source src=b.mp4></video>",
            "a.webm",
        ),
        // Pages have their own ways to say how good a version is.
        (
            "<video><source src=low.mp4 size=360><source src=high.mp4 size=1080><source src=mid.mp4 size=720></video>",
            "high.mp4",
        ),
        (
            "<audio><source src=a.mp3 label=128k><source src=b.mp3 label=320k></audio>",
            "b.mp3",
        ),
        (
            "<video><source src=a.mp4 data-height=720><source src=b.mp4 data-height=1080p></video>",
            "b.mp4",
        ),
        // A list of parts is only worth it if it has more to offer.
        (
            "<video><source src=a.m3u8?x=1><source src=b.mp4></video>",
            "b.mp4",
        ),
        (
            "<video><source src=a.MPD label=1080p><source src=b.mp4 label=480p></video>",
            "a.MPD",
        ),
        (
            "<video><div><source src='blob:https://a.test/1'><source src=''><source src=c.mp4></div></video>",
            "c.mp4",
        ),
    ] {
        assert_eq!(source(html).as_deref(), Some(best), "{html}");
    }
    for html in [
        "<video></video>",
        "<video src='blob:https://a.test/1'></video>",
        // What a script has put there counts, even if it only works in the page.
        "<video src='blob:https://a.test/1'><source src=old.mp4></video>",
        "<video src></video>",
        "<audio><source></audio>",
    ] {
        assert_eq!(source(html), None, "{html}");
    }
}

#[test]
fn pages_can_tell_about_a_video_that_is_not_there() {
    for (html, found) in [
        (
            "<meta property=og:video content=https://a.test/a.mp4>",
            "https://a.test/a.mp4",
        ),
        (
            "<meta property=og:video content=https://a.test/player><meta property=og:video:url content=https://a.test/b.webm?x>",
            "https://a.test/b.webm?x",
        ),
        ("<link itemprop=contentUrl href=/c.mp4>", "/c.mp4"),
        ("<meta itemprop=contentUrl content=/c.m3u8>", "/c.m3u8"),
        (
            r#"<script type=application/ld+json>{"contentUrl": "https://a.test/text", "video": {"contentUrl" :
                "https:\/\/a.test\/\u00e9-1.mp4", "x": 1}}</script>"#,
            "https://a.test/é-1.mp4",
        ),
    ] {
        assert_eq!(source(html).as_deref(), Some(found), "{html}");
        // The player that has it comes with scripts, so it is not known here what is in there.
        let with_player = format!("{html}<video></video>");
        assert_eq!(sources(&with_player), [None, Some(found.to_owned())]);
        let with_video = format!("{html}<video src=x.mp4></video>");
        assert_eq!(sources(&with_video), [Some("x.mp4".to_owned())]);
    }
    for html in [
        "<meta property=og:image content=/a.mp4>",
        "<meta property=og:video content=https://a.test/watch>",
        r#"<script type=application/ld+json>{"contentUrl": "/a.mp4</script>"#,
        r#"<script type=application/ld+json>{"contentUrl": "/a\x.mp4"}</script>"#,
        r#"<script type=application/ld+json>{"contentUrl": "/a\u12</script>"#,
        r#"<script type=application/ld+json>{"contentUrl": ["/a.mp4"]}</script>"#,
        r#"<script>var x = {"contentUrl": "/a.mp4"}</script>"#,
    ] {
        assert_eq!(sources(html), [], "{html}");
    }
}

#[test]
fn players_say_what_they_are() {
    let page = open(
        "<style>* { margin: 0 } video { display: block }</style><video width=160 height=80 src=a.mp4>For old browsers</video>\
         <video width=24 height=32></video><audio controls style='width: 240px' src=b.mp3>Old</audio><audio src=c.mp3>Hidden</audio>\
         <video style='display: none' src=d.mp4></video><audio hidden controls src=e.mp3></audio><p>End",
        80,
    );
    let text = page.painting.grid.to_text();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines[2], "      ▶ Video");
    assert_eq!(lines[5].trim(), "▶");
    assert_eq!(lines[7], " ▶ Audio");
    assert!(!text.contains("ld") && text.contains("End"), "{text}");
    let grid = &page.painting.grid;
    assert_eq!(grid.background(0, 0), [51; 3]);
    assert_eq!(grid.background(20, 0), [255; 3]);
    assert_eq!(grid.background(7, 2), [0; 3]);
    assert_eq!(
        [8, 9].map(|col| grid.background(col, 7)),
        [[0; 3], [255; 3]]
    );
    let areas: Vec<_> = (page.painting.media.iter())
        .map(|media| media.area.clone())
        .collect();
    let area = |cols, rows| Some(Area { cols, rows });
    let sound = area(0..30, 7..8);
    assert_eq!(
        areas,
        [area(0..20, 0..5), area(0..3, 5..7), sound, None, None, None]
    );
}

#[test]
fn a_page_can_have_its_text_on_a_video() {
    let hero = |inside: &str| {
        let html = format!(
            "<style>* {{ margin: 0 }} div {{ position: relative; height: 80px; color: #fff }}
             video, p {{ position: absolute; top: 0; left: 0; width: 320px; height: 80px }}
             p {{ text-align: center; top: 32px }}</style><div><video src=a.mp4></video>{inside}</div>"
        );
        open(&html, 80).painting
    };
    let plain = hero("");
    assert_eq!(
        plain.grid.to_text().lines().nth(2).unwrap().trim(),
        "▶ Video"
    );
    let covered = hero("<p>Welcome to our site</p>");
    let text = covered.grid.to_text();
    assert_eq!(text.trim(), "Welcome to our site");
    // There is no trace of what was there before.
    for col in 0..40 {
        assert_eq!(covered.grid.background(col, 2), [51; 3], "{col}");
    }
    let half = hero("<p style='left: 160px; width: 160px; height: 16px; background: #f00'></p>");
    assert_eq!(half.grid.to_text().trim(), "");
    assert_eq!(half.grid.background(19, 2), [51; 3]);
    assert_eq!(half.grid.background(20, 2), [255, 0, 0]);
    // It can be played in any case.
    for painting in [plain, covered, half] {
        assert_eq!(painting.media.len(), 1);
        assert!(painting.media[0].area.is_some() && painting.is_valid());
    }
}

#[test]
fn players_do_what_the_page_wants_unless_they_have_controls() {
    let action = |html: &str| {
        let page = open(&format!("<style>* {{ margin: 0 }}</style>{html}"), 80);
        let id = page.painting.grid.action_at(1, 8);
        // The name on it does the same as the rest.
        assert_eq!(id, page.painting.grid.action_at(0, 0));
        id.map(|id| page.painting.action(id).unwrap().1.clone())
    };
    let play = || Some(Action::Play("a.mp4".into()));
    let video = "<video width=160 height=48 src=a.mp4></video>";
    let with_controls = video.replace("src", "controls src");
    let link = Action::Open {
        address: "/x".into(),
        window: String::new(),
    };
    assert_eq!(action(video), play());
    assert_eq!(action(&with_controls), play());
    assert_eq!(action(&format!("<a href=/x>{video}</a>")), Some(link));
    assert_eq!(action(&format!("<a href=/x>{with_controls}</a>")), play());
    assert_eq!(action("<video width=160 height=48 controls></video>"), None);
}

#[test]
fn made_up_players_are_not_shown() {
    let mut page = open("<video src=a.mp4></video>", 80);
    assert!(page.painting.is_valid());
    let height = page.painting.grid.height();
    for (cols, rows) in [(0..81, 0..1), (0..1, 0..height + 1)] {
        page.painting.media = vec![Media {
            node: None,
            is_sound: false,
            area: Some(Area { cols, rows }),
            source: None,
        }];
        assert!(!page.painting.is_valid());
    }
}

#[test]
fn videos_show_their_preview_pictures() {
    let photo = two_halves(160, 160, image::ImageFormat::Png);
    let (server, _requests) = serve_with(move |request| {
        let (kind, body) = match request.starts_with("GET / ") {
            true => (
                "text/html",
                b"<body style='margin:0'><video controls style='display:block' width=160 height=160 poster=/a.png src=/a.mp4></video>".to_vec(),
            ),
            false => ("image/png", photo.clone()),
        };
        let head = format!("200 OK\r\nContent-Type: {kind}\r\n\r\n");
        [head.as_bytes(), &body].concat()
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let load = page::Loader::forgetful().load(Request::get(server), manner(20));
    let page = runtime.block_on(load).unwrap();
    assert_eq!(
        [1, 8].map(|row| is_red(&page, 5, row)),
        [Some(true), Some(false)]
    );
    let painting = &page.painting;
    let text = painting.grid.to_text();
    assert!(text.contains("▶ Video"), "{text}");
    // Opening its picture has nothing to do with playing it.
    let pictures = painting.grid.images_in(0..10);
    let pictures = pictures
        .iter()
        .map(|spot| painting.image(spot.id).unwrap().1);
    assert_eq!(pictures.collect::<Vec<_>>(), ["/a.png"]);
    assert_eq!(painting.media[0].source.as_deref(), Some("/a.mp4"));
}

#[test]
fn sounds_in_a_split_table_are_everywhere_that_they_show() {
    let row = |name: &str, value: &str| {
        let values: String = (1..=7).map(|i| format!("<td>{value}{i}")).collect();
        format!("<tr><th>{name}{values}")
    };
    let rows = row("Name", "Mon") + &row("<audio controls src=a.mp3></audio>", "11.");
    let page = open(&format!("<table>{rows}</table>"), 30);
    let text = page.painting.grid.to_text();
    let places: Vec<_> = (text.lines().enumerate())
        .filter(|(_, line)| line.contains("▶ Audio"))
        .map(|(row, _)| row)
        .collect();
    assert!(places.len() > 1, "{text}");
    let media = &page.painting.media;
    let rows: Vec<_> = (media.iter())
        .map(|media| media.area.as_ref().unwrap().rows.start)
        .collect();
    assert_eq!(rows, places);
    assert!(media.iter().all(|it| it.source.as_deref() == Some("a.mp3")));
}
