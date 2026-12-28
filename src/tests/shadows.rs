//! What pages make out of `box-shadow`: frames, lines, bands and shadows.

use super::backdrops::{SQUARES, picture};
use super::*;
use crate::grid::Rgb;

const RED: Rgb = [255, 0, 0];
const BLUE: Rgb = [0, 0, 255];
const WHITE: Rgb = [255; 3];

/// All rows, with what is drawn in them.
fn rows(grid: &Grid) -> Vec<String> {
    let text = grid.to_text();
    text.lines().map(|line| line.trim_end().into()).collect()
}

/// A box of 10 by 3 cells that starts in the second row and the third column.
fn boxed(style: &str, content: &str) -> Grid {
    let html = format!(
        "<div style='box-sizing: border-box; position: absolute; left: 16px; top: 16px; width: 80px; \
        height: 48px; padding: 16px 8px; {style}'>{content}</div><div style='height: 160px'></div>"
    );
    load(&html, 20).painting.grid
}

/// The colors of the first cells: the first letter of each, a dot for white and a question mark for others.
fn colors(grid: &Grid, cols: i64, count: i64) -> Vec<String> {
    let name = |color| match color {
        RED => 'r',
        BLUE => 'b',
        WHITE => '.',
        _ => '?',
    };
    let row = |row| {
        (0..cols)
            .map(|col| name(grid.background(col, row)))
            .collect()
    };
    (0..count).map(row).collect()
}

#[test]
fn rings_are_frames() {
    let frame = ["", "  ┌────────┐", "  │text    │", "  └────────┘"];
    for shadow in [
        "0 0 0 1px red",
        "inset 0 0 0 1px red",
        "red 0 0 0 1px, 0 0 red",
    ] {
        let grid = boxed(&format!("box-shadow: {shadow}"), "text");
        assert_eq!(rows(&grid)[..4], frame, "{shadow}");
        assert_eq!(grid.colors(2, 1)[0], RED, "{shadow}");
    }
    assert_eq!(
        rows(&boxed("box-shadow: 0 0 0 3px", "text"))[1],
        "  ┏━━━━━━━━┓"
    );
    assert_eq!(
        rows(&boxed("box-shadow: 0 0 0 1px; border-radius: 4px", "text"))[1],
        "  ╭────────╮"
    );
    for shadow in [
        "none",
        "0 0 red",
        "0 0 0 1px transparent",
        "0 0 0 -4px red",
        "inset 0 0 0 -1px red",
    ] {
        let grid = boxed(&format!("box-shadow: {shadow}"), "text");
        assert_eq!(rows(&grid)[..4], ["", "", "   text", ""], "{shadow}");
    }
    // The color is the one of the text if there is no other.
    let grid = boxed("box-shadow: 0 0 0 1px; color: blue", "");
    assert_eq!(grid.colors(2, 1)[0], BLUE);
}

#[test]
fn lines_are_on_the_side_of_their_shadow() {
    let below = "  ▔▔▔▔▔▔▔▔▔▔";
    let above = "  ▁▁▁▁▁▁▁▁▁▁";
    assert_eq!(
        rows(&boxed("box-shadow: 0 1px red", "text"))[..5],
        ["", "", "   text", "", below]
    );
    assert_eq!(rows(&boxed("box-shadow: 0 -1px red", "text"))[0], above);
    assert_eq!(
        rows(&boxed("box-shadow: inset 0 -1px red", "text"))[3],
        above
    );
    assert_eq!(
        rows(&boxed("box-shadow: inset 0 1px red", "text"))[1],
        below
    );
    assert_eq!(
        rows(&boxed("box-shadow: inset 4px 0 red", "text"))[2],
        "  ▌text"
    );
    assert_eq!(rows(&boxed("box-shadow: -1px 0 red", "text"))[2], " ▕ text");
    assert_eq!(
        rows(&boxed("box-shadow: 1px 0 red", "text"))[2],
        "   text     ▏"
    );
    assert_eq!(
        rows(&boxed("box-shadow: inset -1px 0 red", "text"))[2],
        "   text    ▕"
    );
}

#[test]
fn shadows_are_beside_their_box() {
    let grid = boxed("box-shadow: 0 0 0 1px red; background: blue", "");
    assert_eq!(
        rows(&grid)[..5],
        [
            "  ▁▁▁▁▁▁▁▁▁▁",
            " ▕          ▏",
            " ▕          ▏",
            " ▕          ▏",
            "  ▔▔▔▔▔▔▔▔▔▔"
        ]
    );
    // Never on the box itself, also if there is no room beside it.
    let html = "<div style='width: 80px; height: 32px; background: blue; box-shadow: 0 0 0 1px red'></div>x";
    assert_eq!(rows(&load(html, 10).painting.grid), ["", "", "x"]);
    // What cuts off the overflow also cuts off shadows, but not what is inside.
    let inside = |shadow: &str| {
        let html = format!(
            "<div style='margin: 16px; width: 80px; overflow: hidden'><div style='height: 48px; box-shadow: {shadow}'></div></div>"
        );
        load(&html, 20).painting.grid
    };
    assert_eq!(rows(&inside("0 0 0 1px red")).concat(), "");
    assert!(!rows(&inside("inset 0 0 0 1px red")).concat().is_empty());
    let band = colors(&inside("0 0 0 16px red"), 20, 5).concat();
    assert_eq!(band.replace('.', ""), "");
}

#[test]
fn soft_shadows_are_faint_lines() {
    let grid = boxed(
        "box-shadow: 0 2px 4px rgb(0 0 0 / 50%); background: #ccc",
        "",
    );
    let shade = |col, row| grid.colors(col, row)[0][0];
    let [top, side, bottom] = [shade(5, 0), shade(1, 2), shade(5, 4)];
    assert!(top > side && side > bottom, "{top} {side} {bottom}");
    // At the sides, it is half as strong as the shadow itself.
    assert!((185..=195).contains(&side), "{side}");
    // One that nobody would see is left out.
    let faint = boxed("box-shadow: 0 1px 2px rgb(0 0 0 / 2%)", "");
    assert_eq!(rows(&faint).concat(), "");
    // Small ones further down only show there.
    let grid = boxed("box-shadow: 0 16px 8px -12px red; background: #eee", "");
    assert_eq!(rows(&grid)[..4].concat(), "");
    assert_eq!(rows(&grid)[4], "  ▔▔▔▔▔▔▔▔▔▔");
    // A wide one around a box is a frame, too, and fills nothing, however far it reaches.
    let grid = boxed("box-shadow: 0 0 40px 24px red", "");
    assert_eq!(rows(&grid)[1], "  ┌────────┐");
    assert_eq!(colors(&grid, 15, 6).concat().replace('.', ""), "");
    // A glow in a box has no edge.
    assert_eq!(
        rows(&boxed("box-shadow: inset 0 0 40px red", "")).concat(),
        ""
    );
    assert!(
        !rows(&boxed("box-shadow: inset 0 0 4px red", ""))
            .concat()
            .is_empty()
    );
}

#[test]
fn several_shadows_are_put_together() {
    let ring = |shadow: &str| boxed(&format!("box-shadow: {shadow}"), "").colors(5, 1)[0];
    assert_eq!(ring("0 0 0 1px red, 0 0 0 1px blue"), RED);
    // Most of the second one is outside of the first one.
    assert_eq!(ring("0 0 0 2px white, 0 0 0 4px blue"), BLUE);
    let both = boxed("box-shadow: 0 0 0 2px red, 0 0 0 3px blue", "");
    assert_eq!(
        (&*rows(&both)[1], both.colors(5, 1)[0]),
        ("  ┏━━━━━━━━┓", RED)
    );
    let [r, _, b] = ring("0 0 0 1px rgb(255 0 0 / 50%), 0 0 0 1px blue");
    assert!(
        (120..=135).contains(&r) && (120..=135).contains(&b),
        "{r} {b}"
    );
    // Each side has its own.
    let grid = boxed("box-shadow: 0 1px red, 0 -1px blue", "");
    assert_eq!([grid.colors(5, 0)[0], grid.colors(5, 4)[0]], [BLUE, RED]);
}

#[test]
fn borders_come_before_shadows() {
    let grid = boxed("border: 1px solid red; box-shadow: 0 0 0 1px blue", "");
    assert_eq!(grid.colors(5, 1)[0], RED);
    // Many pages keep the place for a border that cannot be seen.
    let grid = boxed(
        "border: 1px solid transparent; box-shadow: 0 0 0 1px blue",
        "",
    );
    assert_eq!(grid.colors(5, 1)[0], BLUE);
    // A border does not need the shadows on the other sides.
    let html = "above above<div style='width: 80px; border-bottom: 1px solid red; box-shadow: 0 0 4px blue'>text</div><br>x";
    let grid = load(html, 20).painting.grid;
    assert!(rows(&grid)[2].starts_with("▔▔▔"), "{:?}", rows(&grid));
}

#[test]
fn hard_shadows_fill_cells() {
    let around = colors(
        &boxed("box-shadow: 16px 16px red; background: blue", ""),
        15,
        6,
    );
    let expected = [
        "...............",
        "..bbbbbbbbbb...",
        "..bbbbbbbbbbrr.",
        "..bbbbbbbbbbrr.",
        "....rrrrrrrrrr.",
        "...............",
    ];
    assert_eq!(around, expected);
    // One cannot see it through the box.
    let through = colors(&boxed("box-shadow: 16px 16px red", ""), 15, 6);
    assert_eq!(through, expected.map(|row| row.replace('b', ".")));
    let ring = colors(
        &boxed("box-shadow: 0 0 0 16px red; background: blue", ""),
        15,
        6,
    );
    assert_eq!(
        [&*ring[0], &*ring[2], &*ring[5]],
        ["rrrrrrrrrrrrrr.", "rrbbbbbbbbbbrr.", "..............."]
    );
    // Less than a cell is a line.
    let grid = boxed("box-shadow: 8px 8px red; background: blue", "");
    assert_eq!(colors(&grid, 15, 4)[2], "..bbbbbbbbbbr..");
    assert_eq!(rows(&grid)[4], "  ▀▀▀▀▀▀▀▀▀▀");
    // The one in front covers the others.
    let grid = boxed("box-shadow: 0 0 0 16px red, 0 0 0 16px blue", "");
    assert_eq!(colors(&grid, 3, 3)[2], "rr.");
}

/// Whether a block of a cell is white or almost white, as a cell only has two colors.
fn is_white(grid: &Grid, col: i64, row: i64, block: usize) -> bool {
    grid.blocks(col, row).unwrap()[block][1] > 200.0
}

#[test]
fn hard_shadows_are_round_like_their_box() {
    let grid = boxed(
        "box-shadow: 0 0 0 16px red; border-radius: 24px; background: blue",
        "",
    );
    // The ring is rounder than its box.
    assert!(is_white(&grid, 0, 0, 5));
    assert_eq!(grid.background(5, 0), RED);
    // There is no gap between the box and its ring.
    let blocks = grid.blocks(2, 1).unwrap();
    assert!(blocks.iter().all(|block| block[1] < 60.0), "{blocks:?}");
    let square = boxed("box-shadow: 0 0 0 16px red; background: blue", "");
    assert_eq!(square.blocks(0, 0).unwrap()[0], [255.0, 0.0, 0.0]);
    let inside = boxed("box-shadow: inset 0 0 0 16px red; border-radius: 24px", "");
    assert!(is_white(&inside, 2, 1, 0));
    // One that is only at another place is as round as the box.
    let moved = "box-shadow: 16px 16px red; border-radius: 24px; background: blue";
    assert!(is_white(&boxed(moved, ""), 13, 4, 5));
}

#[test]
fn hard_shadows_inside_of_boxes_are_bars() {
    let inside = |shadow: &str| {
        let grid = boxed(
            &format!("background: blue; box-shadow: inset {shadow}"),
            "text",
        );
        assert_eq!(rows(&grid)[2].trim(), "text");
        colors(&grid, 13, 4)[1..].to_vec()
    };
    assert_eq!(inside("16px 0 red"), ["..rrbbbbbbbb."; 3]);
    let full = boxed("box-shadow: inset 0 0 0 80px red", "");
    assert_eq!(
        colors(&full, 13, 6),
        [
            ".............",
            "..rrrrrrrrrr.",
            "..rrrrrrrrrr.",
            "..rrrrrrrrrr.",
            ".............",
            "............."
        ]
    );
    assert_eq!(inside("-16px 0 red"), ["..bbbbbbbbrr."; 3]);
    assert_eq!(
        inside("0 16px red"),
        ["..rrrrrrrrrr.", "..bbbbbbbbbb.", "..bbbbbbbbbb."]
    );
    assert_eq!(
        inside("0 -16px red"),
        ["..bbbbbbbbbb.", "..bbbbbbbbbb.", "..rrrrrrrrrr."]
    );
    // Some pages replace the color of a box in this way.
    assert_eq!(inside("0 0 0 1000px red"), ["..rrrrrrrrrr."; 3]);
}

#[test]
fn bands_go_from_one_side_to_the_other() {
    // The box itself is only as wide as its text.
    let html = "<div style='width: 80px; margin: 16px auto; background: red; box-shadow: 0 0 0 100vmax red; \
        clip-path: inset(0 -100vmax)'>text</div>x";
    let grid = load(html, 20).painting.grid;
    assert_eq!(
        colors(&grid, 20, 3),
        [".".repeat(20), "r".repeat(20), ".".repeat(20)]
    );
}

#[test]
fn pictures_have_shadows() {
    let squares = picture("width='64' height='64'", SQUARES);
    let html = format!(
        "<img src=\"{squares}\" style='position: absolute; left: 16px; top: 16px; width: 32px; height: 32px; \
        border-radius: 50%; box-shadow: 0 0 0 16px red'><div style='height: 96px'></div>"
    );
    let grid = load(&html, 20).painting.grid;
    assert_eq!(grid.background(3, 0), RED);
    // The ring is round as well.
    assert!(is_white(&grid, 0, 0, 0));
}

#[test]
fn links_can_be_underlined_with_shadows() {
    let is_underlined = |shadow: &str| {
        let html = format!("some <a style='box-shadow: {shadow}'>link</a> here");
        let ansi = load(&html, 40).painting.grid.to_ansi();
        assert!(ansi.matches("\x1b[0;4;").count() <= 1, "{ansi:?}");
        ansi.contains("\x1b[0;4;")
    };
    for shadow in [
        "0 1px red",
        "inset 0 -2px red",
        "inset 0 -8px 0 yellow",
        "0 8px 4px -7px red",
    ] {
        assert!(is_underlined(shadow), "{shadow}");
    }
    for shadow in [
        "none",
        "0 0 0 1px red",
        "0 -1px red",
        "0 1px transparent",
        "0 1px 3px red",
    ] {
        assert!(!is_underlined(shadow), "{shadow}");
    }
}

#[test]
fn some_boxes_have_no_shadows() {
    // Fields have a shade, and small boxes are icons.
    for html in [
        "<input value=x style='box-shadow: 0 0 0 1px red; margin: 16px'>",
        "<div style='width: 16px; height: 32px; margin: 16px; box-shadow: 0 0 0 1px red'>x</div>",
        "<div style='width: 80px; height: 48px; margin: 16px; box-shadow: 0 0 0 1px red; transform: rotate(5deg)'>x</div>",
        "<div style='width: 80px; height: 48px; margin: 64px; box-shadow: 0 0 0 32px red; transform: rotate(50deg)'></div>x",
    ] {
        let grid = load(html, 40).painting.grid;
        assert_eq!(rows(&grid).concat().trim(), "x", "{html}");
        assert!(
            !colors(&grid, 40, grid.height() as i64)
                .concat()
                .contains('r'),
            "{html}"
        );
    }
    let mut manner = manner(20);
    manner.has_backdrops = false;
    let html = "one<div style='position: absolute; top: 16px; width: 80px; height: 16px; box-shadow: 0 0 0 16px red'></div>";
    assert_eq!(rows(&load_as(html, manner).painting.grid)[0], "one");
}
