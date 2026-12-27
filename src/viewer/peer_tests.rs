//! Uses several pages of a site at the same time, in tabs and in frames.

use super::frame_tests::{has_all, is_quiet, serve_pages};
use super::live_tests::{Session, screen};
use super::*;

/// The number of the tab that the user sees, and how many there are.
fn place(session: &Session) -> (usize, usize) {
    (session.viewer.place + 1, session.viewer.count())
}

/// Opens another page in a new tab in front of the user.
fn open_tab(session: &mut Session, url: &Url) {
    session.press("T");
    session.press(url.as_str());
    session.press("\n");
}

const SHOP: &str = "<title>Shop</title><p id=p>front page</p><p id=q></p>
    <button id=b>Log out</button> <button id=c>Say it</button><script>
        const heard = [], tell = (text) => { heard.push(text); p.textContent = heard.join('; '); };
        const channel = new BroadcastChannel('shop');
        channel.onmessage = (e) => { tell(`${JSON.stringify(e.data)} ${e.origin === origin} ${document.visibilityState}`); };
        onstorage = (e) => { tell(`${e.key} ${e.oldValue} to ${e.newValue} from ${new URL(e.url).pathname}`); };
        const show = () => { q.textContent = `user ${localStorage.user}, count ${sessionStorage.count ?? 'none'}`; };
        addEventListener('storage', show);
        show();
        sessionStorage.count = Number(sessionStorage.count ?? 0) + 1;
        b.onclick = () => { delete localStorage.user; show(); };
        c.onclick = () => { channel.postMessage({ list: [1, new Date(0)] }); };
    </script>";

#[test]
fn tabs_of_a_site_share_what_is_stored() {
    let server = serve_pages(&[
        ("/", SHOP),
        ("/two", SHOP),
        (
            "/login",
            "<title>Login</title><p id=p>login</p><script>
               localStorage.user = 'Ann'; localStorage.user = 'Bob'; p.textContent = `done ${sessionStorage.count}`;</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("user undefined, count none");
    session.until("the end", is_quiet);
    open_tab(&mut session, &server.join("/login").unwrap());
    // What belongs to a tab stays there.
    session.until_shown("done undefined");
    session.until("the end", is_quiet);
    session.press("1");
    session.until("the user", |viewer| {
        has_all(
            viewer,
            &["user null to Bob from /login", "user Bob, count 1"],
        )
    });
    open_tab(&mut session, &server.join("/two").unwrap());
    session.until_shown("user Bob, count none");
    session.pick("Say it");
    session.pick("Log out");
    session.until_shown("user undefined");
    session.press("1");
    session.until("the news", |viewer| {
        let said = "[1,\"1970-01-01T00:00:00.000Z\"]} true visible";
        has_all(
            viewer,
            &["user Bob to null from /two", said, "user undefined"],
        )
    });

    // The same happens again after the page has been loaded again.
    session.press("r");
    session.until("the new page", |viewer| {
        has_all(viewer, &["front page", "user undefined, count 1"])
    });
    session.press("3r");
    session.until_shown("done undefined");
    session.press("1");
    session.until_shown("user Bob, count 2");
}

#[test]
fn frames_of_a_site_share_what_is_stored() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p id=p>front page</p><button id=b>Change</button>
             <iframe name=near src=/in></iframe><iframe name=far src=FAR/in></iframe><script>
               localStorage.a = 'first'; sessionStorage.b = 'first';
               onstorage = (e) => { p.textContent += ` ${e.key} ${e.newValue} ${e.storageArea === sessionStorage}`; };
               b.onclick = () => {
                 localStorage.a = 'second'; sessionStorage.b = 'second';
                 new BroadcastChannel('all').postMessage('hello');
               };</script>",
        ),
        (
            "/in",
            "<p id=p></p><script>
               const say = () => { p.textContent = `${name} has ${localStorage.a} ${sessionStorage.b}`; };
               say();
               onstorage = say;
               new BroadcastChannel('all').onmessage = (e) => {
                 p.textContent += ` heard ${e.data}`;
                 localStorage.back = name; sessionStorage.back = name;
               };</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until("the frames", |viewer| {
        has_all(
            viewer,
            &["near has first first", "far has undefined undefined"],
        )
    });
    session.pick("Change");
    session.until("the news", |viewer| {
        has_all(
            viewer,
            &[
                "near has second second heard hello",
                "back near false back near true",
            ],
        )
    });
    // Nobody can find out like this which pages the user visits elsewhere.
    session.until("the end", is_quiet);
    assert!(has_all(&session.viewer, &["far has undefined undefined"]));
    assert!(!has_all(&session.viewer, &["undefined heard"]));
}

#[test]
fn logins_can_use_what_is_stored() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><button id=b>Login</button> <button id=c>Quiet</button><script>
               sessionStorage.state = 'x5';
               b.onclick = () => { open('/login'); };
               c.onclick = () => { open('/login', '', 'noopener'); };
               new BroadcastChannel('login').onmessage = (e) => { p.textContent = `welcome ${e.data} ${localStorage.token}`; };
             </script>",
        ),
        (
            "/login",
            "<title>Login</title><p>who are you</p><button id=b>Me</button><script>
               b.onclick = () => {
                 localStorage.token = 'secret';
                 new BroadcastChannel('login').postMessage(sessionStorage.state ?? 'nobody');
                 close();
               };</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("front page");
    for (button, name) in [("Login", "x5"), ("Quiet", "nobody")] {
        session.pick(button);
        session.until_shown("who are you");
        session.pick("Me");
        session.until_shown(&format!("welcome {name} secret"));
        assert_eq!(place(&session), (1, 1));
    }
}

#[test]
fn pages_in_the_history_catch_up() {
    let server = serve_pages(&[
        ("/", SHOP),
        (
            "/two",
            "<title>Two</title><p id=p>second page</p><script>
               const worker = new Worker(URL.createObjectURL(new Blob([`
                 const channel = new BroadcastChannel('shop');
                 channel.onmessage = (e) => { postMessage(e.data); };
                 channel.postMessage('from below');`])));
               worker.onmessage = (e) => { p.textContent = `${p.textContent}, ${JSON.stringify(e.data)}`; };
               localStorage.user = 'Ann';</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("front page");
    session.press("o");
    session.press(server.join("/two").unwrap().as_str());
    session.press("\n");
    session.until_shown("second page");
    session.until("the end", is_quiet);
    session.press("H");
    session.until("the news", |viewer| {
        has_all(
            viewer,
            &["user null to Ann from /two", "\"from below\" true visible"],
        )
    });
    // Workers listen as well.
    session.pick("Say it");
    session.until("the end", is_quiet);
    session.press("L");
    session.until_shown("1970-01-01");
    assert!(!screen(&session.viewer).contains("from below"));
}

#[test]
fn what_belongs_to_a_tab_goes_with_it() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p>front page</p><a href=/hop>Hop</a> <a href=FAR/visit>Visit</a>",
        ),
        (
            "/hop",
            "<title>Hop</title><p>one moment<script>
               sessionStorage.hop = 'one';
               setTimeout(() => { location.replace('/end'); }, 200);</script>",
        ),
        (
            "/end",
            "<title>End</title><p id=p></p><script>p.textContent = `after hop ${sessionStorage.hop}`;</script>",
        ),
        (
            "/visit",
            "<title>Visit</title><p>nice to meet you</p><a href=NEAR/news>News</a><script>
               sessionStorage.who = localStorage.who = 'Ann';</script>",
        ),
        (
            "/news",
            "<title>News</title><p>news of today</p><iframe src=FAR/ad></iframe>",
        ),
        (
            "/ad",
            "<p id=p></p><script>p.textContent = `ad for ${localStorage.who} ${sessionStorage.who}`;</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    let mut far = server.clone();
    far.set_host(Some("localhost")).unwrap();
    let sites = &session.viewer.loader.scripts.sites;
    lock(sites).set(&far, true).unwrap();
    session.until_shown("front page");
    // It is somewhere else before anybody sees it.
    session.pick_with("F", "Hop");
    session.until("the tab", |viewer| {
        viewer.others.iter().all(|tab| tab.loading.is_none())
    });
    session.press("2");
    session.until_shown("after hop one");
    session.press("x");

    session.pick("Visit");
    session.until_shown("nice to meet you");
    session.pick("News");
    session.until("the frame", |viewer| {
        has_all(viewer, &["news of today", "ad for undefined undefined"])
    });
}

#[test]
fn pages_can_say_a_lot_to_each_other() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p id=p>front page</p><iframe src=/in></iframe><script>
               const channel = new BroadcastChannel('all'), large = 'x'.repeat(4 << 20);
               let count = 0;
               channel.onmessage = () => {
                 if (++count < 20) channel.postMessage(large);
                 else p.textContent = 'said it all';
               };</script>",
        ),
        (
            "/in",
            "<p>inside</p><script>
               const channel = new BroadcastChannel('all');
               channel.onmessage = (e) => { channel.postMessage(e.data.length); };
               channel.postMessage('ready');</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("said it all");
}
