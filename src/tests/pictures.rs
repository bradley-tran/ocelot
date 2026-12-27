//! Which version of a picture is shown, and pictures that pages leave to their scripts.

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
    // The word on a link is what it is called, and not the name of its picture.
    let link = "<a href=x aria-label=Books style='display: inline-block; width: 64px'><i style='font-family: Material Icons'>menu_book</i></a>";
    assert_eq!(lines(link, 30), [" Books"]);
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
