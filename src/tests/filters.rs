//! What `filter` does to the colors of texts, boxes and pictures.

use super::backdrops::{SQUARES, picture};
use super::*;
use crate::grid::Rgb;

const WHITE: Rgb = [255; 3];
const BLACK: Rgb = [0; 3];
const RED: Rgb = [255, 0, 0];
const CYAN: Rgb = [0, 255, 255];

fn page(html: &str) -> Grid {
    let html = format!("<style>body {{ margin: 0 }} p {{ margin: 0 }}</style>{html}");
    load(&html, 20).painting.grid
}

/// What becomes of the background of a box.
#[track_caller]
fn becomes(color: &str, filter: &str, expected: Rgb) {
    let grid = page(&format!(
        "<p style='background: {color}; filter: {filter}'>x</p>"
    ));
    let found = grid.background(9, 0);
    let is_near = |(a, b): (u8, u8)| a.abs_diff(b) <= 1;
    assert!(
        found.into_iter().zip(expected).all(is_near),
        "{color} {filter}: {found:?}"
    );
}

#[test]
fn colors_change_like_in_other_browsers() {
    becomes("red", "none", RED);
    becomes("red", "invert(1)", CYAN);
    becomes("#ff8000", "invert(25%)", [191, 128, 64]);
    becomes("#ff8000", "brightness(.5)", [128, 64, 0]);
    becomes("#804020", "brightness(3)", [255, 192, 96]);
    becomes("#c08040", "contrast(2)", [255, 129, 1]);
    becomes("red", "grayscale(1)", [54; 3]);
    becomes("red", "grayscale(.5)", [155, 27, 27]);
    becomes("#808080", "sepia(1)", [173, 154, 120]);
    becomes("#c08040", "saturate(0)", [137; 3]);
    becomes("#c08040", "saturate(2)", [247, 119, 0]);
    becomes("red", "hue-rotate(90deg)", [0, 91, 0]);
    becomes("red", "hue-rotate(180deg)", [0, 109, 109]);
    // One after the other, and none of them leaves the colors that there are.
    becomes("red", "brightness(0) invert(1)", WHITE);
    becomes("red", "invert(1) brightness(0)", BLACK);
    becomes("#808080", "brightness(4) brightness(.5)", [128; 3]);
    // What a terminal cannot show does not change anything.
    becomes("red", "blur(4px) drop-shadow(0 0 4px blue)", RED);
    becomes("red", "url(#gone)", RED);
}

#[test]
fn everything_in_an_element_changes() {
    let grid = page(
        "<div style='background: white; filter: invert(1)'>one <a href=x style='color: red'>two</a>
        <p style='background: linear-gradient(red, red)'>three</p><p style='border-left: 8px solid red'>four</p></div>",
    );
    assert_eq!(grid.colors(0, 0), [WHITE, BLACK]);
    assert_eq!(grid.colors(4, 0), [CYAN, BLACK]);
    assert_eq!(grid.background(12, 1), CYAN);
    assert_eq!(grid.background(0, 2), CYAN);
    let grid = page(
        "<p>a</p><div style='border: 1px solid red; margin: 16px 0; height: 48px; filter: invert(1)'></div>",
    );
    assert_eq!(grid.colors(4, 2)[0], CYAN);
    // Two of them are done one after the other, the inner one first.
    let grid = page(
        "<div style='filter: invert(1)'><p style='filter: brightness(0); background: red'>x</p><p>y</p></div><p>z</p>",
    );
    assert_eq!(grid.background(5, 0), WHITE);
    assert_eq!(grid.colors(0, 2)[0], BLACK);
}

#[test]
fn parts_of_a_line_change() {
    let html =
        "<p>a <b style='filter: invert(1); background: red; padding: 0 8px'>b <i>c</i></b> d</p>";
    let grid = page(html);
    let colors = (0..9).map(|col| grid.background(col, 0));
    let is_cyan: Vec<_> = colors.map(|color| color == CYAN).collect();
    assert_eq!(
        is_cyan,
        [false, false, true, true, true, true, true, false, false]
    );
    assert_eq!(grid.colors(8, 0)[0], BLACK);
    // Also around something in it that is drawn on its own.
    let block = "<s style='display: inline-block; width: 16px; height: 16px; background: red'></s>";
    let grid = page(&format!(
        "<p>a <b style='filter: invert(1)'>b {block}</b> {block}"
    ));
    assert_eq!([grid.background(4, 0), grid.background(7, 0)], [CYAN, RED]);
    let grid = page(&format!(
        "<p><b style='filter: invert(1)'><tt style='filter: brightness(0)'>{block} {block}</tt></b>"
    ));
    assert_eq!([grid.background(0, 0), grid.background(3, 0)], [WHITE; 2]);
    // A framed one has the ends of its own color.
    let grid = page(
        "<p>a <s style='filter: invert(1)'><b style='background: red; padding: 0 8px'>b</b></s>",
    );
    assert_eq!([2, 3, 4].map(|col| grid.background(col, 0)), [CYAN; 3]);
}

#[test]
fn pictures_change_before_they_are_mixed() {
    let logo = picture(
        "width='64' height='64'",
        "<path d='M0 0h32v64h-32z' fill='red'/>",
    );
    let image = |style: &str| {
        page(&format!(
            "<div style='background: blue'><img src=\"{logo}\" style='display: block; {style}'></div>"
        ))
    };
    let grid = image("filter: brightness(0) invert(1)");
    // The rest of the picture is clear, and what is behind it stays as it is.
    assert_eq!(
        [grid.background(1, 1), grid.background(6, 1)],
        [WHITE, [0, 0, 255]]
    );
    // The same for those behind a text.
    let squares = picture("width='160' height='96'", SQUARES);
    let html = |filter: &str| {
        page(&format!(
            "<style>div {{ width: 160px; height: 96px; background: url(\"{squares}\"); filter: {filter} }}</style><div></div>"
        ))
    };
    let (plain, inverted) = (html("brightness(1)"), html("invert(1)"));
    assert_eq!(
        [&plain, &inverted].map(|grid| grid.background(1, 1)),
        [RED, CYAN]
    );
}

#[test]
fn inline_drawings_change_once() {
    let svg = |attributes: &str, inside: &str| {
        let path = format!("<path {inside} fill='red' d='M0 0h80v48h-80z'/>");
        let html = format!(
            "<style>svg {{ display: block }} .x {{ filter: invert(1) }} .y {{ opacity: .5 }}</style>
            <svg width=80 height=48 {attributes}>{path}</svg>"
        );
        page(&html).background(4, 1)
    };
    let pale = [255, 128, 128];
    for way in ["class=x", "style='filter: invert(1)'", "filter='invert(1)'"] {
        assert_eq!(svg(way, ""), CYAN, "{way}");
        assert_eq!(svg("", way), CYAN, "inside: {way}");
    }
    for way in ["class=y", "style='opacity: .5'", "opacity=.5"] {
        for color in [svg(way, ""), svg("", way)] {
            assert!(
                color[0] == 255 && color[1].abs_diff(pale[1]) <= 1,
                "{way}: {color:?}"
            );
        }
    }
    // The page does not know the filters that are drawn in the picture.
    let own = "<filter id=f><feFlood flood-color='blue'/></filter>";
    let html = format!(
        "<svg width=80 height=48 style='display: block; filter: url(#f)'>{own}<path fill='red' d='M0 0h80v48h-80z'/></svg>"
    );
    assert_eq!(page(&html).background(4, 1), [0, 0, 255]);
    let shadow = "<svg width=80 height=48 style='display: block; filter: drop-shadow(0 16px 0 blue)'>\
        <path fill='red' d='M0 0h80v16h-80zM0 47h80v1h-80z'/></svg>";
    assert_eq!(page(shadow).background(4, 1), [0, 0, 255]);
}

#[test]
fn filters_can_make_elements_see_through() {
    let faded = |style: &str| page(&format!("<p style='background: red; {style}'>x</p>"));
    let [half, quarter] = ["filter: opacity(.5)", "filter: opacity(.5); opacity: .5"]
        .map(|style| faded(style).background(9, 0));
    assert!(
        half[1].abs_diff(128) <= 1 && quarter[1].abs_diff(191) <= 1,
        "{half:?} {quarter:?}"
    );
    let gone = faded("filter: opacity(0)");
    assert_eq!(gone.to_text().trim(), "");
    assert_eq!(gone.background(9, 0), WHITE);
}

#[test]
fn whole_pages_can_change() {
    let page = |style: &str| {
        let html = format!(
            "<!doctype html><html style='{style}'><body style='margin: 0'>text <i style='filter: invert(1)'>more</i>"
        );
        load(&html, 20).painting.grid
    };
    let grid = page("background: white; filter: invert(1)");
    assert_eq!(grid.colors(0, 0), [WHITE, BLACK]);
    assert_eq!(grid.background(15, 0), BLACK);
    let grid = page("background: linear-gradient(red, red); filter: invert(1)");
    assert_eq!(grid.background(15, 0), CYAN);
    // Also where the page ends before the window does.
    let mut below = String::new();
    grid.write_row(&mut below, grid.height());
    assert!(below.contains("48;2;0;255;255m"), "{below:?}");
    // This is done only once to all of it.
    let grid = page("background: white; color: red; filter: invert(1)");
    assert_eq!(grid.colors(0, 0), [CYAN, BLACK]);
    // Without a background, there is only the window behind it, and the text can still be read.
    let grid = page("filter: invert(1)");
    assert_eq!(grid.colors(0, 0), [BLACK, WHITE]);
}

#[test]
fn what_is_drawn_in_other_ways_changes_too() {
    // An element that is not in the line that it belongs to.
    let grid = page(
        "<p>a <b style='filter: invert(1)'><s style='position: absolute; top: 32px; left: 0; width: 32px;
        height: 16px; background: red'></s></b></p>",
    );
    assert_eq!(grid.background(1, 2), CYAN);
    // Letters that show a background.
    let grid = page(
        "<p style='background: linear-gradient(red, red); background-clip: text; color: transparent; filter: invert(1)
        brightness(.5)'>x</p>",
    );
    let ink = grid.colors(0, 0)[0];
    assert!(ink[0] == 0 && ink[1].abs_diff(128) <= 1, "{ink:?}");
    // Fields and the texts on pictures.
    let grid = page(
        "<input value=abc style='display: block; border: 0; padding: 0; color: red; background: white; filter: invert(1)
        brightness(.5)'>",
    );
    let field = grid.to_text().find('a').unwrap();
    assert!(
        grid.colors(field, 0)[0][0] < 10,
        "{:?}",
        grid.colors(field, 0)
    );
    let drawing = picture(
        "width='160' height='48'",
        "<path d='M0 0h160v48h-160z' fill='white'/><text x='8' y='30' font-size='16' fill='red'>word</text>",
    );
    let grid = page(&format!(
        "<img src=\"{drawing}\" style='display: block; filter: invert(1)'>"
    ));
    let row = grid
        .to_text()
        .lines()
        .position(|line| line.contains("word"));
    let row = row.expect("the text of the picture");
    let col = grid.to_text().lines().nth(row).unwrap().find('w').unwrap();
    assert_eq!(grid.colors(col, row), [CYAN, BLACK]);
    // Round corners.
    let grid = page(
        "<div style='width: 160px; height: 96px; border: 16px solid red; border-radius: 32px; box-sizing: border-box;
        filter: invert(1)'></div>",
    );
    assert_eq!(grid.background(10, 0), CYAN);
    let image = picture(
        "width='30' height='30'",
        "<path d='M0 0h30v30h-30z' fill='red'/>",
    );
    let grid = page(&format!(
        "<style>div {{ width: 160px; height: 96px; box-sizing: border-box; border: 16px solid; filter: invert(1);
        border-image: url(\"{image}\") 10 }}</style><div></div>"
    ));
    assert_eq!(grid.background(10, 0), CYAN);
}

#[test]
fn half_clear_pictures_keep_their_strength() {
    let half = picture(
        "width='64' height='64'",
        "<path d='M0 0h64v64h-64z' fill='red' fill-opacity='.5'/>",
    );
    let grid = page(&format!(
        "<img src=\"{half}\" style='display: block; filter: invert(1)'>"
    ));
    let color = grid.background(3, 1);
    assert!(
        color[0].abs_diff(128) <= 1 && color[1..] == [255; 2],
        "{color:?}"
    );
}
