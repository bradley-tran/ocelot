use tokio::runtime::Runtime;

use super::*;
use crate::files::Temp;
use crate::tests::serve;

const ADS: &str = "[Adblock Plus 2.0]\n! Title: Ads\n||ads.test^\n/banner/*$image\n@@||ads.test/fine.js$script\n\
     ||shop.test^$third-party\n||count.test/pixel$ping\n||only.test^$domain=news.test\nnews.test##.ad\n||talk.test^$websocket\n\
     ||type.test^$font\n##.any-ad\n@@||shop.test^$generichide\nshop.test##.own-ad\n";

fn write(temp: &Temp, name: &str, list: &str) {
    files::update(&temp.0.join(name), |_| Ok(Some(list.into()))).unwrap();
}

fn blocks(blocker: &Blocker, page: &str, url: &str, kind: Kind) -> bool {
    let (page, url) = (Url::parse(page).unwrap(), Url::parse(url).unwrap());
    let runtime = Runtime::new().unwrap();
    runtime.block_on(blocker.blocks(&page, &page, &url, kind))
}

#[test]
fn lists_decide_what_is_blocked() {
    let temp = Temp::new("blocker");
    write(&temp, LISTS[0].0, ADS);
    let blocker = Blocker::open(Some(temp.0.clone()), Sites::open(None));
    let news = "https://www.news.test/today";
    for (url, kind, expected) in [
        ("https://ads.test/show.js", Kind::Script, true),
        ("https://x.ads.test/show.js", Kind::Data, true),
        ("https://ads.test/fine.js", Kind::Script, false),
        ("https://ads.test/fine.js", Kind::Image, true),
        ("https://www.news.test/banner/1", Kind::Image, true),
        ("https://www.news.test/banner/1", Kind::Style, false),
        ("https://shop.test/a.css", Kind::Style, true),
        ("https://count.test/pixel", Kind::Notice, true),
        ("https://count.test/pixel", Kind::Data, false),
        ("https://only.test/a", Kind::Data, true),
        ("wss://ads.test/live", Kind::Socket, true),
        ("ws://talk.test/live", Kind::Socket, true),
        ("https://talk.test/live", Kind::Data, false),
        ("https://type.test/icons.woff2", Kind::Font, true),
        ("https://type.test/icons.css", Kind::Style, false),
        ("wss://www.news.test/live", Kind::Socket, false),
        ("https://www.news.test/a.js", Kind::Script, false),
    ] {
        assert_eq!(
            blocks(&blocker, news, url, kind),
            expected,
            "{url} {kind:?}"
        );
    }
    let shop = "https://www.shop.test/";
    assert!(!blocks(
        &blocker,
        shop,
        "https://shop.test/a.css",
        Kind::Style
    ));
    assert!(!blocks(&blocker, shop, "https://only.test/a", Kind::Data));
    // The user has the last word, and nobody follows them around in their own files.
    let ad = "https://ads.test/show.js";
    assert!(!blocks(
        &blocker,
        "file:///home/me/a.html",
        ad,
        Kind::Script
    ));
    let page = Url::parse(news).unwrap();
    lock(&blocker.allowed).set(&page, true).unwrap();
    assert!(!blocks(&blocker, "https://news.test/", ad, Kind::Script));
    assert!(blocks(&blocker, shop, ad, Kind::Script));
}

#[test]
fn what_is_made_from_the_lists_is_kept() {
    let temp = Temp::new("blocker-prepared");
    let (list, prepared) = (temp.0.join(LISTS[0].0), temp.0.join(PREPARED));
    let open = || Blocker::open(Some(temp.0.clone()), Sites::open(None));
    let news = "https://news.test/";
    let found = |blocker: &Blocker| {
        ["https://ads.test/a", "https://new.test/a"]
            .map(|url| blocks(blocker, news, url, Kind::Script))
    };
    let set_time = |time| {
        let file = fs::File::options().append(true).open(&list).unwrap();
        file.set_modified(time).unwrap();
    };
    write(&temp, LISTS[0].0, ADS);
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    set_time(time);
    assert_eq!(found(&open()), [true, false]);
    while !prepared.exists() {
        thread::sleep(Duration::from_millis(5));
    }
    // Nobody reads a list again that looks the same.
    write(&temp, LISTS[0].0, &ADS.replace("||ads.test", "||new.test"));
    set_time(time);
    let blocker = open();
    assert_eq!(found(&blocker), [true, false]);
    let page = Url::parse(news).unwrap();
    let hidden = Runtime::new()
        .unwrap()
        .block_on(blocker.hiding(&page, &page));
    assert!(hidden.contains(".ad{") && hidden.contains(".any-ad{"));
    set_time(time + Duration::from_secs(1));
    assert_eq!(found(&open()), [false, true]);
    // Files can be broken in any way.
    let whole = fs::read(&prepared).unwrap();
    let mut wrong = whole.clone();
    wrong[whole.len() / 2] ^= 1;
    for broken in [&whole[..whole.len() / 2], &wrong, b""] {
        fs::write(&prepared, broken).unwrap();
        assert_eq!(found(&open()), [false, true]);
    }
}

#[test]
fn lists_decide_what_is_hidden() {
    let temp = Temp::new("blocker-hiding");
    write(&temp, LISTS[0].0, ADS);
    let blocker = Blocker::open(Some(temp.0.clone()), Sites::open(None));
    let runtime = Runtime::new().unwrap();
    let hidden = |page| {
        let page = Url::parse(page).unwrap();
        runtime.block_on(blocker.hiding(&page, &page))
    };
    let rule = |selector| format!("{selector}{{display:none!important}}\n");
    let any = rule(".any-ad");
    assert_eq!(hidden("https://a.test/"), any);
    assert_eq!(hidden("https://www.news.test/"), rule(".ad") + &any);
    // Shows less when it is told to hide everything.
    assert_eq!(hidden("https://shop.test/"), rule(".own-ad"));
    assert_eq!(hidden("file:///home/me/a.html"), "");
    let page = Url::parse("https://a.test/").unwrap();
    lock(&blocker.allowed).set(&page, true).unwrap();
    assert_eq!(hidden("https://a.test/"), "");
}

#[test]
fn nothing_is_blocked_without_lists() {
    let temp = Temp::new("blocker-none");
    for dir in [None, Some(temp.0.clone())] {
        let blocker = Blocker::open(dir, Sites::open(None));
        assert!(!blocks(
            &blocker,
            "https://a.test/",
            "https://ads.test/",
            Kind::Script
        ));
        let page = Url::parse("https://a.test/").unwrap();
        let hiding = Runtime::new()
            .unwrap()
            .block_on(blocker.hiding(&page, &page));
        assert_eq!(hiding, "");
        assert_eq!(blocker.problem(), None);
    }
}

#[test]
fn old_lists_are_replaced_by_good_ones() {
    let server = serve(&[
        ("/list", "200 OK\r\n\r\n[Adblock Plus 2.0]\n||new.test^\n"),
        ("/login", "200 OK\r\n\r\n<!doctype html>Log in to the wifi"),
    ]);
    let temp = Temp::new("blocker-update");
    let at = |path: &str| server.join(path).unwrap().to_string();
    let (list, login, gone) = (at("/list"), at("/login"), at("/gone"));
    let name = LISTS[0].0;
    write(&temp, name, "[Adblock Plus 2.0]\n||old.test^\n");
    let runtime = Runtime::new().unwrap();
    let blocker = Blocker::open(Some(temp.0.clone()), Sites::open(None));
    let has = |host: &str| {
        let url = format!("https://{host}/");
        blocks(&blocker, "https://a.test/", &url, Kind::Script)
    };
    let update = |url: &str| runtime.block_on(blocker.update(&[(name, url)]));
    // It is still new.
    update(&list).unwrap();
    assert!(has("old.test") && !has("new.test"));
    let file = fs::File::options()
        .append(true)
        .open(temp.0.join(name))
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - MAX_AGE - Duration::from_secs(60))
        .unwrap();
    // An old list is better than none.
    let error = update(&login).unwrap_err();
    assert_eq!(error, "the server sent something else");
    assert!(update(&gone).unwrap_err().contains("404"));
    assert!(has("old.test") && !has("new.test"));
    update(&list).unwrap();
    assert!(!has("old.test") && has("new.test"));
    // It is new now, so the server is not asked.
    update(&gone).unwrap();
}
