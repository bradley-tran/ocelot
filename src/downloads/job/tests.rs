use std::fs;
use std::path::Path;
use std::sync::mpsc::Receiver;

use tokio::runtime::Runtime;

use super::*;
use crate::downloads::{Download, Failure, Offer, finished};
use crate::files::Temp;
use crate::net::Response;
use crate::page::Loader;
use crate::tests::serve_with;

const FILE: &str = "0123456789";

/// What a server answers that has all of [`FILE`], but stops after some bytes.
fn whole(tag: &str, count: usize) -> String {
    let part = &FILE[..count];
    format!("200 OK\r\nETag: {tag}\r\nContent-Length: 10\r\n\r\n{part}")
}

/// The same for what comes after the first bytes.
fn rest(tag: &str, start: usize, count: usize) -> String {
    let part = &FILE[start..start + count];
    let left = FILE.len() - start;
    format!(
        "206 Partial Content\r\nETag: {tag}\r\nContent-Range: bytes {start}-9/10\r\nContent-Length: {left}\r\n\r\n{part}"
    )
}

/// The first byte that a request asks for.
fn wanted(request: &str) -> Option<usize> {
    let request = request.to_lowercase();
    let (_, range) = request.split_once("range: bytes=")?;
    Some(range.split_once('-')?.0.parse().unwrap())
}

/// A folder for files, and the list of those that are not complete.
struct Desk {
    dir: Temp,
    shelf: Arc<Shelf>,
    runtime: Runtime,
    loader: Loader,
}

impl Desk {
    fn new() -> Self {
        let dir = Temp::new("job");
        fs::create_dir_all(dir.0.join("files")).unwrap();
        Self {
            shelf: Arc::new(Shelf::open(Some(dir.0.join("list")))),
            dir,
            runtime: Runtime::new().unwrap(),
            loader: Loader::forgetful(),
        }
    }

    fn folder(&self) -> std::path::PathBuf {
        self.dir.0.join("files")
    }

    fn offer(&self, url: &Url) -> Offer {
        let mut request = Request::get(url.clone());
        let page = url.join("/page").unwrap();
        let page = HeaderValue::from_str(page.as_str()).unwrap();
        request.headers.insert(REFERER, page);
        let origin = self.loader.origin(request.clone(), false);
        let response = origin.gate.client.open(request, false);
        let response: Response = self.runtime.block_on(response).unwrap();
        Offer::new(response, Some(origin))
    }

    fn start(&self, url: &Url) -> Download {
        let offer = self.offer(url);
        let _guard = self.runtime.enter();
        Download::start(offer, &self.folder(), &self.shelf).unwrap()
    }

    fn go_on(&self, start: &Unfinished) -> Result<Download, String> {
        let origin = self.loader.origin(start.request(), start.packed);
        let _guard = self.runtime.enter();
        Download::go_on(start, origin, &self.shelf)
    }

    /// Waits for the end, and gives the name of the file.
    fn end(&self, download: Download) -> Result<String, Failure> {
        let file = self.runtime.block_on(finished(&mut vec![download]))?;
        assert_eq!(file.path.parent().unwrap(), self.folder());
        assert_eq!(file.size, fs::metadata(&file.path).unwrap().len());
        Ok(file.name())
    }

    /// What the list says, also about files that nobody has any more.
    fn list(&self) -> String {
        fs::read_to_string(self.dir.0.join("list")).unwrap_or_default()
    }

    /// The names and the contents of all files.
    fn files(&self) -> Vec<(String, String)> {
        files(&self.folder())
    }

    fn until(&self, what: &str, is_true: impl Fn() -> bool) {
        for _ in 0..500 {
            if is_true() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{what} did not happen");
    }
}

fn files(dir: &Path) -> Vec<(String, String)> {
    let files = fs::read_dir(dir).unwrap();
    let mut files: Vec<_> = files
        .map(|file| {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            (name, fs::read_to_string(file.path()).unwrap())
        })
        .collect();
    files.sort();
    files
}

fn file(name: &str, content: &str) -> Vec<(String, String)> {
    vec![(name.into(), content.into())]
}

/// A server that has one answer for each request, and repeats the last one.
fn answers(all: Vec<String>) -> (Url, Receiver<String>) {
    let count = std::cell::Cell::new(0);
    let (server, requests) = serve_with(move |_| {
        let index = count.replace(count.get() + 1);
        all[index.min(all.len() - 1)].clone()
    });
    (server.join("a.bin").unwrap(), requests)
}

/// How often a server has been asked, and for which parts.
fn asked(requests: &Receiver<String>) -> Vec<Option<usize>> {
    requests
        .try_iter()
        .map(|request| wanted(&request))
        .collect()
}

#[test]
fn the_rest_comes_after_the_connection_has_broken() {
    let desk = Desk::new();
    let (url, requests) = answers(vec![
        whole("\"a\"", 3),
        rest("\"a\"", 3, 4),
        // Servers can have too much to do for a moment.
        "503 Service Unavailable\r\n\r\n".into(),
        rest("\"a\"", 7, 3),
    ]);
    let download = desk.start(&url);
    assert_eq!(desk.end(download).unwrap(), "a.bin");
    assert_eq!(desk.files(), file("a.bin", FILE));
    let requests: Vec<_> = requests.try_iter().map(|it| it.to_lowercase()).collect();
    assert_eq!(requests.len(), 4);
    assert!(!requests[0].contains("range"));
    for (request, start) in requests[1..].iter().zip([3, 7, 7]) {
        assert_eq!(wanted(request), Some(start));
        assert!(request.contains("if-range: \"a\""), "{request}");
        assert!(request.contains("referer: ") && !request.contains("accept-encoding"));
    }
    assert_eq!(desk.list(), "");
}

#[test]
fn it_takes_many_tries_if_something_arrives_in_between() {
    let desk = Desk::new();
    let busy = || "503 Service Unavailable\r\n\r\n".to_owned();
    let mut all = vec![whole("\"a\"", 1)];
    for start in 1..10 {
        all.extend([busy(), busy(), rest("\"a\"", start, 1)]);
    }
    assert!(all.len() > 2 * TRIES as usize);
    let (url, _requests) = answers(all);
    assert_eq!(desk.end(desk.start(&url)).unwrap(), "a.bin");
    assert_eq!(desk.files(), file("a.bin", FILE));
}

#[test]
fn servers_can_leave_things_out() {
    let head = "206 Partial Content\r\nETag: \"a\"\r\nContent-Range: bytes";
    // Nobody could tell that this one is not complete, if the size of the file were not known.
    let desk = Desk::new();
    let short = format!("{head} 4-9/10\r\n\r\n456");
    let (url, requests) = answers(vec![whole("\"a\"", 4), short, rest("\"a\"", 7, 3)]);
    desk.end(desk.start(&url)).unwrap();
    assert_eq!(desk.files(), file("a.bin", FILE));
    assert_eq!(asked(&requests), [None, Some(4), Some(7)]);

    // This one is complete, although the server does not say that this was the end. The size only comes with
    // the second part.
    let desk = Desk::new();
    let chunked = "\r\nTransfer-Encoding: chunked\r\n\r\n";
    let start = format!("200 OK\r\nETag: \"a\"{chunked}4\r\n0123\r\n");
    let end = format!("{head} 4-9/10{chunked}6\r\n456789\r\n");
    let (url, requests) = answers(vec![start, end]);
    desk.end(desk.start(&url)).unwrap();
    assert_eq!(desk.files(), file("a.bin", FILE));
    assert_eq!(asked(&requests), [None, Some(4)]);
}

#[test]
fn parts_of_different_versions_never_come_together() {
    let part =
        |head: &str| format!("206 Partial Content\r\n{head}\r\nContent-Length: 6\r\n\r\nabcdef");
    for other in [
        // The server only has the whole file.
        whole("\"a\"", 10),
        whole("\"b\"", 10),
        // These are answers to something else.
        part("ETag: \"b\"\r\nContent-Range: bytes 4-9/10"),
        part("ETag: \"a\"\r\nContent-Range: bytes 4-9/11"),
        part("ETag: \"a\"\r\nContent-Range: bytes 3-8/10"),
        part("ETag: \"a\"\r\nContent-Encoding: gzip\r\nContent-Range: bytes 4-9/10"),
        part("ETag: \"a\"\r\nContent-Range: lines 4-9/10"),
        part("ETag: \"a\""),
        part("ETag: \"a\"\r\nContent-Range: bytes 4-9/10").replace("206 Partial Content", "200 OK"),
        "416 Range Not Satisfiable\r\n\r\n".into(),
        "404 Not Found\r\n\r\n".into(),
    ] {
        let desk = Desk::new();
        let new = "200 OK\r\nETag: \"b\"\r\nContent-Length: 3\r\n\r\nnew".to_owned();
        let (url, requests) = answers(vec![whole("\"a\"", 4), other.clone(), new]);
        let download = desk.start(&url);
        assert_eq!(desk.end(download).unwrap(), "a.bin", "{other}");
        assert_eq!(desk.files(), file("a.bin", "new"), "{other}");
        assert_eq!(asked(&requests), [None, Some(4), None], "{other}");
    }
    // The size can be unknown, and some servers do not repeat the name of the version.
    let desk = Desk::new();
    let start = "200 OK\r\nETag: \"a\"\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n0123\r\n";
    let end =
        "206 Partial Content\r\nContent-Range: bytes 4-9/*\r\nContent-Length: 6\r\n\r\n456789";
    let (url, _requests) = answers(vec![start.into(), end.into()]);
    let download = desk.start(&url);
    assert_eq!(desk.end(download).unwrap(), "a.bin");
    assert_eq!(desk.files(), file("a.bin", FILE));
}

#[test]
fn files_without_a_version_start_again() {
    for tag in ["W/\"a\"", "a", "\"a\"\r\nAccept-Ranges: none"] {
        let desk = Desk::new();
        let busy = "503 Service Unavailable\r\n\r\n".into();
        let (url, requests) = answers(vec![whole(tag, 5), busy, whole(tag, 8), whole(tag, 10)]);
        let download = desk.start(&url);
        desk.end(download).unwrap();
        assert_eq!(desk.files(), file("a.bin", FILE));
        assert_eq!(asked(&requests), [None; 4], "{tag}");
    }
    // The start of a new version does not go with what the list says about the old one.
    let desk = Desk::new();
    let new = [
        whole("\"b\"", 10),
        whole("\"b\"", 3),
        "403 Forbidden\r\n\r\n".into(),
    ];
    let (url, _requests) = answers([vec![whole("\"a\"", 5)], new.to_vec()].concat());
    let failure = desk.end(desk.start(&url)).unwrap_err();
    assert_eq!(failure.start, None);
    assert!(desk.files().is_empty() && desk.list().is_empty());
    // Nothing that nobody could use remains.
    let desk = Desk::new();
    let (url, requests) = answers(vec![whole("W/\"a\"", 5)]);
    let failure = desk.end(desk.start(&url)).unwrap_err();
    assert_eq!(failure.start, None);
    assert_eq!(asked(&requests).len(), 1 + TRIES as usize);
    assert!(desk.files().is_empty() && desk.shelf.free().is_empty());
}

#[test]
fn the_start_of_a_file_stays_until_the_rest_comes() {
    let desk = Desk::new();
    let (url, requests) = answers(vec![whole("\"a\"", 5), rest("\"a\"", 5, 0)]);
    let failure = desk.end(desk.start(&url)).unwrap_err();
    let problem = &failure.message;
    assert!(problem.starts_with("Could not save a.bin: "), "{problem}");
    assert_eq!(asked(&requests).len(), 1 + TRIES as usize);
    assert_eq!(desk.files(), file("a.bin.part", &FILE[..5]));
    let mut start = *failure.start.unwrap();
    assert_eq!((start.name().as_str(), start.saved()), ("a.bin", 5));
    // The next window knows as much about it.
    let shelf = Shelf::open(Some(desk.dir.0.join("list")));
    assert_eq!(shelf.free(), std::slice::from_ref(&start));

    let (other, _) = answers(vec![rest("\"a\"", 5, 5)]);
    start.about.url = other.clone();
    let download = desk.go_on(&start).unwrap();
    assert!(download.is_kept() && download.saved() >= 5);
    assert_eq!(desk.end(download).unwrap(), "a.bin");
    assert_eq!(desk.files(), file("a.bin", FILE));
    assert!(desk.shelf.free().is_empty() && !desk.shelf.is_free(&start));
    // It is not there any more.
    let problem = desk.go_on(&start).err().unwrap();
    assert!(problem.starts_with("Could not save a.bin: "), "{problem}");
}

#[test]
fn some_answers_end_the_attempt_at_once() {
    let page = "200 OK\r\nContent-Type: text/html\r\n\r\nPlease log in";
    let forbidden = "403 Forbidden\r\n\r\n";
    for (answer, reason) in [(page, "a page instead"), (forbidden, "403 Forbidden")] {
        let desk = Desk::new();
        let (url, requests) = answers(vec![whole("\"a\"", 5), answer.into()]);
        let failure = desk.end(desk.start(&url)).unwrap_err();
        assert!(failure.message.ends_with(reason), "{}", failure.message);
        assert_eq!(asked(&requests), [None, Some(5), None]);
        // The user may be able to log in.
        assert_eq!(desk.files(), file("a.bin.part", &FILE[..5]));
        assert!(failure.start.is_some());
    }
}

#[test]
fn stopping_deletes_a_file_and_quitting_does_not() {
    let desk = Desk::new();
    let (url, _requests) = answers(vec![whole("\"a\"", 5), "503 Busy\r\n\r\n".into()]);
    let download = desk.start(&url);
    desk.until("saving", || download.is_kept() && download.is_waiting());
    assert_eq!((download.saved(), download.size()), (5, Some(10)));
    // Other windows leave it alone.
    let start = lock(&download.progress).kept.clone().unwrap();
    let other = Shelf::open(Some(desk.dir.0.join("list")));
    assert!(other.free().is_empty() && !other.is_free(&start));
    let problem = desk.go_on(&start).err().unwrap();
    assert!(
        problem.ends_with("another window is saving it"),
        "{problem}"
    );
    other.delete(&start);
    drop(download);
    assert_eq!(desk.files(), file("a.bin.part", &FILE[..5]));
    desk.until("unlocking", || other.is_free(&start));

    let download = desk.go_on(&start).unwrap();
    desk.until("waiting", || download.is_waiting());
    download.stop();
    assert!(desk.files().is_empty() && desk.list().is_empty());

    // So little is not worth a question the next time.
    let (url, _requests) = answers(vec![whole("\"a\"", 3), "503 Busy\r\n\r\n".into()]);
    let download = desk.start(&url);
    desk.until("saving", || download.is_waiting());
    assert!(!download.is_kept());
    drop(download);
    assert!(desk.files().is_empty() && other.free().is_empty());

    let (url, _requests) = answers(vec![whole("\"a\"", 5), "403 Forbidden\r\n\r\n".into()]);
    let start = desk.end(desk.start(&url)).unwrap_err().start.unwrap();
    other.delete(&start);
    assert!(desk.files().is_empty() && other.free().is_empty());
}

#[test]
fn the_rest_comes_from_the_same_server() {
    let desk = Desk::new();
    let (server, requests) = serve_with(|request| {
        let start = wanted(request);
        match (request.split(' ').nth(1).unwrap(), start) {
            ("/a.bin", _) if start == Some(8) => {
                "302 Found\r\nLocation: /third/a.bin\r\n\r\n".into()
            }
            // This is another site.
            ("/a.bin", _) => {
                let host = request.lines().find_map(|line| line.strip_prefix("host: "));
                let far = host.unwrap().replace("127.0.0.1", "localhost");
                format!("302 Found\r\nLocation: http://{far}/first/a.bin?key=1\r\n\r\n")
            }
            ("/first/a.bin?key=1", None) => whole("\"a\"", 4),
            ("/first/a.bin?key=1", Some(4)) => rest("\"a\"", 4, 4),
            ("/third/a.bin", Some(8)) => rest("\"a\"", 8, 2),
            // After a while, the key is worth nothing.
            _ => "403 Forbidden\r\n\r\n".into(),
        }
    });
    let download = desk.start(&server.join("a.bin").unwrap());
    assert_eq!(desk.end(download).unwrap(), "a.bin");
    assert_eq!(desk.files(), file("a.bin", FILE));
    let requests: Vec<_> = requests.try_iter().collect();
    let path = |request: &String| request.split(' ').nth(1).unwrap().to_owned();
    let paths: Vec<_> = requests.iter().map(path).collect();
    let first = "/first/a.bin?key=1";
    assert_eq!(
        paths,
        ["/a.bin", first, first, first, "/a.bin", "/third/a.bin"]
    );
    // The other site never learns which page has the link.
    for request in &requests {
        let is_far = request.contains("host: localhost");
        assert_eq!(request.contains("referer: "), !is_far, "{request}");
    }
}

#[test]
fn only_the_same_file_goes_on_when_the_user_comes_again() {
    let desk = Desk::new();
    let (url, _requests) = answers(vec![
        whole("\"a\"", 5),
        "403 Forbidden\r\n\r\n".into(),
        "403 Forbidden\r\n\r\n".into(),
        whole("\"a\"", 10),
        rest("\"a\"", 5, 5),
        whole("\"b\"", 10),
    ]);
    desk.end(desk.start(&url)).unwrap_err();
    let mut offer = desk.offer(&url);
    offer.look_for_start(&desk.shelf);
    assert_eq!(offer.start.as_ref().unwrap().saved(), 5);
    let download = {
        let _guard = desk.runtime.enter();
        Download::start(offer, &desk.folder(), &desk.shelf).unwrap()
    };
    // While it is being saved, somebody can also get another copy.
    let mut offer = desk.offer(&url);
    offer.look_for_start(&desk.shelf);
    assert_eq!(offer.start, None);
    desk.end(download).ok();
}

#[test]
fn a_file_that_has_changed_is_no_start() {
    let desk = Desk::new();
    let (url, _requests) = answers(vec![
        whole("\"a\"", 5),
        "403 Forbidden\r\n\r\n".into(),
        "403 Forbidden\r\n\r\n".into(),
        whole("\"b\"", 10),
    ]);
    desk.end(desk.start(&url)).unwrap_err();
    let mut offer = desk.offer(&url);
    offer.look_for_start(&desk.shelf);
    assert_eq!(offer.start, None);
    let _guard = desk.runtime.enter();
    let download = Download::start(offer, &desk.folder(), &desk.shelf).unwrap();
    assert_eq!(download.name, "a (1).bin");
}
