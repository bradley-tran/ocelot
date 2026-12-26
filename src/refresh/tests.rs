use super::*;

fn read(text: &str) -> Option<(u64, Option<String>)> {
    let refresh = Refresh::parse(text)?;
    Some((refresh.wait.as_secs(), refresh.address))
}

#[test]
fn all_ways_to_write_it_are_understood() {
    let cases = [
        ("0;url=/new", 0, Some("/new")),
        ("5; URL = '/a b' x", 5, Some("/a b")),
        (" \n3 ,\turl=\"/it's\"", 3, Some("/it's")),
        ("1 /new", 1, Some("/new")),
        ("1;'/new'", 1, Some("/new")),
        ("0; url=/a;b,c", 0, Some("/a;b,c")),
        ("0; urls.html", 0, Some("urls.html")),
        ("0; url /new", 0, Some("url /new")),
        ("0; ur", 0, Some("ur")),
        ("0; ưrl", 0, Some("ưrl")),
        ("0;url=", 0, Some("")),
        ("0.9;url=x", 0, Some("x")),
        (".5;x", 0, Some("x")),
        ("2.5.1", 2, None),
        ("300", 300, None),
        ("300;", 300, None),
        ("99999999999999", u32::MAX.into(), None),
    ];
    for (text, seconds, address) in cases {
        let expected = Some((seconds, address.map(String::from)));
        assert_eq!(read(text), expected, "{text}");
    }
    for text in [
        "",
        " ",
        "url=/new",
        "-1;url=/new",
        "5s;url=/new",
        "x",
        ";url=/new",
    ] {
        assert_eq!(read(text), None, "{text}");
    }
}

/// Where a page goes by itself, and after how many seconds.
fn next(page: &str, content: &str) -> Option<(String, u64, bool)> {
    let page = Url::parse(page).unwrap();
    let next = Next::new(Refresh::parse(content)?, Place::of(&page))?;
    let is_at_once = next.is_at_once();
    Some((next.url.to_string(), next.seconds(), is_at_once))
}

#[test]
fn pages_only_go_where_links_could_go_and_not_after_a_long_time() {
    let page = "https://a.test/dir/x?q=1#part";
    let found = |url: &str, seconds, is_at_once| Some((url.to_owned(), seconds, is_at_once));
    let new = "https://a.test/dir/new";
    assert_eq!(next(page, "0;new"), found(new, 0, true));
    assert_eq!(next(page, "1;new"), found(new, 1, true));
    assert_eq!(next(page, "2;new"), found(new, 2, false));
    assert_eq!(next(page, "30;new"), found(new, 30, false));
    assert_eq!(next(page, "31;new"), None);
    let next_site = found("http://b.test/", 0, true);
    assert_eq!(next(page, "0;http://b.test"), next_site);
    // Those that load themselves again get their time, or they would keep the server busy.
    assert_eq!(next(page, "0"), found(page, 0, true));
    assert_eq!(next(page, "1"), found(page, 1, false));
    let same = found("https://a.test/dir/x?q=1", 1, false);
    assert_eq!(next(page, "1;x?q=1"), same);
    assert_eq!(next(page, "300"), None);
    assert_eq!(next(page, "0;#other"), None);
    for bad in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,x",
        "http://",
    ] {
        assert_eq!(next(page, &format!("0;url={bad}")), None, "{bad}");
    }
    let file = next("file:///a/index.html", "0;url=b.html");
    assert_eq!(file, found("file:///a/b.html", 0, true));
}

fn find(text: &str) -> Option<(String, bool)> {
    let page = Url::parse("https://a.test/dir/").unwrap();
    let (refresh, needs_no_scripts) = of_markup(&text.to_owned().into(), &page)?;
    Some((refresh.address.unwrap_or_default(), needs_no_scripts))
}

#[test]
fn only_what_is_part_of_the_page_counts() {
    let new = |needs_no_scripts| Some(("https://a.test/dir/new".to_owned(), needs_no_scripts));
    let meta = "<meta http-equiv=refresh content='0;url=new'>";
    assert_eq!(find(meta), new(false));
    assert_eq!(
        find("<META content=0;new HTTP-EQUIV=Refresh />"),
        new(false)
    );
    assert_eq!(find(&format!("<body><p>text<div>{meta}")), new(false));
    assert_eq!(
        find(&format!("<title>x</title><noscript>{meta}")),
        new(true)
    );
    let first =
        format!("<meta http-equiv=refresh content=x>{meta}<meta http-equiv=refresh content=0;b>");
    assert_eq!(find(&first), new(false));
    let bad = format!("<meta http-equiv=refresh content='0;url=mailto:x'>{meta}");
    assert_eq!(find(&bad), new(false));
    let base = find(&format!("<base href=/else/>{meta}"));
    assert_eq!(base, Some(("https://a.test/else/new".into(), false)));
    assert_eq!(
        find("<meta http-equiv=refresh content=9>"),
        Some((String::new(), false))
    );
    for other in [
        format!("<!-- {meta} --><p>text"),
        format!("<script>document.write(\"{meta}\")</script>"),
        format!("<template>{meta}</template>"),
        format!("<textarea>{meta}</textarea>"),
        "<meta http-equiv=content-type content='text/html'><p>refresh".into(),
        "<meta name=refresh content=0;new>".into(),
        "<meta http-equiv=refresh>".into(),
    ] {
        assert_eq!(find(&other), None, "{other}");
    }
}

#[test]
fn what_is_written_into_a_frame_cannot_load_itself_again() {
    let page = Url::parse("https://a.test/").unwrap();
    let find = |text: &str| {
        let markup = Markup {
            is_part: true,
            ..text.to_owned().into()
        };
        of_markup(&markup, &page).is_some()
    };
    assert!(!find("<meta http-equiv=refresh content=5>"));
    assert!(find("<meta http-equiv=refresh content=5;new>"));
}
