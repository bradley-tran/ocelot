//! Clicks on what is on screen, wherever that is.

use super::*;
use crate::tests::serve_with;
use crate::viewer::frame_tests::{open_plain, serve_pages};
use crate::viewer::live_tests::Session;
use crate::viewer::tabs::BarLayout;
use crate::viewer::tests::{FORM, cells, form, loading, press, press_key, scroll, show, viewer};

/// The first place on screen that shows a text.
fn find(viewer: &Viewer, text: &str) -> Place {
    let cells = cells(viewer);
    let rows = cells.iter().map(|row| row.iter().collect::<String>());
    for (row, line) in rows.enumerate() {
        if let Some(index) = line.find(text) {
            let col = line[..index].chars().count();
            return Place { row, col };
        }
    }
    let rows: Vec<String> = cells.iter().map(|row| row.iter().collect()).collect();
    panic!("no {text} in {rows:#?}");
}

fn event(viewer: &mut Viewer, kind: MouseEventKind, place: Place, modifiers: KeyModifiers) -> Flow {
    viewer.event(Event::Mouse(MouseEvent {
        kind,
        column: place.col as u16,
        row: place.row as u16,
        modifiers,
    }))
}

fn click_with(
    viewer: &mut Viewer,
    button: MouseButton,
    modifiers: KeyModifiers,
    place: Place,
) -> Flow {
    let down = event(viewer, MouseEventKind::Down(button), place, modifiers);
    assert_eq!(down, Flow::Continue);
    event(viewer, MouseEventKind::Up(button), place, modifiers)
}

fn click(viewer: &mut Viewer, text: &str) {
    let place = find(viewer, text);
    let flow = click_with(viewer, MouseButton::Left, KeyModifiers::NONE, place);
    assert_eq!(flow, Flow::Continue);
}

fn middle_click(viewer: &mut Viewer, text: &str) {
    let place = find(viewer, text);
    let flow = click_with(viewer, MouseButton::Middle, KeyModifiers::NONE, place);
    assert_eq!(flow, Flow::Continue);
}

fn wheel(viewer: &mut Viewer, kind: MouseEventKind) {
    let place = Place { row: 2, col: 2 };
    assert_eq!(
        event(viewer, kind, place, KeyModifiers::NONE),
        Flow::Continue
    );
}

#[test]
fn clicks_follow_links() {
    let mut viewer = viewer();
    click(&mut viewer, "row 3");
    assert_eq!(loading(&viewer), None);
    click(&mut viewer, "end");
    assert_eq!(scroll(&viewer), 41, "a part of the same page");
    wheel(&mut viewer, MouseEventKind::ScrollUp);
    assert_eq!(scroll(&viewer), 38);
    press(&mut viewer, "g");
    wheel(&mut viewer, MouseEventKind::ScrollDown);
    assert_eq!(scroll(&viewer), 3);
    // The link is where the user sees it, not where it is on the page.
    press(&mut viewer, "gjk");
    click(&mut viewer, "two");
    assert_eq!(loading(&viewer), Some(("https://a.test/two", Target::New)));
}

#[test]
fn clicks_count_when_the_button_comes_up() {
    let mut viewer = viewer();
    let two = find(&viewer, "two");
    let at = |col| Place { row: two.row, col };
    let (down, up) = (
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    );
    let drag = |viewer: &mut Viewer, from, to| {
        event(viewer, down, from, KeyModifiers::NONE);
        assert_eq!(loading(viewer), None);
        event(viewer, up, to, KeyModifiers::NONE);
    };
    // Letting go somewhere else is no click.
    let elsewhere = find(&viewer, "row 5");
    drag(&mut viewer, two, elsewhere);
    assert_eq!(loading(&viewer), None);
    // Something else has got there in the meantime.
    event(&mut viewer, down, two, KeyModifiers::NONE);
    let html = "<style>*{margin:0}</style><a href=/other>other</a>";
    show(&mut viewer, "https://a.test/new", html);
    event(&mut viewer, up, two, KeyModifiers::NONE);
    assert!(loading(&viewer).is_none() && viewer.message.is_none());
    // This has no beginning.
    event(&mut viewer, up, two, KeyModifiers::NONE);
    assert_eq!(loading(&viewer), None);
    drag(&mut viewer, at(two.col), at(two.col + 2));
    assert_eq!(
        loading(&viewer),
        Some(("https://a.test/other", Target::New))
    );
}

#[test]
fn clicks_use_forms() {
    let mut viewer = form(
        "<style>*{margin:0}</style><form action=/s><input name=q value=margay size=10><br>\
         <input type=password name=p value=secret><br><textarea name=t cols=20 rows=3>one two\nthree</textarea>\
         <br><label><input type=checkbox name=c>Wild cats</label><br><button>Send</button></form>",
    );
    click(&mut viewer, "rgay");
    press(&mut viewer, "X");
    // This is another field, and what the user has typed in the first one stays.
    click(&mut viewer, "•");
    press(&mut viewer, "Y");
    click(&mut viewer, "••••");
    press_key(&mut viewer, KeyCode::Right);
    press(&mut viewer, "Z");
    let place = find(&viewer, "three");
    let place = Place {
        col: place.col + 2,
        ..place
    };
    click_with(&mut viewer, MouseButton::Left, KeyModifiers::NONE, place);
    press(&mut viewer, "-");
    // Behind the text is its end.
    click(&mut viewer, "one two");
    let end = Place {
        col: find(&viewer, "one two").col + 12,
        ..find(&viewer, "one two")
    };
    click_with(&mut viewer, MouseButton::Left, KeyModifiers::NONE, end);
    press(&mut viewer, "!");
    click(&mut viewer, "Wild");
    assert!(matches!(viewer.mode, Mode::Normal));
    click(&mut viewer, "Send");
    let sent = "https://a.test/s?q=maXrgay&p=YZsecret&t=one+two%21%0D%0Ath-ree&c=on";
    assert_eq!(loading(&viewer), Some((sent, Target::New)));
}

#[test]
fn clicks_choose_from_menus() {
    let mut viewer = form(FORM);
    click(&mut viewer, "Red");
    click(&mut viewer, "Blue");
    assert!(matches!(viewer.mode, Mode::Normal));
    find(&viewer, "Blue  ▾");
    // A click somewhere else only closes the menu.
    click(&mut viewer, "Blue  ▾");
    find(&viewer, "Green");
    click(&mut viewer, "a");
    assert!(matches!(viewer.mode, Mode::Normal));
    click(&mut viewer, "Blue  ▾");
    wheel(&mut viewer, MouseEventKind::ScrollUp);
    press(&mut viewer, "\n");
    find(&viewer, "Red   ▾");

    // If a menu takes several, its list stays where it is.
    let options: String = (1..=30).map(|n| format!("<option>number {n}!")).collect();
    let html = format!("<style>*{{margin:0}}</style><select multiple name=m>{options}</select>");
    let mut viewer = form(&html);
    press(&mut viewer, "fs");
    for _ in 0..5 {
        wheel(&mut viewer, MouseEventKind::ScrollDown);
    }
    let places = |viewer: &Viewer| ["number 13!", "number 14!"].map(|text| find(viewer, text));
    let before = places(&viewer);
    click(&mut viewer, "number 12!");
    find(&viewer, "• number 12!");
    assert!(places(&viewer) == before);
    click(&mut viewer, "number 14!");
    find(&viewer, "• number 14!");
    let menu = viewer.active().unwrap();
    assert_eq!(viewer.look(0, |page| page.chosen(menu.node).len()), Some(2));
}

#[test]
fn the_middle_button_opens_and_closes_tabs() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p><a href=/one>First</a> <a href=/two>Second</a> <button>Button</button>",
        ),
        ("/one", "<title>One</title><p>story one"),
        ("/two", "<title>Two</title><p>story two"),
    ]);
    let mut session = open_plain(&server);
    session.until_shown("Second");
    let guard = session.runtime.enter();
    middle_click(&mut session.viewer, "First");
    middle_click(&mut session.viewer, "Button");
    let second = find(&session.viewer, "Second");
    let control = KeyModifiers::CONTROL;
    click_with(&mut session.viewer, MouseButton::Left, control, second);
    drop(guard);
    session.until("all tabs", |viewer| {
        viewer.others.iter().all(|tab| tab.loading.is_none())
    });
    assert_eq!((session.viewer.others.len(), session.viewer.place), (2, 0));

    let _guard = session.runtime.enter();
    let viewer = &mut session.viewer;
    click(viewer, "3 Two");
    find(viewer, "story two");
    middle_click(viewer, "2 One");
    find(viewer, "story two");
    assert_eq!((viewer.others.len(), viewer.place), (1, 1));
    middle_click(viewer, "2 Two");
    find(viewer, "Second");
    assert!(!viewer.has_bar());
    press(viewer, "XX");
    assert_eq!((viewer.others.len(), viewer.place), (2, 1));
    find(viewer, "3 … Two");
}

#[test]
fn arrows_lead_to_tabs_that_the_bar_has_no_room_for() {
    let layout = |first| BarLayout {
        count: 9,
        size: 14,
        first,
        fitting: 3,
    };
    let bar = layout(2);
    let at: Vec<_> = [0, 1, 14, 15, 42, 43, 44].map(|col| bar.at(col)).into();
    let name = |place| Some((place, true));
    assert_eq!(
        at,
        [
            Some((1, false)),
            name(2),
            name(2),
            name(3),
            name(4),
            Some((5, false)),
            None
        ]
    );
    assert_eq!((layout(0).at(0), layout(6).at(43)), (None, None));
    let all = BarLayout {
        count: 3,
        size: 20,
        first: 0,
        fitting: 3,
    };
    assert_eq!([0, 59, 60].map(|col| all.at(col)), [name(0), name(2), None]);
}

#[test]
fn the_status_bar_does_what_it_says() {
    let mut viewer = viewer();
    viewer.event(Event::Resize(130, 10));
    show(
        &mut viewer,
        "https://a.test/margay",
        "<title>Margay</title><p>text<p><input>",
    );
    click(&mut viewer, "H:back");
    assert_eq!(viewer.tab.current, 0);
    press(&mut viewer, "L");
    // The names of keys work while the user is typing in the page, too.
    press_key(&mut viewer, KeyCode::Tab);
    click(&mut viewer, "/:find");
    assert!(matches!(viewer.mode, Mode::Find { .. }));
    press(&mut viewer, "\x1b");
    let quit = find(&viewer, "q:quit");
    let left = |viewer: &mut Viewer, place| {
        click_with(viewer, MouseButton::Left, KeyModifiers::NONE, place)
    };
    assert_eq!(left(&mut viewer, quit), Flow::Quit);

    // The rest is the address, and the user can click where they want to change it.
    click(&mut viewer, "Margay");
    let Mode::Address { in_tab: false, .. } = viewer.mode else {
        panic!("no address");
    };
    click(&mut viewer, "gay");
    press(&mut viewer, "\x08\x08");
    find(&viewer, "Go to: https://a.test/mgay");
    press(&mut viewer, "\n");
    assert_eq!(loading(&viewer), Some(("https://a.test/mgay", Target::New)));
    click(&mut viewer, "Esc to stop");
    assert_eq!(loading(&viewer), None);

    viewer.others.push(Tab::new());
    viewer.fit_rows();
    press(&mut viewer, "q");
    click(&mut viewer, "tabs are open");
    click(&mut viewer, "text");
    click(&mut viewer, "no)");
    assert!(matches!(viewer.mode, Mode::Normal));
    press(&mut viewer, "q");
    let yes = find(&viewer, "y: yes");
    assert_eq!(left(&mut viewer, yes), Flow::Quit);

    // A message goes away first.
    viewer.message = Some("Something is wrong".into());
    click(&mut viewer, "Something");
    assert!(viewer.message.is_none() && matches!(viewer.mode, Mode::Normal));
}

#[test]
fn the_keys_of_the_user_are_in_the_status_bar() {
    let mut viewer = viewer();
    viewer.event(Event::Resize(130, 10));
    show(&mut viewer, "https://a.test/", "<a href=/a>Link</a>");
    for (key, command) in [("ctrl-g", "pick"), ("f", "find"), ("q", "none")] {
        viewer.keys.set(key, command).unwrap();
    }
    viewer.message = None;
    find(&viewer, "Ctrl-g:pick  F:in tab");
    let keys = viewer.frame();
    assert!(keys.contains("/:find") && !keys.contains("quit"));
    click(&mut viewer, "g:pick");
    assert!(matches!(viewer.mode, Mode::Hints(_)));
    press(&mut viewer, "\x1bf");
    assert!(matches!(viewer.mode, Mode::Find { .. }));
    press(&mut viewer, "\x1bqm");
    assert!(viewer.message.unwrap().contains("Press M to see all"));
}

#[test]
fn help_is_found_in_the_status_bar() {
    assert_eq!(
        help_in("Sure (n: no)?  (y: yes, n: no)  "),
        Some((16, "y: yes, n: no"))
    );
    // This does not fit on the screen.
    assert_eq!(help_in("Sure?  (y: ye"), Some((8, "y: ye")));
}

#[test]
fn clicks_open_bookmarks() {
    let mut viewer = viewer();
    for number in 0..30 {
        let url = Url::parse(&format!("https://b.test/{number}")).unwrap();
        viewer
            .bookmarks
            .toggle(&url, &format!("Mark {number}!"))
            .unwrap();
    }
    press(&mut viewer, "M");
    let first = find(&viewer, "Mark 29!");
    // The links of the page are out of reach behind the list.
    assert!(viewer.spot_at(first).is_none());
    click(&mut viewer, "Bookmarks:");
    for _ in 0..5 {
        wheel(&mut viewer, MouseEventKind::ScrollDown);
    }
    assert_eq!(scroll(&viewer), 0);
    middle_click(&mut viewer, "Mark 20!");
    middle_click(&mut viewer, "Mark 19!");
    assert_eq!((viewer.others.len(), viewer.place), (2, 0));
    assert!(matches!(viewer.mode, Mode::List(_)));
    click_with(&mut viewer, MouseButton::Left, KeyModifiers::NONE, first);
    let (url, _) = loading(&viewer).unwrap();
    assert_ne!(url, "https://b.test/29", "the list has moved");
    assert!(url.starts_with("https://b.test/2"));
}

#[test]
fn clicks_choose_files() {
    let temp = files::Temp::new("click");
    std::fs::create_dir_all(temp.0.join("in")).unwrap();
    for name in ["in/a.txt", "in/b.txt", "in/c.txt"] {
        std::fs::write(temp.0.join(name), b"x").unwrap();
    }
    let mut viewer = form("<style>*{margin:0}</style><form><input type=file name=f multiple>");
    viewer.source = format!("{}/", temp.0.display());
    click(&mut viewer, "No file");
    click(&mut viewer, "in/");
    click(&mut viewer, "b.txt");
    click(&mut viewer, "c.txt");
    find(&viewer, "• b.txt");
    click(&mut viewer, "b.txt");
    // There is nothing to choose here.
    let below = Place { row: 7, col: 3 };
    click_with(&mut viewer, MouseButton::Left, KeyModifiers::NONE, below);
    press(&mut viewer, "\x1b");
    find(&viewer, "c.txt");
    assert_eq!(viewer.message.as_deref(), Some("Chosen: c.txt"));
    // Without a path, Enter would mean no files.
    click(&mut viewer, "c.txt");
    viewer.mode = match std::mem::replace(&mut viewer.mode, Mode::Normal) {
        Mode::Files(frame, mut picker) => {
            picker.prompt = Prompt::default();
            Mode::Files(frame, picker)
        }
        _ => panic!("no list of files"),
    };
    click(&mut viewer, "b.txt");
    assert!(matches!(viewer.mode, Mode::Files(..)));
}

#[test]
fn clicks_on_labels_pick_what_they_belong_to() {
    let mut viewer = form(
        "<style>*{margin:0}</style><p><a href=/up>^</a><a href=/story>Story</a></p>\
         <p><a href=/1>1</a> <a href=/2>2</a> <a href=/3>3</a> <a href=/4>4</a> <a href=/5>5</a> \
         <a href=/6>6</a> <a href=/7>7</a> <a href=/8>8</a> <a href=/9>9</a> <a href=/10>10</a> \
         <a href=/11>11</a> <a href=/12>12</a> <a href=/13>13</a></p>",
    );
    press(&mut viewer, "f");
    // The label of the story is to the right of where it starts.
    let Mode::Hints(Hints { labels: hints, .. }) = &viewer.mode else {
        panic!("no labels");
    };
    let text = hints[1].text.to_ascii_uppercase();
    assert!(!hints[1].covers(0, 1) && hints[1].covers(0, 3));
    click(&mut viewer, &text);
    assert_eq!(
        loading(&viewer),
        Some(("https://a.test/story", Target::New))
    );
    press(&mut viewer, "\x1bf");
    wheel(&mut viewer, MouseEventKind::ScrollDown);
    assert!(matches!(viewer.mode, Mode::Normal));
    press(&mut viewer, "F");
    click(&mut viewer, &text);
    assert_eq!((viewer.others.len(), loading(&viewer)), (1, None));
}

#[test]
fn fields_can_be_out_of_sight_for_a_while() {
    let rows: String = (0..40).map(|row| format!("<p>row {row}!</p>")).collect();
    let html = format!("<style>*{{margin:0}}</style><input name=q value=cat>{rows}");
    let mut viewer = form(&html);
    click(&mut viewer, "cat");
    for _ in 0..4 {
        wheel(&mut viewer, MouseEventKind::ScrollDown);
        // This happens whenever the page changes.
        viewer.refresh();
    }
    assert_eq!(scroll(&viewer), 12);
    press(&mut viewer, "s");
    assert_eq!(scroll(&viewer), 0);
    find(&viewer, "scat");
}

#[test]
fn a_question_has_to_be_answered_first() {
    let (server, _) = serve_with(|_| {
        "200 OK\r\nContent-Type: text/html\r\n\r\n<p id=p>start <a href=/x>Link</a> <b id=b>Bold</b>\
         <script>let n = 0; b.onclick = () => { p.textContent = `${++n} ${confirm('Sure?')}`; }</script>"
    });
    let mut session = Session::open(&server);
    session.until_shown("Bold");
    // Scripts notice clicks on anything that listens to them.
    click(&mut session.viewer, "Bold");
    session.until_shown("Sure?");
    click(&mut session.viewer, "Link");
    let (from, to) = (
        find(&session.viewer, "start"),
        find(&session.viewer, "Link"),
    );
    let (down, up) = (
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    );
    event(&mut session.viewer, down, from, KeyModifiers::NONE);
    event(&mut session.viewer, up, to, KeyModifiers::NONE);
    assert!(loading(&session.viewer).is_none() && session.viewer.message.is_none());
    click(&mut session.viewer, "y: yes");
    session.until_shown("1 true");
}

#[test]
fn clicks_open_suggestions() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let mut viewer = viewer();
    for name in ["cat", "cow"] {
        let html = format!("<title>The {name}</title>{name}");
        show(&mut viewer, &format!("https://b.test/{name}"), &html);
    }
    viewer.remember();
    // The user can open several behind the page.
    press(&mut viewer, "ob");
    middle_click(&mut viewer, "The cat");
    middle_click(&mut viewer, "The cow");
    assert_eq!((loading(&viewer), viewer.others.len()), (None, 2));
    assert!(matches!(viewer.mode, Mode::Address { .. }));
    click(&mut viewer, "The cat");
    assert_eq!(loading(&viewer), Some(("https://b.test/cat", Target::New)));
    assert!(matches!(viewer.mode, Mode::Normal));
    // Next to the list, the page is as usual.
    show(&mut viewer, "https://b.test/dog", "<a href=/link>Link</a>");
    press(&mut viewer, "obc");
    click(&mut viewer, "Link");
    assert_eq!(loading(&viewer), Some(("https://b.test/link", Target::New)));
}

/// Writes down which elements the mouse comes to, as the title of the page.
const WATCH: &str = "<style>* { margin: 0 } iframe { border: 0; display: block; height: 32px; margin-left: 80px }</style>
    <script>const seen = []; const note = (what) => { seen.push(what); document.title = seen.join(' ') };
    document.addEventListener('mouseover', (event) => note(event.target.id || event.target.tagName));
    document.documentElement.addEventListener('mouseleave', () => note('-'));</script>";

fn title(viewer: &Viewer) -> String {
    viewer.page().unwrap().borrow().title.clone()
}

fn move_to(viewer: &mut Viewer, place: Place) {
    let flow = event(viewer, MouseEventKind::Moved, place, KeyModifiers::NONE);
    assert_eq!(flow, Flow::Continue);
}

#[test]
fn pages_learn_where_the_mouse_rests() {
    static PAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let rows = (0..40).map(|row| format!("<p id=p{row}>row {row}"));
        WATCH.to_owned() + &rows.collect::<String>()
    });
    let pages: &[(&str, &str)] = Box::leak(Box::new([("/", PAGE.as_str())]));
    let mut session = Session::open(&serve_pages(pages));
    session.until("the page", |viewer| {
        viewer
            .page()
            .is_some_and(|page| page.borrow().is_finished())
    });
    // It only passes over the first ones.
    for row in 0..4 {
        move_to(&mut session.viewer, Place { row, col: 2 });
    }
    session.until("the mouse", |viewer| title(viewer) == "p3");
    // Something that the user does with a key says nothing about the mouse.
    move_to(&mut session.viewer, Place { row: 4, col: 2 });
    session.press("j");
    assert!(session.viewer.rest_pause().is_none());
    wheel(&mut session.viewer, MouseEventKind::ScrollDown);
    session.until("the wheel", |viewer| title(viewer) == "p3 p6");
    let status = session.viewer.status_row();
    move_to(
        &mut session.viewer,
        Place {
            row: status,
            col: 2,
        },
    );
    session.until("the end", |viewer| title(viewer) == "p3 p6 -");
}

#[test]
fn frames_learn_where_the_mouse_rests() {
    static OUTER: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let rest = "<p id=a>text<iframe src=/inner></iframe><p id=b>end<script>
            onmessage = (event) => note(event.data)</script>";
        WATCH.to_owned() + rest
    });
    const INNER: &str = "<style>* { margin: 0 }</style><p id=c>one<p id=d>two<script>
        const tell = (what) => parent.postMessage(what, '*');
        document.addEventListener('mouseover', (event) => tell(event.target.id));
        document.documentElement.addEventListener('mouseleave', () => tell('left'));</script>";
    let pages = Box::leak(Box::new([("/", OUTER.as_str()), ("/inner", INNER)]));
    let mut session = Session::open(&serve_pages(pages));
    session.until("the frame", |viewer| {
        let rows = cells(viewer);
        let mut rows = rows.iter().map(|row| row.iter().collect::<String>());
        rows.any(|row| row.contains("two"))
    });
    let place = find(&session.viewer, "two");
    move_to(&mut session.viewer, place);
    session.until("the mouse", |viewer| title(viewer) == "d");
    let place = find(&session.viewer, "end");
    move_to(&mut session.viewer, place);
    session.until("the rest", |viewer| {
        ["d left b", "d b left"].contains(&title(viewer).as_str())
    });
}
