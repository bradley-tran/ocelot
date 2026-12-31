//! Servers that only answer to people with a name and a password.

use std::sync::mpsc::Receiver;

use super::*;
use crate::tests::serve_with;
use crate::viewer::frame_tests::{has_all, is_quiet, open_plain};
use crate::viewer::live_tests::Session;
use crate::viewer::tests::{cells, press};

/// `me` with the password `right`.
const LOGIN: &str = "authorization: basic bwu6cmlnahq=";

/// A server that shows most pages only to one user. `FAR` in them is another name of the server.
fn serve() -> (Url, Receiver<String>) {
    serve_with(|request| {
        let small = request.to_ascii_lowercase();
        let path = request.split(' ').nth(1).unwrap_or_default();
        let host = small.lines().find_map(|line| line.strip_prefix("host: "));
        let (_, port) = host.unwrap().split_once(':').unwrap();
        let far = format!("http://localhost:{port}");
        let page = |body: &str| {
            let body = body.replace("FAR", &far);
            format!("200 OK\r\nContent-Type: text/html\r\n\r\n{body}")
        };
        match path {
            "/open" => page("<p>For all<form method=post action=/form><button>Send</button></form>"),
            "/asks" => page(
                "<p id=p>Waiting<script>fetch('/').then(a => p.textContent = 'Got ' + a.status)</script>",
            ),
            "/away" => format!("302 Found\r\nLocation: {far}/there\r\n\r\n"),
            "/digest" => "401 No\r\nWWW-Authenticate: Digest realm=x, nonce=y\r\n\r\n<p>No".into(),
            _ if small.contains(LOGIN) => {
                page("<p>Welcome<img src=/own.png><img src=FAR/far.png><a href=/away>Away</a>")
            }
            "/empty" => "401 No\r\nWWW-Authenticate: Basic realm=x\r\n\r\n".into(),
            _ => "401 No\r\nWWW-Authenticate: Basic realm=x\r\nContent-Type: text/html\r\n\r\n<p>Closed"
                .into(),
        }
    })
}

fn is_asking(viewer: &Viewer) -> bool {
    matches!(viewer.mode, Mode::Login { .. })
}

fn status(viewer: &Viewer) -> String {
    cells(viewer).last().unwrap().iter().collect()
}

/// The paths that were asked for since the last time, with a star for those that came with the login.
fn asked(requests: &Receiver<String>) -> Vec<String> {
    let first = requests.recv_timeout(Duration::from_millis(200));
    let requests = first.into_iter().chain(requests.try_iter());
    let mut asked: Vec<_> = requests
        .map(|request| {
            let start = request.split(" HTTP").next().unwrap().to_owned();
            let small = request.to_ascii_lowercase();
            start + if small.contains(LOGIN) { "*" } else { "" }
        })
        .collect();
    asked.sort();
    asked
}

#[test]
fn users_can_log_in() {
    let (server, requests) = serve();
    let mut session = open_plain(&server);
    session.until("it asks", is_asking);
    let host = format!("127.0.0.1:{}", server.port().unwrap());
    assert!(has_all(&session.viewer, &["Closed"]));
    let name = status(&session.viewer);
    assert!(name.contains(&format!("Name for {host}: ")), "{name}");
    press(&mut session.viewer, "me\nwrong");
    let password = status(&session.viewer);
    assert!(
        password.contains(&format!("Password for {host}: •••••")),
        "{password}"
    );
    press(&mut session.viewer, "\n");
    assert!(!is_asking(&session.viewer));
    session.until("it asks again", is_asking);
    let again = status(&session.viewer);
    assert!(
        again.contains(": me ") && again.contains("did not accept that"),
        "{again}"
    );
    // The wrong one is not sent any more.
    assert_eq!(session.viewer.loader.logins().header(&server), None);
    asked(&requests);

    press(&mut session.viewer, "\nright\n");
    session.until("it is open", |viewer| {
        has_all(viewer, &["Welcome"]) && is_quiet(viewer)
    });
    assert_eq!(session.viewer.tab.history.len(), 1);
    assert_eq!(
        asked(&requests),
        ["GET /*", "GET /far.png", "GET /own.png*"]
    );

    // Another server is told nothing, even if this one leads there.
    session.viewer.open(server.join("/away").unwrap());
    session.until("the other one asks", is_asking);
    let port = server.port().unwrap();
    let text = status(&session.viewer);
    assert!(
        text.contains(&format!("Name for localhost:{port}")),
        "{text}"
    );
    assert_eq!(asked(&requests), ["GET /away*", "GET /there"]);
}

#[test]
fn users_do_not_have_to_log_in() {
    let (server, _requests) = serve();
    let mut session = open_plain(&server.join("/empty").unwrap());
    session.until("it asks", is_asking);
    press(&mut session.viewer, "a:b\n");
    assert!(status(&session.viewer).contains("colon"));
    press(&mut session.viewer, "\x1b");
    assert!(status(&session.viewer).contains("The server answered 401"));
    session.viewer.give_news();
    assert!(!is_asking(&session.viewer));

    session.viewer.open(server.join("/digest").unwrap());
    session.until("the answer", |viewer| {
        has_all(viewer, &["No"]) && is_quiet(viewer)
    });
    assert!(!is_asking(&session.viewer));
    let text = status(&session.viewer);
    assert!(text.contains("cannot log in with Digest"), "{text}");
}

#[test]
fn a_login_does_not_send_a_form_again() {
    let (server, requests) = serve();
    let mut session = open_plain(&server.join("/open").unwrap());
    session.until("the form", |viewer| {
        has_all(viewer, &["For all"]) && is_quiet(viewer)
    });
    press(&mut session.viewer, "fs");
    session.until("it asks", is_asking);
    press(&mut session.viewer, "me\nright\n");
    let text = status(&session.viewer);
    assert!(text.contains("Go back to send the form again"), "{text}");
    assert!(session.viewer.tab.loading.is_none());
    assert_eq!(asked(&requests), ["GET /open", "POST /form"]);
    press(&mut session.viewer, "H");
    press(&mut session.viewer, "fs");
    session.until("it is open", |viewer| has_all(viewer, &["Welcome"]));
    assert!(asked(&requests).contains(&"POST /form*".to_owned()));
}

#[test]
fn passwords_in_addresses_do_not_show() {
    let (server, requests) = serve();
    let mut session = open_plain(&server.join("/open").unwrap());
    session.until("the page", is_quiet);
    asked(&requests);
    let address = server.as_str().replace("//", "//me:right@");
    press(&mut session.viewer, &format!("o{address}\n"));
    let text = status(&session.viewer);
    assert!(
        text.contains("Loading http://127") && !text.contains("right"),
        "{text}"
    );
    session.until("it is open", |viewer| {
        has_all(viewer, &["Welcome"]) && is_quiet(viewer)
    });
    let entry = &session.viewer.tab.history[session.viewer.tab.current];
    assert_eq!(entry.url, server);
    assert!(asked(&requests).contains(&"GET /*".to_owned()));
}

#[test]
fn only_pages_make_ocelot_ask() {
    let (server, _requests) = serve();
    let mut session = Session::open(&server.join("/asks").unwrap());
    session.until("the answer", |viewer| has_all(viewer, &["Got 401"]));
    assert!(!is_asking(&session.viewer));
    // A page with scripts can want a login just as well.
    session.viewer.open(server.clone());
    session.until("it asks", is_asking);
    press(&mut session.viewer, "me\nright\n");
    session.until("it is open", |viewer| has_all(viewer, &["Welcome"]));
    session.viewer.open(server.join("/asks").unwrap());
    session.until("the other answer", |viewer| has_all(viewer, &["Got 200"]));
}
