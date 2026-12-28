//! Boxes that stay at one place of the window, on pages without scripts.

use super::*;
use crate::forms::Control;

/// A page with 40 lines, something else and 60 more lines. All of them are one row high.
fn long(css: &str, middle: &str) -> String {
    let lines = |from: usize, to: usize| -> String {
        let lines = (from..to).map(|line| format!("<p id=l{line}>line {line}</p>"));
        lines.collect()
    };
    format!(
        "<style>body {{ margin: 0 }} p {{ margin: 0; height: 16px }} {css}</style>{}{middle}{}",
        lines(0, 40),
        lines(40, 100)
    )
}

fn open(html: &str, address: &str) -> Page {
    let url = Url::parse(&format!("https://a.test/{address}")).unwrap();
    Page::new(url, html.to_owned(), 60, 20).unwrap()
}

/// The rows that have a text.
fn rows(page: &Page, text: &str) -> Vec<usize> {
    let all = page.painting.grid.to_text();
    let rows = all.lines().enumerate();
    let rows = rows.filter(|(_, line)| line.contains(text));
    rows.map(|(row, _)| row).collect()
}

/// Goes to a part of the page, and gives the row that is at the top of the screen then.
fn aim(page: &mut Page, part: &str, top: usize) -> usize {
    page.aim(&Url::parse(&format!("https://a.test/{part}")).unwrap());
    page.refit(60, 20, top).unwrap()
}

const BOX: &str =
    ".box { display: none; position: fixed; top: 80px; left: 80px } .box:target { display: block }";

#[test]
fn boxes_open_where_the_user_is_without_scripts() {
    let html = long(BOX, "<div class=box id=it>the box</div>");
    let mut page = open(&html, "");
    let before = page.painting.grid.to_text();
    assert_eq!(aim(&mut page, "#it", 35), 35);
    assert_eq!(rows(&page, "the box"), [40]);
    // Who goes to it again stays at the same place.
    assert_eq!(page.painting.anchors["it"], 35);
    // It stays there when something else needs a new layout, and keeps to what is behind it.
    assert_eq!(page.refit(60, 20, 38), Ok(38));
    assert_eq!(rows(&page, "the box"), [40]);
    assert_eq!(aim(&mut page, "#none", 38), 38);
    assert_eq!(page.painting.grid.to_text(), before);
    assert_eq!(aim(&mut page, "#it", 10), 10);
    assert_eq!(rows(&page, "the box"), [15]);
    // At the start, there is no place where the user is.
    let page = open(&html, "#it");
    assert_eq!(
        (rows(&page, "the box"), page.painting.anchors["it"]),
        (vec![5], 5)
    );
}

#[test]
fn boxes_do_not_need_a_page_without_margins() {
    // Many sites make room for a bar at the top like this.
    let css = format!("{BOX} html {{ margin-top: 32px }} #it {{ top: 0 }}");
    let mut page = open(&long(&css, "<div class=box id=it>the box</div>"), "");
    aim(&mut page, "#it", 35);
    assert_eq!(rows(&page, "the box"), [35]);
}

#[test]
fn boxes_can_open_after_what_the_user_did() {
    // This one waits for a larger window.
    let css = format!("{BOX} @media (max-width: 500px) {{ .box {{ visibility: hidden }} }}");
    let html = long(&css, "<div class=box id=it><b>the box</b></div>");
    for (top, expected) in [(35, 40), (38, 5)] {
        let mut page = open(&html, "");
        aim(&mut page, "#it", 35);
        assert_eq!(rows(&page, "the box"), [0; 0]);
        // It has nothing to do with the user if they have gone on since then.
        page.refit(80, 20, top).unwrap();
        assert_eq!(rows(&page, "the box"), [expected]);
    }
}

#[test]
fn the_user_stays_when_the_page_gets_longer_behind_a_box() {
    // The page is drawn after the box here.
    let css = format!(
        "{BOX} #more {{ display: none }} #it:target ~ #more {{ display: block }} main {{ position: relative; z-index: 5 }}"
    );
    let html = format!(
        "<div class=box id=it>the box</div><div id=more>{}</div><main>{}</main>",
        "<p>more</p>".repeat(4),
        long(&css, "")
    );
    let mut page = open(&html, "");
    assert_eq!(aim(&mut page, "#it", 35), 39);
    assert_eq!(
        (rows(&page, "line 35"), rows(&page, "the box")),
        (vec![39], vec![44])
    );
}

#[test]
fn the_user_stays_when_a_box_becomes_invisible() {
    // It is still there, but on the first screen.
    let css =
        ".box { visibility: hidden; position: fixed; top: 0 } .box:target { visibility: visible }";
    let mut page = open(&long(css, "<div class=box id=it><b>the box</b></div>"), "");
    for _ in 0..2 {
        assert_eq!(aim(&mut page, "#it", 35), 35);
        assert_eq!(rows(&page, "the box"), [35]);
        assert_eq!(page.refit(60, 20, 35), Ok(35));
        assert_eq!(aim(&mut page, "#none", 35), 35);
        assert_eq!(rows(&page, "the box"), [0; 0]);
    }
}

#[test]
fn check_boxes_open_menus_where_the_user_is() {
    let css = "#menu { display: none; position: fixed; top: 32px; left: 80px } :checked ~ #menu { display: block } header { position: fixed; top: 0; right: 0 }";
    let html = long(
        css,
        "<header>head</header><input type=checkbox><div id=menu>the menu</div>",
    );
    let mut page = open(&html, "");
    let actions = page
        .painting
        .actions
        .iter()
        .find_map(|action| match action {
            Action::Use(id) => Some(*id),
            _ => None,
        });
    let button = actions.unwrap();
    assert_eq!(page.control(button), Some(Control::Check));
    for expected in [vec![37], vec![]] {
        page.toggle(button);
        page.refit(60, 20, 35).unwrap();
        assert_eq!(rows(&page, "the menu"), expected);
        assert_eq!(rows(&page, "head"), [0]);
    }
    // One that is open from the start is like any other box on the first screen.
    let page = open(&html.replace("checkbox", "checkbox checked"), "");
    assert_eq!(
        (rows(&page, "the menu"), page.painting.anchors["menu"]),
        (vec![2], 2)
    );
}

#[test]
fn boxes_stay_with_what_is_behind_them_without_scripts() {
    let words = "word ".repeat(400);
    let middle = "<div class=box id=it>the box</div>";
    let html = long(BOX, middle).replace(
        "<p id=l0>",
        &format!("<p style='height: auto'>{words}</p><p>"),
    );
    let mut page = open(&html, "");
    let top = rows(&page, "line 40")[0];
    aim(&mut page, "#it", top);
    assert_eq!(rows(&page, "the box"), [top + 5]);
    let new_top = page.refit(100, 20, top).unwrap();
    let behind = rows(&page, "line 40")[0];
    assert!(behind < top);
    assert_eq!(
        (new_top, rows(&page, "the box")),
        (behind, vec![behind + 5])
    );
}

#[test]
fn the_user_gets_back_from_long_boxes() {
    let inner: String = (0..50).map(|line| format!("<p>inner {line}</p>")).collect();
    let html = long(
        &format!("{BOX} #it {{ top: 0; height: 100%; overflow: auto }}"),
        &format!("<div class=box id=it>{inner}</div>"),
    );
    let mut page = open(&html, "");
    assert_eq!(aim(&mut page, "#it", 35), 35);
    assert_eq!(
        (rows(&page, "inner 0"), rows(&page, "inner 49")),
        (vec![35], vec![84])
    );
    assert_eq!(aim(&mut page, "#none", 70), 35);
    assert_eq!(rows(&page, "inner"), [0; 0]);
    // They have already left it.
    aim(&mut page, "#it", 10);
    assert_eq!(aim(&mut page, "#none", 70), 70);
}

#[test]
fn long_boxes_make_the_page_longer() {
    let inner: String = (0..50).map(|line| format!("<p>inner {line}</p>")).collect();
    let middle = format!("<div class=box id=it>{inner}</div>");
    let mut page = open(&long(BOX, &middle), "");
    assert_eq!(page.painting.grid.height(), 100);
    aim(&mut page, "#it", 80);
    assert_eq!(rows(&page, "inner 49"), [80 + 5 + 49]);
    assert_eq!(page.painting.grid.height(), 80 + 5 + 50);
    aim(&mut page, "#none", 80);
    assert_eq!(page.painting.grid.height(), 100);
}

#[test]
fn boxes_wait_while_only_the_article_is_shown() {
    let words = "This is a sentence with a few words in it. ".repeat(12);
    let middle = format!(
        "<article><h1>Title</h1><p style='height: auto'>{words}</p><p style='height: auto'>{words}</p></article><div class=box id=it>the box</div>"
    );
    let mut page = open(&long(BOX, &middle), "");
    aim(&mut page, "#it", 35);
    let whole = page.painting.grid.to_text();
    assert_eq!(rows(&page, "the box"), [40]);
    page.read(true);
    page.refit(60, 20, 35).unwrap();
    assert!(page.shows_article());
    assert_eq!(rows(&page, "the box"), [0; 0]);
    page.read(false);
    page.refit(60, 20, 2).unwrap();
    assert_eq!(page.painting.grid.to_text(), whole);
    // Those that open in the meantime are on the first screen, as the rows of the article are other ones.
    let mut page = open(&long(BOX, &middle), "");
    page.read(true);
    page.refit(60, 20, 35).unwrap();
    aim(&mut page, "#it", 2);
    page.read(false);
    page.refit(60, 20, 2).unwrap();
    assert_eq!(rows(&page, "the box"), [5]);
}

#[test]
fn boxes_are_in_front_of_what_they_are_in() {
    let css = "body { margin: 0 } div { position: fixed; left: 0 } #shade { inset: 0; z-index: 9; background: #fff } #shade div { background: #eee }";
    let html = format!(
        "<style>{css}</style><p>text</p><div id=shade><div style='top: 16px'>one</div><div style='top: 32px; z-index: 1'>two</div>
        <section><div style='top: 48px; z-index: 10'>three</div></section></div><div style='top: 64px; z-index: 2'>behind</div>"
    );
    assert_eq!(lines(&html, 40), ["one", "two", "three"]);
    let seen = |inner: &str| {
        let css = "body { margin: 0 } b { position: fixed; left: 0; top: 0; background: #fff }";
        lines(&format!("<style>{css}</style>{inner}"), 40).join(" ")
    };
    for (html, expected) in [
        // Only what has a layer counts, such as something with a place of its own.
        (
            "<section style='z-index: 9'><b>one</b></section><b style='z-index: 2'>two</b>",
            "two",
        ),
        (
            "<section style='position: relative; z-index: 9'><b>one</b></section><b style='z-index: 2'>two</b>",
            "one",
        ),
        (
            "<section style='position: relative'><b style='z-index: 3'>one</b></section><b style='z-index: 2'>two</b>",
            "one",
        ),
        (
            "<div style='display: flex'><section style='z-index: 9'><b>one</b></section></div><b style='z-index: 2'>two</b>",
            "one",
        ),
        // Nothing leaves the layer that it is in.
        (
            "<section style='position: relative; z-index: 1'><b style='z-index: 9'>one</b></section><b style='z-index: 2'>two</b>",
            "two",
        ),
        (
            "<section style='opacity: .9'><b style='z-index: 9'>one</b></section><b>two</b>",
            "two",
        ),
        // In there, the usual order goes on.
        (
            "<section style='position: relative; z-index: 1'><b style='z-index: 9'>one</b><b style='z-index: 2'>two</b></section>",
            "one",
        ),
        (
            "<section style='position: relative; z-index: 1'><b style='z-index: 9'>one</b></section><section style='position: relative; z-index: 1'><b>two</b></section>",
            "two",
        ),
        (
            "<section style='position: relative; z-index: 1'><b>one</b><b>two</b></section>",
            "two",
        ),
    ] {
        assert_eq!(seen(html), expected, "{html}");
    }
}

#[test]
fn boxes_that_wait_below_the_window_are_not_there() {
    // The window has 20 rows. What is in another box that waits can be in the window all the same.
    for (html, expected, rows) in [
        ("top: 320px'>a sheet", &["the page"][..], 3),
        ("top: 304px'>a bar", &["the page", "a bar"], 20),
        (
            "top: 304px'>a bar<br>that is long",
            &["the page", "a bar", "that is long"],
            21,
        ),
        (
            "top: 64px; width: 80px; height: 80px; background: red'>",
            &["the page"],
            9,
        ),
        ("top: 100%'><button>go</button>", &["the page"], 3),
        ("top: 64px; font-size: 4px'>i", &["the page", "i"], 5),
        (
            "top: 0; transform: translateY(400px)'>a sheet",
            &["the page"],
            3,
        ),
        (
            "top: 320px'>a sheet<b style='position: fixed; top: 32px'>its header</b>",
            &["the page", "its header"],
            3,
        ),
        (
            "top: 320px'>a sheet</div><div style='position: absolute; top: 640px'>far below",
            &["the page", "far below"],
            41,
        ),
    ] {
        let html = format!("<p>the page</p><div style='position: fixed; {html}</div>");
        let grid = open(&html, "").painting.grid;
        let text = grid.to_text();
        let shown = text.lines().map(str::trim).filter(|line| !line.is_empty());
        assert_eq!(shown.collect::<Vec<_>>(), expected, "{html}");
        assert_eq!(grid.height(), rows, "{html}");
    }
}

#[test]
fn see_through_elements_hide_the_boxes_in_them() {
    let html = "<div style='opacity: 0'>one<div style='position: fixed; top: 0'>two</div><p><b style='position: absolute; top: 0'>three</b></p></div>
        <div style='position: relative; opacity: .5'>four<b style='position: absolute; left: 80px'>five</b></div>";
    assert_eq!(lines(html, 40), ["four      five"]);
}

#[test]
fn boxes_can_be_cut_off_completely() {
    // Links to the text of a page often are, until somebody uses the keyboard.
    for (style, is_shown) in [
        ("position: absolute; clip: rect(0 0 0 0)", false),
        ("position: absolute; clip: rect(1px, 1px, 1px, 1px)", false),
        ("position: fixed; clip: rect(0, auto, 0, auto)", false),
        ("position: absolute; clip: rect(0, 0, auto, auto)", false),
        (
            "position: absolute; clip: rect(auto, auto, auto, auto)",
            true,
        ),
        ("position: absolute; clip: rect(0, 80px, 16px, 0)", true),
        // It only has an effect on boxes with a place of their own.
        ("position: relative; clip: rect(0 0 0 0)", true),
    ] {
        let html = format!("<p>text <a href=#a style='{style}'>skip</a></p>");
        let is_there = lines(&html, 40).join(" ").contains("skip");
        assert_eq!(is_there, is_shown, "{style}");
    }
}
