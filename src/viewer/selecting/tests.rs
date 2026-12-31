use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

use super::*;
use crate::viewer::frame_tests::{has_all, open_plain, serve_pages};
use crate::viewer::live_tests::{Session, screen};
use crate::viewer::tests::{loading, press, press_key, show, viewer};

/// A page with two columns that is higher than the screen, which has nine rows for it.
fn page() -> Viewer {
    let mut viewer = viewer();
    let rows: String = (3..20).map(|row| format!("<p>row {row}")).collect();
    let html = format!(
        "<style>* {{ margin: 0 }}</style><div style='display: flex'><div style='width: 240px'>\
         <h1>Title here</h1><p>Some <a href=/link>linked words</a> and more</p>{rows}</div>\
         <div>Side<br>bar</div></div><p>End"
    );
    show(&mut viewer, "https://a.test/", &html);
    viewer
}

fn copied(viewer: &mut Viewer) -> String {
    let (clip, text) = viewer.copied.take().expect("nothing is copied");
    assert_eq!(clip, Clip::Board);
    text
}

fn mouse(viewer: &mut Viewer, kind: MouseEventKind, col: usize, row: usize) {
    viewer.event(Event::Mouse(MouseEvent {
        kind,
        column: col as u16,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    }));
    viewer.go_on_selecting();
}

/// Drags the mouse over some cells, and gives what a middle click would paste then.
fn drag(viewer: &mut Viewer, cells: &[(usize, usize)]) -> Option<String> {
    let (first, last) = (cells[0], cells[cells.len() - 1]);
    mouse(
        viewer,
        MouseEventKind::Down(MouseButton::Left),
        first.0,
        first.1,
    );
    for (col, row) in &cells[1..] {
        mouse(viewer, MouseEventKind::Drag(MouseButton::Left), *col, *row);
    }
    mouse(
        viewer,
        MouseEventKind::Up(MouseButton::Left),
        last.0,
        last.1,
    );
    let (clip, text) = viewer.copied.take()?;
    assert_eq!(clip, Clip::Selection);
    Some(text)
}

/// The texts on screen that have the color of a selection.
fn colored(viewer: &Viewer) -> Vec<String> {
    let color = &viewer.palette.selected;
    let frame = viewer.frame();
    // Links and what is beside them are written one after the other.
    let frame = frame.replace(color, "\u{1}");
    let mut texts: Vec<String> = Vec::new();
    let mut goes_on = false;
    for part in frame.split('\u{1}').skip(1) {
        let (text, rest) = part.split_once('\x1b').unwrap_or((part, ""));
        match texts.last_mut().filter(|_| goes_on) {
            Some(last) => last.push_str(text),
            None => texts.push(text.into()),
        }
        goes_on = rest.is_empty();
    }
    texts
}

fn left(viewer: &Viewer) -> String {
    viewer.status().left.trim().to_owned()
}

#[test]
fn text_is_selected_with_a_cursor() {
    let mut viewer = page();
    press(&mut viewer, "V");
    assert_eq!(viewer.cursor_place(), Some((0, 0)));
    assert!(viewer.frame().ends_with("\x1b[1;1H\x1b[?25h"));
    let help = "Select text  (v: from here, V: paragraph, Esc: end)";
    assert_eq!(left(&viewer), help);
    press(&mut viewer, "y");
    assert_eq!(
        viewer.message.as_deref(),
        Some("Press v first, and go to where the text ends")
    );
    press(&mut viewer, "jwve");
    assert_eq!(colored(&viewer), ["linked"]);
    assert_eq!(
        left(&viewer),
        "6 letters  (y: copy, o: other end, Esc: end)"
    );
    press(&mut viewer, "we");
    assert_eq!(colored(&viewer), ["linked words"]);
    press(&mut viewer, "obk");
    assert_eq!(colored(&viewer), ["Title here", "Some linked words"]);
    press(&mut viewer, "y");
    assert_eq!(copied(&mut viewer), "Title here\nSome linked words");
    assert_eq!(viewer.message.as_deref(), Some("Copied 27 letters"));
    assert!(matches!(viewer.mode, Mode::Normal) && colored(&viewer).is_empty());

    // The whole paragraph, and then those below it.
    press(&mut viewer, "VjV");
    assert_eq!(colored(&viewer), ["Some linked words and more"]);
    press(&mut viewer, "}V\n");
    assert_eq!(copied(&mut viewer), "Some linked words and more\nrow 3");
    press(&mut viewer, "Vv\x1b");
    assert!(viewer.selection.is_none() && viewer.copied.is_none());
}

#[test]
fn the_page_scrolls_with_the_cursor() {
    let mut viewer = page();
    press(&mut viewer, "V8j");
    press_key(&mut viewer, KeyCode::PageDown);
    assert_eq!((viewer.top(), viewer.cursor_place()), (0, Some((8, 0))));
    press(&mut viewer, "vjj");
    assert_eq!((viewer.top(), viewer.cursor_place()), (2, Some((8, 0))));
    press(&mut viewer, "G");
    assert_eq!((viewer.top(), viewer.cursor_place()), (11, Some((8, 2))));
    let control = |c| Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    viewer.event(control('u'));
    viewer.event(control('u'));
    viewer.event(control('u'));
    viewer.event(control('d'));
    assert_eq!((viewer.top(), viewer.cursor_place()), (7, Some((4, 2))));
    // The wheel only looks around, and the next step leads back.
    mouse(&mut viewer, MouseEventKind::ScrollUp, 0, 0);
    mouse(&mut viewer, MouseEventKind::ScrollUp, 0, 0);
    assert_eq!((viewer.top(), viewer.cursor_place()), (1, None));
    press(&mut viewer, "0j");
    assert_eq!((viewer.top(), viewer.cursor_place()), (4, Some((8, 0))));
    press(&mut viewer, "y");
    assert_eq!(copied(&mut viewer), "row 9\nrow 10\nrow 11\nrow 12\nr");
}

#[test]
fn selecting_starts_at_the_place_that_was_found() {
    let mut viewer = page();
    press(&mut viewer, "/words\nVve");
    assert_eq!(colored(&viewer), ["words"]);
    press(&mut viewer, "\x1b\x1bjjVve");
    assert_eq!(colored(&viewer), ["row"]);
    let mut empty = Viewer::new(80, 10, Loader::forgetful());
    press(&mut empty, "V");
    assert_eq!(
        empty.message.as_deref(),
        Some("There is no text on this page")
    );
    show(
        &mut empty,
        "https://a.test/",
        "<p style='margin-top: 800px'>Below",
    );
    press(&mut empty, "V");
    assert_eq!(
        empty.message.as_deref(),
        Some("There is no text on this screen")
    );
    assert!(matches!(empty.mode, Mode::Normal));
}

#[test]
fn text_is_selected_with_the_mouse() {
    let mut viewer = page();
    // Along the column, and not across the side bar. A part of a link counts, too.
    let text = drag(&mut viewer, &[(6, 0), (20, 0), (8, 1)]).unwrap();
    assert_eq!(text, "here\nSome link");
    assert_eq!(colored(&viewer), ["here", "Some link"]);
    assert_eq!(left(&viewer), "13 letters  (y: copy, Esc: end)");
    assert_eq!(loading(&viewer), None);
    // The user can go on reading meanwhile.
    press(&mut viewer, "j");
    assert_eq!(
        (viewer.top(), colored(&viewer)),
        (1, vec!["Some link".to_owned()])
    );
    press(&mut viewer, "y");
    assert_eq!(copied(&mut viewer), "here\nSome link");
    assert!(viewer.selection.is_none());

    // From the end to the start, and then with the keys.
    press(&mut viewer, "g");
    assert_eq!(drag(&mut viewer, &[(9, 1), (6, 1)]).unwrap(), "inke");
    press(&mut viewer, "Vhy");
    assert_eq!(copied(&mut viewer), "linke");
    drag(&mut viewer, &[(0, 0), (4, 0)]);
    let y = screen(&viewer)
        .lines()
        .last()
        .unwrap()
        .find("y: copy")
        .unwrap();
    mouse(&mut viewer, MouseEventKind::Down(MouseButton::Left), y, 9);
    mouse(&mut viewer, MouseEventKind::Up(MouseButton::Left), y, 9);
    assert_eq!(copied(&mut viewer), "Title");
}

#[test]
fn clicks_are_still_clicks() {
    let mut viewer = page();
    // The hand has moved a bit.
    assert_eq!(drag(&mut viewer, &[(6, 1), (7, 1), (8, 1)]), None);
    assert_eq!(loading(&viewer).unwrap().0, "https://a.test/link");
    let mut viewer = page();
    drag(&mut viewer, &[(0, 0), (4, 0)]);
    assert!(viewer.selection.is_some());
    assert_eq!(drag(&mut viewer, &[(6, 1)]), None);
    assert!(viewer.selection.is_none() && loading(&viewer).is_some());
    // Outside of the page, nothing is selected.
    let mut viewer = page();
    assert_eq!(drag(&mut viewer, &[(0, 9), (5, 9), (5, 3)]), None);
    press(&mut viewer, "h");
    assert_eq!(drag(&mut viewer, &[(0, 0), (9, 0)]), None);
    assert!(viewer.selection.is_none() && matches!(viewer.mode, Mode::List(_)));
}

#[test]
fn the_page_scrolls_when_the_mouse_leaves_it() {
    let mut viewer = page();
    mouse(&mut viewer, MouseEventKind::Down(MouseButton::Left), 0, 7);
    mouse(&mut viewer, MouseEventKind::Drag(MouseButton::Left), 4, 8);
    assert_eq!(viewer.drag_direction(), None);
    mouse(&mut viewer, MouseEventKind::Drag(MouseButton::Left), 4, 9);
    for top in 1..=3 {
        assert_eq!(viewer.drag_direction(), Some(1));
        viewer.scroll_for_drag();
        assert_eq!(viewer.top(), top);
    }
    mouse(&mut viewer, MouseEventKind::Up(MouseButton::Left), 4, 9);
    assert_eq!(viewer.drag_direction(), None);
    let (_, text) = viewer.copied.take().unwrap();
    assert_eq!(text, "row 8\nrow 9\nrow 10\nrow 11\nrow 1");
    // It ends at the first and at the last row of the page.
    mouse(&mut viewer, MouseEventKind::Down(MouseButton::Left), 4, 5);
    mouse(&mut viewer, MouseEventKind::Drag(MouseButton::Left), 0, 0);
    let mut count = 0;
    while viewer.drag_direction().is_some() {
        viewer.scroll_for_drag();
        count += 1;
    }
    assert_eq!((count, viewer.top()), (3, 0));
    // Nobody has told that the button is up.
    mouse(&mut viewer, MouseEventKind::Moved, 40, 5);
    assert!(viewer.drag.is_none() && viewer.copied.is_some());
}

#[test]
fn text_in_a_field_is_not_a_part_of_the_page() {
    let mut viewer = viewer();
    let html = "<style>* { margin: 0 }</style><input value=typed size=20><p>Text";
    show(&mut viewer, "https://a.test/", html);
    press_key(&mut viewer, KeyCode::Tab);
    assert_eq!(drag(&mut viewer, &[(0, 0), (3, 0)]), None);
    assert!(matches!(viewer.mode, Mode::Edit { .. }));
    assert_eq!(drag(&mut viewer, &[(0, 1), (3, 1)]).unwrap(), "Text");
    assert!(matches!(viewer.mode, Mode::Normal));
}

#[test]
fn a_selection_belongs_to_a_page() {
    let mut viewer = page();
    drag(&mut viewer, &[(0, 0), (4, 0)]);
    show(&mut viewer, "https://a.test/other", "<p>Title here");
    assert!(viewer.selected().is_none() && colored(&viewer).is_empty());
    viewer.go_on_selecting();
    assert!(viewer.selection.is_none());
}

#[test]
fn a_selection_stays_when_the_window_changes() {
    let mut viewer = page();
    press(&mut viewer, "Vjwwv}y");
    let before = copied(&mut viewer);
    press(&mut viewer, "Vjwwv}");
    viewer.event(Event::Resize(16, 10));
    viewer.fit_page();
    viewer.go_on_selecting();
    assert_eq!(viewer.page().unwrap().borrow().painting.grid.cols, 16);
    press(&mut viewer, "y");
    assert_eq!(copied(&mut viewer), before);
}

#[test]
fn the_terminal_does_not_get_too_much_text() {
    let mut viewer = viewer();
    let text = "word ".repeat(LONGEST_COPY / 5 + 1);
    show(&mut viewer, "https://a.test/", &format!("<p>{text}"));
    press(&mut viewer, "VVy");
    let message = Some("This is too much text to copy at once");
    assert_eq!(
        (viewer.message.as_deref(), &viewer.copied),
        (message, &None)
    );
    // The user can select less.
    press(&mut viewer, "by");
    assert_eq!(copied(&mut viewer).len(), LONGEST_COPY / 5 * 5 + 1);
}

#[test]
fn a_selection_follows_what_scripts_change() {
    let server = serve_pages(&[(
        "/",
        "<style>* { margin: 0 }</style><div id=top></div><p>One <b>two</b> three<p id=last>Four five\
         <button id=add>Add</button> <button id=remove>Remove</button><script>\
         const at = id => document.getElementById(id);\
         add.onclick = () => at('top').innerHTML = '<p>New</p>'.repeat(3);\
         remove.onclick = () => at('last').firstChild.data = 'Now six ';</script>",
    )]);
    let mut session = Session::open(&server);
    session.until_shown("Four five");
    assert_eq!(
        drag(&mut session.viewer, &[(4, 0), (3, 1)]).unwrap(),
        "two three\nFour"
    );
    let click = |session: &mut Session, name: &str| {
        let page = session.viewer.page().unwrap();
        let grid = |row| page.borrow().painting.grid.text_in(row, 0..80);
        let (row, col) = (0..9)
            .find_map(|row| Some((row, grid(row).find(name)?)))
            .unwrap();
        let _guard = session.runtime.enter();
        session
            .viewer
            .pick(session.viewer.spot_at(Place { row, col }).unwrap());
    };
    click(&mut session, "Add");
    session.until_shown("New");
    session.viewer.go_on_selecting();
    assert_eq!(colored(&session.viewer), ["two three", "Four"]);
    assert_eq!(
        session.viewer.selected().unwrap().cells().next(),
        Some((3, 4..13))
    );
    // The end is gone, and Ocelot does not guess what the user would want instead.
    click(&mut session, "Remove");
    session.until_shown("Now six");
    session.viewer.go_on_selecting();
    assert!(session.viewer.selection.is_none());
    let message = "The page has changed, and the text is gone";
    assert_eq!(session.viewer.message.as_deref(), Some(message));
}

#[test]
fn text_in_frames_can_be_selected() {
    let server = serve_pages(&[
        (
            "/",
            "<style>* { margin: 0 }</style><p>Above<iframe src=/in></iframe><p>Below",
        ),
        (
            "/in",
            "<style>* { margin: 0 }</style><p>Text in a <b>frame</b><p>and more",
        ),
    ]);
    let mut session = open_plain(&server);
    session.until("the frame", |viewer| {
        has_all(viewer, &["and more", "Below"])
    });
    let viewer = &mut session.viewer;
    let rows: Vec<_> = screen(viewer)
        .lines()
        .map(|row| row.trim().to_owned())
        .collect();
    let row = rows
        .iter()
        .filter(|row| !row.is_empty())
        .position(|row| row.starts_with("Text"));
    let row = row.unwrap();
    let col = rows.iter().find_map(|row| row.find("in a")).unwrap();
    let text = drag(viewer, &[(col, row), (2, row + 1)]).unwrap();
    assert_eq!(text, "in a frame\nand");
}
