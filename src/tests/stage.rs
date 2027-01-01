//! Videos that play on the page, and what the page puts around them.

use super::*;
use crate::paint::Playing;

/// The page while its first video plays. Each cell of that is a `#`.
fn playing(html: &str) -> (Page, Vec<String>) {
    let mut page = open(html, 60);
    play(&mut page, true);
    let shown = shown(&page);
    (page, shown)
}

fn play(page: &mut Page, is_on: bool) {
    play_as(page, is_on, false);
}

fn play_as(page: &mut Page, is_on: bool, is_clip: bool) {
    let node = page.painting.media[0].node.unwrap();
    page.play(Playing { node, is_clip }, is_on, 0);
    page.show_refit(0, None).unwrap().unwrap();
}

fn shown(page: &Page) -> Vec<String> {
    let grid = &page.painting.grid;
    let text = grid.to_text();
    let mut lines: Vec<Vec<char>> = text.lines().map(|line| line.chars().collect()).collect();
    lines.resize(grid.height(), Vec::new());
    for (col, row, print) in grid.sharp_cells(0..grid.height()) {
        let (_, print) = page.painting.print(print).unwrap();
        assert!(print.is_screen && print.place(col, row).is_some());
        // A text in front of it stays as it is.
        if let Some(letter @ '▌') = lines[row].get_mut(col) {
            *letter = '#';
        }
    }
    let lines = lines.into_iter().map(String::from_iter);
    lines
        .map(|line: String| line.trim_end().to_owned())
        .collect()
}

/// The first and last column and row of the video, and how many cells of it can be seen.
fn place(lines: &[String]) -> Option<[usize; 5]> {
    let cells = lines.iter().enumerate().flat_map(|(row, line)| {
        let cols = line.chars().enumerate().filter(|(_, c)| *c == '#');
        cols.map(move |(col, _)| (col, row))
    });
    let cells: Vec<_> = cells.collect();
    let cols = || cells.iter().map(|(col, _)| *col);
    let rows = || cells.iter().map(|(_, row)| *row);
    Some([
        cols().min()?,
        cols().max()?,
        rows().min()?,
        rows().max()?,
        cells.len(),
    ])
}

const VIDEO: &str = "<video controls src=a.mp4 style='display:block;width:320px;height:160px'>";

#[test]
fn a_video_fills_its_place_while_it_plays() {
    let html = format!("<body style='margin:0'><p>Before</p>{VIDEO}</video><p>After</p>");
    let mut page = open(&html, 60);
    let before = shown(&page);
    assert!(before.concat().contains("▶ Video"), "{before:#?}");
    assert_eq!(place(&before), None);
    play(&mut page, true);
    let lines = shown(&page);
    let [left, right, top, bottom, count] = place(&lines).unwrap();
    assert_eq!((left, right, bottom - top), (0, 39, 9), "{lines:#?}");
    assert_eq!(count, 400);
    // Nothing else has moved.
    let row = |lines: &[String], text: &str| lines.iter().position(|line| line.contains(text));
    for text in ["Before", "After"] {
        assert_eq!(row(&lines, text), row(&before, text));
    }
    assert!(page.painting.is_valid());
    let print = page.painting.prints.iter().find(|print| print.is_screen);
    assert_eq!(print.unwrap().size, (40, 10));
    play(&mut page, false);
    assert_eq!(shown(&page), before);
}

#[test]
fn the_player_of_a_page_is_behind_its_video() {
    let player = |more: &str| {
        format!(
            "<body style='margin:0'><p>Before</p>
            <div style='width:320px;height:170px;position:relative;border:1px solid red'>
            <div style='height:0'>{VIDEO}</video></div>
            <div style='position:absolute;inset:0;background:black;z-index:5'>Cannot be played
            <button>Play</button><svg width=40 height=40><rect width=40 height=40 /></svg></div>
            {more}</div><p>After</p>"
        )
    };
    let (page, lines) = playing(&player(""));
    let text = lines.concat();
    assert!(
        !text.contains("Cannot") && !text.contains("Play"),
        "{lines:#?}"
    );
    assert_eq!(place(&lines).unwrap()[4], 400, "{lines:#?}");
    assert!(text.contains("Before") && text.contains("After"));
    // Nobody can pick what is behind it.
    assert!(
        page.painting
            .grid
            .actions_in(0..page.painting.grid.height())
            .is_empty()
    );
    // This one lies over other parts of the page, so it is drawn at another time.
    let late = "<b style='position:fixed;top:40px;left:16px;z-index:9'>Subscribe</b>";
    let (_, lines) = playing(&player(late));
    assert!(!lines.concat().contains("Subscribe"), "{lines:#?}");
    // Links and buttons that show nothing get their names after everything else.
    let icon = "<a href=x aria-label=Mute style='position:absolute;z-index:6;top:32px;left:8px;width:80px;height:32px'></a>";
    let html = player(icon).replace("Cannot be played", "");
    let before = shown(&open(&html, 60));
    assert!(before.concat().contains("Mute"), "{before:#?}");
    let (_, lines) = playing(&html);
    assert_eq!(place(&lines).unwrap()[4], 400, "{lines:#?}");
}

#[test]
fn what_lies_over_the_whole_player_stays_there() {
    let html = format!(
        "<body style='margin:0'><header style='position:fixed;top:0;left:0;width:100%;height:32px;
        background:white'>Menu</header><main>{VIDEO}</video><p>After</p></main>
        <div style='position:fixed;top:64px;left:80px;width:80px;height:48px;background:blue'>Hello</div>"
    );
    let (_, lines) = playing(&html);
    assert!(
        lines[0].contains("Menu") && !lines[1].contains('#'),
        "{lines:#?}"
    );
    assert_eq!(lines[4].chars().filter(|c| *c == '#').count(), 30);
    assert!(lines[4].contains("Hello"));
    assert_eq!(place(&lines).unwrap()[4], 400 - 2 * 40 - 3 * 10);
}

#[test]
fn a_video_that_cannot_be_seen_takes_the_place_of_its_player() {
    let page = |style: &str| {
        format!(
            "<body style='margin:0'><h1>Title</h1><div id=player style='width:320px;height:160px'>
            <div><video src=a.mp4 style='{style}'></video></div><p style='position:absolute;top:80px'>Your browser cannot play this</div>"
        )
    };
    let hidden = [
        "display:none",
        "width:0;height:0",
        "display:block;width:320px;height:160px;opacity:0",
        "display:block;width:320px;height:160px;visibility:hidden",
    ];
    for style in hidden {
        let (_, lines) = playing(&page(style));
        assert_eq!(place(&lines).unwrap()[4], 400, "{style}: {lines:#?}");
        assert!(!lines.concat().contains("browser"), "{style}: {lines:#?}");
    }
    // Without a player around it, there is no place for it.
    let html = "<body><p>Text</p><video src=a.mp4 style='display:none'></video><p>More";
    let (_, lines) = playing(html);
    assert_eq!(place(&lines), None);
    let html = format!(
        "<div style='visibility:hidden'>{VIDEO}</video></div><div style='opacity:0'>{VIDEO}</video></div>"
    );
    assert_eq!(place(&playing(&html).1), None);
}

#[test]
fn a_part_of_a_video_can_be_out_of_sight() {
    let html = format!(
        "<body style='margin:0'><div style='width:160px;height:80px;overflow:hidden'>
        <div style='margin:-32px 0 0 -80px'>{VIDEO}</video></div></div>"
    );
    let (page, lines) = playing(&html);
    assert_eq!(place(&lines), Some([0, 19, 0, 4, 100]), "{lines:#?}");
    let print = page.painting.prints.iter().find(|print| print.is_screen);
    assert_eq!(print.unwrap().corner, (-10, -2));
    // Nothing has more columns or rows than the terminal can tell apart.
    let html =
        "<body style='margin:0'><video src=a.mp4 style='display:block;width:2400px;height:5000px'>";
    let mut page = open(html, 300);
    play(&mut page, true);
    let print = page.painting.prints.iter().find(|print| print.is_screen);
    assert_eq!(print.unwrap().size, (256, 256));
    assert!(page.painting.is_valid());
}

#[test]
fn sounds_need_no_place() {
    let (_, lines) = playing("<p>Text</p><audio controls src=a.mp3></audio>");
    assert_eq!(place(&lines), None);
    assert!(lines.concat().contains("▶ Audio"));
}

#[test]
fn only_one_of_several_videos_plays() {
    let html = format!("<body style='margin:0'>{VIDEO}</video><p>Between</p>{VIDEO}</video>");
    let (_, lines) = playing(&html);
    assert_eq!(place(&lines).unwrap()[4], 400);
    assert!(lines.concat().contains("▶ Video"), "{lines:#?}");
}

#[test]
fn a_video_can_be_in_a_sentence() {
    let html =
        "<body style='margin:0'><p>Look at <video src=a.mp4 width=320 height=160></video> this";
    let (_, lines) = playing(html);
    assert_eq!(place(&lines).unwrap()[4], 400, "{lines:#?}");
    assert!(lines.concat().contains("Look at"));
}

/// Nobody has asked for these, so they only hide the pictures that are there instead of them.
#[test]
fn what_a_page_has_written_on_a_clip_stays() {
    let html = format!(
        "<body style='margin:0'><a href=/cat style='display:block;position:relative;width:320px;height:160px'>{}</video>
        <div style='position:absolute;inset:0;background:black'></div>
        <b style='position:absolute;left:16px;top:16px'>Margay</b></a>",
        VIDEO.replace("controls", "muted")
    );
    let mut page = open(&html, 60);
    play_as(&mut page, true, true);
    let lines = shown(&page);
    assert!(lines[1].starts_with("##Margay##"), "{lines:#?}");
    assert_eq!(place(&lines).unwrap()[4], 400 - 6);
    let action = page.painting.grid.action_at(5, 20).unwrap();
    assert_eq!(
        page.painting.action(action).unwrap().1.address(),
        Some("/cat")
    );
    // The user has asked for this one.
    play(&mut page, true);
    let lines = shown(&page);
    assert_eq!(place(&lines).unwrap()[4], 400, "{lines:#?}");
    assert_eq!(page.painting.grid.action_at(5, 20), None);
}
