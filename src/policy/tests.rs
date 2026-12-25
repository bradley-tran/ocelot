use std::sync::mpsc::Receiver;

use tokio::runtime::Runtime;

use super::*;
use crate::net::Jar;
use crate::tests::serve_with;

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
        _ => "",
    }
}

impl Web {
    fn new() -> Self {
        let (server, requests) = serve_with(|request| {
            let path = request.split(' ').nth(1).unwrap_or_default();
            // An address in an address is where to go next.
            if let Some((code, target)) = path.strip_prefix("/to/").and_then(|p| p.split_once('/'))
            {
                let allow = "Access-Control-Allow-Origin: *";
                return format!("{code} Go\r\nLocation: {target}\r\n{allow}\r\n\r\n");
            }
            format!("200 OK\r\n{}\r\nsecret", headers_for(path))
        });
        let client = Arc::new(Client::new(Jar::default()).unwrap());
        Self {
            runtime: Runtime::new().unwrap(),
            gate: Gate::new(client).unwrap(),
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
        let asker = Asker {
            page: Url::parse(page.unwrap_or("http://127.0.0.1:1/app")).unwrap(),
            is_local: true,
        };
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
        method: "GET".into(),
        url: url.into(),
        headers: Vec::new(),
        body: Vec::new(),
        purpose: Purpose::Data,
        credentials: Credentials::SameOrigin,
    }
}

fn names(answer: &Answer) -> Vec<&str> {
    let names = answer.headers.iter().map(|(name, _)| name.as_str());
    names.collect()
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
        let asker = Asker {
            page: Url::parse(page).unwrap(),
            is_local: false,
        };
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
        assert_eq!(error.unwrap(), "local files are off limits to scripts");
    }
    assert_eq!(web.asked(), Vec::<String>::new());
    // Names that lead there are found out when they are looked up.
    let look_up = |name: &str| {
        web.runtime
            .block_on(Internet.resolve(name.parse().unwrap()))
    };
    assert!(look_up("ip6-localhost").is_err());
    assert!(look_up("localhost").is_ok());
    // Pages in local files can show others, but not read them.
    let file = std::env::current_dir().unwrap().join("Cargo.toml");
    let file = Url::from_file_path(file).unwrap();
    let page = file.join("page.html").unwrap();
    let answer = ask(page.as_str(), file.as_str(), Purpose::Part).unwrap();
    assert!(answer.body.starts_with(b"[package]"));
    assert!(ask(page.as_str(), file.as_str(), Purpose::Data).is_err());
}

#[test]
fn local_addresses_are_recognized() {
    let is_local = |ip: &str| is_local_ip(ip.parse().unwrap());
    for ip in [
        "127.0.0.1",
        "127.9.9.9",
        "10.0.0.1",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "255.255.255.255",
        "224.0.0.1",
        "::1",
        "::",
        "fe80::1",
        "fc00::1",
        "fd12::1",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::7f00:1",
        "64:ff9b::a00:1",
    ] {
        assert!(is_local(ip), "{ip}");
    }
    for ip in [
        "1.1.1.1",
        "172.32.0.1",
        "192.169.0.1",
        "100.128.0.1",
        "93.184.216.34",
        "2606:4700::1111",
        "::ffff:1.1.1.1",
        "64:ff9b::101:101",
    ] {
        assert!(!is_local(ip), "{ip}");
    }
}

#[test]
fn encrypted_pages_only_ask_for_encrypted_things() {
    let asker = Asker {
        page: Url::parse("https://a.test/").unwrap(),
        is_local: false,
    };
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
