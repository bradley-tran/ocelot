//! Titles with letters that are two rows high and twice as wide as others.

use super::*;
use crate::find::PageText;
use crate::select::Reading;

fn page_with_titles(html: &str, cols: usize) -> Page {
    let manner = page::Manner {
        has_large_titles: true,
        ..manner(cols)
    };
    load_as(html, manner)
}

/// The rows of a page. Each large letter is in both of its rows, with space after it.
fn rows(html: &str, cols: usize) -> Vec<String> {
    let grid = page_with_titles(html, cols).painting.grid;
    assert_eq!(grid.collisions, 0, "{html}");
    grid.to_text().lines().map(str::to_owned).collect()
}

#[test]
fn only_titles_are_large() {
    let html = "<style>* { margin: 0 }</style><h1>Big</h1><h2>Head</h2><p>Text";
    assert_eq!(rows(html, 20), ["B i g", "B i g", "Head", "Text"]);
    assert_eq!(lines(html, 20), ["Big", "Head", "Text"]);
    let sized = |size: &str| rows(&format!("<p style='margin:0;font-size:{size}'>a"), 20).len();
    assert_eq!(
        ["27px", "28px", "90px", "1.7em", "1.8em", "1px"].map(sized),
        [1, 2, 2, 1, 2, 0]
    );
    // A page that is zoomed as a whole does not only consist of titles.
    let zoomed = |zoom: &str, size: &str| sized(&format!("{size};zoom:{zoom}"));
    assert_eq!(zoomed("2", "16px"), 1);
    assert_eq!(zoomed(".5", "40px"), 1);
    assert_eq!(zoomed("2", "40px"), 2);
}

#[test]
fn large_letters_wrap_where_the_line_ends() {
    let html = "<h1 style='margin:0'>One two three</h1>x";
    let expected = [
        "O n e   t w o",
        "O n e   t w o",
        "t h r e e",
        "t h r e e",
        "x",
    ];
    assert_eq!(rows(html, 14), expected);
    assert_eq!(rows(html, 25), expected);
    assert_eq!(rows(html, 26).len(), 3);
    // Wide letters have four cells, and marks stay with their letter.
    let html = "<h1 style='margin:0'>漢字e\u{301}ế</h1>";
    assert_eq!(rows(html, 14), ["漢  字  e\u{301} ế"; 2]);
    assert_eq!(
        rows(html, 11),
        ["漢  字", "漢  字", "e\u{301} ế", "e\u{301} ế"]
    );
}

#[test]
fn small_text_stands_on_the_same_line_as_large_text() {
    let html = "<h1 style='margin:0'>Fix <small style='font-size:16px'>#12</small> it</h1>";
    assert_eq!(rows(html, 30), ["F i x        i t", "F i x   #12  i t"]);
    // Wherever the line starts, since boxes do not have to start with a row.
    for top in 0..32 {
        let html = format!("<div style='height:{top}px'></div>{html}<p style='margin:0'>x");
        let rows = rows(&html, 30);
        let first = rows.iter().position(|row| !row.is_empty()).unwrap();
        assert_eq!(
            rows[first..],
            ["F i x        i t", "F i x   #12  i t", "x"],
            "{top}"
        );
    }
}

#[test]
fn fields_formulas_and_vector_pictures_have_no_large_letters() {
    let html = "<style>* { margin: 0 } * { font-size: 40px }</style>\
        <button><b>Go</b></button> <input value=in> <math><mi>x</mi></math>";
    let rows = rows(html, 60);
    let texts = rows.iter().flat_map(|row| row.split_whitespace());
    assert_eq!(texts.collect::<Vec<_>>(), ["Go", "in", "x"], "{rows:?}");
}

#[test]
fn a_title_is_found_and_copied_once() {
    let html = "<h1 style='margin:0'>One two <a href=/>three</a></h1><p style='margin:0'>two";
    let grid = page_with_titles(html, 14).painting.grid;
    let found = PageText::new(&grid).find("two three");
    let parts: Vec<_> = found.into_iter().map(|found| found.parts).collect();
    assert_eq!(parts, [[(0, 8..14), (1, 8..14), (2, 0..10), (3, 0..10)]]);
    assert_eq!(PageText::new(&grid).find("two").len(), 2);

    let reading = Reading::new(&grid);
    let all = 0..reading.nearest((4, 2), None).unwrap() + 1;
    assert_eq!(reading.text(all.clone()), "One two three\ntwo");
    let cells: Vec<_> = reading.cells(all).collect();
    let expected = [(0, 0..14), (1, 0..14), (2, 0..10), (3, 0..10), (4, 0..3)];
    assert_eq!(cells, expected);
    // The link is one thing to pick, wherever the user clicks on it.
    assert_eq!(grid.actions_in(0..5).len(), 1);
    for (row, col) in [(2, 0), (3, 9)] {
        assert_eq!(grid.action_at(row, col), Some(0));
    }
    assert_eq!(grid.action_at(1, 13), None);
}

#[test]
fn the_first_letter_of_a_paragraph_can_be_large() {
    let html = "<p style='margin:0'><span style='font-size:48px'>D</span>ropped <b>cap</b>";
    assert_eq!(rows(html, 30), ["D", "D ropped cap"]);
    let grid = page_with_titles(html, 30).painting.grid;
    let found = PageText::new(&grid).find("dropped cap");
    assert_eq!(found[0].parts, [(0, 0..2), (1, 0..12)]);
    let reading = Reading::new(&grid);
    let end = reading.nearest((1, 11), None).unwrap();
    assert_eq!(reading.text(0..end + 1), "Dropped cap");
    // Both rows of the large letter belong to it.
    assert_eq!(reading.nearest((0, 1), None), Some(0));
    assert_eq!(reading.nearest((1, 1), None), Some(0));
    assert_eq!(reading.rows(0), 0..2);
}

#[test]
fn large_titles_fit_where_small_ones_do() {
    // Other browsers cut these off, or let the user scroll to the rest.
    let html = "<div style='width:96px;overflow:auto'><h1 style='margin:0;white-space:nowrap'>One two</h1></div>";
    assert_eq!(rows(html, 40), ["O n e", "O n e", "t w o", "t w o"]);
    let table = "<table cellspacing=0 cellpadding=0><tr><td style='font-size:32px'>Extraordinary<td>x</table>";
    let shown = rows(table, 20);
    let text: String = shown
        .iter()
        .step_by(2)
        .flat_map(|row| row.split(' '))
        .collect();
    assert_eq!(text.replace('x', ""), "Etraordinary", "{shown:?}");
    // Boxes that hide what does not fit still have room for a line of the title.
    let html =
        "<h1 style='margin:0;font-size:28px;line-height:1;height:1em;overflow:hidden'>One</h1>";
    assert_eq!(rows(html, 40), ["O n e"; 2]);
}
