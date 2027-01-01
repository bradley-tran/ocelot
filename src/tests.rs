//! Lays out small pages and checks the cells they produce.

use std::iter;
use std::sync::mpsc::Receiver;

use blitz_traits::net::Request;
use url::Url;

use crate::blocker::Blocker;
use crate::dom::{around, inside};
use crate::files::{self, Temp};
use crate::grid::Grid;
use crate::overlays::Lifts;
use crate::page::{self, Page};
use crate::paint::Action;
use crate::storage::Sites;
use crate::unfold::{FrameRows, Unfolded};

mod backdrops;
mod borders;
mod colors;
mod components;
mod containers;
mod corners;
mod counters;
mod dark;
mod ellipsis;
mod filters;
mod frames;
mod gradients;
mod icon_fonts;
mod inserted;
mod levels;
mod lines;
mod masks;
mod media;
mod opacity;
mod order;
mod overlays;
mod panes;
mod pictures;
mod pieces;
mod scopes;
mod selectors;
mod shadows;
mod shapes;
mod sizes;
mod stage;
mod states;
mod titles;
mod toggles;
mod updates;
mod vector;
mod wide;

pub fn open(html: &str, cols: usize) -> Page {
    let html = format!("<!doctype html><style>body {{ margin: 0 }}</style>{html}");
    let url = Url::parse("https://example.com/dir/page").unwrap();
    Page::new(url, html, cols, 40).unwrap()
}

pub fn render(html: &str, cols: usize) -> Grid {
    open(html, cols).painting.grid
}

/// The page's text without empty lines.
fn lines(html: &str, cols: usize) -> Vec<String> {
    let text = render(html, cols).to_text();
    text.lines()
        .filter(|line| !line.is_empty())
        .map(String::from)
        .collect()
}

#[test]
fn text_wraps_exactly_at_the_page_width() {
    assert_eq!(lines("<p>aaaa bbbb cccc</p>", 9), ["aaaa bbbb", "cccc"]);
    assert_eq!(lines("<p>aaaa bbbb cccc</p>", 8), ["aaaa", "bbbb", "cccc"]);
}

#[test]
fn wide_characters_take_two_cells() {
    assert_eq!(lines("<p>日本語日本語</p>", 6), ["日本語", "日本語"]);
    assert_eq!(lines("<p>日本<b>x</b></p>", 10), ["日本x"]);
}

#[test]
fn combining_marks_take_no_cells() {
    // "Tiếng Việt" with every accent as a separate combining character.
    let decomposed = "Tie\u{302}\u{301}ng Vie\u{323}\u{302}t";
    assert_eq!(
        lines(&format!("<p>{decomposed} ok</p>"), 13),
        [format!("{decomposed} ok")]
    );
}

#[test]
fn invisible_layout_characters_are_not_written() {
    let html = "<p>a\u{2060}b\u{200b}c\u{200e}d\u{feff} e\u{301}</p>";
    assert_eq!(lines(html, 20), ["abcd e\u{301}"]);
}

#[test]
fn page_fonts_and_sizes_do_not_change_the_cell_size() {
    let html = "<p style='font: 40px/3 serif !important; letter-spacing: 9px'>aaaa bbbb</p>";
    assert_eq!(lines(html, 9), ["aaaa bbbb"]);
    assert_eq!(render("<h1 style='margin:0'>a<br>b</h1>", 9).height(), 2);
}

#[test]
fn styled_runs_stay_in_place() {
    let html = "<p>one <b>two</b> <a href=x>three</a> <i>four</i> five</p>";
    assert_eq!(lines(html, 40), ["one two three four five"]);
}

#[test]
fn text_after_an_inline_box_stays_in_place() {
    let html = "<p>a <span style='display:inline-block;width:32px'>b</span>c <b>d</b> e</p>";
    assert_eq!(lines(html, 40), ["a b   c d e"]);
}

#[test]
fn table_columns_line_up() {
    let html = "<table cellspacing=0 cellpadding=0>\
        <tr><td width=40>a<td width=40>b<td>c<tr><td>dd<td>ee<td>ff</table>";
    assert_eq!(lines(html, 40), ["a    b    c", "dd   ee   ff"]);
}

#[test]
fn floats_sit_beside_text() {
    let html = "<div style='float:right;width:40px'>side</div><p style='margin:0'>main</p>";
    assert_eq!(lines(html, 20), ["main           side"]);
}

#[test]
fn boxes_below_floats_do_not_cover_text() {
    // The box that has to be below the floating one starts with a floating box itself.
    let page = |height: u32| {
        let html = format!(
            "<style>body, p {{ margin: 0 }} b {{ float: right; height: {height}px }}
            i {{ float: left; margin-right: 8px }} section {{ clear: both }}</style>
            <b>old</b><p>one<p>two<p>three</p><section><i>new</i><div>below</div></section>last"
        );
        let grid = render(&html, 20);
        assert_eq!(grid.collisions, 0);
        grid.to_text().trim_end().to_owned()
    };
    let first = "one              old\ntwo\nthree";
    assert_eq!(page(16), format!("{first}\nnew below\nlast"));
    assert_eq!(page(80), format!("{first}\n\n\nnew below\nlast"));
}

#[test]
fn pages_are_as_wide_as_the_window() {
    let line = "a line that is longer than the window";
    for display in ["block", "flex", "grid", "inline-flex"] {
        for style in ["", "body { width: 100% }", "html { max-width: 100vw }"] {
            let html = format!(
                "<style>html {{ display: {display}; flex-direction: column }}
                body {{ min-width: 0 }} {style}</style>
                <div style='white-space: nowrap; overflow: hidden'>{line}</div><p>{line}"
            );
            let expected = [
                "a line that is l",
                "a line that is",
                "longer than the",
                "window",
            ];
            assert_eq!(lines(&html, 16), expected, "{display} {style}");
        }
    }
}

#[test]
fn boxes_keep_their_proportions() {
    let row_of = |html: &str, word: &str| {
        let text = render(html, 40).to_text();
        text.lines().position(|row| row.contains(word)).unwrap()
    };
    let height = |style: &str, inside: &str| {
        let html = format!(
            "<div style='width: 160px'><div style='aspect-ratio: 5 / 4; {style}'>{inside}</div>End"
        );
        row_of(&html, "End")
    };
    for display in ["block", "flex", "grid", "flex; flex-direction: column"] {
        let height =
            |style: &str, inside: &str| height(&format!("display: {display}; {style}"), inside);
        assert_eq!(height("", ""), 8, "{display}");
        assert_eq!(height("", "one"), 8, "{display}");
        assert_eq!(height("overflow: hidden", "<p>one</p>"), 8, "{display}");
        assert_eq!(height("max-height: 64px", "one"), 4, "{display}");
        assert_eq!(height("height: 32px", "one"), 2, "{display}");
        // What is in them can be placed anywhere.
        let placed = "<p style='position: absolute; top: 200px'>one</p>";
        assert_eq!(height("position: relative", placed), 8, "{display}");
        // They still have room for all of their text.
        let long = "word ".repeat(40);
        assert_eq!(height("", &long), 10, "{display}");
    }
    // Percentages count for what is in them.
    for display in ["flex", "grid"] {
        let inside = "<div style='width: 100%; height: 50%'></div>";
        assert_eq!(height(&format!("display: {display}"), inside), 8);
        let html = format!(
            "<div style='width: 160px'>\
            <div style='aspect-ratio: 5 / 4; display: {display}; align-items: end'>\
            <p style='margin: 0'>low</p></div></div>"
        );
        assert_eq!(row_of(&html, "low"), 7, "{display}");
        let limits = "max-width: 400px; max-height: 64px";
        let html = html.replace("5 / 4;", &format!("5 / 4; {limits};"));
        assert_eq!(row_of(&html, "low"), 3, "{display}");
    }
}

#[test]
fn pages_do_not_end_after_one_screen() {
    for style in [
        "body { overflow-y: scroll }",
        "body { overflow: hidden } div { position: relative; z-index: 0 }",
        "html { overflow-x: hidden } body { overflow: auto }",
    ] {
        let html = format!(
            "<style>html, body {{ height: 100% }} {style}</style><div>{}<p>last</div>",
            "<p>word".repeat(50)
        );
        assert_eq!(lines(&html, 20).last().unwrap(), "last", "{style}");
    }
}

#[test]
fn what_boxes_cut_off_does_not_make_pages_longer() {
    let height = |html: &str| open(html, 20).painting.grid.height();
    // Code editors have an area like this for their lines.
    let huge = "<div style='position:absolute;width:9999999px;height:9999999px'>text</div>";
    let tall = "<div style='height:3200px'>text</div>";
    for (style, content) in [
        ("position:relative;overflow:hidden", huge),
        ("position:absolute;top:16px;overflow:hidden", huge),
        ("transform:translate(0,16px);overflow:hidden", huge),
        ("overflow:hidden", tall),
        ("overflow:auto", tall),
        ("overflow-y:clip", tall),
    ] {
        let html = format!("<p>one<div style='height:32px;{style}'>{content}</div><p>two");
        assert!(height(&html) < 12, "{style}: {}", height(&html));
    }
    // These are not cut off.
    for (style, content) in [
        ("position:relative", tall),
        ("overflow-x:clip", tall),
        (
            "overflow:hidden",
            "<div style='position:absolute;top:0;height:3200px'>text</div>",
        ),
    ] {
        let html = format!("<p>one<div style='height:32px;{style}'>{content}</div><p>two");
        assert!(height(&html) >= 200, "{style}: {}", height(&html));
    }
}

#[test]
fn boxes_in_open_areas_stay_as_tall_as_they_were() {
    // The box is as tall as the area, which has no height of its own while it is open.
    let html = |css: &str| {
        let rows = rows("row", 12);
        app(
            &format!(
                ".area {{ overflow: auto; height: 160px }} .box {{ position: relative; height: 100%; {css} }}
                .in {{ position: absolute; inset: 0 }}"
            ),
            &format!(
                "<div class=area><div class=box><div class=in>{rows}</div></div><p>more</p></div><p>end</p>"
            ),
        )
    };
    let text = lines(&html("overflow: hidden"), 30);
    let shown: Vec<_> = (1..=10).map(|row| format!("row {row}")).collect();
    assert_eq!(text, [shown, vec!["more".into(), "end".into()]].concat());
}

#[test]
fn pages_are_long_enough_for_all_that_is_drawn() {
    // Some sites have everything in an area of their own that scrolls.
    let html = |area: &str, inner: &str| {
        let rows = "<p>word".repeat(50);
        format!(
            "<style>html, body {{ height: 100%; margin: 0 }}</style>\
            <div style='height:320px;{area}'><div style='position:relative;{inner}'>{rows}<p>last</div></div>"
        )
    };
    let in_front = html("overflow:auto", "z-index:1");
    assert_eq!(lines(&in_front, 20).last().unwrap(), "last");
    // This is not placed in the box that would cut it off.
    let placed = html("overflow:hidden", "position:absolute;z-index:1");
    assert_eq!(lines(&placed, 20).last().unwrap(), "last");
    // Nothing of this can be read.
    for (area, inner) in [
        ("overflow:hidden", "z-index:1"),
        ("overflow:auto", "z-index:1;opacity:0"),
        ("overflow:auto", "z-index:1;visibility:hidden"),
        ("overflow:auto", "z-index:1;left:-9999px"),
    ] {
        let page = open(&html(area, inner), 20);
        assert!(page.painting.is_valid());
        let height = page.painting.grid.height();
        assert!(height <= 40, "{area} {inner}: {height}");
    }
}

/// Rows of text in a page without margins, with `html` and `body` as tall as the window.
fn app(css: &str, body: &str) -> String {
    format!(
        "<style>html, body {{ height: 100%; margin: 0 }} p {{ margin: 0; height: 16px }}
        .full {{ position: absolute; top: 0; bottom: 0 }} {css}</style>{body}"
    )
}

fn rows(name: &str, count: usize) -> String {
    let rows = (1..=count).map(|row| format!("<p>{name} {row}</p>"));
    rows.collect()
}

#[test]
fn areas_that_scroll_are_open() {
    // Pages are 40 rows tall in tests.
    let (words, short) = (rows("row", 60), rows("nav", 50));
    let column = "body { display: flex; flex-direction: column } #a { overflow: auto; ";
    let area = format!("<p>head</p><div id=a>{words}</div><p>foot</p>");
    for (css, body) in [
        // The usual ways to give an area what is left of the window.
        (format!("{column} flex: 1; min-height: 0 }}"), area.clone()),
        (format!("{column} flex: 1 1 0; height: 0 }}"), area.clone()),
        (
            "#a { overflow-y: scroll; height: calc(100vh - 32px) }".into(),
            area.clone(),
        ),
        (
            "#a { overflow: hidden auto; max-height: 160px }".into(),
            area.clone(),
        ),
        (
            "body { display: grid; grid-template-rows: 16px 1fr 16px; overflow: hidden }
            #a { overflow: auto; min-height: 0 }"
                .into(),
            area.clone(),
        ),
        // Areas in others, and in boxes that have a height of their own.
        (
            "#a { overflow: auto; height: 320px } #b { overflow: auto; height: 640px }".into(),
            format!("<p>head</p><div id=a><div id=b>{words}</div></div><p>foot</p>"),
        ),
        (
            "#a { overflow: auto; height: 320px } #b { max-height: 160px }".into(),
            format!("<p>head</p><div id=a><div id=b>{words}</div></div><p>foot</p>"),
        ),
        // Boxes that the page has placed freely.
        (
            "#a { position: relative; height: 320px } .full { overflow: auto }".into(),
            format!("<p>head</p><div id=a><div class=full>{words}</div></div><p>foot</p>"),
        ),
        // The end comes first in the page.
        (
            "#a { overflow: auto; height: 320px; display: flex; flex-direction: column-reverse }
            #b { flex-shrink: 0 }"
                .into(),
            format!("<p>head</p><div id=a><div id=b>{words}</div></div><p>foot</p>"),
        ),
    ] {
        let page = lines(&app(&css, &body), 20);
        let expected = (1..=60).map(|row| format!("row {row}"));
        let expected = iter::once("head".into())
            .chain(expected)
            .chain(iter::once("foot".into()));
        assert_eq!(page, expected.collect::<Vec<_>>(), "{css}");
    }

    // Beside each other, the longest one decides.
    let css = "body { display: flex } div { overflow: auto; width: 50% }";
    let page = lines(
        &app(css, &format!("<div>{short}</div><div>{words}</div>")),
        20,
    );
    assert_eq!(page.len(), 60);
    assert_eq!(
        (page[49].as_str(), page[59].as_str()),
        ("nav 50    row 50", "          row 60")
    );
    // This one grows as far as the text beside it needs no room.
    let css = "body { height: auto } nav { position: sticky; top: 0; float: left; width: 80px; height: 100vh; overflow: auto } main { margin-left: 80px }";
    let page = lines(
        &app(css, &format!("<nav>{short}</nav><main>{words}</main>")),
        20,
    );
    assert_eq!(page.len(), 60);
    assert_eq!(
        (page[49].as_str(), page[59].as_str()),
        ("nav 50    row 50", "          row 60")
    );
}

#[test]
fn areas_stay_as_they_are_if_opening_them_would_not_help() {
    let words = rows("row", 60);
    let short = rows("item", 20);
    // A menu over the text would hide more of it.
    let css = "body { position: relative } \
        .full { width: 80px; height: 160px; bottom: auto; overflow: auto; background: white }";
    let page = lines(
        &app(css, &format!("{words}<div class=full>{short}</div>")),
        20,
    );
    assert_eq!(page[9..11], ["item 10", "row 11"]);
    assert_eq!(page.len(), 60);
    // Code often ends with an empty line, for which there is no room.
    let html = app("", "<pre style='overflow: auto'>one\ntwo\n\n</pre>");
    let mut page = page::parse_still(&html.into(), page::viewport(20, 40), None, None, "");
    page.resolve_at_time_origin();
    assert!(
        Unfolded::new(&mut page, &FrameRows::new(), Lifts::default())
            .areas
            .is_empty()
    );
    for (css, body, expected) in [
        // Nobody could read what is in there.
        (
            "div { overflow: auto; height: 160px } p { opacity: 0 }",
            format!("<div>{words}</div>"),
            40,
        ),
        (
            "div { overflow: auto; height: 160px } p { visibility: hidden }",
            format!("<div>{words}</div>"),
            40,
        ),
        (
            "div { overflow: auto; height: 160px } p { position: relative; left: -999px }",
            format!("<div>{words}</div>"),
            40,
        ),
        // Pages use this for what they do not want to show.
        (
            "div { overflow: hidden; height: 160px }",
            format!("<div>{words}</div>"),
            40,
        ),
        // Lists with room for a million entries, of which only the first ones are there.
        (
            "div { overflow: auto; height: 160px } i { display: block; height: 16000000px }",
            format!("<div>{words}<i></i></div>"),
            40,
        ),
    ] {
        let page = open(&app(css, &body), 20);
        assert_eq!(page.painting.grid.height(), expected, "{css}");
    }
}

#[test]
fn open_areas_follow_the_size_of_the_terminal() {
    let text = "word ".repeat(200);
    let html = app(
        "div { overflow: auto; height: 160px }",
        &format!("<div>{text}</div><p>end</p>"),
    );
    let mut page = open(&html, 50);
    let height = |page: &Page| {
        let text = page.painting.grid.to_text();
        text.lines().position(|line| line == "end")
    };
    assert_eq!(height(&page), Some(20));
    page.refit(25, 40, 0).unwrap();
    assert_eq!(height(&page), Some(40));
    page.refit(100, 40, 0).unwrap();
    assert_eq!(height(&page), Some(10));
    page.refit(50, 40, 0).unwrap();
    assert_eq!(height(&page), Some(20));
}

#[test]
fn hidden_text_is_not_drawn() {
    let html = "<p>seen<span style='display:none'>gone</span></p>\
        <p style='visibility:hidden'>gone <b style='visibility:visible'>kept</b></p>\
        <p style='position:absolute;width:1px;height:1px;overflow:hidden'>gone</p>\
        <p style='position:absolute;left:-9999px'>gone</p>";
    assert_eq!(lines(html, 20), ["seen", "     kept"]);
}

#[test]
fn list_markers_sit_beside_their_items() {
    assert_eq!(
        lines("<ol><li>one<li>two</ol>", 20),
        ["  1. one", "  2. two"]
    );
}

#[test]
fn list_markers_find_text_inside_nested_blocks() {
    let html = "<ul style='margin:0'><li><div style='padding-top:16px'>one</div>\
        <ul><li><p style='margin:0'>two</p></ul></ul>";
    assert_eq!(lines(html, 20), ["   • one", "        ◦ two"]);
}

#[test]
fn small_margins_still_separate_words() {
    let html = "<b style='margin-right:3px'>one</b><a href=x>two</a> <i>three</i>";
    assert_eq!(lines(html, 20), ["one two three"]);
    assert_eq!(lines("<b>one</b><i>two</i>", 20), ["onetwo"]);
    let padded = "one <a style='padding:0 3px'>two</a>, <a style='padding:0 16px'>three</a>";
    assert_eq!(lines(padded, 40), ["one two,   three"]);
}

#[test]
fn tables_grow_to_fit_their_content() {
    let html = "<table cellspacing=0 cellpadding=0 style='float:right;width:16px'>\
        <tr><td>abcdefgh</table><p style='margin:0'>one two three</p>";
    assert_eq!(lines(html, 16), ["one two abcdefgh", "three"]);
}

#[test]
fn printed_text_has_no_more_space_than_it_needs() {
    let html = "<div style='margin:64px 24px'><p style='margin:0'>one</p>\
        <p style='margin:32px 8px'>two</p><p style='margin-top:160px'>\u{1f408} three</p></div>";
    let text = "one\n\n\n two\n\n\n\u{1f408} three\n";
    assert_eq!(render(html, 20).to_close_text(), text);
    assert_eq!(render("<br><br>", 20).to_close_text(), "");
}

#[test]
fn printed_articles_are_easy_to_read() {
    let args = |args: &str| {
        let args = format!("--dump {args} example.com");
        let args: Vec<_> = args.split_whitespace().map(String::from).collect();
        let mut args = crate::parse_args(args.into_iter()).unwrap().unwrap();
        // This depends on where the tests run.
        args.color = false;
        args
    };
    let shown = |args: &crate::Args| {
        let manner = crate::printed(args);
        (manner.cols, manner.has_pictures)
    };
    assert_eq!(shown(&args("--cols 130")), (130, true));
    assert_eq!(shown(&args("--cols 130 --article")), (80, false));
    let mut narrow = args("--cols 60 --article");
    assert_eq!(shown(&narrow), (60, false));
    narrow.color = true;
    assert_eq!(shown(&narrow), (60, true));
}

#[test]
fn pages_can_do_without_pictures() {
    let picture = "<img src=/cat.png style='width:160px;height:320px'>";
    let page = format!(
        "<!doctype html><link rel=stylesheet href=/style.css>\
        <div class=beside>{picture}</div><p>One two three four five six seven</p>\
        <figure class=thumb>{picture}<figcaption>A small cat in a tree</figcaption></figure>\
        <p>Eight <img class=emoji alt=\u{1f408} src=/emoji.png style='width:1em;height:1em'> nine
        <img alt=7 src=/7.png width=8 height=16> <img alt=Cat src=/icon.png width=8 height=16></p>\
        <figure class=wide>{picture}<figcaption class=over>A cat from the side</figcaption></figure>\
        <figure class=hidden><figcaption>Nobody sees this</figcaption></figure>\
        <p>Ten <svg width=80 height=80><text y=20>drawn</text></svg><video width=80></video>\
        <canvas width=80></canvas></p>"
    );
    let style = "body { margin: 0 } .beside { float: left }
        .thumb { display: table; float: right }
        .thumb figcaption { display: table-caption; caption-side: bottom }
        .wide { position: relative; height: 320px; width: 24px; max-width: 40px; padding: 16px }
        .over { position: absolute; top: 0; left: 0; margin: 80px; padding: 80px }
        .hidden { display: none }";
    let (server, requests) = serve_with(move |request| {
        let (kind, body) = match request.split(' ').nth(1).unwrap() {
            "/" => ("text/html", &*page),
            "/style.css" => ("text/css", style),
            _ => ("image/png", ""),
        };
        format!("200 OK\r\nContent-Type: {kind}\r\n\r\n{body}")
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let show = |has_pictures| {
        let mut manner = manner(40);
        manner.has_pictures = has_pictures;
        let load = page::Loader::forgetful().load(Request::get(server.clone()), manner);
        let page = runtime.block_on(load).unwrap();
        let paths = requests.try_iter().map(|request| {
            let path = request.split(' ').nth(1).unwrap();
            path.to_owned()
        });
        let mut paths: Vec<_> = paths.collect();
        paths.sort();
        (page.painting.grid.to_text(), paths)
    };
    let (text, paths) = show(false);
    assert_eq!(
        text.trim(),
        "One two three four five six seven\n\nA small cat in a tree\n\nEight \u{1f408} nine\n\n\
        A cat from the side\n\nTen",
        "{text}"
    );
    assert_eq!(paths, ["/", "/style.css"]);
    let (text, paths) = show(true);
    assert!(!text.contains("One two three four five"), "{text}");
    assert_eq!(
        paths,
        [
            "/",
            "/7.png",
            "/cat.png",
            "/emoji.png",
            "/icon.png",
            "/style.css"
        ]
    );
}

#[test]
fn cells_grow_to_fit_their_text() {
    let cell = "<th style='height:16px'>one<br>two<br>three<td>x";
    let html = format!("<table><tr style='height:16px'>{cell}<tr>{cell}</table>after");
    let grid = render(&html, 20);
    assert_eq!(grid.collisions, 0);
    let text = grid.to_text();
    let words: Vec<_> = text
        .split_whitespace()
        .filter(|word| *word != "x")
        .collect();
    assert_eq!(
        words,
        ["one", "two", "three", "one", "two", "three", "after"]
    );
    // They are as high as the page wants if their text needs less.
    let html = "<table cellspacing=0><tr><td style='height:48px;vertical-align:top'>one</table>two";
    assert_eq!(render(html, 20).to_text(), "one\n\n\ntwo\n");
}

#[test]
fn table_columns_fit_their_words() {
    let table = |table: &str, cell: &str| {
        let html = format!(
            "<style>td, th {{ padding: 0 }}</style><table style='{table}'>
            <tr><th style='{cell}'>Day<th>People<tr><td>31/12/2015<td>7.558.956</table>"
        );
        let grid = render(&html, 30);
        (grid.to_text().trim().to_owned(), grid.collisions)
    };
    let fitting = "Day     People\n31/12/2015 7.558.956";
    for cell in ["", "width: 3em", "width: 3em; box-sizing: border-box"] {
        for css in ["text-align: center", "display: block; text-align: center"] {
            assert_eq!(table(css, cell), (fitting.into(), 0), "{css}, {cell}");
        }
    }
    // A column that is wide enough keeps its width.
    let (text, _) = table("", "width: 160px; text-align: left");
    assert_eq!(
        text,
        "Day                   People\n31/12/2015           7.558.956"
    );
    // This asks for columns that do not depend on what is in them.
    let (text, _) = table("table-layout: fixed; width: 200px", "width: 40px");
    assert!(text.ends_with("31/12/7.558.956"), "{text}");
}

#[test]
fn tables_make_room_for_their_pictures() {
    let picture = "<img width=80 height=16 alt=picture>";
    let html = format!(
        "<style>td, th {{ padding: 0 }} table {{ width: 100% }}</style><table cellspacing=0>
        <tr><th colspan=2>Title<tr><td>{}<td style='width: 1px'><div>{picture}</div></table>",
        "word ".repeat(12)
    );
    // The text gets the 30 columns that the picture leaves.
    let expected = [
        "                  Title",
        "word word word word word word",
        "word word word word word word picture",
    ];
    assert_eq!(lines(&html, 40), expected);
}

#[test]
fn tables_ignore_what_is_placed_freely() {
    let marker = "<div style='position: absolute; left: 900px'>far</div>";
    let html = format!(
        "<table style='float: right; width: 80px' cellspacing=0><tr><td style='padding: 0'>
        <div style='position: relative'><div>map</div>{marker}</div></table>
        <p style='margin: 0'>{}",
        "word ".repeat(8)
    );
    let expected = ["word word word word word word map", "word word"];
    assert_eq!(lines(&html, 40), expected);
}

#[test]
fn tables_have_captions() {
    let table = |style: &str, caption: &str| {
        let html = format!(
            "<style>td, caption {{ padding: 0; text-align: left; {style} }}</style>
            <table cellspacing=0><caption>{caption}</caption>
            <tr><td>one<td style='padding-left: 8px'>two three</table>end"
        );
        lines(&html, 40)
    };
    assert_eq!(table("", "Title"), ["Title", "one two three", "end"]);
    // They are not a reason to make a table wider, except for a long word.
    let long = "A title of many words";
    assert_eq!(
        table("caption-side: bottom", long),
        ["one two three", "A title of", "many words", "end"]
    );
    let word = "Incomprehensibilities";
    assert_eq!(table("", word), [word, "one     two three", "end"]);
    assert_eq!(table("", ""), ["one two three", "end"]);
}

#[test]
fn captions_leave_the_columns_of_a_table_alone() {
    let html = "<style>td, caption { padding: 0; text-align: left }</style>
        <table cellspacing=0><caption style='width: 400px'>Title</caption>
        <tr><td style='width: 8px'>one<td>two<tr><td>three<td>four</table>";
    assert_eq!(lines(html, 40), ["Title", "one  two", "threefour"]);
}

#[test]
fn rows_do_not_need_a_table() {
    let rows = "<tr><td>one<td>two<tr><td>three<td>four";
    let cases: [(&str, &[&str]); 4] = [
        // Many pages do this so that wide tables scroll.
        ("<table>", &["one   two", "three four"]),
        (
            "<table><caption>title</caption><tbody>",
            &["title", "one   two", "three four"],
        ),
        (
            "<table><thead><tr><td>1<td>2</thead><tbody>",
            &["1     2", "one   two", "three four"],
        ),
        (
            "<table><tbody style='display: block'>",
            &["one   two", "three four"],
        ),
    ];
    for (start, expected) in cases {
        let style = "table { display: block; border-spacing: 0 } td { padding: 0 8px 0 0 }
            caption { text-align: left }";
        let html = format!("<style>{style}</style>{start}{rows}</table>end");
        assert_eq!(lines(&html, 40), [expected, &["end"]].concat(), "{start}");
    }
    let html =
        "<style>.r { display: table-row } i { display: table-cell; padding-right: 8px }</style>
        before <div class=r><i>one</i><i>two</i></div> <div class=r><i>three</i><i>four</i></div>
        after";
    let expected = ["before", "one   two", "three four", "after"];
    assert_eq!(lines(html, 40), expected);
}

#[test]
fn everything_in_a_table_is_shown() {
    let cases: [(&str, &[&str]); 13] = [
        ("<div class=t>text</div>", &["text"]),
        ("<div class=t><b>some</b> text</div>", &["some text"]),
        ("<div class=t><p>one</p><p>two</p></div>", &["one", "two"]),
        // Cells next to each other are in the same row.
        ("<div class=t><i>one</i><i>two</i></div>", &["onetwo"]),
        (
            "<div class=t><i>one</i>text<i>two</i></div>",
            &["onetexttwo"],
        ),
        ("<div class=t><div class=r>text</div></div>", &["text"]),
        (
            "<div class=t>before<div class=r><i>one</i></div>after</div>",
            &["before", "one", "after"],
        ),
        ("<div class=t><div class=t>inner</div></div>", &["inner"]),
        (
            "<div class=t><div style='display: flex'><b>a</b><b>b</b></div></div>",
            &["ab"],
        ),
        // The same goes for what is in a group of rows.
        (
            "<div class=t><div class=g><p>one</p>two</div></div>",
            &["one", "two"],
        ),
        (
            "<div class=t><div class=g><i>one</i><b class=c>title</b></div></div>",
            &["title", "one"],
        ),
        (
            "<div class=t><div class=g><b class=t>inner</b></div></div>",
            &["inner"],
        ),
        ("<div class='t q'>quote</div>", &["(quote)"]),
    ];
    for (html, expected) in cases {
        let style = ".t { display: table } .r { display: table-row } i { display: table-cell }
            .g { display: table-row-group } .c { display: table-caption } p { margin: 0 }
            .q:before { content: '(' } .q:after { content: ')' }";
        let html = format!("<style>{style}</style>{html}<div>end</div>");
        let expected = [expected, &["end"]].concat();
        assert_eq!(lines(&html, 40), expected, "{html}");
    }
}

#[test]
fn pictures_in_frames_are_shown() {
    let html = format!(
        "<style>figure {{ display: table; margin: 0; float: right }}
        figcaption {{ display: table-caption; caption-side: bottom }}</style>
        <figure><a><img src=\"{}\"></a><figcaption>A red and blue picture</figcaption></figure>
        beside",
        red_and_blue()
    );
    let page = load(&html, 20);
    let grid = &page.painting.grid;
    let (red, blue, white) = ([255, 0, 0], [0, 0, 255], [255; 3]);
    assert_eq!(
        backgrounds(grid, 0),
        [&[white; 10][..], &[red; 5], &[blue; 5]].concat()
    );
    let text = grid.to_text();
    let text: Vec<_> = text.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(
        text,
        [
            "beside",
            "          A red and",
            "          blue",
            "          picture"
        ]
    );
}

#[test]
fn boxes_that_float_can_have_labels() {
    let html = "<style>div { position: relative; height: 48px; width: 160px }
        b { float: left; position: relative; width: 160px; height: 48px; background: red }
        i { position: absolute; left: 16px; top: 16px }</style>
        <div><b>map</b><i>label</i></div>";
    assert_eq!(lines(html, 20), ["map", "  label"]);
}

#[test]
fn texts_of_styles_can_be_anywhere_in_a_line() {
    let style = "<style>b::before { content: '<' } b::after { content: '>' } .c { display: contents }</style>";
    for html in [
        "<p>a <b>text</b>",
        "<p>a <a href=/><b>text</b></a>",
        "<p>a <a href=/><i><u><b>text</b></u></i></a>",
        "<p>a <u class=c><u class=c><b>text</b></u></u>",
        "<p>a <u class=c><i><b>text</b></i></u>",
        "<p>a <u style='display:inline-block'><i><b>text</b></i></u>",
    ] {
        assert_eq!(lines(&format!("{style}{html}"), 40), ["a <text>"], "{html}");
    }
}

#[test]
fn boxes_with_a_layer_are_above_others() {
    // Buttons often have their background in a box that comes before the text.
    for (outer, inner) in [
        ("display: inline-flex", "z-index: 0"),
        ("display: inline-grid", "z-index: 0"),
        ("display: inline-block", "opacity: 0.9"),
        ("display: inline-block", "transform: translateX(0)"),
        ("display: inline-block", "position: relative"),
    ] {
        let html = format!(
            "<style>a {{ {outer}; position: relative }} i {{ position: absolute; inset: 0; background: red }}
            b {{ display: block; {inner} }}</style><a><i></i><span><b>go</b></span></a><a><i></i><b>on</b></a>"
        );
        let shown = if inner.starts_with('z') {
            "  on"
        } else {
            "goon"
        };
        assert_eq!(lines(&html, 20), [shown], "{inner}");
    }
}

#[test]
fn boxes_made_for_a_word_do_not_break_it() {
    for tenths in 0..30 {
        let html = format!(
            "<style>table {{ width: 10px; overflow-wrap: break-word }}
            td {{ padding: 0 {}px }}</style>
            <table><tr><td>extraordinary words<td>software</table>",
            f64::from(tenths) / 10.0
        );
        let text = render(&html, 40).to_text();
        assert!(
            text.contains("extraordinary") && text.contains("software"),
            "{text}"
        );
    }
}

#[test]
fn sideways_names_go_from_top_to_bottom() {
    let html = "<style>a { white-space: nowrap } td, th { padding: 0 16px } td { padding: 0 }
        div { position: absolute; transform: translate(-50%, -50%) rotate(270deg) }</style>
        <table><tr><th><div><a href='/cats'>Cats (all)</a></div>
        <td>1<br>2<br>3<br>4<br>5<br>6<br>7<br>8<br>9</table>";
    let page = open(html, 20);
    let grid = &page.painting.grid;
    let rows = ["C", "a", "t", "s", "(", "a", "l", "l", ")"];
    let expected: Vec<_> = rows
        .iter()
        .zip(1..)
        .map(|(c, n)| format!("  {c}  {n}"))
        .collect();
    assert_eq!(lines(html, 20), expected);
    assert_eq!(grid.collisions, 0);
}

#[test]
fn columns_are_laid_out_as_one() {
    let html = "<div style='float:right;width:40px;height:64px'>side</div>\
        <div style='column-width:80px'>one two three four five six</div>";
    assert_eq!(
        lines(html, 16),
        ["one two    side", "three four", "five six"]
    );
}

#[test]
fn colors_come_from_the_page() {
    let grid = render(
        "<p style='margin:0;color:#010203;background:#0a0b0c'>x</p>",
        1,
    );
    assert_eq!(grid.to_ansi(), "\x1b[0;38;2;1;2;3;48;2;10;11;12mx\x1b[0m\n");
}

#[test]
fn headings_are_bold() {
    let grid = render("<h2 style='margin:0;font-weight:normal'>x</h2>", 1);
    assert!(grid.to_ansi().starts_with("\x1b[0;1;38"));
}

#[test]
fn masked_icons_are_not_drawn_as_blocks() {
    let icon = "width:16px;height:16px;background:#000;mask-image:url(icon.svg)";
    let html = format!("<div style='{icon}'></div>");
    assert!(!render(&html, 2).to_ansi().contains("48;2;0;0;0"));
}

#[test]
fn links_are_underlined() {
    let grid = render("<a href=x>go <span>on</span></a>", 5);
    assert_eq!(grid.to_ansi().matches("\x1b[0;4;").count(), 1);
}

#[test]
fn drawing_over_text_is_counted() {
    let overlap = "<p style='margin:0'>aaa</p><p style='margin:-16px 0 0'>bb</p>";
    assert_eq!(render(overlap, 9).collisions, 2);
    assert_eq!(render("<p>aaa</p><p>bb</p>", 9).collisions, 0);
}

/// What is seen of labels in a box of 20 by 3 cells. Each has a place in pixels and a text.
fn labels(style: &str, labels: &[(i32, i32, &str)]) -> Vec<String> {
    let labels: String = labels
        .iter()
        .map(|(x, y, text)| format!("<b style='left:{x}px;top:{y}px'>{text}</b>"))
        .collect();
    let style =
        format!("div {{ position: relative; height: 48px }} b {{ position: absolute; {style} }}");
    let text = render(&format!("<style>{style}</style><div>{labels}</div>"), 20).to_text();
    text.lines().map(String::from).collect()
}

#[test]
fn labels_make_room_for_each_other() {
    let two = |x, y| labels("", &[(16, 16, "Paris"), (x, y, "Berlin")]);
    assert_eq!(two(80, 16), ["", "  Paris   Berlin", ""]);
    // To the side if that is near enough, or else to another row.
    assert_eq!(two(48, 16), ["", "  Paris Berlin", ""]);
    assert_eq!(two(24, 16), ["   Berlin", "  Paris", ""]);
    // The nearest row is not free here.
    let three = [(16, 16, "Paris"), (0, 0, "Amsterdam"), (24, 16, "Berlin")];
    assert_eq!(labels("", &three), ["Amsterdam", "  Paris", "   Berlin"]);
    // Labels stay on the page.
    let last = [(120, 32, "Rome"), (112, 32, "Milan")];
    assert_eq!(
        labels("", &last),
        ["", "              Milan", "               Rome"]
    );
}

#[test]
fn only_labels_make_room() {
    // The text of a box has to stay in it.
    let boxes = [(0, 16, "one"), (24, 16, "two")];
    assert_eq!(labels("background: red", &boxes), ["", "onetwo", ""]);
    // Pages hide text by placing it far away.
    let hidden = [(0, 0, "seen"), (-800, 0, "gone"), (-16, 0, "half")];
    assert_eq!(labels("", &hidden)[0], "lfen");
    // Long texts are not labels.
    let long = "<p>first</p><p style='position: absolute; top: 0'>";
    let html = format!(
        "<style>p {{ margin: 0 }}</style>{long}{}",
        "word ".repeat(8)
    );
    assert!(render(&html, 20).collisions > 0);
}

/// The target of each link on a page, with the column and row of its first cell.
fn link_spots(page: &Page) -> Vec<(String, usize, usize)> {
    let spots = page
        .painting
        .grid
        .actions_in(0..page.painting.grid.height());
    spots
        .iter()
        .map(|spot| match &page.painting.actions[spot.id as usize] {
            Action::Open { address, .. } => (address.clone(), spot.col, spot.row),
            _ => panic!("not a link"),
        })
        .collect()
}

#[test]
fn links_are_found_where_they_are_drawn() {
    let html = "<p style='margin:0'>go <a href=one>on <b>and</b> on</a> <a href=two>x</a></p>\
        <a href=three><div>block</div></a><a>no target</a>";
    let page = open(html, 20);
    assert_eq!(
        link_spots(&page),
        [
            ("one".into(), 3, 0),
            ("two".into(), 13, 0),
            ("three".into(), 0, 1)
        ]
    );
    assert_eq!(page.painting.grid.actions_in(1..9).len(), 1);
}

#[test]
fn links_resolve_against_the_page() {
    let page = open("", 20);
    let resolve = |href| page.resolve(href).map(String::from);
    assert_eq!(
        resolve("next?a=b#c").unwrap(),
        "https://example.com/dir/next?a=b#c"
    );
    assert_eq!(resolve("//other.org").unwrap(), "https://other.org/");
    assert!(resolve("mailto:someone").is_err());
    assert!(resolve("javascript:alert(1)").is_err());
    assert!(resolve("file:///etc/passwd").is_err());
}

#[test]
fn anchors_know_their_row() {
    let html = "<p style='margin:0' id=top>a<br>b <span id=inline>c</span></p>\
        <table cellspacing=0 cellpadding=0><tr><td>x<tr id=row><td>y</table>";
    let page = open(html, 20);
    let row = |id: &str| page.painting.anchors.get(id).copied();
    assert_eq!(
        (row("top"), row("inline"), row("row")),
        (Some(0), Some(1), Some(3))
    );
    assert_eq!(row("missing"), None);
}

#[test]
fn pages_can_say_what_their_links_are_relative_to() {
    let next = |html: &str| open(html, 20).resolve("next").map(String::from);
    let plain = "https://example.com/dir/next";
    for (html, expected) in [
        ("<base href=/app/>", "https://example.com/app/next"),
        ("<base href=https://b.test/x/y>", "https://b.test/x/next"),
        // Only the first one with an address counts.
        (
            "<base target=_blank><base href=a/><base href=b/>",
            "https://example.com/dir/a/next",
        ),
        ("<template><base href=/app/></template>", plain),
        ("<svg><base href=/app/></svg>", plain),
        ("<base href=https://:x/>", plain),
        ("<base href=data:text/html,x>", plain),
        ("<base href=javascript:x>", plain),
    ] {
        assert_eq!(next(html).as_deref(), Ok(expected), "{html}");
    }
    // This is no way to local files.
    assert!(next("<base href=file:///etc/>").is_err());
    let page = open("<base href=/app/>", 20);
    let picture = page.resolve_image("a.png").unwrap();
    assert_eq!(picture.as_str(), "https://example.com/app/a.png");
}

#[test]
fn pages_load_their_files_from_where_they_say() {
    let page = "200 OK\r\n\r\n<link rel=stylesheet href=before.css><base href=/app/>\
        <link rel=stylesheet href=after.css><style>p { background: url(back.png) }</style>\
        <p style='border-image: url(border.png) 1'>text<img src=a.png><img src=/b.png>";
    let (server, requests) = serve_with(move |request| {
        if request.starts_with("GET /deep/page ") {
            page
        } else {
            "404 Not Found\r\n\r\nno such file"
        }
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let request = Request::get(server.join("/deep/page").unwrap());
    let loader = page::Loader::forgetful();
    let page = runtime.block_on(loader.load(request, manner(40))).unwrap();
    assert_eq!(page.resolve("x").unwrap(), server.join("/app/x").unwrap());
    let mut paths: Vec<_> = requests
        .try_iter()
        .map(|request| request.split(' ').nth(1).unwrap().to_owned())
        .collect();
    paths.sort();
    let expected = [
        "/app/a.png",
        "/app/after.css",
        "/app/back.png",
        "/app/border.png",
        "/b.png",
    ];
    assert_eq!(paths[..5], expected);
    assert_eq!(paths[5..], ["/deep/before.css", "/deep/page"]);
}

#[test]
fn anchors_are_never_outside_of_the_page() {
    // The second one is where the box ends that cuts it off, and the last one beyond the longest page.
    let html = "<body style='margin:0'><p style='margin:0' id=top>one</p>\
        <div style='height:32px;overflow:hidden'><div style='height:3200px'></div><p id=cut>two</div>three";
    let page = open(html, 20);
    assert!(page.painting.is_valid());
    assert_eq!(page.painting.grid.height(), 4);
    assert_eq!(page.painting.anchors["cut"], 3);
    let page = open("<div style='height:9999999px'></div><p id=end>end", 20);
    assert!(page.painting.is_valid());
    assert_eq!(page.painting.anchors["end"], page.painting.grid.height());
}

#[test]
fn pages_can_be_laid_out_again_for_another_width() {
    let html = "<table cellspacing=0 cellpadding=0 style='float:right;width:16px'>\
        <tr><td>abcdefgh</table><p style='margin:0'>one<b style='margin-left:8px'>two</b> three</p>";
    let mut page = open(html, 40);
    let wide = page.painting.grid.to_text();
    page.refit(16, 40, 0).unwrap();
    assert_eq!(page.painting.grid.to_text(), "one two abcdefgh\nthree\n");
    page.refit(40, 40, 0).unwrap();
    assert_eq!(page.painting.grid.to_text(), wide);
}

#[test]
fn a_crash_in_the_layout_engine_becomes_an_error() {
    assert_eq!(page::guarded(|| 1), Ok(1));
    assert!(page::guarded(|| -> i32 { panic!("expected by this test") }).is_err());
}

#[test]
fn elements_can_be_nested_as_deeply_as_a_page_wants() {
    // Without a limit, this takes minutes and more memory than there is for it.
    let count = 9_000;
    for name in ["div", "b"] {
        let parts = (0..count).map(|n| match n % 1000 {
            0 => format!("<{name}>t{n} "),
            _ => format!("<{name}>"),
        });
        let html = parts.collect::<String>() + &format!("deep</{name}> after");
        let text = render(&html, 80).to_text();
        let expected: Vec<_> = (0..count).step_by(1000).map(|n| format!("t{n}")).collect();
        let expected = expected.join(" ") + " deep after";
        assert_eq!(
            text.split_whitespace().collect::<Vec<_>>().join(" "),
            expected
        );
    }
    let html = format!("{}a<i>b</i>c<i><u>d</u>e</i>f", "<b>".repeat(600));
    let doc = page::parse_still(&html.into(), page::viewport(40, 40), None, None, "");
    let nodes = || inside(&doc, doc.root_node().id);
    let elements = nodes().filter(|node| node.element_data().is_some());
    let depth = elements.map(|node| around(&doc, node.id).count()).max();
    assert_eq!(depth, Some(512));
    let knows_parent = |node: &blitz_dom::Node| {
        let mut children = node.children.iter();
        children.all(|id| doc.get_node(*id).unwrap().parent == Some(node.id))
    };
    assert!(nodes().all(knows_parent));
    let text: String = nodes()
        .filter_map(|node| node.text_data())
        .map(|text| &*text.content)
        .collect();
    assert_eq!(text, "abcdef");
}

#[test]
fn many_texts_are_built_at_once_and_stay_in_order() {
    let rows = (0..700).map(|n| match n % 3 {
        0 => format!("<p>row <b>number</b> {n}"),
        1 => format!("<p>row {}number {n}", "<i>".repeat(200)),
        _ => format!("<p>row <span style='display: inline-block'>number {n}</span>"),
    });
    let html = "<style>p { margin: 0 }</style>".to_owned() + &rows.collect::<String>();
    let text = render(&html, 40).to_text();
    let expected = (0..700).map(|n| format!("row number {n}"));
    assert!(text.lines().map(str::trim_end).eq(expected), "{text}");
}

/// A picture that is red on the left and blue on the right, as a `data:` address.
fn red_and_blue() -> String {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='80' height='64'>\
        <rect width='40' height='64' fill='red'/>\
        <rect x='40' width='40' height='64' fill='blue'/></svg>";
    format!(
        "data:image/svg+xml,{}",
        svg.replace('<', "%3C")
            .replace('>', "%3E")
            .replace(' ', "%20")
    )
}

/// Shows a page without scripts, and with all of its images.
pub fn manner(cols: usize) -> page::Manner {
    page::Manner {
        cell: None,
        cols,
        rows: 40,
        patience: page::RESOURCE_TIMEOUT,
        scripts: page::Allow::None,
        reuse: crate::wire::Reuse::Allowed,
        has_pictures: true,
        has_backdrops: true,
        is_dark: false,
        darkens: false,
        density: None,
        has_large_titles: false,
        has_panes: false,
    }
}

fn load(html: &str, cols: usize) -> Page {
    load_as(html, manner(cols))
}

fn load_as(html: &str, manner: page::Manner) -> Page {
    let name = format!(
        "ocelot-test-{}-{:?}.html",
        std::process::id(),
        std::thread::current().id()
    );
    let path = std::env::temp_dir().join(name);
    std::fs::write(
        &path,
        format!("<!doctype html><style>body {{ margin: 0 }}</style>{html}"),
    )
    .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let url = Url::from_file_path(&path).unwrap();
    let page = runtime.block_on(page::Loader::forgetful().load(Request::get(url), manner));
    std::fs::remove_file(path).unwrap();
    page.unwrap()
}

/// The background color of each cell in a row.
fn backgrounds(grid: &Grid, row: i64) -> Vec<[u8; 3]> {
    (0..grid.cols as i64)
        .map(|col| grid.background(col, row))
        .collect()
}

#[test]
fn images_are_drawn_in_place() {
    let page = load(
        &format!(
            "<img src=\"{}\" style='display:block;margin-left:8px'>",
            red_and_blue()
        ),
        12,
    );
    let (red, blue, white) = ([255, 0, 0], [0, 0, 255], [255; 3]);
    let expected = [&[white][..], &[red; 5], &[blue; 5], &[white]].concat();
    assert_eq!(backgrounds(&page.painting.grid, 0), expected);
    assert_eq!(backgrounds(&page.painting.grid, 3), expected);
    assert_eq!(page.painting.grid.height(), 4);
    assert_eq!(page.painting.grid.images_in(0..4).len(), 1);
}

#[test]
fn clear_parts_of_images_do_not_hide_text() {
    let svg = "%3Csvg xmlns='http://www.w3.org/2000/svg' width='80' height='32'%3E\
        %3Crect width='40' height='32' fill='red'/%3E%3C/svg%3E";
    let html = format!(
        "<div>hidden seen</div><a href=x><img src=\"data:image/svg+xml,{svg}\"
        style='position:absolute;top:0;left:0'></a>"
    );
    let page = load(&html, 12);
    assert_eq!(page.painting.grid.to_text().trim_end(), "     n seen");
    assert_eq!(link_spots(&page), [("x".into(), 0, 0)]);
}

#[test]
fn images_keep_their_shape_or_fill_their_box() {
    let image = |fit| {
        format!(
            "<img src=\"{}\" style='display:block;width:160px;height:64px;object-fit:{fit}'>",
            red_and_blue()
        )
    };
    let row = |fit| backgrounds(&load(&image(fit), 20).painting.grid, 1);
    let (red, blue, white) = ([255, 0, 0], [0, 0, 255], [255; 3]);
    assert_eq!(row("fill"), [[red; 10], [blue; 10]].concat());
    assert_eq!(row("cover"), [[red; 10], [blue; 10]].concat());
    assert_eq!(
        row("contain"),
        [&[white; 5][..], &[red; 5], &[blue; 5], &[white; 5]].concat()
    );
}

#[test]
fn missing_images_keep_their_space_and_show_their_description() {
    let html = "<style>img { display: block; height: auto }</style>\
        <img src=missing.png width=80 height=64 alt=cat><p style='margin:0'>after</p>";
    let page = open(html, 20);
    assert_eq!(page.painting.grid.to_text(), "cat\n\n\n\nafter\n");
}

#[test]
fn links_around_images_can_be_followed() {
    let page = open("<a href=x><img src=missing.png width=80 height=64></a>", 20);
    assert_eq!(link_spots(&page), [("x".into(), 0, 0)]);
}

#[test]
fn the_largest_version_of_an_image_is_opened() {
    let largest = |attrs: &str| {
        let page = open(&format!("<img {attrs} width=80 height=64>"), 20);
        page.painting.images.first().cloned()
    };
    assert_eq!(largest("src=a.png").as_deref(), Some("a.png"));
    assert_eq!(
        largest("src=a.png srcset='b.png 1.5x, c.png 2x'").as_deref(),
        Some("c.png")
    );
    assert_eq!(
        largest("src=a.png srcset='b.png 900w, c.png 300w'").as_deref(),
        Some("b.png")
    );
    assert_eq!(largest("srcset='b.png'").as_deref(), Some("b.png"));
    assert_eq!(largest(""), None);
}

#[test]
fn the_same_text_stays_on_top_when_the_page_changes() {
    let text: String = (0..30)
        .map(|n| format!("<p id=p{n}>{}</p>", "word ".repeat(40)))
        .collect();
    let mut page = open(&text, 80);
    let top = page.painting.anchors["p20"];
    let new_top = page.refit(40, 40, top).unwrap();
    assert_eq!(new_top, page.painting.anchors["p20"]);
    assert!(new_top > top);
    // The end of a paragraph is still its end.
    let end = page.refit(80, 40, new_top + 4).unwrap();
    assert_eq!(end, top + 2);
}

const ICON: &str = "<style>.icon { display: inline-block; width: 16px; height: 16px }\
    .hidden { position: absolute; width: 1px; height: 1px; overflow: hidden }</style>";

/// The text of a page that has icons in it.
fn with_icons(html: &str, cols: usize) -> Vec<String> {
    lines(&format!("{ICON}{html}"), cols)
}

#[test]
fn icons_are_replaced_by_their_name() {
    let icon = "<i class=icon></i>";
    for named in [
        format!("<a href=x>{icon}<span class=hidden>Search</span></a>"),
        format!("<a href=x aria-label=Search title=other>{icon}</a>"),
        "<a href=x><i class=icon title=Search></i></a>".into(),
        "<a href=x><i class=icon>\u{e001}</i><b class=hidden>Search</b></a>".into(),
        format!("<form><button aria-label=Search style='background:none'>{icon}</button></form>"),
    ] {
        let text = with_icons(&named, 20);
        assert_eq!(text.join("").trim(), "Search", "{named}");
    }
    // A link to nowhere is a button.
    let button = format!("<a href='#' aria-label=Search>{icon}</a>");
    assert_eq!(with_icons(&button, 20), ["Search"]);
    let vote = "<a href=x><div class=icon title=upvote></div></a>";
    assert_eq!(with_icons(vote, 20), ["▲"]);
    // A space is nothing to see, but takes the place of the name here.
    let space = format!("<a href=x aria-label=Search>{icon}&nbsp;</a>");
    assert_eq!(with_icons(&space, 20), ["◆"]);
}

#[test]
fn icon_names_can_be_picked() {
    let page = open(
        &format!("{ICON}<a href=x aria-label=Search><i class=icon></i></a>"),
        20,
    );
    assert_eq!(link_spots(&page), [("x".into(), 0, 0)]);
}

#[test]
fn icon_names_only_use_empty_space() {
    let icon = |name: &str| format!("<a href={name} aria-label={name}><i class=icon></i></a>");
    let after = |text: &str| with_icons(&format!("{}{text}", icon("Search")), 20);
    assert_eq!(after("<span style='margin-left:16px'>end"), ["◆   end"]);
    assert_eq!(after("<span style='margin-left:32px'>end"), ["Sear… end"]);
    assert_eq!(
        after("<span style='margin-left:80px'>end"),
        ["Search      end"]
    );
    // At the right edge, a name grows to the left.
    let right = format!("<div style='text-align:right'>go {}</div>", icon("Menu"));
    assert_eq!(with_icons(&right, 20), ["               go ◆"]);
    let right = format!("<div style='text-align:right'>{}</div>", icon("Menu"));
    assert_eq!(with_icons(&right, 20), ["                Menu"]);
    // Two icons share the space between them.
    let two = format!("{}{}", icon("First"), icon("Second"));
    assert_eq!(with_icons(&two, 20), ["◆ Second"]);
}

#[test]
fn icon_names_can_have_several_rows() {
    let icon = |name: &str, style: &str| {
        let html = format!("<a href=x aria-label='{name}' style='display: block; {style}'></a>");
        let text = render(
            &format!("<style>body {{ margin: 0 }}</style>{html}<b>end"),
            9,
        )
        .to_text();
        text.lines()
            .map(|row| row.trim_end().to_owned())
            .collect::<Vec<_>>()
    };
    let small = "width: 72px; height: 48px";
    assert_eq!(
        icon("Get it on Google", small),
        ["Get it on", " Google", "", "end"]
    );
    assert_eq!(
        icon("Get it on Google Play", small),
        ["Get it on", " Google", "  Play", "end"]
    );
    assert_eq!(icon("Google", small), ["", " Google", "", "end"]);
    assert_eq!(icon("Get it now", small), [" Get it", "   now", "", "end"]);
    assert_eq!(
        icon("Get it on Google", "width: 72px; height: 80px"),
        ["", "Get it on", " Google", "", "", "end"]
    );
    // One row is better, if there is room beside the icon.
    assert_eq!(
        icon("Get it", "width: 24px; height: 48px"),
        ["", "Get it", "", "end"]
    );
    // It is cut off if there is not enough room for it, or a word would not be in one piece.
    assert_eq!(
        icon("Get it on Google Play now and here", small),
        ["", "Get it o…", "", "end"]
    );
    assert_eq!(icon("Get information", small), ["", "Get info…", "", "end"]);
    assert_eq!(
        icon("Get it on Google", "width: 72px; height: 16px"),
        ["Get it o…", "end"]
    );
    let large = "width: 72px; height: 80px";
    assert_eq!(
        icon("Get it on Google Play now and here", large)[2],
        "Get it o…"
    );
    // A space stays between it and a text beside it.
    let html =
        "<body style='margin: 0; position: relative'>Get<br>the<a href=x aria-label='one more'
        style='position: absolute; left: 24px; top: 0; width: 40px; height: 32px'></a>";
    assert_eq!(render(html, 8).to_text().trim_end(), "Get one\nthe more");
    // Names can use the room of others in the rows that these do not need.
    let beside = |name: &str| {
        let html = format!(
            "<style>a {{ position: absolute; top: 0 }}</style><body style='margin: 0; height: 64px; position: relative'>
            <a href=x aria-label=Search style='left: 0; width: 16px; height: 16px'></a>
            <a href=y aria-label='{name}' style='left: 24px; width: 72px; height: 48px'></a>"
        );
        let text = render(&html, 12).to_text();
        text.lines()
            .map(|row| row.trim_end().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(beside("Two")[..2], ["Search", "      Two"]);
    assert_eq!(beside("Get it on Google")[..2], ["Search", "Get it on G…"]);
}

#[test]
fn icons_around_others_have_no_name() {
    let icon = |name: &str| format!("<a href={name} aria-label={name}><i class=icon></i></a>");
    let html = format!(
        "<button style='padding: 0'>{} &nbsp; &nbsp; {}</button>",
        icon("One"),
        icon("Two")
    );
    assert_eq!(with_icons(&html, 20), ["One   Two"]);
    // The one inside has none here.
    let html =
        "<a href=x aria-label=Outside><button class=icon style='background: none'></button></a>";
    assert_eq!(with_icons(html, 20), ["Outside"]);
}

#[test]
fn icon_names_can_be_seen() {
    // Whether the name is in this color.
    let has_color = |style: &str, [r, g, b]: [u8; 3]| {
        let html = format!(
            "<body style='margin: 0; background: #123'>
            <a href=x aria-label=Name style='display: block; height: 16px; {style}'></a>"
        );
        let row = render(&html, 20).to_ansi();
        let name = &row[..row.find("Name").unwrap()];
        name.rsplit("\x1b[")
            .next()
            .unwrap()
            .contains(&format!("38;2;{r};{g};{b};"))
    };
    assert!(has_color("color: #ff0", [255, 255, 0]));
    for style in [
        "color: transparent",
        "color: rgb(0 0 0 / 40%)",
        "color: #112234",
    ] {
        assert!(has_color(style, [255; 3]), "{style}");
    }
    assert!(has_color("background: #eee; color: #fff", [0; 3]));
}

#[test]
fn icons_behind_a_sheet_have_no_name() {
    let behind = |sheet: &str| {
        let html = format!(
            "<a href=x aria-label=Search><i class=icon></i></a>\
             <div style='position: fixed; inset: 0; background: {sheet}'><p>Cookies?</div>"
        );
        with_icons(&html, 30).join("\n")
    };
    assert!(behind("rgb(0 0 0 / .3)").contains("Search"));
    let hidden = behind("rgb(0 0 0 / .7)");
    assert!(
        hidden.contains("Cookies?") && !hidden.contains("Search"),
        "{hidden}"
    );
}

#[test]
fn icons_that_add_nothing_have_no_name() {
    let icon = "<i class=icon></i>";
    for html in [
        format!("<a href=x>Text {icon}</a>"),
        format!("<a href=x aria-label=Again>{icon}</a><a href=x>Text</a>"),
        format!("<a href=x aria-label=Again aria-hidden=true>{icon}</a>Text"),
        format!("<a href='#here' aria-label=Permalink>{icon}</a>Text"),
        format!("<a href=x>{icon}</a>Text"),
        format!("<a href=x aria-label=Gone style='visibility:hidden'>{icon}</a>Text"),
        "<a href=x aria-label=Skip class=hidden></a>Text".into(),
        "<div style='position:relative'><a href=x aria-label=Card \
         style='position:absolute;inset:0'></a>Text</div>"
            .into(),
    ] {
        assert_eq!(with_icons(&html, 20).join("").trim(), "Text", "{html}");
    }
}

/// Answers every request to a path with the same response. Gives the server's address.
pub fn serve(answers: &'static [(&str, &str)]) -> Url {
    serve_and_tell(answers).0
}

/// Like [`serve`], and also tells what was asked for.
fn serve_and_tell(answers: &'static [(&str, &str)]) -> (Url, Receiver<String>) {
    serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let answer = answers.iter().find(|(served, _)| *served == path);
        let answer = answer.map_or("404 Not Found\r\n\r\nno such file", |(_, answer)| answer);
        answer.to_owned()
    })
}

/// Starts a server that turns requests into answers. Gives its address, and tells what was asked
/// for.
pub fn serve_with<A: Into<Vec<u8>>>(
    answer: impl Fn(&str) -> A + Send + 'static,
) -> (Url, Receiver<String>) {
    use std::io::Write;
    let (sender, requests) = std::sync::mpsc::channel();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let request = read_request(&mut stream);
            let answer: Vec<u8> = answer(&request).into();
            // Whoever gets the answer can rely on the request being known by then.
            let _ = sender.send(request);
            // Without a word about it, the browser could send its next request to a closed connection.
            let start = answer.iter().position(|byte| *byte == b'\r').unwrap();
            let (status, rest) = answer.split_at(start);
            let parts = [b"HTTP/1.1 ", status, b"\r\nConnection: close", rest];
            let _ = stream.write_all(&parts.concat());
        }
    });
    (Url::parse(&address).unwrap(), requests)
}

/// A server that shows a page, and that answers everything else bit by bit.
pub struct Dripping {
    pub url: Url,
    /// What to send next, or nothing to close the connection.
    say: std::sync::mpsc::Sender<Option<Vec<u8>>>,
    /// The first line of each request, and `gone` whenever the browser has closed a connection.
    told: Receiver<String>,
}

impl Dripping {
    pub fn start(page: &'static str) -> Self {
        use std::io::{Read, Write};
        let (say, said) = std::sync::mpsc::channel::<Option<Vec<u8>>>();
        let (tell, told) = std::sync::mpsc::channel();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let request = read_request(&mut stream);
                let start = request.lines().next().unwrap_or_default().to_owned();
                if start.starts_with("GET / ") {
                    let start = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html";
                    let _ = stream.write_all(format!("{start}\r\n\r\n{page}").as_bytes());
                    continue;
                }
                let _ = tell.send(start);
                let (mut reader, tell) = (stream.try_clone().unwrap(), tell.clone());
                let (is_over, over) = std::sync::mpsc::channel::<()>();
                std::thread::spawn(move || {
                    let _ = reader.read(&mut [0; 16]);
                    // Closing it here also ends the wait.
                    if over.try_recv().is_err() {
                        let _ = tell.send("gone".into());
                    }
                });
                while let Ok(Some(part)) = said.recv() {
                    if stream.write_all(&part).is_err() {
                        break;
                    }
                }
                let _ = is_over.send(());
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        });
        Self {
            url: Url::parse(&address).unwrap(),
            say,
            told,
        }
    }

    pub fn say(&self, part: impl Into<Vec<u8>>) {
        self.say.send(Some(part.into())).unwrap();
    }

    /// Closes the connection.
    pub fn stop(&self) {
        self.say.send(None).unwrap();
    }

    /// The next request, no matter who has closed the connection of the last one.
    pub fn asked(&self) -> String {
        loop {
            let told = self.told();
            if told != "gone" {
                return told;
            }
        }
    }

    /// Whether something new was told, and that this is it.
    pub fn has_told(&self, what: &str) -> bool {
        self.told.try_recv().is_ok_and(|told| told == what)
    }

    pub fn told(&self) -> String {
        self.told
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
    }
}

pub fn read_request(from: &mut impl std::io::Read) -> String {
    let mut request = Vec::new();
    loop {
        let mut part = [0; 4096];
        let length = from.read(&mut part).unwrap_or(0);
        request.extend(&part[..length]);
        let text = String::from_utf8_lossy(&request);
        let is_complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
            let head = head.to_ascii_lowercase();
            let mut lines = head.lines();
            let expected = lines.find_map(|line| line.strip_prefix("content-length: "));
            body.len() >= expected.map_or(0, |length| length.parse().unwrap())
        });
        if is_complete || length == 0 {
            return text.into_owned();
        }
    }
}

#[test]
fn servers_are_told_that_a_page_is_wanted() {
    let (server, requests) = serve_and_tell(&[("/", "200 OK\r\n\r\n<p>fine<img src=/a.png>")]);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let loader = page::Loader::forgetful();
    let load = loader.load(Request::get(server), manner(40));
    runtime.block_on(load).unwrap();
    let accept = |request: String| {
        let mut lines = request.lines().map(str::to_ascii_lowercase);
        lines.find_map(|line| Some(line.strip_prefix("accept: ")?.to_owned()))
    };
    let page = accept(requests.recv().unwrap()).unwrap();
    assert!(page.starts_with("text/html,"), "{page}");
    let image = accept(requests.recv().unwrap()).unwrap();
    assert!(image.starts_with("image/"), "{image}");
}

#[test]
fn pages_that_explain_a_problem_are_shown() {
    let server = serve(&[
        (
            "/login",
            "422 Unprocessable Entity\r\n\r\n<title>Log in</title><p>Wrong password<img src=/gone.png>",
        ),
        ("/empty", "500 Internal Server Error\r\n\r\n \n"),
        ("/fine", "200 OK\r\n\r\n<p>fine"),
    ]);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let load = |path: &str| {
        let loader = page::Loader::forgetful();
        let request = Request::get(server.join(path).unwrap());
        runtime.block_on(loader.load(request, manner(40)))
    };
    let page = load("/login").unwrap();
    assert!(page.painting.grid.to_text().contains("Wrong password"));
    let problem = "The server answered 422 Unprocessable Entity";
    assert_eq!(page.problem.as_deref(), Some(problem));
    assert_eq!(load("/fine").unwrap().problem, None);
    let error = load("/empty").err().unwrap();
    assert!(error.contains("500"), "{error}");
}

#[test]
fn only_pages_are_shown_as_pages() {
    let server = serve(&[
        (
            "/page",
            "200 OK\r\nContent-Type: Text/HTML; charset=utf-8\r\n\r\nfine <b>page</b>",
        ),
        (
            "/text",
            "200 OK\r\nContent-Type: text/plain\r\n\r\n<!doctype html><p>page",
        ),
        (
            "/data",
            "200 OK\r\nContent-Type: application/json\r\n\r\n{\"a\": \"<p>\"}",
        ),
        (
            "/feed",
            "200 OK\r\nContent-Type: text/xml\r\n\r\n<?xml?><rss><p>x</p></rss>",
        ),
        ("/bare", "200 OK\r\n\r\n \n<Script>x</script>page"),
        ("/note", "200 OK\r\n\r\n<prose> about <p>"),
        (
            "/image",
            "200 OK\r\nContent-Type: image/png\r\n\r\n\x7fPNG\0\0",
        ),
    ]);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let load = |path: &str| {
        let loader = page::Loader::forgetful();
        let request = Request::get(server.join(path).unwrap());
        let page = runtime.block_on(loader.load(request, manner(40)))?;
        Ok::<_, String>(page.painting.grid.to_text().trim().to_owned())
    };
    let shown =
        ["/page", "/text", "/data", "/feed", "/bare", "/note"].map(|path| load(path).unwrap());
    let expected = [
        "fine page",
        "<!doctype html><p>page",
        "{\"a\": \"<p>\"}",
        "<?xml?><rss><p>x</p></rss>",
        "page",
        "<prose> about <p>",
    ];
    assert_eq!(shown, expected);
    assert!(
        load("/image")
            .unwrap_err()
            .ends_with("/image is not a page of text")
    );
}

/// Text as a server with old pages stores it.
pub fn stored(text: &str, charset: &str) -> Vec<u8> {
    let charset = encoding_rs::Encoding::for_label(charset.as_bytes()).unwrap();
    let (bytes, _, lacks_letters) = charset.encode(text);
    assert!(!lacks_letters);
    bytes.into_owned()
}

#[test]
fn pages_are_shown_with_the_right_letters() {
    const TEXT: &str = "Добрый день, мир";
    let html = format!("<link rel=stylesheet href=/a.css><p>{TEXT}");
    let wide = |text: &str| {
        let wide = "\u{feff}".encode_utf16().chain(text.encode_utf16());
        wide.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    };
    let pages = [
        (
            "/server",
            "text/html; charset=windows-1251",
            stored(&html, "windows-1251"),
        ),
        (
            "/page",
            "text/html",
            stored(&format!("<meta charset=koi8-r>{html}"), "koi8-r"),
        ),
        ("/nobody", "text/html", stored(&html, "koi8-r")),
        ("/marked", "text/html", wide(&html)),
        ("/new", "text/html", html.clone().into()),
        ("/text", "text/plain", stored(TEXT, "windows-1251")),
        ("/wide", "text/plain", wide(TEXT)),
    ];
    let names = pages.each_ref().map(|(name, _, _)| *name);
    let (server, _requests) = serve_with(move |request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        // The stylesheet is like the page that uses it.
        let user = request
            .lines()
            .find_map(|line| line.strip_prefix("referer: "));
        let (kind, content) = if path == "/a.css" {
            let is_koi8 = user.is_some_and(|page| !page.ends_with("server"));
            let charset = if is_koi8 { "koi8-r" } else { "windows-1251" };
            ("text/css", stored("p::after{content:' Ж'}", charset))
        } else {
            let page = pages.iter().find(|(name, _, _)| *name == path).unwrap();
            (page.1, page.2.clone())
        };
        let head = format!("200 OK\r\nContent-Type: {kind}\r\n\r\n");
        [head.into_bytes(), content].concat()
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for name in names {
        let request = Request::get(server.join(name).unwrap());
        let page = runtime.block_on(page::Loader::forgetful().load(request, manner(40)));
        let text = page.unwrap().painting.grid.to_text();
        assert!(text.contains(TEXT), "{name}: {text}");
        if ["/server", "/page", "/nobody"].contains(&name) {
            assert!(text.contains(&format!("{TEXT} Ж")), "{name}: {text}");
        }
    }
}

#[test]
fn only_the_server_says_what_is_xml() {
    const CLAIM: &str = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\"
        \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">
        <html xmlns=\"http://www.w3.org/1999/xhtml\">";
    // Pages that claim to be XHTML rarely follow its rules.
    let claims = format!(
        "{CLAIM}<head><title>title</title><script>if (1 < 2) {{}}</script></head>
        <body><p>one<br>two<p>three</body></html>"
    );
    // Without the rules of XML, the script would never end.
    let xhtml = "<?xml version='1.0'?><html xmlns='http://www.w3.org/1999/xhtml'>
        <head><title>title</title><script src='x.js'/></head>
        <body><p>one<br/>two &lt;</p><div/><p>three</p></body></html>";
    let answer = |kind: &str, body: &str| format!("200 OK\r\nContent-Type: {kind}\r\n\r\n{body}");
    let bare = format!("200 OK\r\n\r\n{xhtml}");
    let answers = [
        ("/claims", answer("text/html", &claims)),
        (
            "/plain",
            answer("text/html", &claims.replace(CLAIM, "<html>")),
        ),
        (
            "/xhtml",
            answer("application/xhtml+xml; charset=utf-8", xhtml),
        ),
        ("/xml", answer("text/xml", xhtml)),
        ("/bare", bare),
    ];
    let (server, _requests) = serve_with(move |request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let answer = answers.iter().find(|(served, _)| *served == path);
        answer.map_or("404 Not Found\r\n\r\n".into(), |(_, answer)| answer.clone())
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for (path, second) in [
        ("claims", "two"),
        ("plain", "two"),
        ("xhtml", "two <"),
        ("xml", "two <"),
        ("bare", "two <"),
    ] {
        let request = Request::get(server.join(path).unwrap());
        let page = runtime.block_on(page::Loader::forgetful().load(request, manner(40)));
        let text = page.unwrap().painting.grid.to_text();
        let lines: Vec<_> = text.split('\n').map(str::trim).collect();
        let lines: Vec<_> = lines.into_iter().filter(|line| !line.is_empty()).collect();
        assert_eq!(lines, ["one", second, "three"], "{path}");
    }
}

#[test]
fn problems_are_not_mistaken_for_files() {
    let server = serve(&[]);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let loader = page::Loader::forgetful();
    let error = runtime.block_on(loader.load_file(server)).unwrap_err();
    assert!(error.contains("404 Not Found"), "{error}");
}

#[test]
fn pages_only_load_what_they_show() {
    let (server, requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let answer = match path {
            "/" => {
                "200 OK\r\nContent-Type: text/html\r\nSet-Cookie: a=1\r\n\r\n<link rel=stylesheet href=/a.css>\
                 <iframe src=/frame></iframe><iframe srcdoc='<img src=/inner.png>'></iframe><img src=/a.png>\
                 <p class=icon>fine"
            }
            "/a.css" => {
                "200 OK\r\n\r\n@import '/b.css'; @font-face { font-family: F; src: url(/f.woff2) format('woff2') }\
                 @font-face { font-family: G; src: url(/g.TTF?v=1#x) format('truetype') }\
                 @font-face { font-family: H; src: url(data:font/woff2;base64,AAAA) format('woff2') }\
                 * { font-family: F, G, H }"
            }
            "/b.css" => "200 OK\r\n\r\n.icon { background-image: url(/font.png) }",
            _ => "404 Not Found\r\n\r\n",
        };
        answer.to_owned()
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let load = page::Loader::forgetful().load(Request::get(server.clone()), manner(40));
    let page = runtime.block_on(load).unwrap();
    assert!(page.painting.grid.to_text().contains("fine"));
    let asked: Vec<_> = requests.try_iter().collect();
    let mut paths: Vec<_> = asked
        .iter()
        .map(|request| request.split(' ').nth(1).unwrap())
        .collect();
    paths.sort_unstable();
    assert_eq!(paths, ["/", "/a.css", "/a.png", "/b.css", "/font.png"]);
    let of_page = asked[1..].iter().map(|request| request.to_lowercase());
    for request in of_page {
        assert!(request.contains(&format!("referer: {server}")), "{request}");
        assert!(request.contains("cookie: a=1"), "{request}");
    }
}

#[test]
fn servers_can_send_a_form_on() {
    let (server, requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let answer = match path {
            "/login" => "302 Found\r\nSet-Cookie: login=bob\r\nLocation: /home#top\r\n\r\n",
            "/keep" => "307 Temporary Redirect\r\nLocation: /home\r\n\r\n",
            "/circle" => "302 Found\r\nLocation: /circle\r\n\r\n",
            "/away" => "302 Found\r\nLocation: file:///etc/passwd\r\n\r\n",
            _ => "200 OK\r\n\r\n<p>home",
        };
        answer.to_owned()
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let loader = page::Loader::forgetful();
    let page = server.join("/form").unwrap();
    let send = |path: &str| {
        let url = server.join(path).unwrap();
        let request = crate::forms::post(&page, url, "text/plain".into(), b"name=bob".into());
        let result = runtime.block_on(loader.clone().load(request, manner(40)));
        let asked: Vec<_> = requests.try_iter().map(|r| r.to_lowercase()).collect();
        (result.map(|page| page.url), asked)
    };
    let (url, asked) = send("/login");
    assert_eq!(url.unwrap(), server.join("/home#top").unwrap());
    assert!(asked[0].starts_with("post /login ") && asked[0].ends_with("name=bob"));
    assert!(asked[1].starts_with("get /home ") && asked[1].contains("cookie: login=bob"));
    assert!(asked[1].contains(&format!("referer: {page}")));
    for gone in ["name=bob", "content-type", "origin: "] {
        assert!(!asked[1].contains(gone), "{gone}");
    }
    let (_, asked) = send("/keep");
    assert!(asked[1].starts_with("post /home ") && asked[1].ends_with("name=bob"));
    let (result, asked) = send("/circle");
    assert!(result.unwrap_err().contains("in circles"));
    assert_eq!(asked.len(), crate::net::MAX_REDIRECTS);
    assert!(send("/away").0.unwrap_err().contains("not a server"));
}

#[test]
fn ads_leave_no_empty_space() {
    let server = serve(&[(
        "/",
        "200 OK\r\nContent-Type: text/html\r\n\r\n<style>.ad, .box { height: 200px }</style>\
         <p>Before<div class=ad style='display: block !important'>Advertisement</div>\
         <div class=box><i data-ad></i></div><div class=box>Box</div><p>After",
    )]);
    let temp = Temp::new("hiding");
    let list = "[Adblock Plus 2.0]\n##.ad\n##:broken(\n##.x:not-a-thing\n##.box:has(> [data-ad])\n";
    files::update(&temp.0.join("easylist.txt"), |_| Ok(Some(list.into()))).unwrap();
    let show = |blocker| {
        let load = page::Loader::with(blocker).load(Request::get(server.clone()), manner(40));
        let page = tokio::runtime::Runtime::new().unwrap().block_on(load);
        page.unwrap().painting.grid.to_text()
    };
    let all = show(Blocker::open(None, Sites::open(None)));
    assert!(all.contains("Advertisement"), "{all}");
    let text = show(Blocker::open(Some(temp.0.clone()), Sites::open(None)));
    assert!(!text.contains("Advertisement"), "{text}");
    assert!(text.contains("Box") && text.contains("After"), "{text}");
    // The page is 200 pixels shorter for each of the two.
    let rows = |text: &str| {
        text.lines()
            .position(|line| line.trim() == "After")
            .unwrap()
    };
    assert!(rows(&all) - rows(&text) >= 20, "{all}\n{text}");
}

#[test]
fn backgrounds_stay_behind_their_own_text() {
    let words = "alpha beta gamma <code>delta</code> epsilon zeta eta theta <code>iota</code> kappa lambda mu";
    for padding in ["0 .3em", "2px 4px", ".3em", ".1em .3em"] {
        for display in ["inline", "inline-block", "inline-flex"] {
            // Each paragraph starts at another place within its row.
            let paragraphs: String = (0..80)
                .map(|step| {
                    let top = f64::from(step) * (96.0 + 0.2);
                    format!("<p style='position:absolute;margin:0;top:{top}px;width:200px'>{words}")
                })
                .collect();
            let style = format!("code {{ display:{display}; padding:{padding}; background:#dde }}");
            let grid = render(&format!("<style>{style}</style>{paragraphs}"), 40);
            let what = format!("{display} {padding}:\n{}", grid.to_text());
            assert_eq!(
                crate::find::PageText::of(&grid)
                    .find("epsilon zeta eta")
                    .len(),
                80,
                "{what}"
            );
            for word in ["delta", "iota"] {
                let found = crate::find::PageText::of(&grid).find(word);
                assert_eq!(found.len(), 80, "{what}");
                for (row, cols) in found.iter().flat_map(|found| &found.parts) {
                    let color = grid.background(cols.start as i64, *row as i64);
                    assert_eq!(color, [0xdd, 0xdd, 0xee], "{word} in row {row} of {what}");
                }
            }
        }
    }
}

/// Checks that all items of a page are the same number of rows apart. Each design has this number,
/// a style, and what comes before, for, and after the items.
fn assert_even(designs: &[(usize, &str, &str, &str, &str)]) {
    for (rows, style, before, item, after) in designs {
        // What is above them may end anywhere within a row.
        for above in [0.0, 5.3, 13.1] {
            let html = format!(
                "<style>{style}</style><div style='padding-top:calc({above}px + 0%)'></div>\
                 {before}{}{after}",
                item.repeat(30)
            );
            let found = crate::find::PageText::of(&render(&html, 60)).find("item");
            let starts: Vec<_> = found.iter().map(|found| found.parts[0].0).collect();
            let steps: Vec<_> = starts.windows(2).map(|pair| pair[1] - pair[0]).collect();
            assert_eq!(steps, [*rows; 29], "{above}px, {style} {item}");
        }
    }
}

#[test]
fn lists_and_paragraphs_have_even_gaps() {
    let list = |rows, style| (rows, style, "<ul>", "<li>item", "</ul>");
    let text = |rows, style| (rows, style, "", "<p>item", "");
    assert_even(&[
        list(1, "li { margin-bottom: .1em }"),
        list(1, "li { margin: 8px 0 }"),
        list(2, "li { margin-bottom: 12px }"),
        list(1, "li { border-bottom: 1px solid }"),
        list(2, "li { padding: 10px }"),
        list(1, "li { line-height: 1.7; padding: .3em }"),
        text(2, "p { margin: 0 0 8px }"),
        text(2, "p { margin: 0 0 24px }"),
        text(2, "p { margin: 0 0 calc(1em - 1px) }"),
        text(2, "p { margin: 0 0 20px } p + p { margin-top: -8px }"),
        (1, "hr { margin: 6px }", "", "item<hr>", ""),
    ]);
}

#[test]
fn boxes_have_even_gaps() {
    let link = |rows, style| (rows, style, "<div>", "<a>item</a>", "</div>");
    assert_even(&[
        link(2, "a { display: flex; height: 40px }"),
        link(3, "a { display: flex; min-height: 44px }"),
        link(
            2,
            "a { display: block; box-sizing: border-box; height: 36px; padding: 10px }",
        ),
        link(
            2,
            "a { display: block; box-sizing: border-box; max-height: 40px; padding: 12px }",
        ),
        link(1, "div { display: grid; gap: 6px }"),
        link(
            2,
            "div { display: flex; flex-direction: column; gap: 12px }",
        ),
    ]);
}

#[test]
fn tables_have_even_gaps() {
    let row = "<tr><td>item<td>x";
    assert_even(&[
        (1, "", "<table>", row, "</table>"),
        (1, "", "<table border=1>", row, "</table>"),
        (
            2,
            "table { border-collapse: collapse } td { border: 1px solid; padding: 8px }",
            "<table>",
            row,
            "</table>",
        ),
        (
            1,
            "",
            "<table cellspacing=0 cellpadding=0>",
            "<tr><td>item<tr style='height:5px'>",
            "</table>",
        ),
    ]);
}

#[test]
fn things_within_a_line_leave_even_gaps() {
    let line = |rows, style, item| (rows, style, "", item, "");
    assert_even(&[
        line(1, "", "<div><svg width=20 height=20></svg> item</div>"),
        line(2, "", "<div><svg width=24 height=24></svg> item</div>"),
        line(
            1,
            "i { display: inline-block; height: 16px }",
            "<div><i></i> item</div>",
        ),
        line(
            1,
            "b { display: inline-block; overflow: hidden; vertical-align: top }",
            "<div><b>item</b> x</div>",
        ),
        line(
            2,
            "input { height: 34px; padding: 6px 12px }",
            "<div>item <input></div>",
        ),
        line(
            1,
            "button { padding: 6px }",
            "<div>item <button>x</button></div>",
        ),
    ]);
}

#[test]
fn small_pictures_are_drawn_wherever_they_are() {
    let picture = format!("<img src='{}'>", red_and_blue());
    for (style, item) in [
        ("img { display: block; width: 24px; height: 24px }", "{}"),
        // Many pages put them into a box of the same size.
        (
            "div { width: 24px; height: 24px; overflow: hidden } img { width: 100%; height: 100% }",
            "<div>{}</div>",
        ),
    ] {
        let items = item.replace("{}", &picture).repeat(20);
        let page = load(&format!("<style>{style}</style>{items}"), 20);
        let colored = |row: &i64| backgrounds(&page.painting.grid, *row)[0] != [255; 3];
        assert_eq!((0..40).filter(colored).count(), 40, "{style}");
    }
}

#[test]
fn files_are_told_apart_from_pages() {
    const PACKED: &[u8] = b"\x1f\x8b\x08\0\0\0\0\0\x02\xff\x63\x60\x54\x48\xcc\x53\x48\x2c\x4a\xce\xc8\x2c\x4b\x05\0\xf6\x50\x2f\x09\x0d\0\0\0";
    let (server, requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let (kind, body): (&str, &[u8]) = match path {
            "/page" => ("text/html", b"<p>page"),
            "/log" => ("application/octet-stream", b"plain \x1b[1mtext"),
            "/feed" => ("application/rss+xml", b"<rss>"),
            "/a.pdf" => ("text/html", b"%PDF-1.7 text"),
            "/a.svg" => ("image/svg+xml", b"<svg>"),
            "/a.avif" => ("image/avif", b"\0\0\0\x20ftypavif"),
            "/a.zip" => ("application/octet-stream", b"PK\x03\x04"),
            "/empty" => ("application/zip", b""),
            "/sheet" => ("text/csv\r\nContent-Disposition: attachment", b"a,b"),
            "/shown" => ("text/csv\r\nContent-Disposition: inline", b"a,b"),
            "/broken" => return b"404 Not Found\r\nContent-Type: image/png\r\n\r\n\0".to_vec(),
            _ => ("application/x-tar\r\nContent-Encoding: gzip", PACKED),
        };
        let head = format!("200 OK\r\nContent-Type: {kind}\r\n\r\n");
        [head.as_bytes(), body].concat()
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let visit = |path: &str| {
        let request = Request::get(server.join(path).unwrap());
        runtime.block_on(page::Loader::forgetful().visit(request, manner(40), None))
    };
    for path in ["/page", "/log", "/feed", "/shown", "/a.svg"] {
        assert!(matches!(visit(path), Ok(page::Visit::Page(_))), "{path}");
    }
    for path in ["/a.pdf", "/a.avif", "/a.zip", "/empty", "/sheet"] {
        assert!(matches!(visit(path), Ok(page::Visit::File(_))), "{path}");
    }
    let error = visit("/broken").err().unwrap();
    assert!(error.contains("404 Not Found"), "{error}");

    // The file stays as it is, although the server says that it is only compressed on the way.
    let _ = requests.try_iter().count();
    let Ok(page::Visit::File(offer)) = visit("/a.tar.gz") else {
        panic!("it is not a page")
    };
    assert_eq!((&*offer.name, requests.try_iter().count()), ("a.tar.gz", 2));
    let folder = crate::files::Temp::new("packed");
    let _guard = runtime.enter();
    let mut all =
        vec![crate::downloads::Download::start(*offer, &folder.0, &Default::default()).unwrap()];
    let file = runtime.block_on(crate::downloads::finished(&mut all));
    let saved = std::fs::read(file.unwrap().path);
    assert_eq!(saved.unwrap(), PACKED);
}

/// A picture with a red upper half and a blue lower half.
fn two_halves(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
    let picture = image::RgbImage::from_fn(width, height, |_, y| {
        image::Rgb(if y < height / 2 {
            [255, 0, 0]
        } else {
            [0, 0, 255]
        })
    });
    let mut file = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut file, format).unwrap();
    file.into_inner()
}

/// Whether a cell of a page is rather red than blue, or nothing if it is neither.
fn is_red(page: &Page, col: usize, row: usize) -> Option<bool> {
    let [red, green, blue] = page.painting.grid.background(col as i64, row as i64);
    (red.abs_diff(blue) > 200 && green < 50).then_some(red > blue)
}

/// The columns and rows that a picture takes up at the start of a page.
fn extent(page: &Page) -> (std::ops::Range<usize>, usize) {
    let grid = &page.painting.grid;
    let rows = (0..grid.height()).take_while(|row| {
        let mut cols = 0..grid.cols;
        cols.any(|col| is_red(page, col, *row).is_some())
    });
    let mut cols = (0..grid.cols).filter(|col| is_red(page, *col, 0).is_some());
    let first = cols.next().unwrap();
    (first..cols.next_back().unwrap() + 1, rows.count())
}

#[test]
fn pictures_can_be_opened_by_themselves() {
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    let (server, _requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let (kind, body) = match path {
            "/wide.png" => ("image/png", two_halves(1600, 320, Png)),
            "/high.jpg" => ("image/jpeg", two_halves(300, 600, Jpeg)),
            "/small.gif" => ("image/gif", two_halves(32, 16, Gif)),
            "/strip.webp" => ("image/webp", two_halves(80, 1600, WebP)),
            "/unknown" => ("application/octet-stream", two_halves(1600, 320, Png)),
            "/saved" => (
                "image/png\r\nContent-Disposition: attachment",
                two_halves(9, 9, Png),
            ),
            "/a%3Cb%3E&.svg" => (
                "image/svg+xml",
                b"<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'>\
                  <rect width='10' height='5' fill='#f00'/><rect y='5' width='10' height='5' fill='#00f'/></svg>"
                    .to_vec(),
            ),
            _ => ("image/png", b"\x89PNG\r\n\x1a\n broken".to_vec()),
        };
        let head = format!("200 OK\r\nContent-Type: {kind}\r\n\r\n");
        [head.as_bytes(), &body].concat()
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let visit = |path: &str| {
        let request = Request::get(server.join(path).unwrap());
        // Scripts are of no use here, even if the user has turned them on for the site.
        let mut manner = manner(100);
        manner.scripts = page::Allow::All;
        runtime
            .block_on(page::Loader::forgetful().visit(request, manner, None))
            .unwrap()
    };
    // The screen has 100x40 cells of 8x16 pixels.
    for (path, title, cols, rows) in [
        ("/wide.png", "wide.png (1600 × 320, ", 0..100, 10),
        ("/unknown", "unknown.png (1600 × 320, ", 0..100, 10),
        ("/high.jpg", "high.jpg (300 × 600, ", 30..70, 40),
        ("/small.gif", "small.gif (32 × 16, ", 38..62, 6),
        ("/strip.webp", "strip.webp (80 × 1600, ", 45..55, 100),
        ("/a%3Cb%3E&.svg", "a<b>&.svg (", 10..90, 40),
    ] {
        let page::Visit::Page(page) = visit(path) else {
            panic!("{path} is not shown")
        };
        assert!(page.title.starts_with(title), "{}", page.title);
        assert_eq!(extent(&page), (cols.clone(), rows), "{path}");
        assert_eq!(page.painting.grid.height(), rows, "{path}");
        let middle = cols.start + cols.len() / 2;
        assert_eq!(is_red(&page, middle, 0), Some(true), "{path}");
        assert_eq!(is_red(&page, middle, rows - 1), Some(false), "{path}");
    }
    for path in ["/saved", "/broken.png"] {
        assert!(matches!(visit(path), page::Visit::File(_)), "{path}");
    }

    // They always fit the window.
    let page::Visit::Page(mut page) = visit("/high.jpg") else {
        panic!("it is not shown")
    };
    assert!(page.fits(100, 40) && !page.fits(100, 20));
    page.refit(100, 20, 0).unwrap();
    assert_eq!(extent(&page), (40..60, 20));
    assert!(page.fits(100, 20));
}

#[test]
fn pictures_can_be_local_files() {
    let folder = crate::files::Temp::new("pictures");
    std::fs::create_dir_all(&folder.0).unwrap();
    let load = |name: &str, bytes: &[u8]| {
        let path = folder.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        let request = Request::get(Url::from_file_path(path).unwrap());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(page::Loader::forgetful().load(request, manner(100)))
    };
    let png = two_halves(20, 20, image::ImageFormat::Png);
    assert!(
        load("a", &png)
            .unwrap()
            .title
            .starts_with("a.png (20 × 20, ")
    );
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
    assert_eq!(load("a.svg", svg).unwrap().title, "a.svg (41 bytes)");
    // This is how some other pictures start.
    let text = load("text", b"BMW is a company").unwrap();
    assert!(text.painting.grid.to_text().contains("BMW is a company"));
}

#[test]
fn photos_are_shown_upright() {
    let mut photo = two_halves(160, 160, image::ImageFormat::Jpeg);
    // The camera was turned to the left, so the top of the photo is on its right side.
    let note =
        b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    photo.splice(2..2, note.iter().copied());
    let (server, _requests) = serve_with(move |request| {
        let (kind, body) = match request.starts_with("GET / ") {
            true => (
                "text/html",
                b"<body style='margin:0'><img src=/a.jpg>".to_vec(),
            ),
            false => ("image/jpeg", photo.clone()),
        };
        [
            format!("200 OK\r\nContent-Type: {kind}\r\n\r\n").as_bytes(),
            &body,
        ]
        .concat()
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for path in ["", "a.jpg"] {
        let request = Request::get(server.join(path).unwrap());
        let load = page::Loader::forgetful().load(request, manner(20));
        let page = runtime.block_on(load).unwrap();
        let sides = [1, 18].map(|col| is_red(&page, col, 5));
        assert_eq!(sides, [Some(false), Some(true)], "{path}");
    }
}

#[test]
fn only_the_same_site_learns_which_link_was_clicked() {
    let (other, at_other) = serve_and_tell(&[("/", "200 OK\r\n\r\n<p>other")]);
    let target = other.clone();
    let (server, requests) = serve_with(move |request| match request.split(' ').nth(1) {
        Some("/away") => format!("302 Found\r\nLocation: {target}\r\n\r\n"),
        Some("/on") => "302 Found\r\nLocation: /next\r\n\r\n".into(),
        _ => "200 OK\r\n\r\n<p>fine".to_owned(),
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let loader = page::Loader::forgetful();
    let referer = |requests: &Receiver<String>| {
        let request = requests.recv().unwrap();
        let mut lines = request.lines();
        lines.find_map(|line| Some(line.strip_prefix("referer: ")?.to_owned()))
    };
    let mut page = server.join("/list?q=1#part").unwrap();
    page.set_password(Some("secret")).unwrap();
    let follow = |target: Url| {
        let load = loader
            .clone()
            .load(crate::forms::follow(&page, target), manner(40));
        runtime.block_on(load).unwrap();
    };
    let list = Some(server.join("/list?q=1").unwrap().to_string());
    for (path, count) in [("/next", 1), ("/on", 2)] {
        follow(server.join(path).unwrap());
        for _ in 0..count {
            assert_eq!(referer(&requests), list);
        }
    }
    follow(server.join("/away").unwrap());
    assert_eq!((referer(&requests), referer(&at_other)), (list, None));
    follow(other);
    assert_eq!(referer(&at_other), None);
}

#[test]
fn half_covered_wide_characters_disappear() {
    let page = |left: i32| {
        format!(
            "<style>body, p {{ margin: 0 }} i {{ position: absolute; top: 0; left: {left}px; width: 8px; \
             height: 16px; background: red }}</style><p>\u{65e5}\u{672c}\u{8a9e}</p><i>x</i>"
        )
    };
    assert_eq!(lines(&page(8), 10), [" x\u{672c}\u{8a9e}"]);
    assert_eq!(lines(&page(16), 10), ["\u{65e5}x \u{8a9e}"]);
    assert_eq!(lines(&page(48), 10), ["\u{65e5}\u{672c}\u{8a9e}x"]);
}

#[test]
fn pages_know_that_nothing_moves() {
    let html = "<style>p { display: none }\
        @media (prefers-reduced-motion: reduce) { .still { display: block } }\
        @media (prefers-reduced-motion: no-preference) { .moving { display: block } }</style>\
        <p class=still>Still<p class=moving>Moving";
    assert_eq!(lines(html, 40), ["Still"]);
}

#[test]
fn animations_show_how_they_end() {
    let keyframes = "@keyframes in { from { opacity: 0 } to { opacity: 1 } }\
        @keyframes out { from { opacity: 1 } to { opacity: 0 } }\
        @keyframes show { from { visibility: hidden } to { visibility: visible } }";
    let shown = |style: &str| {
        let html = format!("<style>{keyframes}</style><p>Start<p style='{style}'>Text");
        let page = open(&html, 40);
        page.painting.grid.to_text().contains("Text")
    };
    for style in [
        "animation: in 1s",
        "animation: in 1s both",
        "opacity: 0; animation: in 1s forwards",
        "opacity: 0; animation: in .2s 9s forwards",
        "animation: show 8s steps(1, end) both",
        "opacity: 0; animation: in 1s 3 forwards",
        "animation: out 1s 2 alternate both",
        "animation: out 1s",
        // These have no end that anyone would wait for, and start with the text.
        "animation: out 1s infinite",
        "animation: out 1s 99999 forwards",
        "opacity: 0; animation: out 1s paused both",
    ] {
        assert!(shown(style), "{style}");
    }
    for style in [
        "animation: out 1s forwards",
        "animation: out 1s 60s both",
        "animation: in 1s 2 alternate both",
        "animation: in 1s paused both",
        "opacity: 0; animation: in 1s",
    ] {
        assert!(!shown(style), "{style}");
    }
}

#[test]
fn pages_are_never_hidden_as_a_whole() {
    for style in [
        "body { opacity: 0 !important }",
        "html { opacity: 0 }",
        "body { visibility: hidden !important }",
        "html { visibility: hidden }",
        "@keyframes in { from { opacity: 0 } } body { animation: in 1s paused }",
    ] {
        let page = |body: &str| lines(&format!("<style>{style}</style>{body}<p>Text"), 40);
        assert_eq!(page("<body>"), ["Text"], "{style}");
    }
    let html = "<html style='opacity: 0 !important'><body style='visibility: hidden !important'><p>Text\
        <p style='opacity: 0'>Clear<p style='visibility: hidden'>Hidden";
    assert_eq!(lines(html, 40)[0], "Text");
    assert!(!lines(html, 40).concat().contains(['C', 'H']));
}

#[test]
fn pages_without_scripts_have_no_transitions() {
    let html = "<style>* { transition: all 1s !important }</style><p id=a>1";
    let mut doc = page::parse_still(
        &html.to_owned().into(),
        page::viewport(40, 40),
        None,
        None,
        "",
    );
    doc.resolve_at_time_origin();
    let node = doc.get_element_by_id("a").unwrap();
    assert_eq!(doc.resolved_style_value(node, "transition-duration"), "0s");
}

#[test]
fn fields_show_what_is_in_them_wherever_they_are() {
    // Fields can be half a row down, and cut off what is too long for them.
    for style in ["", "overflow: hidden", "overflow: clip"] {
        for (field, shown) in [
            ("<input value=text style='STYLE'>", "text"),
            ("<select style='STYLE'><option>text</select>", "text ▾"),
            (
                "<input type=checkbox checked style='STYLE; height: 16px'>",
                "■",
            ),
        ] {
            let field = field.replace(
                "STYLE",
                &format!("border: none; margin: 0; padding: 0; background: none; {style}"),
            );
            let html = format!(
                "<div style='display: flex; align-items: center; height: 32px'>{field}</div>"
            );
            let text = render(&html, 40).to_text();
            assert_eq!(text.trim(), shown, "{html}");
        }
    }
}
