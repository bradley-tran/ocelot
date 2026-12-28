//! Frames and colors around parts of a text, such as code, keys and tags.

use super::backdrops::{SQUARES, picture};
use super::*;
use crate::find::PageText;
use crate::grid::Rgb;

const RED: Rgb = [255, 0, 0];
const BLUE: Rgb = [0, 0, 255];
const WHITE: Rgb = [255; 3];

/// A paragraph after an empty row, in which `i`, `b` and `u` have some usual styles.
fn page(html: &str) -> Grid {
    let html = format!(
        "<style>p {{ margin: 16px 0 }} i {{ border: 1px solid red; padding: 0 8px }}
        b {{ background: red; padding: 0 8px }} u {{ background: red; padding: 0 4px }}</style><p>{html}</p>"
    );
    load(&html, 30).painting.grid
}

fn rows(grid: &Grid) -> Vec<String> {
    let text = grid.to_text();
    let rows = text.trim_end().lines();
    rows.map(|line| line.trim_end().into()).collect()
}

/// The colors of the cells in the second row: the first letter, a dot for white and a question mark for others.
fn colors(grid: &Grid, count: i64) -> String {
    let name = |color| match color {
        RED => 'r',
        BLUE => 'b',
        WHITE => '.',
        _ => '?',
    };
    (0..count)
        .map(|col| name(grid.background(col, 1)))
        .collect()
}

/// Which blocks of a cell in the second row are red.
fn half_of(grid: &Grid, col: i64) -> [bool; 6] {
    let blocks = grid.blocks(col, 1).unwrap();
    blocks.map(|block| block[1] < 100.0)
}

#[test]
fn borders_are_frames() {
    let grid = page("a <i>code</i> b");
    assert_eq!(rows(&grid), ["  ▁▁▁▁▁▁", "a ▏code▕ b", "  ▔▔▔▔▔▔"]);
    assert_eq!(grid.colors(2, 1)[0], RED);
    // Without a space of its own, there is the one between the words.
    let bare = |html: &str| rows(&page(&html.replace("<i>", "<i style='padding: 0'>")))[1].clone();
    assert_eq!(bare("a <i>code</i> b"), "a▕code▏b");
    assert_eq!(bare("a (<i>code</i>) b"), "a (code) b");
    assert_eq!(bare("(<i>code</i> b"), "(code b");
    // It goes around everything in the element.
    let grid = page("a <i>some <s>more</s> <tt>code</tt></i> b");
    assert_eq!(rows(&grid)[1], "a ▏some more code▕ b");
    // A thin shadow is a line, too, but one that is below a border does not underline the text.
    let grid = page("a <i style='border: 0; box-shadow: 0 0 0 1px blue'>code</i> b");
    assert_eq!(rows(&grid)[1], "a ▏code▕ b");
    assert_eq!(grid.colors(2, 1)[0], BLUE);
    let grid = page("a <i style='box-shadow: inset 0 -1px red'>code</i> b");
    assert!(!grid.to_ansi().contains("\x1b[0;3;4;"));
    let grid = page("a <i style='border-width: 0 0 1px'>code</i> b");
    assert!(grid.to_ansi().contains("\x1b[0;3;4;"));
    assert_eq!(rows(&grid)[1], "a  code  b");
}

#[test]
fn frames_need_room() {
    // One line alone would not look like a frame.
    let bars = "x ▏code▕ b";
    let below = page("x <i>code</i> b<br>a long line");
    assert_eq!(rows(&below), ["", bars, "a long line"]);
    let above = page("a long line<br>x <i>code</i> b");
    assert_eq!(rows(&above)[1..], ["a long line", bars]);
    // Two of them cannot be in the same cells.
    let both = page("x <i>code</i> b<p>x <i>code</i> b");
    assert_eq!(rows(&both), ["", bars, "", bars]);
    let several = page("<i>a longer one</i><p><i>x</i> yy <i>z</i>");
    assert!(!rows(&several).concat().contains(['▁', '▔']));
    let beside = page("x <i>code</i><p>x a long <i>code</i>");
    assert_eq!(
        rows(&beside),
        [
            "  ▁▁▁▁▁▁",
            "x ▏code▕",
            "  ▔▔▔▔▔▔ ▁▁▁▁▁▁",
            "x a long ▏code▕",
            "         ▔▔▔▔▔▔"
        ]
    );
    // Neighbors share a line.
    let keys = page("a <i>A</i><i>B</i> b");
    assert_eq!(rows(&keys)[1], "a ▏A ▏B▕ b");
    let keys = page("a <i style='padding: 0 4px'>Ctrl</i><i style='padding: 0 4px'>B</i> b");
    let expected = ["  ▁▁▁▁▁▁▁▁", "a ▏Ctrl▕B▕ b", "  ▔▔▔▔▔▔▔▔"];
    assert_eq!(rows(&keys), expected);
    // The ends of a longer one would look like letters.
    let long = page("a <i>some words that need more than one row</i> b");
    assert!(!rows(&long).concat().contains(['▏', '▕', '▁', '▔']));
    // Something can be in front of it.
    let html = "a <i>code</i> b<s style='position: absolute; left: 0; top: 0; width: 240px; height: 48px; background: blue'></s>";
    assert_eq!(rows(&page(html)).concat(), "");
    let html = html.replace("240px", "32px");
    assert!(!rows(&page(&html)).concat().contains(['▁', '▔']));
}

#[test]
fn colors_go_as_far_as_their_element() {
    assert_eq!(colors(&page("a <b>code</b> b"), 10), "..rrrrrr..");
    // Less than a cell is a part of it.
    let grid = page("a <u>code</u> b");
    assert_eq!(colors(&grid, 10)[3..7], *"rrrr");
    assert_eq!(half_of(&grid, 2), [false, true, false, true, false, true]);
    assert_eq!(half_of(&grid, 7), [true, false, true, false, true, false]);
    let grid = page("a <u style='padding: 0 2px; border-radius: 3px'>code</u> b");
    assert_eq!(half_of(&grid, 1), [false; 6]);
    // Margins are not a part of it.
    let grid = page("a <b style='padding: 0; margin: 0 16px'>code</b> b");
    assert_eq!(colors(&grid, 11), "....rrrr...");
    // The ends of a longer one are in its first and last row.
    let grid = page("a <b>some words that need more than one row</b> b");
    assert_eq!(grid.background(2, 1), RED);
    let last = rows(&grid)[2].find(" b").unwrap() as i64;
    assert_eq!(
        [grid.background(0, 2), grid.background(last - 1, 2)],
        [RED; 2]
    );
    // From right to left, the first row has the right end.
    let html = "<span dir=rtl style='display: block; width: 80px'><b>\u{5d0}\u{5d1} \u{5d2}\u{5d3} \u{5d4}\u{5d5} \u{5d6}\u{5d7}</b></span>";
    let grid = page(html);
    assert_eq!(grid.background(9, 1), RED);
    // Round ends.
    let grid = page("a <b style='border-radius: 16px'>code</b> b");
    assert_eq!(half_of(&grid, 2), [false, true, true, true, false, true]);
    // One that is underlined with a border has no frame.
    let grid = page("a <u style='border-bottom: 1px solid blue'>code</u> b");
    assert_eq!(half_of(&grid, 2), [false, true, false, true, false, true]);
}

#[test]
fn other_backgrounds_go_as_far() {
    let grid = page("a <b style='background: linear-gradient(red, red)'>code</b> b");
    assert_eq!(colors(&grid, 10), "..rrrrrr..");
    // Pictures beside a text are icons, which are too small.
    let icon = picture("width='16' height='16'", SQUARES);
    let grid = page(
        &format!("a <b style='background: url(\"{icon}\"); padding-left: 24px'>code</b> b")
            .replace('\'', "&quot;")
            .replace("style=&quot;", "style='")
            .replace("24px&quot;", "24px'"),
    );
    assert_eq!(colors(&grid, 4), "....");
    let [r, g, _] = page("a <b style='opacity: .5'>code</b> b").background(2, 1);
    assert!(r == 255 && (120..136).contains(&g), "{r} {g}");
    let inside = page("a <s style='opacity: .5'><b>code</b></s> b");
    assert_eq!(inside.background(2, 1), [r, g, g]);
    let grid = page("a <b style='opacity: 0'>code</b> b");
    assert_eq!(colors(&grid, 10), "..........");
    // Each has its own.
    let grid = page("a <b>x <b style='background: blue'>y</b></b> b");
    assert_eq!(colors(&grid, 9), "..rrrbbbr");
}

#[test]
fn only_parts_of_a_line_have_ends() {
    // A block has its frame around all of its lines, and not around each text again.
    let block = |html: &str| {
        let style = "padding: 0 16px; border: 1px solid red";
        rows(&page(&format!(
            "<div style='{style}'>text {html} text</div>"
        )))
    };
    assert_eq!(block("<s>more</s>"), block("more"));
    // A box in the element can have any size.
    let html = "a <i>x <s style='display: inline-block; width: 32px; height: 16px'></s> y</i> b";
    assert!(!rows(&page(html)).concat().contains(['▏', '▕', '▁']));
    // What is cut off has no end.
    let html = "<s style='display: block; overflow: hidden; width: 24px; white-space: nowrap'>a <b>code</b></s> b";
    assert_eq!(colors(&page(html), 10), "..r.......");
    let framed = page(&html.replace("<b>code</b>", "<i>code</i>"));
    assert_eq!(rows(&framed)[1], "a");
    // Texts stay upright if their page has turned them, and so do their frames.
    let html = "<s style='display: block; transform: rotate(4deg)'>a <i>code</i> b</s>";
    assert!(rows(&page(html)).concat().contains("▏code▕"));
}

#[test]
fn words_beside_a_frame_can_be_found() {
    let grid = page("press <i style='padding: 0'>the</i> <u style='padding: 0 3px'>key</u> now");
    assert_eq!(rows(&grid)[1], "press▕the▌key▐now");
    let text = PageText::new(&grid);
    assert_eq!(text.find("press the key now").len(), 1);
    assert_eq!(text.find("pressthe").len(), 0);
    let text = PageText::new(&page("x<b style='padding: 0'>code</b>y"));
    assert_eq!(text.find("xcodey").len(), 1);
}
