//! Shows pages with pictures that move to a terminal that plays them itself.

use image::RgbaImage;
use image::codecs::gif::Repeat;

use super::picture_tests::{CELL, Show, assert_shows, serve_file};
use super::*;
use crate::film::tests::{gif, step};
use crate::player::StandIn;
use crate::terminal::{Films, Skills};

/// Six frames with 160x96 pixels, which take 100 ms each.
fn frames() -> Vec<RgbaImage> {
    (0..6).map(|at| step(160, 96, at)).collect()
}

fn file(frames: &[RgbaImage], repeat: Option<Repeat>) -> Vec<u8> {
    let frames: Vec<_> = frames.iter().map(|it| (it.clone(), 100)).collect();
    gif(&frames, repeat)
}

fn new_show() -> Show {
    Show::that(|it| it.films != Films::Never)
}

/// A page where `/picture` moves without an end.
fn show(body: &str) -> Show {
    let mut show = new_show();
    show.go(&url(body));
    show
}

fn url(body: &str) -> Url {
    serve_file(body, "gif", &file(&frames(), Some(Repeat::Infinite))).0
}

fn message(show: &Show) -> &str {
    show.session.viewer.message.as_deref().unwrap_or_default()
}

/// Checks that a picture with its corner at the given row goes through all frames.
#[track_caller]
fn assert_moves(show: &mut Show, row: i64) {
    let frames = frames();
    let first = show.see();
    let is_at = |screen: &RgbaImage, frame: &RgbaImage| {
        let mut pixels = frame.enumerate_pixels();
        pixels.all(|(x, y, color)| {
            let y = i64::from(y) + row * CELL.1 as i64;
            let is_seen = (0..11 * CELL.1 as i64).contains(&y);
            !is_seen || screen.get_pixel(x, y as u32) == color
        })
    };
    let start = frames.iter().position(|frame| is_at(&first, frame));
    let start = start.expect("one of the frames");
    for step in start..start + 8 {
        let screen = show.see();
        assert_shows(&screen, &frames[step % 6], (0, row * CELL.1 as i64), 0..11);
        show.kitty.tick();
    }
}

/// Checks that one only sees the first frame.
#[track_caller]
fn assert_rests(show: &mut Show, row: i64) {
    for _ in 0..3 {
        let screen = show.see();
        assert_shows(&screen, &frames()[0], (0, row * CELL.1 as i64), 0..11);
        show.kitty.tick();
    }
}

#[test]
fn pictures_with_several_frames_move() {
    let mut show = show("<p>Hi<img src=/picture><p>Bye<div style='height: 400px'></div>");
    assert_moves(&mut show, 1);
    assert_eq!(show.kitty.films(), (1, 600));
    // The user can go away and come back without having anything sent again.
    let count = show.session.viewer.gallery.arrived();
    for top in 1..9 {
        show.session.press("j");
        if top < 6 {
            assert_moves(&mut show, 1 - top);
        }
    }
    show.session.press("gg");
    assert_moves(&mut show, 1);
    assert_eq!(show.session.viewer.gallery.arrived(), count);
    let news = show.session.viewer.gallery.close();
    show.see_news(&news);
    assert_eq!(show.kitty.films(), (0, 0));
}

#[test]
fn they_stand_still_if_the_terminal_cannot_play_them() {
    let mut show = Show::like(Skills::RIO);
    show.go(&url("<img src=/picture><p>Bye"));
    assert_rests(&mut show, 0);
    assert_eq!(show.kitty.films(), (0, 0));
    // There is nothing to stop.
    show.session.press("v");
    assert!(message(&show).starts_with("No video found"));
}

#[test]
fn they_move_on_pages_with_scripts_and_in_frames() {
    let framed = "<p>Out<iframe width=320 height=128 srcdoc=\"<style>* { margin: 0 } img { display: block }</style>\
        <img src=/picture>\"></iframe>";
    for (body, has_scripts, count) in [
        ("<p>Hi<img src=/picture><script>1</script>", true, 1),
        (framed, false, 1),
        (framed, true, 1),
    ] {
        let mut show = new_show();
        let url = url(body);
        let sites = &show.session.viewer.loader.scripts.sites;
        lock(sites).set(&url, has_scripts).unwrap();
        show.go(&url);
        show.session.until("the picture", |viewer| {
            let page = viewer.page().unwrap();
            let page = page.borrow();
            page.painting.prints.len() == count
        });
        assert_moves(&mut show, 1);
    }
}

#[test]
fn the_user_can_stop_them() {
    let mut show = show("<p>Hi<img src=/picture><img src=/picture?2><p>Bye");
    show.see();
    show.kitty.tick();
    show.kitty.tick();
    show.session.press("v");
    assert_eq!(
        message(&show),
        "2 pictures stand still. Press v to have them move"
    );
    for _ in 0..3 {
        let screen = show.see();
        assert_shows(&screen, &frames()[2], (0, 16), 0..11);
        show.kitty.tick();
    }
    // They go on where they were.
    show.session.press("v");
    assert_eq!(message(&show), "2 pictures move");
    show.see();
    show.kitty.tick();
    let screen = show.see();
    assert_shows(&screen, &frames()[3], (0, 16), 0..11);
    assert_shows(&screen, &frames()[3], (0, 112), 0..11);
}

#[test]
fn they_can_stand_still_until_the_user_wants_them_to_move() {
    let mut show = new_show();
    show.session.viewer.gallery.let_move(false);
    show.go(&url("<p>Hi<img src=/picture>"));
    assert_rests(&mut show, 1);
    assert_eq!(show.kitty.films(), (0, 0));
    show.session.press("v");
    assert_eq!(message(&show), "The picture moves");
    assert_moves(&mut show, 1);
}

#[test]
fn some_have_an_end() {
    let mut show = new_show();
    let twice = file(&frames(), Some(Repeat::Finite(1)));
    show.go(&serve_file("<p>Hi<img src=/picture>", "gif", &twice).0);
    for at in 0..20 {
        let screen = show.see();
        let frame = if at < 12 { at % 6 } else { 5 };
        assert_shows(&screen, &frames()[frame], (0, 16), 0..11);
        show.kitty.tick();
    }
    // It would be over by now, so this starts it again instead of stopping it.
    std::thread::sleep(Duration::from_millis(1200));
    show.session.press("v");
    assert_eq!(message(&show), "The picture moves");
    let screen = show.see();
    assert_shows(&screen, &frames()[0], (0, 16), 0..11);
    show.kitty.tick();
    let screen = show.see();
    assert_shows(&screen, &frames()[1], (0, 16), 0..11);
}

#[test]
fn what_the_terminal_cannot_do_while_they_move_has_them_stand_still() {
    let label = "<div style='position: relative'><img src=/picture>\
        <b style='position: absolute; left: 0; top: 112px'>below</b>\
        <b style='position: absolute; left: 80px; top: 80px; color: white'>text</b></div>";
    let mut show = show(label);
    let screen = show.see();
    // The text only covers a part of the last row.
    assert_shows(&screen, &frames()[0], (0, 0), 0..5);
    assert_eq!(show.kitty.films(), (0, 0));
    show.session.press("v");
    assert!(message(&show).starts_with("No video found"));
    for style in [
        "border-radius: 50%",
        "clip-path: circle(40px)",
        "opacity: .5",
    ] {
        let mut show = self::show(&format!("<img src=/picture style='{style}'>"));
        show.see();
        assert_eq!(show.kitty.films(), (0, 0), "{style}");
    }
    let mut show =
        self::show("<div style='background: url(/picture); width: 160px; height: 96px'></div>");
    assert_rests(&mut show, 0);
    assert_eq!(show.kitty.films(), (0, 0));
    // An opaque label only hides what is behind it.
    let label = "<div style='position: relative'><img src=/picture>\
        <b style='position: absolute; left: 80px; top: 80px; background: white'>text</b></div>";
    let mut show = self::show(label);
    show.see();
    assert_eq!(show.kitty.films(), (1, 600));
}

#[test]
fn menus_and_marks_can_cover_them() {
    let mut show = show("<p>Hi<a href=/x><img src=/picture></a><p>Bye");
    assert_moves(&mut show, 1);
    show.session.press("f");
    let screen = show.see();
    let first = screen.get_pixel(1, 17).0;
    assert_eq!(first[..3], super::picture_tests::NOTHING);
    assert_eq!(show.kitty.films(), (1, 600));
}

#[test]
fn videos_and_pictures_get_labels() {
    let stand_in = StandIn::new("film");
    let mut show = new_show();
    show.session.viewer.player = stand_in.player();
    let body = "<style>video { display: block; width: 160px; height: 32px }</style>\
        <video src=/a.mp4></video><img src=/picture><a href=/b.mp3>Sound</a>";
    show.go(&url(body));
    assert_moves(&mut show, 2);
    show.session.press("v");
    let Mode::Hints(Hints { labels, .. }) = &show.session.viewer.mode else {
        panic!("there are no labels");
    };
    let labels: Vec<_> = labels
        .iter()
        .map(|it| (it.spot.row, it.text.clone()))
        .collect();
    assert_eq!(labels.iter().map(|it| it.0).collect::<Vec<_>>(), [0, 2, 8]);
    show.session.press("\t\t");
    let status = show.session.viewer.status().left;
    assert!(
        status.contains("A picture that moves  (Enter to stop it"),
        "{status}"
    );
    show.session.press("\n");
    assert_eq!(
        message(&show),
        "The picture stands still. Press v to have it move"
    );
    show.session.press("v");
    show.session.press(&labels[2].1);
    assert!(stand_in.played().ends_with("/b.mp3"));
}

#[test]
fn the_terminal_never_has_too_many_films() {
    // There is only room for 1 MB. Kitty needs 200 KB for each of them, and Ghostty the same for each frame.
    let frames: Vec<_> = (0..3).map(|at| step(320, 160, at * 3)).collect();
    let file = file(&frames, Some(Repeat::Infinite));
    let pictures: String = (0..8)
        .map(|at| format!("<img src=/picture?{at}>"))
        .collect();
    let body = format!("{pictures}<div style='height: 100px'></div>");
    let mut show = new_show();
    show.go(&serve_file(&body, "gif", &file).0);
    let mut most = 0;
    for step in 0..14 {
        let at = if step < 8 { step } else { 14 - step };
        show.session.viewer.scroll_to(at * 10);
        let screen = show.see();
        assert_shows(&screen, &frames[0], (0, 0), 0..1);
        most = most.max(show.kitty.films().0);
    }
    let has_whole_frames = show.session.viewer.gallery.skills().films == Films::Whole;
    assert_eq!(most, if has_whole_frames { 1 } else { 5 });
}

#[test]
fn films_come_again_after_the_window_has_changed() {
    let mut show = show("<img src=/picture style='width: 50%; height: 96px'>");
    show.see();
    assert_eq!(show.kitty.films(), (1, 600));
    let guard = show.session.runtime.enter();
    show.session.viewer.event(Event::Resize(40, 12));
    show.session.viewer.fit_page();
    drop(guard);
    show.session.until("the new layout", |viewer| {
        let page = viewer.page().unwrap();
        let page = page.borrow();
        page.painting.grid.cols == 40
    });
    assert_moves(&mut show, 0);
    // There is only room for both where the terminal keeps the changes.
    let has_whole_frames = show.session.viewer.gallery.skills().films == Films::Whole;
    let films = if has_whole_frames {
        (1, 600)
    } else {
        (2, 1200)
    };
    assert_eq!(show.kitty.films(), films);
}

#[test]
fn clear_parts_can_get_something_later() {
    // A square goes over a clear ground. It fills whole cells in the first frame, which are clear later.
    let frames: Vec<_> = (0..4_u32)
        .map(|at| {
            RgbaImage::from_fn(160, 96, |x, y| {
                let is_in = (at * 40..at * 40 + 32).contains(&x) && (32..64).contains(&y);
                image::Rgba(if is_in { [250, 40, 10, 255] } else { [0; 4] })
            })
        })
        .collect();
    let body = "<body bgcolor=#204060><p style='position: absolute; top: 80px'>one two \
        three</p><img src=/picture style='position: relative'><p>Bye";
    let mut show = new_show();
    show.go(&serve_file(body, "gif", &file(&frames, Some(Repeat::Infinite))).0);
    for step in 0..8 {
        let screen = show.see();
        for (x, y, color) in frames[step % 4].enumerate_pixels() {
            // This row has the text of the page.
            if y >= 80 && x < 13 * 8 {
                continue;
            }
            let expected = if color.0[3] == 0 {
                [0x20, 0x40, 0x60, 255]
            } else {
                color.0
            };
            assert_eq!(screen.get_pixel(x, y).0, expected, "{step}: {x}, {y}");
        }
        show.kitty.tick();
    }
    assert_eq!(show.kitty.films(), (1, 400));
    assert!(show.text().contains("one two three"));
}
