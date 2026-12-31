//! Which version of a picture is shown, and pictures that pages leave to their scripts.

use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;

use super::*;
use crate::avif::tests::CORNERS;

/// A picture in one color, as a `data:` address.
fn plain(color: &str, width: u32, height: u32) -> String {
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}'>\
        <rect width='{width}' height='{height}' fill='{color}'/></svg>"
    );
    let svg = svg.replace('<', "%3C").replace('>', "%3E");
    let svg = svg.replace('\'', "%27");
    format!("data:image/svg+xml,{}", svg.replace(' ', "%20"))
}

/// The color of the picture on a page, and how many columns and rows it has. RED, GREEN and BLUE stand for
/// pictures with 80 by 64 pixels.
fn shown(html: &str) -> (&'static str, usize, usize) {
    let html = [("RED", "red"), ("GREEN", "lime"), ("BLUE", "blue")]
        .iter()
        .fold(html.to_owned(), |html, (word, color)| {
            html.replace(word, &plain(color, 80, 64))
        });
    let page = load(
        &format!("<style>img {{ display: block }}</style>{html}"),
        40,
    );
    let grid = &page.painting.grid;
    let color = grid.background(0, 0);
    let cols = backgrounds(grid, 0);
    let cols = cols.iter().take_while(|other| **other == color).count();
    let rows = (0..grid.height() as i64).take_while(|row| grid.background(0, *row) == color);
    let name = match color {
        [255, 0, 0] => "red",
        [0, 255, 0] => "green",
        [0, 0, 255] => "blue",
        _ => "nothing",
    };
    (name, cols, rows.count())
}

#[test]
fn pictures_are_only_as_detailed_as_cells_need() {
    // A cell only shows two pixels beside each other, so half of the usual ones are enough.
    let image = |attrs: &str| shown(&format!("<img {attrs}>"));
    assert_eq!(image("src='RED'"), ("red", 10, 4));
    assert_eq!(image("src='RED' srcset='BLUE 2x'"), ("red", 10, 4));
    assert_eq!(image("src='RED' srcset='BLUE, GREEN 2x'"), ("blue", 10, 4));
    // The picture stays as large as the page wants it.
    assert_eq!(image("srcset='RED 2x, BLUE 4x'"), ("red", 5, 2));
    assert_eq!(image("srcset='RED 0.25x, BLUE 0.5x'"), ("blue", 20, 8));
    let widths = "srcset='RED 40w, GREEN 80w, BLUE 160w'";
    assert_eq!(image(&format!("{widths} sizes=160px")), ("green", 20, 8));
    assert_eq!(
        image(&format!(
            "{widths} sizes='(min-width: 9999px) 160px, calc(40px + 40px)'"
        )),
        ("red", 20, 8)
    );
    // The window has 320 pixels.
    assert_eq!(image(widths), ("blue", 20, 8));
    // Nothing else is there if this cannot be read.
    assert_eq!(
        image("src='RED' srcset='BLUE 1z, GREEN 5w 5x 5q'"),
        ("red", 10, 4)
    );
}

#[test]
fn pictures_come_in_a_kind_and_shape_that_suits() {
    let picture = |inner: &str| shown(&format!("<picture>{inner}</picture>")).0;
    let kinds =
        "<source type=image/avif srcset='RED'><source type='image/webp; x=y' srcset='BLUE'>";
    assert_eq!(picture(&format!("{kinds}<img src='GREEN'>")), "blue");
    let shapes = "<source media='(max-width: 100px)' srcset='RED'>\
        <source media='(min-width: 100px)' srcset='BLUE'>";
    assert_eq!(picture(&format!("{shapes}<img src='GREEN'>")), "blue");
    let useless = "<source src='RED'><source media='(max-width: 9px)' srcset='RED'><i></i>";
    assert_eq!(picture(&format!("{useless}<img src='GREEN'>")), "green");
    assert_eq!(picture("<img src='GREEN'><source srcset='RED'>"), "green");
    let elsewhere = "<div><source srcset='RED'><img src='GREEN'></div>";
    assert_eq!(shown(elsewhere).0, "green");
}

#[test]
fn versions_of_pictures_have_their_own_size() {
    let html = "<picture><source srcset='BLUE' width=160 height=32><img src='RED' width=32 height=32></picture>";
    assert_eq!(shown(html), ("blue", 20, 2));
    let html = "<picture><source srcset='BLUE'><img src='RED' width=32 height=32></picture>";
    assert_eq!(shown(html), ("blue", 4, 2));
    // Room is there before the picture is.
    let html = "<style>img { display: block; width: 80px; height: auto }</style><picture>\
        <source srcset=a.png width=100 height=100><img src=b.png width=100 height=20></picture>after";
    assert_eq!(render(html, 20).to_text(), "\n\n\n\n\nafter\n");
}

/// The addresses of the pictures that a page shows if it runs no scripts.
fn pictures(html: &str) -> Vec<String> {
    let html = format!("<style>img {{ display: block; width: 80px; height: 32px }}</style>{html}");
    open(&html, 20).painting.images
}

#[test]
fn pictures_need_no_scripts() {
    let dot = "data:image/gif;base64,R0lGODlhAQABAAAAACw=";
    for (html, expected) in [
        ("<img data-src=a.png>", "a.png"),
        (&*format!("<img src='{dot}' data-original=a.png>"), "a.png"),
        ("<img class=lazyload src=dot.gif data-src=a.png>", "a.png"),
        ("<img src=a.png data-src=b.png>", "a.png"),
        ("<img data-srcset='a.png 1x'>", "a.png"),
        (
            &*format!("<img srcset='{dot} 1w' data-src=a.png class=lazy>"),
            "a.png",
        ),
        (
            "<picture><source data-srcset=a.png><img data-src=b.png></picture>",
            "a.png",
        ),
        ("<img data-src=/x_{width}.png>", "/x_480.png"),
        (
            "<img data-src='{{ picture }}' data-original=a.png>",
            "a.png",
        ),
        ("<a-picture src=a.png><img></a-picture>", "a.png"),
        // These start out invisible, and would only fade in with a script.
        (
            "<style>img { opacity: 0; visibility: hidden }</style><img data-src=a.png>",
            "a.png",
        ),
    ] {
        assert_eq!(pictures(html), [expected], "{html}");
    }
}

#[test]
fn pictures_for_browsers_without_scripts_come_once() {
    let again = |noscript: &str| {
        pictures(&format!(
            "<p><img class=lazy src=dot.gif data-src=a.png><noscript>{noscript}</noscript></p>"
        ))
    };
    assert_eq!(again("<img src=a.png>"), ["a.png"]);
    assert_eq!(again("<img src=other.png>"), ["other.png"]);
    // This only counts visitors.
    assert_eq!(
        again("<img src=count.gif width=1 height=1 style='display:none'>"),
        ["a.png"]
    );
    assert_eq!(
        pictures("<img data-src=a.png><p>text</p><noscript><img src=a.png></noscript>"),
        ["a.png"]
    );
}

#[test]
fn icon_fonts_do_not_show_the_names_of_icons() {
    let icon = |font: &str, name: &str| {
        lines(
            &format!("<p>Docs <i style='font-family: \"{font}\"'>{name}</i>!</p>"),
            30,
        )
    };
    for font in [
        "Material Icons",
        "Material Icons Outlined",
        "Material Symbols Rounded",
        "Google Symbols",
        "Google Material Icons",
    ] {
        assert_eq!(icon(font, "arrow_drop_down"), ["Docs ▾!"], "{font}");
    }
    assert_eq!(icon("Material Icons", " star "), ["Docs ★!"]);
    // Nothing looks like this one.
    assert_eq!(icon("Material Icons", "sports_kabaddi"), ["Docs !"]);
    assert_eq!(icon("Material Icons", "Two words"), ["Docs Two words!"]);
    assert_eq!(icon("Iconic", "star"), ["Docs star!"]);
    // Some fonts draw icons for letters that hardly any page needs.
    assert_eq!(icon("docons", "\u{ff33}"), ["Docs !"]);
    assert_eq!(icon("Noto Sans", "\u{ff33}"), ["Docs \u{ff33}!"]);
    // The word on a link is what it is called, and not the name of its picture.
    let link = "<a href=x aria-label=Books style='display: inline-block; width: 64px'><i style='font-family: Material Icons'>menu_book</i></a>";
    assert_eq!(lines(link, 30), [" Books"]);
}

#[test]
fn edges_to_drag_have_no_names() {
    let edge = |cursor: &str| {
        let html = format!(
            "<a href=x title=Resize style='display: block; width: 8px; height: 96px; cursor: {cursor}'></a>"
        );
        lines(&html, 30).concat().trim().to_owned()
    };
    assert_eq!(edge("pointer"), "Resize");
    assert_eq!(edge("ew-resize"), "");
}

/// Answers with a picture in a format that only another process can decode, or with a page.
fn serve_corners(page: &'static str) -> (Url, Receiver<String>) {
    serve_with(move |request| {
        let (kind, body) = match request.split(' ').nth(1).unwrap_or_default() {
            "/" => ("text/html", page.as_bytes()),
            "/unknown" => ("application/octet-stream", CORNERS),
            // Many servers name the format that the page has asked for.
            "/wrong.jpg" => ("image/jpeg", CORNERS),
            "/broken.avif" => ("image/avif", &CORNERS[..CORNERS.len() - 60]),
            _ => ("image/avif", CORNERS),
        };
        let head = format!("200 OK\r\nContent-Type: {kind}\r\n\r\n");
        [head.as_bytes(), body].concat()
    })
}

/// The colors in the corners of an area of 8 by 2 cells.
fn corners(page: &Page, col: usize, row: usize) -> [&'static str; 4] {
    let grid = &page.painting.grid;
    [(0, 0), (7, 0), (0, 1), (7, 1)].map(|(right, down)| {
        let color = grid.background((col + right) as i64, (row + down) as i64);
        match color.map(|part| part > 128) {
            [true, false, false] => "red",
            [false, true, false] => "green",
            [false, false, true] => "blue",
            [true, true, true] => "white",
            _ => "something else",
        }
    })
}

#[test]
fn pictures_that_nobody_has_asked_for_are_shown_too() {
    let (server, requests) = serve_corners(
        "<body style='margin: 0'><style>img, iframe, canvas { display: block }</style>\
         <img src=/a.avif><img src=/wrong.jpg><img src=/broken.avif>\
         <iframe src=/c.avif width=64 height=32 style='border: 0'></iframe>\
         <canvas width=64 height=32></canvas><p>wait</p><pre></pre>\
         <script>\
         const image = new Image();\
         image.onload = () => {\
           document.querySelector('canvas').getContext('2d').drawImage(image, 0, 0);\
           document.querySelector('p').textContent = image.naturalWidth + ' x ' + image.naturalHeight;\
         };\
         image.src = '/d.avif';\
         fetch('/e.avif').then((answer) => answer.arrayBuffer()).then((file) => {\
           document.querySelector('pre').textContent = file.byteLength + ' bytes';\
         });\
         </script>",
    );
    let all = ["red", "green", "blue", "white"];
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for (scripts, rows) in [
        (page::Allow::None, &[0, 2, 4][..]),
        (page::Allow::All, &[0, 2, 4, 6]),
    ] {
        let mut manner = manner(40);
        manner.scripts = scripts;
        let load = page::Loader::forgetful().load(Request::get(server.clone()), manner);
        let page = runtime.block_on(async {
            let mut page = load.await.unwrap();
            crate::finish(&mut page).await.unwrap();
            page
        });
        let text = page.painting.grid.to_text();
        for row in rows {
            assert_eq!(corners(&page, 0, *row), all, "{row}\n{text}");
        }
        // Scripts that read the file get what the server has sent.
        for result in ["64 x 32", "351 bytes"] {
            assert_eq!(text.contains(result), rows.len() == 4, "{text}");
        }
    }
    // Servers that have the same picture in another format should send that.
    for request in requests.try_iter() {
        assert!(!request.to_lowercase().contains("image/avif"), "{request}");
    }
}

#[test]
fn pages_can_contain_whole_pictures() {
    let data = BASE64_STANDARD.encode(CORNERS);
    let page = load(
        &format!("<img src='data:image/avif;base64,{data}' style='display: block'>"),
        40,
    );
    assert_eq!(corners(&page, 0, 0), ["red", "green", "blue", "white"]);
}

#[test]
fn opened_pictures_stay_as_they_are() {
    let (server, _requests) = serve_corners("");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let visit = |path: &str| {
        let request = Request::get(server.join(path).unwrap());
        let visit = page::Loader::forgetful().visit(request, manner(40), None);
        runtime.block_on(visit).unwrap()
    };
    for (path, title) in [
        ("/a.avif", "a.avif (64 × 32, 351 bytes)"),
        ("/unknown", "unknown.avif (64 × 32, 351 bytes)"),
    ] {
        let page::Visit::Page(page) = visit(path) else {
            panic!("{path} is not shown")
        };
        assert_eq!(page.title, title);
        // The picture is as wide as the window.
        let grid = &page.painting.grid;
        let colors = [(1, 1), (38, 1), (1, 8), (38, 8)];
        let colors = colors.map(|(col, row)| grid.background(col, row));
        let is_near = |one: [u8; 3], other: [u8; 3]| {
            one.iter()
                .zip(other)
                .all(|(one, other)| one.abs_diff(other) < 9)
        };
        let expected = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255; 3]];
        let mut pairs = colors.into_iter().zip(expected);
        assert!(pairs.all(|(one, other)| is_near(one, other)), "{colors:?}");
        // This is what the user gets when they save it or open it in another program.
        let bytes = &page.picture.as_ref().unwrap().bytes;
        assert_eq!(bytes, CORNERS);
        assert_eq!(crate::external::image_type(bytes), Some("avif"));
    }
    // It can still be saved.
    assert!(matches!(visit("/broken.avif"), page::Visit::File(_)));
}

/// The lines of a page whose pictures at `gone.png` are missing, without the spaces around them.
fn lines_without(html: &str) -> Vec<String> {
    let html = format!("<style>p {{ margin: 0 }}</style>{html}");
    let text = load(&html, 30).painting.grid.to_text();
    text.lines().map(|line| line.trim().to_owned()).collect()
}

#[test]
fn missing_pictures_have_their_description() {
    let long = "alt='A red house beside a river, with a boat in front of it'";
    let wrapped = [
        "A red house beside a river,",
        "with a boat in front of it",
        "End",
    ];
    // It takes the room that it needs, whatever was reserved for the picture.
    for (attributes, before, after) in [
        ("", "", ""),
        ("width=16 height=16", "", ""),
        ("width=200 height=160", "", ""),
        ("style='display: block'", "", ""),
        ("style='display: block; width: 3px; height: 200px'", "", ""),
        ("style='color: transparent; vertical-align: top'", "", ""),
        ("style='white-space: nowrap'", "", ""),
        ("style='display: block; text-indent: -900px'", "", ""),
        ("style='display: block; aspect-ratio: 1 / 2'", "", ""),
        (
            "style='display: block; min-width: 400px; max-height: 0'",
            "",
            "",
        ),
        (
            "style='display: block; max-width: 40px; min-height: 99px'",
            "",
            "",
        ),
        ("", "<a href=/x>", "</a>"),
        ("", "<div style='font-size: 0; line-height: 0'>", "</div>"),
        (
            "style='display: block'",
            "<div style='display: flex'>",
            "</div>",
        ),
    ] {
        let html = format!("{before}<img src=gone.png {long} {attributes}>{after}<p>End");
        assert_eq!(lines_without(&html), wrapped, "{html}");
    }
    let image = "<img src=gone.png alt=' the\n  green  arrow '>";
    assert_eq!(
        lines_without(&format!("<p>Press {image} twice")),
        ["Press the green arrow twice"]
    );
    // It stays in its line, wherever that is within a row.
    let steps =
        (0..16).map(|step| format!("<p style='margin-top: {step}.5px'>Press {image} twice"));
    let text = lines_without(&steps.collect::<String>());
    let written = text.iter().filter(|line| !line.is_empty());
    assert_eq!(
        written.collect::<Vec<_>>(),
        ["Press the green arrow twice"; 16]
    );
    let row = "<div style='display: flex'><img src=gone.png alt=Cat style='min-width: 150px'><b>beside</b></div>";
    assert_eq!(lines_without(row), ["Catbeside"]);
    // A box can be too narrow for a word.
    let image = "<img src=gone.png alt=Nasrullah>";
    assert_eq!(
        lines_without(&format!("<div style='width: 56px'>{image}</div>")),
        ["Nasrull", "ah"]
    );
    // Without a word for it, there is nothing to say.
    for html in [
        "<img src=gone.png>",
        "<img src=gone.png alt=''>",
        "<img src=gone.png alt=' '>",
        "<img src=gone.png alt=counter width=1 height=1>",
        "<img src=gone.png alt=decoration aria-hidden=true>",
        "<img src=gone.png alt=hidden style='display: none'>",
    ] {
        assert_eq!(
            lines_without(&format!("<p>One{html}two")),
            ["Onetwo"],
            "{html}"
        );
    }
    assert_eq!(lines_without("<p><img src='' alt=Empty>"), ["Empty"]);
}

#[test]
fn descriptions_are_not_repeated() {
    let image = "<img src=gone.png alt='Ann Lee'>";
    let tiny = "position: absolute; width: 1px; height: 1px; overflow: hidden";
    for (html, times) in [
        (format!("<p>{image}</p><p><b>Ann\n LEE</b> wrote</p>"), 1),
        (format!("<p>{image} <a href=/x>Ann Lee</a></p>"), 1),
        // These words are part of another text.
        (format!("<p>{image} is Ann Lee</p>"), 2),
        // This is about something else.
        (format!("<div>{image} Bob</div><div>Ann Lee</div>"), 2),
        // Two pictures are not each other's text.
        (format!("<p>{image} {image} wrote"), 2),
        // Nobody can see the text of these links, so the description has to be there.
        (format!("<a>{image}<b hidden>Ann Lee</b></a>"), 1),
        (format!("<a>{image}<b style='{tiny}'>Ann Lee</b></a>"), 1),
        (
            format!("<a>{image}<p style='clip-path: inset(50% 0)'>Ann Lee</p></a>"),
            1,
        ),
        (
            format!("<a>{image}<p style='clip-path: inset(0 50%)'>Ann Lee</p></a>"),
            1,
        ),
        (
            format!("<a>{image}<b style='clip-path: inset(0)'>Ann Lee</b></a>"),
            1,
        ),
    ] {
        let text = lines_without(&html).join(" ").to_lowercase();
        assert_eq!(text.matches("ann lee").count(), times, "{html}: {text}");
    }
}

#[test]
fn descriptions_look_like_pictures_and_belong_to_links() {
    let mut page = load(
        "<style>* { margin: 0 }</style><p>To <a href=/home><img src=gone.png alt='go home'></a> now</p>
        <div style='position: relative; width: 80px; height: 64px'><img src=gone.png alt='a cat on a mat' style='position: absolute; width: 100%; height: 100%'></div>",
        20,
    );
    let grid = &page.painting.grid;
    assert_eq!(
        grid.to_text().lines().collect::<Vec<_>>()[..3],
        ["To go home now", "a cat on a", "mat"]
    );
    let gray = grid.background(3, 0);
    assert_ne!(gray, [255; 3]);
    let gray_cols = |row| {
        let colors = backgrounds(grid, row).into_iter().enumerate();
        let cols = colors.filter(|(_, color)| *color == gray);
        cols.map(|(col, _)| col).collect::<Vec<_>>()
    };
    assert_eq!(gray_cols(0), Vec::from_iter(3..10));
    // The page has placed this one freely, so it keeps its size.
    for row in 1..5 {
        assert_eq!(gray_cols(row), Vec::from_iter(0..10), "{row}");
    }
    let is_link = |col| grid.action_at(0, col).is_some();
    assert!(is_link(3) && is_link(9) && !is_link(1));
    // The pictures can still be opened by themselves, for example if their server works again.
    let pictures = grid.images_in(0..5);
    let places: Vec<_> = pictures.iter().map(|spot| (spot.row, spot.col)).collect();
    assert_eq!(places, [(0, 3), (1, 0)]);
    assert_eq!(page.painting.images, ["gone.png", "gone.png"]);
    page.refit(40, 40, 0).unwrap();
    assert!(page.painting.grid.to_text().starts_with("To go home now\n"));

    // A link is still called what the page calls it.
    let hidden = "<a href=/x aria-label=More style='display: block; width: 80px; height: 16px'>\
        <img src=gone.png alt='A cat' style='display: block; opacity: 0'></a>";
    assert_eq!(lines_without(hidden), ["More"]);

    // It covers nothing around it, and is as easy to read as other text.
    let long = "<div style='position: relative; width: 80px; height: 32px'><img src=gone.png alt='a cat on a mat in the very sunny garden' \
        style='position: absolute; width: 100%; height: 100%; color: transparent'></div><p>After";
    assert_eq!(lines_without(long), ["a cat on a", "mat in the", "After"]);
    let color = |style: &str| {
        let page = load(&format!("<img src=gone.png alt=Cat style='{style}'>"), 20);
        page.painting.grid.to_ansi()
    };
    assert_eq!(color("color: transparent"), color(""));
}

#[test]
fn pictures_can_turn_out_to_be_missing_later() {
    let (answer, wait) = std::sync::mpsc::channel::<()>();
    let (server, _requests) = serve_with(move |request| {
        if request.starts_with("GET /gone.png") {
            let _ = wait.recv();
            return "404 Not Found\r\n\r\n";
        }
        "200 OK\r\nContent-Type: text/html\r\n\r\n<style>* { margin: 0 }</style>\
            <p>A <img src=/gone.png alt='green hill'>.<p>End"
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let manner = page::Manner {
        patience: Duration::ZERO,
        ..manner(40)
    };
    let loader = page::Loader::forgetful();
    let page = runtime.block_on(loader.load(Request::get(server), manner));
    let mut page = page.unwrap();
    // It may still come.
    assert_eq!(page.painting.grid.to_text().trim_end(), "A .\nEnd");
    answer.send(()).unwrap();
    let start = Instant::now();
    while !page.is_stale() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    for cols in [40, 14] {
        page.refit(cols, 40, 0).unwrap();
        let text = page.painting.grid.to_text();
        assert_eq!(text.trim_end(), "A green hill.\nEnd");
    }
}

#[test]
fn blocked_pictures_have_no_description() {
    let page = "200 OK\r\nContent-Type: text/html\r\n\r\n<style>* { margin: 0 }</style>\
        <p>A <img src=/banner.png alt='great offer'>.<p>B <img src=/gone.png alt=picture>.";
    let (server, _requests) = serve_with(move |request| match request {
        request if request.starts_with("GET / ") => page,
        _ => "404 Not Found\r\n\r\n",
    });
    let temp = Temp::new("blocked-pictures");
    let list = "[Adblock Plus 2.0]\n/banner.png$image\n";
    files::update(&temp.0.join("easylist.txt"), |_| Ok(Some(list.into()))).unwrap();
    let blocker = Blocker::open(Some(temp.0.clone()), Sites::open(None));
    let load = page::Loader::with(blocker).load(Request::get(server), manner(40));
    let page = tokio::runtime::Runtime::new().unwrap().block_on(load);
    let text = page.unwrap().painting.grid.to_text();
    assert_eq!(text.trim_end(), "A .\nB picture.");
}
