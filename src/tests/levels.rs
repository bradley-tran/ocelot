//! What is in front of what.

use super::*;

/// A page with `inside` in an element with the class `x`, and some styles.
fn page(tag: &str, styles: &str, inside: &str) -> String {
    format!(
        "<style>.x {{ position: relative; display: inline-block; color: #fff }} {styles}</style>\
        <{tag} class=x>{inside}</{tag}>"
    )
}

/// The color behind a word, or nothing if the word is not shown.
fn behind(html: &str) -> Option<[u8; 3]> {
    let grid = render(html, 40);
    let rows = (0..grid.height()).map(|row| grid.text_in(row, 0..40));
    let place = rows.enumerate().find_map(|(row, text)| {
        let start = text.find("word")?;
        Some((text[..start].chars().count(), row))
    });
    place.map(|(col, row)| grid.colors(col, row)[1])
}

const COVER: &str = "content: ''; position: absolute; inset: 0; background: #123";
const DARK: Option<[u8; 3]> = Some([17, 34, 51]);

#[test]
fn texts_are_in_front_of_what_is_behind_their_box() {
    for tag in ["a", "button", "div"] {
        for context in ["isolation: isolate", "z-index: 0", "z-index: 3"] {
            let styles = format!(".x {{ {context} }} .x::before {{ {COVER}; z-index: -1 }}");
            for inside in ["word", "<b>word</b>", "<p>word</p>"] {
                let html = page(tag, &styles, inside);
                assert_eq!(behind(&html), DARK, "{html}");
            }
        }
    }
    // The background of the box itself is further back, and that of what is around it as well.
    let styles = format!(
        ".x {{ z-index: 0; background: red }} .x::before {{ {COVER}; z-index: -1 }} \
        body {{ background: blue }}"
    );
    assert_eq!(behind(&page("a", &styles, "word")), DARK);
    let picture = red_and_blue();
    let html = format!(
        "<div style='position: relative; z-index: 0'><img src=\"{picture}\" \
        style='display: block; position: absolute; z-index: -1'>word</div>"
    );
    let text = load(&html, 40).painting.grid.to_text();
    assert!(text.contains("word"), "{text}");
}

#[test]
fn placed_texts_are_in_front_of_boxes_before_them() {
    let placed = "position: relative";
    let shown = |before: &str, span: &str, inside: &str| {
        let styles = format!(".x {{ z-index: 0 }} .x i {{ {COVER}; {before} }} .x b {{ {span} }}");
        ["a", "button"].map(|tag| behind(&page(tag, &styles, inside)))
    };
    for inside in [
        "<i></i><b>word</b>",
        "<i></i><b><u>word</u></b>",
        "<i></i><u><b>word</b></u>",
    ] {
        assert_eq!(shown("", placed, inside), [DARK; 2], "{inside}");
        assert_eq!(
            shown("z-index: 1", "position: relative; z-index: 1", inside),
            [DARK; 2]
        );
        assert_eq!(
            shown("z-index: 1", "position: relative; z-index: 2", inside),
            [DARK; 2]
        );
        // The box is in front of these.
        assert_eq!(shown("", "", inside), [None; 2], "{inside}");
        assert_eq!(shown("z-index: 1", placed, inside), [None; 2], "{inside}");
    }
    for inside in ["<b>word</b><i></i>", "<u><b>word</b></u><i></i>"] {
        assert_eq!(shown("", placed, inside), [None; 2], "{inside}");
        assert_eq!(
            shown("", "position: relative; z-index: 1", inside),
            [DARK; 2]
        );
        // This one is only beside the text.
        let beside = shown("left: 200px", placed, inside);
        assert!(beside.iter().all(Option::is_some), "{inside}");
    }
    // The last one is only beside the text.
    let beside = "<i></i><b>word</b><i style='left: 200px'></i>";
    assert_eq!(shown("", placed, beside), [DARK; 2]);
    // What is around the text can have been placed as well.
    let inner = "<i></i><u style='position: relative'><b>word</b></u>";
    let front = "position: relative; z-index: 2";
    assert_eq!(shown("z-index: 1", front, inner), [DARK; 2]);
    // Another text can be there instead.
    let html = page(
        "a",
        &format!(".x i {{ {COVER} }} .x b {{ {placed} }}"),
        "<i>text</i><b>word</b>",
    );
    assert!(render(&html, 40).to_text().contains("text"));
}

#[test]
fn placed_boxes_are_in_the_order_of_the_page() {
    let free = format!(
        "<form style=\"{}\"></form>",
        COVER.replace("content: ''; ", "")
    );
    let near = "<nav style='position: relative'><b style='background: #fff'>word</b></nav>";
    let rows = |inside: &str| {
        let html =
            format!("<div style='position: relative'><div><header>{inside}</header></div></div>");
        behind(&html)
    };
    let white = Some([255; 3]);
    assert_eq!(rows(&format!("{free}{near}")), white);
    assert_eq!(rows(&format!("{near}{free}")), None);
    assert_eq!(
        rows(&format!(
            "<section>{free}</section><section>{near}</section>"
        )),
        white
    );
    assert_eq!(
        rows(&format!(
            "<section>{near}</section><section>{free}</section>"
        )),
        None
    );
    // The same goes for those that have the same `z-index`.
    let level = |html: &str| html.replace("position:", "z-index: 2; position:");
    assert_eq!(rows(&level(&format!("{free}{near}"))), white);
    assert_eq!(rows(&level(&format!("{near}{free}"))), None);
    assert_eq!(rows(&format!("{near}{}", level(&free))), None);
    assert_eq!(rows(&format!("{}{near}", level(&free))), None);
    assert_eq!(rows(&format!("{}{free}", level(near))), white);
    // A box that is in another one is where that one is.
    let inner = format!("<section style='opacity: .999'>{free}</section>");
    assert_eq!(rows(&format!("{inner}{near}")), white);
    assert_eq!(rows(&format!("{near}{inner}")), None);
    // Those in it keep their own order.
    let front = "<i style='position: absolute; inset: 0; z-index: 2; background: #fff'>word</i>";
    let inner = format!("<section style='opacity: .999'>{front}{free}</section>");
    let other = near.replace("word", "text");
    assert_eq!(
        rows(&format!(
            "{inner}<section style='padding: 32px'>{other}</section>"
        )),
        white
    );
}
