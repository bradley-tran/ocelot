//! Lays out small pages and checks the cells they produce.

use crate::grid::Grid;
use crate::{fixes, page, paint};

fn render(html: &str, cols: usize) -> Grid {
    let html = format!("<!doctype html><style>body {{ margin: 0 }}</style>{html}");
    let mut doc = page::parse(&html, cols, 40, None, None);
    doc.resolve_at_time_origin();
    fixes::apply(&mut doc);
    paint::paint(&doc, cols)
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
