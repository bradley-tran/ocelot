use std::sync::mpsc::Receiver;

use tokio::runtime::Runtime;

use super::*;
use crate::avif::tests::CORNERS;
use crate::files::{self, Temp};
use crate::net::Jar;
use crate::storage::Sites;
use crate::tests::{Dripping, serve_with};

/// Several sites on this computer. `localhost` and `127.0.0.1` count as different ones, as do
/// different ports.
struct Web {
    runtime: Runtime,
    gate: Gate,
    server: Url,
    requests: Receiver<String>,
}

/// What a server answers besides the body, which always is `secret`.
fn headers_for(path: &str) -> &'static str {
    match path {
        "/open" => {
            "Access-Control-Allow-Origin: *\r\nX-Hidden: 1\r\nETag: x\r\nSet-Cookie: o=1\r\n"
        }
        "/mine" => {
            "Access-Control-Allow-Origin: http://127.0.0.1:1\r\nAccess-Control-Allow-Credentials: true\r\n\
             Access-Control-Expose-Headers: X-Shown\r\nX-Shown: 1\r\nX-Hidden: 1\r\nSet-Cookie: m=1\r\n"
        }
        "/theirs" => "Access-Control-Allow-Origin: http://b.test\r\n",
        "/both" => "Access-Control-Allow-Origin: http://127.0.0.1:1, *\r\n",
        "/careful" => {
            "Access-Control-Allow-Origin: http://127.0.0.1:1\r\nAccess-Control-Allow-Credentials: true\r\n\
             Access-Control-Allow-Methods: PUT, delete\r\nAccess-Control-Allow-Headers: X-A, content-type\r\n\
             Access-Control-Max-Age: 60\r\n"
        }
        "/any" => {
            "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: *\r\nAccess-Control-Allow-Headers: *\r\n"
        }
        "/cookie" => "Set-Cookie: own=1\r\n",
        "/good" => {
            "Cache-Control: max-age=600\r\nAccess-Control-Allow-Origin: *\r\nSet-Cookie: g=1\r\n"
        }
        "/check" => "Cache-Control: no-cache\r\nETag: \"1\"\r\nX-Old: 1\r\n",
        "/old" => "Last-Modified: Fri, 01 Jan 2010 00:00:00 GMT\r\n",
        _ => "",
    }
}

impl Web {
    fn new() -> Self {
        Self::with(Cache::default(), Blocker::open(None, Sites::open(None)))
    }

    fn with(cache: Cache, blocker: Arc<Blocker>) -> Self {
        let (server, requests) = serve_with(|request| {
            let path = request.split(' ').nth(1).unwrap_or_default();
            if request.to_ascii_lowercase().contains("x-broken") {
                return "500 Oh No\r\n\r\n".into();
            }
            if request
                .to_ascii_lowercase()
                .contains("if-none-match: \"1\"")
            {
                return "304 Not Modified\r\nX-New: 1\r\n\r\n".into();
            }
            // An address in an address is where to go next.
            if let Some((code, target)) = path.strip_prefix("/to/").and_then(|p| p.split_once('/'))
            {
                let allow = "Access-Control-Allow-Origin: *";
                let keep = "Cache-Control: max-age=600";
                return format!("{code} Go\r\nLocation: {target}\r\n{allow}\r\n{keep}\r\n\r\n");
            }
            format!("200 OK\r\n{}\r\nsecret", headers_for(path))
        });
        let client = Client::new(Jar::default()).unwrap();
        Self {
            runtime: Runtime::new().unwrap(),
            gate: Gate::new(client, cache, blocker),
            server,
            requests,
        }
    }

    /// An address of the server, by one of its names.
    fn at(&self, host: &str, path: &str) -> String {
        format!("http://{host}:{}{path}", self.server.port().unwrap())
    }

    /// Asks as a script would. The page is at another port, unless the address of one is given.
    fn ask(&self, page: Option<&str>, fetch: Fetch) -> Result<Answer, String> {
        let asker = Asker::new(
            Url::parse(page.unwrap_or("http://127.0.0.1:1/app")).unwrap(),
            true,
            Reuse::Allowed,
        );
        self.runtime.block_on(self.gate.fetch(&asker, fetch))
    }

    /// What the server has been asked for since the last time, without the lines that do not
    /// matter.
    fn asked(&self) -> Vec<String> {
        // The last request can still be on its way from the thread of the server.
        let first = self.requests.recv_timeout(Duration::from_millis(200));
        let requests = first.into_iter().chain(self.requests.try_iter());
        let is_dull = |line: &str| {
            let line = line.to_ascii_lowercase();
            ["host:", "user-agent:", "accept", "content-length:"]
                .iter()
                .any(|name| line.starts_with(name))
        };
        requests
            .map(|request| {
                let request = request.replace(" HTTP/1.1", "");
                let lines = request
                    .lines()
                    .filter(|line| !line.is_empty() && !is_dull(line));
                lines.collect::<Vec<_>>().join("|").to_lowercase()
            })
            .collect()
    }
}

fn get(url: &str) -> Fetch {
    Fetch {
        id: 1,
        is_watched: false,
        in_parts: false,
        method: "GET".into(),
        url: url.into(),
        headers: Vec::new(),
        body: Vec::new(),
        purpose: Purpose::Data,
        kind: Kind::Data,
        credentials: Credentials::SameOrigin,
        reuse: Reuse::Allowed,
    }
}

/// The headers that a page gets to see, except for the one that all answers here have.
fn names(answer: &Answer) -> Vec<&str> {
    let names = answer.headers.iter().map(|(name, _)| name.as_str());
    names.filter(|name| *name != "connection").collect()
}

#[test]
fn other_sites_decide_who_reads_their_answers() {
    let web = Web::new();
    let ask = |path: &str, credentials| {
        let fetch = Fetch {
            credentials,
            ..get(&web.at("localhost", path))
        };
        web.ask(None, fetch)
    };
    use Credentials::{Always, Never, SameOrigin};
    for credentials in [Never, SameOrigin] {
        assert_eq!(ask("/open", credentials).unwrap().body, b"secret");
        assert_eq!(ask("/mine", credentials).unwrap().body, b"secret");
    }
    // Pages that come with cookies need to be named.
    assert!(ask("/open", Always).is_err());
    let answer = ask("/mine", Always).unwrap();
    assert_eq!(names(&answer), ["x-shown"]);
    assert_eq!(names(&ask("/open", Never).unwrap()), Vec::<&str>::new());
    for path in ["/none", "/theirs", "/both"] {
        for credentials in [Never, SameOrigin, Always] {
            assert!(ask(path, credentials).is_err(), "{path}");
        }
    }
    // The page's own server does not need to allow anything, and hides nothing but cookies.
    let page = web.at("127.0.0.1", "/app");
    let own = get(&web.at("127.0.0.1", "/open"));
    let answer = web.ask(Some(&page), own).unwrap();
    assert_eq!(answer.body, b"secret");
    assert_eq!(
        names(&answer),
        ["access-control-allow-origin", "x-hidden", "etag"]
    );
    // Other sites' files can be shown and run without that, but there is no telling much.
    let part = Fetch {
        purpose: Purpose::Part,
        ..get(&web.at("localhost", "/mine"))
    };
    let answer = web.ask(None, part).unwrap();
    assert_eq!(
        (answer.body.as_slice(), names(&answer)),
        (&b"secret"[..], vec![])
    );
    let notice = Fetch {
        purpose: Purpose::Notice,
        method: "POST".into(),
        ..get(&web.at("localhost", "/open"))
    };
    let answer = web.ask(None, notice).unwrap();
    assert_eq!((answer.status, answer.body.len()), (0, 0));
    assert_eq!((answer.url.as_str(), names(&answer)), ("", vec![]));
}

#[test]
fn unusual_requests_need_permission_first() {
    let web = Web::new();
    let ask = |method: &str, path: &str, headers: &[(&str, &str)]| {
        let headers = headers.iter().map(|(n, v)| ((*n).into(), (*v).into()));
        let fetch = Fetch {
            method: method.into(),
            headers: headers.collect(),
            body: b"x".to_vec(),
            ..get(&web.at("localhost", path))
        };
        web.ask(None, fetch).map(|_| ())
    };
    let origin = "origin: http://127.0.0.1:1|referer: http://127.0.0.1:1/";
    // What forms could always send goes out at once, even if the answer stays secret.
    let form = [
        ("Content-Type", "text/plain; charset=utf-8"),
        ("Accept", "*/*"),
    ];
    assert!(ask("POST", "/none", &form).is_err());
    let expected = format!("post /none|content-type: text/plain; charset=utf-8|{origin}|x");
    assert_eq!(web.asked(), [expected]);
    // Everything else does not even arrive.
    let json = [("Content-Type", "application/json")];
    assert!(ask("POST", "/none", &json).is_err());
    assert!(ask("DELETE", "/open", &[]).is_err());
    assert!(ask("GET", "/open", &[("X-A", "1")]).is_err());
    assert_eq!(
        web.asked(),
        [
            format!(
                "options /none|{origin}|access-control-request-method: post|access-control-request-headers: content-type"
            ),
            format!("options /open|{origin}|access-control-request-method: delete"),
            format!(
                "options /open|{origin}|access-control-request-method: get|access-control-request-headers: x-a"
            ),
        ]
    );
    let both = [("X-A", "1"), ("Content-Type", "application/json")];
    ask("PUT", "/careful", &both).unwrap();
    assert_eq!(web.asked().len(), 2);
    // The server's answer is remembered, but only for the same question.
    ask("PUT", "/careful", &both).unwrap();
    assert_eq!(web.asked().len(), 1);
    ask("PUT", "/careful", &json).unwrap();
    assert_eq!(web.asked().len(), 2);
    assert!(ask("PATCH", "/careful", &[]).is_err());
    assert!(ask("PUT", "/careful", &[("X-B", "1")]).is_err());
    ask("PATCH", "/any", &[("X-B", "1")]).unwrap();
    // A password is too much for a star.
    assert!(ask("PATCH", "/any", &[("Authorization", "x")]).is_err());
    // Nothing else can be sent without asking.
    web.asked();
    let notice = |method: &str| Fetch {
        purpose: Purpose::Notice,
        method: method.into(),
        headers: vec![("X-A".into(), "1".into()), ("Accept".into(), "a/b".into())],
        ..get(&web.at("localhost", "/none"))
    };
    assert!(web.ask(None, notice("PUT")).is_err());
    web.ask(None, notice("POST")).unwrap();
    assert_eq!(web.asked(), [format!("post /none|{origin}")]);
}

#[test]
fn scripts_cannot_pretend_to_be_the_browser() {
    let web = Web::new();
    let page = web.at("127.0.0.1", "/app?x=1#y");
    let headers = [
        ("Cookie", "a=1"),
        ("Origin", "http://bank.test"),
        ("REFERER", "http://bank.test"),
        ("Host", "bank.test"),
        ("Sec-Fetch-Site", "none"),
        ("Proxy-Authorization", "x"),
        ("X-Fine", "yes"),
    ];
    let own = |method: &str| Fetch {
        method: method.into(),
        headers: headers.map(|(n, v)| (n.into(), v.into())).into(),
        ..get(&web.at("127.0.0.1", "/open"))
    };
    web.ask(Some(&page), own("GET")).unwrap();
    let sent = web.asked().remove(0);
    let referer = page.trim_end_matches("#y");
    assert_eq!(sent, format!("get /open|x-fine: yes|referer: {referer}"));
    for method in ["CONNECT", "TRACE", "track", "TRACK", "a b"] {
        let result = web.ask(Some(&page), own(method));
        assert!(result.is_err() || method == "track", "{method}");
    }
    let bad = Fetch {
        headers: vec![("X-A".into(), "1\r\nCookie: a=1".into())],
        ..get(&page)
    };
    assert!(web.ask(Some(&page), bad).is_err());
}

#[test]
fn only_sites_that_agree_let_pages_watch() {
    let web = Web::new();
    let page = web.at("127.0.0.1", "/app");
    let ask = |host: &str, path: &str, is_watched| {
        let post = Fetch {
            method: "POST".into(),
            body: b"body".to_vec(),
            is_watched,
            ..get(&web.at(host, path))
        };
        let is_fine = web.ask(Some(&page), post).is_ok();
        let methods = web.asked().into_iter().map(|request| {
            let method = request.split(' ').next();
            method.unwrap_or_default().to_owned()
        });
        (is_fine, methods.collect::<Vec<_>>().join(" "))
    };
    let answer = |is_fine, methods: &str| (is_fine, methods.to_owned());
    // Any page can send this, as long as it does not see what comes of it.
    assert_eq!(ask("localhost", "/none", false), answer(false, "post"));
    assert_eq!(ask("localhost", "/none", true), answer(false, "options"));
    assert_eq!(ask("localhost", "/any", true), answer(true, "options post"));
    assert_eq!(ask("127.0.0.1", "/none", true), answer(true, "post"));
}

#[test]
fn cookies_only_go_to_the_site_of_the_page() {
    let web = Web::new();
    let page = web.at("127.0.0.1", "/app");
    let ask = |host: &str, path: &str, purpose, credentials| {
        let fetch = Fetch {
            purpose,
            credentials,
            ..get(&web.at(host, path))
        };
        let _ = web.ask(Some(&page), fetch);
        let asked = web.asked();
        asked
            .last()
            .is_some_and(|request| request.contains("cookie: own=1"))
    };
    use Credentials::{Always, Never, SameOrigin};
    // Both names of the server have a cookie, which it got when the user was there.
    for host in ["127.0.0.1", "localhost"] {
        let url = Url::parse(&web.at(host, "/")).unwrap();
        let cookie = HeaderValue::from_static("own=1");
        web.gate
            .client
            .jar()
            .set_cookies(&mut [&cookie].into_iter(), &url);
    }
    assert!(ask("127.0.0.1", "/", Purpose::Data, SameOrigin));
    assert!(ask("127.0.0.1", "/", Purpose::Data, Always));
    assert!(!ask("127.0.0.1", "/", Purpose::Data, Never));
    assert!(ask("127.0.0.1", "/", Purpose::Part, Never));
    for purpose in [Purpose::Data, Purpose::Part, Purpose::Notice] {
        for credentials in [Never, SameOrigin, Always] {
            assert!(!ask("localhost", "/mine", purpose, credentials));
        }
    }
    // Neither can other sites leave any.
    let known = |host: &str| {
        let url = Url::parse(&web.at(host, "/")).unwrap();
        web.gate.client.jar().for_scripts(&url)
    };
    assert_eq!(known("localhost"), "own=1");
    ask("127.0.0.1", "/open", Purpose::Data, SameOrigin);
    let known = known("127.0.0.1");
    let mut known: Vec<_> = known.split("; ").collect();
    known.sort_unstable();
    assert_eq!(known, ["o=1", "own=1"]);
}

#[test]
fn logins_only_go_to_the_server_of_the_page() {
    let (near, far) = ("127.0.0.1", "localhost");
    let temp = Temp::new("logins");
    let blocker = Blocker::open(None, Sites::open(None));
    let web = Web::with(Cache::open(temp.0.clone()), blocker);
    let page = web.at(near, "/app");
    for host in [near, far] {
        let url = Url::parse(&web.at(host, "/")).unwrap();
        web.gate.client.logins.set(&url, "me", host);
    }
    let ask = |fetch: Fetch| {
        let _ = web.ask(Some(&page), fetch);
        let asked = web.asked().into_iter();
        let asked = asked.map(|request| request.contains("authorization: basic"));
        asked.collect::<Vec<_>>()
    };
    let part = |url: &str| Fetch {
        purpose: Purpose::Part,
        ..get(url)
    };
    // Each time, because what is only for some people is not kept.
    for _ in 0..2 {
        assert_eq!(ask(part(&web.at(near, "/good"))), [true]);
    }
    assert_eq!(ask(get(&web.at(near, "/open"))), [true]);
    let secretly = Fetch {
        credentials: Credentials::Never,
        ..get(&web.at(near, "/open"))
    };
    assert_eq!(ask(secretly), [false]);
    assert_eq!(ask(part(&web.at(far, "/open"))), [false]);
    let always = Fetch {
        credentials: Credentials::Always,
        ..get(&web.at(far, "/mine"))
    };
    assert_eq!(ask(always), [false]);
    // A page of another server cannot have this one asked in the name of the user.
    let back = web.at(far, &format!("/to/302/{}", web.at(near, "/none")));
    assert_eq!(ask(part(&back)), [false, false]);
    let there = web.at(near, &format!("/to/302/{}", web.at(far, "/none")));
    assert_eq!(ask(part(&there)), [true, false]);

    // Another port belongs to the same site, so it gets cookies, but it is another server.
    for purpose in [Purpose::Part, Purpose::Data, Purpose::Frame] {
        let fetch = Fetch {
            purpose,
            credentials: Credentials::Always,
            ..get(&web.at(near, "/mine"))
        };
        web.ask(None, fetch).unwrap();
        assert!(!web.asked()[0].contains("authorization"), "{purpose:?}");
    }

    let mut own = get(&web.at(near, "/open"));
    own.headers = vec![("Authorization".into(), "x".into())];
    web.ask(Some(&page), own).unwrap();
    assert!(web.asked()[0].contains("authorization: x"));

    // In the frame of another site, nobody gets to know who the user is.
    let mut asker = Asker::new(Url::parse(&page).unwrap(), true, Reuse::Allowed);
    asker.jar = Some(Arc::default());
    let result = web.gate.fetch(&asker, part(&web.at(near, "/open")));
    web.runtime.block_on(result).unwrap();
    assert!(!web.asked()[0].contains("authorization"));
}

#[test]
fn redirects_do_not_get_around_the_rules() {
    let web = Web::new();
    let page = web.at("127.0.0.1", "/app");
    let secret = web.at("localhost", "/none");
    let ask = |url: &str| web.ask(Some(&page), get(url));
    assert!(ask(&web.at("127.0.0.1", &format!("/to/302/{secret}"))).is_err());
    let open = web.at("localhost", "/open");
    let answer = ask(&web.at("127.0.0.1", &format!("/to/307/{open}"))).unwrap();
    assert_eq!((answer.url.as_str(), answer.status), (open.as_str(), 200));
    // After a detour through another site, the page's own server has to agree as well.
    let back = web.at("127.0.0.1", "/none");
    assert!(ask(&web.at("localhost", &format!("/to/302/{back}"))).is_err());
    web.asked();
    let back = web.at("127.0.0.1", "/open");
    ask(&web.at("localhost", &format!("/to/302/{back}"))).unwrap();
    let asked = web.asked();
    assert!(asked[1].contains("origin: null"), "{asked:?}");
    assert!(ask(&web.at("127.0.0.1", "/to/302/file:///etc/passwd")).is_err());
    assert!(ask(&web.at("127.0.0.1", "/to/302/data:,x")).is_err());
    let twice = format!("/to/302/{}", web.at("127.0.0.1", "/to/302//fine"));
    let answer = ask(&web.at("127.0.0.1", &twice)).unwrap();
    assert_eq!(answer.url, web.at("127.0.0.1", "/fine"));
    let error = ask(&web.at("127.0.0.1", "/to/302/circle")).err();
    assert!(error.unwrap().contains("in circles"));

    web.asked();
    let post = Fetch {
        method: "POST".into(),
        headers: vec![("Authorization".into(), "x".into())],
        body: b"body".to_vec(),
        ..get(&web.at("127.0.0.1", "/to/303//none"))
    };
    web.ask(Some(&page), post).unwrap();
    let asked = web.asked();
    assert!(asked[0].ends_with("|body") && asked[0].contains("authorization: x"));
    assert!(
        asked[1].starts_with("get /none|authorization: x|referer"),
        "{asked:?}"
    );
}

#[test]
fn pages_on_the_internet_cannot_reach_the_users_network() {
    let web = Web::new();
    let ask = |page: &str, url: &str, purpose| {
        let asker = Asker::new(Url::parse(page).unwrap(), false, Reuse::Allowed);
        let fetch = Fetch {
            purpose,
            ..get(url)
        };
        web.runtime.block_on(web.gate.fetch(&asker, fetch))
    };
    for purpose in [Purpose::Data, Purpose::Part, Purpose::Notice] {
        for host in [
            "127.0.0.1",
            "localhost",
            "a.localhost",
            "[::1]",
            "0.0.0.0",
            "2130706433",
        ] {
            let error = ask("http://a.test/", &web.at(host, "/open"), purpose).err();
            assert!(error.unwrap().contains("your own network"), "{host}");
        }
        let error = ask("http://a.test/", "file:///etc/hostname", purpose).err();
        assert!(error.unwrap().starts_with("local files are off limits"));
    }
    assert_eq!(web.asked(), Vec::<String>::new());
    // Pages in local files can show others, but not read them.
    let file = std::env::current_dir().unwrap().join("Cargo.toml");
    let file = Url::from_file_path(file).unwrap();
    let page = file.join("page.html").unwrap();
    let answer = ask(page.as_str(), file.as_str(), Purpose::Part).unwrap();
    assert!(answer.body.starts_with(b"[package]"));
    assert!(ask(page.as_str(), file.as_str(), Purpose::Data).is_err());
}

#[test]
fn encrypted_pages_only_ask_for_encrypted_things() {
    let asker = Asker::new(
        Url::parse("https://a.test/").unwrap(),
        false,
        Reuse::Allowed,
    );
    let url = |url: &str| {
        Trip::new(&asker, get(url))
            .map(|trip| trip.url.to_string())
            .unwrap()
    };
    assert_eq!(url("http://b.test/x"), "https://b.test/x");
    assert_eq!(url("http://b.test:80/x"), "https://b.test/x");
    assert_eq!(url("https://b.test/x#y"), "https://b.test/x");
    let is_same = |one: &str, other: &str| {
        is_same_site(&Url::parse(one).unwrap(), &Url::parse(other).unwrap())
    };
    assert!(is_same(
        "https://a.example.co.uk/",
        "https://example.co.uk:8080/"
    ));
    assert!(!is_same("https://a.co.uk/", "https://b.co.uk/"));
    assert!(!is_same("https://a.github.io/", "https://b.github.io/"));
    assert!(!is_same("https://a.test/", "http://a.test/"));
    assert!(!is_same("file:///a", "file:///a"));
}

/// The first lines of the requests that a server got.
fn paths(web: &Web) -> Vec<String> {
    let asked = web.asked();
    let first = asked
        .iter()
        .map(|request| request.split('|').next().unwrap());
    first.map(str::to_owned).collect()
}

#[test]
fn files_are_used_again_if_the_server_allows_it() {
    let temp = Temp::new("policy-cache");
    let web = Web::with(
        Cache::open(temp.0.clone()),
        Blocker::open(None, Sites::open(None)),
    );
    let page = web.at("127.0.0.1", "/app");
    let own = |path: &str| get(&web.at("127.0.0.1", path));
    let ask = |fetch: Fetch| {
        let answer = web.ask(Some(&page), fetch).unwrap();
        assert_eq!(
            (answer.status, answer.body.as_slice()),
            (200, &b"secret"[..])
        );
        answer
    };
    let (first, second) = (ask(own("/good")), ask(own("/good")));
    assert_eq!(names(&first), names(&second));
    assert_eq!(paths(&web), ["get /good"]);
    // What the user or the page asks for can be stricter.
    let with = |path: &str, reuse| Fetch { reuse, ..own(path) };
    for (reuse, header) in [
        (Reuse::Checked, "max-age=0"),
        (Reuse::Renewed, "no-cache"),
        (Reuse::Never, "no-cache"),
    ] {
        ask(with("/good", reuse));
        let asked = web.asked();
        assert_eq!(asked.len(), 1);
        assert!(
            asked[0].contains(&format!("cache-control: {header}")),
            "{asked:?}"
        );
    }
    let own_words = Fetch {
        headers: vec![("Cache-Control".into(), "no-cache".into())],
        ..own("/good")
    };
    ask(own_words);
    assert_eq!(paths(&web), ["get /good"]);
    // The server only has to say that nothing has changed, and can add something.
    ask(own("/check"));
    let answer = ask(own("/check"));
    let mut found = names(&answer);
    found.sort_unstable();
    assert_eq!(found, ["cache-control", "etag", "x-new", "x-old"]);
    let asked = web.asked();
    assert!(!asked[0].contains("if-none-match") && asked[1].contains("if-none-match: \"1\""));
    // It is still there after the server was out of order for a while.
    let broken = Fetch {
        headers: vec![("X-Broken".into(), "1".into())],
        ..own("/check")
    };
    assert_eq!(web.ask(Some(&page), broken).unwrap().status, 500);
    ask(own("/check"));
    let asked = web.asked();
    assert!(asked[1].contains("if-none-match: \"1\""), "{asked:?}");
    // A script that asks this itself gets to know.
    let question = Fetch {
        headers: vec![("If-None-Match".into(), "\"1\"".into())],
        ..own("/check")
    };
    assert_eq!(web.ask(Some(&page), question).unwrap().status, 304);
    // This server is on the user's own computer, where files change at any time.
    ask(own("/old"));
    ask(own("/old"));
    // Nothing is kept of answers to other requests, nor to people with a password.
    let login = || Fetch {
        headers: vec![("Authorization".into(), "x".into())],
        ..own("/good")
    };
    ask(login());
    let answers = ["/check", "/old", "/old", "/good"].map(|path| format!("get {path}"));
    assert_eq!(paths(&web), answers);
    // Redirects are files too.
    let detour = format!("/to/302/{}", web.at("localhost", "/good"));
    for _ in 0..2 {
        assert_eq!(ask(own(&detour)).url, web.at("localhost", "/good"));
    }
    assert_eq!(paths(&web).len(), 2);
    // Sending something changes what is at that address.
    let post = || Fetch {
        method: "POST".into(),
        ..own("/good")
    };
    ask(post());
    ask(own("/good"));
    ask(post());
    assert_eq!(paths(&web), ["post /good", "get /good", "post /good"]);
}

#[test]
fn files_of_one_page_are_not_mixed_up_with_others() {
    let temp = Temp::new("policy-copies");
    let web = Web::with(
        Cache::open(temp.0.clone()),
        Blocker::open(None, Sites::open(None)),
    );
    let url = web.at("localhost", "/good");
    let ask = |page: &str, fetch: Fetch| web.ask(Some(page), fetch).unwrap();
    let part = || Fetch {
        purpose: Purpose::Part,
        ..get(&url)
    };
    let mine = web.at("127.0.0.1", "/app");
    ask(&mine, part());
    // To read it, the page needs an answer that was meant for it.
    ask(&mine, get(&url));
    ask(&mine, get(&url));
    assert_eq!(paths(&web), ["get /good", "get /good"]);
    // Another site cannot find out from the time it takes that the user has been here.
    ask("http://b.test/", part());
    ask("http://www.b.test/", part());
    assert_eq!(paths(&web), ["get /good"]);
    // The one with the user's cookies is another file than the one without.
    let known = web.at("localhost", "/app");
    for credentials in [Credentials::Never, Credentials::Always] {
        for _ in 0..2 {
            let fetch = Fetch {
                credentials,
                ..get(&url)
            };
            ask(&known, fetch);
        }
    }
    let asked = web.asked();
    assert_eq!(asked.len(), 2, "{asked:?}");
}

#[test]
fn a_file_that_is_wanted_twice_is_only_loaded_once() {
    let temp = Temp::new("policy-twice");
    let web = Web::with(
        Cache::open(temp.0.clone()),
        Blocker::open(None, Sites::open(None)),
    );
    let asker = Asker::new(
        Url::parse(&web.at("127.0.0.1", "/app")).unwrap(),
        true,
        Reuse::Allowed,
    );
    let url = web.at("127.0.0.1", "/good");
    let answers = web.runtime.block_on(async {
        let ask = || web.gate.fetch(&asker, get(&url));
        tokio::join!(ask(), ask(), ask())
    });
    for answer in [answers.0, answers.1, answers.2] {
        assert_eq!(answer.unwrap().body, b"secret");
    }
    assert_eq!(paths(&web), ["get /good"]);
}

#[test]
fn trackers_are_not_even_asked() {
    let temp = Temp::new("policy-blocker");
    let list = "[Adblock Plus 2.0]\n/follow$third-party\n/pixel$image\n";
    files::update(&temp.0.join("easyprivacy.txt"), |_| Ok(Some(list.into()))).unwrap();
    let blocker = Blocker::open(Some(temp.0.clone()), Sites::open(None));
    let web = Web::with(Cache::default(), blocker);
    let page = web.at("127.0.0.1", "/app");
    let ask = |url: &str, purpose, kind| {
        let fetch = Fetch {
            purpose,
            kind,
            ..get(url)
        };
        web.ask(Some(&page), fetch).err()
    };
    let follow = web.at("localhost", "/follow");
    let detour = web.at("127.0.0.1", &format!("/to/302/{follow}"));
    for (purpose, kind) in [
        (Purpose::Part, Kind::Script),
        (Purpose::Data, Kind::Data),
        (Purpose::Notice, Kind::Notice),
    ] {
        for url in [&follow, &detour] {
            let error = ask(url, purpose, kind).unwrap();
            assert!(error.contains("blocked"), "{error}");
        }
    }
    assert!(
        paths(&web)
            .iter()
            .all(|path| path.starts_with("get /to/302/"))
    );
    let pixel = web.at("127.0.0.1", "/pixel");
    assert!(ask(&pixel, Purpose::Part, Kind::Image).is_some());
    assert_eq!(ask(&pixel, Purpose::Part, Kind::Script), None);
    lock(&web.gate.blocker.allowed)
        .set(&Url::parse(&page).unwrap(), true)
        .unwrap();
    assert_eq!(ask(&follow, Purpose::Part, Kind::Script), None);
    assert_eq!(paths(&web), ["get /pixel", "get /follow"]);
}

#[test]
fn answers_can_be_read_while_they_arrive() {
    let temp = Temp::new("policy-parts");
    let web = Web::with(
        Cache::open(temp.0.clone()),
        Blocker::open(None, Sites::open(None)),
    );
    let server = Dripping::start("");
    let asker = Asker::new(server.url.clone(), true, Reuse::Allowed);
    let at = |path: &str| get(server.url.join(path).unwrap().as_str());
    let open = |fetch: Fetch| {
        let opened = web.gate.open(&asker, fetch, Sent::default());
        web.runtime.block_on(opened)
    };
    let next = |arriving: &mut Option<Arriving>| {
        let part = web.runtime.block_on(arriving.as_mut().unwrap().next());
        part.map(|part| part.map(|part| String::from_utf8(part.into()).unwrap()))
    };
    let part = |text: &str| Ok(Some(text.to_owned()));
    // It has to say that it closes the connection, or the next request could still use it.
    let start = "HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: max-age=600";
    let head = &*format!("{start}\r\nContent-Length: 6\r\n\r\n");

    // The start is there before the server has said anything else.
    server.say(head);
    let (answer, mut arriving) = open(at("/a")).unwrap();
    assert_eq!((answer.status, &answer.body[..]), (200, &b""[..]));
    assert!(!answer.is_whole);
    for text in ["abc", "def"] {
        server.say(text);
        assert_eq!(next(&mut arriving), part(text));
    }
    assert_eq!(next(&mut arriving), Ok(None));
    server.stop();
    // All of it can be used again.
    let (answer, arriving) = open(at("/a")).unwrap();
    assert_eq!(&answer.body, b"abcdef");
    assert!(answer.is_whole && arriving.is_none());
    assert_eq!(server.asked(), "GET /a HTTP/1.1");

    // A part of it cannot, whether the page wanted it at once or not.
    for in_parts in [true, false, true] {
        server.say(format!("{head}abc"));
        server.stop();
        if in_parts {
            let (_, mut arriving) = open(at("/b")).unwrap();
            assert_eq!(next(&mut arriving), part("abc"));
            assert!(next(&mut arriving).is_err());
        } else {
            let whole = web.gate.fetch(&asker, at("/b"));
            assert!(web.runtime.block_on(whole).is_err());
        }
        assert_eq!(server.asked(), "GET /b HTTP/1.1");
    }

    // Another site decides whether the page gets anything at all.
    let port = server.url.port().unwrap();
    server.say(head);
    let refused = open(get(&format!("http://localhost:{port}/c"))).err();
    assert!(refused.unwrap().contains("does not allow"));
    server.stop();
    assert_eq!(server.asked(), "GET /c HTTP/1.1");

    // An answer can be larger than what fits in one piece, but then it is not kept.
    let size = MAX_BODY + 1;
    for in_parts in [true, false] {
        server.say(format!("{start}\r\nContent-Length: {size}\r\n\r\n"));
        server.say(vec![b' '; size]);
        server.stop();
        if in_parts {
            let (_, mut arriving) = open(at("/d")).unwrap();
            let mut got = 0;
            while let Some(part) = next(&mut arriving).unwrap() {
                got += part.len();
            }
            assert_eq!(got, size);
        } else {
            let whole = web.gate.fetch(&asker, at("/d"));
            let error = web.runtime.block_on(whole).err().unwrap();
            assert!(error.contains("too large"), "{error}");
        }
    }
}

#[test]
fn servers_say_who_may_show_their_pages_in_frames() {
    let own = Url::parse("https://shop.test/pay").unwrap();
    let is_allowed = |head: &[&str], around: &[&str]| {
        let mut headers = HeaderMap::new();
        for line in head {
            let (name, value) = line.split_once(": ").unwrap();
            let name = header::HeaderName::from_bytes(name.as_bytes()).unwrap();
            headers.append(name, value.parse().unwrap());
        }
        let around = around.iter().map(|page| Url::parse(page).unwrap());
        may_be_framed(&headers, &own, &around.collect::<Vec<_>>())
    };
    let (shop, news) = ("https://shop.test/", "https://a.news.test/x");
    let old = "x-frame-options";
    let new = "content-security-policy: img-src *; Frame-Ancestors";
    for (head, around, expected) in [
        (vec![], vec![news], true),
        (vec![format!("{old}: Deny")], vec![shop], false),
        (vec![format!("{old}: SameOrigin")], vec![shop], true),
        (vec![format!("{old}: SameOrigin")], vec![news], false),
        // All pages around it count, not only the next one.
        (vec![format!("{old}: SameOrigin")], vec![news, shop], false),
        // This one was never understood by all browsers, and says nothing to the others.
        (vec![format!("{old}: ALLOW-FROM {shop}")], vec![news], true),
        (vec![format!("{new} 'none'")], vec![shop], false),
        (vec![new.into()], vec![shop], false),
        (vec![format!("{new} 'self'")], vec![shop], true),
        (vec![format!("{new} 'self'")], vec![news, shop], false),
        (
            vec![format!("{new} 'self' *.news.test")],
            vec![news, shop],
            true,
        ),
        (
            vec![format!("{new} *.news.test")],
            vec!["https://news.test/"],
            false,
        ),
        (
            vec![format!("{new} *.news.test")],
            vec!["https://bad-news.test/"],
            false,
        ),
        (
            vec![format!("{new} HTTPS://a.news.test/path")],
            vec![news],
            true,
        ),
        (
            vec![format!("{new} a.news.test")],
            vec!["http://a.news.test/"],
            false,
        ),
        (
            vec![format!("{new} a.news.test")],
            vec!["https://a.news.test:444/"],
            false,
        ),
        (
            vec![format!("{new} a.news.test:*")],
            vec!["https://a.news.test:444/"],
            true,
        ),
        (
            vec![format!("{new} http://a.news.test:443")],
            vec![news],
            true,
        ),
        (vec![format!("{new} https:")], vec![news], true),
        (vec![format!("{new} https:")], vec!["http://a.test/"], false),
        (vec![format!("{new} *")], vec!["file:///home/x.html"], false),
        // Each of several rules has to agree.
        (
            vec![format!("{new} *"), format!("{new} 'self'")],
            vec![news],
            false,
        ),
        (
            vec![format!("{new} *, frame-ancestors 'self'")],
            vec![news],
            false,
        ),
        (
            vec![format!("{old}: DENY"), format!("{new} *")],
            vec![news],
            true,
        ),
    ] {
        let head: Vec<_> = head.iter().map(String::as_str).collect();
        assert_eq!(is_allowed(&head, &around), expected, "{head:?} {around:?}");
    }
}

#[test]
fn processes_cannot_ask_for_pages_of_other_sites() {
    // They would get to see what is on them.
    assert!(postcard::to_stdvec(&Purpose::Frame).is_err());
    assert!(postcard::to_stdvec(&Kind::Frame).is_err());
    for purpose in [Purpose::Part, Purpose::Data, Purpose::Notice] {
        assert!(postcard::to_stdvec(&purpose).is_ok());
    }
    for number in 3..=u8::MAX {
        assert!(postcard::from_bytes::<Purpose>(&[number]).is_err());
    }
    for number in 6..=u8::MAX {
        assert!(postcard::from_bytes::<Kind>(&[number]).is_err());
    }
}

#[test]
fn windows_keep_the_ties_that_both_servers_want() {
    let kinds = [
        ("unsafe-none", Ties::Any),
        ("same-origin-allow-popups; report-to=\"x\"", Ties::Opened),
        ("same-origin", Ties::Own),
        ("noopener-allow-popups", Ties::Fresh),
        ("something else", Ties::Any),
    ];
    for (header, ties) in kinds {
        assert_eq!(Ties::parse(header), ties, "{header}");
    }
    let stance = |origin: &str, ties| Stance {
        origin: origin.into(),
        ties,
    };
    let kinds = [Ties::Any, Ties::Opened, Ties::Own, Ties::Fresh];
    // From the page that opens a window to the first one there, and from that to the next one.
    for (is_first, origin, expected) in [
        (true, "a", ["1000", "1100", "0010", "1000"]),
        (true, "b", ["1000", "1000", "0000", "1000"]),
        (false, "a", ["1000", "0100", "0010", "0000"]),
        (false, "b", ["1000", "0000", "0000", "0000"]),
    ] {
        let keeps = kinds.map(|from| {
            let from = stance("a", from);
            let to = kinds.map(|to| from.leads_to(&stance(origin, to), is_first));
            to.map(|keeps| if keeps { "1" } else { "0" }).concat()
        });
        assert_eq!(keeps, expected, "{is_first} {origin}");
    }
}

#[test]
fn only_what_is_shown_is_turned_into_another_format() {
    let (server, _requests) = serve_with(|_| [b"200 OK\r\n\r\n", CORNERS].concat());
    let web = Web::new();
    let page = Asker::new(server.clone(), true, Reuse::Allowed);
    let ask = |kind| {
        let wish = Fetch {
            kind,
            ..get(server.as_str())
        };
        let answer = web.runtime.block_on(web.gate.fetch(&page, wish));
        answer.unwrap().body
    };
    assert!(ask(Kind::Image).starts_with(b"\x89PNG"));
    for kind in [Kind::Data, Kind::Script, Kind::Style] {
        assert_eq!(ask(kind), CORNERS, "{kind:?}");
    }
}
