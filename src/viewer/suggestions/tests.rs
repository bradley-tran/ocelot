//! What people see and do while they type an address.

use super::*;
use crate::tests::serve_with;
use crate::viewer::frame_tests::{has_all, is_quiet, open_plain, serve_pages};
use crate::viewer::live_tests::{Session, screen};
use crate::viewer::tests::{arrive, cells, loading, page, press, show, viewer};

/// The rows with suggestions, and how many rows there are above them.
fn shown(viewer: &Viewer) -> (usize, Vec<String>) {
    let Some((rows, _)) = viewer.suggestion_rows() else {
        return (0, Vec::new());
    };
    let cells = cells(viewer);
    let lines = cells[rows.clone()].iter();
    let lines = lines.map(|line| line.iter().collect::<String>().trim_end().to_owned());
    (rows.start, lines.collect())
}

fn key(viewer: &mut Viewer, code: KeyCode) {
    viewer.event(Event::Key(code.into()));
}

fn picked(viewer: &Viewer) -> Option<&str> {
    let Mode::Address { suggestions, .. } = &viewer.mode else {
        panic!("no prompt");
    };
    suggestions.picked().map(|page| page.url.path())
}

/// The user has been to four pages, with the last one twice.
fn visited() -> Viewer {
    let mut viewer = viewer();
    for name in ["cat", "cow", "dog", "cat/two", "cow"] {
        let html = format!("<title>The {name}</title>{name}");
        show(&mut viewer, &format!("https://b.test/{name}"), &html);
    }
    viewer
}

#[test]
fn pages_are_suggested_while_the_user_types() {
    let mut viewer = visited();
    press(&mut viewer, "o");
    assert_eq!(shown(&viewer), (0, vec![]));
    press(&mut viewer, "c");
    // The last page only counts once it stays, so it has one visit less.
    let rows = [
        "   The cow      b.test/cow",
        "   The cat      b.test/cat",
        "   The cat/two  b.test/cat/two",
    ];
    let (top, lines) = shown(&viewer);
    assert_eq!(top, 9 - 3);
    assert_eq!(lines, rows.map(|row| row[2..].to_owned()));
    assert!(screen(&viewer).contains("Go to: c "));
    press(&mut viewer, "at");
    assert_eq!(shown(&viewer).1.len(), 2);
    press(&mut viewer, "x");
    assert_eq!(shown(&viewer), (0, vec![]));
    key(&mut viewer, KeyCode::Backspace);
    assert_eq!(shown(&viewer).1.len(), 2);
    viewer.event(Event::Paste("/t".into()));
    assert_eq!(shown(&viewer).1.len(), 1);
    press(&mut viewer, "\u{8}\u{8}");
    // Enter still means what the user has typed.
    press(&mut viewer, "\u{8}\u{8}\u{8}b.test/co\n");
    assert_eq!(loading(&viewer), Some(("https://b.test/co", Target::New)));
    assert!(matches!(viewer.mode, Mode::Normal));
}

#[test]
fn the_user_can_pick_a_suggestion() {
    let mut viewer = visited();
    press(&mut viewer, "oc");
    let mut steps = |code| {
        key(&mut viewer, code);
        picked(&viewer).map(str::to_owned)
    };
    let (down, up) = (KeyCode::Down, KeyCode::Up);
    let all = [down, down, down, down, up, up].map(&mut steps);
    let expected = ["/cow", "/cat", "/cat/two", "", "/cat/two", "/cat"];
    assert_eq!(all.map(Option::unwrap_or_default), expected);
    let marked = viewer.frame();
    assert!(
        marked.contains(&format!("{} The cat ", viewer.palette.active)),
        "{marked:?}"
    );
    key(&mut viewer, KeyCode::Enter);
    assert_eq!(loading(&viewer), Some(("https://b.test/cat", Target::New)));

    // Typing goes on with the text, and not with what was picked.
    let mut viewer = visited();
    press(&mut viewer, "oc");
    key(&mut viewer, KeyCode::Down);
    press(&mut viewer, "a");
    assert_eq!(picked(&viewer), None);
    // This changes the address before going there.
    key(&mut viewer, KeyCode::Down);
    key(&mut viewer, KeyCode::Down);
    key(&mut viewer, KeyCode::Tab);
    assert_eq!(shown(&viewer), (0, vec![]));
    press(&mut viewer, "\u{8}\u{8}\u{8}2\n");
    assert_eq!(
        loading(&viewer),
        Some(("https://b.test/cat/2", Target::New))
    );

    // Without a pick, it takes the first one.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let mut viewer = visited();
    press(&mut viewer, "T");
    key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "cat");
    key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "\n");
    assert_eq!(loading(&viewer), Some(("https://b.test/cat", Target::New)));
    assert_eq!(viewer.others.len(), 1);
}

#[test]
fn the_current_address_is_no_reason_for_suggestions() {
    let mut viewer = visited();
    press(&mut viewer, "O");
    assert_eq!(shown(&viewer), (0, vec![]));
    key(&mut viewer, KeyCode::Left);
    assert_eq!(shown(&viewer), (0, vec![]));
    key(&mut viewer, KeyCode::Backspace);
    // Now it is https://b.test/cw.
    assert_eq!(shown(&viewer), (0, vec![]));
    key(&mut viewer, KeyCode::Delete);
    assert_eq!(shown(&viewer).1.len(), 3);
}

#[test]
fn pages_can_be_forgotten() {
    let mut viewer = visited();
    viewer.remember();
    press(&mut viewer, "mocat");
    key(&mut viewer, KeyCode::Down);
    key(&mut viewer, KeyCode::Down);
    key(&mut viewer, KeyCode::Delete);
    assert_eq!(picked(&viewer), Some("/cat"));
    assert_eq!(shown(&viewer).1.len(), 1);
    key(&mut viewer, KeyCode::Delete);
    assert_eq!((shown(&viewer), picked(&viewer)), ((0, vec![]), None));
    // This only deletes a letter, as usual.
    key(&mut viewer, KeyCode::Delete);
    press(&mut viewer, "\u{8}\u{8}ow");
    assert_eq!(shown(&viewer).1, ["★The cow  b.test/cow"]);
    key(&mut viewer, KeyCode::Down);
    key(&mut viewer, KeyCode::Delete);
    assert!(
        viewer
            .message
            .as_ref()
            .unwrap()
            .contains("bookmark is still there")
    );
    assert_eq!(shown(&viewer).1.len(), 1);
    press(&mut viewer, "\x1b");
    assert_eq!(viewer.visited.all().len(), 2);

    press(&mut viewer, "D");
    assert!(screen(&viewer).contains("Forget all 2 pages that you have been to?"));
    press(&mut viewer, "n");
    assert_eq!(viewer.visited.all().len(), 2);
    press(&mut viewer, "Dy");
    assert!(viewer.message.as_ref().unwrap().contains("Forgot them"));
    // The page on screen does not come back into the list by itself.
    viewer.remember();
    assert!(viewer.visited.all().is_empty());
    assert_eq!(viewer.bookmarks.search("").len(), 1);
    press(&mut viewer, "D");
    assert!(
        viewer
            .message
            .as_ref()
            .unwrap()
            .contains("no visited pages")
    );
    assert!(matches!(viewer.mode, Mode::Normal));
}

#[test]
fn small_screens_show_the_picked_one() {
    let mut viewer = viewer();
    for number in 10..30 {
        let url = Url::parse(&format!("https://b.test/{number}")).unwrap();
        viewer.visited.add(&url, "", number);
    }
    press(&mut viewer, "ob");
    assert_eq!(shown(&viewer).1.len(), 4);
    for _ in 0..6 {
        key(&mut viewer, KeyCode::Down);
    }
    let wanted = picked(&viewer).unwrap().to_owned();
    let (top, rows) = shown(&viewer);
    assert_eq!((top, rows.len()), (5, 4));
    assert_eq!(rows[3], format!(" b.test{wanted}"));
    viewer.event(Event::Resize(80, 2));
    assert_eq!(shown(&viewer).1.len(), 0);
    viewer.event(Event::Resize(1, 30));
    viewer.fit_page();
    assert_eq!(shown(&viewer).1.len(), MOST_SHOWN);
}

#[test]
fn only_pages_that_are_worth_it_are_noted() {
    let (server, _) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let (status, body) = match path {
            "/" => (
                "200 OK",
                "<title>Start</title><a href=/missing>Missing</a> <a href=/app>App</a> \
                <form method=post action=/answer><button>Send</button></form>",
            ),
            "/app" => (
                "200 OK",
                "<title>App</title><p id=p>first</p><button id=b>Next</button>\
                <script>history.replaceState(null, '', '/app?1');\
                b.onclick = () => { history.pushState(null, '', '/app/next'); p.textContent = 'second' };\
                p.onclick = () => { document.title = 'Late'; p.textContent = 'third' }</script>",
            ),
            "/answer" => ("200 OK", "<title>Answer</title>answer"),
            _ => ("404 Not Found", "<title>No</title>nothing"),
        };
        format!("{status}\r\nContent-Type: text/html\r\n\r\n{body}")
    });
    let mut session = Session::open(&server);
    let noted = |session: &mut Session| {
        session.viewer.remember();
        list(&session.viewer)
    };
    let arrive = |session: &mut Session, path: &str| {
        session.until(path, |viewer| {
            let entry = viewer.tab.history.get(viewer.tab.current);
            let has_title = viewer
                .page()
                .is_some_and(|page| !page.borrow().title.is_empty());
            viewer.tab.loading.is_none()
                && has_title
                && entry.is_some_and(|entry| entry.url.path() == path)
        });
    };
    arrive(&mut session, "/");
    assert_eq!(noted(&mut session), ["/ 1 Start"]);
    assert_eq!(noted(&mut session), ["/ 1 Start"]);
    session.pick("Missing");
    arrive(&mut session, "/missing");
    assert_eq!(noted(&mut session), ["/ 1 Start"]);
    // Going back or loading something again is no other visit.
    session.press("Hr");
    arrive(&mut session, "/");
    assert_eq!(noted(&mut session), ["/ 1 Start"]);
    session.pick("Send");
    arrive(&mut session, "/answer");
    assert_eq!(noted(&mut session), ["/ 1 Start"]);
    session.press("H");
    session.pick("App");
    session.until("the new address", |viewer| {
        viewer.tab.history[viewer.tab.current].url.query() == Some("1")
    });
    arrive(&mut session, "/app");
    assert_eq!(noted(&mut session), ["/ 1 Start", "/app?1 1 App"]);
    session.pick("Next");
    session.until_shown("second");
    let all = ["/ 1 Start", "/app?1 1 App", "/app/next 1 App"];
    assert_eq!(noted(&mut session), all);
    // The title comes later, and counts even if the user goes on right after that.
    session.pick("second");
    session.until("the title", |viewer| screen(viewer).contains("Late"));
    session.pick("Next");
    session.until("a new entry", |viewer| viewer.tab.current == 3);
    let all = ["/ 1 Start", "/app?1 1 App", "/app/next 1 Late"];
    assert_eq!(list(&session.viewer), all);
}

/// The path, the visits and the title of all pages in the list.
fn list(viewer: &Viewer) -> Vec<String> {
    let all = viewer.visited.all().iter();
    all.map(|known| {
        let path = known.address.splitn(4, '/').last().unwrap();
        format!("/{path} {} {}", known.visits, known.title)
    })
    .collect()
}

#[test]
fn a_page_counts_once_wherever_the_user_goes_on_it() {
    let mut viewer = viewer();
    let paths = |viewer: &mut Viewer| {
        viewer.remember();
        list(viewer)
    };
    // To another part, and with a script to a third one.
    press(&mut viewer, "fa");
    assert_eq!(
        (viewer.tab.current, paths(&mut viewer)),
        (1, vec!["/one 1 One".into()])
    );
    press(&mut viewer, "Hfa");
    assert_eq!(paths(&mut viewer), ["/one 1 One"]);
    let shown = viewer.page().unwrap();
    viewer
        .tab
        .enter(&shown, 1, "https://a.test/one#three", false);
    assert_eq!(
        (viewer.tab.current, paths(&mut viewer)),
        (2, vec!["/one 1 One".into()])
    );
    // The same address again is another visit if the user has opened it.
    show(&mut viewer, "https://a.test/one", "<title>One</title>");
    assert_eq!(paths(&mut viewer), ["/one 2 One"]);
    // Another page has taken the place of this one.
    let mut replace = |path: &str| {
        let url = Url::parse("https://a.test/").unwrap().join(path).unwrap();
        let target = Target::Existing(viewer.tab.current);
        viewer.load(Request::get(url.clone()), target, Reuse::Allowed);
        arrive(&mut viewer, page(url.as_str(), "<title>New</title>", 80));
        paths(&mut viewer)
    };
    assert_eq!(replace("/one"), ["/one 2 New"]);
    assert_eq!(replace("/new"), ["/one 2 New", "/new 1 New"]);
}

#[test]
fn other_addresses_of_a_page_count_when_the_user_gets_there() {
    let mut viewer = viewer();
    let shown = viewer.page().unwrap();
    viewer.tab.enter(&shown, 1, "https://a.test/two", false);
    viewer.remember();
    assert_eq!(list(&viewer), ["/two 1 One"]);
    press(&mut viewer, "H");
    viewer.remember();
    assert_eq!(list(&viewer), ["/two 1 One", "/one 1 One"]);
}

#[test]
fn scripts_cannot_fill_the_list() {
    let (server, _) = serve_with(|_| {
        "200 OK\r\nContent-Type: text/html\r\n\r\n<title>App</title><p id=p>wait</p><button id=b>Next</button>\
         <script>const go = (path) => { history.pushState(null, '', path); p.textContent = path };\
         setTimeout(() => { for (let i = 0; i < 9; i++) go('/own/' + i) }, 50);\
         b.onclick = () => { for (let i = 0; i < 9; i++) go('/next/' + i) }</script>"
    });
    let mut session = Session::open(&server);
    session.until_shown("/own/8");
    assert!(list(&session.viewer).is_empty());
    // The user has seen this one, although nothing has been written down since.
    session.pick("Next");
    session.until_shown("/next/8");
    assert_eq!(list(&session.viewer), ["/own/8 1 App"]);
    session.viewer.remember();
    assert_eq!(list(&session.viewer), ["/own/8 1 App", "/next/8 1 App"]);
}

#[test]
fn pages_in_frames_do_not_count() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Page</title><p>outside</p><iframe src=/in></iframe>",
        ),
        ("/in", "<title>In</title><a href=/other>Other</a>"),
        ("/other", "<title>Other</title>elsewhere"),
    ]);
    let mut session = open_plain(&server);
    session.until("the frame", |viewer| {
        is_quiet(viewer) && has_all(viewer, &["Other"])
    });
    session.viewer.remember();
    session.pick("Other");
    session.until("the other page", |viewer| {
        is_quiet(viewer) && has_all(viewer, &["elsewhere"])
    });
    session.viewer.remember();
    session.press("H");
    session.viewer.remember();
    assert_eq!(list(&session.viewer), ["/ 1 Page"]);
}

#[test]
fn pages_that_lead_to_another_one_at_once_do_not_count() {
    let mut viewer = viewer();
    let url = Url::parse("https://a.test/login").unwrap();
    viewer.load(
        Request::get(url.clone()),
        Target::Existing(0),
        Reuse::Allowed,
    );
    arrive(&mut viewer, page(url.as_str(), "<title>Login</title>", 80));
    assert!(viewer.visited.all().is_empty());
    viewer.remember();
    assert_eq!(list(&viewer), ["/login 1 Login"]);
}

#[test]
fn a_page_counts_however_soon_the_user_leaves_it() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let mut viewer = viewer();
    show(&mut viewer, "https://a.test/two", "<title>Two</title>");
    press(&mut viewer, "H");
    assert_eq!(list(&viewer), ["/one 1 One", "/two 1 Two"]);
    press(&mut viewer, "T\x1bLFs");
    show(&mut viewer, "https://a.test/three", "<title>Three</title>");
    // Closing its tab comes even before that.
    viewer.others.push(Tab::new());
    press(&mut viewer, "x");
    assert_eq!(list(&viewer).last().unwrap(), "/three 1 Three");
    // The one on screen does not get into the list again right after this.
    show(&mut viewer, "https://a.test/four", "<title>Four</title>");
    press(&mut viewer, "Dy");
    viewer.remember();
    assert!(list(&viewer).is_empty());
}

#[test]
fn other_windows_have_suggestions_too() {
    let temp = files::Temp::new("suggestions");
    let mut viewer = viewer();
    let (history, bookmarks) = (temp.0.join("history"), temp.0.join("bookmarks"));
    viewer.visited = Visited::open(Some(history.clone()));
    viewer.bookmarks = Bookmarks::open(Some(bookmarks.clone()));
    let url = |name| Url::parse(&format!("https://{name}.test/")).unwrap();
    let mut other = Visited::open(Some(history));
    other.add(&url("cat"), "Cat", now());
    other.save().unwrap();
    let mut marks = Bookmarks::open(Some(bookmarks));
    marks.toggle(&url("cow"), "Cow").unwrap();
    press(&mut viewer, "oc");
    assert_eq!(shown(&viewer).1, ["★Cow  cow.test/", " Cat  cat.test/"]);
}
