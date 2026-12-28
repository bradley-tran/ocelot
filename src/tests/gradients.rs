//! The color gradients of pages are behind their content.

use super::*;

type Rgba = [f64; 4];

const RED: Rgba = [1.0, 0.0, 0.0, 1.0];
const LIME: Rgba = [0.0, 1.0, 0.0, 1.0];
const BLUE: Rgba = [0.0, 0.0, 1.0, 1.0];
const CLEAR: Rgba = [0.0; 4];
/// The size of the boxes in most tests, in pixels.
const SIZE: (f64, f64) = (160.0, 64.0);

/// The color at a place on the way through a gradient.
fn along(stops: &[(f64, Rgba)], place: f64) -> Rgba {
    let after = stops.iter().position(|(at, _)| *at > place);
    let Some(after) = after else {
        return stops[stops.len() - 1].1;
    };
    let Some(before) = after.checked_sub(1) else {
        return stops[0].1;
    };
    let [(start, first), (end, last)] = [stops[before], stops[after]];
    let part = (place - start) / (end - start);
    std::array::from_fn(|index| first[index] + (last[index] - first[index]) * part)
}

/// A page without margins that has a box with a background.
fn boxed(style: &str) -> String {
    let (width, height) = SIZE;
    format!(
        "<body style='margin: 0'><div style='width: {width}px; height: {height}px; {style}'></div>"
    )
}

/// Compares the cells of the box with the mean of its pixels in front of white.
#[track_caller]
fn check(style: &str, pixel: impl Fn(f64, f64) -> Rgba) {
    let grid = render(&boxed(style), 40);
    for row in 0..4 {
        for col in 0..20 {
            let mut sum = [0.0; 3];
            for (x, y) in (0..32).flat_map(|y| (0..32).map(move |x| (x, y))) {
                let x = (col * 8) as f64 + (f64::from(x) + 0.5) / 4.0;
                let y = (row * 16) as f64 + (f64::from(y) + 0.5) / 2.0;
                let [r, g, b, alpha] = pixel(x, y);
                for (sum, value) in sum.iter_mut().zip([r, g, b]) {
                    *sum += (value + 1.0 - alpha) * 255.0 / 1024.0;
                }
            }
            let [_, shown] = grid.colors(col, row);
            let is_near = |(shown, right): (u8, f64)| (f64::from(shown) - right).abs() < 5.0;
            assert!(
                shown.into_iter().zip(sum).all(is_near),
                "{style}: {shown:?} and not {sum:?} at {col}, {row}"
            );
        }
    }
    assert_eq!(grid.colors(20, 0)[1], [255; 3], "{style}");
}

#[test]
fn cells_have_the_mean_color_of_a_gradient() {
    let (width, height) = SIZE;
    let two = [(0.0, RED), (1.0, BLUE)];
    let linear = |css: &str, way: (f64, f64), stops: &[(f64, Rgba)]| {
        let length = (way.0 * width).abs() + (way.1 * height).abs();
        check(&format!("background: linear-gradient({css})"), |x, y| {
            let far = (x - width / 2.0) * way.0 + (y - height / 2.0) * way.1;
            along(stops, far / length + 0.5)
        });
    };
    linear("red, blue", (0.0, 1.0), &two);
    linear("to top, red, blue", (0.0, -1.0), &two);
    linear("90deg, red, blue", (1.0, 0.0), &two);
    linear("to left, red, blue", (-1.0, 0.0), &two);
    let (sin, cos) = 30_f64.to_radians().sin_cos();
    linear("30deg, red, blue", (sin, -cos), &two);
    let corner = width.hypot(height);
    linear(
        "to right bottom, red, blue",
        (height / corner, width / corner),
        &two,
    );
    linear(
        "to left top, red, blue",
        (-height / corner, -width / corner),
        &two,
    );
    linear("red, rgb(0 0 255 / 0)", (0.0, 1.0), &[two[0], (1.0, CLEAR)]);
    let three = [(0.0, RED), (0.5, LIME), (1.0, BLUE)];
    linear("90deg, red, lime, blue", (1.0, 0.0), &three);
    // Two colors can meet, and places can be missing or go back.
    let hard = [(0.25, RED), (0.25, LIME), (0.5, LIME), (1.0, BLUE)];
    linear("90deg, red 25%, lime 25% 50%, blue", (1.0, 0.0), &hard);
    linear("90deg, red 40px, lime 10px 80px, blue", (1.0, 0.0), &hard);
    let shared = [(0.2, RED), (0.4, LIME), (0.6, BLUE)];
    linear("90deg, red 20%, lime, blue 60%", (1.0, 0.0), &shared);
    // The color in the middle can be elsewhere.
    let bent: Vec<_> = (0..=100)
        .map(|part| {
            let part = f64::from(part) / 100.0;
            let blue = part.powf(0.5_f64.ln() / 0.25_f64.ln());
            (part, [1.0 - blue, 0.0, blue, 1.0])
        })
        .collect();
    linear("90deg, red, 25%, blue", (1.0, 0.0), &bent);
    linear("90deg, red, 0%, blue", (1.0, 0.0), &[(0.0, BLUE)]);
    linear("90deg, red, 100%, blue", (1.0, 0.0), &[(0.0, RED)]);
}

#[test]
fn older_notations_of_gradients_work() {
    let (width, height) = SIZE;
    let two = [(0.0, RED), (1.0, BLUE)];
    for css in [
        "-webkit-linear-gradient(left, red, blue)",
        "-webkit-linear-gradient(0deg, red, blue)",
        "-webkit-gradient(linear, left top, right top, from(red), to(blue))",
    ] {
        check(&format!("background: {css}"), |x, _| along(&two, x / width));
    }
    for css in ["top", "-90deg", "270deg"] {
        let css = format!("background: -webkit-linear-gradient({css}, red, blue)");
        check(&css, |_, y| along(&two, y / height));
    }
    check("background: -webkit-linear-gradient(red, blue)", |_, y| {
        along(&two, y / height)
    });
}

#[test]
fn round_gradients_are_drawn() {
    let two = [(0.0, RED), (1.0, BLUE)];
    let radial = |css: &str, center: (f64, f64), radii: (f64, f64)| {
        check(
            &format!("background: radial-gradient({css}, red, blue)"),
            |x, y| {
                let (x, y) = ((x - center.0) / radii.0, (y - center.1) / radii.1);
                along(&two, x.hypot(y))
            },
        );
    };
    let middle = (80.0, 32.0);
    let root = 2_f64.sqrt();
    radial("ellipse", middle, (80.0 * root, 32.0 * root));
    radial("circle", middle, (80_f64.hypot(32.0), 80_f64.hypot(32.0)));
    radial("closest-side", middle, middle);
    radial("circle closest-side", middle, (32.0, 32.0));
    let place = (40.0, 16.0);
    radial("circle farthest-side at 40px 25%", place, (120.0, 120.0));
    radial("farthest-side at 25% 25%", place, (120.0, 48.0));
    let near = 40_f64.hypot(16.0);
    radial("circle closest-corner at 40px 16px", place, (near, near));
    radial(
        "closest-corner at 40px 16px",
        place,
        (40.0 * root, 16.0 * root),
    );
    radial(
        "farthest-corner at 40px 16px",
        place,
        (120.0 * root, 48.0 * root),
    );
    radial("60px at 0 0", (0.0, 0.0), (60.0, 60.0));
    radial("60px 50% at 0 0", (0.0, 0.0), (60.0, 32.0));
    let conic = |css: &str, center: (f64, f64), start: f64| {
        let stops = [(0.0, RED), (0.5, BLUE), (1.0, RED)];
        check(&format!("background: conic-gradient({css})"), |x, y| {
            let turn = (x - center.0).atan2(center.1 - y) / std::f64::consts::TAU;
            along(&stops, (turn - start).rem_euclid(1.0))
        });
    };
    conic("red, blue, red", middle, 0.0);
    conic("from 90deg, red, blue 180deg, red", middle, 0.25);
    conic(
        "from -.25turn at 40px 25%, red, blue 50%, red",
        place,
        -0.25,
    );
}

#[test]
fn gradients_are_repeated() {
    let stripes = |place: f64| if place < 40.0 { RED } else { BLUE };
    let css = "background: repeating-linear-gradient(90deg, red 0 40px, blue 40px 80px)";
    check(css, |x, _| stripes(x % 80.0));
    let css = "background: repeating-linear-gradient(90deg, blue -40px 0, red 0 40px)";
    check(css, |x, _| stripes(x % 80.0));
    let css = "background: repeating-radial-gradient(circle at 0 0, red 0 40px, blue 40px 80px)";
    check(css, |x, y| stripes(x.hypot(y) % 80.0));
    let stops = [(0.0, RED), (40.0, BLUE)];
    let tile = |x: f64| along(&stops, x.rem_euclid(40.0));
    let sized = |css: &str| format!("background: linear-gradient(90deg, red, blue) {css}");
    check(&sized("0 0 / 40px"), |x, _| tile(x));
    check(&sized("16px 0 / 40px"), |x, _| tile(x - 16.0));
    check(&sized("right 0 / 25% 100%"), |x, _| tile(x));
    check(&sized("100% 0 / 40px 32px repeat-y"), |x, _| {
        if x < 120.0 { CLEAR } else { tile(x) }
    });
    check(&sized("center / 40px 32px no-repeat"), |x, y| {
        let is_inside = (60.0..100.0).contains(&x) && (16.0..48.0).contains(&y);
        if is_inside { tile(x - 60.0) } else { CLEAR }
    });
    // Three have room. The space is between them, or they get wider.
    check(&sized("0 0 / 48px space"), |x, _| match x % 56.0 {
        x if x < 48.0 => along(&[(0.0, RED), (48.0, BLUE)], x),
        _ => CLEAR,
    });
    check(&sized("0 0 / 48px round"), |x, _| {
        let width = SIZE.0 / 3.0;
        along(&[(0.0, RED), (width, BLUE)], x % width)
    });
    check(&sized("50% 0 / 100px space"), |x, _| match x - 30.0 {
        x if (0.0..100.0).contains(&x) => along(&[(0.0, RED), (100.0, BLUE)], x),
        _ => CLEAR,
    });
    // A tile can be larger than the box, and does not have to start in it.
    check(&sized("100% 0 / 200% 100%"), |x, _| {
        along(&[(0.0, RED), (320.0, BLUE)], x + 160.0)
    });
}

#[test]
fn small_patterns_have_one_color() {
    // Their parts would be in different places of each cell.
    let half = |_, _| [1.0, 0.5, 0.5, 1.0];
    for css in [
        "repeating-linear-gradient(90deg, red 0 5px, #fff 5px 10px)",
        "repeating-linear-gradient(45deg, red 0 10px, #fff 10px 20px)",
        "repeating-linear-gradient(red 0 3px, #fff 3px 6px)",
        "repeating-radial-gradient(red 0 5px, #fff 5px 10px)",
        "conic-gradient(red 90deg, #fff 0 180deg, red 0 270deg, #fff 0) 0 0 / 20px 20px",
        "linear-gradient(red 50%, transparent 0) 0 0 / 10px 10px",
        "linear-gradient(90deg, red 50%, transparent 0) 0 0 / 2px 2px",
        "linear-gradient(90deg, red 50%, transparent 0) 3px 7px / 25px 21px",
    ] {
        check(&format!("background: {css}"), half);
    }
    // Lines on a page.
    let css = "background: linear-gradient(red 2px, transparent 0) 0 0 / 100% 20px";
    check(css, |_, _| [0.1, 0.0, 0.0, 0.1]);
}

#[test]
fn gradients_go_through_the_colors_that_they_say() {
    let middle = |css: &str| {
        let html = boxed(&format!("background: linear-gradient(90deg {css})"));
        let grid = render(&html, 40);
        let [left, right] = [9, 10].map(|col| grid.colors(col, 0)[1]);
        std::array::from_fn(|index| left[index].midpoint(right[index]))
    };
    let is_like = |shown: [u8; 3], right: [u8; 3]| {
        let is_near = shown.iter().zip(right).all(|(a, b)| a.abs_diff(b) < 15);
        assert!(is_near, "{shown:?} {right:?}");
    };
    is_like(middle(", red, blue"), [128, 0, 128]);
    is_like(middle("in oklab, red, blue"), [140, 83, 162]);
    is_like(middle("in hsl, red, blue"), [255, 0, 255]);
    is_like(middle("in hsl longer hue, red, blue"), [0, 255, 0]);
    // A color fades away as it is, and does not get darker.
    is_like(middle(", red, transparent"), [255, 128, 128]);
    let html = boxed("color: lime; background: linear-gradient(currentcolor, currentcolor)");
    assert_eq!(render(&html, 40).colors(3, 1)[1], [0, 255, 0]);
}

#[test]
fn backgrounds_can_have_several_gradients() {
    // The first one is in front, and the color is behind all of them.
    let css = "background: linear-gradient(90deg, red 50%, transparent 0), \
        linear-gradient(lime 50%, transparent 0), blue";
    check(css, |x, y| match (x < 80.0, y < 32.0) {
        (true, _) => RED,
        (_, true) => LIME,
        _ => BLUE,
    });
    // Shorter lists of sizes and places are repeated.
    let css = "background-image: linear-gradient(red, red), linear-gradient(lime, lime), \
        linear-gradient(blue, blue); background-size: 40px 32px, 80px 100%; \
        background-position: 0 0, 100% 0; background-repeat: no-repeat";
    check(css, |x, y| match (x, y) {
        _ if x < 40.0 && y < 32.0 => RED,
        _ if x >= 80.0 => LIME,
        _ => CLEAR,
    });
}

#[test]
fn backgrounds_end_at_the_edge_that_the_page_says() {
    let edges = "box-sizing: border-box; border: 16px solid transparent; padding: 16px";
    let inside = |x: f64, y: f64, edge: f64| {
        (edge..SIZE.0 - edge).contains(&x) && (edge..SIZE.1 - edge).contains(&y)
    };
    for (clip, edge) in [("border", 0.0), ("padding", 16.0), ("content", 32.0)] {
        let css =
            format!("background: linear-gradient(red, red); background-clip: {clip}-box; {edges}");
        check(&css, |x, y| if inside(x, y, edge) { RED } else { CLEAR });
    }
    // They start inside of the border, and are repeated behind it.
    let stops = [(0.0, RED), (128.0, BLUE)];
    let css = format!("background: linear-gradient(90deg, red, blue); {edges}");
    check(&css, |x, _| along(&stops, (x - 16.0).rem_euclid(128.0)));
    let css = format!("background: linear-gradient(90deg, red, blue) border-box; {edges}");
    check(&css, |x, _| along(&[(0.0, RED), (160.0, BLUE)], x));
    // Thin borders are not drawn, so that they would only leave something at some of the sides.
    let css = "background: linear-gradient(red, red) padding-box, linear-gradient(lime, blue) \
        border-box; border: 3px solid transparent; box-sizing: border-box; margin-left: 2px";
    let grid = render(&boxed(css), 40);
    for (col, row) in (0..4).flat_map(|row| (0..20).map(move |col| (col, row))) {
        assert_eq!(grid.colors(col, row)[1], [255, 0, 0], "{col} {row}");
    }
}

#[test]
fn boxes_can_have_a_gradient_as_their_border() {
    let fill = "position: absolute; inset: 1px; background: #123; content: \"\"";
    let around = "position: relative; background: linear-gradient(90deg, red, blue)";
    for (tag, more) in [
        ("button", "padding: 9px 16px; border: 0"),
        ("button", "padding: 9px 16px; border: 0; background: #f90"),
        ("a", "display: inline-block; padding: 9px 16px"),
        ("div", "height: 34px; width: 90px"),
    ] {
        for edge in [2, 3, 4, 11] {
            let html = format!(
                "<style>.x {{ {around}; {more} }} .x::before {{ {fill} }} \
                .x span {{ position: relative; color: #fff }}</style><body style='margin: 0'>\
                <div style='padding: {edge}px'><{tag} class=x><span>word</span></{tag}></div>"
            );
            let grid = render(&html, 40);
            let cells = (0..grid.height()).flat_map(|row| (0..40).map(move |col| (col, row)));
            for (col, row) in cells {
                let [_, under] = grid.colors(col, row);
                let is_right = matches!(under, [255, 255, 255] | [17, 34, 51]);
                assert!(is_right, "{tag} {edge}: {under:?} at {col}, {row}");
            }
            assert!(grid.to_text().contains("word"), "{tag} {edge}");
        }
    }
    // A box that leaves more than that stays as it is.
    for side in ["left", "right", "top", "bottom"] {
        let inner = "position: absolute; inset: 0; background: #123";
        let html = boxed(&format!("position: relative; {}", &around[20..])).replace(
            "></div>",
            &format!("><p style='margin: 0; {inner}; {side}: 16px'></div>"),
        );
        let grid = render(&html, 40);
        let (col, row) = [(0, 1), (19, 1), (9, 0), (9, 3)][["left", "right", "top", "bottom"]
            .iter()
            .position(|it| *it == side)
            .unwrap()];
        assert_ne!(grid.colors(col, row)[1], [17, 34, 51], "{side}");
        assert_eq!(grid.colors(9, 1)[1], [17, 34, 51], "{side}");
    }
}

#[test]
fn lines_are_not_drawn_as_gradients() {
    for css in [
        "linear-gradient(red, red) 0 100% / 100% 2px no-repeat",
        "linear-gradient(red, red) 0 0 / 3px 100% no-repeat",
        "linear-gradient(red, red) 0 100% / 0 100%",
        "linear-gradient(red, red) 0 100% / 100% 0.5px",
    ] {
        check(&format!("background: {css}"), |_, _| CLEAR);
    }
    // A box that is as thin as this has the same place as one with a color.
    let thin = |background: &str| {
        let html = "<body style='margin: 0'><div style='margin-left: 3px; width: 3px; height: 64px";
        render(&format!("{html}; background: {background}'></div>"), 40).colors(0, 1)
    };
    assert_eq!(thin("linear-gradient(red, red) no-repeat"), thin("red"));
    check(
        "background: linear-gradient(red, red) 0 0 / 8px 100% no-repeat",
        |x, _| {
            if x < 8.0 { RED } else { CLEAR }
        },
    );
}

#[test]
fn the_gradient_of_a_page_is_behind_all_of_it() {
    let text = "<p>one<p>two<p>three<p>four";
    let gradient = "background: linear-gradient(#f00, #00f)";
    for html in [
        format!("<body style='{gradient}'>{text}"),
        format!("<html style='{gradient}'>{text}"),
        format!("<html style='{gradient}'><body>{text}"),
        // Nothing of it is only one screen high.
        format!("<html style='height: 100%'><body style='height: 100%; {gradient}'>{text}"),
        format!("<html style='height: 100%; {gradient}'><body style='height: 100%'>{text}"),
        format!("<body style='{gradient}, #0f0'>{text}"),
    ] {
        let grid = render(&html, 40);
        let last = grid.height() - 1;
        let reds: Vec<_> = (0..=last).map(|row| grid.colors(39, row)[1][0]).collect();
        assert!(reds.is_sorted_by(|a, b| a > b), "{html}: {reds:?}");
        assert!(reds[0] > 200 && reds[last] < 50, "{html}: {reds:?}");
        assert_eq!(grid.colors(0, 3)[1], grid.colors(39, 3)[1], "{html}");
        // Where the page ends before the window does, its last color goes on.
        let mut below = String::new();
        grid.write_row(&mut below, last + 1);
        let [red, green, blue] = grid.colors(39, last)[1];
        let end = format!("48;2;{red};{green};{blue}m");
        assert!(below.contains(&end), "{html}: {below:?} {end}");
    }
    // The body has one of its own if the root has something.
    let html = format!(
        "<html style='background: #0f0'><body style='margin: 0 80px; height: 64px; {gradient}'>"
    );
    let grid = render(&html, 40);
    assert_eq!(grid.colors(9, 0)[1], [0, 255, 0]);
    assert!(grid.colors(10, 0)[1][0] > 200);
    // What is see-through is only drawn once.
    let half = "background: linear-gradient(rgb(255 0 0 / .5), rgb(255 0 0 / .5))";
    for html in [
        format!("<body style='{half}'>{text}"),
        format!("<html style='{half}'>{text}"),
    ] {
        assert_eq!(render(&html, 40).colors(0, 0)[1], [255, 128, 128]);
    }
}

#[test]
fn letters_can_have_the_colors_of_a_gradient() {
    let clip = "-webkit-background-clip: text; background-image: linear-gradient(90deg, red, blue)";
    let letters = |html: &str, word: &str| {
        let grid = render(&format!("<body style='margin: 0'>{html}"), 40);
        let text = grid.to_text();
        let row = text.lines().position(|line| line.contains(word));
        let row = row.unwrap_or_else(|| panic!("{word} in {text}"));
        let line = text.lines().nth(row).unwrap();
        let start = line[..line.find(word).unwrap()].chars().count();
        let cols = start..start + word.chars().count();
        cols.map(|col| {
            let [text, under] = grid.colors(col, row);
            assert_eq!(under, [255; 3], "{html}");
            text
        })
        .collect::<Vec<_>>()
    };
    let is_falling = |reds: &[[u8; 3]]| reds.is_sorted_by(|a, b| a[0] > b[0] && a[2] < b[2]);
    for color in [
        "color: transparent",
        "-webkit-text-fill-color: transparent",
        "color: #fff; -webkit-text-fill-color: rgb(0 0 0 / 0)",
    ] {
        for html in [
            format!("<h1 style='width: 80px; margin: 0; {clip}; {color}'>gradient</h1>"),
            format!("<h1 style='width: 80px; margin: 0; {clip}; {color}'><i>gra<b>dient</h1>"),
            format!("<p>a <b style='{clip}; {color}'>gradient</b> b"),
            format!("<p>a <a href=x><b style='{clip}; {color}'>gradient</b></a> b"),
        ] {
            let shown = letters(&html, "gradient");
            assert!(is_falling(&shown), "{html}: {shown:?}");
            assert!(shown[0][0] > 200 && shown[7][2] > 180, "{html}: {shown:?}");
        }
    }
    // All lines of a box have a part of it.
    let html = format!(
        "<h1 style='font-size: 16px; width: 80px; {}; color: transparent'>first<br>second</h1>",
        clip.replace("90deg, ", "")
    );
    assert!(letters(&html, "first")[0][0] > 150);
    assert!(letters(&html, "second")[0][0] < 100);
    // Letters beside the box are like the last one in it.
    let html = format!(
        "<h1 style='width: 24px; white-space: nowrap; {clip}; color: transparent'>gradient</h1>"
    );
    let shown = letters(&html, "gradient");
    assert_eq!(shown[7], shown[3], "{shown:?}");
    // Light colors get darker where they could not be read.
    let html = "<h1 style='-webkit-background-clip: text; color: transparent; \
        background-image: linear-gradient(90deg, #ff0, #fff)'>gradient</h1>";
    for color in letters(html, "gradient") {
        assert!(crate::colors::is_readable(color, [255; 3]), "{color:?}");
    }
    // The color of the letters can also be another one than that of the text.
    let html = format!("<p style='{clip}; color: red; -webkit-text-fill-color: #00c'>gradient");
    assert_eq!(letters(&html, "gradient"), [[0, 0, 204]; 8]);
    let html = "<ul><li style='color: red; -webkit-text-fill-color: #00c'>gradient";
    assert_eq!(letters(html, "•"), [[0, 0, 204]]);
    let html = "<p style='color: #c00; -webkit-text-fill-color: transparent'>gradient";
    assert_eq!(letters(html, "gradient"), [[204, 0, 0]; 8]);
}

#[test]
fn a_box_can_have_another_background_than_its_letters() {
    let html = "<body style='margin: 0'><p style='margin: 0; color: transparent; \
        background: linear-gradient(red, red) text, linear-gradient(#ff0, #ff0) border-box'>word";
    assert_eq!(render(html, 40).colors(1, 0), [[255, 0, 0], [255, 255, 0]]);
    let html = "<body style='margin: 0'><p style='margin: 0; color: transparent; \
        background: linear-gradient(#ff0, #ff0) border-box, linear-gradient(red, red) text #00f'>word";
    let [text, under] = render(html, 40).colors(1, 0);
    assert_eq!((text, under), ([255, 0, 0], [255, 255, 0]));
    // The color belongs to the last one.
    let clear = "linear-gradient(transparent, transparent)";
    for (clips, under) in [
        (["text", "border-box"], [0, 255, 0]),
        (["border-box", "text"], [255; 3]),
    ] {
        let [first, last] = clips;
        let html = format!(
            "<body style='margin: 0'><p style='margin: 0; color: transparent; \
            background: {clear} {first}, {clear} {last} #0f0'>word"
        );
        assert_eq!(render(&html, 40).colors(1, 0)[1], under, "{clips:?}");
    }
}

#[test]
fn gradients_tint_what_is_behind_them() {
    let over = |style: &str, under: &str| {
        let html = format!(
            "<body style='margin: 0'>{under}<div style='position: absolute; top: 0; left: 0; \
            width: 160px; height: 64px; {style}'></div>"
        );
        load(&html, 40).painting.grid
    };
    let dark = "background: linear-gradient(rgb(0 0 0 / .5), rgb(0 0 0 / .5))";
    // Pictures consist of both colors of their cells.
    let picture = format!("<img src=\"{}\" style='display: block'>", red_and_blue());
    let [before, after] = ["", dark].map(|style| over(style, &picture));
    assert_eq!(before.to_text(), after.to_text());
    for (col, row) in (0..4).flat_map(|row| (0..4).map(move |col| (col, row))) {
        let [before, after] = [&before, &after].map(|grid| grid.colors(col, row));
        for (before, after) in before.iter().flatten().zip(after.iter().flatten()) {
            assert!(after.abs_diff(before / 2) <= 1, "{before} {after}");
        }
    }
    let columns = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='32' height='32'%3E\
        %3Cpath d='M0 0h4v32H0zM8 0h4v32H8z' fill='white' /%3E%3Cpath d='M4 0h4v32H4zM12 0h20v32H12z' /%3E%3C/svg%3E";
    let picture = format!("<img src=\"{columns}\" style='display: block'>");
    assert_eq!(over("", &picture).colors(0, 0), [[255; 3], [0; 3]]);
    assert_eq!(over(dark, &picture).colors(0, 0), [[128; 3], [0; 3]]);
    // Texts keep their color as long as they can be read.
    let text = "<p style='margin: 0; color: #111'>word";
    let grid = over(dark, text);
    assert_eq!(grid.colors(0, 0), [[17; 3], [128; 3]]);
    assert_eq!(grid.to_text().lines().next(), Some("word"));
    // A solid one hides everything.
    let solid = "background: linear-gradient(red, blue)";
    assert_eq!(over(solid, text).to_text().trim(), "");
    assert_eq!(
        over(&format!("{solid} no-repeat"), text).to_text().trim(),
        ""
    );
    // Otherwise the text fades away with what is behind it.
    let most = "background: linear-gradient(rgb(0 0 0 / .9), rgb(0 0 0 / .9))";
    let [text, under] = over(most, text).colors(0, 0);
    assert_eq!([text, under], [[2; 3], [26; 3]]);
    // Elements can be see-through.
    let grid = over(&format!("{solid}; opacity: .5"), "");
    let [_, [red, green, _]] = grid.colors(0, 0);
    assert!(red > 230 && green == 128, "{red} {green}");
    let html = "<body style='margin: 0'><div style='opacity: .5'><div style='opacity: .5; \
        height: 64px; background: linear-gradient(#000, #000)'>";
    assert_eq!(render(html, 40).colors(0, 0)[1], [192; 3]);
}

#[test]
fn gradients_in_a_line_are_behind_all_of_it() {
    let gradient = "background: linear-gradient(90deg, #400, #004); color: #fff";
    for inside in [
        "word",
        "<b>word</b>",
        "<b><i>word</i></b>",
        "<b style='display: inline-block'>word</b>",
    ] {
        let html = format!("<body style='margin: 0'><p>a <a style='{gradient}'>{inside}</a> b");
        let grid = render(&html, 40);
        let row = (0..grid.height()).find(|row| grid.text_in(*row, 2..6) == "word");
        let row = row.unwrap_or_else(|| panic!("{}", grid.to_text()));
        let reds: Vec<_> = (2..6).map(|col| grid.colors(col, row)[1][0]).collect();
        assert!(reds.is_sorted_by(|a, b| a > b), "{html}: {reds:?}");
        assert_eq!(grid.colors(3, row)[0], [255; 3], "{html}");
        for col in [1, 6] {
            assert_eq!(grid.colors(col, row)[1], [255; 3], "{html}");
        }
    }
    // It reaches into the next line, but does not cover that.
    let html = "<body style='margin: 0'><p style='line-height: 16px'>one<br>\
        <span style='display: inline-block; padding: 12px 0; margin: -12px 0; background: \
        linear-gradient(#fdd, #ddf)'>two</span><br>three";
    let text = render(html, 40).to_text();
    assert!(
        ["one", "two", "three"]
            .iter()
            .all(|word| text.contains(word)),
        "{text}"
    );
}

#[test]
fn names_have_room_on_gradients() {
    let name = "aria-label='Show all of it'";
    let html = format!(
        "<body style='margin: 0; background: linear-gradient(90deg, #fff, #cdf)'>\
        <a href=x {name} style='display: block; width: 24px; height: 32px; margin-left: 40px'></a>"
    );
    let text = render(&html, 40).to_text();
    assert!(text.contains("Show all of it"), "{text}");
    // They stay on what the icon belongs to, also if that is hardly another color.
    let html = format!(
        "<body style='margin: 0'><div style='height: 32px; width: 80px; background: #f6f6f6'>\
        <a href=x {name} style='display: block; width: 24px; height: 32px; margin-left: 16px'></a>"
    );
    let text = render(&html, 40).to_text();
    assert!(text.contains('…'), "{text}");
    let html = format!(
        "<body style='margin: 0'><div style='height: 32px; width: 80px; \
        background: linear-gradient(90deg, #468, #48a)'>\
        <a href=x {name} style='display: block; width: 24px; height: 32px; margin-left: 16px'></a>"
    );
    let grid = render(&html, 40);
    let text = grid.to_text();
    assert!(text.contains('…'), "{text}");
    assert_eq!(grid.text_in(0, 9..40).trim(), "");
    // The same goes for boxes that can be checked.
    let toggle = |place: &str| {
        let html = format!(
            "<body style='margin: 0; background: linear-gradient(90deg, #fff, #69f)'>\
            <span role=checkbox aria-checked=true aria-label='Dark mode' style='display: block; \
            position: absolute; {place}: 0; width: 16px; height: 16px; border: 1px solid'></span>"
        );
        render(&html, 40).to_text()
    };
    assert_eq!(toggle("left").trim(), "■ Dark mode");
    assert!(toggle("right").contains("Dark mode"), "{}", toggle("right"));
}

#[test]
fn only_so_many_cells_have_a_color_of_their_own() {
    let gradient = "background: linear-gradient(90deg, red, blue)";
    let html = format!(
        "<body style='margin: 0'><div style='height: 64px; {gradient}'></div>\
        <div style='height: 200000px; {gradient}'></div><div style='height: 64px; {gradient}'></div>"
    );
    let grid = render(&html, 20);
    let colors = |row: usize| [0, 19].map(|col| grid.colors(col, row)[1]);
    let [first, last] = colors(0);
    assert!(first[0] > 240 && last[2] > 240);
    // This is more than all cells that can have one. The others still have the color of their row.
    let [first, last] = colors(100);
    assert_eq!(first, last);
    assert!((120..136).contains(&first[0]), "{first:?}");
    let [first, last] = colors(grid.height() - 1);
    assert!(first[0] > 240 && last[2] > 240);
}
