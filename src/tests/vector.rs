//! Texts in vector pictures.

use super::*;

/// The rows of a page without scripts that only has a picture of 20 by 6 cells.
fn picture(css: &str, content: &str) -> Vec<String> {
    rows(&format!(
        "<style>svg {{ display: block }} {css}</style><svg width=160 height=96>{content}</svg>"
    ))
}

fn rows(html: &str) -> Vec<String> {
    let text = render(html, 20).to_text();
    text.trim_end().lines().map(String::from).collect()
}

/// A text whose letters are in the middle of a row.
fn text(text: &str, col: u32, row: u32, attributes: &str) -> String {
    let (x, y) = (col * 8, row * 16 + 13);
    format!("<text x={x} y={y} {attributes}>{text}</text>")
}

#[test]
fn texts_in_pictures_can_be_read() {
    let texts = [
        text("left", 0, 0, ""),
        text("middle", 10, 1, "text-anchor=middle"),
        text("right", 20, 2, "text-anchor=end"),
        format!(
            "<g transform='translate(16 48)'>{}</g>",
            text("moved", 0, 0, "")
        ),
        // Its size does not matter, as long as it could be read elsewhere.
        text("small", 0, 4, "font-size=6"),
        text("tiny", 0, 5, "font-size=3"),
    ];
    let expected = [
        "left",
        "       middle",
        "               right",
        "  moved",
        "small",
    ];
    assert_eq!(picture("", &texts.concat()), expected);

    // The same in a file.
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='160' height='96'>{}</svg>",
        "<text x='80' y='29' text-anchor='middle'>middle</text>"
    );
    let svg = svg
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace(' ', "%20");
    let html = format!("<img src=\"data:image/svg+xml,{svg}\" style='display:block'>");
    let page = load(&html, 20);
    assert_eq!(page.painting.grid.to_text().trim_end(), "\n       middle");
}

#[test]
fn the_styles_of_a_page_change_its_pictures() {
    let texts = [
        text("end", 20, 0, "class=end"),
        text("none", 0, 0, "class=none"),
        text("hidden", 0, 1, "class=hidden"),
        text("clear", 0, 2, "class=clear"),
        text("moved", 0, 0, "class=moved"),
        text("bold", 0, 4, "class=bold"),
        "<rect class=box width=160 height=16 y=80 />".to_owned(),
    ];
    let css = ":root { --ink: rgb(0, 0, 255) } .end { text-anchor: end } .none { display: none }
        .hidden { visibility: hidden } .clear { opacity: 0 } .moved { transform: translate(8px, 48px) }
        .bold { font-weight: 700; fill: rgb(255, 0, 0) } .box { fill: var(--ink) }";
    let html = format!(
        "<style>svg {{ display: block }} {css}</style><svg width=160 height=96>{}</svg>",
        texts.concat()
    );
    let grid = render(&html, 20);
    let shown = ["                 end", "", "", " moved", "bold"];
    assert_eq!(grid.to_text().trim_end().lines().collect::<Vec<_>>(), shown);
    assert_eq!(grid.background(10, 5), [0, 0, 255]);
    let ansi = grid.to_ansi();
    let bold = ansi.lines().nth(4).unwrap();
    assert!(
        bold.contains("\x1b[") && bold.contains("255;0;0"),
        "{bold:?}"
    );

    // What a page says counts more than an attribute, and less than what an element says itself.
    let sheet = "<style>.a { fill: rgb(0, 255, 0) }</style>";
    for (css, attributes, expected) in [
        ("", "fill=red", [255, 0, 0]),
        (".a { fill: blue }", "fill=red class=a", [0, 0, 255]),
        (".a { fill: blue }", "style='fill:red' class=a", [255, 0, 0]),
        (
            ".a { fill: blue !important }",
            "style='fill:red' class=a",
            [0, 0, 255],
        ),
        ("svg { fill: blue }", "", [0, 0, 255]),
        ("svg { color: blue; fill: currentColor }", "", [0, 0, 255]),
        ("", "class=a", [0; 3]),
        (sheet, "class=a", [0, 255, 0]),
    ] {
        let (css, inside) = if css == sheet { ("", sheet) } else { (css, "") };
        let html = format!(
            "<style>svg {{ display: block }} {css}</style>
            <svg width=160 height=96>{inside}<rect {attributes} width=160 height=96 /></svg>"
        );
        assert_eq!(
            render(&html, 20).background(9, 3),
            expected,
            "{css} {attributes}"
        );
    }
}

#[test]
fn what_is_over_a_text_hides_it() {
    let shown =
        |after: &str| picture("", &format!("{}{after}", text("text", 2, 1, ""))) == ["", "  text"];
    let cover = "width=160 height=96 fill=white";
    assert!(shown(""));
    assert!(!shown(&format!("<rect {cover} />")));
    assert!(shown(&format!("<rect {cover} opacity=0.2 />")));
    // This one only leaves the start of the first letter.
    assert!(!shown("<rect x=18 width=142 height=96 fill=white />"));
    assert!(shown(&format!("<rect {cover} visibility=hidden />")));
    assert!(shown("<rect y=48 width=160 height=48 fill=white />"));
    assert!(shown("<path d='M0 0H160V96H0Z' fill=none />"));
    let hole = "M0 0H160V96H0Z M0 8V40H100V8Z";
    assert!(shown(&format!(
        "<path d='{hole}' fill=white fill-rule=evenodd />"
    )));
    assert!(!shown("<path d='M0 0H160V96H0' fill=white />"));

    let clipped = |area: &str, other: &str| {
        picture(
            "",
            &format!(
                "<clipPath id=a {other}><rect {area} /></clipPath><g clip-path='url(#a)'>{}</g>",
                text("text", 2, 1, "")
            ),
        )
    };
    let below = "y=48 width=160 height=48";
    assert_eq!(clipped("width=160 height=48", ""), ["", "  text"]);
    assert_eq!(clipped(below, ""), [""; 0]);
    assert_eq!(
        clipped(below, "transform='translate(0 -48)'"),
        ["", "  text"]
    );
}

#[test]
fn parts_of_a_text_stay_together() {
    // Some programs give each letter a place, for another font.
    let letters = "<text x='0 7 14 20 27' y=13>apart</text>";
    assert_eq!(picture("", letters), ["apart"]);
    let colors = "<text x=0 y=13><tspan fill=red>one</tspan><tspan fill=blue> two</tspan></text>";
    assert_eq!(picture("", colors), ["one two"]);
    let lines = "<text y=13><tspan x=0>one</tspan><tspan x=0 dy=16>two</tspan></text>";
    assert_eq!(picture("", lines), ["one", "two"]);
    let columns = "<text y=13><tspan x=0>one</tspan><tspan x=80>two</tspan></text>";
    assert_eq!(picture("", columns), ["one       two"]);
}

#[test]
fn texts_can_go_anywhere() {
    let up = "<text transform='translate(12 48) rotate(-90)' text-anchor=middle>Tons</text>";
    let column = |rows: &[String]| {
        let letters = rows.iter().filter(|row| !row.is_empty());
        letters.map(|row| row.trim()).collect::<String>()
    };
    let rows = picture("", up);
    assert_eq!(column(&rows), "Tons");
    assert!(rows.len() > 3, "{rows:?}");
    let down = "<text x=16 y=16 writing-mode=vertical-rl>Tons</text>";
    assert_eq!(column(&picture("", down)), "Tons");
    let curve = "<path id=a d='M16 48Q80 30 144 48' fill=none />
        <text><textPath href='#a'>on a curve</textPath></text>";
    let rows = picture("", curve);
    let rows: Vec<_> = rows.iter().filter(|row| !row.is_empty()).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].trim(), "on a curve");
    // The last letters of this one go down.
    let arch = "<path id=a d='M16 80A64 64 0 0 1 144 80' fill=none />
        <text><textPath href='#a' startOffset=75>around an arch!</textPath></text>";
    let rows = picture("", arch);
    assert!(
        rows.iter().any(|row| row.contains("around an arch!")),
        "{rows:?}"
    );
}

#[test]
fn pictures_fit_the_place_that_they_have() {
    let svg = |attributes: &str| {
        rows(&format!(
            "<svg {attributes} style='display:block'><text x=0 y=13>left</text>
            <text x=100% y=93 text-anchor=end>right</text></svg>"
        ))
    };
    let whole = ["left", "", "", "", "", "               right"];
    assert_eq!(svg("width=160 height=96"), whole);
    assert_eq!(svg("width=100% height=96"), whole);
    let half = svg("viewBox='0 0 80 96' width=160 height=96");
    assert_eq!(half, ["     left", "", "", "", "", "          right"]);
    // The same with a stylesheet, which the library that draws it does not know.
    let sized = "<style>svg { display: block; width: 160px; height: 96px }</style>
        <svg viewBox='0 0 80 96'><text x=0 y=13>left</text>
        <text x=80 y=93 text-anchor=end>right</text></svg>";
    assert_eq!(rows(sized), half);
    let wide =
        "<svg width=100% height=32 style='display:block'><text x=80 y=13>middle</text></svg>";
    assert_eq!(rows(wide), ["          middle"]);
    let start = svg("viewBox='0 0 80 96' preserveAspectRatio=xMinYMin width=160 height=96");
    assert_eq!(start, ["left", "", "", "", "", "     right"]);
}

#[test]
fn texts_are_as_large_as_pictures_say() {
    // 80 units are 8 pixels here, and 16 units would be too small to be read.
    let shown = |css: &str, inside: &str, attributes: &str| {
        rows(&format!(
            "<style>svg {{ display: block }} {css}</style>
            <svg width=160 height=16 viewBox='0 0 1600 160'><style>{inside}</style>
            <text x=0 y=108 class=a {attributes}>text</text></svg>"
        ))
    };
    let large = "font-size: 80px";
    let sheet = format!(".a {{ {large} }}");
    assert_eq!(shown("", "", ""), [""; 0]);
    assert_eq!(shown("", "", "font-size=80"), ["text"]);
    assert_eq!(shown("", "", &format!("style='{large}'")), ["text"]);
    assert_eq!(shown(&sheet, "", ""), ["text"]);
    assert_eq!(shown("", &sheet, ""), ["text"]);
    assert_eq!(shown("", ".b { fill: red }", "font-size=80"), ["text"]);
    let root = "<svg width=160 height=16 viewBox='0 0 1600 160' font-size=80 style='display:block'>
        <text x=0 y=108>text</text></svg>";
    assert_eq!(rows(root), ["text"]);
}

#[test]
fn badges_can_be_read() {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='90' height='20'>\
        <rect width='37' height='20' fill='#555'/><rect x='37' width='53' height='20' fill='#4c1'/>\
        <g fill='#fff' text-anchor='middle' font-size='11'><text x='18.5' y='14'>build</text>\
        <text x='62.5' y='14'>passing</text></g></svg>";
    let source = svg
        .replace('#', "%23")
        .replace('<', "%3C")
        .replace('>', "%3E");
    // They get as large as their words need, wherever they are.
    for start in 0..16 {
        let html = format!(
            "<div style='height:{start}px'></div><a href=x><img src=\"data:image/svg+xml,{source}\"></a>"
        );
        let text = load(&html, 40).painting.grid.to_text();
        assert!(
            text.contains("build") && text.contains("passing"),
            "{start}: {text}"
        );
        let row = text.lines().find(|line| line.contains("build")).unwrap();
        assert!(
            !row.contains("buildpassing") && row.contains("passing"),
            "{start}: {row}"
        );
    }
    // One that has a size keeps it.
    let html =
        format!("<img src=\"data:image/svg+xml,{source}\" style='width:80px;height:16px'>end");
    let text = load(&html, 40).painting.grid.to_text();
    assert_eq!(text.trim_end(), "🬎🬎🬎passingend");
}

#[test]
fn html_in_pictures_can_be_read() {
    let label = |html: &str| {
        format!(
            "<rect width=160 height=48 fill=none /><foreignObject x=0 y=16 width=160 height=16>
            {html}</foreignObject>"
        )
    };
    let html = "<div style='text-align:center'>my <b>label</b><style>i{}</style></div>";
    assert_eq!(picture("", &label(html)), ["", "      my label"]);
    assert_eq!(picture("", &label("<p>one<p>two")), ["", "one", "two"]);
    assert_eq!(picture("", &label("<p hidden>one<p>two")), ["", "two"]);
    let long = "<foreignObject width=80 height=48><p>one two three four</p></foreignObject>";
    assert_eq!(picture("", long), ["one two", "three four"]);
    // Some have another text for programs that do not know HTML, such as those that draw.io makes.
    let new = "<foreignObject width=160 height=16><p>new</p></foreignObject>";
    let old = text("old", 0, 3, "");
    let condition = "<foreignObject requiredFeatures=Extensibility";
    let asked = new.replace("<foreignObject", condition);
    assert_eq!(
        picture("", &format!("<switch>{new}{old}</switch>")),
        ["new"]
    );
    assert_eq!(
        picture("", &format!("<switch>{asked}{old}</switch>")),
        ["", "", "", "old"]
    );
    assert_eq!(picture("", &format!("<switch>{asked}</switch>")), ["new"]);
    assert_eq!(picture("", &asked), ["new"]);
}

#[test]
fn pictures_use_symbols_from_elsewhere() {
    // The color of a row with a picture on a page that also has other pictures.
    let color = |css: &str, elsewhere: &str, content: &str| {
        let html = format!(
            "<style>svg {{ display: block }} .hidden {{ position: absolute }} {css}</style>
            <svg width=160 height=96 style='color: blue' viewBox='0 0 10 6'>{content}</svg>{elsewhere}"
        );
        render(&html, 20).background(9, 3)
    };
    let symbol = |content: &str| {
        format!("<symbol id=a viewBox='0 0 4 4' preserveAspectRatio=none>{content}</symbol>")
    };
    let drawn = symbol("<path d='M0 0H4V4H0z' fill=currentColor />");
    let styled = symbol("<path d='M0 0H4V4H0z' class=b />");
    let none = [255; 3];
    for how in ["style='display:none'", "width=0 height=0 class=hidden"] {
        let sprite =
            |content: &str| format!("<div style='color: red'><svg {how}>{content}</svg></div>");
        // The color is the one where the symbol is shown.
        for (css, content, expected) in [
            ("", "<use href='#a' />", [0, 0, 255]),
            ("", "<use xlink:href='#a' />", [0, 0, 255]),
            ("", "<use href='page#a' />", [0, 0, 255]),
            (
                "",
                "<use href='/dir/page#a' style='color: lime' />",
                [0, 255, 0],
            ),
            ("", "<use href='#b' />", none),
            // Another site's file
            ("", "<use href='https://example.org/dir/page#a' />", none),
        ] {
            assert_eq!(
                color(css, &sprite(&drawn), content),
                expected,
                "{how} {content}"
            );
        }
        let gradient = "<linearGradient id=g><stop stop-color=red /></linearGradient>";
        let shade = symbol("<path d='M0 0H4V4H0z' fill='url(#g)' />");
        let content = "<use href='#a' />";
        assert_eq!(
            color("", &sprite(&(gradient.to_owned() + &shade)), content),
            [255, 0, 0]
        );
        let other = symbol("<use href='#c' />")
            + "<g id=c><use href='#d' /></g><path id=d d='M0 0H4V4H0z' fill=red />";
        assert_eq!(color("", &sprite(&other), content), [255, 0, 0]);
        // Some go around in circles.
        let endless = symbol("<use href='#c' />") + "<g id=c><use href='#a' /></g>";
        assert_eq!(color("", &sprite(&endless), content), none);
    }
    let sprite = format!("<svg width=0 height=0 class=hidden style='color: red'>{styled}</svg>");
    let css = ".b { fill: currentColor }";
    assert_eq!(color(css, &sprite, "<use href='#a' />"), [0, 0, 255]);
    let css = ".b { fill: rgb(0, 255, 0) }";
    assert_eq!(color(css, &sprite, "<use href='#a' />"), [0, 255, 0]);
}

#[test]
fn pictures_use_symbols_in_files() {
    const SYMBOLS: &str = "200 OK\r\nContent-Type: image/svg+xml\r\n\r\n<?xml version='1.0'?>
        <svg xmlns='http://www.w3.org/2000/svg' xmlns:x='urn:other' xmlns:xlink='http://www.w3.org/1999/xlink'>
        <defs><linearGradient id='shade'><stop stop-color='red'/></linearGradient></defs>
        <symbol id='a' viewBox='0 0 4 4' x:name='first'><path d='M0 0H4V4H0z' fill='currentColor'/></symbol>
        <symbol id='b' viewBox='0 0 4 4'><path d='M0 0H4V4H0z' fill='url(#shade)'/></symbol>
        <symbol id='c' viewBox='0 0 4 4'><use xlink:href='#b'/></symbol></svg>";
    const PAGE: &str = "200 OK\r\nContent-Type: text/html\r\n\r\n<!doctype html><style>
        body { margin: 0 } svg { display: block; width: 64px; height: 64px; color: blue }</style>
        <svg><use href='/icons.svg#a' /></svg><svg><use xlink:href='icons.svg#b' /></svg>
        <svg><use href='icons.svg#c' /></svg><svg><use href='icons.svg#d' /></svg>
        <svg><use href='none.svg#a' /></svg>";
    let (server, requests) = serve_and_tell(&[("/", PAGE), ("/icons.svg", SYMBOLS)]);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let loaded = page::Loader::forgetful().load(Request::get(server), manner(40));
    let page = runtime.block_on(async {
        let mut page = loaded.await.unwrap();
        crate::finish(&mut page).await.unwrap();
        page
    });
    let grid = &page.painting.grid;
    let colors = [1, 5, 9, 13, 17].map(|row| grid.background(3, row));
    let none = [255; 3];
    assert_eq!(colors, [[0, 0, 255], [255, 0, 0], [255, 0, 0], none, none]);
    // Each file is only asked for once.
    let asked = requests
        .try_iter()
        .filter(|request| request.contains(".svg"));
    assert_eq!(asked.count(), 2);
}
