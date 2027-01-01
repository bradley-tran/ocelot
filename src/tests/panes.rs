//! Tests areas that scroll by themselves.

use blitz_dom::{BaseDocument, NodeId};

use super::*;
use crate::paint::{self, Ground, Painting};
use crate::sliders::Originals;
use crate::unfold::{FrameRows, Unfolded};

const COLS: usize = 60;
const ROWS: usize = 10;

fn parse(html: &str) -> BaseDocument {
    let viewport = page::viewport(COLS, ROWS);
    let html = format!("<!doctype html><style>body {{ margin: 0 }}</style>{html}");
    let mut doc = page::parse_still(&html.into(), viewport, None, None, "");
    doc.resolve_at_time_origin();
    doc
}

fn draw(doc: &BaseDocument, unfolded: &Unfolded) -> Painting {
    let ground = Ground::white(COLS, true);
    let mut painting = paint::paint(doc, &Default::default(), None, unfolded, ground);
    painting.arrange();
    painting
}

fn unfold(doc: &mut BaseDocument) -> Unfolded {
    Unfolded::with_panes(
        doc,
        &FrameRows::new(),
        Lifts::default(),
        &Originals::new(),
        true,
    )
}

/// The page as someone sees it who has not scrolled yet.
fn seen(html: &str) -> (Painting, String) {
    let mut doc = parse(html);
    let unfolded = unfold(&mut doc);
    let painting = draw(&doc, &unfolded);
    let text = painting.grid.to_text();
    (painting, text)
}

/// Makes numbers that look random, and are the same every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % end
    }

    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }
}

/// What can be seen in each row.
fn look_of(painting: &Painting) -> Vec<String> {
    let grid = &painting.grid;
    let row = |row: usize| {
        let mut last = Default::default();
        let mut look = String::new();
        for col in 0..COLS {
            let letter = grid.text_in(row, col..col + 1);
            let [color, behind] = grid.colors(col, row);
            // Nobody sees the color of a space.
            let color = if letter == " " { last } else { (color, behind) };
            let color = (color.0, behind);
            if color != last {
                look += &format!("{color:?}");
                last = color;
            }
            look += &letter;
        }
        look
    };
    (0..grid.height()).map(row).collect()
}

/// Some boxes with texts, and areas that scroll.
fn random_boxes(dice: &mut Dice, depth: usize, count: &mut usize, html: &mut String) {
    for _ in 0..2 + dice.below(3) {
        *count += 1;
        let mut style = String::new();
        let color = dice.one(&["#fdf", "#dff", "#ffd", "#036", "#8f8"]);
        if !color.is_empty() {
            style += &format!("background: {color}; ");
            style += if color == "#036" {
                "color: white; "
            } else {
                ""
            };
        }
        style += dice.one(&[
            "",
            "",
            "position: relative; ",
            "position: relative; z-index: 2; ",
        ]);
        style += dice.one(&[
            "",
            "",
            "padding: 8px; ",
            "margin: 0 16px; ",
            "padding: 8px 0; ",
        ]);
        let is_area = depth > 0 && dice.below(3) == 0;
        match dice.below(8) {
            0 if !is_area => {
                let (top, left) = (16 * dice.below(12), 8 * dice.below(30));
                let index = dice.one(&["", "z-index: 1; ", "z-index: -1; "]);
                style += &format!("position: absolute; top: {top}px; left: {left}px; {index}");
            }
            1 if !is_area => style += "position: relative; top: 32px; ",
            _ => {}
        }
        if is_area {
            let height = 16 * (4 + dice.below(10));
            let direction = dice.one(&["", "", "", "column", "column-reverse"]);
            if !direction.is_empty() {
                style += &format!("display: flex; flex-direction: {direction}; ");
            }
            // Nothing of what is behind it is seen then.
            let color = dice.one(&["#fff", "#eee"]);
            style += &format!(
                "background: {color}; color: black; overflow: auto; height: {height}px; box-sizing: border-box; "
            );
        }
        *html += &format!("<div style='{style}'>");
        for _ in 0..dice.below(if is_area { 24 } else { 3 }) {
            *count += 1;
            *html += &format!(
                "<p style='margin: 0; flex: none'>{}",
                "word ".repeat(dice.below(5))
            );
            *html += &format!("text{count}</p>");
        }
        if depth > 0 {
            random_boxes(dice, depth - 1, count, html);
        }
        *html += "</div>";
    }
}

/// What the painter makes of a page when nothing is opened, and its areas are scrolled as far as the others.
fn drawn_at_once(doc: &mut BaseDocument, painting: &Painting) -> Vec<String> {
    let all: Vec<(NodeId, usize)> = (painting.panes.iter())
        .map(|pane| (pane.node, pane.scroll))
        .collect();
    for (node, scroll) in all {
        let above = paint_offset(doc, node);
        let node = doc.get_node_mut(node).unwrap();
        node.scroll_offset_mut().y = scroll as f64 * 16.0 - above;
    }
    let text = draw(doc, &Unfolded::default());
    assert!(text.panes.is_empty());
    look_of(&text)
}

fn paint_offset(doc: &BaseDocument, node: NodeId) -> f64 {
    let (above, _) = crate::unfold::reach(doc.get_node(node).unwrap());
    (above / 16.0).ceil() * 16.0
}

#[test]
fn areas_look_the_same_however_they_are_drawn() {
    let (mut areas, mut nested, mut steps) = (0, 0, 0);
    let mut failed: Vec<u64> = Vec::new();
    let only = std::env::var("SEED").ok().and_then(|it| it.parse().ok());
    for seed in only.map_or(1..=150, |it: u64| it..=it) {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut html = String::new();
        random_boxes(&mut dice, 3, &mut 0, &mut html);
        let mut doc = parse(&html);
        let unfolded = unfold(&mut doc);
        // Those that are open would not be in the other drawing.
        if !unfolded.areas.is_empty() {
            continue;
        }
        let mut painting = draw(&doc, &unfolded);
        areas += painting.panes.len();
        nested += painting
            .panes
            .iter()
            .filter(|it| it.outer.is_some())
            .count();
        for _ in 0..6 {
            if painting.panes.is_empty() {
                break;
            }
            let expected = drawn_at_once(&mut doc, &painting);
            let own = look_of(&painting);
            if own != expected {
                let mut rows = own.iter().zip(&expected).enumerate();
                let (row, (own, expected)) = rows.find(|(_, (own, other))| own != other).unwrap();
                println!("page {seed}, row {row}\n{own:?}\n{expected:?}");
                if only.is_some() {
                    let other = draw(&doc, &Unfolded::default()).grid.to_text();
                    println!("{html}\n{}\n---\n{other}", painting.grid.to_text());
                }
                failed.push(seed);
                break;
            }
            let index = dice.below(painting.panes.len());
            let last = painting.panes[index].last();
            painting.scroll_pane(index, dice.below(last + 2));
            steps += 1;
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
    assert!(
        areas > 100 && nested > 20 && steps > 300,
        "{areas} {nested} {steps}"
    );
}

fn lines(count: usize) -> String {
    (1..=count)
        .map(|line| format!("<p style='margin: 0'>line {line}</p>"))
        .collect()
}

#[test]
fn only_some_areas_scroll_by_themselves() {
    let area = |style: &str, count| {
        let lines = lines(count);
        format!("<div style='overflow: auto; {style}'>{lines}</div>")
    };
    let count = |html: &str| seen(html).0.panes.len();
    // Beside the text, what the page is about, and what would be longer than the screen.
    assert_eq!(
        count(&area("float: left; width: 160px; height: 96px", 9)),
        1
    );
    assert_eq!(count(&area("height: 100vh", 30)), 1);
    assert_eq!(count(&area("height: 64px", 30)), 1);
    // A short one in the text opens, and so does one with only a few cells.
    assert_eq!(count(&area("height: 64px", 8)), 0);
    assert_eq!(count(&area("height: 32px", 30)), 0);
    assert_eq!(count(&area("height: 160px; width: 64px", 30)), 0);
    // Nothing is out of sight here.
    assert_eq!(count(&area("height: 100vh", 3)), 0);
    // Dialogs and menus are open as a whole.
    for start in [
        "<dialog open",
        "<div role=dialog",
        "<ul role=menu",
        "<div popover=manual style='display: block'",
    ] {
        let html = format!("{start}>{}", area("height: 100px", 30));
        let (painting, text) = seen(&html);
        assert!(
            painting.panes.is_empty() && text.contains("line 30"),
            "{start}"
        );
    }
    let (painting, text) = seen(&(area("height: 100px", 30) + "after"));
    assert!(
        text.trim_end().ends_with("after") && !text.contains("line 8"),
        "{text}"
    );
    assert!(painting.whole().to_text().contains("line 30"));
}

#[test]
fn areas_in_dialogs_scroll_if_there_is_no_room() {
    let dialog = |rest: &str| {
        let lines = lines(9);
        seen(&format!(
            "<p>before</p>{rest}<div role=dialog style='position: fixed; top: 16px; width: 100%; background: navy'>
            <div style='overflow: auto; height: 80px'>{lines}</div><button>Agree</button></div>"
        ))
    };
    let (painting, text) = dialog("");
    assert!(painting.panes.is_empty() && text.contains("line 9"));
    // It would cover some of the page that could not be seen then.
    let page = "<p>page</p>".repeat(20);
    let (painting, text) = dialog(&page);
    assert!(
        painting.panes.len() == 1 && !text.contains("line 6"),
        "{text}"
    );
    assert!(text.contains("line 5") && text.contains("Agree"), "{text}");
    assert!(painting.whole().to_text().contains("line 9"));
}

#[test]
fn areas_have_names() {
    let name = |start: &str| {
        let html = format!(
            "<{start} style='height: 100vh; overflow: auto; display: block'>{}",
            lines(30)
        );
        seen(&html).0.panes[0].name.clone()
    };
    assert_eq!(name("nav"), "Menu");
    assert_eq!(name("nav aria-label=' Chapters '"), "Chapters");
    assert_eq!(name("div role=main"), "Main part");
    assert_eq!(name("div"), "");
    assert_eq!(
        name(&format!("div aria-label={}", "x".repeat(1000))).len(),
        60
    );
}

/// The process of a page can send anything.
#[test]
fn impossible_areas_are_refused() {
    let inner = format!(
        "<div style='height: 64px; overflow: auto'>{}</div>",
        lines(30)
    );
    let html = format!(
        "<div style='height: 100vh; overflow: auto'>{inner}{}</div>",
        lines(30)
    );
    let mut doc = parse(&html);
    let unfolded = unfold(&mut doc);
    let ground = Ground::white(COLS, true);
    let paint = || paint::paint(&doc, &Default::default(), None, &unfolded, ground);
    let painting = paint();
    assert!(painting.panes.len() == 2 && painting.is_valid());
    let mut copy = paint();
    copy.arrange();
    let changes: &[fn(&mut Painting)] = &[
        |it| it.page_rows = None,
        |it| it.page_rows = Some(usize::MAX),
        |it| it.page_rows = Some(it.panes[0].area.rows.end - 1),
        |it| it.panes.clear(),
        |it| it.panes.swap(0, 1),
        |it| it.panes.truncate(1),
        |it| it.panes[0].outer = Some(0),
        |it| it.panes[0].outer = Some(1),
        |it| it.panes[1].outer = Some(7),
        |it| it.panes[1].outer = None,
        |it| it.panes[0].rows.end = usize::MAX,
        |it| it.panes[0].rows.start = 0,
        |it| it.panes[1].rows.start = it.panes[0].rows.end - 1,
        |it| it.panes[0].scroll = usize::MAX,
        |it| it.panes[0].top = i64::MIN,
        |it| it.panes[0].top = i64::MAX,
        |it| it.panes[0].area.cols.end = COLS + 1,
        |it| it.panes[0].area.cols.start = COLS,
        |it| it.panes[0].area.rows.end = usize::MAX,
        |it| it.panes = vec![it.panes[0].clone(); 101],
    ];
    for (index, change) in changes.iter().enumerate() {
        let mut painting = paint();
        change(&mut painting);
        assert!(!painting.is_valid(), "{index}");
    }
    // Strange ones that are possible do no harm.
    for (height, top) in [(0, 0), (usize::MAX, 0), (3, -1_000_000), (3, 4_000_000_000)] {
        let mut painting = paint();
        painting.panes[0].height = height;
        painting.panes[0].scroll = 0;
        painting.panes[0].top = top;
        if painting.is_valid() {
            painting.arrange();
            for row in [0, 5, 20, 40, usize::MAX] {
                painting.scroll_pane(0, row);
                painting.scroll_pane(1, row);
                painting.reveal(row.min(50)..row.min(50) + 1);
                painting.show_at_top(row.min(50));
                painting.source(row, 0);
                let _ = painting.seen(row, 0..COLS);
            }
        }
    }
}

/// Some texts, boxes and areas, many of which stay in sight.
fn random_sticky_boxes(dice: &mut Dice, depth: usize, count: &mut usize, html: &mut String) {
    for _ in 0..3 + dice.below(3) {
        *count += 1;
        let color = dice.one(&["#fdf", "#dff", "#ffd", "#8f8"]);
        let index = dice.one(&["", "", "z-index: 1; ", "z-index: 3; "]);
        // Letters that stick out would have another color around them.
        let width = 8 * (8 + dice.below(40));
        let top = 16 * dice.below(3);
        let place = match dice.below(6) {
            0 | 1 => format!("position: sticky; top: {top}px; {index}"),
            2 => format!("position: relative; {index}"),
            3 => {
                let (top, left) = (16 * dice.below(20), 8 * dice.below(30));
                format!("position: absolute; top: {top}px; left: {left}px; {index}")
            }
            4 if depth > 0 => {
                let height = 16 * (4 + dice.below(5));
                format!("overflow: auto; height: {height}px; ")
            }
            _ => String::new(),
        };
        let is_area = place.starts_with("overflow");
        *html += &format!("<div style='background: {color}; width: {width}px; {place}'>");
        for _ in 0..1 + dice.below(if is_area { 24 } else { 3 }) {
            *count += 1;
            *html += &format!("<p style='margin: 0; white-space: nowrap'>text{count}</p>");
        }
        if depth > 0 && !place.contains("sticky") {
            *html += "<section>";
            random_sticky_boxes(dice, depth - 1, count, html);
            *html += "</section>";
        }
        *html += "</div>";
    }
}

/// Compares what is put together for the screen with what the painter makes of the same boxes further down.
#[test]
fn boxes_that_stay_in_sight_look_as_if_they_were_there() {
    let (mut moved, mut inner, mut failed) = (0, 0, Vec::new());
    let only = std::env::var("SEED").ok().and_then(|it| it.parse().ok());
    for seed in only.map_or(1..=200, |it: u64| it..=it) {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut html = String::new();
        random_sticky_boxes(&mut dice, 2, &mut 0, &mut html);
        let mut doc = parse(&html);
        let unfolded = unfold(&mut doc);
        if !unfolded.areas.is_empty() || unfolded.pins.is_empty() {
            continue;
        }
        let mut painting = draw(&doc, &unfolded);
        // A tall screen has room for more of them.
        let rows = 40;
        let mut without = Unfolded::default();
        without.panes.clone_from(&unfolded.panes);
        let mut starts = std::collections::HashMap::new();
        for _ in 0..5 {
            painting.look_at(dice.below(painting.height()), rows);
            let areas = painting.panes.iter().filter(|it| it.pin.is_none()).count();
            for index in 0..painting.panes.len() {
                if areas > 0 && painting.panes[index].pin.is_none() {
                    let last = painting.panes[index].last();
                    painting.scroll_pane(index, dice.below(last + 2));
                }
            }
            let shifts = painting.shifts();
            for (pane, shift) in painting.panes.iter().zip(&shifts) {
                if pane.pin.is_some() {
                    moved += usize::from(*shift > 0);
                    inner += usize::from(*shift > 0 && pane.outer.is_some());
                    let node = doc.get_node_mut(pane.node).unwrap();
                    let place = &mut node.unrounded_layout_mut().location.y;
                    let start = *starts.entry(pane.node).or_insert(*place);
                    *place = start + *shift as f32 * 16.0;
                }
            }
            let mut other = paint::paint(
                &doc,
                &Default::default(),
                None,
                &without,
                Ground::white(COLS, true),
            );
            other.scroll_like(&painting, |_| true);
            other.arrange();
            let (own, expected) = (look_of(&painting), look_of(&other));
            let height = own.len().min(expected.len());
            if own[..height] != expected[..height] {
                let mut rows = own.iter().zip(&expected).enumerate();
                let (row, (one, two)) = rows.find(|(_, (own, other))| own != other).unwrap();
                println!("page {seed}, row {row}\n{one:?}\n{two:?}");
                if only.is_some() {
                    let top = painting.view.top;
                    println!(
                        "{html}\n{shifts:?} {top}\n{}\n---\n{}",
                        painting.grid.to_text(),
                        other.grid.to_text()
                    );
                }
                failed.push(seed);
                break;
            }
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
    assert!(moved > 200 && inner > 20, "{moved} {inner}");
}

#[test]
fn impossible_boxes_with_another_width_are_refused() {
    let html = format!(
        "<div style='height: 64px; overflow: auto'>{}<pre>{}</pre></div>{}",
        lines(5),
        "word ".repeat(40),
        lines(30)
    );
    let mut doc = parse(&html);
    let unfolded = unfold(&mut doc);
    let ground = Ground::white(COLS, true);
    let paint = || paint::paint(&doc, &Default::default(), None, &unfolded, ground);
    assert!(paint().is_valid() && paint().sliders.len() == 1);
    let changes: &[fn(&mut Painting)] = &[
        |it| it.sliders[0].area.cols.end = COLS + 1,
        |it| it.sliders[0].area.rows.end = usize::MAX,
        |it| it.sliders[0].area.rows.start = usize::MAX,
        |it| it.sliders[0].col = 1,
        |it| it.sliders[0].last = usize::MAX,
        |it| it.sliders = vec![it.sliders[0].clone(); 1001],
    ];
    for (index, change) in changes.iter().enumerate() {
        let mut painting = paint();
        change(&mut painting);
        assert!(!painting.is_valid(), "{index}");
    }

    let originals = Originals::from([(paint().sliders[0].node, 3)]);
    let lifts = Lifts::default();
    let unfolded = Unfolded::with_panes(&mut doc, &FrameRows::new(), lifts, &originals, true);
    let paint = || paint::paint(&doc, &Default::default(), None, &unfolded, ground);
    assert!(paint().is_valid() && paint().wide_texts.len() == 1);
    let changes: &[fn(&mut Painting)] = &[
        |it| it.wide_texts[0].area.cols.end = COLS + 1,
        |it| it.wide_texts[0].area.rows.end = usize::MAX,
        |it| it.wide_texts[0].area.rows.start = usize::MAX,
        |it| it.wide_texts[0].col = usize::MAX,
        |it| it.wide_texts[0].grid = it.grid.clone(),
        |it| it.wide_texts[0].grid.cols = 100_000,
        |it| it.wide_texts[0].grid.smuggle("\x1b[2J"),
        |it| it.wide_texts = vec![it.wide_texts[0].clone(); 2],
    ];
    for (index, change) in changes.iter().enumerate() {
        let mut painting = paint();
        change(&mut painting);
        assert!(!painting.is_valid(), "wide text {index}");
    }
}

#[test]
fn impossible_boxes_that_stay_in_sight_are_refused() {
    let html = format!(
        "<h2 style='position: sticky; top: 0; font-size: 16px; margin: 0'>Name</h2>{}",
        lines(30)
    );
    let mut doc = parse(&html);
    let unfolded = unfold(&mut doc);
    let ground = Ground::white(COLS, true);
    let paint = || paint::paint(&doc, &Default::default(), None, &unfolded, ground);
    assert!(paint().is_valid() && paint().panes.len() == 1);
    let changes: &[fn(&mut Painting)] = &[
        |it| it.panes[0].pin.as_mut().unwrap().above = usize::MAX,
        |it| it.panes[0].pin.as_mut().unwrap().above = 0,
        |it| it.panes[0].pin.as_mut().unwrap().inset = usize::MAX,
        |it| it.panes[0].top = 5,
        |it| it.panes[0].rows.end = it.panes[0].rows.start,
        |it| it.panes[0].outer = Some(0),
        |it| it.panes[0].area.rows.end = usize::MAX,
        |it| it.panes = vec![it.panes[0].clone(); 301],
    ];
    for (index, change) in changes.iter().enumerate() {
        let mut painting = paint();
        change(&mut painting);
        assert!(!painting.is_valid(), "{index}");
    }
    // These can be there, and do no harm.
    for (limit, inset) in [
        (usize::MAX, 0),
        (0, 0),
        (usize::MAX, u32::MAX as usize),
        (3, 2),
    ] {
        let mut painting = paint();
        let pin = painting.panes[0].pin.as_mut().unwrap();
        (pin.limit, pin.inset) = (limit, inset);
        assert!(painting.is_valid());
        painting.arrange();
        for (top, rows) in [(0, 10), (15, 10), (usize::MAX / 4, 10), (30, 0), (5, 400)] {
            painting.look_at(top, rows);
            let row = painting.whole().height() - 2;
            let _ = (painting.reveal(row..row + 1), painting.show_at_top(row));
            let _ = (painting.is_ahead(row, top), painting.source(20, 0));
        }
    }
}
