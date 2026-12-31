use std::sync::atomic::{AtomicU64, Ordering};

use tokio::runtime::Runtime;

use super::*;
use crate::files::Temp;
use crate::tests::{serve, serve_with};

fn response(address: &str, kind: &str, disposition: &str) -> Response {
    Response {
        url: address.parse().unwrap(),
        body: b"content".to_vec().into(),
        kind: kind.into(),
        charset: None,
        problem: None,
        demand: None,
        is_local: false,
        disposition: disposition.into(),
        refresh: None,
        ties: crate::policy::Ties::Any,
        edition: Edition::default(),
        part: None,
    }
}

fn offer(name: &str) -> Offer {
    let response = response(&format!("https://a.test/{name}"), "", "");
    Offer::new(response, None)
}

/// The names of the files in a folder, in order.
fn names(dir: &Path) -> Vec<String> {
    let files = fs::read_dir(dir).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

#[test]
fn files_have_the_name_that_the_server_gives_them() {
    let name = |disposition: &str| {
        let kind = "application/octet-stream";
        file_name(&response("https://a.test/get", kind, disposition))
    };
    for (disposition, expected) in [
        ("attachment; filename=a.pdf", "a.pdf"),
        (
            "attachment; filename=\"a; b=c \\\"d\\\".pdf\"; size=3",
            "a; b=c \"d\".pdf",
        ),
        ("attachment;FileName = \"a b.pdf\"", "a b.pdf"),
        ("attachment filename=a.pdf", "a.pdf"),
        ("filename=a.pdf", "a.pdf"),
        ("attachment; filename=\"b%C3%A0i.pdf\"", "bài.pdf"),
        ("attachment; filename=\"100% real.pdf\"", "100% real.pdf"),
        (
            "attachment; filename=a.pdf; filename*=UTF-8''b%C3%A0i%20m%E1%BB%99t.pdf",
            "bài một.pdf",
        ),
        (
            "attachment; filename*=iso-8859-1'fr'%E9t%E9.pdf; filename=a.pdf",
            "été.pdf",
        ),
        (
            "attachment; filename*=unknown''b.pdf; filename=a.pdf",
            "a.pdf",
        ),
        ("attachment; filename=", "get"),
        ("attachment", "get"),
        ("", "get"),
    ] {
        assert_eq!(name(disposition), expected, "{disposition}");
    }
}

#[test]
fn files_without_a_name_have_the_one_of_their_address() {
    for (address, kind, expected) in [
        (
            "https://a.test/b/c%20d.zip?x=/y.pdf#z",
            "application/zip",
            "c d.zip",
        ),
        ("https://a.test/", "application/pdf", "download.pdf"),
        ("https://a.test/get.php?id=5", "application/pdf", "get.pdf"),
        (
            "https://a.test/paper-1.5",
            "application/pdf",
            "paper-1.5.pdf",
        ),
        ("https://a.test/report", "image/jpeg", "report.jpg"),
        ("https://a.test/a.bin", "application/pdf", "a.bin"),
        ("https://a.test/a.tar.gz", "application/gzip", "a.tar.gz"),
        ("https://a.test/%FF.zip", "application/zip", "%FF.zip"),
        ("data:application/pdf,x", "application/pdf", "download.pdf"),
    ] {
        assert_eq!(file_name(&response(address, kind, "")), expected);
    }
    let given = response(
        "https://a.test/",
        "application/pdf",
        "attachment; filename=a.php",
    );
    assert_eq!(file_name(&given), "a.php");
}

#[test]
fn names_cannot_do_harm() {
    for (name, expected) in [
        ("../../.ssh/authorized_keys", "authorized_keys"),
        ("..\\..\\a.exe", "a.exe"),
        ("..", ""),
        (".bashrc", "bashrc"),
        ("-rf .txt", "rf .txt"),
        ("a\nb\tc\u{1b}[2J\0.txt", "a b c[2J.txt"),
        ("gpj.\u{202e}exe\u{200b}", "gpj.exe"),
        ("a.txt. . ", "a.txt"),
        (
            "Tie\u{302}\u{301}ng Vie\u{323}\u{302}t.txt",
            "Tie\u{302}\u{301}ng Vie\u{323}\u{302}t.txt",
        ),
    ] {
        assert_eq!(clean_name(name), expected);
    }
    let long = clean_name(&format!("{}.tar.gz", "ệ".repeat(200)));
    assert!(long.len() <= LONGEST_NAME && long.len() > LONGEST_NAME - 3);
    assert!(long.ends_with("ệ.tar.gz"));
    // What the address says is decoded only once.
    let twice = response("https://a.test/%2E%2E%2Fa%252Fb", "", "");
    assert_eq!(file_name(&twice), "a%2Fb");
}

#[test]
fn servers_say_what_is_to_be_saved() {
    for attachment in [
        "attachment",
        "Attachment; filename=a",
        "attachment filename=a",
        "file",
    ] {
        assert!(is_attachment(attachment), "{attachment}");
    }
    for other in [
        "",
        "inline",
        " INLINE; filename=a",
        "filename=a",
        "filename*=UTF-8''a",
    ] {
        assert!(!is_attachment(other), "{other}");
    }
}

#[test]
fn numbers_leave_the_ending_alone() {
    for (name, expected) in [
        ("a.pdf", "a (2).pdf"),
        ("a.tar.gz", "a (2).tar.gz"),
        ("a", "a (2)"),
        ("Vol. 1 a", "Vol. 1 a (2)"),
        ("v1.tar", "v1 (2).tar"),
    ] {
        assert_eq!(numbered(name, 2), expected);
        assert_eq!(numbered(name, 0), name);
    }
}

#[test]
fn files_never_replace_others() {
    let dir = Temp::new("beside");
    let runtime = Runtime::new().unwrap();
    let _guard = runtime.enter();
    // The folder does not exist at first.
    let mut all: Vec<_> = (0..3)
        .map(|_| Download::start(offer("a.txt"), &dir.0, &Arc::default()).unwrap())
        .collect();
    let started: Vec<_> = all.iter().map(|download| download.name.clone()).collect();
    assert_eq!(started, ["a.txt", "a (1).txt", "a (2).txt"]);
    while !all.is_empty() {
        let file = runtime.block_on(finished(&mut all)).unwrap();
        assert_eq!(fs::read(file.path).unwrap(), b"content");
    }
    assert_eq!(names(&dir.0), ["a (1).txt", "a (2).txt", "a.txt"]);

    // Another program can take the name in the meantime.
    let (place, _) = Place::find(&dir.0, "b.txt").unwrap();
    fs::write(dir.0.join("b.txt"), "other").unwrap();
    assert_eq!(place.finish().unwrap(), dir.0.join("b (1).txt"));
    place.give_up();
    assert_eq!(fs::read(dir.0.join("b.txt")).unwrap(), b"other");
    assert_eq!(names(&dir.0).len(), 5);
}

#[test]
fn nothing_remains_of_files_that_are_not_complete() {
    let dir = Temp::new("incomplete");
    let server = serve(&[("/a.zip", "200 OK\r\nContent-Length: 9\r\n\r\nPK\x03\x04")]);
    let runtime = Runtime::new().unwrap();
    let _guard = runtime.enter();
    let client = crate::net::Client::new(crate::net::Jar::default()).unwrap();
    let request = Request::get(server.join("a.zip").unwrap());
    let response = runtime.block_on(client.open(request, false)).unwrap();
    let mut all =
        vec![Download::start(Offer::new(response, None), &dir.0, &Arc::default()).unwrap()];
    assert_eq!(all[0].size(), Some(9));
    let error = runtime.block_on(finished(&mut all)).unwrap_err();
    let problem = &error.message;
    assert!(problem.starts_with("Could not save a.zip: "), "{problem}");
    assert!(!problem.contains("asked for again"), "{problem}");
    assert!(all.is_empty() && names(&dir.0).is_empty());

    // A download that the user has stopped does not get its name, however far it is.
    let (place, _file) = Place::find(&dir.0, "b").unwrap();
    assert_eq!(names(&dir.0), ["b.part"]);
    place.give_up();
    assert!(place.finish().is_err() && names(&dir.0).is_empty());
}

#[test]
fn servers_do_not_have_to_wait_for_an_answer() {
    let dir = Temp::new("late");
    let count = AtomicU64::new(0);
    let (server, _requests) = serve_with(move |_| {
        let number = count.fetch_add(1, Ordering::Relaxed);
        format!("200 OK\r\nContent-Length: 1\r\n\r\n{number}")
    });
    let runtime = Runtime::new().unwrap();
    let _guard = runtime.enter();
    let gate = Arc::new(Gate::new(
        crate::net::Client::new(crate::net::Jar::default()).unwrap(),
        crate::cache::Cache::default(),
        crate::blocker::Blocker::open(None, crate::storage::Sites::open(None)),
    ));
    // The user thinks for no time, and then for longer than some servers wait.
    let saved = [Duration::ZERO, FRESH * 2].map(|time| {
        let request = Request::get(server.join("a").unwrap());
        let response = runtime.block_on(gate.client.open(request.clone(), false));
        let origin = Origin {
            gate: gate.clone(),
            request,
            packed: false,
        };
        let mut offer = Offer::new(response.unwrap(), Some(origin));
        offer.since -= time;
        let mut all = vec![Download::start(offer, &dir.0, &Arc::default()).unwrap()];
        let file = runtime.block_on(finished(&mut all)).unwrap();
        fs::read_to_string(file.path).unwrap()
    });
    assert_eq!(saved, ["0", "2"]);
    // The answer to a form cannot be asked for again.
    let mut offer = offer("b.txt");
    offer.since -= FRESH * 2;
    let mut all = vec![Download::start(offer, &dir.0, &Arc::default()).unwrap()];
    let file = runtime.block_on(finished(&mut all)).unwrap();
    assert_eq!(file.path, dir.0.join("b.txt"));
}

#[test]
fn sizes_are_easy_to_read() {
    let sizes = [
        0,
        999,
        1000,
        9949,
        9950,
        999_499,
        999_500,
        64 << 20,
        3 << 40,
    ];
    let texts = sizes.map(size_text);
    let expected = [
        "0 bytes",
        "999 bytes",
        "1.0 kB",
        "9.9 kB",
        "10 kB",
        "999 kB",
        "1.0 MB",
        "67 MB",
        "3299 GB",
    ];
    assert_eq!(texts, expected);
}
