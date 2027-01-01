//! Shows boxes in their original width as a person would.

use crossterm::event::MouseEventKind;

use super::*;
use crate::viewer::area_tests::{lines, live, mouse, show};
use crate::viewer::live_tests::screen;
use crate::viewer::tests::{cells, press, press_key, scroll};

/// A line of code with 100 letters, in words of ten.
fn code() -> String {
    let words = (0..10).map(|number| format!("{number}abcdefgh "));
    words.collect()
}

/// What is on screen, without what is empty.
fn seen(viewer: &Viewer) -> Vec<String> {
    let rows = cells(viewer).into_iter().take(viewer.rows);
    let rows = rows.map(|row| String::from_iter(row).trim_end().to_owned());
    rows.filter(|row| !row.is_empty()).collect()
}

fn message(viewer: &Viewer) -> &str {
    viewer.message.as_deref().unwrap_or_default()
}

#[test]
fn code_can_have_its_original_width() {
    for style in ["overflow-x: auto", ""] {
        let html = format!("<pre style='{style}'>{}\nshort</pre><p>end", code());
        let mut viewer = show(&html);
        let wrapped = seen(&viewer);
        assert_eq!(wrapped.len(), 4, "{style}");
        assert_eq!(wrapped[1], "  8abcdefgh 9abcdefgh");

        press(&mut viewer, "W");
        assert_eq!(message(&viewer), "< and > scroll this box sideways");
        let start = format!("{}7abcdefgh", &code()[..70]);
        assert_eq!(seen(&viewer), [&start, "short", "end"], "{style}");
        press(&mut viewer, "<");
        assert_eq!(seen(&viewer)[0], start);
        press(&mut viewer, ">");
        assert_eq!(seen(&viewer), [&format!("…{}", &code()[21..99]), "end"]);
        press(&mut viewer, "<");
        assert_eq!(seen(&viewer), [&start, "short", "end"]);
        press(&mut viewer, "W");
        assert_eq!(seen(&viewer), wrapped, "{style}");
    }
}

#[test]
fn dots_show_where_something_is_cut_off() {
    let html = format!("<pre>{}\nshort</pre>", "x".repeat(200));
    let mut viewer = show(&html);
    press(&mut viewer, "W");
    assert_eq!(seen(&viewer), [&format!("{}…", "x".repeat(79)), "short"]);
    press(&mut viewer, ">");
    assert_eq!(seen(&viewer), [format!("…{}…", "x".repeat(78))]);
    press(&mut viewer, ">>");
    assert_eq!(seen(&viewer), [format!("…{}", "x".repeat(79))]);
}

#[test]
fn tables_can_have_their_original_width() {
    let cells = |name: &str| -> String {
        let cells = (0..12).map(|cell| format!("<td>{name}{cell}abcdef"));
        cells.collect()
    };
    for style in ["", "display: block; overflow: auto"] {
        let html = format!(
            "<style>td {{ padding: 0 8px 0 0 }}</style><table style='border-spacing: 0; {style}'><tr>{}<tr>{}</table>end",
            cells("a"),
            cells("b")
        );
        let mut viewer = show(&html);
        let wrapped = seen(&viewer);
        assert!(wrapped.len() > 3, "{style} {wrapped:?}");
        press(&mut viewer, "W");
        let rows = seen(&viewer);
        assert_eq!(rows.len(), 3, "{style} {rows:?}");
        assert!(rows[0].starts_with("a0abcdef a1abcdef ") && rows[0].contains("a7abcdef"));
        press(&mut viewer, ">>>");
        let rows = seen(&viewer);
        assert!(rows[1].ends_with("b10abcdef b11abcdef"), "{style} {rows:?}");
        press(&mut viewer, "W");
        assert_eq!(seen(&viewer), wrapped, "{style}");
    }
}

#[test]
fn several_boxes_get_labels() {
    let html = format!(
        "<pre>{0}</pre><p>text<pre>{0}</pre>{1}",
        code(),
        lines("line", 30)
    );
    let mut viewer = show(&html);
    let wrapped = seen(&viewer);
    press(&mut viewer, ">");
    assert_eq!(message(&viewer), "W shows a box in its original width");
    press(&mut viewer, "W");
    let Mode::Hints(hints) = &viewer.mode else {
        panic!()
    };
    assert_eq!(
        (hints.labels.len(), hints.labels[1].text.as_str()),
        (2, "a")
    );
    assert!(viewer.status().left.contains("  (Esc to cancel)"));
    press(&mut viewer, "a");
    let rows = seen(&viewer);
    assert_eq!((&rows[..3], rows[4].as_str()), (&wrapped[..3], "line 1"));
    // The wheel only moves what is under the mouse.
    mouse(&mut viewer, MouseEventKind::ScrollRight, (5, 0));
    assert_eq!(seen(&viewer), rows);
    mouse(&mut viewer, MouseEventKind::ScrollRight, (5, 3));
    assert_eq!(seen(&viewer)[3], format!("…{}…", &code()[5..83]));
    // Out of sight, there is nothing for the keys.
    press(&mut viewer, "G>");
    assert_eq!(message(&viewer), "Nothing on this screen scrolls sideways");
    press(&mut viewer, "W");
    assert_eq!(
        message(&viewer),
        "Nothing on this screen has another width on the page"
    );
}

#[test]
fn boxes_keep_their_width_when_the_page_is_laid_out_again() {
    let html = format!(
        "{}<pre>{}</pre>{}",
        lines("before", 20),
        code(),
        lines("line", 30)
    );
    let mut viewer = show(&html);
    press(&mut viewer, "/0abc");
    press_key(&mut viewer, KeyCode::Enter);
    press(&mut viewer, "W>");
    let top = scroll(&viewer);
    assert!(top > 0);
    let before = seen(&viewer);
    assert!(before.iter().any(|row| row.contains("9abcdefgh")));
    viewer.refresh();
    assert_eq!((scroll(&viewer), seen(&viewer)), (top, before));
    viewer.event(Event::Resize(60, 10));
    viewer.fit_page();
    viewer.catch_up(None);
    let rows = seen(&viewer);
    assert!(
        rows.iter().any(|row| row.contains("5abcdefgh"))
            && !rows.iter().any(|row| row.contains("0abc")),
        "{rows:?}"
    );
}

#[test]
fn boxes_that_would_push_others_aside_have_room() {
    // Without a width of its own, the column would be as wide as the code.
    let html = format!(
        "<div style='display: grid; grid-template-columns: 80px 1fr'><p>menu<div><p>text<pre style='overflow: auto'>{}</pre></div></div>",
        code()
    );
    let mut viewer = show(&html);
    press(&mut viewer, "W");
    let rows = seen(&viewer);
    assert_eq!(rows.len(), 3, "{rows:?}");
    press(&mut viewer, ">");
    assert!(seen(&viewer)[2].ends_with("9abcdefgh"));
}

#[test]
fn boxes_in_areas_are_only_there_if_they_can_be_seen() {
    let html = format!(
        "<div style='height: 100vh; overflow: auto'>{}<pre>{}</pre>{}</div>",
        lines("before", 10),
        code(),
        lines("after", 20)
    );
    let mut viewer = show(&html);
    press(&mut viewer, "W");
    assert_eq!(
        message(&viewer),
        "Nothing on this screen has another width on the page"
    );
    press(&mut viewer, "jjjjW>");
    let rows = seen(&viewer);
    assert!(
        rows[6].starts_with('…') && rows[6].contains("9abcdefgh"),
        "{rows:?}"
    );
    assert_eq!(&rows[7][..7], "after 1");
    mouse(&mut viewer, MouseEventKind::ScrollLeft, (5, 5));
    assert_eq!(seen(&viewer), rows);
    mouse(&mut viewer, MouseEventKind::ScrollLeft, (5, 6));
    assert!(seen(&viewer)[6].starts_with(&format!("…{}", &code()[17..60])));
}

#[test]
fn scripts_learn_that_the_user_has_scrolled_sideways() {
    let html = format!(
        "<style>* {{ margin: 0 }}</style><pre id=box style='overflow-x: auto'>{0}</pre><pre>{0}</pre><p id=out>start</p>\
         <script>box.onscroll = () => out.textContent = `at ${{box.scrollLeft}} of ${{box.scrollWidth}}`</script>",
        code()
    );
    let mut session = live(Box::leak(html.into_boxed_str()));
    session.until("the page", |viewer| screen(viewer).contains("start"));
    let wrapped = seen(&session.viewer);
    press(&mut session.viewer, "Ws");
    session.until("the first box", |viewer| {
        seen(viewer).len() + 1 == wrapped.len()
    });
    press(&mut session.viewer, ">");
    session.until("the event", |viewer| {
        seen(viewer).contains(&"at 160 of 800".into())
    });
    assert!(seen(&session.viewer)[0].ends_with("9abcdefgh"));
    // The other one does not scroll on the page, which knows nothing of this.
    press(&mut session.viewer, "Wa");
    session.until("the other box", |viewer| {
        seen(viewer).len() + 2 == wrapped.len()
    });
    press(&mut session.viewer, ">");
    session.until("its end", |viewer| seen(viewer)[1].ends_with("9abcdefgh"));
    assert!(seen(&session.viewer).contains(&"at 160 of 800".into()));
}

#[test]
fn lines_of_tables_have_no_dots() {
    let cells = "<td>abcdefghijkl".repeat(12);
    let html = format!(
        "<style>table {{ border-collapse: collapse }} td {{ border: 1px solid }}</style><table><tr>{cells}<tr>{cells}</table>"
    );
    let mut viewer = show(&html);
    press(&mut viewer, "W>");
    let rows = seen(&viewer);
    assert!(rows.iter().any(|row| row.contains("abcdefghijkl")));
    for row in rows.iter().filter(|row| row.contains('…')) {
        assert!(row.contains("abcdefghijkl"), "{rows:?}");
    }
}

/// The text on screen that the search has got to.
fn current(viewer: &Viewer) -> Option<String> {
    let find = viewer.tab.find.as_ref()?;
    let found = &find.found[find.current?];
    let page = viewer.page()?;
    let page = page.borrow();
    let parts = found.parts.iter().map(|(row, cols)| {
        let (row, cols) = page.painting.seen(*row, cols.clone()).unwrap_or_default();
        page.painting.grid.text_in(row, cols)
    });
    assert_eq!(found.beside, None);
    Some(parts.collect::<Vec<_>>().join("|"))
}

#[test]
fn the_search_knows_all_that_is_in_a_wide_box() {
    for style in ["overflow-x: auto; padding: 0 16px; border: 1px solid", ""] {
        let html = format!(
            "<p>9ABCD before<pre style='margin: 0 40px; {style}'>{}\n8abc 9abcd</pre><p>9abcd after",
            code()
        );
        let mut viewer = show(&html);
        press(&mut viewer, "W");
        let before = seen(&viewer);
        assert!(!before.iter().any(|row| row.contains("9abcdefgh")));

        press(&mut viewer, "/9abcd");
        assert_eq!(viewer.tab.find.as_ref().unwrap().found.len(), 4, "{style}");
        assert_eq!(current(&viewer).unwrap(), "9ABCD");
        assert_eq!(seen(&viewer), before);
        // Only what can be seen has a color.
        let marked = viewer.marked();
        assert_eq!(marked.len(), 3);
        press_key(&mut viewer, KeyCode::Enter);
        press(&mut viewer, "n");
        assert_eq!(current(&viewer).unwrap(), "9abcd");
        let moved = seen(&viewer);
        assert!(moved[1].contains("9abcdefgh"), "{moved:?}");
        // The next one is at the start of its line, and the box goes back to it.
        press(&mut viewer, "n");
        assert_eq!(current(&viewer).unwrap(), "9abcd");
        assert_eq!(seen(&viewer), before, "{style}");
        press(&mut viewer, "n");
        assert!(seen(&viewer)[3].starts_with("9abcd after"));
        assert_eq!(viewer.tab.find.as_ref().unwrap().current, Some(3));
        press(&mut viewer, "NN");
        assert_eq!(viewer.tab.find.as_ref().unwrap().current, Some(1));
        assert_eq!(seen(&viewer), moved);
        // The user can still look at something else.
        press(&mut viewer, "<<");
        assert_eq!(seen(&viewer), before);
        press(&mut viewer, "n");
        assert_eq!(viewer.tab.find.as_ref().unwrap().current, Some(2));
    }
}

#[test]
fn a_search_that_the_user_ends_leaves_wide_boxes_where_they_were() {
    let html = format!("<pre>{}</pre><p>text", code());
    let mut viewer = show(&html);
    press(&mut viewer, "W");
    let before = seen(&viewer);
    press(&mut viewer, "/9abc");
    assert!(seen(&viewer)[0].starts_with('…'));
    press_key(&mut viewer, KeyCode::Esc);
    assert_eq!(seen(&viewer), before);
    // Wrapped again, nothing is out of sight.
    press(&mut viewer, "W/9abc");
    assert_eq!(current(&viewer).unwrap(), "9abc");
    assert!(
        viewer
            .page()
            .unwrap()
            .borrow()
            .painting
            .wide_texts
            .is_empty()
    );
}

#[test]
fn wide_boxes_are_searched_in_areas_and_on_pages_with_scripts() {
    let html = format!(
        "<style>* {{ margin: 0 }}</style><div style='height: 100vh; overflow: auto'>{}<pre style='overflow-x: auto' id=box>{}</pre>{}<p id=out>start</p></div>\
         <script>box.onscroll = () => out.textContent = `at ${{box.scrollLeft}}`</script>",
        lines("before", 5),
        code(),
        lines("after", 30)
    );
    let mut session = live(Box::leak(html.into_boxed_str()));
    session.until("the page", |viewer| screen(viewer).contains("before 1"));
    press(&mut session.viewer, "W");
    session.until("the box", |viewer| {
        screen(viewer).contains("7abcdefgh") && !screen(viewer).contains("8abcdefgh")
    });
    press(&mut session.viewer, "jjjjjjjjjj/9abcdef");
    press_key(&mut session.viewer, KeyCode::Enter);
    session.until("the text", |viewer| screen(viewer).contains("9abcdefgh"));
    assert_eq!(current(&session.viewer).unwrap(), "9abcdef");
    // The page tells what has changed out of sight a little later.
    session.until("the whole page", |viewer| {
        let page = viewer.page().unwrap();
        let text = page.borrow().painting.whole().to_text();
        text.contains("at 16")
    });
    press(&mut session.viewer, "/at 1");
    session.until("the event", |viewer| screen(viewer).contains("at 16"));
}

/// Whatever a box shows is at the same place in what the search reads.
#[test]
fn the_search_reads_what_wide_boxes_show() {
    let code = || code().repeat(3);
    let cells = |tag: &str, more: &str| -> String {
        let cells = (0..14).map(|cell| format!("<{tag}{more}>name {cell} abc def</{tag}>"));
        cells.collect()
    };
    let table = format!(
        "<tr>{}<tr>{}<tr><td colspan=3>one<td><button>press</button>",
        cells("th", " style='white-space: nowrap'"),
        cells("td", " style='max-width: 80px'")
    );
    let pages = [
        format!("<pre>{0}\n\n  {0}</pre>", code()),
        format!(
            "<pre style='padding: 16px 24px; border: 2px solid; margin: 20px 37px'>{}</pre>",
            code()
        ),
        format!(
            "<pre style='overflow: auto; text-overflow: ellipsis; border-radius: 8px'><code>a <b>{}</b>\nb</code></pre>",
            code()
        ),
        format!("<table>{table}</table>"),
        format!("<table style='border-collapse: collapse' border=1>{table}</table>"),
        format!("<div style='overflow: auto; margin-left: 11px'><table>{table}</table></div>"),
        format!(
            "<div style='overflow: auto; white-space: nowrap'>{} <i style='position: absolute'>x</i> {0}</div>",
            code()
        ),
        format!(
            "<div style='display: flex'><p style='flex: none'>menu<pre style='overflow: auto; flex: 1; min-width: 0'>{}</pre></div>",
            code()
        ),
        format!(
            "<div style='height: 64px; overflow: auto'><pre>{}</pre>{}</div>",
            code(),
            lines("a", 9)
        ),
    ];
    for html in pages {
        let mut viewer = show(&html);
        press(&mut viewer, "W");
        let mut cols = Vec::new();
        for step in ["", ">", ">", ">", ">", "<", "<"] {
            press(&mut viewer, step);
            let page = viewer.page().unwrap();
            let page = page.borrow();
            let [text] = &page.painting.wide_texts[..] else {
                panic!("{html}");
            };
            assert!(text.is_valid());
            cols.push(text.col);
            for row in text.area.rows.clone() {
                // The search does not need the lines around boxes, and letters at the edges can be cut off.
                let letters = |text: String| {
                    let text = text.replace(|c: char| !c.is_ascii(), " ");
                    text[1..text.len() - 1].to_owned()
                };
                let shown = page.painting.whole().text_in(row, text.area.cols.clone());
                let read = text.grid.text_in(row - text.area.rows.start, text.seen());
                let (shown, read) = (letters(shown), letters(read));
                assert_eq!(shown, read, "{html}\nrow {row}, {}", text.col);
            }
        }
        cols.dedup();
        assert!(cols.len() > 3, "{html} {cols:?}");
    }
}
