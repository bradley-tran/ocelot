//! Elements of which a mask only leaves a part.

use super::backdrops::{SQUARES, picture};
use super::*;
use crate::colors::is_readable;
use crate::grid::Rgb;

const WHITE: Rgb = [255; 3];

fn page(html: &str) -> Grid {
    load(&format!("<body style='margin: 0'>{html}"), 40)
        .painting
        .grid
}

/// A box of 10 columns and 6 rows in the corner of the page.
fn cover(style: &str, inside: &str) -> String {
    format!(
        "<div style=\"position: absolute; top: 0; left: 0; width: 80px; height: 96px; {style}\">\
        {inside}</div>"
    )
}

/// The left half of a picture that fills its place.
fn half() -> String {
    picture(
        "viewBox='0 0 20 20' preserveAspectRatio='none'",
        "<path d='M0 0h10v20h-10z'/>",
    )
}

#[track_caller]
fn is_near(color: Rgb, expected: Rgb) {
    let mut parts = color.iter().zip(expected);
    let is_near = parts.all(|(a, b)| a.abs_diff(b) <= 2);
    assert!(is_near, "{color:?} instead of {expected:?}");
}

/// How much is left of a black box in some cells, in percent.
fn left_of(style: &str, places: &[(i64, i64)]) -> Vec<i32> {
    let grid = page(&cover(&format!("background: #000; {style}"), ""));
    let shade = |(col, row): &(i64, i64)| i32::from(grid.background(*col, *row)[0]);
    let shares = places
        .iter()
        .map(|it| ((255 - shade(it)) * 100 + 127) / 255);
    shares.collect()
}

#[test]
fn colors_can_have_a_shape() {
    let half = half();
    let grid = page(&cover(
        &format!("background: #f00; mask: url({half}) 0 0 / 100% 100%"),
        "",
    ));
    for row in 0..6 {
        assert_eq!(grid.background(4, row), [255, 0, 0]);
        assert_eq!(grid.background(5, row), WHITE);
    }
    // It can end within a cell.
    let grid = page(&cover(
        &format!("background: #f00; mask: url({half}) 0 0 / 72px 100% no-repeat"),
        "",
    ));
    assert_eq!(grid.text_in(0, 0..6), "    \u{258c} ");
    assert_eq!(grid.colors(4, 0), [[255, 0, 0], WHITE]);
    // All that is in the element has this shape, whatever it consists of.
    let squares = picture(
        "width='80' height='96' preserveAspectRatio='none' viewBox='0 0 64 64'",
        SQUARES,
    );
    let mask = format!("mask: url({half}) 0 0 / 100% 100%");
    for (style, inside) in [
        (format!("background: url({squares})"), String::new()),
        (
            String::new(),
            format!("<img src=\"{squares}\" style='display: block'>"),
        ),
    ] {
        let grid = page(&cover(&format!("{style}; {mask}"), &inside));
        assert_eq!(grid.background(0, 0), [255, 0, 0]);
        assert_eq!(grid.background(4, 5), [0, 0, 255]);
        assert_eq!(grid.background(5, 5), WHITE);
    }
    let html = format!("<img src=\"{squares}\" style=\"display: block; {mask}\">");
    assert_eq!(page(&html).background(4, 0), [255, 0, 0]);
    assert_eq!(page(&html).background(5, 0), WHITE);
    // What is behind it can be seen where it has nothing.
    let html = format!(
        "<div style=\"height: 96px; background: url({squares}) no-repeat\">below</div>{}",
        cover(&format!("background: #fff; {mask}"), "")
    );
    let grid = page(&html);
    assert_eq!(grid.background(4, 5), WHITE);
    assert_eq!(grid.background(5, 5), [255, 255, 0]);
    assert!(!grid.to_text().contains("below"), "{}", grid.to_text());
    // The same goes for what one can do there, if there is more to see of it.
    let html = format!(
        "<a href=x><img src=\"{squares}\" style='display: block'></a>{}",
        cover(
            &format!("background: #fff; mask: url({half}) 0 0 / 72px 100% no-repeat"),
            ""
        )
    );
    let grid = page(&html);
    assert_eq!(grid.text_in(0, 0..6), "    \u{258c} ");
    let actions = [0, 4, 5].map(|col| grid.action_at(0, col).is_some());
    assert_eq!(actions, [false, true, true]);
    assert_eq!(grid.images_in(0..1)[0].col, 4);
}

#[test]
fn masks_go_where_the_page_wants_them() {
    let half = half();
    let across = [(0, 0), (4, 0), (5, 0), (9, 0)];
    let image = |rest: &str| left_of(&format!("mask: url({half}) {rest}"), &across);
    assert_eq!(image("0 0 / 40px 100%"), [100, 0, 100, 0]);
    assert_eq!(image("0 0 / 80px 100% no-repeat"), [100, 100, 0, 0]);
    assert_eq!(image("40px 0 / 80px 100% no-repeat"), [0, 0, 100, 100]);
    let solid = "linear-gradient(#000, #000)";
    let places = [(0, 0), (4, 0), (5, 2), (9, 5)];
    let image = |rest: &str| left_of(&format!("box-sizing: border-box; {rest}"), &places);
    assert_eq!(image(&format!("mask: {solid}")), [100; 4]);
    assert_eq!(
        image(&format!(
            "padding: 32px 0 0 40px; mask: {solid} content-box"
        )),
        [0, 0, 100, 100]
    );
    assert_eq!(
        image(&format!(
            "padding: 32px 0 0 40px; mask: {solid} 0 0 / 24px 32px no-repeat content-box border-box"
        )),
        [0, 0, 100, 0]
    );
    // It can end within a cell.
    let style = "box-sizing: border-box; padding: 0 0 0 36px; mask-image: linear-gradient(#000, #000); \
        mask-clip: content-box";
    assert_eq!(left_of(style, &[(3, 0), (4, 0), (5, 0)]), [0, 50, 100]);
    // The old name does the same.
    assert_eq!(
        image(&format!(
            "-webkit-mask-image: {solid}; -webkit-mask-size: 40px 16px; -webkit-mask-repeat: no-repeat"
        )),
        [100, 100, 0, 0]
    );
}

#[test]
fn masks_can_consist_of_several_parts() {
    // The upper one covers the left 6 columns, the lower one the right 6.
    let both = |composite: &str| {
        let style = format!(
            "mask-image: linear-gradient(#000, #000), linear-gradient(rgb(0 0 0 / .5), rgb(0 0 0 / .5)); \
            mask-size: 48px 100%; mask-position: 0 0, 100% 0; mask-repeat: no-repeat; {composite}"
        );
        left_of(&style, &[(0, 0), (5, 0), (9, 0)])
    };
    for (names, expected) in [
        (["add", "source-over"], [100, 100, 50]),
        (["subtract", "source-out"], [100, 50, 0]),
        (["intersect", "source-in"], [0, 50, 0]),
        (["exclude", "xor"], [100, 50, 50]),
    ] {
        assert_eq!(both(&format!("mask-composite: {}", names[0])), expected);
        let old = format!("-webkit-mask-composite: {}", names[1]);
        assert_eq!(both(&old), expected, "{old}");
    }
    assert_eq!(both(""), [100, 100, 50]);
    // Only one of them has to be large enough.
    let (dot, half) = (
        picture("width='8' height='16'", "<path d='M0 0h8v16h-8z'/>"),
        half(),
    );
    let style = |images: &str| {
        format!("mask-image: {images}; mask-repeat: no-repeat; mask-size: 100% 100%, auto")
    };
    let two = style(&format!("url({half}), url({dot})"));
    assert_eq!(left_of(&two, &[(0, 0), (4, 5), (5, 5)]), [100, 100, 0]);
    // One that is not there hides everything.
    let nothing = "mask-image: linear-gradient(#000, #000), none; mask-composite: intersect, add";
    assert_eq!(left_of(nothing, &[(0, 0)]), [0]);
    let nothing = nothing.replace("intersect", "add");
    assert_eq!(left_of(&nothing, &[(0, 0)]), [100]);
    // Pages make thin borders like this, which would not be drawn otherwise either.
    let html = format!(
        "<p style='margin: 0'>words in a card</p>{}",
        cover(
            "box-sizing: border-box; padding: 1px; background: #f00; mask: linear-gradient(#fff 0 0) \
            content-box, linear-gradient(#fff 0 0); mask-composite: exclude",
            ""
        )
    );
    assert_eq!(page(&html).to_text().trim(), "words in a card");
    assert_eq!(page(&html).background(0, 0), WHITE);
}

#[test]
fn masks_can_go_by_light() {
    let shades = picture(
        "viewBox='0 0 20 20' preserveAspectRatio='none'",
        "<path d='M0 0h10v20h-10z' fill='#fff'/><path d='M10 0h10v20h-10z' fill='#0f0'/>",
    );
    let places = [(0, 0), (9, 0)];
    let mask = |rest: &str| left_of(&format!("mask: {rest}"), &places);
    assert_eq!(mask(&format!("url({shades}) 0 0 / 100% 100%")), [100, 100]);
    assert_eq!(
        mask(&format!("url({shades}) 0 0 / 100% 100% luminance")),
        [100, 71]
    );
    assert_eq!(mask("linear-gradient(#f00, #f00) luminance"), [21, 21]);
    assert_eq!(
        mask("linear-gradient(rgb(255 255 255 / .5), rgb(255 255 255 / .5)) luminance"),
        [50, 50]
    );
}

#[test]
fn elements_can_fade() {
    let places = [(0, 0), (0, 2), (9, 3), (0, 5)];
    let fades = left_of("mask-image: linear-gradient(#000, transparent)", &places);
    assert_eq!(fades, [92, 58, 42, 8]);
    let fades = left_of(
        "mask-image: linear-gradient(90deg, #000, transparent)",
        &places,
    );
    assert_eq!(fades, [95, 95, 5, 95]);
    let fades = left_of(
        "opacity: .5; mask-image: linear-gradient(#000, transparent)",
        &places,
    );
    assert_eq!(fades, [46, 29, 21, 4]);
    // Texts do so only as long as they can be read.
    let text = "<p style='margin: 0; line-height: 16px'>one<br>two<br>three<br>four<br>five<br>six";
    let style = "color: #000; mask-image: linear-gradient(#000, transparent)";
    let grid = page(&cover(style, text));
    let rows: Vec<_> = grid.to_text().lines().map(str::to_owned).collect();
    assert_eq!(rows, ["one", "two", "three", "four", "five", "six"]);
    let shades: Vec<_> = (0..6).map(|row| grid.colors(0, row)[0][0]).collect();
    assert!(
        shades.is_sorted() && shades[0] < 30 && shades[5] > 100,
        "{shades:?}"
    );
    assert!((0..6).all(|row| is_readable(grid.colors(0, row)[0], WHITE)));
    // One that is hidden completely waits for a script. Its words are shown in any case.
    for style in [
        "mask-size: 0 100%",
        "mask-position: 0 200px; mask-repeat: no-repeat",
    ] {
        let style = format!("background: #ff0; mask-image: linear-gradient(#000, #000); {style}");
        let grid = page(&cover(&style, "word"));
        assert!(grid.to_text().starts_with("word"));
        assert_eq!(grid.colors(0, 0), [[0; 3], WHITE]);
    }
}

#[test]
fn empty_things_that_fade_leave_the_text_behind_them() {
    let text =
        "<p style='margin: 0; line-height: 16px'>one<br>two<br>three<br>four<br>five<br>six</p>";
    let over = |style: &str, inside: &str| {
        let style = format!("mask-image: linear-gradient(transparent, #000 50%); {style}");
        page(&format!("{text}{}", cover(&style, inside)))
    };
    let rows = |grid: &Grid| {
        grid.to_text()
            .trim_end()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    for color in ["#fff", "#000", "#777"] {
        let grid = over(&format!("background: {color}"), "<b> </b>");
        assert_eq!(rows(&grid), ["one", "two", "three", "four", "five", "six"]);
        for row in 0..6 {
            let [text, under] = grid.colors(0, row);
            assert!(is_readable(text, under), "{color}: {text:?} on {under:?}");
        }
    }
    // Others hide it as soon as one can see more of them than of what is behind them.
    let squares = picture("width='80' height='96'", SQUARES);
    let image = format!("<img src=\"{squares}\" style='display: block'>");
    let photo = format!("background: url({squares})");
    for grid in [over("background: #fff", &image), over(&photo, "")] {
        assert_eq!(grid.text_in(0, 0..3), "one");
        assert!(!grid.to_text().contains("four"), "{}", grid.to_text());
    }
    let grid = over("background: #fff", "<p style='margin: 64px 0 0'>new");
    assert_eq!(rows(&grid), ["one", "two", "", "", "new"]);
}

#[test]
fn small_icons_are_left_out() {
    let half = half();
    let icon = |style: &str| {
        format!(
            "<i style=\"display: block; background: #000; mask: url({half}) 0 0 / contain no-repeat; {style}\"></i>"
        )
    };
    let is_drawn = |html: &str| {
        let grid = page(html);
        (0..20).any(|col| grid.background(col, 0) != WHITE || !grid.is_empty(col, 0))
    };
    assert!(!is_drawn(&icon("width: 24px; height: 24px")));
    assert!(!is_drawn(&icon("width: 160px; height: 32px")));
    assert!(!is_drawn(&icon(
        "width: 160px; height: 32px; mask-size: 100% 100%"
    )));
    assert!(is_drawn(&icon("width: 48px; height: 48px")));
    // Neither does a large box with a small icon in it have a color.
    let small = "width: 160px; height: 96px; mask-size: 24px 24px";
    assert!(!is_drawn(&icon(small)));
    assert!(!is_drawn(&icon(
        "width: 24px; height: 96px; mask: linear-gradient(#000, transparent)"
    )));
    assert!(is_drawn(&icon(
        "width: 160px; height: 16px; mask: linear-gradient(#000, transparent)"
    )));
    // Something is wrong with these.
    for mask in [
        "url(gone.svg)",
        "url(gone.svg), linear-gradient(#000, #000)",
    ] {
        let html = cover(&format!("background: #000; mask: {mask}"), "word");
        let grid = page(&html);
        assert_eq!(grid.colors(0, 0), [[0; 3], WHITE], "{mask}");
        assert!(grid.to_text().starts_with("word"));
    }
    // Without colors, a shape would only be in the way.
    let html = icon("width: 160px; height: 160px; mask-size: 90px 100%");
    assert!(page(&html).to_text().contains('\u{258c}'));
    let plain = page::Manner {
        has_backdrops: false,
        ..manner(40)
    };
    assert_eq!(load_as(&html, plain).painting.grid.to_text().trim(), "");
}

#[test]
fn many_masks_do_not_take_much_memory() {
    let html = |height: usize| {
        format!(
            "<div style=\"height: {height}px; background: #000; mask: url({}) 0 0 / 100% 100%\"></div>",
            half()
        )
    };
    let grid = load(&[html(32000), html(640), html(160)].concat(), 120);
    let grid = grid.painting.grid;
    // The first one is too large for a share in each cell, and then there is room for the others.
    is_near(grid.background(0, 500), [128; 3]);
    is_near(grid.background(119, 500), [128; 3]);
    for row in [2001, 2045] {
        assert_eq!(grid.background(0, row), [0; 3]);
        assert_eq!(grid.background(119, row), WHITE);
    }
    // Together, many of them are too large as well.
    let grid = load(&[html(16000), html(16000)].concat(), 120);
    let grid = grid.painting.grid;
    assert_eq!(grid.background(119, 500), WHITE);
    is_near(grid.background(0, 1500), [128; 3]);
    // Those of a single color hide nothing, and leave all the room to others.
    let solid = "<div style='height: 26400px; background: #000; \
        mask-image: -webkit-radial-gradient(#fff, #000)'></div>";
    let grid = load(&[solid, &html(640)].concat(), 120).painting.grid;
    assert_eq!(grid.background(119, 1600), [0; 3]);
    assert_eq!(grid.background(0, 1660), [0; 3]);
    assert_eq!(grid.background(119, 1660), WHITE);
}

#[test]
fn names_say_more_than_small_shapes() {
    let triangle = picture(
        "viewBox='0 0 20 20' preserveAspectRatio='none'",
        "<path d='M10 0l10 20h-20z'/>",
    );
    let link = |height: usize| {
        format!(
            "<a href=x aria-label='Our shop' style=\"display: block; width: 96px; height: {height}px; \
            background: #000; mask: url({triangle}) 0 0 / 100% 100%\"></a>"
        )
    };
    let page = |html: &str| page(&format!("<div style='background: #ff0'>{html}</div>"));
    let grid = page(&link(48));
    assert!(grid.to_text().contains("Our shop"), "{}", grid.to_text());
    for (col, row) in (0..3).flat_map(|row| (0..12).map(move |col| (col, row))) {
        assert_eq!(grid.background(col, row), [255, 255, 0], "{col} {row}");
    }
    // It does not matter if the shape fades.
    let grid = page(&format!(
        "<div style='opacity: .5; background: #f00'>{}</div>",
        link(48)
    ));
    assert!(grid.to_text().contains("Our shop"));
    is_near(grid.background(0, 0), [255, 128, 0]);
    // The place that a small picture leaves fades like everything around it.
    let circle = picture("width='96' height='48'", "<circle cx='48' cy='24' r='20'/>");
    let link_with = |style: &str| {
        format!(
            "<div style=\"width: 96px; background: #f00; mask-image: linear-gradient(90deg, #000, transparent); \
            {style}\"><a href=x aria-label='Our shop' style=\"display: block; height: 48px; {style}; background: \
            url({circle})\"></a></div>"
        )
    };
    for style in ["", "opacity: .5"] {
        let named = page(&link_with(style));
        assert!(named.to_text().contains("Our shop"), "{}", named.to_text());
        let plain = page(&link_with(style).replace("url(", "none, url(broken"));
        for col in 0..12 {
            is_near(named.background(col, 1), plain.background(col, 1));
        }
    }
    // Large shapes speak for themselves.
    assert!(!page(&link(64)).to_text().contains("Our shop"));
    let grid = page(&link(80));
    assert!(!grid.to_text().contains("Our shop"));
    assert_eq!(grid.background(6, 4), [0; 3]);
    // Texts keep their color in front of a large shape, which makes room for them.
    let html = format!(
        "{}<p style='position: absolute; top: 48px; left: 0; margin: 0; color: #555'>twelve chars",
        link(80)
    );
    let grid = page(&html);
    assert_eq!(grid.text_in(3, 0..12), "twelve chars");
    for col in 0..12 {
        let [text, under] = grid.colors(col, 3);
        assert_eq!(text, [0x55; 3], "{col}");
        assert!(is_readable(text, under), "{col}: {under:?}");
    }
}

#[test]
fn stars_of_ratings_keep_their_shape() {
    let half = half();
    // The stars that are full are cut out of a color, and the others are a picture that is repeated beside them.
    let stars = |rating: u32, more: &str| {
        let html = format!(
            "<style>div {{ position: relative; width: 120px; height: 24px; overflow: hidden }}
             i {{ position: absolute; top: 0; left: 0; height: 100% }}
             .full {{ width: {rating}%; background: #000; mask: url({half}) 0 0 / 24px 24px repeat-x }}
             .rest {{ width: 100%; background: url({half}) 0 0 / 24px 24px repeat-x;
                      clip-path: inset(0 0 0 {rating}%) }}
             {more}</style><div><i class=rest></i><i class=full></i></div>"
        );
        let sharp = page::Manner {
            density: Some(2.0),
            ..manner(40)
        };
        let page = load_as(&html, sharp);
        assert!(page.painting.is_valid());
        let places = page.painting.prints.iter();
        let mut places: Vec<_> = places.map(|it| (it.corner.0, it.size.0)).collect();
        places.sort();
        places
    };
    assert_eq!(stars(40, ""), [(0, 6), (6, 9)]);
    assert_eq!(stars(70, ""), [(0, 11), (11, 4)]);
    assert_eq!(stars(100, ""), [(0, 15)]);
    assert_eq!(stars(10, ""), [(0, 2), (2, 13)]);
    assert_eq!(stars(85, ""), [(0, 13), (13, 2)]);
    // These are patterns.
    for more in [
        "div { width: 640px } .rest { clip-path: none }",
        "i { background-size: 4px 4px !important }",
    ] {
        assert_eq!(stars(0, &format!("{more} .full {{ display: none }}")), []);
    }
}
