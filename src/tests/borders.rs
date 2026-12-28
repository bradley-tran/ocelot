//! Borders that consist of a picture or a color gradient.

use super::backdrops::picture;
use super::*;
use crate::grid::Rgb;

const WHITE: Rgb = [255; 3];

fn page(html: &str) -> Grid {
    load(html, 40).painting.grid
}

/// A box with room for 10 columns and 4 rows in a border that is 2 columns and 1 row wide.
fn framed(style: &str) -> Grid {
    page(&format!(
        "<div style=\"width: 80px; height: 64px; border: solid; border-width: 16px; {style}\">text</div>"
    ))
}

/// The colors of the cells of a row as letters, or a question mark for others.
fn row(grid: &Grid, row: i64, cols: i64) -> String {
    let look = |col| match grid.background(col, row) {
        _ if !grid.is_empty(col, row) && !grid.has_text(col, row) => '?',
        [255, 0, 0] => 'r',
        [0, 255, 0] => 'g',
        [0, 0, 255] => 'b',
        [255, 255, 0] => 'y',
        [0, 0, 0] => 'k',
        WHITE => '.',
        _ => '?',
    };
    (0..cols).map(look).collect()
}

/// A picture of 3 by 3 squares: red in the corners, green at the top and bottom, blue at the sides and yellow in
/// the middle.
fn tiles() -> String {
    picture(
        "width='48' height='48'",
        "<path d='M0 0h48v48h-48z' fill='#f00'/><path d='M16 0h16v48h-16z' fill='#0f0'/>\
        <path d='M0 16h48v16h-48z' fill='#00f'/><path d='M16 16h16v16h-16z' fill='#ff0'/>",
    )
}

#[test]
fn pictures_are_cut_into_borders() {
    let tiles = tiles();
    let rows = |style: &str| {
        let grid = framed(style);
        assert_eq!(grid.text_in(1, 2..6), "text");
        [0, 1, 4, 5].map(|it| row(&grid, it, 15))
    };
    let frame = [
        "rrggggggggggrr.",
        "bb..........bb.",
        "bb..........bb.",
        "rrggggggggggrr.",
    ];
    assert_eq!(rows(&format!("border-image: url({tiles}) 16")), frame);
    assert_eq!(rows(&format!("border-image: url({tiles}) 33.4%")), frame);
    assert_eq!(rows(&format!("border-image: url({tiles}) 16 round")), frame);
    // The middle is only shown if the page asks for it.
    let filled = [
        "rrggggggggggrr.",
        "bbyyyyyyyyyybb.",
        "bbyyyyyyyyyybb.",
        "rrggggggggggrr.",
    ];
    assert_eq!(rows(&format!("border-image: url({tiles}) 16 fill")), filled);
    // It can be larger or smaller than the room that the box has for it.
    assert_eq!(
        rows(&format!("border-image: url({tiles}) 16 / 16px 40px")),
        [
            "rrrrrggggrrrrr.",
            "bbbbb....bbbbb.",
            "bbbbb....bbbbb.",
            "rrrrrggggrrrrr."
        ]
    );
    let auto = format!("border-width: 32px; border-image: url({tiles}) 16 / auto");
    let grid = framed(&auto);
    assert_eq!(row(&grid, 0, 18), "rrggggggggggggggrr");
    // Whole copies of it keep the same distance from each other.
    let grid = framed(&format!(
        "width: 88px; border-image: url({}) 16 space",
        picture(
            "width='64' height='48'",
            "<path d='M0 0h64v48h-64z' fill='#f00'/><path d='M16 0h32v48h-32z' fill='#0f0'/>"
        )
    ));
    assert_eq!(row(&grid, 0, 15), "rr.gggg.gggg.rr");
    // Something else is there until it has arrived, and where there is none.
    assert_eq!(
        row(&framed("border-image: url(missing.png) 16"), 0, 14),
        ".".repeat(14)
    );
}

#[test]
fn gradients_can_be_borders() {
    let line = "linear-gradient(90deg, #f00 50%, #00f 50%)";
    let grid = framed(&format!("border-image: {line} 16"));
    assert_eq!(row(&grid, 0, 15), "rrrrrrrbbbbbbb.");
    assert_eq!(row(&grid, 2, 15), "rr..........bb.");
    // One side is often enough.
    let grid = framed(&format!(
        "border-width: 0 0 0 8px; border-image: {line} 1; height: 48px"
    ));
    assert_eq!(row(&grid, 0, 5), "r....");
    assert_eq!(grid.text_in(0, 1..5), "text");
    assert_eq!(row(&grid, 3, 5), ".....");
    // A thin one would only be there at the sides.
    let grid = framed(&format!("border-width: 6px; border-image: {line} 6"));
    assert!((0..6).all(|it| row(&grid, it, 14).contains("............")));
    assert!((0..4).all(|it| grid.is_empty(0, it)));
    // It is not cut off by round corners.
    let grid = framed(&format!("border-radius: 50%; border-image: {line} 16"));
    assert_eq!(row(&grid, 0, 15), "rrrrrrrbbbbbbb.");
}

#[test]
fn texts_beside_borders_have_the_color_of_the_box() {
    // Here, the border ends within a cell.
    let line = "linear-gradient(#f00, #f00)";
    let html = format!(
        "<div style='width: 80px; background: #ff0; border-left: 12px solid; border-image: {line} 1'>\
        <div style='margin-left: -4px'>text</div></div>"
    );
    let grid = page(&html);
    assert_eq!(grid.text_in(0, 1..5), "text");
    assert_eq!(row(&grid, 0, 5), "ryyyy");
}

#[test]
fn colors_can_be_wider_than_their_box() {
    // Many pages do this instead of adding another box.
    let grid = page(
        "<div style='width: 80px; margin: 16px auto; padding: 16px 0; color: #fff; \
        border-image: conic-gradient(#00f 0 0) fill 0//0 100vw'>text</div>",
    );
    assert_eq!(row(&grid, 0, 40), ".".repeat(40));
    for index in 1..4 {
        assert_eq!(row(&grid, index, 40), "b".repeat(40), "{index}");
    }
    assert_eq!(grid.text_in(2, 15..19), "text");
    assert_eq!(grid.colors(15, 2), [WHITE, [0, 0, 255]]);
    assert_eq!(row(&grid, 4, 40), ".".repeat(40));
    // Something around it can keep it inside.
    let grid = page(
        "<div style='width: 160px; overflow: hidden'><div style='width: 80px; height: 16px; \
        border-image: linear-gradient(#00f, #00f) fill 0//0 100vw'></div></div>",
    );
    assert_eq!(
        row(&grid, 0, 40),
        format!("{}{}", "b".repeat(20), ".".repeat(20))
    );
}

#[test]
fn text_dumps_have_no_border_images() {
    let html = format!(
        "<div style=\"width: 80px; border: 12px solid; border-image: url({}) 16\">text</div>",
        tiles()
    );
    let manner = page::Manner {
        has_backdrops: false,
        ..manner(40)
    };
    let grid = load_as(&html, manner).painting.grid;
    assert_eq!(grid.to_text().trim(), "text");
}

/// A picture for borders whose sides are green and then yellow, in parts that are `half` pixels wide.
fn stripes(half: usize) -> String {
    let (end, width) = (16 + half, 32 + 2 * half);
    picture(
        &format!("width='{width}' height='48'"),
        &format!(
            "<path d='M0 0h{width}v48h-{width}z' fill='#f00'/>\
            <path d='M16 0h{half}v48h-{half}z' fill='#0f0'/>\
            <path d='M{end} 0h{half}v48h-{half}z' fill='#ff0'/>"
        ),
    )
}

#[test]
fn sides_are_repeated_as_the_page_says() {
    let top = |style: &str| row(&framed(style), 0, 22);
    let image = |half: usize, rest: &str| format!("border-image: url({}) 16 {rest}", stripes(half));
    let line = |middle: &str| format!("{:.<22}", format!("rr{middle}rr"));
    // The middle one is in the middle.
    assert_eq!(top(&image(16, "repeat")), line("gyyggyyggy"));
    assert_eq!(top(&image(16, "repeat stretch")), line("gyyggyyggy"));
    assert_eq!(top(&image(16, "stretch repeat")), line("gggggyyyyy"));
    // They change their size so that they fit.
    let round = format!("width: 96px; {}", image(20, "round"));
    assert_eq!(top(&round), line("gggyyygggyyy"));
    // There may be no room for a single one.
    let space = format!("width: 24px; {}", image(16, "space"));
    assert_eq!(top(&space), line("..."));
    // Twice as high is twice as wide.
    let large = format!("width: 128px; border-width: 32px; {}", image(16, "round"));
    assert_eq!(row(&framed(&large), 0, 24), "rrrrggggyyyyggggyyyyrrrr");
    let filled = format!(
        "width: 128px; border-width: 32px; {}",
        image(16, "fill round")
    );
    assert_eq!(row(&framed(&filled), 3, 20)[4..], *"ggggyyyyggggyyyy");
    // Corners are never repeated.
    let wide = format!(
        "border-width: 16px 64px; border-image: url({}) 16 32 repeat",
        stripes(16)
    );
    assert_eq!(row(&framed(&wide), 0, 26), "rrrrgggg..........yyyyrrrr");
    // The same goes from top to bottom.
    let bands = picture(
        "width='48' height='64'",
        "<path d='M0 0h48v64h-48z' fill='#f00'/><path d='M0 16h48v16h-48z' fill='#0f0'/>\
        <path d='M0 32h48v16h-48z' fill='#ff0'/>",
    );
    let grid = framed(&format!(
        "height: 128px; border-width: 32px; border-image: url({bands}) 16 round"
    ));
    let left: Vec<_> = (0..12).map(|it| row(&grid, it, 1)).collect();
    assert_eq!(left.concat(), "rrggyyggyyrr");
    // Small ones can still be told apart.
    let grid = framed(&format!("width: 72px; {}", image(12, "repeat")));
    assert_eq!(row(&grid, 0, 13), "rrg?yg?yg?yrr");
    // Tiny ones become a single color.
    let grid = framed(&image(4, "round"));
    assert!((2..12).all(|col| grid.is_empty(col, 0)));
    let [red, green, blue] = grid.background(6, 0);
    assert!((110..145).contains(&red) && green == 255 && blue == 0);
}

#[test]
fn borders_have_the_size_that_the_page_wants() {
    let tiles = tiles();
    // Numbers count the width of the border.
    let grid = framed(&format!(
        "position: absolute; left: 32px; top: 16px; border-image: url({tiles}) 16 / 1 / 1"
    ));
    assert_eq!(row(&grid, 0, 20), "..rrggggggggggggggrr");
    assert_eq!(row(&grid, 1, 20), "..bb..............bb");
    // Those that are too large for the box all get smaller.
    let grid = framed(&format!("border-image: url({tiles}) 16 / 80px"));
    for index in [0, 2, 3, 5] {
        assert_eq!(row(&grid, index, 15), "rrrrrrggrrrrrr.", "{index}");
    }
    // Without a natural size, there is only that of the border.
    let gradient = |width: &str| {
        framed(&format!(
            "border-image: linear-gradient(90deg, #f00 50%, #00f 50%) 8 {width}"
        ))
        .to_ansi()
    };
    assert_eq!(gradient("/ auto"), gradient(""));
    // The corners can have the whole picture.
    let whole = |slice: &str| framed(&format!("border-image: url({tiles}) {slice}"));
    let grid = whole("999");
    assert_eq!(grid.to_ansi(), whole("100%").to_ansi());
    assert_eq!(row(&grid, 0, 14)[2..12], *"..........");
    assert!(!grid.is_empty(0, 0));

    // One that is thin at the sides is not drawn, unless there is nothing at these sides anyway.
    let sides = |slice: &str| {
        framed(&format!(
            "border-width: 16px 3px; border-image: url({tiles}) {slice}"
        ))
    };
    assert_eq!(row(&sides("16"), 0, 11), "...........");
    assert_eq!(row(&sides("16 0"), 0, 11)[4..7], *"ggg");
}

#[test]
fn borders_can_end_within_a_cell() {
    let line = "linear-gradient(#f00, #f00)";
    let html = |style: &str| {
        format!("<div style='width: 60px; height: 32px; border: 0 solid; {style}'></div>")
    };
    let grid = page(&html(&format!(
        "border-right-width: 4px; border-image: {line} 1"
    )));
    assert_eq!(grid.text_in(0, 0..9), "       \u{2590} ");
    assert_eq!(grid.colors(7, 0), [[255, 0, 0], WHITE]);
    assert!(!grid.has_text(7, 0));
    // What fills the middle also fills the rest of such a cell.
    let half = "linear-gradient(90deg, #f00 12px, #ff0 12px)";
    let grid = page(&html(&format!(
        "width: 84px; border-left-width: 12px; border-image: {half} 0 0 0 12 fill"
    )));
    assert_eq!(grid.colors(1, 0), [[255, 0, 0], [255, 255, 0]]);
    // One that is almost see-through leaves the text behind it.
    let html = "<p style='margin: 0'>text behind</p><div style='position: absolute; top: 0; left: 0; \
        width: 64px; height: 16px; border: 16px solid; \
        border-image: linear-gradient(#f004, #f004) 16'></div>";
    let grid = page(html);
    assert_eq!(grid.text_in(0, 0..11), "text behind");
    assert_ne!(grid.background(0, 0), WHITE);
}
