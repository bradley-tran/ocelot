use std::io::Write;
use std::net::{Shutdown, TcpListener};
use std::sync::mpsc::Receiver;
use std::thread;

use super::*;
use crate::page::{Allow, Loader};

/// A page that arrives in parts of this length, with everything that is asked for in it.
fn found(html: &str, length: usize, runs_scripts: bool) -> Vec<(Kind, String)> {
    let page = Url::parse("https://www.example.com/news/today").unwrap();
    let asker = Asker::new(page, false, Reuse::Allowed);
    let mut scout = Scout::new(
        Loader::forgetful().scripts.gate.clone(),
        asker,
        runs_scripts,
    );
    let mut found = Vec::new();
    for part in html.as_bytes().chunks(length) {
        scout.rest.extend_from_slice(part);
        found.extend(scout.find().into_iter().map(|it| (it.kind, it.url)));
    }
    found
}

#[test]
fn files_are_found_while_a_page_arrives() {
    let html = r#"<!doctype html><!-- <link rel=stylesheet href=/comment.css> --><HTML a='>' b>
        <title><link rel=stylesheet href=/title.css></title>
        <LINK REL="Stylesheet" HREF="/one.css?a=1&amp;b=2"/><link href=two.css rel=stylesheet media=screen>
        <link rel=stylesheet href=/print.css media=print><link rel="alternate stylesheet" href=/other.css>
        <link rel=preload as=style href=//files.example.com/three.css><link rel=preload as=image href=/p.png>
        <link rel=icon href=/icon.png><link rel=stylesheet href="data:text/css,a{}">
        <script>document.write("<link rel=stylesheet href=/written.css>")</script>
        <script src = '/a.js' async></script><script type=module src=/b.js></script>
        <script nomodule src=/old.js></script><script type=text/template src=/c.js></script>
        <link rel=modulepreload href=/d.js><link rel=preload as=script href=/e.js>
        <noscript><link rel=stylesheet href=/plain.css></noscript>
        <base href=/deep/er/><p>text<link rel=stylesheet href=last.css><link rel=stylesheet href=/cut"#;
    let address = |path: &str| match path.strip_prefix("//") {
        Some(path) => format!("https://{path}"),
        None => format!("https://www.example.com{path}"),
    };
    let of = |kind, paths: &[&str]| {
        paths
            .iter()
            .map(|it| (kind, address(it)))
            .collect::<Vec<_>>()
    };
    let start = [
        "/one.css?a=1&b=2",
        "/news/two.css",
        "//files.example.com/three.css",
    ];
    let plain = [
        of(Kind::Style, &start),
        of(Kind::Style, &["/plain.css", "/deep/er/last.css"]),
    ];
    let scripted = [
        of(Kind::Style, &start),
        of(Kind::Script, &["/a.js", "/b.js", "/d.js", "/e.js"]),
        of(Kind::Style, &["/deep/er/last.css"]),
    ];
    for length in [1, 2, 7, 64, 10_000] {
        assert_eq!(found(html, length, false), plain.concat(), "{length}");
        assert_eq!(found(html, length, true), scripted.concat(), "{length}");
    }
}

#[test]
fn nonsense_is_no_problem() {
    for html in [
        "<",
        "<>",
        "< a>",
        "</",
        "<!",
        "<!--",
        "<a =>",
        "<a b=>",
        "<a b='",
        "<\u{e9}a\u{0}>",
        "<a/",
        "<a / / >",
    ] {
        for length in [1, 100] {
            assert_eq!(found(&html.repeat(3), length, true), [], "{html}");
        }
    }
}

/// A server that only sends the end of its page once someone has asked for the files at its start. Tells what was asked
/// for.
fn serve_in_two_parts(
    start: &'static str,
    end: &'static str,
    files: usize,
) -> (Url, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let (sender, asked) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let (mut page, _) = listener.accept().unwrap();
        crate::tests::read_request(&mut page);
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n";
        // Nobody looks at a page before they know that it is text.
        write!(page, "{head}{start}{}", " ".repeat(5000)).unwrap();
        let mut answered = 0;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = crate::tests::read_request(&mut stream);
            let path = request.split(' ').nth(1).unwrap().to_owned();
            let (kind, body) = match path.ends_with(".css") {
                true => ("text/css", "div { color: #f00 }"),
                false => ("text/javascript", "document.body.append('script')"),
            };
            sender.send(path).unwrap();
            let length = body.len();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nCache-Control: no-store\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            )
            .unwrap();
            answered += 1;
            if answered == files {
                page.write_all(end.as_bytes()).unwrap();
                page.shutdown(Shutdown::Both).unwrap();
            }
        }
    });
    (url, asked)
}

#[test]
fn files_are_asked_for_once_and_before_the_page_is_there() {
    let start = "<link rel=stylesheet href=/a.css><script src=/b.js defer></script>";
    for (scripts, paths) in [
        (Allow::None, &["/a.css"][..]),
        (Allow::All, &["/a.css", "/b.js"]),
    ] {
        let (url, asked) = serve_in_two_parts(start, "<div>text", paths.len());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let manner = crate::page::Manner {
            scripts,
            ..crate::tests::manner(40)
        };
        let load = Loader::forgetful().load(blitz_traits::net::Request::get(url), manner);
        let page = runtime.block_on(load).unwrap();
        // A page with scripts hands over its drawing later.
        if scripts == Allow::None {
            assert!(page.painting.grid.to_text().contains("text"));
            assert_eq!(page.painting.grid.colors(1, 1)[0], [255, 0, 0]);
        }
        let mut asked: Vec<_> = asked.try_iter().collect();
        asked.sort();
        assert_eq!(asked, paths);
    }
}
