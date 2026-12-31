//! Pages are dark if the user prefers that and they can be.

use tokio::runtime::Runtime;

use super::*;

const LIGHT: &str = "000000 on ffffff";
/// The colors of texts and of the page if it leaves both to the browser.
const DARK: &str = "e8e8e8 on 1e1e1e";

/// The colors of the first letter of a word.
#[track_caller]
fn color(grid: &Grid, word: &str) -> String {
    let rows = (0..grid.height()).map(|row| grid.text_in(row, 0..grid.cols));
    let place = rows.enumerate().find_map(|(row, text)| {
        let start = text.find(word)?;
        Some((text[..start].chars().count(), row))
    });
    let (col, row) = place.unwrap_or_else(|| panic!("{word:?} in {}", grid.to_text()));
    let [text, under] = grid
        .colors(col, row)
        .map(|[r, g, b]| format!("{r:02x}{g:02x}{b:02x}"));
    format!("{text} on {under}")
}

fn dark(cols: usize) -> page::Manner {
    page::Manner {
        is_dark: true,
        ..manner(cols)
    }
}

/// The colors of the word on a page for people who prefer light pages, and for others.
#[track_caller]
fn both(html: &str) -> [String; 2] {
    [manner(40), dark(40)].map(|manner| color(&load_as(html, manner).painting.grid, "word"))
}

#[test]
fn pages_follow_what_the_user_prefers() {
    let media = "<style>body { color: #111; background: #eee } \
        @media (prefers-color-scheme: dark) { body { color: #ddd; background: #222 } }</style>word";
    assert_eq!(both(media), ["111111 on eeeeee", "dddddd on 222222"]);
    let function = "<style>:root { color-scheme: light dark } \
        p { color: light-dark(#111, #ddd); background: light-dark(#eee, #222) }</style><p>word";
    assert_eq!(both(function), ["111111 on eeeeee", "dddddd on 222222"]);
}

#[test]
fn pages_say_which_colors_they_can_have() {
    for scheme in ["light dark", "dark light", "DARK Light"] {
        let style = format!("<style>:root {{ color-scheme: {scheme} }}</style>word");
        assert_eq!(both(&style), [LIGHT, DARK], "{scheme}");
        let meta = format!("<meta name=Color-Scheme content='{scheme}'>word");
        assert_eq!(both(&meta), [LIGHT, DARK], "{scheme}");
    }
    // These do not leave the user a choice.
    assert_eq!(both("<meta name=color-scheme content=dark>word"), [DARK; 2]);
    for html in [
        "word",
        "<p style='background: #fff'>word",
        "<meta name=color-scheme content=light>word",
        "<meta name=color-scheme content='only light'>word",
        "<meta name=color-scheme content='} * { color: red'>word",
        "<meta name=color-scheme content=dark><style>:root { color-scheme: light }</style>word",
    ] {
        assert_eq!(both(html), [LIGHT; 2], "{html}");
    }
}

#[test]
fn links_and_fields_fit_the_colors_of_the_page() {
    let meta = "<meta name=color-scheme content='light dark'>";
    let page = |html: &str| both(&format!("{meta}{html}"));
    let link = ["0000ee on ffffff", "9e9eff on 1e1e1e"];
    assert_eq!(page("<a href=x>word</a>"), link);
    let button = ["000000 on efefef", "f5f5f5 on 6b6b6b"];
    assert_eq!(page("<button>word</button>"), button);
    assert_eq!(page("<input type=submit value=word>"), button);
    // Nothing of this changes where the page is light.
    assert_eq!(both("<a href=x>word</a>"), [link[0]; 2]);
    assert_eq!(both("<button>word</button>"), [button[0]; 2]);
    let fields = |html: &str| {
        let [light, dark] = both(&format!("{html}<input value=word>"));
        assert!(light.starts_with("000000"), "{light}");
        dark
    };
    assert!(fields(meta).starts_with("f0f0f0"));
    assert!(fields("").starts_with("000000"));
}

#[test]
fn pages_keep_their_colors_in_another_size() {
    let mut page = load_as(
        "<meta name=color-scheme content='light dark'>word",
        dark(40),
    );
    page.refit(20, 30, 0).unwrap();
    assert_eq!(color(&page.painting.grid, "word"), DARK);
}

#[test]
fn frames_have_colors_of_their_own() {
    let runtime = Runtime::new().unwrap();
    let show = |around: &str, inside: &str| {
        let (around, inside) = (around.to_owned(), inside.to_owned());
        let (server, _) = serve_with(move |request| {
            let body = match request.starts_with("GET / ") {
                true => format!(
                    "{around}<body style='background: {}'>around<iframe src=/x></iframe>",
                    "light-dark(#ffe, #113)"
                ),
                false => format!("{inside}word"),
            };
            format!("200 OK\r\nContent-Type: text/html\r\n\r\n<!doctype html>{body}")
        });
        runtime.block_on(async {
            let load = page::Loader::forgetful().load(Request::get(server), dark(40));
            let mut page = load.await.unwrap();
            assert!(crate::finish(&mut page).await.unwrap().is_none());
            color(&page.painting.grid, "word")
        })
    };
    let meta = "<meta name=color-scheme content='light dark'>";
    // What is around a frame can only be seen if both have the same kind of colors.
    assert_eq!(show(meta, meta), "e8e8e8 on 111133");
    assert_eq!(show("", ""), "000000 on ffffee");
    assert_eq!(show(meta, ""), LIGHT);
    assert_eq!(show("", meta), DARK);
}

fn darkened(cols: usize) -> page::Manner {
    page::Manner {
        darkens: true,
        ..dark(cols)
    }
}

#[test]
fn pages_without_dark_colors_get_some() {
    let page = |html: &str| load_as(html, darkened(40)).painting.grid;
    let color_of = |html: &str| color(&page(html), "word");
    assert_eq!(color_of("word"), DARK);
    assert_eq!(
        color_of("<body style='background: #fff; color: #000'>word"),
        DARK
    );
    // What fits already stays, and so do dark pages.
    for html in [
        "<p>light</p><p style='background: #123; color: #eee'>word",
        "<body style='background: #123; color: #eee'>word",
        "<body style='background: #123; color: #eee'>word word<p style='background: #fff; color: #000'>a",
    ] {
        assert_eq!(color_of(html), "eeeeee on 112233", "{html}");
    }
    let meta = "<meta name=color-scheme content='light dark'>";
    assert_eq!(color_of(&format!("{meta}word")), DARK);
    // The rest of the window is dark as well.
    assert_eq!(page("word").background(39, 0), [30; 3]);
}

#[test]
fn pictures_keep_their_colors_in_the_dark() {
    let html = format!(
        "<p>text</p><img src=\"{}\"><div style='background: url(\"{0}\"); width: 80px'>word</div>",
        red_and_blue().replace('\'', "%27")
    );
    let [light, dark] =
        [manner(12), darkened(12)].map(|manner| load_as(&html, manner).painting.grid);
    assert_eq!(color(&dark, "text"), DARK);
    let red: Vec<_> = (0..light.height() as i64)
        .filter(|row| light.background(0, *row) == [255, 0, 0])
        .collect();
    assert!(!red.is_empty());
    for row in red {
        assert_eq!(dark.background(0, row), [255, 0, 0]);
    }
    assert_eq!(color(&dark, "word"), color(&light, "word"));
}

#[test]
fn pages_in_frames_become_dark_like_others() {
    let (server, _) = serve_with(|request| {
        let body = match request.split(' ').nth(1).unwrap_or_default() {
            "/" => {
                "around<iframe src=/light></iframe><iframe src=/dark></iframe><iframe src=/none></iframe>"
            }
            "/light" => "light",
            "/dark" => "<body style='background: #123; color: #eee'>dark",
            _ => return "500 Error\r\nX-Frame-Options: DENY\r\n\r\n".into(),
        };
        format!("200 OK\r\nContent-Type: text/html\r\n\r\n<!doctype html>{body}")
    });
    let runtime = Runtime::new().unwrap();
    let page = runtime.block_on(async {
        let load = page::Loader::forgetful().load(Request::get(server), darkened(40));
        let mut page = load.await.unwrap();
        assert!(crate::finish(&mut page).await.unwrap().is_none());
        page
    });
    let grid = &page.painting.grid;
    assert_eq!(color(grid, "around"), DARK);
    assert_eq!(color(grid, "light"), DARK);
    assert_eq!(color(grid, "dark"), "eeeeee on 112233");
    // The link in the place of a frame that cannot be shown.
    assert!(
        color(grid, "127.0.0.1").ends_with("on 1e1e1e"),
        "{}",
        grid.to_text()
    );
}
