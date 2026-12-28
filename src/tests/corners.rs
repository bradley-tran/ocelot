//! Boxes and pictures with round corners.

use super::backdrops::{SQUARES, picture};
use super::*;
use crate::grid::Rgb;

const WHITE: Rgb = [255; 3];
const RED: Rgb = [255, 0, 0];

fn page(html: &str) -> Grid {
    load(html, 40).painting.grid
}

/// A box in the corner of the page, in cells.
fn boxed((cols, rows): (usize, usize), style: &str, inside: &str) -> String {
    format!(
        "<div style=\"position: absolute; top: 0; left: 0; width: {}px; height: {}px; {style}\">\
        {inside}</div>",
        cols * 8,
        rows * 16
    )
}

fn squares() -> String {
    picture(
        "viewBox='0 0 64 64' width='80' height='96' preserveAspectRatio='none'",
        SQUARES,
    )
}

/// Which cells of an area consist of more than one color, or have lost all of theirs. The page is white.
fn edges(grid: &Grid, cols: i64, rows: i64) -> Vec<String> {
    let look = |col, row| {
        if !grid.is_empty(col, row) {
            '+'
        } else if grid.background(col, row) == WHITE {
            '.'
        } else {
            '#'
        }
    };
    let row = |row| (0..cols).map(|col| look(col, row)).collect();
    (0..rows).map(row).collect()
}

#[test]
fn boxes_have_round_corners() {
    let circle = [
        ".+++##+++.",
        "+########+",
        "+########+",
        "+########+",
        "+########+",
        ".+++##+++.",
    ];
    let shape = |style: &str| edges(&page(&boxed((10, 6), style, "")), 10, 6);
    let round = shape("background: #f00; border-radius: 50%");
    assert_eq!(round, circle);
    // It does not matter what the box is filled with.
    let gradient = "linear-gradient(#f00, #f00)";
    assert_eq!(
        shape(&format!("background: {gradient}; border-radius: 50%")),
        circle
    );
    assert_eq!(shape("background: #f00; border-radius: 40px/48px"), circle);
    let ends = shape("background: #f00; border-radius: 9999px");
    assert_eq!([&ends[0], &ends[2]], [".+++##+++.", "##########"]);

    // Each corner is on its own.
    assert_eq!(
        shape("background: #f00; border-radius: 8px 0 0 0"),
        [
            "+#########",
            "##########",
            "##########",
            "##########",
            "##########",
            "##########"
        ]
    );
    let corners = |radius: &str| {
        let shape = shape(&format!("background: #f00; border-radius: {radius}"));
        [
            &shape[0][..1],
            &shape[0][9..],
            &shape[5][9..],
            &shape[5][..1],
        ]
        .map(|it| it == "+")
    };
    assert_eq!(corners("0 8px 0 0"), [false, true, false, false]);
    assert_eq!(corners("0 0 8px 0"), [false, false, true, false]);
    assert_eq!(corners("0 0 0 8px"), [false, false, false, true]);
    // Most corners are only a bit round, which nobody would see.
    assert_eq!(corners("4px"), [false; 4]);
    assert_eq!(corners("0 / 8px"), [false; 4]);

    // The page itself has none, and neither has what is in it.
    let grid = page(
        "<body style='border-radius: 50%; height: 96px; overflow: hidden'>\
        <div style='background: #f00; height: 96px'></div>",
    );
    assert_eq!(edges(&grid, 40, 6), vec!["#".repeat(40); 6]);
    let grid = page("<body style='background: #f00; border-radius: 50%; height: 96px'>");
    assert_eq!(grid.background(0, 0), RED);
    assert!(grid.is_empty(0, 0));
}

#[test]
fn corners_show_what_is_behind_them() {
    let html = format!(
        "<div style='background: #00f; height: 96px'>below<br>below</div>{}",
        boxed((10, 6), "background: #f00; border-radius: 50%", "")
    );
    let grid = page(&html);
    assert_eq!(grid.background(0, 0), [0, 0, 255]);
    assert_eq!(grid.text_in(0, 0..1), "b");
    assert!(!grid.has_text(4, 0) && !grid.has_text(1, 1));
    assert_eq!(grid.background(5, 0), RED);
    // The mean of both, where only a part of a block is covered.
    let [letter, box_color] = grid.colors(0, 1);
    assert_eq!(box_color, RED);
    assert!(letter[0] > 5 && letter[2] > 100, "{letter:?}");
    // A picture there stays as it is.
    let html = format!(
        "<div style=\"width: 80px; height: 96px; background: url({})\"></div>{}",
        squares(),
        boxed((10, 6), "background: #fff; border-radius: 50%", "")
    );
    let grid = page(&html);
    assert_eq!(grid.background(0, 0), RED);
    assert_eq!(grid.background(9, 0), [0, 255, 0]);
    assert_eq!(grid.background(5, 3), WHITE);
    // The same goes for elements that are see-through.
    let html = boxed(
        (10, 6),
        "background: #f00; border-radius: 50%; opacity: 0.5",
        "",
    );
    let grid = page(&html);
    assert_eq!(grid.background(0, 0), WHITE);
    assert_eq!(grid.background(5, 3), [255, 128, 128]);
}

#[test]
fn pictures_have_round_corners() {
    let squares = squares();
    let image = |style: &str| {
        format!(
            "<img src=\"{squares}\" style='display: block; width: 80px; height: 96px; {style}'>"
        )
    };
    let is_round = |grid: &Grid| {
        assert_eq!(grid.background(0, 0), WHITE);
        assert_eq!(grid.background(9, 5), WHITE);
        assert_eq!(grid.background(4, 0), RED);
        assert_eq!(grid.background(9, 3), [255, 255, 0]);
    };
    is_round(&page(&image("border-radius: 50%")));
    is_round(&page(&boxed(
        (10, 6),
        &format!("background: url({squares}); border-radius: 50%"),
        "",
    )));
    // Links to them end there too.
    let grid = page(&format!("<a href=x>{}</a>", image("border-radius: 50%")));
    let actions = [0, 1, 2, 5].map(|col| grid.action_at(0, col).is_some());
    assert_eq!(actions, [false, true, true, true]);

    // A cell at the edge can have two colors of the picture itself.
    let stripes = picture(
        "viewBox='0 0 80 96' width='80' height='96'",
        "<path d='M0 0h80v96h-80z' fill='#f00'/><path d='M4 0h4v96h-4z' fill='#00f'/>",
    );
    let grid = page(&boxed(
        (10, 6),
        &format!("background: url({stripes}); border-radius: 8px"),
        "",
    ));
    assert_eq!(grid.colors(0, 1), [[255, 0, 0], [0, 0, 255]]);
    let [_, right] = grid.colors(0, 0);
    assert!(right[2] == 255 && right[0] < 80, "{right:?}");
    // They are only cut off once.
    assert_eq!(
        page(&image("border-radius: 50%; overflow: hidden")).to_ansi(),
        page(&image("border-radius: 50%; overflow: visible")).to_ansi()
    );

    // What is around a picture has larger corners than the picture itself.
    let framed = |radius: &str| {
        let style = format!("border: 16px solid; background: #00f; border-radius: {radius}");
        page(&image(&format!("box-sizing: content-box; {style}")))
    };
    let row = |grid: &Grid| {
        (2..12)
            .map(|col| !grid.is_empty(col, 1))
            .collect::<Vec<_>>()
    };
    let small = page(&image("border-radius: 16px"));
    let expected: Vec<_> = (0..10).map(|col| !small.is_empty(col, 0)).collect();
    assert_eq!(row(&framed("32px")), expected);
    assert_ne!(row(&framed("32px")), row(&framed("64px 64px / 32px")));
    assert_ne!(row(&framed("32px")), row(&framed("32px 32px / 64px")));
    let grid = page(&image(
        "box-sizing: content-box; border: 16px solid; background: #00f; border-radius: 16px",
    ));
    assert_eq!(edges(&grid, 14, 1), ["+############+"]);
    assert_eq!(grid.background(2, 1), RED);
    assert!(grid.is_empty(2, 1));
    let grid = page(&image(
        "box-sizing: content-box; padding: 16px; background: #00f; border-radius: 50%",
    ));
    assert_eq!(grid.background(0, 0), WHITE);
    assert_eq!(grid.background(2, 1), [0, 0, 255]);
    assert_eq!(grid.background(7, 1), [0, 255, 0]);
}

#[test]
fn boxes_cut_off_the_corners_of_what_is_in_them() {
    let image = format!(
        "<img src=\"{}\" style='display: block; width: 80px; height: 48px'>",
        squares()
    );
    let page = |style: &str, inside: &str| page(&boxed((10, 6), style, inside));
    for overflow in ["hidden", "auto", "clip"] {
        let grid = page(
            &format!("border-radius: 16px; overflow: {overflow}"),
            &image,
        );
        assert!(!grid.is_empty(0, 0), "{overflow}");
        assert!(!grid.is_empty(9, 0), "{overflow}");
        // The box goes on below the picture.
        assert!(grid.is_empty(0, 2), "{overflow}");
        assert_eq!(grid.background(0, 2), [0, 0, 255], "{overflow}");
    }
    let grid = page("border-radius: 16px", &image);
    assert!(grid.is_empty(0, 0));
    assert_eq!(grid.background(0, 0), RED);
    // Such as the number of new messages at the corner of a photo.
    let badge = "<b style='position: absolute; right: -8px; top: 0; color: #fff; \
        background: #00f; width: 16px; height: 16px'>7</b>";
    let grid = page("background: #f00; border-radius: 50%", badge);
    assert_eq!(grid.text_in(0, 9..11), "7 ");
    assert_eq!(grid.background(10, 0), [0, 0, 255]);
}

#[test]
fn texts_in_corners_stay_whole() {
    for (style, text) in [
        ("", "0123456789"),
        ("overflow: hidden", "0123456789"),
        ("overflow: hidden", "中文中文中"),
        ("", "中文中文中"),
    ] {
        let style = format!("background: #00f; color: #fff; border-radius: 8px; {style}");
        let grid = page(&boxed((10, 1), &style, text));
        assert_eq!(grid.text_in(0, 0..10), text);
        for col in 0..10 {
            assert_eq!(grid.background(col, 0), [0, 0, 255], "{style} {col}");
        }
    }
    let style = "background: #00f; color: #fff; border-radius: 99px; overflow: hidden";
    let grid = page(&boxed((10, 2), style, "0123456789"));
    for col in 0..10 {
        assert_eq!(grid.colors(col, 0), [WHITE, [0, 0, 255]], "{col}");
    }
    // Buttons are often as high as their text.
    let grid = page(&boxed(
        (6, 1),
        "background: #00f; color: #fff; border-radius: 99px; text-align: center",
        "OK",
    ));
    assert_eq!(grid.text_in(0, 2..4), "OK");
    assert_eq!(edges(&grid, 2, 1), ["+#"]);
    assert_eq!(grid.background(0, 0), [0, 0, 255]);
}

#[test]
fn controls_have_round_corners() {
    let html = "<button style='width: 80px; height: 32px; border: 0; padding: 0; background: #00f; \
        border-radius: 16px'>Go</button>";
    let grid = page(html);
    assert_eq!(edges(&grid, 1, 2), ["+", "+"]);
    // Fields have a color of their own.
    let field = |radius: &str| {
        let html = format!(
            "<input style='width: 80px; height: 32px; border: 0; border-radius: {radius}'>"
        );
        edges(&page(&html), 10, 2)
    };
    assert_eq!(field("16px"), ["+########+", "+########+"]);
    assert_eq!(field("0"), ["##########", "##########"]);
    // They still hide what is behind them.
    let html = "<p style='margin: 0'>0123456789 012345</p>\
        <input value=ab style='position: absolute; top: 0; left: 0; width: 80px; height: 16px; \
        padding: 0; border: 0; background: none'>";
    assert_eq!(page(html).to_text().trim(), "ab         012345");
    // Something round without a text still gets its name.
    let html = "<a href=x aria-label=Search style='display: block; width: 64px; height: 48px; \
        background: #ff0; border-radius: 50%'></a>";
    let grid = page(html);
    assert_eq!(grid.text_in(1, 1..7), "Search");
    assert_eq!(edges(&grid, 1, 1), ["+"]);
}

#[test]
fn text_dumps_have_no_corners() {
    let html = boxed((10, 6), "background: #f00; border-radius: 50%", "");
    let manner = page::Manner {
        has_backdrops: false,
        ..manner(40)
    };
    let grid = load_as(&html, manner).painting.grid;
    assert_eq!(grid.to_text().trim(), "");
}
