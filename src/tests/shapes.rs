//! Shapes that pages cut out, and boxes that they turn.

use super::*;
use crate::grid::Rgb;

const WHITE: Rgb = [255; 3];

/// The blocks of the first cells of a page, two in each column and three in each row: a letter for each of the
/// first colors, a dot for white, and a question mark for others.
fn blocks(html: &str, cols: i64, rows: i64) -> Vec<String> {
    // The page is to be longer than what is in it.
    let html = format!("{html}<div style='height: 300px'></div>");
    let grid = load(&html, 40).painting.grid;
    let name = |color: [f32; 3]| match color.map(|part| part.round() as u8) {
        WHITE => '.',
        [255, 0, 0] => 'r',
        [0, 0, 255] => 'b',
        [0, 255, 0] => 'g',
        _ => '?',
    };
    let row = |row: i64| {
        let block = |x: i64| {
            let blocks = grid.blocks(x / 2, row / 3);
            blocks.map_or('+', |blocks| name(blocks[(row % 3 * 2 + x % 2) as usize]))
        };
        (0..cols * 2).map(block).collect()
    };
    (0..rows * 3).map(row).collect()
}

/// A red box in the corner of the page, 8 columns wide and 4 rows high.
fn boxed(style: &str, inside: &str) -> String {
    format!(
        "<div style=\"position: absolute; top: 0; left: 0; width: 64px; height: 64px; background: #f00; {style}\">\
        {inside}</div>"
    )
}

fn cut(shape: &str) -> Vec<String> {
    blocks(&boxed(&format!("clip-path: {shape}"), ""), 8, 4)
}

fn turned(transform: &str, more: &str) -> Vec<String> {
    let style = format!("left: 64px; top: 64px; transform: {transform}; {more}");
    blocks(&boxed(&style, ""), 24, 12)
}

/// The rows and columns of blocks in which there is something.
fn extent(blocks: &[String]) -> [usize; 4] {
    let is_drawn = |c: char| c != '.';
    let rows: Vec<_> = (0..blocks.len())
        .filter(|row| blocks[*row].contains(is_drawn))
        .collect();
    let starts = blocks.iter().filter_map(|row| row.find(is_drawn));
    let ends = blocks.iter().filter_map(|row| row.rfind(is_drawn));
    [
        starts.min().unwrap(),
        ends.max().unwrap() + 1,
        rows[0],
        rows[rows.len() - 1] + 1,
    ]
}

fn count(blocks: &[String], letter: char) -> usize {
    blocks.iter().map(|row| row.matches(letter).count()).sum()
}

fn text(html: &str) -> Vec<String> {
    lines(html, 40)
}

#[test]
fn polygons_are_cut_out() {
    let triangle = [
        "r...............",
        "rr..............",
        "rrr.............",
        "rrrrr...........",
        "rrrrrr..........",
        "rrrrrrr.........",
        "rrrrrrrrr.......",
        "rrrrrrrrrr......",
        "rrrrrrrrrrr.....",
        "rrrrrrrrrrrrr...",
        "rrrrrrrrrrrrrr..",
        "rrrrrrrrrrrrrrr.",
    ];
    let drawn = cut("polygon(0 0, 100% 100%, 0 100%)");
    // Blocks of which exactly one half is left can go either way.
    let missed = |(one, other): (&String, &&str)| {
        let mut both = one.chars().zip(other.chars());
        both.by_ref().filter(|(one, other)| one != other).count()
    };
    assert!(
        drawn.iter().zip(&triangle).map(missed).sum::<usize>() <= 6,
        "{drawn:#?}"
    );
    assert_eq!(
        cut("polygon(0 0, 50% 0, 50% 100%, 0 100%)"),
        ["rrrrrrrr........"; 12]
    );
    // Neighbors with the same pattern all have it.
    let level = cut("polygon(0 0, 100% 0, 100% 40px, 0 40px)");
    assert_eq!(
        level[6..9],
        ["rrrrrrrrrrrrrrrr", "rrrrrrrrrrrrrrrr", "................"]
    );
}

#[test]
fn the_way_of_filling_counts() {
    let twice = "0 0, 100% 0, 100% 100%, 0 100%, 0 0, 25% 25%, 75% 25%, 75% 75%, 25% 75%, 25% 25%";
    assert_eq!(cut(&format!("polygon({twice})")), ["rrrrrrrrrrrrrrrr"; 12]);
    let ring = cut(&format!("polygon(evenodd, {twice})"));
    assert_eq!(
        [&*ring[0], &*ring[6]],
        ["rrrrrrrrrrrrrrrr", "rrrr........rrrr"]
    );
    // Letters of a path are pixels.
    let path = cut("path('M0 0H64V16H0Z')");
    assert_eq!(
        [&*path[2], &*path[3]],
        ["rrrrrrrrrrrrrrrr", "................"]
    );
}

#[test]
fn circles_are_cut_out() {
    let circle = cut("circle(50%)");
    assert_eq!(extent(&circle), [0, 16, 0, 12]);
    assert_eq!(circle[6], "rrrrrrrrrrrrrrrr");
    let area = count(&circle, 'r') as f64 / 192.0;
    assert!((area - 0.785).abs() < 0.04, "{area}");
    for same in [
        "circle()",
        "circle(32px)",
        "circle(closest-side)",
        "ellipse()",
        "ellipse(32px 50%)",
    ] {
        assert_eq!(cut(same), circle, "{same}");
    }
    assert_eq!(cut("circle(farthest-corner)"), ["rrrrrrrrrrrrrrrr"; 12]);
    assert_eq!(extent(&cut("circle(16px at 16px 16px)")), [0, 8, 0, 6]);
    assert_eq!(extent(&cut("circle(at 48px 32px)")), [8, 16, 3, 9]);
    assert_eq!(
        extent(&cut("circle(farthest-side at 100% 50%)")),
        [0, 16, 0, 12]
    );
    assert_eq!(extent(&cut("ellipse(16px 32px)")), [4, 12, 0, 12]);
}

#[test]
fn enormous_shapes_are_harmless() {
    let whole = ["rrrrrrrrrrrrrrrr"; 12];
    for shape in [
        "circle(100000px)",
        "circle(1e30px)",
        "ellipse(1e9px 1e30px at 0 0)",
        "polygon(-90000px -90000px, 90000px -90000px, 90000px 90000px, -90000px 90000px)",
        "polygon(-1e30px -1e30px, 1e30px -1e30px, 1e30px 1e30px, -1e30px 1e30px)",
        "inset(-1e30px)",
        "path('M-1e30 0C-1e30 1e30 1e30 1e30 1e30 0Z')",
    ] {
        assert_eq!(cut(shape), whole, "{shape}");
    }
    assert_eq!(
        extent(&turned("rotate(45deg) scale(1000)", "")),
        [0, 48, 0, 36]
    );
    turned("rotate(45deg) scale(1e30)", "border-radius: 50%");
}

#[test]
fn boxes_are_cut_out() {
    let inner = cut("inset(16px 8px 16px 24px)");
    assert_eq!(extent(&inner), [6, 14, 3, 9]);
    assert_eq!(count(&inner, 'r'), 48);
    let round = cut("inset(0 round 32px)");
    assert_eq!(extent(&round), [0, 16, 0, 12]);
    assert_eq!(round[6], "rrrrrrrrrrrrrrrr");
    assert_eq!(round[0].chars().next(), Some('.'));
    assert_eq!(extent(&cut("xywh(8px 16px 16px 32px)")), [2, 6, 3, 9]);
}

#[test]
fn what_is_in_a_shape_is_cut_too() {
    let shape = "clip-path: polygon(0 0, 100% 0, 100% 50%, 0 50%)";
    let inside = "<div style='height: 128px; background: #00f'></div>";
    let drawn = blocks(&boxed(shape, inside), 8, 9);
    assert_eq!(
        [&*drawn[5], &*drawn[6]],
        ["bbbbbbbbbbbbbbbb", "................"]
    );
    // Everything else is still behind it.
    let behind = "<div style='width: 64px; height: 64px; background: #0f0'></div>";
    let html = format!(
        "<body style='margin: 0'>{behind}{}",
        boxed("clip-path: circle(50%)", "")
    );
    let drawn = blocks(&html, 8, 4);
    assert_eq!(count(&drawn, 'r') + count(&drawn, 'g'), 192);
    assert_eq!(drawn[0].chars().next(), Some('g'));
}

#[test]
fn texts_in_shapes_stay_whole() {
    let html = boxed(
        "clip-path: circle(50%); font: 16px/16px monospace",
        "all of it",
    );
    assert_eq!(text(&html)[0], "all of");
    // What is beyond the shape is cut off like at the edge of a box.
    let html = "<div style='clip-path: inset(0 0 16px 0)'>one<br>two</div>three";
    assert_eq!(text(html), ["one", "three"]);
}

#[test]
fn nothing_is_left_of_empty_shapes() {
    for shape in [
        "inset(50%)",
        "inset(100%)",
        "inset(0 100% 0 0)",
        "inset(0 0 100%)",
        "rect(0 0 0 0)",
        "circle(0)",
        "polygon(0 0, 0 0, 0 0)",
        "polygon(0 0, 100% 0, 100% 0)",
    ] {
        let html = format!("<p>one<p style='clip-path: {shape}'>two<p>three");
        assert!(!text(&html).join("").contains("two"), "{shape}");
    }
    for shape in [
        "none",
        "inset(0)",
        "inset(-100vmax)",
        "inset(0 -100vmax)",
        "url(#a)",
        "border-box",
        "circle(200%)",
    ] {
        let html = format!("<p>one<p style='clip-path: {shape}'>two<p>three");
        assert!(text(&html).join("").contains("two"), "{shape}");
    }
}

#[test]
fn colors_are_turned() {
    let flat = turned("none", "");
    assert_eq!(extent(&flat), [16, 32, 12, 24]);
    // A square on its corner is wider by the root of two.
    let diamond = turned("rotate(45deg)", "");
    let [left, right, top, bottom] = extent(&diamond);
    assert!(
        (22..=23).contains(&(right - left)) && (16..=17).contains(&(bottom - top)),
        "{diamond:#?}"
    );
    assert!(diamond[top].matches('r').count() <= 4);
    let area = count(&diamond, 'r') as f64 / count(&flat, 'r') as f64;
    assert!((area - 1.0).abs() < 0.05, "{area}");
    for angle in ["10deg", "100deg", "0.3turn", "-3rad"] {
        let area = count(&turned(&format!("rotate({angle})"), ""), 'r') as f64 / 192.0;
        assert!((area - 1.0).abs() < 0.05, "{angle}: {area}");
    }
    // Squares look the same after a quarter.
    for transform in [
        "rotate(90deg)",
        "rotate(180deg)",
        "rotate(-90deg)",
        "scaleX(-1)",
        "scale(-1)",
    ] {
        assert_eq!(turned(transform, ""), flat, "{transform}");
    }
    let wide = turned("rotate(90deg)", "top: 80px; height: 32px");
    assert_eq!(extent(&wide), [20, 28, 12, 24]);
    let slanted = turned("skewY(-20deg)", "");
    assert!(count(&slanted[..12], 'r') > 0);
    assert_eq!(extent(&slanted)[..2], [16, 32]);
}

#[test]
fn boxes_turn_around_their_origin() {
    let quarter = turned("rotate(90deg)", "transform-origin: 0 0");
    assert_eq!(extent(&quarter), [0, 16, 12, 24]);
    let half = turned("rotate(180deg)", "transform-origin: right bottom");
    assert_eq!(extent(&half), [32, 48, 24, 36]);
}

#[test]
fn round_corners_and_shapes_turn_with_their_box() {
    let quarter = turned("rotate(90deg)", "border-radius: 64px 0 0 0");
    assert_eq!(quarter[12].chars().nth(31), Some('.'));
    assert_eq!(quarter[12].chars().nth(16), Some('r'));
    let half = turned(
        "rotate(180deg)",
        "clip-path: polygon(0 0, 50% 0, 50% 100%, 0 100%)",
    );
    assert_eq!(extent(&half), [24, 32, 12, 24]);
}

#[test]
fn what_is_in_turned_boxes_turns_too() {
    let inside = "<div style='width: 32px; height: 32px; background: #00f'></div>";
    let html = |style: &str| {
        let style = format!("left: 64px; top: 64px; {style}");
        blocks(&boxed(&style, inside), 24, 12)
    };
    let corner = |style: &str| {
        let drawn = html(style);
        let cols: Vec<_> = drawn.iter().filter_map(|row| row.find('b')).collect();
        (
            cols[0],
            drawn.iter().position(|row| row.contains('b')).unwrap(),
        )
    };
    assert_eq!(corner(""), (16, 12));
    assert_eq!(corner("transform: rotate(90deg)"), (24, 12));
    assert_eq!(corner("transform: rotate(180deg)"), (24, 18));
    let nested = "<div style='width: 64px; height: 64px; transform: rotate(90deg)'><div style='width: 32px; height: 32px; background: #00f'></div></div>";
    let drawn = blocks(
        &boxed("left: 64px; top: 64px; transform: rotate(90deg)", nested),
        24,
        12,
    );
    assert_eq!(drawn[18].find('b'), Some(24));
    // Boxes beside it are where they were.
    let beside = "<div style='position: absolute; left: 0; top: 0; width: 16px; height: 16px; background: #0f0'></div>";
    let drawn = blocks(
        &(boxed("left: 64px; top: 64px; transform: rotate(45deg)", inside) + beside),
        24,
        12,
    );
    assert_eq!(&drawn[0][..4], "gggg");
}

#[test]
fn slices_make_a_chart() {
    // This is how Wikipedia draws them: halves that are turned, one in front of the other.
    let slice = |color: &str, turn: f64| {
        format!(
            "<div style='position: absolute; left: 50%; top: 0; width: 50%; height: 100%; background: {color}; \
            border-radius: 0 100% 100% 0 / 50%; transform-origin: left center; transform: rotate({turn}turn)'></div>"
        )
    };
    let slices = slice("#00f", 0.0) + &slice("#00f", 0.25) + "&nbsp;";
    let style = "width: 160px; height: 160px; border-radius: 50%";
    let drawn = blocks(&boxed(style, &slices), 20, 10);
    let share = count(&drawn, 'b') as f64 / (count(&drawn, 'b') + count(&drawn, 'r')) as f64;
    assert!((share - 0.75).abs() < 0.03, "{share}");
    assert_eq!(drawn[8].chars().nth(8), Some('r'));
    for (row, col) in [(8, 30), (22, 30), (22, 8)] {
        assert_eq!(drawn[row].chars().nth(col), Some('b'), "{row}, {col}");
    }
}

#[test]
fn texts_are_not_turned() {
    let at = |style: &str| {
        let html = format!(
            "<body style='margin: 0; font: 16px/16px monospace'><div style='position: absolute; left: 80px; \
            top: 64px; width: 96px; {style}'>words here</div>"
        );
        let text = load(&html, 40).painting.grid.to_text();
        let rows: Vec<_> = text.lines().collect();
        let row = rows
            .iter()
            .position(|row| row.contains("words here"))
            .unwrap();
        (rows[row].find('w').unwrap(), row)
    };
    let place = at("");
    assert_eq!(place, (10, 4));
    // They stay in the middle of their place.
    for transform in [
        "rotate(180deg)",
        "rotate(10deg)",
        "rotate(-90deg)",
        "scaleX(-1)",
        "scale(0.5)",
        "skewX(10deg)",
    ] {
        assert_eq!(at(&format!("transform: {transform}")), place, "{transform}");
    }
    assert_eq!(
        at("transform: translate(16px, 32px) rotate(180deg)"),
        (12, 6)
    );
    // What shrinks or grows does it from its origin.
    assert_eq!(at("transform: scale(0.9); transform-origin: 0 0"), place);
    assert_eq!(
        at("transform: scale(1.2); transform-origin: right bottom"),
        place
    );
    assert_eq!(
        at("transform: rotate(180deg); transform-origin: 0 0; left: 176px"),
        (10, 3)
    );
}

#[test]
fn sideways_labels_stay_in_the_window() {
    let label = |style: &str| {
        let html = format!(
            "<body style='margin: 0; font: 16px/16px monospace'><div style='position: absolute; top: 96px; \
            width: 96px; {style}'>words here</div>"
        );
        text(&html).iter().any(|row| row.contains("words here"))
    };
    assert!(label("left: -40px; transform: rotate(-90deg)"));
    assert!(label("left: 264px; transform: rotate(90deg)"));
    // This one is hidden beside the window.
    assert!(!label("left: -200px; transform: rotate(-90deg)"));
}

#[test]
fn borders_make_triangles() {
    let made = |style: &str| {
        let html = format!(
            "<div style='position: absolute; left: 0; top: 0; width: 0; height: 0; {style}'></div>"
        );
        blocks(&html, 8, 4)
    };
    let up = made("border: 32px solid transparent; border-bottom-color: #f00");
    assert_eq!(count(&up[..6], 'r'), 0);
    assert_eq!(up[11].matches('r').count(), 14);
    assert!((6..=10).contains(&up[8].matches('r').count()));
    let right = made("border: 32px solid transparent; border-left-color: #f00");
    assert_eq!(extent(&right)[..2], [0, 7]);
    let corner = made("border-top: 64px solid #f00; border-right: 64px solid transparent");
    assert_eq!(corner[11].matches('r').count(), 1);
    assert_eq!(corner[0].matches('r').count(), 15);
    let turned = made(
        "border: 32px solid transparent; border-bottom-color: #f00; transform: rotate(180deg)",
    );
    assert_eq!(count(&turned[6..], 'r'), 0);
    assert_eq!(turned[0].matches('r').count(), 14);
    // Rings that show that something is loading, and small arrows, are not drawn.
    let ring = made(
        "width: 32px; height: 32px; border: 16px solid #f00; border-top-color: transparent; border-radius: 50%",
    );
    assert_eq!(count(&ring, 'r'), 0);
    assert_eq!(
        count(
            &made("border: 6px solid transparent; border-top-color: #f00"),
            'r'
        ),
        0
    );
}

#[test]
fn shapes_have_no_square_frames() {
    let frames = |style: &str| {
        let html =
            format!("<div style='width: 80px; height: 80px; border: 1px solid; {style}'></div>");
        load(&html, 40)
            .painting
            .grid
            .to_text()
            .contains(['┌', '╭', '▁', '▏'])
    };
    assert!(frames(""));
    assert!(frames("border-radius: 16px"));
    assert!(frames("clip-path: inset(0)"));
    assert!(frames("clip-path: polygon(0 0, 100% 0, 100% 100%, 0 100%)"));
    assert!(!frames("border-radius: 50%"));
    assert!(!frames("clip-path: polygon(0 0, 100% 100%, 0 100%)"));
    assert!(!frames("transform: rotate(30deg)"));
}

#[test]
fn turned_colors_are_not_in_plain_text() {
    let html = "<body style='margin: 0; font: 16px/16px monospace'>some words that are long enough\
        <div style='position: absolute; left: 0; top: 0; width: 160px; height: 16px; background: red; transform: rotate(80deg)'></div>";
    let mut manner = manner(40);
    manner.has_backdrops = false;
    let plain = load_as(html, manner).painting.grid.to_text();
    assert!(
        plain.starts_with("some words that are long enough"),
        "{plain}"
    );
}

#[test]
fn sizes_of_shapes_depend_on_the_box() {
    let ring = cut("path(evenodd, 'M0 0H64V64H0ZM16 16H48V48H16Z')");
    assert_eq!(
        [&*ring[0], &*ring[6]],
        ["rrrrrrrrrrrrrrrr", "rrrr........rrrr"]
    );
    assert_eq!(
        extent(&cut("circle(closest-side at 16px 32px)")),
        [0, 8, 3, 9]
    );
    assert_eq!(
        extent(&cut("circle(closest-corner at 16px 32px)")),
        [0, 13, 0, 12]
    );
    // Percentages are those of the mean of both sides.
    let flat = boxed("height: 32px; clip-path: circle(50%)", "");
    assert_eq!(extent(&blocks(&flat, 8, 4)), [2, 14, 0, 6]);
}

#[test]
fn texts_go_as_far_as_their_shape() {
    let html = |shape: &str| {
        boxed(
            &format!("clip-path: {shape}; font: 16px/16px monospace"),
            "abcdefgh",
        )
    };
    // The last letter is only touched by the shape.
    assert_eq!(
        text(&html("polygon(0 0, 33px 0, 33px 100%, 0 100%)"))[0],
        "abcde"
    );
    assert_eq!(text(&html("circle(16px at 16px 0)"))[0], "abcd");
}

#[test]
fn only_slanted_sides_go_through_cells() {
    let beside = turned("none", "left: 67px");
    assert_eq!(extent(&beside), [16, 32, 12, 24]);
    assert_eq!(turned("rotate(90deg)", "left: 67px"), beside);
    let half = turned(
        "none",
        "left: 67px; clip-path: polygon(0 0, 50% 0, 50% 100%, 0 100%)",
    );
    assert_eq!(extent(&half), [16, 24, 12, 24]);
    // This one is a bit higher than the cells that it is in for the most part.
    let [_, _, top, bottom] = extent(&turned("rotate(1deg)", "top: 59px"));
    assert_eq!([top, bottom], [11, 23]);
    // Slanted boxes that are very thin would only leave some spots. Others are lines.
    let thin = turned("rotate(5deg)", "width: 128px; height: 2px");
    assert_eq!(count(&thin, 'r'), 0);
    let html = boxed("height: 2px; top: 16px; transform: rotate(180deg)", "") + "<br><br>x";
    let line = text(&html)[0].clone();
    assert!(
        line.starts_with("▔▔▔▔▔▔▔▔") || line.starts_with("▁▁▁▁▁▁▁▁"),
        "{line}"
    );
}

#[test]
fn colors_grow_and_shrink() {
    // Pages show like this how far something is.
    let bar = turned("scaleX(0.25)", "transform-origin: left");
    assert_eq!(extent(&bar), [16, 20, 12, 24]);
    assert_eq!(extent(&turned("scale(0.5)", "")), [20, 28, 15, 21]);
    assert_eq!(extent(&turned("scale(2)", "")), [8, 40, 6, 30]);
    assert_eq!(count(&turned("scale(0)", ""), 'r'), 0);
}

#[test]
fn what_says_something_is_not_turned() {
    let upright = |inside: &str| {
        let html = boxed("left: 64px; top: 64px; transform: rotate(30deg)", inside);
        let html = html + "<div style='height: 300px'></div>";
        // The corner of the box, where nothing would be otherwise.
        load(&html, 40).painting.grid.blocks(15, 7).unwrap()[5] == [255.0, 0.0, 0.0]
    };
    let picture = "url(&quot;data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='1' height='1'/>&quot;)";
    for inside in [
        &format!(
            "<img src={} style='width: 16px'>",
            picture[4..picture.len() - 1].replace("&quot;", "\"")
        ),
        "<svg width=16 height=16><path d='M0 0h9v9z'/></svg>",
        "<iframe style='width: 16px; height: 16px; border: 0'></iframe>",
        "<video style='width: 16px; height: 16px'></video>",
        "<canvas width=16 height=16></canvas>",
        "<a href='#a' style='display: block; height: 16px'></a>",
        "<button style='width: 16px; height: 16px'></button>",
        "<div><div>text</div></div>",
        &format!("<div style=\"height: 16px; background-image: {picture}\"></div>"),
        &format!("<div style=\"height: 16px; mask-image: {picture}\"></div>"),
        "<div style='border: 8px solid; border-image: linear-gradient(red, blue) 1'></div>",
    ] {
        assert!(upright(inside), "{inside}");
    }
    // These are only colors, too.
    for inside in [
        "",
        "&nbsp;",
        "<span style='display: inline-block; width: 8px'>&nbsp;</span>",
        "<div style='height: 16px; background: linear-gradient(red, blue)'></div>",
    ] {
        assert!(!upright(inside), "{inside}");
    }
}

#[test]
fn round_boxes_are_smaller_when_turned() {
    // Half of a circle is not as large as the box around its turned box.
    let inside = "<div style='width: 64px; height: 64px; background: #00f'></div>";
    for style in ["", "overflow: hidden; background: none"] {
        let style = format!(
            "left: 64px; top: 64px; border-radius: 0 100% 100% 0 / 50%; transform: rotate(0.35turn); {style}"
        );
        let inside = if style.contains("none") { inside } else { "" };
        let drawn = blocks(&boxed(&style, inside), 24, 12);
        let area = (count(&drawn, 'r') + count(&drawn, 'b')) as f64 / 192.0;
        assert!((area - 0.785).abs() < 0.05, "{style}: {area}");
    }
}

#[test]
fn what_fills_a_box_turns_with_it() {
    let inside = "<div style='width: 64px; height: 64px; background: #00f'></div>";
    let html = boxed("left: 64px; top: 64px; transform: rotate(45deg)", inside);
    let drawn = blocks(&html, 24, 12);
    assert_eq!(count(&drawn, 'r'), 0);
    let area = count(&drawn, 'b') as f64 / 192.0;
    assert!((area - 1.0).abs() < 0.05, "{area}");
}

#[test]
fn plain_text_has_no_shapes() {
    for shape in [
        "circle(50%)",
        "inset(0 round 32px)",
        "polygon(0 0, 100% 100%, 0 100%)",
    ] {
        let html = boxed(&format!("clip-path: {shape}"), "") + "words";
        let mut manner = manner(40);
        manner.has_backdrops = false;
        let plain = load_as(&html, manner).painting.grid.to_text();
        assert!(!plain.contains(|c: char| c > '~'), "{shape}: {plain}");
    }
}

#[test]
fn pages_end_where_their_shapes_do() {
    let text = "<br>text".repeat(30);
    let rows = |style: &str| {
        // The outer box does not cut off what is placed in front of it.
        let html = format!(
            "<div style='height: 32px; overflow: hidden; position: relative'>x<div style='position: absolute; \
            top: 0; z-index: 1; {style}'>{text}</div></div>"
        );
        load(&html, 40).painting.grid.height()
    };
    assert!(rows("") >= 31);
    assert!(rows("clip-path: inset(0 0 calc(100% - 64px) 0)") <= 5);
}

#[test]
fn some_boxes_have_no_lines() {
    let count = |html: &str| text(html).len();
    let frame = "width: 80px; margin: 32px; padding: 16px; border: 1px solid";
    assert_eq!(count(&format!("<div style='{frame}'>text</div>")), 3);
    assert_eq!(
        count(&format!(
            "<div style='{frame}; transform: rotate(3deg)'>text</div>"
        )),
        1
    );
    let shape = "clip-path: polygon(50% 0, 100% 0, 100% 100%)";
    let html =
        format!("<div style='width: 160px; height: 96px; border: 1px solid; {shape}'></div>");
    assert_eq!(count(&html), 0);
    // A ring with a gap shows that something is loading.
    let ring = "position: absolute; width: 0; border: 32px solid #f00; border-top-color: transparent; border-radius: 50%";
    let drawn = blocks(&format!("<div style='{ring}'></div>"), 8, 4);
    assert_eq!(self::count(&drawn, 'r'), 0);
}

#[test]
fn far_origins_count() {
    let html = "<body style='margin: 0; font: 16px/16px monospace'><div style='position: absolute; top: 64px; \
        width: 96px; transform: scale(3); transform-origin: right bottom'>words</div>";
    let grid = load(html, 40).painting.grid.to_text();
    assert_eq!(grid.lines().nth(4).map(str::trim_end), Some("words"));
}
