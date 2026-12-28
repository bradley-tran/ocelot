//! Text can be read even if its color was chosen for something that is not shown.

use super::*;

const CLIP: &str = "-webkit-background-clip: text; color: transparent";

fn short([r, g, b]: [u8; 3]) -> String {
    format!("{r:02x}{g:02x}{b:02x}")
}

/// The colors of a word on a page, such as "000000 on ffffff".
#[track_caller]
fn colors(grid: &Grid, word: &str) -> String {
    let rows = (0..grid.height()).map(|row| grid.text_in(row, 0..grid.cols));
    let place = rows.enumerate().find_map(|(row, text)| {
        let start = text.find(word)?;
        Some((text[..start].chars().count(), row))
    });
    let (col, row) = place.unwrap_or_else(|| panic!("{word:?} in {}", grid.to_text()));
    let looks = (col..col + word.len()).map(|col| grid.colors(col, row));
    let looks: Vec<_> = looks
        .map(|[text, under]| format!("{} on {}", short(text), short(under)))
        .collect();
    assert!(looks.iter().all(|look| *look == looks[0]), "{looks:?}");
    looks[0].clone()
}

/// The same for one page.
#[track_caller]
fn color(html: &str, word: &str) -> String {
    colors(&render(html, 40), word)
}

#[test]
fn texts_on_missing_pictures_can_be_read() {
    let clear = "linear-gradient(transparent, transparent), url(x.png)";
    for picture in ["url(x.png)", "none, url(x.png)", clear] {
        let style = format!("background-image: {picture}; color: #fff");
        for html in [
            format!("<div style='{style}'>word</div>"),
            format!("<div style='{style}'><p>a <b>word</b></p></div>"),
            format!("<p>a <a style='{style}'>word</a></p>"),
            format!("<p>a <a style='{style}'>one <b><i>word</i></b></a></p>"),
            format!(
                "<p>a <a style='{style}'>one <s style='display: inline-block'>word</s></a></p>"
            ),
            format!("<body style='{style}'>word"),
            format!("<html style='{style}'>word"),
            format!("<style>p::before {{ content: 'word'; {style} }}</style><p>a"),
            // The picture can be in a box of its own.
            format!(
                "<div style='position: relative; color: #fff'>\
                <div style='position: absolute; inset: 0; {style}'></div>\
                <p style='position: relative'>word</p></div>"
            ),
        ] {
            assert_eq!(color(&html, "word"), "000000 on ffffff", "{html}");
        }
        // The color behind the picture is there, and texts that can be read keep theirs.
        let html = |under, text| {
            format!("<p style='background: {picture} {under}; color: {text}'>word</p>")
        };
        assert_eq!(color(&html("#123", "#fff"), "word"), "ffffff on 112233");
        assert_eq!(color(&html("#123", "#111"), "word"), "ffffff on 112233");
        assert_eq!(color(&html("#eee", "#fff"), "word"), "000000 on eeeeee");
        assert_eq!(color(&html("#fff", "#c00"), "word"), "cc0000 on ffffff");
    }
}

#[test]
fn gradients_can_be_all_that_is_shown_of_a_picture() {
    // They make a picture darker for the text on it.
    let html = |alpha: &str, text: &str| {
        format!(
            "<p style='background: linear-gradient(rgb(0 0 0 / {alpha}), rgb(0 0 0 / {alpha})), \
            url(x.png); color: {text}'>word</p>"
        )
    };
    assert_eq!(color(&html(".5", "#fff"), "word"), "ffffff on 808080");
    assert_eq!(color(&html(".1", "#fff"), "word"), "000000 on e6e6e6");
    assert_eq!(color(&html(".8", "#000"), "word"), "ffffff on 333333");
    // Nothing is missing behind a solid one.
    let solid = |text: &str| {
        format!(
            "<p style='background: linear-gradient(#e00, #e00), url(x.png); color: {text}'>word</p>"
        )
    };
    assert_eq!(color(&solid("#c99"), "word"), "cc9999 on ee0000");
    assert_eq!(color(&solid("#e00"), "word"), "000000 on ee0000");
    let hidden = "<p style='background: linear-gradient(red, red); color: transparent'>word</p>";
    assert_eq!(color(hidden, "word"), "ff0000 on ff0000");
}

#[test]
fn pictures_of_pages_can_be_missing() {
    let over =
        "<p style='position: absolute; top: 16px; left: 24px; margin: 0; color: #fff'>word</p>";
    let size = "style='display: block; width: 160px; height: 64px'";
    let empty = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='160' \
        height='64'%3E%3C/svg%3E";
    for picture in [
        format!("<img src=x.png {size}>"),
        format!("<img src=\"{empty}\" {size}>"),
        format!("<img {size}>"),
        format!("<canvas {size}></canvas>"),
        format!("<svg {size}><circle cx=150 cy=60 r=9 /></svg>"),
    ] {
        let page = load(&format!("{picture}{over}"), 40);
        let color = colors(&page.painting.grid, "word");
        let [text, under] = [&color[..6], &color[10..]];
        assert_eq!(text, "000000", "{picture}: {color}");
        assert!(under > "bb", "{picture}: {color}");
    }
    // Videos are dark.
    for over in [over.to_owned(), over.replace("#fff", "#000")] {
        let page = load(&format!("<video {size}></video>{over}"), 40);
        assert_eq!(colors(&page.painting.grid, "word"), "ffffff on 333333");
    }
}

#[test]
fn pictures_stay_behind_their_texts() {
    let over = |style: &str| {
        let html = format!(
            "<img src=\"{}\" style='display: block; width: 160px; height: 64px'>\
            <p style='position: absolute; top: 0; left: 0; margin: 0; {style}'>word</p>",
            red_and_blue()
        );
        load(&html, 40).painting.grid
    };
    let plain = over("color: #000").background(30, 0);
    assert_eq!(plain, [255; 3]);
    for text in ["ffffff", "000000", "ff0000"] {
        let grid = over(&format!("color: #{text}"));
        let color = colors(&grid, "word");
        assert!(color.starts_with(text), "{color}");
        let [text, under] = grid.colors(0, 0);
        assert!(crate::colors::is_readable(text, under), "{color}");
    }
    // It does not matter which color the page has behind the picture.
    let html = format!(
        "<div style='background: #eee; color: #00f'><img src=\"{}\" style='display: block'>\
        <p style='margin: -64px 0 0 44px'>word</p>",
        red_and_blue()
    );
    let color = colors(&load(&html, 40).painting.grid, "word");
    assert!(color.starts_with("0000ff"), "{color}");
    // The texts of a picture have the right colors for it.
    let html = "<svg width=160 height=32 style='display: block'>\
        <rect width=160 height=32 fill='#97ca00' /><text x=8 y=13 fill=white>word</text></svg>";
    assert_eq!(
        colors(&load(html, 40).painting.grid, "word"),
        "ffffff on 97ca00"
    );
    // A hidden text says what the picture shows.
    let grid = over("color: transparent");
    assert!(!grid.to_text().contains("word"), "{}", grid.to_text());
    // But not if its letters have the colors of a gradient.
    let letters = "background: linear-gradient(red, red) text; color: transparent";
    assert!(over(letters).to_text().contains("word"));
}

#[test]
fn pages_can_hide_texts_by_their_color() {
    for html in [
        "<p style='color: #fff'>word</p>",
        "<p style='color: transparent'>word</p>",
        "<p style='background: #fff; color: #fff'>word</p>",
        "<div style='background: url(x.png)'><p style='background: #fff; color: #fff'>word</p></div>",
        "<body style='background: #fff url(x.png)'><p style='background: #fff; color: #fff'>word</p>",
        "<body style='background: url(x.png)'><p style='color: transparent'>word</p>",
        "<html style='background: url(x.png)'><p style='color: transparent'>word</p>",
        "<html style='background: #fff'><body style='background: url(x.png)'><p style='color: transparent'>word</p>",
    ] {
        assert_eq!(color(html, "word"), "ffffff on ffffff", "{html}");
    }
    let html = "<p style='background: #123; color: transparent'>word</p>";
    assert_eq!(color(html, "word"), "112233 on 112233");
    // It must not take the place of a text that is not hidden.
    let html = "<div style='background: #eee'><p style='margin: 0'>Name</p>\
        <p style='margin: -16px 8px 0; color: transparent'>Names</p></div>";
    let grid = render(html, 40);
    assert_eq!(colors(&grid, "Name"), "000000 on eeeeee");
    assert_eq!(grid.to_text().trim(), "Name");
}

#[test]
fn backgrounds_can_have_the_shape_of_texts() {
    let html = |style: &str| format!("<h1 style='{CLIP}; {style}'>own <i>word</i></h1>");
    assert_eq!(
        color(&html("background-color: #c00"), "word"),
        "cc0000 on ffffff"
    );
    let picture = "background-image: url(x.png)";
    assert_eq!(color(&html(picture), "word"), "000000 on ffffff");
    let on_card = format!("<div style='background: #123'>{}</div>", html(picture));
    assert_eq!(color(&on_card, "word"), "ffffff on 112233");
    let in_line = format!("<p>a <b style='background-color: #c00; {CLIP}'>one <i>word</i></b>");
    assert_eq!(color(&in_line, "word"), "cc0000 on ffffff");
    assert_eq!(color(&in_line, "one"), "cc0000 on ffffff");
    let own = html("background-color: #c00");
    assert_eq!(color(&own, "own"), "cc0000 on ffffff");
    // It can be in front of another text.
    let above = format!(
        "<b>10000</b>{}",
        html(&format!("{picture}; margin: -16px 0 0"))
    );
    assert_eq!(color(&above, "own"), "000000 on ffffff");
    // Browsers without this show the color.
    let filled = format!("{picture}; -webkit-text-fill-color: transparent; color: #c00");
    assert_eq!(color(&html(&filled), "word"), "cc0000 on ffffff");
    let white = format!("{picture}; -webkit-text-fill-color: transparent; color: #fff");
    assert_eq!(color(&html(&white), "word"), "000000 on ffffff");
    // Such a text can also be wider than its box.
    let narrow = format!("{picture}; width: 24px; white-space: nowrap");
    assert_eq!(color(&html(&narrow), "word"), "000000 on ffffff");
}

#[test]
fn backgrounds_in_a_line_are_behind_all_of_it() {
    let line = |inside: &str| {
        format!("<p>a <a style='background: #123; color: #fff'>one {inside} two</a> b")
    };
    for inside in [
        "<b>word</b>",
        "<b><i><u>word</u></i></b>",
        "<b style='display: inline-block'>word</b>",
        "<b style='background: url(x.png)'>word</b>",
        "<b style='display: inline-block; background: url(x.png)'>word</b>",
    ] {
        let html = line(inside);
        assert_eq!(color(&html, "word"), "ffffff on 112233", "{html}");
        assert_eq!(color(&html, "one"), "ffffff on 112233", "{html}");
    }
    let html = line("<b style='background: #c00'><i>word</i></b>");
    assert_eq!(color(&html, "word"), "ffffff on cc0000");
    let html = line("<b style='background: rgb(255 255 255 / .5)'>word</b>");
    assert_eq!(color(&html, "word"), "ffffff on 889199");
    // It ends where the element ends.
    assert_eq!(color(&line("<b>word</b>"), " b"), "000000 on ffffff");
}

#[test]
fn texts_beside_their_box_can_be_read() {
    let html = |style: &str, text: &str| {
        format!(
            "<div style='width: 40px; height: 16px; white-space: nowrap; {style}'>\
            <span>Text that is longer than its {text}</span></div>"
        )
    };
    let dark = html("background: #123; color: #fff", "box");
    assert_eq!(color(&dark, "Text"), "ffffff on 112233");
    assert_eq!(color(&dark, "box"), "000000 on ffffff");
    let picture = html("background: url(x.png); color: #fff", "box");
    assert_eq!(color(&picture, "Text"), "000000 on ffffff");
    assert_eq!(color(&picture, "box"), "000000 on ffffff");
    // Nobody was meant to read this.
    let hidden = html("background: #fff; color: #fff", "box");
    assert_eq!(color(&hidden, "box"), "ffffff on ffffff");
}

#[test]
fn names_of_icons_can_be_read_in_each_row() {
    let html = "<div style='position: absolute; top: 0; width: 80px; height: 32px; background: #123'></div>\
        <a href=x aria-label='Get it on Google' style='position: absolute; top: 16px; left: 0; \
        width: 80px; height: 32px; color: #fff'></a>";
    let grid = render(html, 10);
    assert_eq!(colors(&grid, "Get"), "ffffff on 112233");
    assert_eq!(colors(&grid, "Google"), "000000 on ffffff");
}

#[test]
fn descriptions_can_be_read() {
    let html =
        "<div style='color: #fff'><img src=x.png alt=word style='width: 160px; height: 64px'>";
    let page = load(html, 40);
    assert_eq!(&colors(&page.painting.grid, "word")[..6], "000000");
}
