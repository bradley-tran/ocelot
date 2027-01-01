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
            versions: Vec::new(),
            is_clip: false,
            loops: false,
            fills: false,
            is_hidden: false,
        }];
        assert!(!page.painting.is_valid());
    }
}

#[test]
fn what_is_partly_beyond_the_edges_does_not_make_a_page_invalid() {
    let size = "display:block;width:320px;height:64px";
    let video = format!("<video src=a.mp4 style='{size}'></video>");
    let hidden = format!("<video src=a.mp4 muted style='{size};opacity:0'></video>");
    for thing in [
        &video,
        &hidden,
        &format!("<input style='{size}'>"),
        &format!("<textarea style='{size}'></textarea>"),
        &format!("<input type=range style='{size}'>"),
        &format!("<a href=/x style='{size}'>Link</a>"),
        &format!("<div style='{size};overflow:auto'><p style='width:900px'>{video}</div>"),
        &format!("<iframe srcdoc=x style='{size}'></iframe>"),
    ] {
        for place in [
            "left:480px;top:0",
            "left:900px;top:0",
            "left:-160px;top:0",
            "left:-900px;top:0",
            "left:0;top:-32px",
            "left:0;top:900px",
        ] {
            for around in ["", "<div style='height:40px;overflow:hidden'>"] {
                let html = format!("{around}<div style='position:absolute;{place}'>{thing}</div>");
                let page = open(&html, 80);
                assert!(page.painting.is_valid(), "{place}: {html}");
            }
        }
    }
    let area = |place: &str| {
        let html = format!("<div style='position:absolute;top:0;{place}'>{video}</div>");
        open(&html, 80).painting.media.remove(0).area
    };
    assert_eq!(area("left:480px").unwrap().cols, 60..80);
    assert_eq!(area("left:-160px").unwrap().cols, 0..20);
    assert_eq!(area("left:900px"), None);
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

#[test]
fn pages_tell_how_high_the_versions_of_a_video_are() {
    let versions = |html: &str| {
        let media = open(html, 80).painting.media.remove(0);
        let versions = media.versions.into_iter();
        versions
            .map(|(height, source)| format!("{height} {source}"))
            .collect::<Vec<_>>()
    };
    let html = "<video><source src=c-hd_1920_1080_25fps.mp4><source src=c-sd_640_360_30fps.mp4><source src=c.mp4></video>";
    let wanted = [
        "360 c-sd_640_360_30fps.mp4",
        "1080 c-hd_1920_1080_25fps.mp4",
    ];
    assert_eq!(versions(html), wanted);
    assert_eq!(source(html).as_deref(), Some("c-hd_1920_1080_25fps.mp4"));
    let html = "<video><source src=/a/1080p/x.mp4 size=720><source src=x-480p.webm><source src=y-480.mp4></video>";
    assert_eq!(versions(html), ["480 x-480p.webm", "720 /a/1080p/x.mp4"]);
    for (names, count) in [
        (["a-240.mp4", "a-1080.mp4?x=720"], 2),
        (["1280x720.mp4", "854x480.mp4"], 2),
        // These numbers mean something else.
        (["a2160.mp4", "b-17.mp4"], 0),
        (["2024-11-05-cat.mp4", "cat-1234567.mp4"], 0),
        (["v720.mp4", "cat_mp4.mp4"], 0),
    ] {
        let sources = names.map(|name| format!("<source src='{name}'>")).concat();
        assert_eq!(
            versions(&format!("<video>{sources}</video>")).len(),
            count,
            "{names:?}"
        );
    }
    assert!(
        versions("<video src=a-720.mp4><source src=b-480.mp4><source src=b-360.mp4></video>")
            .is_empty()
    );
}

#[test]
fn videos_without_sound_are_clips() {
    let html = |rest: &str| {
        format!("<video src=a.mp4 {rest} style='display:block;width:160px;height:80px'></video>")
    };
    let look = |html: &str| {
        let media = open(html, 80).painting.media.remove(0);
        (
            media.is_clip,
            media.loops,
            media.area.is_some(),
            media.is_hidden,
        )
    };
    assert_eq!(look(&html("")), (false, false, true, false));
    assert_eq!(look(&html("muted loop")), (true, true, true, false));
    for (fit, fills) in [("cover", true), ("contain", false), ("fill", false)] {
        let html =
            html("muted").replace("display:block", &format!("display:block;object-fit:{fit}"));
        assert_eq!(open(&html, 80).painting.media[0].fills, fills, "{fit}");
    }
    // Many pages show them only while the mouse is there.
    for hidden in ["opacity:0", "visibility:hidden"] {
        let html = html("muted").replace("display:block", &format!("display:block;{hidden}"));
        assert_eq!(look(&html), (true, false, true, true), "{hidden}");
    }
    assert_eq!(
        look("<video src=a.mp4 muted style='display:none'></video>"),
        (true, false, false, false)
    );
    // The box around it can be what cannot be seen, but not a whole dialog.
    let around = |style: &str| {
        format!(
            "<div style='{style}'><div style='opacity:0'>{}</div></div>",
            html("muted")
        )
    };
    assert_eq!(look(&around("width:160px")), (true, false, true, true));
    let dialog = format!(
        "<div style='opacity:0;height:600px'>{}</div>",
        html("muted")
    );
    assert_eq!(look(&dialog), (true, false, false, false));
}
