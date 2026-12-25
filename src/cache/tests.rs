use tokio::runtime::Runtime;

use super::*;
use crate::files::Temp;

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 24 * 60 * 60;

fn headers(text: &str) -> HeaderMap {
    let lines = text.lines().filter_map(|line| line.trim().split_once(": "));
    let mut headers = HeaderMap::new();
    for (name, value) in lines {
        let name = HeaderName::from_bytes(name.as_bytes()).unwrap();
        headers.append(name, value.parse().unwrap());
    }
    headers
}

/// A time as servers write it.
fn date(time: u64) -> String {
    httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_secs(time))
}

fn head(status: u16, answer: &str, may_guess: bool) -> Option<Head> {
    let status = StatusCode::from_u16(status).unwrap();
    let answer = headers(answer);
    let url = "https://a.test/";
    Head::new(url, &HeaderMap::new(), status, &answer, NOW, may_guess)
}

/// How long an answer is good for, if it is stored at all.
fn good(status: u16, answer: &str) -> Option<u64> {
    head(status, answer, true).map(|head| head.good_until - NOW)
}

#[test]
fn servers_say_how_long_a_file_is_good() {
    let (past, future) = (date(NOW - 100 * DAY), date(NOW + 500));
    for (answer, expected) in [
        ("Cache-Control: max-age=600", Some(600)),
        ("Cache-Control: public, Max-Age=\"600\"", Some(600)),
        ("Cache-Control: max-age=600\nAge: 100", Some(500)),
        ("Cache-Control: max-age=600\nAge: 700\nETag: x", Some(0)),
        (
            "Cache-Control: max-age=99999999999999999999999",
            Some(365 * DAY),
        ),
        ("Cache-Control: max-age=-1\nETag: x", Some(0)),
        // The first of these wins over the others.
        (
            &format!("Cache-Control: max-age=600\nExpires: {past}"),
            Some(600),
        ),
        (&format!("Expires: {future}"), Some(500)),
        (
            &format!("Expires: {future}\nDate: {}", date(NOW - 100)),
            Some(500),
        ),
        ("Expires: 0\nETag: x", Some(0)),
        ("Expires: 0", None),
        // Those can be kept, but only used after asking.
        ("Cache-Control: no-cache, max-age=600\nETag: x", Some(0)),
        ("Cache-Control: no-cache, max-age=600", None),
        ("Pragma: no-cache\nETag: x", Some(0)),
        // Nobody has said anything, so its age has to do.
        (&format!("Last-Modified: {}", date(NOW - 1000)), Some(100)),
        (&format!("Last-Modified: {past}"), Some(DAY)),
        ("Cache-Control: immutable", Some(DAY)),
        ("ETag: x", Some(0)),
        ("", None),
        // Never.
        ("Cache-Control: no-store, max-age=600", None),
        ("Cache-Control: max-age=600\nCache-Control: no-store", None),
        ("Cache-Control: max-age=600\nVary: Accept, *", None),
    ] {
        assert_eq!(good(200, answer), expected, "{answer}");
    }
    // A redirect or a missing file only counts for as long as the server says.
    for status in [302, 307, 404, 410] {
        assert_eq!(good(status, "Cache-Control: max-age=5"), Some(5));
        assert_eq!(good(status, &format!("Last-Modified: {past}")), None);
    }
    assert_eq!(good(301, "Location: /x"), Some(DAY));
    for status in [201, 204, 206, 303, 304, 403, 500, 503] {
        assert_eq!(good(status, "Cache-Control: max-age=5\nETag: x"), None);
    }
    // Without guessing, silence means to ask every time.
    let silent = head(200, &format!("Last-Modified: {past}"), false).unwrap();
    assert_eq!(silent.good_until, NOW);
}

#[test]
fn a_file_is_only_good_while_the_clock_is_right() {
    let head = head(200, "Cache-Control: max-age=600", true).unwrap();
    let times = [NOW - 1, NOW, NOW + 599, NOW + 600];
    assert_eq!(
        times.map(|time| head.is_good(time)),
        [false, true, true, false]
    );
}

/// A store, and what one needs to ask it something.
struct Shelf {
    _temp: Temp,
    cache: Cache,
    runtime: Runtime,
}

impl Shelf {
    fn new(name: &str) -> Self {
        let temp = Temp::new(name);
        Self {
            cache: Cache::open(temp.0.clone()),
            _temp: temp,
            runtime: Runtime::new().unwrap(),
        }
    }

    fn slot(&self, site: &str, url: &str) -> Slot {
        let url = Url::parse(url).unwrap();
        self.runtime
            .block_on(self.cache.slot(site, "", &url))
            .unwrap()
    }

    fn put(&self, site: &str, url: &str, request: &str, answer: &str, body: &str) {
        let slot = self.slot(site, url);
        let answer = headers(answer);
        let head = Head::of(&slot, &headers(request), StatusCode::OK, &answer, true);
        let _guard = self.runtime.enter();
        slot.save(head, body.into());
    }

    /// What is there for a request. Waits for anything that is still being written.
    fn get(&self, site: &str, url: &str, request: &str) -> Option<String> {
        let slot = self.slot(site, url);
        let kept = self.runtime.block_on(slot.read(&headers(request)))?;
        Some(String::from_utf8(kept.body).unwrap())
    }
}

const GOOD: &str = "Cache-Control: max-age=600";

#[test]
fn files_come_back_as_they_were() {
    let shelf = Shelf::new("cache");
    let url = "https://cdn.test/a.js?v=1";
    assert_eq!(shelf.get("a.test", url, ""), None);
    let answer = format!("{GOOD}\nX-A: 1\nX-A: 2\nSet-Cookie: login=1\nConnection: close");
    shelf.put("a.test", url, "", &answer, "one");
    let slot = shelf.slot("a.test", url);
    let kept = shelf
        .runtime
        .block_on(slot.read(&HeaderMap::new()))
        .unwrap();
    assert!(kept.is_good());
    assert_eq!(
        (kept.status(), kept.body.as_slice()),
        (StatusCode::OK, &b"one"[..])
    );
    // The others were for when the answer arrived.
    assert_eq!(kept.headers(), headers(&format!("{GOOD}\nX-A: 1\nX-A: 2")));
    drop(slot);
    // Another site cannot find out that this one has it.
    assert_eq!(shelf.get("b.test", url, ""), None);
    assert_eq!(shelf.get("a.test", "https://cdn.test/a.js?v=2", ""), None);
    // A newer answer replaces it, even if that one cannot be stored.
    shelf.put("a.test", url, "", GOOD, "two");
    assert_eq!(shelf.get("a.test", url, "").as_deref(), Some("two"));
    shelf.put("a.test", url, "", "Cache-Control: no-store", "three");
    assert_eq!(shelf.get("a.test", url, ""), None);
    shelf.put("a.test", url, "", GOOD, "four");
    assert_eq!(shelf.get("a.test", url, "").as_deref(), Some("four"));
    let target = Url::parse(url).unwrap();
    shelf
        .cache
        .forget("a.test", &["x".into(), String::new()], &target);
    assert_eq!(shelf.get("a.test", url, ""), None);
}

#[test]
fn answers_only_fit_the_same_request() {
    let shelf = Shelf::new("cache-vary");
    let url = "https://a.test/";
    let answer = format!("{GOOD}\nVary: Accept-Language, Cookie");
    shelf.put(
        "a.test",
        url,
        "Cookie: login=bob\nX-A: 1",
        &answer,
        "for bob",
    );
    let get = |request| shelf.get("a.test", url, request);
    assert_eq!(get("Cookie: login=bob").as_deref(), Some("for bob"));
    for other in [
        "",
        "Cookie: login=eve",
        "Cookie: login=bob\nAccept-Language: de",
    ] {
        assert_eq!(get(other), None, "{other}");
    }
    // What the user logs in with is not in the file.
    let files = list(shelf.cache.dir.as_ref().unwrap());
    let content = fs::read(&files[0].path).unwrap();
    let text = String::from_utf8_lossy(&content);
    assert!(
        text.contains("for bob") && !text.contains("login="),
        "{text}"
    );
}

#[test]
fn a_file_is_checked_and_then_good_again() {
    let shelf = Shelf::new("cache-renew");
    let url = "https://a.test/";
    let old = "Cache-Control: max-age=0\nETag: \"1\"\nLast-Modified: x\nContent-Type: text/css";
    shelf.put("a.test", url, "", old, "body");
    let slot = shelf.slot("a.test", url);
    let request = HeaderMap::new();
    let mut kept = shelf.runtime.block_on(slot.read(&request)).unwrap();
    assert!(!kept.is_good());
    let mut question = request.clone();
    kept.compare(&mut question);
    let expected = headers("If-None-Match: \"1\"\nIf-Modified-Since: x");
    assert_eq!(question, expected);
    let answer = headers(&format!("{GOOD}\nETag: \"2\"\nContent-Type: text/plain"));
    let head = kept.renew(&request, &answer, true);
    let now = headers(&format!(
        "{GOOD}\nETag: \"2\"\nLast-Modified: x\nContent-Type: text/css"
    ));
    assert_eq!(kept.headers(), now);
    {
        let _guard = shelf.runtime.enter();
        slot.save(head, kept.body);
    }
    let slot = shelf.slot("a.test", url);
    let kept = shelf.runtime.block_on(slot.read(&request)).unwrap();
    assert!(kept.is_good());
    assert_eq!(kept.body, b"body");
}

#[test]
fn damaged_files_are_of_no_use() {
    let shelf = Shelf::new("cache-damaged");
    let url = "https://a.test/";
    shelf.put("a.test", url, "", GOOD, "some text");
    assert!(shelf.get("a.test", url, "").is_some());
    let file = shelf.slot("a.test", url).file.clone();
    let content = fs::read(&file).unwrap();
    for length in 0..content.len() {
        fs::write(&file, &content[..length]).unwrap();
        assert_eq!(shelf.get("a.test", url, ""), None, "{length}");
    }
    fs::write(&file, [0xff; 100]).unwrap();
    assert_eq!(shelf.get("a.test", url, ""), None);
}

#[test]
fn whoever_asks_second_waits_for_the_first() {
    let shelf = Shelf::new("cache-busy");
    let url = Url::parse("https://a.test/").unwrap();
    shelf.runtime.block_on(async {
        let first = shelf.cache.slot("a.test", "", &url).await.unwrap();
        let second = shelf.cache.slot("a.test", "", &url);
        let mut second = std::pin::pin!(second);
        let soon = Duration::from_millis(30);
        assert!(timeout(soon, &mut second).await.is_err());
        // Other files have their own place.
        let other = shelf.cache.slot("b.test", "", &url);
        assert!(timeout(soon, other).await.is_ok());
        let head = Head::of(
            &first,
            &HeaderMap::new(),
            StatusCode::OK,
            &headers(GOOD),
            true,
        );
        first.save(head, b"x".to_vec());
        let second = second.await.unwrap();
        assert_eq!(second.read(&HeaderMap::new()).await.unwrap().body, b"x");
    });
}

#[test]
fn the_oldest_files_make_room() {
    let temp = Temp::new("cache-full");
    files::make_dir(&temp.0).unwrap();
    for number in 0..10 {
        let mut file = files::create(&temp.0.join(number.to_string())).unwrap();
        file.write_all(&[0; 100]).unwrap();
        let used = UNIX_EPOCH + Duration::from_secs(NOW + (number + 5) % 10);
        file.set_modified(used).unwrap();
    }
    assert_eq!(tidy(&temp.0, 1000), 1000);
    assert_eq!(tidy(&temp.0, 800), 600);
    let mut left: Vec<_> = list(&temp.0)
        .iter()
        .map(|file| file.path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["0", "1", "2", "3", "4", "9"]);
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_what_is_kept() {
    use std::os::unix::fs::PermissionsExt;
    let shelf = Shelf::new("cache-private");
    shelf.put("a.test", "https://a.test/", "", GOOD, "x");
    assert!(shelf.get("a.test", "https://a.test/", "").is_some());
    let file = shelf.slot("a.test", "https://a.test/").file.clone();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
}
