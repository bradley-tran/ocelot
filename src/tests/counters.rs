//! Numbers and quotation marks that pages add with their styles, and the numbers of lists.

use blitz_dom::{BaseDocument, QualName, ns};

use super::backdrops::{SQUARES, picture};
use super::*;

/// The rows of a page without the space around them.
fn rows_of(style: &str, html: &str) -> Vec<String> {
    let page = format!("<!doctype html><style>ol, ul {{ margin: 0 }} {style}</style>{html}");
    let rows = lines(&page, 60).into_iter();
    let rows = rows.map(|row| row.trim().to_owned());
    rows.filter(|row| !row.is_empty()).collect()
}

fn check(style: &str, html: &str, expected: &[&str]) {
    assert_eq!(rows_of(style, html), expected, "{style} {html}");
}

#[test]
fn headings_are_numbered() {
    let style = "body { counter-reset: h2 h3 } h2, h3 { margin: 0 }
        h2 { counter-increment: h2; counter-reset: h3 } h2::before { content: counter(h2) '. ' }
        h3 { counter-increment: h3 } h3::before { content: counter(h2) '.' counter(h3, upper-roman) ' ' }
        .gone { display: none } .unseen { visibility: hidden } .later { counter-set: h2 40 }";
    let html = "<h2>One</h2><h3>a</h3><section><h3>b</h3></section><h2>Two</h2><h3>c</h3>
        <h2 class=gone>x</h2><h2 class=unseen>x</h2><h2>Four</h2><h2 class=later>Forty</h2><h2>Next</h2>";
    let expected = [
        "1. One",
        "1.I a",
        "1.II b",
        "2. Two",
        "2.I c",
        "4. Four",
        "40. Forty",
        "41. Next",
    ];
    check(style, html, &expected);
}

#[test]
fn counters_nest_like_their_elements() {
    let style = "ol { counter-reset: item; list-style: none } li { counter-increment: item }
        li::before { content: counters(item, '.') ' ' }";
    let html = "<ol><li>a<ol><li>b<li>c<ol><li>d</ol></ol><li>e</ol><ol><li>f</ol>";
    check(
        style,
        html,
        &["1 a", "1.1 b", "1.2 c", "1.2.1 d", "2 e", "1 f"],
    );

    // Without a start, a counter belongs to the parent of the first element that uses it.
    let style = "i { counter-increment: n; display: block } i::before { content: counter(n) ' ' }";
    let html = "<div><i>a</i><i>b</i></div><div><i>c</i></div>";
    check(style, html, &["1 a", "2 b", "1 c"]);

    // What is behind a picture does not count.
    let squares = picture("width='64' height='64'", SQUARES);
    let html = format!(
        "<style>div {{ counter-reset: n }} b {{ content: url(\"{squares}\") }} i {{ counter-increment: n; display: block }}
        i::before {{ content: counter(n) ' ' }}</style><div><i>a</i><b><i>x</i></b><i>c</i></div>"
    );
    let text = load(&html, 60).painting.grid.to_text();
    assert!(text.contains("1 a") && text.contains("2 c"), "{text}");

    // What a pseudo-element changes stays so for the ones after it.
    let style = "body { counter-reset: n } p { margin: 0 } p::after { counter-increment: n; content: counter(n) }
        .x::after { display: none }";
    check(style, "<p>a<p class=x>b<p>c", &["a1", "b", "c2"]);
    let style = "body { counter-reset: n } p { margin: 0 }
        p::before { counter-increment: n 2; content: counter(n) ' ' } p::after { content: ' ' counter(n) counter(m) }";
    check(style, "<p>a</p><p>b</p>", &["2 a 20", "4 b 40"]);
}

#[test]
fn lists_have_the_numbers_that_pages_give_them() {
    check(
        "",
        "<ol><li>a<li value=5>b<li>c</ol>",
        &["1. a", "5. b", "6. c"],
    );
    check(
        "",
        "<ol start=-1><li>a<li>b<li>c</ol>",
        &["-1. a", "0. b", "1. c"],
    );
    check("", "<ol reversed><li>a<li>b</ol>", &["2. a", "1. b"]);
    check(
        "",
        "<ol reversed start=10><li>a<li value=3>b<li>c</ol>",
        &["10. a", "3. b", "2. c"],
    );
    check(
        "",
        "<ol reversed><li>a<ol><li>b<li>c</ol><li>d</ol>",
        &["2. a", "1. b", "2. c", "1. d"],
    );
    check(
        ".x { display: none }",
        "<ol reversed><li>a<li class=x>x<li>b</ol>",
        &["2. a", "1. b"],
    );
    check(
        "",
        "<ol type=i start=3><li>a<li type=A>b</ol>",
        &["iii. a", "D. b"],
    );
    check(
        "",
        "<ul type=square><li>a<li type=circle>b</ul>",
        &["▪ a", "◦ b"],
    );
    // Items can be in other elements, and have no number of their own.
    check(
        "",
        "<ol><div><li>a</div><div><li>b</div></ol>",
        &["1. a", "2. b"],
    );
    check(
        ".x { list-style: none }",
        "<ol><li>a<li class=x>b<li>c</ol>",
        &["1. a", "b", "3. c"],
    );
    // Many pages forget the item around an inner list.
    let html = "<ol><li>a<li>b</li><ol><li>c</ol><li>d</ol>";
    check("", html, &["1. a", "2. b", "1. c", "3. d"]);
    let style = "ol { counter-reset: list-item x }";
    check(style, html, &["1. a", "2. b", "1. c", "3. d"]);
    let style = "ol { counter-reset: x }";
    let html = "<ol reversed><li>a</li><ol><li>b</ol><li>c</ol>";
    check(style, html, &["2. a", "1. b", "1. c"]);
    // Other counters do not change the numbers.
    check(
        "ol { counter-reset: x }",
        "<ol><li>a</ol><ol start=4><li>b</ol>",
        &["1. a", "4. b"],
    );
    // The ones of the list itself do.
    check(
        "ol { counter-reset: list-item 6 }",
        "<ol start=2><li>a</ol>",
        &["7. a"],
    );
    check(
        "li { counter-increment: list-item 2 }",
        "<ol><li>a<li>b</ol>",
        &["2. a", "4. b"],
    );
}

#[test]
fn styles_can_write_the_numbers_of_lists() {
    let style =
        "ol { list-style: none } li::before { content: counter(list-item, lower-alpha) ') ' }";
    check(style, "<ol start=2><li>a<li>b</ol>", &["b) a", "c) b"]);
    let style = "li::marker { content: '[' counter(list-item) '] ' } .x::marker { content: none }";
    check(
        style,
        "<ol><li>a<li class=x>b<li>c</ol>",
        &["[1] a", "b", "[3] c"],
    );

    let own = "@counter-style a { system: extends b; negative: '(' ')' } @counter-style b { system: extends c; pad: 4 '_' }
        @counter-style c { system: extends decimal; suffix: ' ' } @counter-style d { system: symbolic; symbols: '*' }
        @counter-style e { system: extends decimal; pad: 61 '0' }
        li { list-style-position: inside }";
    let html = "<ol style='list-style-type: a' start=-1><li>a<li>b</ol><ol style='list-style-type: d' start=60><li>c<li>d</ol>\
        <ol style='list-style-type: e'><li>e</ol>";
    let stars = format!("{}. c", "*".repeat(60));
    let page = format!("<!doctype html><style>{own} ol {{ margin: 0 }}</style>{html}");
    let rows: Vec<_> = lines(&page, 80)
        .into_iter()
        .map(|row| row.trim().to_owned())
        .collect();
    assert_eq!(rows, ["(_1) a", "___0 b", &stars, "61. d", "1. e"]);

    let own = "@counter-style thumb { system: cyclic; symbols: '+' '-'; suffix: ' ' }
        @counter-style part { system: extends upper-roman; prefix: 'Part '; suffix: ': '; range: 1 2; fallback: low }
        @counter-style low { system: fixed 3; symbols: x y; fallback: low }
        @counter-style loop { system: extends loop2 } @counter-style loop2 { system: extends loop }";
    let html = "<ol><li>a<li>b<li>c<li>d<li>e</ol>";
    let list = |kind: &str| rows_of(&format!("{own} ol {{ list-style: {kind} inside }}"), html);
    assert_eq!(list("thumb"), ["+ a", "- b", "+ c", "- d", "+ e"]);
    assert_eq!(
        list("part"),
        [
            "Part I: a",
            "Part II: b",
            "Part x: c",
            "Part y: d",
            "Part 5: e"
        ]
    );
    assert_eq!(list("loop")[1], "2. b");
    assert_eq!(list("unheard-of")[1], "2. b");
    assert_eq!(
        list("symbols('*' '°')"),
        ["* a", "° b", "** c", "°° d", "*** e"]
    );
}

#[test]
fn quotations_have_marks() {
    check("", "<p>He: <q>one <q>two</q></q>.", &["He: “one ‘two’”."]);
    // They are the ones of the text around the quotation.
    check("", "<p lang=de><q>eins <q>zwei</q></q>", &["„eins ‚zwei‘“"]);
    check("", "<p lang=fr><q lang=en>one</q>", &["«one»"]);
    check(
        "q { quotes: '<' '>' '(' ')' }",
        "<p><q>a <q>b <q>c</q></q></q>",
        &["<a (b (c))>"],
    );
    check("q { quotes: none }", "<p><q>a</q> <q>b</q>", &["a b"]);
    // Some only close the last paragraph of a quotation. Too many at the end do nothing.
    let style =
        "p { margin: 0 } p::before { content: open-quote } p::after { content: no-close-quote }
        .end::after { content: close-quote close-quote }";
    check(style, "<p>a<p class=end>b<p>c", &["“a", "“b”", "“c"]);
    let style = "p { margin: 0 } p::before { content: no-open-quote }";
    check(style, "<p>a <q>b</q>", &["a ‘b’"]);
}

#[test]
fn inserted_texts_keep_their_distance() {
    let margin =
        "h2 { counter-increment: h } h2::before { content: counter(h); margin-right: 8px }";
    check(margin, "<h2>Title</h2>", &["1 Title"]);
    check(margin, "<h2><b>Title</b></h2>", &["1 Title"]);
    let boxed = "b::before { content: '1'; margin-right: 8px; display: inline-block }";
    check(boxed, "<p><b>Title</b>", &["1 Title"]);
    check(
        "a::after { content: ''; padding-right: 16px }",
        "<p><a>one</a>.",
        &["one."],
    );
    check(
        "a::after { content: 'x'; padding: 0 8px }",
        "<p><a>one</a>two",
        &["one x two"],
    );
    check(
        "a::before { content: 'x'; margin-left: 16px }",
        "<p>one<a>two</a>",
        &["one  xtwo"],
    );
    // The number of a link back is raised in most encyclopedias. It stays in its row here.
    let style =
        "a::before { content: counter(x, lower-alpha); counter-increment: x; vertical-align: 12px }
        a::after { content: '!'; vertical-align: 6px }";
    check(
        style,
        "<p>one <a></a> two<br>three",
        &["one a! two", "three"],
    );
}

fn set(doc: &mut BaseDocument, selector: &str, name: &str, value: &str) {
    let element = doc.query_selector(selector).unwrap().unwrap();
    let name = QualName::new(None, ns!(), name.into());
    doc.mutate().set_attribute(element, name, value);
}

fn text_of(doc: &BaseDocument) -> String {
    let ground = crate::paint::Ground::white(40, true);
    let none = Default::default();
    crate::paint::paint(doc, &none, None, &Default::default(), ground)
        .grid
        .to_text()
}

#[test]
fn numbers_follow_changes_further_up() {
    let html = "<!doctype html><style>p { margin: 0 } .n { counter-increment: n } .q::before { content: open-quote }
        .n::before { content: counter(n) ' ' } #last::before { content: counter(n) ' ' open-quote }</style>
        <body style='counter-reset: n'><p id=a class=n>a<div><p id=b class=n>b</div><p id=last>last
        <ol id=list style='margin: 0'><li id=one>one<li>two</ol>";
    let mut doc = page::parse_still(
        &html.to_owned().into(),
        page::viewport(40, 40),
        None,
        None,
        "",
    );
    let mut shown = |change: &dyn Fn(&mut BaseDocument)| {
        change(&mut doc);
        doc.resolve_at_time_origin();
        let text = text_of(&doc);
        let rows = text.lines().map(str::trim).filter(|row| !row.is_empty());
        rows.collect::<Vec<_>>().join(", ")
    };
    assert_eq!(shown(&|_| {}), "1 a, 2 b, 2 “last, 1. one, 2. two");
    assert_eq!(
        shown(&|doc| set(doc, "#a", "class", "")),
        "a, 1 b, 1 “last, 1. one, 2. two"
    );
    assert_eq!(
        shown(&|doc| set(doc, "#a", "class", "q")),
        "“a, 1 b, 1 ‘last, 1. one, 2. two"
    );
    assert_eq!(
        shown(&|doc| set(doc, "body", "lang", "de")),
        "„a, 1 b, 1 ‚last, 1. one, 2. two"
    );
    assert_eq!(
        shown(&|doc| set(doc, "#b", "style", "display: none")),
        "„a, 0 ‚last, 1. one, 2. two"
    );
    assert_eq!(
        shown(&|doc| set(doc, "body", "style", "counter-reset: n 7")),
        "„a, 7 ‚last, 1. one, 2. two"
    );
    assert_eq!(
        shown(&|doc| set(doc, "#list", "start", "3")),
        "„a, 7 ‚last, 3. one, 4. two"
    );
    assert_eq!(
        shown(&|doc| set(doc, "#one", "value", "8")),
        "„a, 7 ‚last, 8. one, 9. two"
    );
    assert_eq!(
        shown(&|doc| set(doc, "#list", "type", "a")),
        "„a, 7 ‚last, h. one, i. two"
    );
    let remove = |doc: &mut BaseDocument| {
        let one = doc.query_selector("#one").unwrap().unwrap();
        doc.mutate().remove_and_drop_node(one);
    };
    assert_eq!(shown(&remove), "„a, 7 ‚last, c. two");
    let quotes = |doc: &mut BaseDocument| {
        let body = doc.query_selector("body").unwrap().unwrap();
        doc.mutate().set_style_property(body, "quotes", "'<' '>'");
    };
    assert_eq!(shown(&quotes), "<a, 7 <last, c. two");
}

#[test]
fn components_are_counted_as_they_look() {
    let html = "<!doctype html><style>b { counter-increment: n } b::before { content: counter(n) }</style>
        <body style='counter-reset: n'><x-a><template shadowrootmode=open><slot name=s></slot> <slot></slot></template>
        <b>x</b><b slot=s>y</b></x-a> <b>z</b>";
    assert_eq!(lines(html, 40)[0].trim(), "1y 2x 3z");

    // A change before a component reaches what is in its slots.
    let html = "<!doctype html><style>b { counter-increment: n } b::before { content: counter(n) }</style>
        <body style='counter-reset: n'><b id=first></b><x-a><template shadowrootmode=open><p><slot></slot></p></template>
        <i><b>x</b></i></x-a>";
    let mut doc = page::parse_still(
        &html.to_owned().into(),
        page::viewport(40, 40),
        None,
        None,
        "",
    );
    doc.resolve_at_time_origin();
    assert!(text_of(&doc).contains("2x"));
    set(&mut doc, "#first", "style", "display: none");
    doc.resolve_at_time_origin();
    assert!(text_of(&doc).contains("1x"));
}
