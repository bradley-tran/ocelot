//! Pictures that pages put into elements with `content`.

use blitz_traits::net::{NetHandler, NetProvider};

use super::backdrops::{SQUARES, picture};
use super::*;

fn squares() -> String {
    picture("width='64' height='64'", SQUARES)
}

/// One that has no size, only a shape.
fn free() -> String {
    picture("viewBox='0 0 64 64'", SQUARES)
}

fn small() -> String {
    picture("width='16' height='16'", "<path d='M0 0h16v16h-16z'/>")
}

/// `BIG`, `FREE` and `SMALL` stand for the pictures.
fn page(html: &str) -> Page {
    let html = [("BIG", squares()), ("FREE", free()), ("SMALL", small())]
        .iter()
        .fold(html.to_owned(), |html, (name, address)| {
            html.replace(name, address)
        });
    load(&format!("<style>p {{ margin: 0 }}</style>{html}"), 40)
}

fn looks_like(grid: &Grid) -> (String, Vec<Vec<[u8; 3]>>) {
    let rows = 0..grid.height() as i64;
    (
        grid.to_text(),
        rows.map(|row| backgrounds(grid, row)).collect(),
    )
}

#[test]
fn inserted_pictures_are_like_others() {
    let cases = [
        // Before and after a text, with others, and in all kinds of boxes.
        (
            ".a::before { content: url(BIG) }",
            "<p class=a>text",
            "<p><img src=\"BIG\">text",
        ),
        (
            ".a::after { content: 'before ' url(BIG) ' af' 'ter' }",
            "<p class=a>text ",
            "<p>text before <img src=\"BIG\"> after",
        ),
        (
            ".a::before { content: url(SMALL) }",
            "<p class=a>text",
            "<p><img src=\"SMALL\">text",
        ),
        (
            ".a::before { content: url(BIG); display: flex; justify-content: end }",
            "<p class=a>text",
            "<p><span style='display: flex; justify-content: end'><img src=\"BIG\"></span>text",
        ),
        (
            ".a::before { content: url(BIG); float: right }",
            "<p class=a>text",
            "<p><img src=\"BIG\" style='float: right'>text",
        ),
        (
            ".a::before { content: url(FREE); display: inline-block; width: 48px; height: 48px }",
            "<p class=a>text",
            "<p><img src=\"FREE\" style='width: 48px; height: 48px'>text",
        ),
        (
            ".a::before { content: url(BIG); visibility: hidden }",
            "<p class=a>text",
            "<p><img src=\"BIG\" style='visibility: hidden'>text",
        ),
        // In the place of an element and of all that is in it.
        (
            ".a { content: url(BIG) }",
            "<div class=a>gone <b>gone</b><p>gone</div>text",
            "<img src=\"BIG\" style='display: block'>text",
        ),
        (
            ".a { content: url(BIG) } .a::before { content: 'gone' }",
            "<div>one <span class=a>gone<div>gone</div></span> two</div>",
            "<div>one <img src=\"BIG\"> two</div>",
        ),
        (
            ".a { content: url(BIG); display: table; width: 128px }",
            "<div class=a><p>gone</div>text",
            "<img src=\"BIG\" style='display: block; width: 128px'>text",
        ),
        (
            ".a { content: url(BIG) }",
            "<img class=a src=\"SMALL\">",
            "<img src=\"BIG\">",
        ),
        // It does not matter if the other one is missing.
        (
            ".a { content: url(BIG) }",
            "<img class=a src=gone.svg alt=gone>",
            "<img src=\"BIG\">",
        ),
        // Pages can offer several versions.
        (
            ".a::before { content: image-set(url(BIG) 2x) }",
            "<p class=a>text",
            "<p><img src=\"BIG\" width=32>text",
        ),
        // What a small one means is written there if there is room.
        (
            ".a::before { content: url(SMALL) / 'N' }",
            "<p class=a>text",
            "<p><img src=\"SMALL\" alt=N>text",
        ),
    ];
    for (style, html, expected) in cases {
        let inserted = page(&format!("<style>{style}</style>{html}<p>end"));
        let expected = page(&format!("{expected}<p>end"));
        let [(text, colors), (expected, expected_colors)] =
            [inserted, expected].map(|page| looks_like(&page.painting.grid));
        assert_eq!(text, expected, "{style}");
        assert!(colors == expected_colors, "{style}");
    }
}

#[test]
fn inserted_pictures_fit_the_window() {
    let wide = picture(
        "width='1280' height='256'",
        "<path d='M640 0h640v256h-640z' fill='#f00'/>",
    );
    let half = |col| if col < 20 { [255; 3] } else { [255, 0, 0] };
    for style in ["p::before", "p"] {
        let page = page(&format!(
            "<style>{style} {{ content: url({wide}) }}</style><p>text"
        ));
        let colors = backgrounds(&page.painting.grid, 2);
        assert_eq!(colors, (0..40).map(half).collect::<Vec<_>>(), "{style}");
        assert!(page.painting.grid.height() <= 5);
    }
}

#[test]
fn elements_stay_as_they_are_without_a_picture() {
    let text = |style: &str, html: &str| {
        let html = format!("<style>{style}</style>{html}");
        page(&html).painting.grid.to_text().trim_end().to_owned()
    };
    // These have an address that leads nowhere, or are not about a picture.
    for content in [
        "url(gone.svg)",
        "none",
        "'text'",
        "url(BIG) 'text'",
        "counter(x)",
    ] {
        let style = format!("p {{ content: {content} }}");
        assert_eq!(text(&style, "<p>words"), "words", "{content}");
    }
    assert_eq!(
        text("p::before { content: 'a ' url(gone.svg) }", "<p>words"),
        "a words"
    );
    // People can still write in fields.
    let field = page(
        "<style>textarea { content: url(BIG) }</style><textarea rows=5 cols=20>words</textarea>",
    );
    let grid = &field.painting.grid;
    assert!(grid.to_text().contains("words"));
    assert!(grid.images_in(0..grid.height()).is_empty());
}

#[test]
fn styles_can_say_what_their_texts_mean() {
    // Older browsers get the first one.
    let style = "p::before { content: 'old '; content: '\\2022  ' / 'point' } b::after { content: '!' / '' }";
    let page = page(&format!("<style>{style}</style><p>one <b>two</b>"));
    assert_eq!(page.painting.grid.to_text().trim_end(), "\u{2022} one two!");
}

#[test]
fn inserted_pictures_can_be_opened_and_clicked() {
    let page = page(
        "<style>a { content: url(BIG) } p::before { content: url(BIG) }</style>\
        <a href=/shop style='display: block'>Shop</a><p>text",
    );
    let grid = &page.painting.grid;
    assert!(grid.action_at(1, 1).is_some());
    let images = grid.images_in(0..8);
    assert_eq!(images.len(), 2);
    for image in images {
        assert_eq!(page.painting.images[image.id as usize], squares());
    }
}

/// Keeps what asks for something, so that it can get it in any order.
#[derive(Default)]
struct Waiting(std::sync::Mutex<Vec<(String, Box<dyn NetHandler>)>>);

impl NetProvider for Waiting {
    fn fetch(&self, _: usize, request: blitz_traits::net::Request, handler: Box<dyn NetHandler>) {
        let address = request.url.to_string();
        self.0.lock().unwrap().push((address, handler));
    }
}

#[test]
fn only_the_last_picture_counts() {
    let html = "<!doctype html><style>.a { content: url(https://a.test/a) } .b { content: url(https://a.test/b) }\
        .c { content: url(https://a.test/c); display: none }</style><p class=a>words<p class=c>hidden";
    let waiting = std::sync::Arc::new(Waiting::default());
    let provider = Some(waiting.clone() as std::sync::Arc<dyn NetProvider>);
    let mut doc = page::parse_still(
        &html.to_owned().into(),
        page::viewport(40, 40),
        None,
        provider,
        "",
    );
    doc.resolve_at_time_origin();
    let paragraph = doc.query_selector("p").unwrap().unwrap();
    let set_class = |doc: &mut blitz_dom::BaseDocument, name: &str| {
        let class =
            blitz_dom::QualName::new(None, blitz_dom::ns!(), blitz_dom::local_name!("class"));
        doc.mutate().set_attribute(paragraph, class, name);
        doc.resolve_at_time_origin();
    };
    set_class(&mut doc, "b");

    let asked = std::mem::take(&mut *waiting.0.lock().unwrap());
    let addresses: Vec<_> = asked.iter().map(|(address, _)| &**address).collect();
    assert_eq!(addresses, ["https://a.test/a", "https://a.test/b"]);
    // The second one is the first to arrive.
    let shown = |doc: &blitz_dom::BaseDocument| {
        let paragraph = doc.get_node(paragraph).unwrap();
        let picture = paragraph.element_data().unwrap().shown_content();
        let address = picture.map(|picture| picture.source.url.path().to_owned());
        (address, paragraph.unrounded_layout().size.height)
    };
    assert_eq!(shown(&doc), (None, 16.0));
    for ((address, handler), height) in asked.into_iter().rev().zip([48, 80]) {
        let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='32' height='{height}'/>");
        handler.bytes(address, svg.into_bytes().into());
        doc.handle_messages();
        doc.resolve_at_time_origin();
        assert_eq!(shown(&doc), (Some("/b".to_owned()), 48.0));
    }
    // Nothing has to be loaded twice.
    set_class(&mut doc, "a");
    assert_eq!(shown(&doc), (Some("/a".to_owned()), 80.0));
    assert!(waiting.0.lock().unwrap().is_empty());
}
