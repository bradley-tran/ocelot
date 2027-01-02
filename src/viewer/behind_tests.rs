//! Shows pages where something is in front of a picture that the terminal draws.

use image::{Rgba, RgbaImage};

use super::picture_tests::{CELL, NOTHING, Show, assert_shows, picture, serve_page};
use super::*;
use crate::terminal::Skills;

/// A picture with fine stripes, whose colors are about the same everywhere.
fn stripes(width: u32, height: u32, light: [u8; 3], dark: [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, _| {
        let [r, g, b] = if x % 2 == 0 { light } else { dark };
        Rgba([r, g, b, 255])
    })
}

/// What a picture looks like with a color over it.
fn under(source: &RgbaImage, color: [u8; 3], alpha: f32) -> RgbaImage {
    let mut source = source.clone();
    for pixel in source.pixels_mut() {
        for (value, over) in pixel.0.iter_mut().zip(color) {
            *value = (f32::from(*value) * (1.0 - alpha) + f32::from(over) * alpha).round() as u8;
        }
    }
    source
}

/// Compares some cells of the screen with a picture that starts in its corner. Colors are only exact to one or two
/// steps, because they are mixed more than once.
#[track_caller]
fn assert_like(
    screen: &RgbaImage,
    picture: &RgbaImage,
    (cols, rows): (Range<usize>, Range<usize>),
) {
    for y in rows.start * CELL.1..rows.end * CELL.1 {
        for x in cols.start * CELL.0..cols.end * CELL.0 {
            let place = (x as u32, y as u32);
            let [seen, wanted] = [screen, picture].map(|it| it.get_pixel(place.0, place.1).0);
            let mut parts = seen.iter().zip(wanted);
            assert!(
                parts.all(|(a, b)| a.abs_diff(b) <= 2),
                "at {x}, {y}: {seen:?} instead of {wanted:?}"
            );
        }
    }
}

/// What is in front of a picture in a box that is as large.
fn in_front(style: &str, content: &str) -> String {
    format!(
        "<div style='position: relative; width: 160px; height: 96px'><img src=/picture>\
         <div style='position: absolute; {style}'>{content}</div></div>"
    )
}

const ALL_OF_IT: &str = "left: 0; top: 0; width: 160px; height: 96px";

fn is_nothing(screen: &RgbaImage, col: usize, row: usize) -> bool {
    let place = ((col * CELL.0) as u32, (row * CELL.1) as u32);
    screen.get_pixel(place.0, place.1).0[..3] == NOTHING
}

#[test]
fn some_terminals_only_show_what_is_beside_a_text() {
    let source = stripes(160, 96, [60, 20, 90], [20, 50, 10]);
    let text = "<span style='color: white'>Words</span>";
    let mut show = Show::like(Skills::RIO);
    show.go(&serve_page(
        &in_front("left: 16px; top: 32px", text),
        &source,
    ));
    let screen = show.see();
    // The letters are on blocks, and everything around them is sharp.
    for col in 2..7 {
        assert!(is_nothing(&screen, col, 2), "{col}");
    }
    assert_like(&screen, &source, (0..20, 0..2));
    assert_like(&screen, &source, (0..2, 2..3));
    assert_like(&screen, &source, (7..20, 2..3));
    assert_like(&screen, &source, (0..20, 3..6));
}

#[test]
fn texts_do_not_hide_pictures() {
    let source = stripes(160, 96, [60, 20, 90], [20, 50, 10]);
    let text = "<span style='color: white'>Some <b>words</b> <u>漢字</u></span>";
    let mut show = Show::behind(&in_front("left: 16px; top: 32px", text), &source);
    assert!(show.text().contains("Some words 漢字"));
    assert_shows(&show.see(), &source, (0, 0), 0..6);
    // It moves with them.
    show.session.viewer.rows = 3;
    show.session.press("jj");
    assert_shows(&show.see(), &source, (0, -2 * 16), 0..3);
}

#[test]
fn texts_can_be_read_on_any_picture() {
    for (color, over) in [("white", [0; 3]), ("black", [255; 3])] {
        // Its colors are near that of the text.
        let source = under(&picture(160, 96), over.map(|part| 255 - part), 0.6);
        let text = format!("<span style='color: {color}'>Some more words</span>");
        let mut show = Show::behind(&in_front("left: 16px; top: 32px", &text), &source);
        let screen = show.see();
        assert_shows(&screen, &source, (0, 0), 0..2);
        assert_shows(&screen, &source, (0, 0), 3..6);
        for cols in [0..2, 17..20] {
            assert_like(&screen, &source, (cols, 2..3));
        }
        // All of the text has the same behind it.
        let is_like = |alpha: f32| {
            let expected = under(&source, over, alpha);
            let mut pixels = (16..17 * 8).flat_map(|x| (32..48).map(move |y| (x, y)));
            pixels.all(|(x, y)| {
                let [seen, wanted] = [&screen, &expected].map(|it| it.get_pixel(x, y).0);
                seen.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 2)
            })
        };
        let alphas = (1..10).map(|step| step as f32 / 10.0);
        assert_eq!(alphas.filter(|alpha| is_like(*alpha)).count(), 1, "{color}");
    }
}

#[test]
fn layers_only_change_colors() {
    let source = picture(160, 96);
    for alpha in [0.2_f32, 0.5, 0.6, 0.75] {
        let layer = format!("{ALL_OF_IT}; background: rgba(0, 0, 40, {alpha})");
        let mut show = Show::of(&in_front(&layer, ""), &source);
        let expected = under(&source, [0, 0, 40], alpha);
        assert_like(&show.see(), &expected, (0..20, 0..6));
        // The same for one that is see-through as a whole.
        let layer = format!("{ALL_OF_IT}; background: rgb(0, 0, 40); opacity: {alpha}");
        let mut show = Show::of(&in_front(&layer, ""), &source);
        assert_like(&show.see(), &expected, (0..20, 0..6));
    }
    // Nothing could be recognized behind this.
    let layer = format!("{ALL_OF_IT}; background: rgba(0, 0, 40, 0.95)");
    let mut show = Show::of(&in_front(&layer, ""), &source);
    assert!(is_nothing(&show.see(), 3, 3));
}

#[test]
fn gradients_in_front_of_pictures_are_smooth() {
    let source = stripes(160, 96, [255; 3], [255; 3]);
    let layer = format!("{ALL_OF_IT}; background: linear-gradient(transparent, rgba(0, 0, 0, .3))");
    let mut show = Show::of(&in_front(&layer, ""), &source);
    let screen = show.see();
    let column: Vec<_> = (0..96).map(|y| screen.get_pixel(81, y).0[0]).collect();
    let mut steps = column.windows(2).map(|pair| pair[0].abs_diff(pair[1]));
    assert!(steps.all(|step| step <= 2), "{column:?}");
    assert!(column[0] > 245 && (170..190).contains(&column[95]));
}

#[test]
fn backgrounds_are_sharp() {
    let source = stripes(160, 96, [60, 20, 90], [20, 50, 10]);
    let text = "<p>One<p>Two";
    let large = "width: 160px; height: 96px; color: white";
    let mut show = Show::behind(
        &format!("<div style='background: url(/picture); {large}'>{text}</div>"),
        &source,
    );
    assert_shows(&show.see(), &source, (0, 0), 0..6);
    // With a layer, as pages do it who want people to read the text.
    let layer = "linear-gradient(rgba(0, 0, 0, .5), rgba(0, 0, 0, .5))";
    let mut show = Show::behind(
        &format!("<div style='background: {layer}, url(/picture); {large}'>{text}</div>"),
        &source,
    );
    assert_like(&show.see(), &under(&source, [0; 3], 0.5), (0..20, 0..6));
    // The middle of it, twice as large.
    let mut show = Show::behind(
        &format!(
            "<div style='background: url(/picture) center / 320px 192px; {large}'>{text}</div>"
        ),
        &picture(160, 96),
    );
    let double = image::imageops::resize(
        &picture(160, 96),
        320,
        192,
        image::imageops::FilterType::Triangle,
    );
    let middle = image::imageops::crop_imm(&double, 80, 48, 160, 96).to_image();
    assert_like(&show.see(), &middle, (4..20, 2..6));
}

#[test]
fn a_background_that_is_repeated_is_sent_once() {
    // One that has the same color everywhere would only be a color.
    let source = RgbaImage::from_fn(80, 64, |x, y| Rgba([x as u8 * 3, y as u8 * 4, 90, 255]));
    let body = "<div style='background: url(/picture); width: 400px; height: 192px'></div>";
    let mut show = Show::of(body, &source);
    let screen = show.see();
    for left in 0..5 {
        for top in 0..3 {
            assert_shows(&screen, &source, (left * 80, top * 64), 0..11);
        }
    }
    assert_eq!(show.session.viewer.gallery.arrived(), 1);
}

#[test]
fn vector_backgrounds_are_where_they_belong() {
    // It is only as wide as a half of the box, and stays in the middle.
    let body = "<div style=\"width: 160px; height: 80px; background: no-repeat center / 100% 100% \
        url(&quot;data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 40 40'%3E\
        %3Crect width='40' height='40' fill='red'/%3E%3Crect x='10' y='5' width='.5' height='20'/%3E%3C/svg%3E&quot;)\">\
        </div>";
    let mut show = Show::of(body, &picture(1, 1));
    let screen = show.see();
    for (x, y, color) in screen
        .enumerate_pixels()
        .filter(|(x, y, _)| (40..120).contains(x) && *y < 80)
    {
        let is_line = x == 60 && (10..50).contains(&y);
        assert_eq!(color.0[0], if is_line { 0 } else { 255 }, "{x}, {y}");
        assert_eq!(color.0[1], 0);
    }
    assert!(is_nothing(&screen, 4, 2) && is_nothing(&screen, 15, 2));
}

#[test]
fn layers_end_at_round_corners() {
    let source = picture(160, 96);
    let layer = format!("{ALL_OF_IT}; background: rgba(0, 0, 0, .5)");
    let inside = in_front(&layer, "").replace(
        "position: relative;",
        "position: relative; overflow: hidden; border-radius: 48px;",
    );
    let outside = in_front(&layer, "").replace(
        "<img src=/picture",
        "<img src=/picture style='border-radius: 48px'",
    );
    let half = under(&source, [0; 3], 0.5);
    for (body, corner) in [(inside, 200), (outside, 100)] {
        let mut show = Show::of(&format!("<body bgcolor=#c8c8c8>{body}"), &source);
        let screen = show.see();
        assert_like(&screen, &half, (6..14, 0..6));
        // One pixel that has lost the picture, in a cell that still has some of it.
        assert_eq!(screen.get_pixel(9, 1).0[..3], [corner; 3]);
        let (seen, wanted) = (screen.get_pixel(23, 15), half.get_pixel(23, 15));
        assert!(seen.0[0].abs_diff(wanted.0[0]) <= 2, "{seen:?}, {wanted:?}");
    }
}

#[test]
fn elements_that_are_a_bit_clear_do_not_hide_pictures() {
    let source = stripes(160, 96, [60, 20, 90], [20, 50, 10]);
    let text = "<p style='opacity: .8; color: white'>Some words";
    let mut show = Show::behind(&in_front("left: 16px; top: 32px", text), &source);
    assert!(show.text().contains("Some words"));
    assert_shows(&show.see(), &source, (0, 0), 0..6);
    let faded = "<body bgcolor=#c86400><img src=/picture style='opacity: .5'>";
    let expected = under(&source, [200, 100, 0], 0.5);
    let mut show = Show::behind(faded, &source);
    assert_like(&show.see(), &expected, (0..20, 0..6));
}

#[test]
fn what_the_user_does_is_in_front_of_pictures() {
    let source = stripes(160, 96, [60, 20, 90], [20, 50, 10]);
    let text = "<a href=/x style='color: white'>Some words</a>";
    let mut show = Show::behind(&in_front("left: 16px; top: 32px", text), &source);
    let hidden = |show: &mut Show| -> Vec<usize> {
        let screen = show.see();
        (0..20).filter(|col| is_nothing(&screen, *col, 2)).collect()
    };
    assert!(hidden(&mut show).is_empty());
    show.session.press("/words\n");
    assert_eq!(hidden(&mut show), [7, 8, 9, 10, 11]);
    show.session.press("\x1b");
    show.session.press("f");
    assert_eq!(hidden(&mut show)[0], 2);
    show.session.press("\x1b");
    assert!(hidden(&mut show).is_empty());
    // Nothing of it is left behind a list.
    show.session.press("h");
    let screen = show.see();
    assert!(is_nothing(&screen, 2, 2) && is_nothing(&screen, 0, 0));
}

#[test]
fn titles_can_be_in_front_of_pictures() {
    let source = stripes(320, 96, [60, 20, 90], [20, 50, 10]);
    let title = "<b style='color: white; font-size: 32px; line-height: 1'>A größer 字</b>";
    let body = in_front("left: 16px; top: 32px", title).replace("160px", "320px");
    let mut show = Show::with_titles(&body, &source);
    let hung = show.session.viewer.hang_pictures();
    let frame = show.session.viewer.frame_with(&hung);
    assert!(frame.contains("\x1b]66;s=2;gr\x1b\\") && frame.contains("s=2:w=2;字"));
    assert_shows(&show.see(), &source, (0, 0), 0..6);
    // The upper half is not on screen anymore.
    show.session.viewer.rows = 3;
    show.session.press("jjj");
    assert_shows(&show.see(), &source, (0, -3 * 16), 0..3);
}

#[test]
fn texts_keep_their_ground_on_dark_pages() {
    let logo = RgbaImage::from_fn(160, 96, |x, _| {
        Rgba([200, 40, 40, if x % 8 < 2 { 255 } else { 0 }])
    });
    let on_dark = |body: &str, picture: &RgbaImage| {
        let mut show = Show::that(|it| it.lays_behind);
        show.session.viewer.is_dark = true;
        show.go(&serve_page(body, picture));
        show.see()
    };
    let screen = on_dark(&in_front("left: 16px; top: 32px", "Some words"), &logo);
    // The text is still black, so what is behind it has to stay light. Beside it, the page is dark.
    assert!(
        screen.get_pixel(20, 40).0[0] > 200,
        "{:?}",
        screen.get_pixel(20, 40)
    );
    assert!(
        screen.get_pixel(4, 40).0[0] < 60,
        "{:?}",
        screen.get_pixel(4, 40)
    );
    assert_eq!(screen.get_pixel(0, 40).0[..3], [200, 40, 40]);
    // White letters do not need it. Here, only a corner is missing in their cells.
    let card = in_front("left: 8px; top: 0; color: white", "Some words").replace(
        "position: relative;",
        "position: relative; overflow: hidden; border-radius: 48px;",
    );
    let source = stripes(160, 96, [60, 20, 90], [20, 50, 10]);
    let screen = on_dark(&card, &source);
    assert!(
        screen.get_pixel(9, 1).0[0] < 60,
        "{:?}",
        screen.get_pixel(9, 1)
    );
    assert_like(&screen, &source, (7..13, 0..6));
    // The same goes for the corners of a picture in the background, also where there is no text.
    let style = "background: url(/picture); width: 160px; height: 96px; border-radius: 48px";
    let card = format!("<div style='{style}'></div>");
    let screen = on_dark(&card, &source);
    for (x, y) in [(9, 9), (150, 9), (9, 86), (20, 5)] {
        let [r, ..] = screen.get_pixel(x, y).0;
        assert!(r < 60, "{x}, {y}: {r}");
    }
    assert_like(&screen, &source, (7..13, 0..6));
    // What one can see through was made for a light page.
    let screen = on_dark(
        "<div style='background: url(/picture); height: 96px'></div>",
        &logo,
    );
    assert!(screen.get_pixel(5, 40).0[0] > 200);
}

#[test]
fn charts_are_sharp_behind_their_labels() {
    let body = "<img width=160 height=96 src=\"data:image/svg+xml,\
        %3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 160 96'%3E\
        %3Crect width='160' height='96' fill='white'/%3E%3Crect x='20' width='1' height='96'/%3E\
        %3Ctext x='16' y='44' font-size='14'%3ELabel%3C/text%3E%3C/svg%3E\">";
    let mut show = Show::behind(body, &picture(1, 1));
    assert!(show.text().contains("Label"));
    let screen = show.see();
    let at = |x: u32, y: u32| screen.get_pixel(x, y).0[0];
    assert_eq!([at(19, 8), at(20, 8), at(21, 8)], [255, 0, 255]);
    let row = show
        .text()
        .lines()
        .position(|row| row.contains("Label"))
        .unwrap() as u32;
    // The line goes on there, but it is faint.
    let faint = at(20, row * 16 + 8);
    assert!((120..200).contains(&faint), "{faint}");
    assert_eq!(at(21, row * 16 + 8), 255);
}

#[test]
fn a_layer_that_comes_later_does_not_bring_back_blocks() {
    let source = picture(160, 96);
    let layer = format!("{ALL_OF_IT}; background: black; opacity: 0");
    let body = in_front(&layer, "").replace(
        "<div style='position: absolute",
        "<div id=l style='position: absolute",
    ) + "<button id=b>Go</button><script>\
           document.getElementById('b').onclick = () => { document.getElementById('l').style.opacity = '.5';\
           document.getElementById('b').textContent = 'Done'; };\
           </script>";
    let mut show = Show::with_scripts(&body, &source);
    assert_shows(&show.see(), &source, (0, 0), 0..6);
    show.session.pick("Go");
    show.session.until("the layer", |viewer| {
        let page = viewer.page().unwrap();
        let page = page.borrow();
        page.painting.grid.to_text().contains("Done")
    });
    // It is still there, only without the new color.
    let hung = show.session.viewer.hang_pictures();
    let frame = show.session.viewer.frame_with(&hung);
    assert_eq!(frame.matches('\u{10EEEE}').count(), 120);
    assert_like(&show.see(), &under(&source, [0; 3], 0.5), (0..20, 0..6));
}
