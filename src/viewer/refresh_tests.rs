//! Pages that go on to others by themselves, with and without scripts, as people see them.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;

use super::frame_tests::{has_all, is_quiet, open_plain, serve_pages};
use super::live_tests::{Session, screen};
use super::*;
use crate::tests::serve_with;

const HEAD: &str = "200 OK\r\nContent-Type: text/html\r\n\r\n<style>p { margin: 0 }</style>";

/// Opens the first page of a server with or without scripts.
fn open(server: &Url, plain: bool) -> Session {
    if plain {
        open_plain(server)
    } else {
        Session::open(server)
    }
}

/// Opens it without scripts, and then with them.
fn both(server: &Url) -> impl Iterator<Item = Session> {
    [true, false].into_iter().map(|plain| open(server, plain))
}

/// A server whose pages know how often anything has been asked for, which they have as `COUNT`.
fn counting(pages: &'static [(&str, &str)]) -> (Url, Receiver<String>) {
    let count = AtomicUsize::new(0);
    serve_with(move |request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let count = count.fetch_add(1, Ordering::Relaxed) + 1;
        let page = pages.iter().find(|(served, _)| *served == path);
        let page = page.map_or("wrong", |(_, page)| page);
        format!("{HEAD}{}", page.replace("COUNT", &count.to_string()))
    })
}

fn paths(requests: &Receiver<String>) -> Vec<String> {
    let path = |request: String| request.split(' ').nth(1).unwrap_or_default().to_owned();
    requests.try_iter().map(path).collect()
}

/// Waits, and does what happens in the meantime.
fn wait(session: &mut Session, time: Duration) {
    let end = Instant::now() + time;
    session.until("the time", |_| Instant::now() >= end);
}

#[test]
fn pages_that_have_moved_do_not_show() {
    let server = serve_pages(&[
        ("/", "<p>start <a href=/old>Old</a>"),
        (
            "/old",
            "<meta http-equiv=refresh content='0;url=/older'><p>moved",
        ),
        (
            "/older",
            "<p>moved again<meta http-equiv=refresh content='1;url=new#there'>",
        ),
        ("/new", "<p>the new page <p id=there>there"),
    ]);
    for mut session in both(&server) {
        session.until_shown("start");
        session.pick("Old");
        session.until("the new page", |viewer| {
            assert!(!screen(viewer).contains("moved"));
            screen(viewer).contains("the new page")
        });
        assert_eq!(session.address(), "/new");
        assert_eq!(session.viewer.tab.history.len(), 2);
        // Going back does not lead to the pages in between, which would only send the user on again.
        session.press("H");
        session.until_shown("start");
    }
}

#[test]
fn pages_can_be_read_until_they_go_on() {
    let server = serve_pages(&[
        ("/", "<p>start <a href=/old>Old</a>"),
        (
            "/old",
            "<meta http-equiv=refresh content='2;url=/new'><p>moved <a href=/other>Other</a>",
        ),
        ("/new", "<p>the new page"),
        ("/other", "<p>another one"),
    ]);
    for mut session in both(&server) {
        session.until_shown("start");
        session.pick("Old");
        session.until_shown("moved");
        session.until_shown("Goes on in ");
        let bar = screen(&session.viewer);
        assert!(
            bar.contains("in 2 s  (Esc to stay)  http://127.0.0.1"),
            "{bar}"
        );
        session.until_shown("in 1 s");
        session.until_shown("the new page");
        assert_eq!(session.address(), "/new");
        assert_eq!(session.viewer.tab.history.len(), 2);
        session.press("H");
        session.until_shown("start");

        session.pick("Old");
        session.until_shown("Goes on in");
        session.press("\x1b");
        assert!(!screen(&session.viewer).contains("Goes on in"));
        wait(&mut session, Duration::from_millis(2500));
        assert_eq!(session.address(), "/old");

        // Only the page that the user sees goes on, and it gets all of its time again.
        session.press("r");
        session.until_shown("Goes on in");
        session.pick("Other");
        session.until_shown("another one");
        wait(&mut session, Duration::from_millis(2500));
        assert_eq!(session.address(), "/other");
        session.press("H");
        session.until_shown("in 2 s");
        session.until_shown("the new page");
        assert_eq!(session.viewer.tab.history.len(), 3);
    }
}

#[test]
fn pages_wait_for_people_who_do_something() {
    let server = serve_pages(&[
        (
            "/",
            "<meta http-equiv=refresh content='2;url=/new'><p>moved <input name=q>",
        ),
        ("/new", "<p>the new page"),
    ]);
    for mut session in both(&server) {
        session.until_shown("Goes on in");
        session.press("o");
        wait(&mut session, Duration::from_millis(2500));
        assert_eq!(session.address(), "/");
        session.press("\x1b");
        session.until_shown("the new page");
    }
    for mut session in both(&server) {
        session.until_shown("Goes on in");
        // What they have typed would be lost.
        session.press("\tmilk\x1b");
        wait(&mut session, Duration::from_millis(2500));
        assert_eq!(session.address(), "/");
        assert!(!screen(&session.viewer).contains("Goes on in"));
    }
}

#[test]
fn pages_can_load_themselves_again() {
    for plain in [true, false] {
        let (server, requests) = counting(&[(
            "/",
            "<meta http-equiv=refresh content=1><p>turn COUNT<p style='height: 800px'><p>end COUNT",
        )]);
        let mut session = open(&server, plain);
        session.until_shown("turn 1");
        assert!(!screen(&session.viewer).contains("Goes on"));
        session.press("G");
        session.until_shown("end 3");
        assert!(!screen(&session.viewer).contains("turn"));
        assert_eq!(session.viewer.tab.history.len(), 1);
        session.until("the end", |viewer| viewer.next(|_| ()).is_some());
        session.press("\x1b");
        session.until_shown("no longer loads itself again");
        paths(&requests);
        wait(&mut session, Duration::from_millis(1500));
        assert_eq!(paths(&requests), [""; 0]);
    }
}

#[test]
fn news_do_not_load_themselves_again() {
    for plain in [true, false] {
        let (server, _) = counting(&[("/", "<meta http-equiv=refresh content=300><p>news COUNT")]);
        let mut session = open(&server, plain);
        session.until_shown("news 1");
        session.until("the end", is_quiet);
        assert!(session.viewer.next(|_| ()).is_none());
        // `Esc` has nothing to stop.
        session.press("\x1b");
        assert!(session.viewer.message.is_none());
    }
}

#[test]
fn pages_that_never_get_anywhere_are_shown() {
    let (server, requests) = counting(&[
        ("/", "<meta http-equiv=refresh content=0><p>turn COUNT"),
        (
            "/a",
            "<meta http-equiv=refresh content='0;url=/b'><p>to and",
        ),
        ("/b", "<meta http-equiv=refresh content='0;url=/a'><p>fro"),
    ]);
    let mut session = open_plain(&server);
    session.until_shown("turn 10");
    wait(&mut session, Duration::from_millis(500));
    assert_eq!(paths(&requests).len(), 10);
    session.viewer.open(server.join("/a").unwrap());
    session.until_shown("fro");
    assert_eq!(session.address(), "/b");
    wait(&mut session, Duration::from_millis(500));
    assert_eq!(paths(&requests).len(), 10);
}

#[test]
fn servers_can_send_people_on_as_well() {
    let (server, requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        match path {
            "/" => "200 OK\r\nRefresh: 0; url=/new\r\nContent-Type: text/html\r\n\r\n<p>moved",
            "/late" => {
                "200 OK\r\nRefresh: 2; url=/new\r\nContent-Type: text/html\r\n\r\n\
                 <meta http-equiv=refresh content='1;url=/wrong'><p>moved"
            }
            "/new" => "200 OK\r\nContent-Type: text/html\r\n\r\n<p>the new page",
            _ => "404 Not Found\r\n\r\nwrong",
        }
        .to_owned()
    });
    for mut session in both(&server) {
        session.until_shown("the new page");
        session.viewer.open(server.join("/late").unwrap());
        session.until_shown("moved");
        session.until_shown("the new page");
        assert!(!paths(&requests).contains(&"/wrong".into()));
    }
}

#[test]
fn sites_that_need_scripts_can_lead_others_elsewhere() {
    let server = serve_pages(&[
        (
            "/",
            "<noscript><meta http-equiv=refresh content='0;url=/plain'></noscript><p id=p>empty\
             <script>p.textContent = 'made by a script'</script>",
        ),
        (
            "/plain",
            "<noscript><meta http-equiv=refresh content='0;url=FAR/plainer'></noscript><p>moved",
        ),
        ("/plainer", "<p>the plain page"),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("made by a script");
    session.until("the end", is_quiet);
    assert_eq!(session.address(), "/");
    session.press("s");
    session.until_shown("the plain page");
    assert_eq!(session.address(), "/plainer");
    let message = "without scripts. Press s to turn them on for 127.0.0.1";
    assert!(screen(&session.viewer).contains(message));
    // This is of no use on the plain page. It is about the one that the user has wanted to see.
    session.press("s");
    session.until_shown("made by a script");
    assert_eq!(session.address(), "/");
    assert_eq!(session.viewer.tab.history.len(), 1);
}

#[test]
fn scripts_can_send_people_on_like_this() {
    let server = serve_pages(&[
        (
            "/",
            "<p id=p>wait<script>setTimeout(() => {
               document.head.append(Object.assign(document.createElement('meta'), { httpEquiv: 'refresh', content: '0;url=/first' }));
             }, 300);</script>",
        ),
        // The scripts of a page come before what it does by itself.
        (
            "/first",
            "<base href=/dir/><meta http-equiv=refresh content='0;url=wrong'><p>moved\
             <script>location.replace('second' + location.search)</script>",
        ),
        (
            "/dir/second",
            "<base href=/dir/><p>moved<script>
               document.write('<meta http-equiv=\"refresh\" content=\"1;url=third\">');
               document.cookie = 'seen=1';</script>",
        ),
        // Only the first one counts, and what is taken out of the page still does.
        (
            "/dir/third",
            "<div id=d></div><p id=p>ready</p><script>
               d.innerHTML = '<meta http-equiv=refresh content=\"2;url=/new\">'; d.firstChild.remove();
               d.innerHTML = '<meta http-equiv=refresh content=\"0;url=/wrong\">';
               const meta = document.createElement('meta'); meta.httpEquiv = 'refresh'; meta.content = '0;url=/wrong';
               p.textContent += ' ' + document.cookie;</script>",
        ),
        ("/new", "<p>the new page"),
        ("/wrong", "<p>wrong"),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("wait");
    session.until("the third page", |viewer| {
        assert!(!screen(viewer).contains("moved"));
        screen(viewer).contains("ready seen=1")
    });
    assert_eq!(session.address(), "/dir/third");
    session.until_shown("Goes on in ");
    session.until_shown("the new page");
    assert_eq!(session.viewer.tab.history.len(), 1);
}

#[test]
fn forms_can_be_sent_and_their_answers_go_on() {
    let (server, requests) = serve_with(|request| {
        let is_post = request.starts_with("POST");
        let path = request.split(' ').nth(1).unwrap_or_default();
        let body = match (is_post, path) {
            (false, "/") => "<form method=post action=/login><input name=q></form>",
            (true, "/login") => "<meta http-equiv=refresh content='0;url=/login'><p>thanks",
            (false, "/login") => "<p>welcome",
            _ => "wrong",
        };
        format!("{HEAD}{body}")
    });
    for mut session in both(&server) {
        session.until("the form", |viewer| {
            viewer.page().is_some() && is_quiet(viewer)
        });
        session.press("\tbob\n");
        session.until_shown("welcome");
        let asked: Vec<_> = requests.try_iter().collect();
        let last = asked.last().unwrap();
        assert!(
            last.starts_with("GET /login ") && !last.contains("bob"),
            "{last}"
        );
        assert!(last.contains("referer: "), "{last}");
        // This is not the answer to the form anymore.
        session.press("r");
        assert!(session.viewer.message.is_none());
        session.until("the page again", |viewer| viewer.tab.loading.is_none());
    }
}

#[test]
fn only_the_answers_of_forms_are_not_loaded_again() {
    let (server, _) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        match path {
            "/kept" => format!("{HEAD}<p>the answer"),
            "/sent" => "303 See Other\r\nLocation: /page\r\n\r\n".into(),
            "/page" => format!("{HEAD}<p>a page"),
            _ => format!("{HEAD}<form method=post action={path}t><input name=q></form>"),
        }
    });
    let is_there = |viewer: &Viewer| viewer.tab.loading.is_none() && is_quiet(viewer);
    for (form, text, is_answer) in [("/kep", "the answer", true), ("/sen", "a page", false)] {
        for mut session in both(&server.join(form).unwrap()) {
            session.until("the form", is_there);
            session.press("\tbob\n");
            session.until_shown(text);
            session.press("r");
            let message = session.viewer.message.clone().unwrap_or_default();
            assert_eq!(message.contains("answers a form"), is_answer, "{text}");
            assert_eq!(session.viewer.tab.loading.is_none(), is_answer);
        }
    }
}

#[test]
fn frames_go_on_by_themselves() {
    let server = serve_pages(&[
        (
            "/",
            "<p>around</p><iframe src=/moved></iframe><iframe src=/late></iframe>\
             <iframe sandbox src=/fixed></iframe>\
             <iframe srcdoc='<p>written</p><meta http-equiv=refresh content=1>'></iframe>",
        ),
        (
            "/moved",
            "<meta http-equiv=refresh content='0;url=/one'><p>moved",
        ),
        (
            "/late",
            "<meta http-equiv=refresh content='2;url=FAR/two'><p>soon elsewhere",
        ),
        (
            "/fixed",
            "<meta http-equiv=refresh content='1;url=/one'><p>stays here",
        ),
        ("/one", "<p>the first one"),
        ("/two", "<p>the second one"),
    ]);
    for mut session in both(&server) {
        let start = ["the first one", "soon elsewhere", "stays here", "written"];
        session.until("the frames", |viewer| has_all(viewer, &start));
        assert!(!screen(&session.viewer).contains("Goes on"));
        let end = [
            "around",
            "the first one",
            "the second one",
            "stays here",
            "written",
        ];
        session.until("the other page", |viewer| has_all(viewer, &end));
        assert_eq!(session.address(), "/");
        assert_eq!(session.viewer.tab.history.len(), 1);
    }
}
