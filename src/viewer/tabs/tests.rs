//! Several pages at once, as people use them.

use super::*;
use crate::tests::serve_with;
use crate::viewer::frame_tests::{has_all, is_quiet, open_plain, serve_pages};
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
        let Mode::Hints(Hints { labels: hints, .. }) = &session.viewer.mode else {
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
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    session.press("T");
    session.press(&format!("http://{}/", silent.local_addr().unwrap()));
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

/// Opens a page with scripts or without.
fn open_with(url: &Url, has_scripts: bool) -> Session {
    if has_scripts {
        Session::open(url)
    } else {
        open_plain(url)
    }
}

/// The number of the tab that the user sees, and how many there are.
fn place(session: &Session) -> (usize, usize) {
    (session.viewer.place + 1, session.viewer.count())
}

#[test]
fn links_can_ask_for_a_tab_in_front() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p>front page<p><a href=/one target=_BLANK>Blank</a> \
             <a href=/two target=help>Help</a> <a href=/three target=help>More help</a> \
             <a href=/one target=_top>Top</a> <a href=/one target=_self>Self</a> <a href=/one target=_parent>Parent</a>
             <p><a href=mailto:x@y.test target=_blank>Mail</a> <a href=/none target=_blank>Missing</a>",
        ),
        (
            "/one",
            "<title>One</title><p>story one <a href=/more>More</a> <a href=/two target=help>Own help</a>",
        ),
        (
            "/two",
            "<title>Two</title><p>story two <a href=/more target=help>Further</a>",
        ),
        ("/three", "<title>Three</title><p>story three"),
        ("/more", "<title>More</title><p>more of it"),
    ]);
    for has_scripts in [false, true] {
        let mut session = open_with(&server, has_scripts);
        session.until_shown("front page");
        session.pick("Blank");
        session.until_shown("story one");
        assert_eq!(place(&session), (2, 2));
        session.pick("More");
        session.until_shown("more of it");
        assert_eq!(place(&session), (2, 2));
        // Going back works as if there was only one tab.
        session.press("H");
        session.until_shown("story one");
        session.press("H");
        assert!(screen(&session.viewer).contains("front page"));
        assert_eq!(place(&session), (1, 1));
        session.press("H");
        assert!(screen(&session.viewer).contains("No page to go back to"));
        session.press("X");
        session.until_shown("story one");
        assert_eq!(place(&session), (2, 2));
        // Now the user is here because they wanted to.
        session.press("H");
        assert!(screen(&session.viewer).contains("No page to go back to"));
        session.press("x");

        // Those without a name are always new, and the others share a tab.
        let steps = [
            (2, "Blank", "story one"),
            (3, "Blank", "story one"),
            (4, "Help", "story two"),
            (4, "More help", "story three"),
        ];
        for (count, link, text) in steps {
            session.press("1");
            session.pick(link);
            session.until_shown(text);
            assert_eq!(session.viewer.count(), count, "{link}");
        }
        session.press("H");
        session.until_shown("story two");
        // Its own name means itself.
        session.pick("Further");
        session.until_shown("more of it");
        assert_eq!(session.viewer.count(), 4);
        session.press("HH");
        assert!(screen(&session.viewer).contains("front page"));
        assert_eq!(place(&session), (1, 3));
        // The name belongs to the page that has given it.
        session.pick("Help");
        session.until_shown("story two");
        session.press("3");
        session.until_shown("story one");
        session.pick("Own help");
        session.until_shown("story two");
        assert_eq!(session.viewer.count(), 5);

        for link in ["Top", "Self", "Parent"] {
            session.press("1");
            session.until_shown("front page");
            session.pick(link);
            session.until_shown("story one");
            assert_eq!(place(&session), (1, 5), "{link}");
            session.press("H");
        }
        session.until_shown("front page");
        session.pick("Mail");
        session.until("a message", |viewer| viewer.message.is_some());
        assert_eq!(place(&session), (1, 5));
        session.pick("Missing");
        // Nothing comes of the tab, so the user is back where they were, maybe before anybody can see it.
        session.until_shown("The server answered 404");
        assert!(screen(&session.viewer).contains("front page"));
        assert_eq!(place(&session), (1, 5));
    }
}

#[test]
fn answers_to_forms_can_have_their_own_tab() {
    for has_scripts in [false, true] {
        let (server, requests) = serve_with(|request| {
            let body = match request.split(' ').nth(1).unwrap_or_default() {
                "/" => {
                    "<title>Front</title><form action=/find target=_blank><input name=q></form>\
                     <form action=/buy method=post><input type=hidden name=what value=milk>\
                     <button formtarget=_blank>Buy</button><button>Stay</button></form>"
                }
                "/buy" => "<title>Bought</title><p>thank you",
                _ => "<title>Found</title><p>nothing found",
            };
            format!("200 OK\r\nContent-Type: text/html\r\n\r\n{body}")
        });
        let mut session = open_with(&server, has_scripts);
        session.until_shown("Stay");
        session.press("\tcat\n");
        session.until_shown("nothing found");
        assert_eq!(place(&session), (2, 2));
        assert_eq!(session.viewer.tab.history[0].url.query(), Some("q=cat"));
        session.press("H");
        session.until_shown("Stay");
        session.press("\x1b");
        session.pick("Buy");
        session.until_shown("thank you");
        assert_eq!(place(&session), (2, 2));
        assert!(session.viewer.tab.history[0].is_answer);
        session.press("H");
        session.pick("Stay");
        session.until_shown("thank you");
        assert_eq!(place(&session), (1, 1));
        let sent = requests.try_iter().filter(|it| it.starts_with("POST /buy"));
        let sent: Vec<_> = sent.map(|request| request.ends_with("what=milk")).collect();
        assert_eq!(sent, [true, true]);
    }
}

#[test]
fn scripts_can_open_a_tab_when_the_user_does_something() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p id=p>front page</p><select id=s><option>Choose<option value=/two>Go to two</select> \
             <button id=g>Same one</button> <button id=h>Whole</button> <button id=a>Several</button> <button id=b>Later</button> \
             <button id=c>Alone</button> <button id=d>Here</button> <button id=e>Named</button> <button id=f>Fallback</button>
             <script>
               p.textContent += ` ${open('/one')} ${document.title}`;
               const link = Object.assign(document.createElement('a'), { href: '/one', target: '_blank' });
               document.body.append(link);
               link.click();
               a.onclick = () => { p.textContent = [1, 2, 3].map(() => typeof open('/one')).join() + (open('/one') === null); link.click(); };
               b.onclick = async () => {
                 const w = open('', '_blank', 'width=100');
                 p.textContent = `${w.closed} ${w === window}`;
                 await fetch('/more');
                 w.location.href = 'two';
               };
               c.onclick = () => { p.textContent = `${open('/one', '', 'noopener, width=100')} given`; };
               d.onclick = () => { setTimeout(() => { p.textContent = open('/two', '_self') === window; }, 50); };
               e.onclick = () => { const w = open('/one', 'help'); p.textContent = `same ${w === e.w}`; e.w = w; };
               s.onchange = () => { open(s.value); };
               g.onclick = () => { if (g.w) g.w.location = '/more'; else g.w = open('/one'); };
               h.onclick = () => { p.textContent = open('/two', '_top') === window; };
               f.onclick = () => { const w = open('/two'); if (w) { w.opener = null; w.focus(); } else location = '/more'; };
             </script>",
        ),
        ("/one", "<title>One</title><p>story one"),
        ("/two", "<title>Two</title><p>story two"),
        ("/more", "<title>More</title><p>more of it"),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("front page null Front");
    session.until("the end", is_quiet);
    assert_eq!((place(&session), session.address()), ((1, 1), "/"));

    // One click is good for one tab.
    session.pick("Several");
    session.until_shown("story one");
    session.press("H");
    session.until_shown("object,object,objecttrue");
    session.until("the end", is_quiet);
    assert_eq!(place(&session), (1, 1));

    session.pick("Later");
    session.until_shown("story two");
    assert_eq!(place(&session), (2, 2));
    session.press("H");
    session.until_shown("false false");
    session.pick("Alone");
    session.until_shown("story one");
    session.press("H");
    session.until_shown("null given");

    session.pick("Named");
    session.until_shown("story one");
    session.press("1");
    session.until_shown("same false");
    session.pick("Named");
    session.until("the tab", |viewer| viewer.place == 1);
    session.press("1");
    session.until_shown("same true");
    assert_eq!(place(&session), (1, 2));

    session.pick("Same one");
    session.until_shown("story one");
    session.press("1");
    session.pick("Same one");
    session.until_shown("more of it");
    assert_eq!(place(&session), (2, 3));
    session.press("H");
    session.until_shown("story one");
    session.press("H");
    session.pick("Choose");
    session.press("two\n");
    session.until_shown("story two");
    assert_eq!(place(&session), (2, 3));
    session.press("H");
    session.pick("Whole");
    session.until_shown("story two");
    assert_eq!(place(&session), (1, 2));
    session.press("H");
    session.until_shown("true");

    session.pick("Fallback");
    session.until_shown("story two");
    session.press("H");
    session.until("the end", is_quiet);
    assert_eq!((place(&session), session.address()), ((1, 2), "/"));
    session.pick("Here");
    session.until_shown("story two");
    assert_eq!((place(&session), session.address()), ((1, 2), "/two"));
}

#[test]
fn tabs_do_not_open_in_front_of_somebody_who_is_typing() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p>front page <button id=b>Button</button> <input id=i> <script>
               b.onclick = () => { setTimeout(() => open('/one'), 400); };
               i.onkeydown = (e) => { if (e.key === 'Enter') open('/one'); };</script>",
        ),
        ("/one", "<title>One</title><p>story one"),
    ]);
    let mut session = Session::open(&server);
    let has_two = |viewer: &Viewer| viewer.count() == 2;
    session.until_shown("front page");
    session.pick("Button");
    session.press("\tqu");
    session.until("the tab", has_two);
    session.press("x");
    assert_eq!(place(&session), (1, 2));
    assert!(screen(&session.viewer).contains("qux"));
    session.press("\x1b2x");
    // An address belongs to the tab where the user has started to type it.
    session.pick("Button");
    session.press("ocat");
    let end = Instant::now() + Duration::from_millis(900);
    session.until("some time", |_| Instant::now() >= end);
    assert_eq!(place(&session), (1, 1));
    assert!(screen(&session.viewer).contains("Go to: cat"));
    session.press("\x1b");
    session.until_shown("story one");
    assert_eq!(place(&session), (2, 2));
    session.press("H");
    // Enter means that they are done.
    session.press("\t\n");
    session.until_shown("story one");
    assert_eq!(place(&session), (2, 2));
}

#[test]
fn pages_in_frames_need_permission_to_open_tabs() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><iframe name=main src=/main></iframe><iframe src='/in?Free'></iframe>\
             <iframe sandbox=allow-scripts src='/in?Locked'></iframe>\
             <iframe sandbox='allow-scripts allow-popups' src='/in?Open'></iframe>",
        ),
        ("/main", "<p>main part"),
        (
            "/in",
            "<button id=b></button> <a id=a href=/one target=main></a> <p id=p>-</p><script>
               const name = location.search.slice(1);
               [b.textContent, a.textContent] = [name, `${name} link`];
               open('/one'); open('/one', 'main');
               b.onclick = () => { open('/one'); p.textContent = `${name} tried`; };</script>",
        ),
        ("/one", "<title>One</title><p>story one"),
    ]);
    let mut session = Session::open(&server);
    let all = |viewer: &Viewer| has_all(viewer, &["main part", "Free", "Locked", "Open"]);
    session.until("everything", all);
    session.until("the end", is_quiet);
    assert_eq!(place(&session), (1, 1));
    session.pick("Locked");
    session.until("the end", |viewer| has_all(viewer, &["Locked tried"]));
    session.until("the end", is_quiet);
    assert_eq!(place(&session), (1, 1));
    for name in ["Free", "Open"] {
        session.pick(name);
        session.until_shown("story one");
        assert_eq!(place(&session), (2, 2));
        session.press("H");
    }
    // There is a frame that has this name.
    session.pick("Free link");
    session.until("the frame", |viewer| {
        has_all(viewer, &["story one"]) && !has_all(viewer, &["main part"])
    });
    assert_eq!(place(&session), (1, 1));
}

#[test]
fn pages_that_nobody_sees_do_not_open_tabs() {
    let server = serve_pages(&[
        ("/", "<title>Front</title><p>front page <a href=/ad>Ad</a>"),
        (
            "/ad",
            "<title>Ad</title><p>buy this<script>open('/more'); setTimeout(() => open('/more', 'x'), 100);</script>",
        ),
        ("/more", "<title>More</title><p>buy more"),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("front page");
    session.pick_with("F", "Ad");
    load(&mut session);
    session.press("J");
    session.until_shown("buy this");
    session.until("the end", is_quiet);
    assert_eq!((place(&session), session.address()), ((2, 2), "/ad"));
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
    assert!(!screen(&session.viewer).contains("answered 404"));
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
fn tabs_in_the_background_wait_for_late_pictures() {
    let (server, _) = serve_with(|request| {
        let (kind, content) = match request.split(' ').nth(1) {
            Some("/late.svg") => {
                std::thread::sleep(IMAGE_PATIENCE * 2);
                let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='400' height='32'>\
                           <text y='16'>a late picture</text></svg>";
                ("image/svg+xml", svg)
            }
            Some("/slow") => (
                "text/html",
                "<title>Slow</title><p>text<p><img src=/late.svg>",
            ),
            _ => ("text/html", "<p>front page <a href=/slow>Slow</a>"),
        };
        format!("200 OK\r\nContent-Type: {kind}\r\n\r\n{content}")
    });
    let mut session = open_plain(&server);
    session.until_shown("front page");
    session.pick_with("F", "Slow");
    load(&mut session);
    let page = session.viewer.others[0].page().unwrap();
    assert!(!page.borrow().awaits_refit() && !page.borrow().is_stale());
    assert!(
        page.borrow()
            .painting
            .grid
            .to_text()
            .contains("a late picture")
    );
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

/// Starts Ocelot the way it starts for a user, who has their files in a folder.
fn start(dir: &std::path::Path, url: Option<Url>, has_scripts: bool) -> Session {
    let mut viewer = Viewer::new(80, 12, Loader::forgetful());
    if has_scripts {
        let any = Url::parse("http://127.0.0.1/").unwrap();
        lock(&viewer.loader.scripts.sites).set(&any, true).unwrap();
    }
    crate::session::wait_for_locks(dir);
    viewer.session = crate::session::Session::new(Some(dir.to_owned()));
    viewer.start(url);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    Session { runtime, viewer }
}

fn quit(mut session: Session, key: char) {
    let _guard = session.runtime.enter();
    let flow = session.viewer.event(Event::Key(KeyCode::Char(key).into()));
    assert_eq!(flow, Flow::Quit);
    session.viewer.remember();
}

const LONG: &[(&str, &str)] = &[
    (
        "/",
        "<title>Front</title><p>front page <a href=/long>Long</a> <a href=/two>Second</a>",
    ),
    (
        "/long",
        "<title>Long</title><style>* { margin: 0 }</style><p>start <a href=/more>More</a>\
         <p style='height: 200em'></p><p id=x>far down</p><p style='height: 200em'></p><p>end",
    ),
    ("/two", "<title>Two</title><p>story two <input name=q>"),
    ("/more", "<title>More</title><p>more of it"),
];

#[test]
fn tabs_come_back_the_next_time() {
    let server = serve_pages(LONG);
    for has_scripts in [false, true] {
        let temp = files::Temp::new(&format!("tabs-{has_scripts}"));
        let mut session = start(&temp.0, None, has_scripts);
        assert!(matches!(session.viewer.mode, Mode::Address { .. }));
        session.press(server.as_str());
        session.press("\n");
        session.until_shown("front page");
        session.pick_with("F", "Long");
        session.pick_with("F", "Second");
        load(&mut session);
        session.press("J");
        session.pick("More");
        session.until_shown("more of it");
        session.press("H");
        session.until_shown("start");
        session.press("ddddd");
        let row = session.viewer.tab.history[0].scroll;
        assert_eq!(row, 25);
        quit(session, 'q');

        let mut session = start(&temp.0, None, has_scripts);
        assert!(screen(&session.viewer).contains("3 tabs are from last time"));
        let names = bar(&session.viewer);
        let names: Vec<_> = names.split_whitespace().collect();
        assert_eq!(names, ["1", "Front", "2", "…", "Long", "3", "Two"]);
        // Scrolling before the page is there does not lose the place.
        assert!(session.viewer.page().is_none());
        session.viewer.scroll_by(1);
        session.until("the page", |viewer| {
            viewer.page().is_some_and(|page| page.borrow().has_view())
        });
        load(&mut session);
        assert_eq!(session.viewer.tab.history[0].scroll, row);
        // The others wait until the user goes there.
        let is_there = |tab: &Tab| tab.page().is_some() || tab.loading.is_some();
        assert!(!session.viewer.others.iter().any(is_there));
        session.press("L");
        session.until_shown("more of it");
        session.press("J");
        session.until_shown("story two");
        session.press("x");
        // Closing the terminal is a way to quit, too.
        session.viewer.remember();
        drop(session);

        let mut session = start(&temp.0, None, has_scripts);
        session.until_shown("more of it");
        assert_eq!((session.viewer.others.len(), session.viewer.place), (1, 1));
        session.press("H");
        session.until("the way back", |viewer| {
            viewer.tab.current == 0 && viewer.tab.loading.is_none()
        });
        assert_eq!(session.viewer.tab.history[0].scroll, row);
    }
}

const STORY: &[(&str, &str)] = &[(
    "/",
    "<title>Cat</title><nav><p>Menu</p></nav><style>p { margin: 0; height: 320px }</style>\
     <p>One. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night.</p>\
     <p>Two. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night.</p>\
     <p>Three. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night.</p>\
     <p>Four. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night.</p>\
     <p>Five. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night.</p>",
)];

#[test]
fn the_reading_view_comes_back_the_next_time() {
    let server = serve_pages(STORY);
    for has_scripts in [false, true] {
        let temp = files::Temp::new(&format!("reading-{has_scripts}"));
        let mut session = start(&temp.0, None, has_scripts);
        session.press(server.as_str());
        session.press("\n");
        session.until_shown("Menu");
        session.press("a");
        session.until("the article", Viewer::shows_article);
        session.press("jjj");
        session.viewer.scroll_by(56);
        quit(session, 'q');

        let mut session = start(&temp.0, None, has_scripts);
        session.until("the article", Viewer::shows_article);
        assert_eq!(session.viewer.tab.history[0].scroll, 59);
        assert!(screen(&session.viewer).contains("Four."));
        session.press("a");
        session.until("the page", |viewer| !viewer.shows_article());
        assert!(screen(&session.viewer).contains("Four."));
        quit(session, 'q');
        let mut session = start(&temp.0, None, has_scripts);
        session.until_shown("Four.");
        assert!(!session.viewer.shows_article());
    }
}

#[test]
fn problems_are_shown_before_the_note_about_the_tabs() {
    let server = serve_pages(LONG);
    let temp = files::Temp::new("tabs-problem");
    let mut session = start(&temp.0, None, false);
    session.press(server.as_str());
    session.press("\n");
    session.until_shown("front page");
    quit(session, 'q');

    crate::session::wait_for_locks(&temp.0);
    let mut viewer = Viewer::new(80, 12, Loader::forgetful());
    viewer.session = crate::session::Session::new(Some(temp.0.clone()));
    viewer.unread = Some("There is a typo".into());
    viewer.start(None);
    viewer.give_news();
    assert_eq!(viewer.tab.history.len(), 1);
    assert_eq!(viewer.message.as_deref(), Some("There is a typo"));
}

#[test]
fn a_quick_look_is_not_remembered() {
    let server = serve_pages(LONG);
    let temp = files::Temp::new("tabs-quick");
    let count = || std::fs::read_dir(&temp.0).map_or(0, Iterator::count);
    let mut session = start(&temp.0, Some(server.clone()), false);
    session.until_shown("front page");
    session.viewer.remember();
    assert_eq!(count(), 0);
    // This would be a loss.
    session.pick_with("F", "Second");
    session.viewer.remember();
    assert_eq!(count(), 2);
    // Its address is enough, even if it has not loaded.
    quit(session, 'q');
    let mut session = start(&temp.0, Some(server.join("/more").unwrap()), false);
    session.until_shown("more of it");
    quit(session, 'q');
    let mut session = start(&temp.0, None, false);
    assert_eq!(session.viewer.count(), 2);
    session.press("J");
    session.until_shown("story two");
    session.press("x");
    session.until_shown("front page");
    quit(session, 'q');
    let mut session = start(&temp.0, None, false);
    assert_eq!(session.viewer.count(), 1);
    let shown = screen(&session.viewer);
    assert!(shown.contains("This page is from last time"), "{shown}");
    // The user has been there before, and not again.
    session.until("the page", |viewer| viewer.tab.loading.is_none());
    session.viewer.remember();
    assert!(session.viewer.visited.all().is_empty());
    quit(session, 'Q');
    assert_eq!(count(), 0);
}

#[test]
fn quitting_only_asks_if_something_is_lost() {
    let server = serve_pages(LONG);
    let temp = files::Temp::new("tabs-quit");
    let mut session = start(&temp.0, Some(server.clone()), false);
    session.until_shown("front page");
    session.pick_with("F", "Second");
    load(&mut session);
    session.press("J\tmilk\x1bK");
    session.press("q");
    assert!(
        screen(&session.viewer).contains("What you have entered on a page will be lost. Quit?")
    );
    session.press("n");
    session.press("Q");
    assert!(screen(&session.viewer).contains("Quit and forget 2 tabs?"));
    session.press("n");
    session.viewer.remember();
    assert_eq!(std::fs::read_dir(&temp.0).unwrap().count(), 2);
    session.press("Q");
    quit(session, 'y');
    assert_eq!(std::fs::read_dir(&temp.0).unwrap().count(), 0);
    assert!(matches!(
        start(&temp.0, None, false).viewer.mode,
        Mode::Address { .. }
    ));
}

#[test]
fn only_what_can_be_loaded_again_is_remembered() {
    let entry = |path: &str, scroll| Entry {
        areas: Places::default(),
        url: Url::parse("https://a.test/").unwrap().join(path).unwrap(),
        page: None,
        scroll,
        is_answer: false,
        is_noted: true,
        state: 0,
        frames: Vec::new(),
        is_article: false,
    };
    let saved = |history: Vec<Entry>, current| {
        let tab = Tab {
            history,
            current,
            title: "Title".into(),
            ..Tab::new()
        };
        let saved = tab.to_saved()?;
        let places = saved.places.iter();
        let places: Vec<_> = places
            .map(|place| format!("{}{}", place.row, place.url.path()))
            .collect();
        Some((saved.title, places.join(" "), saved.current))
    };
    let expect =
        |title: &str, places: &str, current| Some((title.to_owned(), places.to_owned(), current));
    assert_eq!(saved(vec![], 0), None);
    // The answer to a form would need the form.
    let answer = || Entry {
        is_answer: true,
        ..entry("answer", 0)
    };
    assert_eq!(saved(vec![answer()], 0), None);
    let history = || vec![entry("a", 1), answer(), entry("b", 2)];
    assert_eq!(saved(history(), 1), expect("", "1/a 2/b", 0));
    assert_eq!(saved(history(), 2), expect("Title", "1/a 2/b", 1));
    // These only differ in what was in a frame.
    let history = || vec![entry("a", 1), entry("a", 2), entry("a", 3), entry("b", 4)];
    assert_eq!(saved(history(), 1), expect("Title", "2/a 4/b", 0));
    assert_eq!(saved(history(), 3), expect("Title", "3/a 4/b", 1));
    let long = "x".repeat(LONGEST_ADDRESS);
    assert_eq!(
        saved(vec![entry("a", 1), entry(&long, 2)], 1),
        expect("", "1/a", 0)
    );
    let many = || {
        (0..100)
            .map(|number| entry(&format!("{number}"), number))
            .collect()
    };
    let (_, places, current) = saved(many(), 70).unwrap();
    assert!(
        places.starts_with("31/31 ") && places.ends_with(" 80/80"),
        "{places}"
    );
    assert_eq!((places.split(' ').count(), current), (MOST_PLACES, 39));
    let (_, places, current) = saved(many(), 3).unwrap();
    assert!(
        places.starts_with("0/0 ") && places.ends_with(" 13/13"),
        "{places}"
    );
    assert_eq!(current, 3);
}

/// A viewer with tabs that have these titles.
fn with_titles(cols: u16, rows: u16, titles: &[&str]) -> Viewer {
    let mut viewer = Viewer::new(cols, rows, Loader::forgetful());
    for (index, title) in titles.iter().enumerate() {
        if index > 0 {
            viewer
                .others
                .push(std::mem::replace(&mut viewer.tab, Tab::new()));
            viewer.tab.presence = Presence::Shown;
            viewer.place += 1;
        }
        let url = Url::parse("https://www.a.test/page").unwrap();
        let html = format!("<title>{title}</title><p>text");
        let page = Page::new(url, html, cols.into(), rows.into()).unwrap();
        viewer.tab.take_in(page, Target::New);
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
            caller: None,
        });
        let start = Instant::now();
        let (index, _) = unseen_loaded(&mut tabs, start).await;
        assert_eq!(index, 1);
        assert!(start.elapsed() >= QUIET);
    });
}
