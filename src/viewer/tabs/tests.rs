//! Several pages at once, as people use them.

use super::*;
use crate::tests::serve_with;
use crate::viewer::frame_tests::{open_plain, serve_pages};
use crate::viewer::live_tests::{Session, screen};

/// The bar with the tabs, or the last row of the page if there is none.
fn bar(viewer: &Viewer) -> String {
    let screen = screen(viewer);
    let rows: Vec<_> = screen.lines().collect();
    rows[rows.len() - 2].trim_end().to_owned()
}

fn text(viewer: &Viewer) -> String {
    let page = viewer.page().unwrap();
    page.borrow().painting.grid.to_text()
}

fn is_loading(viewer: &Viewer) -> bool {
    let mut tabs = viewer.others.iter().chain([&viewer.tab]);
    tabs.any(|tab| tab.loading.is_some())
}

/// Waits until all tabs have loaded.
fn load(session: &mut Session) {
    session.until("all tabs", |viewer| !is_loading(viewer));
}

const PAGES: &[(&str, &str)] = &[
    (
        "/",
        "<title>Front</title><p>front page<p><a href=/one>First</a> <a href=/two target=x>Second</a> \
         <a href=/three>Third</a> <a href=mailto:x>Mail</a> <button>Button</button> <input value=field>",
    ),
    (
        "/one",
        "<title>One</title><p>story one <a href=/more>More</a>",
    ),
    ("/two", "<title>Two</title><p>story two"),
    ("/three", "<title>Three</title><p>story three"),
    ("/more", "<title>More</title><p>more of it"),
];

#[test]
fn links_open_in_tabs_behind_the_page() {
    let server = serve_pages(PAGES);
    for plain in [true, false] {
        let mut session = if plain {
            open_plain(&server)
        } else {
            Session::open(&server)
        };
        session.until_shown("Third");
        assert!(!session.viewer.has_bar());
        // Only what leads to another page can be opened.
        session.press("F");
        let Mode::Hints { hints, .. } = &session.viewer.mode else {
            panic!("no labels");
        };
        assert_eq!(hints.len(), 3);
        session.press("\x1b");
        for link in ["First", "Second", "Third"] {
            session.pick_with("F", link);
        }
        assert!(screen(&session.viewer).contains("front page"));
        assert_eq!(bar(&session.viewer).matches("… 127").count(), 3);
        load(&mut session);
        let names = bar(&session.viewer);
        let names: Vec<_> = names.split_whitespace().collect();
        let expected = ["1", "Front", "2", "One", "3", "Two", "4", "Three"];
        assert_eq!(names, expected);

        session.press("J");
        session.until_shown("story one");
        assert_eq!(session.address(), "/one");
        session.pick("More");
        session.until_shown("more of it");
        session.press("KK");
        session.until_shown("story three");
        load(&mut session);
        let pages = session.viewer.others[1].history.iter();
        let kept: Vec<_> = pages.map(|entry| entry.page.is_some()).collect();
        assert_eq!(kept, [false, true]);
        // Each tab has its own way back.
        session.press("H");
        assert!(screen(&session.viewer).contains("No page to go back to"));
        session.press("2H");
        session.until_shown("story one");
        session.press("5");
        assert!(screen(&session.viewer).contains("There are only 4 tabs"));
        // Closing goes on with the next one, so that people can read them one after the other.
        session.press("x");
        session.until_shown("story two");
        session.press("x");
        session.until_shown("story three");
        session.press("x");
        session.until_shown("front page");
        assert!(!session.viewer.has_bar());
        session.press("x");
        assert!(screen(&session.viewer).contains("This is the only tab"));
        session.press("J");
        assert!(screen(&session.viewer).contains("There are no other tabs"));

        session.press("XXX");
        session.until_shown("story one");
        assert_eq!(session.viewer.place, 1);
        session.press("L");
        session.until_shown("more of it");
        session.press("X");
        assert!(screen(&session.viewer).contains("There is no closed tab"));
    }
}

#[test]
fn addresses_open_in_tabs_in_front() {
    let server = serve_pages(PAGES);
    let mut session = open_plain(&server);
    session.until_shown("front page");
    session.pick_with("F", "Second");
    load(&mut session);
    session.press("T");
    assert!(screen(&session.viewer).contains("In a new tab:"));
    session.press("\x1b");
    assert_eq!(session.viewer.count(), 2);
    session.press("T");
    session.press(server.join("/three").unwrap().as_str());
    session.press("\n");
    session.until_shown("story three");
    assert_eq!((session.viewer.place, session.viewer.count()), (2, 3));
    // This one goes back to where the user was.
    session.press("x");
    assert!(screen(&session.viewer).contains("front page"));

    // Nothing is left of tabs that never had anything.
    session.press("T");
    session.press(server.join("/one").unwrap().as_str());
    session.press("\n\x1b");
    assert!(screen(&session.viewer).contains("front page"));
    assert_eq!(session.viewer.count(), 2);
    session.press("Thttp://127.0.0.1:1/\n");
    session.until_shown("Could not load");
    assert!(screen(&session.viewer).contains("front page"));
    assert_eq!(session.viewer.count(), 2);

    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT);
    session.press("o");
    session.press(server.join("/one").unwrap().as_str());
    let guard = session.runtime.enter();
    session.viewer.event(Event::Key(enter));
    drop(guard);
    session.until_shown("story one");
    assert_eq!(session.viewer.count(), 3);
}

#[test]
fn the_first_page_does_not_need_another_tab() {
    let server = serve_pages(PAGES);
    let mut session = open_plain(&server.join("/two").unwrap());
    session.viewer = Viewer::new(80, 12, Loader::forgetful());
    session.press("T");
    session.press(server.join("/one").unwrap().as_str());
    session.press("\n");
    session.until_shown("story one");
    assert_eq!(session.viewer.count(), 1);
}

#[test]
fn problems_in_the_background_do_not_get_in_the_way() {
    let (server, _) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        match path {
            "/" => "200 OK\r\nContent-Type: text/html\r\n\r\n<p>front page<p><a href=http://127.0.0.1:1/>Gone</a> \
                    <a href=/a.pdf>File</a> <a href=/b.pdf>Another</a> <a href=/none>Missing</a>"
                .into(),
            "/none" => "404 Not Found\r\nContent-Type: text/html\r\n\r\n<p>no such page".into(),
            _ => format!("200 OK\r\nContent-Type: application/pdf\r\n\r\n%PDF-{path}"),
        }
    });
    let mut session = open_plain(&server);
    session.viewer.folder = Some("/nowhere".into());
    session.until_shown("front page");
    session.pick_with("F", "Gone");
    // The user goes on with something else, and learns about it afterwards.
    session.press("ocat");
    load(&mut session);
    assert_eq!(session.viewer.count(), 1);
    assert!(screen(&session.viewer).contains("Go to: cat"));
    session.press("\x1b");
    session.until_shown("Could not load http://127.0.0.1:1/");

    session.pick_with("F", "File");
    session.pick_with("F", "Another");
    load(&mut session);
    assert_eq!(session.viewer.count(), 1);
    // Either can be the first.
    session.until_shown("Save ");
    let (first, second) = match screen(&session.viewer).contains("Save a.pdf") {
        true => ("Save a.pdf", "Save b.pdf"),
        false => ("Save b.pdf", "Save a.pdf"),
    };
    session.until_shown(first);
    session.press("n");
    session.until_shown(second);
    session.press("n");

    session.press("T");
    session.press(server.join("/a.pdf").unwrap().as_str());
    session.press("\n");
    session.until_shown("Save a.pdf");
    assert_eq!(session.viewer.count(), 1);
    session.press("n");

    // The tab before the user's own disappears.
    session.pick_with("F", "Gone");
    session.press("T");
    session.press(server.join("/none").unwrap().as_str());
    session.press("\n");
    assert_eq!((session.viewer.place, session.viewer.count()), (2, 3));
    load(&mut session);
    assert_eq!((session.viewer.place, session.viewer.count()), (1, 2));
    session.press("x");

    session.pick_with("F", "Missing");
    load(&mut session);
    assert!(!screen(&session.viewer).contains("404"));
    session.press("J");
    session.until_shown("no such page");
    assert!(screen(&session.viewer).contains("The server answered 404"));
}

#[test]
fn pages_with_scripts_load_in_the_background_and_then_stand_still() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p id=p>front page <a id=a href=/slow>Slow</a> <a href=/ask>Ask</a> <a href=/away>Away</a>\
             <script>a.onclick = (e) => { e.preventDefault(); p.textContent = 'clicked'; }</script>",
        ),
        (
            "/slow",
            "<p id=p>starting</p><p id=q></p><iframe src=/inner></iframe><script>
               let turns = 0;
               setTimeout(() => { p.textContent = 'complete'; history.replaceState(null, '', '/other'); }, 600);
               setInterval(() => { q.textContent = `turn ${++turns}`; }, 50);</script>",
        ),
        ("/inner", "<p>in the frame"),
        (
            "/ask",
            "<p id=p>before</p><script>setTimeout(() => { p.textContent = `said ${confirm('Sure?')}`; }, 300);</script>",
        ),
        ("/away", "<p>wrong<script>setTimeout(() => { location = '/there'; }, 300);</script>"),
        ("/there", "<p>right"),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("front page");
    session.pick_with("F", "Slow");
    session.pick_with("F", "Ask");
    session.pick_with("F", "Away");
    load(&mut session);
    // Links open without a word to the scripts of the page.
    assert!(screen(&session.viewer).contains("front page"));
    assert!(session.viewer.message.is_none());

    let turn = |session: &Session| {
        let text = text(&session.viewer);
        let turn = text
            .split("turn ")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next();
        turn.unwrap().parse::<usize>().unwrap()
    };
    session.press("J");
    let shown = text(&session.viewer);
    assert!(
        shown.contains("complete") && shown.contains("in the frame"),
        "{shown}"
    );
    let first = turn(&session);
    session.until("a turn", |viewer| {
        let page = viewer.page().unwrap();
        let text = page.borrow().painting.grid.to_text();
        !text.contains(&format!("turn {first} ")) && !text.contains(&format!("turn {first}\n"))
    });
    session.until("the address", |viewer| {
        viewer.tab.history[0].url.path() == "/other"
    });
    session.press("K");
    session.press("J");
    let last = turn(&session);
    session.press("K");
    let wait = |session: &mut Session, millis| {
        let end = Instant::now() + Duration::from_millis(millis);
        session.until("some time", |_| Instant::now() >= end);
    };
    wait(&mut session, 1200);
    session.press("J");
    // The first thing to arrive can be from before.
    wait(&mut session, 200);
    let now = turn(&session);
    assert!((last + 1..last + 15).contains(&now), "{last} {now}");

    session.press("J");
    session.until_shown("Sure?");
    session.press("y");
    session.until_shown("said true");
    session.press("J");
    session.until_shown("right");
}

#[test]
fn tabs_can_be_seen_before_they_have_loaded() {
    let server = serve_pages(&[
        ("/", "<p>front page <a href=/slow>Slow</a>"),
        (
            "/slow",
            "<p id=p>starting</p><script>setTimeout(() => { p.textContent = 'complete'; }, 2500);</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("front page");
    session.pick_with("F", "Slow");
    session.press("J");
    session.until_shown("starting");
    session.until_shown("complete");
}

#[test]
fn pages_go_on_loading_when_the_user_leaves_them() {
    let server = serve_pages(&[
        ("/", "<title>Front</title><p>front page"),
        (
            // Something happens all the time, as on pages that load one thing after the other.
            "/busy.js",
            "function busy(then) {
               let steps = 0;
               const timer = setInterval(() => {
                 q.textContent = `step ${++steps}`;
                 if (steps === 10) { clearInterval(timer); then(); }
               }, 90);
             }",
        ),
        (
            "/slow",
            "<p id=p>starting</p><p id=q></p><p style='height: 50em'></p><p>end
             <script src=/busy.js></script><script>
               history.replaceState({ from: 'before' }, '', '/other');
               busy(() => { document.title = 'Slow'; p.textContent = `complete ${history.state.from}`; });
             </script>",
        ),
        (
            "/later",
            "<title>Later</title><p>not yet</p><p id=q></p><script src=/busy.js></script>
             <script>busy(() => { location = '/there'; });</script>",
        ),
        (
            "/away",
            "<p>wrong<script>setTimeout(() => { location = '/there'; }, 300);</script>",
        ),
        ("/there", "<title>There</title><p>right"),
    ]);
    let mut session = Session::open(&server);
    let open = |session: &mut Session, path: &str| {
        session.press("T");
        session.press(server.join(path).unwrap().as_str());
        session.press("\n");
    };
    session.until_shown("front page");
    open(&mut session, "/slow");
    session.until("the address", |viewer| {
        let tab = &viewer.tab;
        tab.page().is_some() && tab.history[0].url.path() == "/other"
    });
    session.until_shown("starting");
    session.press("jj");
    session.press("1");
    assert!(
        bar(&session.viewer).contains("2 … 127"),
        "{}",
        bar(&session.viewer)
    );
    // Who comes back before it has loaded does not have to wait for it, and can leave again.
    session.press("2");
    assert_eq!(
        (session.address(), session.viewer.tab.history[0].scroll),
        ("/other", 2)
    );
    session.press("g");
    assert!(screen(&session.viewer).contains("starting"));
    session.press("1");
    load(&mut session);
    assert!(
        bar(&session.viewer).contains("2 Slow"),
        "{}",
        bar(&session.viewer)
    );
    session.press("2");
    assert!(screen(&session.viewer).contains("complete before"));

    // Nobody has seen this one before it goes on to another.
    open(&mut session, "/away");
    session.press("1");
    load(&mut session);
    assert!(
        bar(&session.viewer).contains("3 There"),
        "{}",
        bar(&session.viewer)
    );
    // Here the user would not find what they have seen.
    open(&mut session, "/later");
    session.until_shown("not yet");
    session.press("1");
    load(&mut session);
    assert!(
        bar(&session.viewer).contains("2 Later"),
        "{}",
        bar(&session.viewer)
    );
    session.press("2");
    session.until_shown("right");
}

#[test]
fn tabs_that_nobody_visits_give_up_their_pages() {
    let server = serve_pages(&[
        (
            "/",
            "<p>front page <a href=/a>First</a> <a href=/b>Second</a> <a href=/c>Third</a> <a href=/d>Fourth</a> \
             <a href=/e>Fifth</a>",
        ),
        ("/a", "<p>page a <input name=q>"),
        ("/b", "<title>Page two</title><p>page b"),
        ("/c", "<p>page c"),
        ("/d", "<p>page d"),
        ("/e", "<p>page e"),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("front page");
    session.pick_with("F", "First");
    session.press("J");
    session.until_shown("page a");
    session.press("\tmilk\x1b");
    session.press("K");
    for link in ["Second", "Third", "Fourth", "Fifth"] {
        session.pick_with("F", link);
        load(&mut session);
    }
    // The links opened from the front page are right behind it, and what the user has typed stays.
    let has_page = |tab: &Tab| tab.page().is_some();
    let kept: Vec<_> = session.viewer.others.iter().map(has_page).collect();
    assert_eq!(kept, [false, true, true, true, true]);
    assert!(bar(&session.viewer).contains("2 Page two"));
    session.press("J");
    session.until_shown("page b");
    session.press("KK");
    session.until_shown("milk");
}

#[test]
fn quitting_asks_if_there_are_several_tabs() {
    let server = serve_pages(PAGES);
    let mut session = open_plain(&server);
    session.until_shown("front page");
    session.pick_with("F", "First");
    session.press("q");
    assert!(screen(&session.viewer).contains("2 tabs are open. Quit?"));
    session.press("n");
    session.press("q");
    let key = Event::Key(KeyCode::Char('y').into());
    assert_eq!(session.viewer.event(key), Flow::Quit);
}

/// A viewer with tabs that have these titles.
fn with_titles(cols: u16, rows: u16, titles: &[&str]) -> Viewer {
    let mut viewer = Viewer::new(cols, rows, Loader::forgetful());
    for (index, title) in titles.iter().enumerate() {
        if index > 0 {
            viewer
                .others
                .push(std::mem::replace(&mut viewer.tab, Tab::new()));
            viewer.place += 1;
        }
        let url = Url::parse("https://www.a.test/page").unwrap();
        let html = format!("<title>{title}</title><p>text");
        let base = Some(url.to_string());
        let mut doc = crate::page::parse(&html.into(), cols.into(), rows.into(), base, None, "");
        doc.resolve_at_time_origin();
        let page = Page::new(url, doc, cols.into()).unwrap();
        viewer.tab.take_in(page, Target::New, true);
    }
    viewer.fit_rows();
    viewer
}

/// The bar without its colors, and the part of it that stands out.
fn drawn(viewer: &Viewer) -> (String, String) {
    let bar = viewer.bar();
    let start = bar.find("\x1b[0;7m").unwrap() + "\x1b[0;7m".len();
    let end = start + bar[start..].find('\x1b').unwrap();
    let plain = bar
        .replace("\x1b[0;7m", "")
        .replace("\x1b[0m", "")
        .replace("\x1b[K", "");
    (plain, bar[start..end].trim().to_owned())
}

#[test]
fn the_bar_has_room_for_every_tab_or_shows_where_the_others_are() {
    let titles = [
        "A page with a very long title that goes on",
        "",
        "Hà Nội\u{1b}[2J",
        "日本語日本語日本語日本語",
    ];
    let mut viewer = with_titles(80, 12, &titles);
    let (bar, current) = drawn(&viewer);
    let expected = [
        " 1 A page with a v… ",
        " 2 a.test/page      ",
        " 3 Hà Nội[2J        ",
        " 4 日本語日本語日…  ",
    ];
    assert_eq!(bar, expected.concat());
    assert_eq!(current, "4 日本語日本語日…");
    assert_eq!(viewer.rows, 10);
    viewer.event(Event::Resize(40, 3));
    assert!(!viewer.has_bar());
    assert_eq!(viewer.rows, 2);

    let names: Vec<_> = (1..=20).map(|number| format!("Page {number}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let mut viewer = with_titles(60, 12, &names);
    let shown = |viewer: &Viewer| {
        let (bar, current) = drawn(viewer);
        assert!(width(&bar) <= 60, "{bar}");
        let mut names: Vec<_> = bar.split("  ").map(str::trim).collect();
        names.retain(|name| !name.is_empty());
        (names.join("|"), current)
    };
    let (bar, current) = shown(&viewer);
    assert_eq!(bar, "‹ 17 Page 17|18 Page 18|19 Page 19|20 Page 20");
    assert_eq!(current, "20 Page 20");
    viewer.switch_tab(9);
    let (bar, current) = shown(&viewer);
    assert_eq!(bar, "‹ 8 Page 8|9 Page 9|10 Page 10|11 Page 11|›");
    assert_eq!(current, "10 Page 10");
    viewer.switch_tab(0);
    let (bar, _) = shown(&viewer);
    assert_eq!(bar, "1 Page 1|2 Page 2|3 Page 3|4 Page 4|›");
}

#[test]
fn work_in_the_background_waits_for_the_user() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let mut tabs = [Tab::new(), Tab::new()];
        let url = Url::parse("https://a.test/").unwrap();
        tabs[1].loading = Some(Loading {
            url,
            label: "",
            target: Target::New,
            page: Box::pin(async { Err("nothing".into()) }),
            wanted: None,
        });
        let start = Instant::now();
        let (index, _) = unseen_loaded(&mut tabs, start).await;
        assert_eq!(index, 1);
        assert!(start.elapsed() >= QUIET);
    });
}
