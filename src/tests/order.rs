//! In which order the parts of a page are loaded.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::runtime::Runtime;

use super::*;

/// What a server gets, such as `+/a.js`, and what it has answered, such as `-/a.js`.
type Log = Arc<Mutex<Vec<String>>>;

/// Starts a server that answers any number of requests at the same time. Each answer starts at once, but it
/// takes some milliseconds until the rest comes.
fn serve_slowly(page: String, time: fn(&str) -> u64) -> (Url, Log) {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let log = Log::default();
    let shared = log.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (page, log) = (page.clone(), shared.clone());
            std::thread::spawn(move || {
                let request = read_request(&mut stream);
                let path = request.split(' ').nth(1).unwrap_or_default();
                log.lock().unwrap().push(format!("+{path}"));
                let (kind, body) = match path.rsplit('.').next() {
                    Some("css") => ("text/css", "p { margin: 0 }"),
                    Some("js") => ("text/javascript", "p.textContent = 'made by a script'"),
                    Some("svg") => ("image/svg+xml", "<svg xmlns='http://www.w3.org/2000/svg'/>"),
                    _ => ("text/html", page.as_str()),
                };
                let head = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: {kind}");
                let _ = stream.write_all(format!("{head}\r\n\r\n").as_bytes());
                std::thread::sleep(Duration::from_millis(time(path)));
                log.lock().unwrap().push(format!("-{path}"));
                let _ = stream.write_all(body.as_bytes());
            });
        }
    });
    (Url::parse(&address).unwrap(), log)
}

/// Loads a page with everything on it, and tells what the server has got and answered.
fn load_all(page: String, time: fn(&str) -> u64, scripts: page::Allow) -> Vec<String> {
    let (server, log) = serve_slowly(page, time);
    let runtime = Runtime::new().unwrap();
    runtime.block_on(async {
        let manner = page::Manner {
            scripts,
            ..manner(80)
        };
        let load = page::Loader::forgetful().load(Request::get(server), manner);
        let mut page = load.await.unwrap();
        assert!(crate::finish(&mut page).await.unwrap().is_none());
    });
    log.lock().unwrap().clone()
}

fn pictures(count: usize) -> String {
    let pictures = (0..count).map(|number| format!("<img src=/{number}.svg>"));
    pictures.collect()
}

#[test]
fn pictures_come_after_styles_and_scripts() {
    let page = |pictures: String| {
        format!(
            "<!doctype html><link rel=stylesheet href=/a.css><script defer src=/a.js></script>\
             <p id=p>text</p>{pictures}"
        )
    };
    let time = |path: &str| match path {
        "/a.css" => 300,
        "/a.js" => 500,
        _ => 0,
    };
    for (scripts, last) in [(page::Allow::None, "-/a.css"), (page::Allow::All, "-/a.js")] {
        let log = load_all(page(pictures(9)), time, scripts);
        let place = |what: &str| log.iter().position(|entry| entry == what).unwrap();
        let first = log.iter().position(|entry| entry.ends_with(".svg"));
        assert!(place(last) < first.unwrap(), "{log:?}");
        assert_eq!(log.iter().filter(|it| it.ends_with(".svg")).count(), 18);
    }
    // That is not a matter of where they are in the page.
    let turned = format!("{}<link rel=stylesheet href=/a.css>", pictures(9));
    let log = load_all(turned, time, page::Allow::None);
    assert_eq!(log[2..4], ["+/a.css", "-/a.css"], "{log:?}");
    // Some scripts take forever, and the page does not need them.
    let time = |path: &str| if path == "/a.js" { 2500 } else { 0 };
    let log = load_all(page(pictures(9)), time, page::Allow::All);
    assert_eq!(log.last().map(String::as_str), Some("-/a.js"), "{log:?}");
}

#[test]
fn pictures_come_a_few_at_a_time() {
    let time = |path: &str| if path == "/" { 0 } else { 400 };
    let log = load_all(pictures(14), time, page::Allow::None);
    let (mut now, mut most) = (0_usize, 0);
    for entry in log.iter().filter(|entry| entry.ends_with(".svg")) {
        if entry.starts_with('+') {
            now += 1;
        } else {
            now -= 1;
        }
        most = most.max(now);
    }
    assert_eq!((now, most), (0, 6), "{log:?}");
}

#[test]
fn nothing_goes_on_loading_when_a_page_is_gone() {
    let server = Dripping::start("<p>text<img src=/a.png>");
    let runtime = Runtime::new().unwrap();
    runtime.block_on(async {
        let manner = page::Manner {
            patience: Duration::from_millis(200),
            ..manner(80)
        };
        let load = page::Loader::forgetful().load(Request::get(server.url.clone()), manner);
        let page = load.await.unwrap();
        assert_eq!(server.told(), "GET /a.png HTTP/1.1");
        server.say("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\r\nstart");
        assert!(!server.has_told("gone"));
        drop(page);
        assert_eq!(server.told(), "gone");
    });
}

#[test]
fn the_next_page_comes_before_pictures_of_the_one_before() {
    let time = |path: &str| match path {
        "/" => 0,
        "/next" => 700,
        _ => 400,
    };
    let (server, log) = serve_slowly(pictures(14), time);
    let runtime = Runtime::new().unwrap();
    runtime.block_on(async {
        let loader = page::Loader::forgetful();
        let manner = page::Manner {
            patience: Duration::from_millis(200),
            ..manner(80)
        };
        let next = Request::get(server.join("/next").unwrap());
        // The first page is still there, so that the user can go back to it.
        let _first = loader.clone().load(Request::get(server), manner).await;
        loader.load(next, manner).await.unwrap();
    });
    let log = log.lock().unwrap();
    let place = |what: &str| log.iter().position(|entry| entry == what).unwrap();
    let meanwhile = &log[place("+/next")..place("-/next")];
    let is_new = |entry: &&String| entry.starts_with('+') && entry.ends_with(".svg");
    assert_eq!(meanwhile.iter().filter(is_new).count(), 0, "{log:?}");
}
