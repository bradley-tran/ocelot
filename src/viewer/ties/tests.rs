//! Uses pages that open others in tabs and exchange messages with them, as logins do.

use super::*;
use crate::viewer::frame_tests::{has_all, serve_pages};
use crate::viewer::live_tests::{Session, screen};

/// Opens a page of a server where scripts are on, also under its other name.
fn open(server: &Url) -> Session {
    let session = Session::open(server);
    let mut far = server.clone();
    far.set_host(Some("localhost")).unwrap();
    lock(&session.viewer.loader.scripts.sites)
        .set(&far, true)
        .unwrap();
    session
}

/// The number of the tab that the user sees, and how many there are.
fn place(session: &Session) -> (usize, usize) {
    (session.viewer.place + 1, session.viewer.count())
}

/// Lets some time go by, in which something could happen that should not.
fn pause(session: &mut Session, millis: u64) {
    let end = Instant::now() + Duration::from_millis(millis);
    session.until("some time", |_| Instant::now() >= end);
}

#[test]
fn people_can_log_in_in_another_tab() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>please log in</p><p id=q>-</p><button id=b>Login</button><script>
               let w = null, wasClosed = null;
               b.onclick = () => {
                 w = open('FAR/login', 'login', 'width=400,height=500');
                 wasClosed = w.closed;
                 p.textContent = 'asked';
                 const timer = setInterval(() => {
                   if (!w.closed) return;
                   clearInterval(timer);
                   q.textContent = p.textContent.startsWith('welcome') ? 'done' : 'cancelled';
                 }, 20);
               };
               addEventListener('message', (e) => {
                 if (e.data.name) p.textContent = `welcome ${e.data.name} ${e.source === w} ${e.origin === 'FAR'} ${wasClosed}`;
               });</script>",
        ),
        (
            "/login",
            "<title>Login</title><form method=post action=/check><input name=who><button>Go on</button></form>",
        ),
        (
            "/check",
            "<title>Checked</title><script>
               opener.postMessage({ name: 'nobody' }, 'FAR');
               opener.postMessage({ name: 'Ann' }, 'NEAR');
               window.close();</script>",
        ),
    ]);
    let mut session = open(&server);
    session.until_shown("please log in");
    session.pick("Login");
    session.until_shown("Go on");
    assert_eq!(place(&session), (2, 2));
    // The user changes their mind.
    session.press("H");
    session.until("the end", |viewer| has_all(viewer, &["asked", "cancelled"]));
    assert_eq!(place(&session), (1, 1));

    session.pick("Login");
    session.until_shown("Go on");
    session.press("\tAnn\n");
    session.until("the end", |viewer| {
        has_all(viewer, &["welcome Ann true true false", "done"])
    });
    assert_eq!((place(&session), session.address()), ((1, 1), "/"));
}

#[test]
fn both_pages_run_while_the_user_sees_one() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><button id=b>Start</button> <button id=c>Send</button><script>
               let w = null, count = 0;
               b.onclick = () => { w = open('FAR/other'); w.postMessage('too early', '*'); };
               c.onclick = () => { w.postMessage('by hand', 'FAR'); };
               addEventListener('message', (e) => {
                 count++;
                 p.textContent = `${count} ${e.data}`;
                 if (e.data === 'ready') e.source.postMessage({ list: [1, 2] }, e.origin);
                 e.source.postMessage('for nobody', 'http://other.test');
               });</script>",
        ),
        (
            "/other",
            "<title>Other</title><p id=p>waits</p><button id=b>Reply</button><script>
               const said = [];
               addEventListener('message', (e) => {
                 said.push(`${JSON.stringify(e.data)} ${e.source === opener} ${e.origin === 'NEAR'}`);
                 p.textContent = said.join('; ');
               });
               b.onclick = () => { opener.postMessage('thanks', '*'); };
               opener.postMessage('ready', '*');</script>",
        ),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Start");
    session.until_shown("{\"list\":[1,2]} true true");
    assert!(!screen(&session.viewer).contains("early"));
    assert_eq!(place(&session), (2, 2));
    session.pick("Reply");
    session.press("1");
    session.until_shown("2 thanks");
    session.pick("Send");
    session.press("2");
    session.until_shown("\"by hand\" true true");
    assert!(!screen(&session.viewer).contains("nobody"));
}

#[test]
fn pages_of_a_site_can_look_at_each_other() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><p id=q>-</p><button id=b>Login</button><script>
               b.onclick = () => {
                 const w = open('', 'login'), seen = new Set([w.location.href]);
                 w.location = 'FAR/login';
                 const timer = setInterval(() => {
                   let url = 'hidden';
                   try { url = w.location.pathname + w.location.search; } catch (error) { url = error.name; }
                   seen.add(url);
                   if (!url.includes('code=')) return;
                   clearInterval(timer);
                   w.close();
                   p.textContent = `${[...seen].join(' ')} ${w.closed}`;
                 }, 10);
               };</script>",
        ),
        (
            "/login",
            "<title>Login</title><p id=p></p><a href='NEAR/back?code=5'>Agree</a><script>
               try { p.textContent = opener.location.href; } catch (error) { p.textContent = error.name; }
               try { opener.location.reload(); } catch {}
               opener.location = '/gone';</script>",
        ),
        ("/back", "<title>Back</title><p>one moment"),
        ("/gone", "<p>fake page"),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Login");
    // Pages of another site do not learn where the user comes from, and cannot replace that page.
    session.until_shown("SecurityError");
    pause(&mut session, 200);
    session.pick("Agree");
    session.until("the end", |viewer| {
        has_all(
            viewer,
            &["about:blank blank SecurityError /back?code=5 true"],
        )
    });
    assert_eq!((place(&session), session.address()), ((1, 1), "/"));
}

#[test]
fn pages_of_a_site_can_send_each_other_elsewhere() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p>front page</p><button id=b>Login</button><script>
               b.onclick = () => { open('/login', 'login'); };</script>",
        ),
        (
            "/login",
            "<title>Login</title><p id=p></p><button id=b>Finish</button><script>
               p.textContent = `${opener.location.pathname} ${name}`;
               b.onclick = () => { opener.location.href = '/account'; close(); };</script>",
        ),
        ("/account", "<title>Account</title><p>hello Ann"),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Login");
    session.until_shown("/ login");
    session.pick("Finish");
    session.until_shown("hello Ann");
    assert_eq!((place(&session), session.address()), ((1, 1), "/account"));
    session.press("H");
    session.until_shown("front page");
}

#[test]
fn only_scripts_tie_pages_to_each_other() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><a href=/other target=_blank rel=opener>Link</a> \
             <a href=/other target=name>Named</a> <button id=b>Alone</button> <button id=c>Quiet</button> \
             <button id=d>Tied</button> <button id=e>No name</button><script>
               b.onclick = () => { p.textContent = `${open('/other', 'a', 'noopener')}`; };
               c.onclick = () => { p.textContent = `${open('/other', 'c', 'noreferrer')}`; };
               d.onclick = () => { globalThis.w = open('/other', 'd'); };
               e.onclick = () => { open('/other'); };
               setInterval(() => { if (globalThis.w?.closed) p.textContent = 'lost'; }, 20);
               addEventListener('message', (e) => { p.textContent = `heard ${e.data}`; });</script>",
        ),
        (
            "/other",
            "<title>Other</title><p id=p></p><script>
               p.textContent = `opener ${opener === null ? 'null' : opener.closed} (${name})`;
               opener?.postMessage('something', '*');
               setInterval(() => { if (opener?.closed) p.textContent = 'opener gone'; }, 20);</script>",
        ),
        ("/typed", "<title>Typed</title><p id=p></p><script>p.textContent = `typed ${opener}`;</script>"),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    for link in ["Link", "Named", "Alone", "Quiet"] {
        session.pick(link);
        session.until_shown("opener null ()");
        session.press("H");
    }
    session.pick("No name");
    session.until_shown("opener false ()");
    session.press("H");
    session.pick("Tied");
    session.until_shown("opener false (d)");
    session.press("1");
    session.until_shown("heard something");
    session.press("2");

    // Where the user goes from here is not the business of that page.
    let typed = server.join("/typed").unwrap();
    session.press("o");
    session.press(typed.as_str());
    session.press("\n");
    session.until_shown("typed null");
    // Nor is it if they come back.
    session.press("H");
    session.until_shown("opener gone");
    session.press("1");
    session.until_shown("lost");

    // The other page notices as well if it is alone.
    session.pick("Tied");
    session.until_shown("opener false (d)");
    session.press("1x");
    session.until_shown("opener gone");
}

#[test]
fn servers_can_keep_pages_apart() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><p id=q>-</p><button id=a>Any</button> <button id=b>Same</button> \
             <button id=c>Popups</button> <button id=d>Far</button><script>
               const at = (el, url) => { el.onclick = () => { const w = open(url); p.textContent = 'open';
                 const timer = setInterval(() => { if (w.closed) { p.textContent = `closed ${el.textContent}`; clearInterval(timer); } }, 20); }; };
               at(a, '/other'); at(b, '/other?ties=same-origin'); at(c, '/other?ties=same-origin-allow-popups');
               at(d, 'FAR/other');</script>",
        ),
        (
            "/other",
            "<title>Other</title><p id=p></p><a id=l href=/other?ties=same-origin>Further</a><script>
               p.textContent = `opener ${opener === null ? 'null' : 'there'}`;</script>",
        ),
    ]);
    // What the page itself says, and which of the others then know it.
    for (own, tied) in [
        ("", [true, false, false, true]),
        ("?ties=same-origin", [false, true, false, false]),
        ("?ties=same-origin-allow-popups", [true, false, true, true]),
    ] {
        let mut session = open(&server.join(own).unwrap());
        session.until_shown("front page");
        for (button, is_tied) in ["Any", "Same", "Popups", "Far"].into_iter().zip(tied) {
            session.pick(button);
            let known = if is_tied { "there" } else { "null" };
            session.until_shown(&format!("opener {known}"));
            session.press("1");
            session.until_shown(if is_tied { "open" } else { "closed" });
            pause(&mut session, 60);
            let is_closed = screen(&session.viewer).contains("closed");
            assert_eq!(is_closed, !is_tied, "{own} {button}");
            session.press("2");
            session.until_shown("opener");
            session.press("x");
            session.until_shown(&format!("closed {button}"));
        }
    }
    // The next page there can also be the one that wants to be alone.
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Any");
    session.until_shown("opener there");
    session.pick("Further");
    session.until_shown("opener null");
    session.press("1");
    session.until_shown("closed Any");
}

#[test]
fn what_the_user_has_to_see_waits_for_them() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><button id=b>Login</button><script>
               b.onclick = () => { open('/other'); };
               addEventListener('message', (e) => {
                 alert('hello from the shop');
                 p.textContent = `heard ${e.data}, ${confirm('Really?')}`;
               });</script>",
        ),
        (
            "/other",
            "<title>Other</title><p id=p>other page</p><script>
               opener.postMessage('it', '*');
               setTimeout(() => { p.textContent = 'later'; }, 200);</script>",
        ),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Login");
    session.until_shown("later");
    pause(&mut session, 200);
    assert!(!screen(&session.viewer).contains("shop"));
    session.press("1");
    session.until_shown("hello from the shop");
    session.press("\n");
    session.until_shown("Really?");
    session.press("y");
    session.until_shown("heard it, true");
}

#[test]
fn pages_cannot_talk_themselves_into_silence() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><button id=b>Login</button><script>
               b.onclick = () => { open('/other'); };
               addEventListener('message', (e) => {
                 for (let i = 0; i < 200; i++) alert(`number ${i}`);
                 p.textContent = `said ${confirm('Really?')}`;
               });</script>",
        ),
        (
            "/other",
            "<title>Other</title><p id=p>other page</p><script>opener.postMessage('it', '*');</script>",
        ),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Login");
    session.until_shown("other page");
    pause(&mut session, 200);
    session.press("1");
    session.until_shown("Really?");
    session.press("y");
    session.until_shown("said true");
}

#[test]
fn the_user_can_turn_on_scripts_in_the_other_tab() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><button id=b>Login</button><script>
               b.onclick = () => { open('FAR/other'); };
               addEventListener('message', (e) => { p.textContent = `heard ${e.data}`; });</script>",
        ),
        (
            "/other",
            "<title>Other</title><noscript>needs scripts</noscript><script>
               if (opener) { opener.postMessage('it', '*'); close(); }</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("front page");
    session.pick("Login");
    session.until_shown("needs scripts");
    session.press("s");
    session.until_shown("heard it");
    assert_eq!(place(&session), (1, 1));
}

#[test]
fn frames_can_open_windows_too() {
    let server = serve_pages(&[
        (
            "/",
            "<title>News</title><p id=p>front page</p><iframe src=FAR/part></iframe><script>
               addEventListener('message', (e) => { p.textContent = 'not for me'; });</script>",
        ),
        (
            "/part",
            "<p id=p>-</p><button id=b>Login</button><script>
               let w = null;
               b.onclick = () => { w = open('NEAR/login'); p.textContent = `opener ${window.opener}`; };
               addEventListener('message', (e) => {
                 p.textContent = `heard ${e.data} ${e.source === w}`;
                 w.close();
               });</script>",
        ),
        (
            "/login",
            "<title>Login</title><p>who are you</p><button id=b>Me</button><iframe src=/inner></iframe><script>
               b.onclick = () => { opener.postMessage('Ann', 'FAR'); };</script>",
        ),
        ("/inner", "<p id=p></p><script>p.textContent = `inside ${opener}`; close();</script>"),
    ]);
    let mut session = open(&server);
    session.until("the frame", |viewer| {
        has_all(viewer, &["front page", "Login"])
    });
    session.pick("Login");
    session.until("the frame", |viewer| {
        has_all(viewer, &["who are you", "inside null"])
    });
    session.pick("Me");
    session.until("the end", |viewer| {
        has_all(viewer, &["front page", "heard Ann true"])
    });
    assert_eq!(place(&session), (1, 1));
}

#[test]
fn forms_can_be_sent_to_windows_of_scripts() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><form id=f method=post action=FAR/pay target=pay>\
             <input type=hidden name=sum value=5></form><button id=b>Pay</button><script>
               b.onclick = () => { open('', 'pay', 'width=400'); f.submit(); };
               addEventListener('message', (e) => { p.textContent = `paid ${e.data}`; });</script>",
        ),
        (
            "/pay",
            "<title>Pay</title><button id=b>Confirm</button><script>
               b.onclick = () => { opener.postMessage(5, '*'); close(); };</script>",
        ),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Pay");
    session.until_shown("Confirm");
    assert_eq!(place(&session), (2, 2));
    session.pick("Confirm");
    session.until_shown("paid 5");
    assert_eq!(place(&session), (1, 1));
}

#[test]
fn scripts_only_close_what_scripts_have_opened() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Front</title><p id=p>front page</p><a href=/other>Behind</a> <button id=b>End</button><script>
               b.onclick = () => { close(); p.textContent = 'still here'; };</script>",
        ),
        ("/other", "<title>Other</title><p>other page<script>close();</script>"),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("End");
    session.until_shown("still here");
    session.pick_with("F", "Behind");
    session.press("J");
    session.until_shown("other page");
    pause(&mut session, 100);
    assert_eq!(place(&session), (2, 2));
}

#[test]
fn pages_of_a_site_see_where_the_others_go() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><button id=b>Start</button><script>
               let w = null;
               b.onclick = () => { w = open('/other', 'w'); };
               addEventListener('message', (e) => {
                 history.pushState(null, '', '/new');
                 setTimeout(() => { w.location = '/last'; }, 700);
                 setInterval(() => { p.textContent = `there: ${w.location.pathname}`; }, 20);
               });</script>",
        ),
        (
            "/other",
            "<title>Other</title><p id=p>other page</p><script>
               const seen = new Set();
               setInterval(() => { seen.add(opener.location.pathname); p.textContent = [...seen].join(' '); }, 10);
               setTimeout(() => { opener.postMessage('go on', '*'); }, 100);</script>",
        ),
        ("/last", "<title>Last</title><p>last page"),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Start");
    session.until_shown("/ /new");
    // Nobody has to click again to send the other page somewhere else.
    session.press("1");
    session.until_shown("there: /other");
    session.until_shown("there: /last");
    assert_eq!(place(&session), (1, 2));
    session.press("2");
    session.until_shown("last page");
}

#[test]
fn only_what_a_page_has_opened_belongs_to_it() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p>front page</p><button id=b>Alone</button> <button id=c>Tied</button><script>
               b.onclick = () => { open('/other', 'alone', 'noopener'); };
               c.onclick = () => { open('/other', 'tied'); };</script>",
        ),
        ("/other", "<title>Other</title><p>other page<script></script>"),
    ]);
    let mut session = open(&server);
    let opened = |name: &str| Window::Opened(name.to_owned());
    // The process of a page can say anything, whatever the scripts there can do.
    let close = |session: &mut Session, frame, window| {
        let _guard = session.runtime.enter();
        let message = FromPage::Close(window);
        session.viewer.message_from_page(frame, message);
        session.viewer.count()
    };
    session.until_shown("front page");
    for name in ["Alone", "Tied"] {
        session.pick(name);
        session.until_shown("other page");
        session.press("1");
    }
    assert_eq!(close(&mut session, 0, opened("alone")), 3);
    assert_eq!(close(&mut session, 0, Window::Own), 3);
    assert_eq!(close(&mut session, 0, opened("tied")), 2);

    session.pick("Tied");
    session.until_shown("other page");
    assert_eq!(close(&mut session, 7, Window::Own), 3);
    let goal = |frame| {
        let page = session.viewer.page().unwrap();
        page.borrow().goal_of(frame, &Window::Opener)
    };
    assert_eq!((goal(0), goal(7)), (Some(Goal::Opener), None));
    session.press("1r");
    session.until("the page", |viewer| viewer.tab.loading.is_none());
    session.until_shown("front page");
    // This is another page now.
    assert_eq!(close(&mut session, 0, opened("tied")), 3);
    session.press("2");
    assert_eq!(close(&mut session, 0, Window::Own), 2);
}

#[test]
fn people_get_back_to_where_they_have_logged_in() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p>front page</p><button id=b>Login</button> <a href=/more>More</a><script>
               b.onclick = () => { open('/other'); };</script>",
        ),
        (
            "/other",
            "<title>Other</title><p>other page</p><button id=b>Done</button><script>
               b.onclick = () => { close(); };</script>",
        ),
        ("/more", "<title>More</title><p>more of it"),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick_with("F", "More");
    session.pick("Login");
    session.until_shown("other page");
    assert_eq!(place(&session), (3, 3));
    session.press("23");
    session.until_shown("other page");
    session.pick("Done");
    session.until_shown("front page");
    assert_eq!(place(&session), (1, 2));
}

#[test]
fn pages_notice_when_a_tab_behind_them_is_gone() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><button id=b>Good</button> <button id=c>Bad</button> <input><script>
               const go = (url) => () => {
                 p.textContent = 'one moment';
                 setTimeout(() => {
                   const w = open(url);
                   p.textContent = `opened ${w.closed}`;
                   const timer = setInterval(() => { if (w.closed) { p.textContent = 'gone'; clearInterval(timer); } }, 20);
                 }, 400);
               };
               b.onclick = go('/other'); c.onclick = go('/missing');</script>",
        ),
        ("/other", "<title>Other</title><p>other page"),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Good");
    // While the user is typing, tabs open behind the page.
    session.press("\ta");
    session.until_shown("opened false");
    session.press("\x1b");
    session.until("the tab", |viewer| {
        viewer.count() == 2 && !viewer.others[0].history.is_empty()
    });
    pause(&mut session, 100);
    assert!(screen(&session.viewer).contains("opened false"));
    session.viewer.close_tab_at(1);
    session.until_shown("gone");

    session.pick("Bad");
    session.until_shown("one moment");
    session.press("\ta");
    session.until_shown("gone");
    assert_eq!(place(&session), (1, 1));
}

#[test]
fn ports_connect_pages_in_different_tabs() {
    let server = serve_pages(&[
        (
            "/",
            "<title>Shop</title><p id=p>front page</p><button id=b>Start</button> <button id=c>Send</button><script>
               let port = null; const said = [];
               b.onclick = () => { open('FAR/other'); };
               c.onclick = () => { port.postMessage({ order: 7 }); };
               onmessage = (e) => {
                 [port] = e.ports;
                 port.onmessage = (e) => { said.push(e.data); p.textContent = said.join(' '); };
                 port.postMessage('at your service');
               };</script>",
        ),
        (
            "/other",
            "<title>Other</title><p id=p>waits</p><button id=b>Reply</button><script>
               const { port1, port2 } = new MessageChannel(), said = [];
               port1.onmessage = (e) => { said.push(JSON.stringify(e.data)); p.textContent = said.join('; '); };
               opener.postMessage('', '*', [port2]);
               port1.postMessage('hello');
               b.onclick = () => { port1.postMessage('goodbye'); close(); };</script>",
        ),
    ]);
    let mut session = open(&server);
    session.until_shown("front page");
    session.pick("Start");
    session.until_shown("\"at your service\"");
    session.press("1");
    session.until_shown("hello");
    session.pick("Send");
    session.press("2");
    session.until_shown("{\"order\":7}");
    session.pick("Reply");
    // The last words of a page still arrive after its tab is gone.
    session.until_shown("hello goodbye");
    assert_eq!(place(&session), (1, 1));
    session.pick("Send");
    pause(&mut session, 100);
    assert!(screen(&session.viewer).contains("hello goodbye"));
}
