//! Texts all have the same size here, except for those that pages hide by giving them none.

use super::*;

/// The rows of a page without margins, without spaces at their ends.
fn rows(html: &str) -> Vec<String> {
    let html = format!("<style>body, p, ul, h1 {{ margin: 0; padding: 0 }}</style>{html}");
    let text = render(&html, 40).to_text();
    text.lines().map(|row| row.trim_end().to_owned()).collect()
}

#[test]
fn texts_without_a_size_are_hidden() {
    for style in [
        "font-size: 0",
        "font: 0/0 a",
        "font-size: 1px",
        "font-size: 0 !important",
        "font-size: calc(1em - 1em)",
        "font-size: 0; zoom: 2",
        "--size: 0px; font-size: var(--size)",
    ] {
        let html = format!("<p>one <b style='{style}'>gone</b>two");
        assert_eq!(rows(&html), ["one two"], "{style}");
        // It takes no room either.
        let html = format!("<p>one<p style='{style}'>gone<p>two");
        assert_eq!(rows(&html), ["one", "two"], "{style}");
    }
    for style in ["font-size: 2px", "font-size: 200px", "font-size: smaller"] {
        let html = format!("<p>one <b style='{style}'>there</b>two");
        assert_eq!(rows(&html), ["one theretwo"], "{style}");
    }
}

#[test]
fn sizes_depend_on_those_around() {
    let inside = |outer: &str, inner: &str| {
        rows(&format!(
            "<p style='font-size: {outer}'>one <b style='font-size: {inner}'>two</b>"
        ))
        .concat()
    };
    assert_eq!(inside("0", "2em"), "");
    assert_eq!(inside("0", "150%"), "");
    assert_eq!(inside("0", "larger"), "");
    assert_eq!(inside("0", "inherit"), "");
    assert_eq!(inside("0", "medium"), "two");
    assert_eq!(inside("0", "1rem"), "two");
    assert_eq!(inside("0", "14px"), "two");
    // What counts is the size that the page wants, and not the one here.
    assert_eq!(inside("200px", ".08em"), "one two");
    assert_eq!(inside("20px", ".08em"), "one");
    assert_eq!(inside("1px", "16em"), "two");
    // The size on the root is one of these, too.
    let html = "<style>html { font-size: 10px } b { font-size: .1rem }</style><p>one <b>two</b>";
    assert_eq!(rows(html), ["one"]);
    let html = "<style>html { font-size: 0 } p { font-size: 9px }</style><p>one</p>two";
    assert_eq!(rows(html), ["one"]);
}

#[test]
fn only_the_size_of_the_text_can_be_none() {
    // Sizes from a word depend on the kind of font as well.
    for style in [
        "font-size: x-large; font-family: monospace",
        "font-family: monospace",
        "font-size: xx-small",
    ] {
        let html = format!("<p><b style='{style}'>seven c</b>end");
        assert_eq!(rows(&html), ["seven cend"], "{style}");
    }
    // Boxes are made for the text as it is here.
    let html = "<style>.in { margin-left: 2em; line-height: 5 }</style><p class=in>a<h1 class=in>b</h1>
        <p class=in style='font-size: 80px'>c<p class=in style='font-size: 0'><b style='font-size: 9px'>d";
    assert_eq!(rows(html), ["    a", "    b", "    c", "d"]);
    let html = "<p style='font-size: 80px; text-indent: 1lh'>a";
    assert_eq!(rows(html), ["  a"]);
}

#[test]
fn letters_stay_as_large_when_a_page_is_zoomed() {
    for zoom in ["2", "1.5", ".5", "150%"] {
        let html = format!(
            "<style>html {{ font-size: 40px }} body {{ zoom: {zoom} }}</style>one <b>two</b>
            <b style='font-size: 0'>gone</b><b style='zoom: 3; font-size: 14px'>three</b>"
        );
        assert_eq!(rows(&html), ["one two three"], "{zoom}");
    }
    // The page has the size that it wants.
    let html = "<div style='zoom: 2'><p style='width: 32px; margin-left: 16px'>one two three</div>";
    assert_eq!(rows(html), ["    one two", "    three"]);
}

#[test]
fn space_between_boxes_can_be_removed() {
    let list = |style: &str| {
        let item = "<li style='display: inline-block; width: 25%; font-size: 14px'>item</li>\n";
        rows(&format!("<ul style='{style}'>{}</ul>", item.repeat(4)))
    };
    assert_eq!(list("font-size: 0"), ["item      item      item      item"]);
    assert_eq!(list("").len(), 2);
}

/// A box whose text has no size.
fn instead(tag: &str, style: &str, text: &str) -> String {
    format!(
        "<{tag} style='display: inline-block; font-size: 0; width: 48px; height: 16px; {style}'>{text}</{tag}>"
    )
}

#[test]
fn texts_can_stand_for_a_picture() {
    let picture = "background: url(stars.png)";
    for style in [
        picture,
        "background: linear-gradient(red, blue)",
        "mask: url(stars.svg); background: gold",
    ] {
        let html = format!("<p>Rated {} by all", instead("i", style, "4 of 5"));
        assert_eq!(rows(&html), ["Rated 4 of 5 by all"], "{style}");
    }
    let html = "<style>i::before { content: '\u{e001}'; font-size: 16px }</style><p>Rated ";
    assert_eq!(
        rows(&format!("{html}{} by all", instead("i", "", "4 of 5"))),
        ["Rated 4 of 5 by all"]
    );
    let html = "<style>i::after { content: ''; background: url(stars.png) }</style><p>Rated ";
    assert_eq!(
        rows(&format!("{html}{} by all", instead("i", "", "4 of 5"))),
        ["Rated 4 of 5 by all"]
    );
    // Without one, there is nothing that the text could be about.
    let rated =
        |style: &str, text: &str| rows(&format!("<p>Rated {} by all", instead("i", style, text)));
    assert_eq!(rated("", "4 of 5"), ["Rated        by all"]);
    assert_eq!(rated("background: gold", "4 of 5"), ["Rated        by all"]);
    // Names that are not a text say what to do with something, or belong to another one.
    assert_eq!(
        rated(picture, " <b title=stars></b>"),
        ["Rated        by all"]
    );
    assert_eq!(
        rated(picture, " <b style='font-size: 9px'>five</b> out"),
        ["Rated five   by all"]
    );
    // Pages can also begin such a text far away from its box.
    let away = "font-size: 9px; text-indent: -99px; overflow: hidden";
    assert_eq!(rated(away, "4 of 5"), ["Rated        by all"]);
    assert_eq!(
        rated(&format!("{picture}; {away}"), "4 of 5"),
        ["Rated 4 of 5 by all"]
    );
}

#[test]
fn boxes_without_a_text_are_level_with_the_text_beside_them() {
    let level = |tag: &str, style: &str| {
        let style = format!("background: url(a.png); height: 48px; {style}");
        let rows = rows(&format!("<p>one {} two", instead(tag, &style, "Name")));
        let row = |word: &str| rows.iter().position(|row| row.contains(word)).unwrap() as i64;
        assert_eq!(row("one"), row("two"));
        row("Name") - row("one")
    };
    assert_eq!(level("a", ""), 0);
    assert_eq!(level("ins", ""), 0);
    assert_eq!(level("ins", "vertical-align: top"), 1);
    // The text in this one is level with the others itself.
    let last = "<b style='font-size: 14px'>first<br>second<br>last</b>";
    let html = format!(
        "<p>one {} two",
        instead("ins", "height: auto; font-size: 14px", last)
    );
    assert_eq!(rows(&html), ["    first", "    second", "one last   two"]);
}

#[test]
fn pictures_are_level_with_the_text_around_those_without_a_size() {
    let boxes = [
        "<b style='font-size: 0'>PICTURE</b>",
        "<b style='font-size: 0'><i>PICTURE</i></b>",
        "<b style='font-size: 0; display: inline-block'>PICTURE</b>",
    ];
    for height in [8, 16, 24, 30, 44, 64] {
        let picture =
            format!("<svg width=48 height={height} style='vertical-align: middle'></svg>");
        let around = |around: &str| {
            let html = format!("<p>one {around} two<p>end").replace("PICTURE", &picture);
            rows(&html)
        };
        for html in boxes {
            assert_eq!(around(html), around("PICTURE"), "{height}: {html}");
        }
    }
    let html = "<p style='font-size: 0'><svg width=48 height=16></svg><p>end";
    assert_eq!(rows(html), ["", "end"]);
}

#[test]
fn pictures_are_level_with_other_boxes() {
    let boxes = "<svg width=48 height=16></svg>
        <b style='font-size: 14px; display: inline-block'>text</b>";
    let html = format!("<p style='font-size: 0'>{boxes}<p>end");
    assert_eq!(rows(&html), ["      text", "end"]);
    let style = "font-size: 0; display: inline-block; vertical-align: middle";
    let html = format!("<p>one <b style='{style}'>{boxes}</b> two<p>end");
    assert_eq!(rows(&html), ["one       text two", "end"]);
}

#[test]
fn fields_have_a_size_of_their_own() {
    for (field, text) in [
        ("<input value=typed>", "typed"),
        ("<button>Go</button>", "Go"),
        ("<textarea>text</textarea>", "text"),
        ("<select><option>one</select>", "one ▾"),
    ] {
        let html = format!("<p style='font-size: 0'>gone {field}<p>end");
        assert_eq!(rows(&html).concat().trim(), format!("{text}end"));
    }
}

#[test]
fn words_stay_apart_by_small_spaces() {
    let show = |start: usize, gap: usize, html: &str| {
        let html = format!("<div style='margin-left: {start}px; white-space: nowrap'>{html}</div>");
        let html = html.replace("GAP", &format!("{gap}px"));
        rows(&html).join("").trim().to_owned()
    };
    let label =
        "<div style='display: inline-block; margin-right: GAP'>Oslo</div><b>New year</b>. <i>x</i>";
    let inside = "<div style='display: inline-block; padding: 0 GAP'><p style='margin: 0'>Oslo</p></div><b>New year</b>. <i>x</i>";
    let flex = "<div style='display: flex; gap: GAP'><b>Oslo</b><i>New</i><b>year</b></div>";
    for start in 0..8 {
        for gap in 2..8 {
            let place = format!("{start} {gap}");
            assert_eq!(show(start, gap, label), "Oslo New year. x", "{place}");
            assert_eq!(show(start, gap, inside), "Oslo New year. x", "{place}");
            assert_eq!(show(start, gap, flex), "Oslo New year", "{place}");
        }
        // These belong together.
        assert_eq!(show(start, 0, label), "OsloNew year. x");
        assert_eq!(show(start, 0, flex), "OsloNewyear");
    }
    // No letter gets lost, even if there are too many of them to move all.
    let many = "<div style='display: flex; gap: 4px'>".to_owned() + &"<b>ab</b>".repeat(12);
    for start in 0..8 {
        assert_eq!(show(start, 4, &many).replace(' ', ""), "ab".repeat(12));
    }
    // The last letter can still be seen if the page cuts off what is beside the box.
    let cut = "<div style='display: flex; gap: 3px; width: 75px; overflow: hidden'><b>Oslo</b><i>Paris</i></div>";
    assert_eq!(show(0, 3, cut), "Oslo Paris");
}

#[test]
fn pictures_shrink_with_their_box() {
    // The text is as far to the right as the picture is wide.
    let col = |html: &str| {
        let html = format!("<style>img {{ max-width: 100% }}</style>{html}");
        let html = html.replace("IMG", "<img width=872 height=40 src=data:,>");
        rows(&html).iter().find_map(|row| row.find("text")).unwrap()
    };
    let text = "<div style='flex: none; width: 104px'>text</div>";
    for show in ["block", "inline"] {
        for (around, style) in [
            ("<div>IMG</div>", "display: flex"),
            ("<div><a href=/><div>IMG</div></a></div>", "display: flex"),
            ("IMG", "display: flex"),
            (
                "<div>IMG</div>",
                "display: grid; grid-template-columns: auto 104px",
            ),
            (
                "<div>IMG</div>",
                "display: grid; grid-template-columns: 1fr 104px",
            ),
        ] {
            let html = format!(
                "<style>img {{ display: {show} }}</style><div style='width: 304px; {style}'>{around}{text}</div>"
            );
            assert_eq!(col(&html), 25, "{show} {style} {around}");
        }
    }
}
