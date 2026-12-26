use super::*;
use crate::player::StandIn;
use crate::viewer::frame_tests::{is_quiet, open_plain, serve_pages};
use crate::viewer::live_tests::Session;
use crate::viewer::tests::{cells, loading, press, press_key, scroll, show, viewer};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

const STYLE: &str = "<style>* { margin: 0 }</style>";

/// The first place on screen that shows a text.
fn find(viewer: &Viewer, text: &str) -> Place {
    let cells = cells(viewer);
    let rows = cells.iter().map(|row| row.iter().collect::<String>());
    let mut found = rows.enumerate().filter_map(|(row, line)| {
        let col = line[..line.find(text)?].chars().count();
        Some(Place { row, col })
    });
    found.next().unwrap_or_else(|| panic!("no {text}"))
}

fn mouse(viewer: &mut Viewer, kind: MouseEventKind, place: Place) {
    let event = Event::Mouse(MouseEvent {
        kind,
        column: place.col as u16,
        row: place.row as u16,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(viewer.event(event), Flow::Continue);
}

fn hover(viewer: &mut Viewer, text: &str) {
    let place = find(viewer, text);
    mouse(viewer, MouseEventKind::Moved, place);
}

/// The left part of the status bar.
fn status(viewer: &Viewer) -> String {
    viewer.status().left.trim().to_owned()
}

/// A browser with a page at `https://a.test/dir/one?q`.
fn open(html: &str) -> Viewer {
    let mut viewer = viewer();
    show(
        &mut viewer,
        "https://a.test/dir/one?q",
        &format!("<title>One</title>{STYLE}{html}"),
    );
    viewer
}

const USUAL: &str = "One  https://a.test/dir/one?q";

#[test]
fn the_status_bar_says_where_the_link_under_the_mouse_leads() {
    let mut viewer = open(
        "<p>Text</p><a href=two>Next</a> <a href=//b.test/H%C3%A0_N%E1%BB%99i>Away</a> <a href=#p%C3%A9>Part</a>
         <a href='?q#x'>Same</a> <a href='?r#x'>Other</a> <a href=mailto:me@b.test>Mail</a>
         <a href='javascript:go()'>Script</a> <a href='data:text/html;base64,AAAA'>Data</a> <input value=Field>",
    );
    for (text, lead) in [
        ("Next", "→ https://a.test/dir/two"),
        ("Away", "→ https://b.test/Hà_Nội"),
        ("Part", "→ #pé"),
        ("Same", "→ #x"),
        ("Other", "→ https://a.test/dir/one?r#x"),
        ("Mail", "→ mailto:me@b.test"),
        ("Data", "→ data:text/html"),
        ("Script", USUAL),
        ("Field", USUAL),
        ("Next", "→ https://a.test/dir/two"),
        ("Text", USUAL),
    ] {
        hover(&mut viewer, text);
        assert_eq!(status(&viewer), lead, "{text}");
    }
    // Nothing on the page is under these.
    for row in [9, 10, 200] {
        hover(&mut viewer, "Next");
        mouse(&mut viewer, MouseEventKind::Moved, Place { row, col: 0 });
        assert_eq!(status(&viewer), USUAL);
    }
}

#[test]
fn what_the_user_does_counts_more_than_where_the_mouse_rests() {
    let mut viewer = open("<a href=two>Next</a> <a href=three>Third</a><p>Text");
    let next = "→ https://a.test/dir/two";
    hover(&mut viewer, "Next");
    let last_key = viewer.last_key;
    assert_eq!(status(&viewer), next);
    // A message comes up, and goes away when the mouse moves to something else.
    viewer.message = Some("Saved a.pdf".into());
    assert_eq!(status(&viewer), "Saved a.pdf");
    hover(&mut viewer, "ext");
    assert_eq!(status(&viewer), "Saved a.pdf");
    hover(&mut viewer, "Third");
    assert_eq!(status(&viewer), "→ https://a.test/dir/three");
    // The user can still read it.
    hover(&mut viewer, "Text");
    assert_eq!(status(&viewer), "Saved a.pdf");
    assert_eq!(viewer.last_key, last_key, "nothing has been pressed");
    hover(&mut viewer, "Next");
    press(&mut viewer, "k");
    assert_eq!(status(&viewer), USUAL);
    hover(&mut viewer, "ext");
    assert_eq!(status(&viewer), USUAL);
    hover(&mut viewer, "Text");
    hover(&mut viewer, "Next");
    assert_eq!(status(&viewer), next);
    // After a click, it matters more what comes of it.
    let place = find(&viewer, "Next");
    let left = MouseButton::Left;
    mouse(&mut viewer, MouseEventKind::Down(left), place);
    mouse(&mut viewer, MouseEventKind::Up(left), place);
    assert_eq!(
        status(&viewer),
        "Loading https://a.test/dir/two  (Esc to stop)"
    );
    hover(&mut viewer, "ext");
    assert!(status(&viewer).starts_with("Loading"));
    // Questions stay in any case.
    press(&mut viewer, "\x1b");
    viewer.mode = Mode::Confirm(Confirm::Quit { forgets: false });
    hover(&mut viewer, "Third");
    assert!(status(&viewer).contains("Quit?"), "{}", status(&viewer));
}

#[test]
fn a_new_page_can_come_up_under_the_mouse() {
    let mut viewer = open("<a href=two>Next</a>");
    hover(&mut viewer, "Next");
    // This is still the same link, but not the same place.
    hover(&mut viewer, "ext");
    let html = format!("{STYLE}<a href=/n>N</a><a href=/ext>ext</a>");
    show(&mut viewer, "https://b.test/", &html);
    assert_eq!(status(&viewer), "→ https://b.test/ext");
    let html = format!("<title>None</title>{STYLE}Text");
    show(&mut viewer, "https://c.test/", &html);
    assert_eq!(status(&viewer), "None  https://c.test/");
}

#[test]
fn the_wheel_brings_other_links_under_the_mouse() {
    let links: String = (0..40)
        .map(|row| format!("<div><a href=/{row}>Link {row}</a></div>"))
        .collect();
    let mut viewer = open(&links);
    hover(&mut viewer, "Link 2");
    assert_eq!(status(&viewer), "→ https://a.test/2");
    let place = find(&viewer, "Link 2");
    mouse(&mut viewer, MouseEventKind::ScrollDown, place);
    assert_eq!(scroll(&viewer), 3);
    assert_eq!(status(&viewer), "→ https://a.test/5");
    // With a key, the user looks at the page and not at the mouse.
    press(&mut viewer, "j");
    assert_eq!(status(&viewer), USUAL);
    // The next link may lead to the same place.
    let mut viewer = open(&"<div><a href=two>Next</a></div>".repeat(40));
    hover(&mut viewer, "Next");
    press(&mut viewer, "j");
    assert_eq!(status(&viewer), USUAL);
    let place = find(&viewer, "Next");
    mouse(&mut viewer, MouseEventKind::ScrollDown, place);
    assert_eq!(status(&viewer), "→ https://a.test/dir/two");
}

#[test]
fn labels_can_be_looked_at_before_the_user_picks_one() {
    let mut viewer = open(
        "<a href=two>Next</a> <a href=/dir/three>Third</a> <input value=Field> <a href=//b.test>Away</a>",
    );
    press(&mut viewer, "f");
    assert_eq!(
        status(&viewer),
        "Type a label to pick it  (Tab: where they lead, Esc to cancel)"
    );
    let open = "(Enter to open it, Esc to cancel)";
    let two = format!("→ https://a.test/dir/two  {open}");
    let away = format!("→ https://b.test/  {open}");
    for (key, expected) in [
        (KeyCode::Tab, two.as_str()),
        (
            KeyCode::Down,
            &format!("→ https://a.test/dir/three  {open}"),
        ),
        (
            KeyCode::Right,
            "A text field  (Enter to use it, Esc to cancel)",
        ),
        (KeyCode::Tab, &away),
        (KeyCode::Tab, &two),
        (KeyCode::BackTab, &away),
        (
            KeyCode::Left,
            "A text field  (Enter to use it, Esc to cancel)",
        ),
    ] {
        press_key(&mut viewer, key);
        assert_eq!(status(&viewer), expected);
    }
    press_key(&mut viewer, KeyCode::Up);
    assert_eq!(loading(&viewer), None);
    // Only one label looks different.
    assert_eq!(viewer.frame().matches("\x1b[0;1;30;45m").count(), 1);
    press_key(&mut viewer, KeyCode::Enter);
    let three = "https://a.test/dir/three";
    assert_eq!(loading(&viewer), Some((three, Target::New)));
    // The other way around, it starts at the end.
    press(&mut viewer, "\x1bf");
    press_key(&mut viewer, KeyCode::Up);
    assert_eq!(status(&viewer), away);
    // Without a pick, there is nothing to open.
    press(&mut viewer, "\x1bf\n");
    assert!(matches!(viewer.mode, Mode::Hints(_)));
    assert_eq!(loading(&viewer), None);
}

#[test]
fn only_labels_that_the_user_can_mean_are_looked_at() {
    let links: String = (0..30)
        .map(|row| format!("<a href=/{row}>Link{row}</a> "))
        .collect();
    let mut viewer = open(&links);
    let lead = |viewer: &Viewer| status(viewer).split("  ").next().unwrap().to_owned();
    // All have two letters: SS, SA … SH, AS …
    press(&mut viewer, "f");
    press_key(&mut viewer, KeyCode::Tab);
    assert_eq!(lead(&viewer), "→ https://a.test/0");
    press(&mut viewer, "s");
    assert_eq!(lead(&viewer), "→ https://a.test/0");
    press(&mut viewer, "\x08a");
    assert_eq!(lead(&viewer), "Type a label to pick it");
    press_key(&mut viewer, KeyCode::Tab);
    assert_eq!(lead(&viewer), "→ https://a.test/14");
    press_key(&mut viewer, KeyCode::BackTab);
    assert_eq!(lead(&viewer), "→ https://a.test/27");
    press_key(&mut viewer, KeyCode::Tab);
    assert_eq!(lead(&viewer), "→ https://a.test/14");
    // Letters without a meaning change nothing.
    press(&mut viewer, "z");
    assert_eq!(lead(&viewer), "→ https://a.test/14");
    press(&mut viewer, "a");
    assert_eq!(loading(&viewer), Some(("https://a.test/15", Target::New)));
    // The labels are shown in capitals, so the user may type them like that.
    press(&mut viewer, "\x1bfAS");
    assert_eq!(loading(&viewer), Some(("https://a.test/14", Target::New)));
}

#[test]
fn the_mouse_can_be_on_a_label() {
    let mut viewer = open("<a href=/1>1</a><a href=/2>2</a><a href=/3>3</a><p>Text");
    press(&mut viewer, "f");
    // They take up more room than their links, so the last one is somewhere else.
    let Mode::Hints(hints) = &viewer.mode else {
        panic!("there are no labels");
    };
    let mut places = Vec::new();
    for (_, label) in hints.shown() {
        let col = (0..80).find(|col| label.covers(0, *col)).unwrap();
        places.push(Place { row: 0, col });
    }
    for (index, place) in places.into_iter().enumerate() {
        mouse(&mut viewer, MouseEventKind::Moved, place);
        assert_eq!(status(&viewer), format!("→ https://a.test/{}", index + 1));
    }
    // The keys go on from where they were.
    press_key(&mut viewer, KeyCode::Tab);
    assert!(status(&viewer).starts_with("→ https://a.test/1  (Enter"));
}

#[test]
fn every_kind_of_label_says_where_it_leads() {
    let svg = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='80' height='80'/>";
    let html = format!(
        "<a href=/film.mp4#t=5>Film</a> <video controls width=80 height=32 src=/v.mp4></video><img width=80 height=80 src=\"{svg}\">
         <button>Send</button><select><option>Red</select><input type=checkbox><input type=file>
         <details><summary>More</summary>Text</details><button type=reset>Empty</button>"
    );
    let html = format!("<form>{html}</form>");
    let mut viewer = open(&html);
    let stand_in = StandIn::new("leads");
    viewer.player = stand_in.player();
    let mut leads = |keys: &str| {
        press(&mut viewer, keys);
        let Mode::Hints(hints) = &viewer.mode else {
            panic!("there are no labels");
        };
        let count = hints.labels.len();
        let mut all = Vec::new();
        for _ in 0..count {
            press_key(&mut viewer, KeyCode::Tab);
            all.push(status(&viewer).replace(" it, Esc to cancel)", ""));
        }
        press(&mut viewer, "\x1b");
        all.sort();
        all
    };
    assert_eq!(
        leads("C"),
        [
            "→ https://a.test/film.mp4#t=5  (Enter to copy",
            "▶ https://a.test/v.mp4  (Enter to copy"
        ]
    );
    assert_eq!(
        leads("F"),
        ["→ https://a.test/film.mp4#t=5  (Enter to open"]
    );
    assert_eq!(leads("i"), ["→ data:image/svg+xml  (Enter to open"]);
    assert_eq!(
        leads("v"),
        [
            "▶ https://a.test/film.mp4#t=5  (Enter to play",
            "▶ https://a.test/v.mp4  (Enter to play"
        ]
    );
    let all = leads("f");
    for expected in [
        "▶ https://a.test/v.mp4  (Enter to open",
        "A button that sends the form  (Enter to use",
        "A button that empties the form  (Enter to use",
        "A menu  (Enter to use",
        "A box to check  (Enter to use",
        "A field for files  (Enter to use",
        "A part that opens and closes  (Enter to use",
    ] {
        assert!(
            all.iter().any(|lead| lead == expected),
            "{expected} is not in {all:#?}"
        );
    }
    press(&mut viewer, "v");
    press_key(&mut viewer, KeyCode::BackTab);
    press_key(&mut viewer, KeyCode::Enter);
    assert!(stand_in.played().starts_with("https://a.test/"));
}

#[test]
fn long_addresses_leave_room_for_the_keys() {
    let html = format!("<a href=/{}>Long</a><p>Text", "path/".repeat(1000));
    let mut viewer = open(&html);
    hover(&mut viewer, "Long");
    let left = status(&viewer);
    assert!(
        left.starts_with("→ https://a.test/path/path/") && left.ends_with('…'),
        "{left}"
    );
    press(&mut viewer, "f");
    press_key(&mut viewer, KeyCode::Tab);
    let left = status(&viewer);
    let end = "…  (Enter to open it, Esc to cancel)";
    assert!(
        left.starts_with("→ https://a.test/path/") && left.ends_with(end),
        "{left}"
    );
    // The names of keys can be clicked.
    let place = find(&viewer, "Enter to open");
    let left = MouseButton::Left;
    mouse(&mut viewer, MouseEventKind::Down(left), place);
    mouse(&mut viewer, MouseEventKind::Up(left), place);
    assert!(loading(&viewer).is_some());
    let url = Url::parse(&format!("https://a.test/{}", "path/".repeat(1000))).unwrap();
    assert_eq!(destination(&url, None).unwrap().len(), 2000);
}

#[test]
fn keys_that_do_something_else_now_are_not_named() {
    let mut viewer = viewer();
    viewer.event(Event::Resize(130, 10));
    let html = format!("<title>One</title>{STYLE}<a href=two>Next</a>");
    show(&mut viewer, "https://a.test/", &html);
    assert!(viewer.status().right.contains("F:in tab"));
    press(&mut viewer, "f");
    assert!(!viewer.status().right.contains("F:in tab"));
    press(&mut viewer, "\x1b");
    assert!(viewer.status().right.contains("F:in tab"));
}

#[test]
fn links_in_frames_and_scripts_say_where_they_lead() {
    let server = serve_pages(&[
        (
            "/",
            "<iframe src=FAR/dir/inner height=64 width=320></iframe><a id=a href=/plain>Link</a><p id=p>Text\
             <script>a.onclick = () => {}; p.onclick = () => { a.href = '/changed'; p.textContent = 'Done'; };</script>",
        ),
        (
            "/dir/inner",
            "<a href=deep>Inner</a> <a href=#part>Part</a>",
        ),
    ]);
    let far = server.as_str().replace("127.0.0.1", "localhost");
    let mut session = open_plain(&server);
    session.until("the frame", is_quiet);
    session.until_shown("Inner");
    hover(&mut session.viewer, "Inner");
    assert_eq!(status(&session.viewer), format!("→ {far}dir/deep"));
    hover(&mut session.viewer, "Part");
    assert_eq!(status(&session.viewer), "→ #part");
    let mut session = Session::open(&server);
    session.until_shown("Text");
    hover(&mut session.viewer, "Link");
    assert_eq!(status(&session.viewer), format!("→ {server}plain"));
    // The mouse stays where it is while the page changes the link.
    session.press("f");
    session.press("\x1b");
    session.pick("Text");
    session.until_shown("Done");
    hover(&mut session.viewer, "Done");
    hover(&mut session.viewer, "Link");
    assert_eq!(status(&session.viewer), format!("→ {server}changed"));
}

#[test]
fn only_what_is_new_is_drawn_while_the_mouse_moves() {
    let mut viewer = open("<a href=two>Next</a><p>Text");
    let before = viewer.frame();
    hover(&mut viewer, "Text");
    assert_eq!(viewer.news_in(&viewer.frame(), &before), "");
    hover(&mut viewer, "Next");
    let frame = viewer.frame();
    let news = viewer.news_in(&frame, &before);
    assert!(news.starts_with("\x1b[10;1H\x1b[0;7m → https://a.test/dir/two "));
    assert!(frame.ends_with(news));
    // If anything else has changed, everything is drawn.
    press(&mut viewer, "f");
    let labels = viewer.frame();
    assert_eq!(viewer.news_in(&labels, &frame), labels);
    assert_eq!(viewer.news_in(&frame, &labels), frame);
    assert_eq!(viewer.news_in(&frame, ""), frame);
}
