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
