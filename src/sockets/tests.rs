use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Instant;

use reqwest::cookie::CookieStore as _;
use tokio::runtime::Runtime;
use tokio_tungstenite::tungstenite::WebSocket;
use url::Url;

use super::*;
use crate::blocker::Blocker;
use crate::cache::Cache;
use crate::files::{self, Temp};
use crate::net::{Client, Jar};
use crate::storage::Sites;
use crate::tests::{read_request, serve_with};
use crate::wire::{Credentials, Reuse};

/// Serves a page, and connections that do what their address says. Tells what it is asked for, and
/// how each connection ends.
pub fn serve(page: &'static str) -> (Url, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tell = tell.clone();
            thread::spawn(move || answer(stream, page, &tell));
        }
    });
    (Url::parse(&address).unwrap(), told)
}

/// The value of a header in a request, or nothing.
fn header<'a>(request: &'a str, wanted: &str) -> Option<&'a str> {
    let mut headers = request.lines().filter_map(|line| line.split_once(": "));
    let found = headers.find(|(name, _)| name.eq_ignore_ascii_case(wanted));
    found.map(|(_, value)| value)
}

fn answer(mut stream: TcpStream, page: &str, tell: &mpsc::Sender<String>) {
    let request = read_request(&mut stream);
    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
    let Some(key) = header(&request, "sec-websocket-key") else {
        if path.starts_with("/events") {
            return talk_alone(stream, request, tell);
        }
        let page = if path == "/" { page } else { "<p>another page" };
        let start = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html\r\n\r\n";
        let _ = stream.write_all(format!("{start}{page}").as_bytes());
        return;
    };
    let shake = Handshake {
        protocols: &[],
        key: key.to_owned(),
    };
    let more = match path.as_str() {
        "/choose" => "Sec-WebSocket-Protocol: b\r\nSet-Cookie: seen=1\r\n",
        _ => "",
    };
    let start = "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket";
    let proof = shake.proof();
    let start = format!("{start}\r\nSec-WebSocket-Accept: {proof}\r\n{more}\r\n");
    let _ = tell.send(request);
    let _ = stream.write_all(start.as_bytes());
    if let Some(bytes) = path.strip_prefix("/raw/") {
        let digits = bytes.as_bytes().as_chunks::<2>().0;
        let bytes = digits.iter().map(|pair| {
            let pair = std::str::from_utf8(pair).unwrap();
            u8::from_str_radix(pair, 16).unwrap()
        });
        let _ = stream.write_all(&bytes.collect::<Vec<_>>());
    }
    let mut socket = WebSocket::from_raw_socket(stream, Role::Server, None);
    match path.as_str() {
        "/hello" => drop(socket.send(Message::Text("hello".into()))),
        "/bye" => {
            let (code, reason) = (4001.into(), "so long".into());
            let _ = socket.close(Some(CloseFrame { code, reason }));
        }
        "/lots" => {
            for _ in 0..LOTS {
                let _ = socket.send(Message::Binary(vec![1; LOT].into()));
            }
        }
        "/deaf" => thread::sleep(Duration::from_secs(60)),
        _ => {}
    }
    let end = loop {
        match socket.read() {
            Ok(message @ (Message::Text(_) | Message::Binary(_))) => {
                let _ = socket.send(message);
            }
            Ok(Message::Close(Some(end))) => {
                break format!("closed {} {}", u16::from(end.code), end.reason);
            }
            Ok(Message::Close(None)) => break "closed".into(),
            Ok(_) => {}
            Err(_) => break "lost".into(),
        }
    };
    let _ = tell.send(end.trim_end().to_owned());
    // Whoever has asked for the end gets an answer.
    while socket.read().is_ok() {}
}

/// Sends messages to who only wants to listen, until they go away.
fn talk_alone(mut stream: TcpStream, request: String, tell: &mpsc::Sender<String>) {
    let _ = tell.send(request);
    let start = "HTTP/1.1 200 OK\r\nContent-Type: Text/Event-Stream; charset=utf-8\r\n\r\n";
    let _ = stream.write_all(format!("{start}id: 5\ndata: hello\n\n").as_bytes());
    // Nothing else comes from there, so this waits for the end.
    let _ = stream.read(&mut [0; 9]);
    let _ = tell.send("gone".into());
}

const LOTS: usize = 400;
const LOT: usize = 16 << 10;

/// Ocelot's side of a page with connections.
struct Side {
    runtime: Runtime,
    gate: Arc<Gate>,
    sockets: Arc<Sockets>,
    told: mpsc::Receiver<ToPage>,
    asker: Asker,
    server: Url,
    asked: mpsc::Receiver<String>,
}

impl Side {
    fn new() -> Self {
        Self::with(Blocker::open(None, Sites::open(None)))
    }

    fn with(blocker: Arc<Blocker>) -> Self {
        let client = Client::new(Jar::default()).unwrap();
        let (to, told) = mpsc::channel();
        let (server, asked) = serve("");
        Self {
            runtime: Runtime::new().unwrap(),
            gate: Arc::new(Gate::new(client, Cache::default(), blocker)),
            sockets: Sockets::new(to),
            told,
            asker: Asker {
                page: Url::parse("http://127.0.0.1:1/app").unwrap(),
                is_local: true,
                reuse: Reuse::Allowed,
            },
            server,
            asked,
        }
    }

    fn at(&self, host: &str, path: &str) -> String {
        format!("ws://{host}:{}{path}", self.server.port().unwrap())
    }

    fn open(&self, id: u32, url: &str, protocols: &[&str]) {
        let protocols = protocols.iter().map(|name| (*name).to_owned()).collect();
        let url = url.to_owned();
        let wish = Connect { id, url, protocols };
        let (gate, asker) = (self.gate.clone(), self.asker.clone());
        self.sockets
            .connect(gate, asker, wish, self.runtime.handle());
    }

    fn listen(&self, id: u32, url: &str, last: &str) {
        let wish = Listen {
            id,
            url: url.to_owned(),
            credentials: Credentials::SameOrigin,
            last: last.to_owned(),
        };
        let (gate, asker) = (self.gate.clone(), self.asker.clone());
        self.sockets
            .listen(gate, asker, wish, self.runtime.handle());
    }

    /// Opens a connection to the server that is there, and gives the protocol.
    fn connect(&self, id: u32, path: &str) {
        self.open(id, &self.at("127.0.0.1", path), &[]);
        assert_eq!(self.next(), (id, SocketNews::Open(String::new())));
        self.asked();
    }

    fn news_within(&self, limit: Duration) -> Option<(u32, SocketNews)> {
        match self.told.recv_timeout(limit).ok()? {
            ToPage::Socket { id, news } => Some((id, news)),
            _ => panic!("this is about something else"),
        }
    }

    /// The next news other than what has been sent.
    fn next(&self) -> (u32, SocketNews) {
        loop {
            let news = self.news_within(Duration::from_secs(5)).unwrap();
            if !matches!(news.1, SocketNews::Sent(_)) {
                return news;
            }
        }
    }

    fn asked(&self) -> String {
        self.asked.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    /// Why a connection cannot be opened.
    fn problem(&self, url: &str) -> String {
        self.open(1, url, &[]);
        match self.next() {
            (1, SocketNews::Lost(problem)) => problem,
            (_, other) => panic!("{url}: {other:?}"),
        }
    }
}

fn text(text: &str) -> SocketMessage {
    SocketMessage::Text(text.into())
}

fn goodbye(code: u16, reason: &str) -> Goodbye {
    let reason = reason.into();
    Goodbye {
        code: Some(code),
        reason,
    }
}

#[test]
fn messages_go_both_ways() {
    let side = Side::new();
    side.connect(1, "/echo");
    side.connect(2, "/echo");
    let bytes = SocketMessage::Bytes((0..=255).cycle().take(100_000).collect());
    for message in [text("héllo"), bytes, text("")] {
        side.sockets.transmit(2, message.clone());
        assert_eq!(side.next(), (2, SocketNews::Message(message)));
    }
    side.sockets.transmit(1, text("last"));
    side.sockets.hang_up(1, Some(goodbye(3000, "done")));
    assert_eq!(side.next(), (1, SocketNews::Message(text("last"))));
    assert_eq!(side.next(), (1, SocketNews::Closed(goodbye(3000, "done"))));
    assert_eq!(side.asked(), "closed 3000 done");
    side.sockets.hang_up(2, Some(Goodbye::default()));
    assert_eq!(side.next(), (2, SocketNews::Closed(Goodbye::default())));
    // Nothing happens to connections that are gone.
    side.sockets.transmit(2, text("x"));
    side.sockets.hang_up(2, None);
    side.sockets.heard(2, 5);
    assert_eq!(side.news_within(Duration::from_millis(100)), None);
}

#[test]
fn pages_know_how_much_was_sent() {
    let side = Side::new();
    side.connect(1, "/echo");
    for size in [70_000, 3, 70_000, 0] {
        let bytes = SocketMessage::Bytes(vec![0; size]);
        side.sockets.transmit(1, bytes);
    }
    let (mut sent, mut echoed) = (0, 0);
    while echoed < 4 {
        match side.news_within(Duration::from_secs(5)).unwrap().1 {
            SocketNews::Sent(bytes) => sent += bytes,
            _ => echoed += 1,
        }
    }
    assert_eq!(sent, 140_003);
}

#[test]
fn servers_can_end_it() {
    let side = Side::new();
    side.connect(1, "/bye");
    assert_eq!(
        side.next(),
        (1, SocketNews::Closed(goodbye(4001, "so long")))
    );
    assert_eq!(side.asked(), "closed 4001 so long");
    // What comes with an error is a word of explanation for whoever has made it.
    for (bytes, complaint) in [
        ("8102c328", "closed 1007"),
        ("81810102030405", "closed 1002"),
        ("c10141", "closed 1002"),
        ("827f0000000100000000", "closed 1009"),
    ] {
        side.connect(1, &format!("/raw/{bytes}"));
        assert!(matches!(side.next(), (1, SocketNews::Lost(_))), "{bytes}");
        assert_eq!(side.asked(), complaint, "{bytes}");
    }
    // A message can come in several parts, and with other things in between.
    side.connect(1, "/raw/0101418900 0001c3 8001a9".replace(' ', "").as_str());
    assert_eq!(side.next(), (1, SocketNews::Message(text("Aé"))));
}

#[test]
fn servers_learn_who_asks() {
    let side = Side::new();
    let jar = side.gate.client.jar();
    jar.set_for_script(&side.asker.page, "login=me");
    let own = side.at("127.0.0.1", "/choose");
    side.open(1, &own, &["a", "b"]);
    assert_eq!(side.next(), (1, SocketNews::Open("b".into())));
    let request = side.asked();
    for (name, expected) in [
        ("origin", Some("http://127.0.0.1:1")),
        ("cookie", Some("login=me")),
        ("sec-websocket-protocol", Some("a, b")),
        ("sec-websocket-version", Some("13")),
        ("sec-websocket-extensions", None),
        ("referer", None),
    ] {
        assert_eq!(header(&request, name), expected, "{name}");
    }
    // The answer can also set cookies, but not for another site.
    let cookies = |url: &Url| jar.cookies(url).map(|all| all.to_str().unwrap().len());
    assert_eq!(cookies(&side.asker.page), Some("login=me; seen=1".len()));
    side.open(2, &side.at("localhost", "/choose"), &["b"]);
    assert_eq!(side.next(), (2, SocketNews::Open("b".into())));
    assert_eq!(header(&side.asked(), "cookie"), None);
    let other = Url::parse("http://localhost/").unwrap();
    assert_eq!(cookies(&other), None);
}

#[test]
fn a_busy_page_makes_the_server_wait() {
    let side = Side::new();
    side.connect(1, "/lots");
    let arrived = || {
        let mut count = 0;
        while side.news_within(Duration::from_millis(300)).is_some() {
            count += 1;
        }
        count
    };
    let most = MOST_UNHEARD / LOT + 1;
    let first = arrived();
    assert!((2..=most).contains(&first), "{first}");
    // A page cannot get ahead by claiming more than it has got.
    side.sockets.heard(1, usize::MAX);
    let second = arrived();
    assert!((2..=most).contains(&second), "{second}");
    let mut left = LOTS - first - second;
    while left > 0 {
        side.sockets.heard(1, LOT + 64);
        assert!(matches!(side.next().1, SocketNews::Message(_)));
        left -= 1;
    }
}

#[test]
fn pages_out_of_sight_have_no_connections() {
    let side = Side::new();
    side.connect(1, "/echo");
    side.connect(2, "/echo");
    side.sockets.set_shown(false);
    assert_eq!([side.asked(), side.asked()], ["closed 1001"; 2]);
    // Whatever it still does then has to wait.
    side.sockets.transmit(1, text("x"));
    side.open(3, &side.at("127.0.0.1", "/echo"), &[]);
    side.open(4, &side.at("127.0.0.1", "/echo"), &[]);
    side.sockets.hang_up(4, None);
    assert_eq!(side.news_within(Duration::from_millis(100)), None);
    side.sockets.set_shown(true);
    for id in 1..=3 {
        assert!(matches!(side.next(), (other, SocketNews::Lost(_)) if other == id));
    }
    side.connect(5, "/echo");
    side.sockets.hang_up(5, None);
    assert_eq!(side.asked(), "closed 1001");
    assert_eq!(side.news_within(Duration::from_millis(100)), None);
}

#[test]
fn pages_cannot_have_everything() {
    let side = Side::new();
    side.connect(0, "/deaf");
    let much = SocketMessage::Bytes(vec![0; 2 * MOST_UNSENT / 3]);
    for _ in 0..4 {
        side.sockets.transmit(0, much.clone());
    }
    assert!(matches!(side.next(), (0, SocketNews::Lost(_))));
    // Nobody answers there, so all of these stay.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let silent = format!("ws://{}/", silent.local_addr().unwrap());
    let most = u32::try_from(MOST_LINES).unwrap();
    for id in 1..=most {
        side.open(id, &silent, &[]);
    }
    let start = Instant::now();
    side.open(most + 1, &silent, &[]);
    let problem = "the page has too many connections".into();
    assert_eq!(side.next(), (most + 1, SocketNews::Lost(problem)));
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn connections_follow_the_rules_for_requests() {
    let temp = Temp::new("sockets");
    let list = "[Adblock Plus 2.0]\n/tracker$websocket\n/pixel$image\n";
    files::update(&temp.0.join("easylist.txt"), |_| Ok(Some(list.into()))).unwrap();
    let mut side = Side::with(Blocker::open(Some(temp.0.clone()), Sites::open(None)));
    let own = |path: &str| side.at("127.0.0.1", path);
    let problem = side.problem(&own("/tracker"));
    assert_eq!(problem, "blocked as an ad or tracker");
    side.connect(1, "/pixel");
    side.sockets.hang_up(1, None);
    for url in ["http://127.0.0.1/", "file:///etc/passwd", "ws://", "x"] {
        side.problem(url);
    }
    assert_eq!(
        side.problem("ws://127.0.0.1:1/"),
        "Connection refused (os error 111)"
    );
    side.asker.page = Url::parse("http://a.test/").unwrap();
    side.asker.is_local = false;
    side.asked();
    for host in ["127.0.0.1", "localhost", "ip6-localhost", "[::1]"] {
        let problem = side.problem(&side.at(host, "/echo"));
        assert_eq!(
            problem, "pages on the internet cannot reach your own network",
            "{host}"
        );
    }
    assert!(side.asked.try_recv().is_err());
}

#[test]
fn both_sides_have_to_mean_the_same() {
    let protocols = ["a".to_owned(), "b".to_owned()];
    // This is the example in the standard, RFC 6455.
    let key = "dGhlIHNhbXBsZSBub25jZQ==".to_owned();
    let proof = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";
    let check = |protocols: &[String], status: u16, change: &[(&str, &str)]| {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("connection", "keep-alive, Upgrade"),
            ("upgrade", "WebSocket"),
            ("sec-websocket-accept", proof),
        ]
        .iter()
        .chain(change)
        {
            let name = header::HeaderName::from_bytes(name.as_bytes()).unwrap();
            headers.insert(name, value.parse().unwrap());
        }
        let key = key.clone();
        Handshake { protocols, key }.check(StatusCode::from_u16(status).unwrap(), &headers)
    };
    let protocol = "sec-websocket-protocol";
    assert_eq!(check(&[], 101, &[]), Ok(String::new()));
    assert_eq!(check(&protocols, 101, &[(protocol, "b")]), Ok("b".into()));
    for (protocols, status, change) in [
        (&[][..], 200, &[][..]),
        (&[], 302, &[("location", "/")]),
        (&[], 101, &[("connection", "close")]),
        (&[], 101, &[("upgrade", "h2c")]),
        (
            &[],
            101,
            &[("sec-websocket-accept", "S3pPLMBiTxaQ9kYGzzhZRbK+xOo=")],
        ),
        (
            &[],
            101,
            &[("sec-websocket-extensions", "permessage-deflate")],
        ),
        (&[], 101, &[(protocol, "a")]),
        (&protocols, 101, &[]),
        (&protocols, 101, &[(protocol, "c")]),
        (&protocols, 101, &[(protocol, "a, b")]),
    ] {
        assert!(check(protocols, status, change).is_err(), "{change:?}");
    }
}

#[test]
fn pages_can_just_listen() {
    let mut side = Side::new();
    let url = side.server.join("/events").unwrap();
    // This page is from the same server, so there is nothing to ask for.
    side.asker.page = side.server.clone();
    let jar = side.gate.client.jar();
    jar.set_for_script(&side.server, "login=me");
    side.listen(1, url.as_str(), "4\u{e9}");
    let message = SocketMessage::Bytes(b"id: 5\ndata: hello\n\n".to_vec());
    assert_eq!(side.next(), (1, SocketNews::Open(url.to_string())));
    assert_eq!(side.next(), (1, SocketNews::Message(message)));
    let request = side.asked();
    for (name, expected) in [
        ("accept", Some("text/event-stream")),
        ("cache-control", Some("no-cache")),
        ("last-event-id", Some("4\u{e9}")),
        ("cookie", Some("login=me")),
        ("origin", None),
    ] {
        assert_eq!(header(&request, name), expected, "{name}");
    }
    side.sockets.hang_up(1, None);
    assert_eq!(side.asked(), "gone");
    side.listen(2, url.as_str(), "");
    assert_eq!(header(&side.asked(), "last-event-id"), None);
    side.sockets.set_shown(false);
    assert_eq!(side.asked(), "gone");
    side.sockets.set_shown(true);
    let last = std::iter::from_fn(|| side.news_within(Duration::from_millis(200))).last();
    assert!(matches!(last, Some((2, SocketNews::Lost(_)))));
}

#[test]
fn listening_again_only_helps_if_the_server_was_lost() {
    let (server, asked) = serve_with(|request| {
        let kind = "Content-Type: text/event-stream";
        let open = "Access-Control-Allow-Origin: *";
        match request.split(' ').nth(1).unwrap_or_default() {
            "/fine" => format!("200 OK\r\n{kind}\r\n{open}\r\n\r\ndata: x\n\n"),
            "/moved" => format!("307 Go\r\nLocation: /fine\r\n{open}\r\n\r\n"),
            "/cut" => format!("200 OK\r\n{kind}\r\n{open}\r\nContent-Length: 99\r\n\r\nid"),
            "/secret" => format!("200 OK\r\n{kind}\r\n\r\ndata: x\n\n"),
            "/page" => format!("200 OK\r\nContent-Type: text/html\r\n{open}\r\n\r\n<p>"),
            "/over" => format!("204 No Content\r\n{kind}\r\n{open}\r\n\r\n"),
            "/circle" => format!("302 Go\r\nLocation: /circle\r\n{open}\r\n\r\n"),
            _ => format!("503 Busy\r\n{kind}\r\n{open}\r\n\r\n"),
        }
    });
    let mut side = Side::new();
    let news = |side: &Side, url: &str| {
        side.listen(1, url, "3");
        let mut all = Vec::new();
        loop {
            let news = side.next().1;
            let is_last = !matches!(news, SocketNews::Open(_) | SocketNews::Message(_));
            all.push(news);
            if is_last {
                return all;
            }
        }
    };
    let fine = server.join("/fine").unwrap().to_string();
    let expected = [
        SocketNews::Open(fine.clone()),
        SocketNews::Message(SocketMessage::Bytes(b"data: x\n\n".to_vec())),
        SocketNews::Closed(Goodbye::default()),
    ];
    assert_eq!(news(&side, &fine), expected);
    // Going on from the last message is not something that needs permission, unlike other headers.
    let request = asked.try_iter().collect::<Vec<_>>();
    assert_eq!(request.len(), 1);
    assert_eq!(header(&request[0], "last-event-id"), Some("3"));
    assert_eq!(header(&request[0], "origin"), Some("http://127.0.0.1:1"));
    let at = |path: &str| server.join(path).unwrap().to_string();
    assert_eq!(news(&side, &at("/moved")), expected);
    let cut = news(&side, &at("/cut"));
    assert!(matches!(cut.last(), Some(SocketNews::Lost(_))), "{cut:?}");
    let gone = news(&side, "http://127.0.0.1:1/");
    assert!(matches!(gone[..], [SocketNews::Lost(_)]), "{gone:?}");
    for path in ["/secret", "/page", "/over", "/busy", "/circle"] {
        let refused = news(&side, &at(path));
        assert!(
            matches!(refused[..], [SocketNews::Refused(_)]),
            "{path}: {refused:?}"
        );
    }
    side.asker.is_local = false;
    side.asker.page = Url::parse("http://a.test/").unwrap();
    for url in [&fine, "http://ip6-localhost:1/", "file:///etc/passwd", "x"] {
        let refused = news(&side, url);
        assert!(
            matches!(refused[..], [SocketNews::Refused(_)]),
            "{url}: {refused:?}"
        );
    }
}
