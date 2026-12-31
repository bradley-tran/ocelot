//! Elements that let through what is behind them.

use super::backdrops::{SQUARES, picture};
use super::*;
use crate::colors::is_readable;
use crate::grid::Rgb;

const WHITE: Rgb = [255; 3];

fn page(html: &str) -> Grid {
    render(&format!("<body style='margin: 0'>{html}"), 40)
}

/// A box of 10 columns and 3 rows in the corner of the page.
fn cover(style: &str, inside: &str) -> String {
    format!(
        "<div style=\"position: absolute; top: 0; left: 0; width: 80px; height: 48px; {style}\">\
        {inside}</div>"
    )
}

/// The colors of the first letter of a word.
#[track_caller]
fn colors_of(grid: &Grid, word: &str) -> [Rgb; 2] {
    let text = grid.to_text();
    let found = text.lines().enumerate().find_map(|(row, line)| {
        let start = line.find(word)?;
        Some((line[..start].chars().count(), row))
    });
    let (col, row) = found.unwrap_or_else(|| panic!("no {word} in {text}"));
    grid.colors(col, row)
}

#[track_caller]
fn is_near(color: Rgb, expected: Rgb) {
    let mut parts = color.iter().zip(expected);
    let is_near = parts.all(|(a, b)| a.abs_diff(b) <= 1);
    assert!(is_near, "{color:?} instead of {expected:?}");
}

#[test]
fn boxes_let_through_what_is_behind_them() {
    let text = "<p style='margin: 0; width: 160px'><a href=x>words below it</a></p>";
    let over = |style: &str| page(&format!("{text}{}", cover(style, "")));
    let grid = over("background: #000; opacity: .4");
    assert!(grid.to_text().starts_with("words below it"));
    assert_eq!(grid.background(0, 0), [153; 3]);
    assert_eq!(grid.background(9, 2), [153; 3]);
    assert_eq!(grid.background(10, 0), WHITE);
    let link = grid.action_at(0, 0);
    assert!(link.is_some() && link == grid.action_at(0, 12));
    // It hides the text if one can see more of the box than of what is behind it.
    let grid = over("background: #000; opacity: .6");
    assert_eq!(grid.to_text().lines().next(), Some("          w it"));
    assert_eq!(grid.background(0, 0), [102; 3]);
    assert_eq!(grid.action_at(0, 0), None);
    // What cannot be seen at all changes nothing.
    for style in ["background: #000; opacity: 0", "opacity: .4", "opacity: .9"] {
        let grid = over(style);
        assert!(grid.to_text().starts_with("words below it"), "{style}");
        assert_eq!(grid.colors(0, 0), page(text).colors(0, 0), "{style}");
        assert_eq!(grid.background(9, 2), WHITE, "{style}");
    }
    // Gradients do the same.
    let grid = over("background: linear-gradient(#000, #000); opacity: .4");
    assert!(grid.to_text().starts_with("words below it"));
    assert_eq!(grid.background(0, 0), [153; 3]);
    // A link that covers everything can be see-through as well.
    let html = "<p style='margin: 0'>text</p><a href=y style='position: absolute; top: 0; left: 0; \
        width: 80px; height: 48px; background: #fff; opacity: .01' aria-label=''></a>";
    assert!(page(html).to_text().starts_with("text"));
    // It is the button that does something there.
    let html = "<a href=x>text below it</a><form action=y><button style='position: absolute; top: 0; \
        left: 0; width: 80px; height: 16px; border: 0; padding: 0; background: #000; opacity: .2'></button></form>";
    let grid = page(html);
    assert!(grid.to_text().starts_with("text below it"));
    let actions = [0, 9, 10].map(|col| grid.action_at(0, col).unwrap());
    assert!(actions[0] == actions[1] && actions[1] != actions[2]);
    // What a text consists of can look like a part of a picture.
    let html = format!(
        "<p style='margin: 0'>\u{258c}\u{258c}</p>{}",
        cover("background: #000; opacity: .6", "")
    );
    let grid = page(&html);
    assert_eq!(
        (grid.to_text().trim(), grid.background(0, 0)),
        ("", [102; 3])
    );
    // Wide letters are there as a whole, or not at all.
    for left in 0..4 {
        for (width, opacity) in [(8, ".4"), (16, ".4"), (24, ".4"), (8, ".6"), (24, ".6")] {
            let html = format!(
                "<p style='margin: 0'>\u{6f22}\u{5b57}\u{6f22}</p><div style='position: absolute; top: 0; \
                left: {}px; width: {width}px; height: 16px; background: #000; opacity: {opacity}'></div>",
                left * 8
            );
            let grid = page(&html);
            assert!(grid.is_valid(), "{html}");
            let count = grid.to_text().trim().chars().filter(|c| *c != ' ').count();
            assert_eq!(count == 3, opacity == ".4", "{html}");
        }
        // Spaces hide the letter below them, so the rest of that is gone as well.
        let html = format!(
            "<p style='margin: 0'>\u{6f22}\u{5b57}\u{6f22}</p><pre style='position: absolute; top: 0; \
            left: {}px; margin: 0; opacity: .4'> </pre>",
            left * 8
        );
        let grid = page(&html);
        assert!(grid.is_valid(), "{html}");
        let count = grid.to_text().trim().chars().filter(|c| *c != ' ').count();
        assert_eq!(count, 2, "{html}");
    }
}

#[test]
fn elements_hide_their_own_parts_before_they_fade() {
    let inner = "<p style='margin: 0; height: 16px'>inside</p><i style='position: absolute; top: 0; left: 0; \
        width: 80px; height: 16px; background: #00f'></i>";
    let grid = page(&cover("background: #f00; opacity: .4", inner));
    assert_eq!(grid.to_text().trim(), "");
    is_near(grid.background(0, 0), [153, 153, 255]);
    is_near(grid.background(0, 1), [255, 153, 153]);
    // One that is in another one is as faint as both make it.
    let inner = cover("background: #000; opacity: .5", "");
    let grid = page(&cover("background: #f00; opacity: .5", &inner));
    is_near(grid.background(0, 0), [192, 128, 128]);
    is_near(grid.background(11, 0), WHITE);
    // Something can be in both of them.
    let html = format!(
        "<div style='opacity: .5'>{}<p style='margin: 64px 0 0'>word</p></div>",
        cover("background: #000; opacity: .5", "")
    );
    let grid = page(&html);
    is_near(grid.background(0, 0), [192; 3]);
    is_near(colors_of(&grid, "word")[0], [128; 3]);
}

#[test]
fn texts_fade_as_far_as_they_can_be_read() {
    let fade = |style: &str| colors_of(&page(&format!("<p style='{style}'>word")), "word");
    assert_eq!(fade("opacity: .5"), [[128; 3], WHITE]);
    assert_eq!(fade("opacity: .8"), [[51; 3], WHITE]);
    is_near(fade("opacity: .5; color: #008")[0], [128, 128, 196]);
    // The background of the element fades as well.
    let [text, under] = fade("opacity: .5; background: #003366; color: #fff");
    assert_eq!([text, under], [WHITE, [128, 153, 179]]);
    let [text, under] = fade("opacity: .8; background: #000; color: #fff");
    assert_eq!([text, under], [WHITE, [51; 3]]);
    // Many pages show something only after a script has changed this.
    for opacity in [".3", ".1", ".01"] {
        let [text, under] = fade(&format!("opacity: {opacity}"));
        assert!(text[0] > 100 && text[0] < 160, "{opacity}: {text:?}");
        assert!(is_readable(text, under));
        let [text, under] = fade(&format!(
            "opacity: {opacity}; background: #003366; color: #fff"
        ));
        assert!(is_readable(text, under), "{opacity}: {text:?} on {under:?}");
    }
    // What nobody could read before stays like that.
    let [text, under] = fade("opacity: .5; background: #336; color: #336");
    assert_eq!(text, under);
    // A text that is a bit faint does not become stronger.
    let [text, _] = fade("opacity: .9; color: #bbb");
    assert!(text[0] >= 187, "{text:?}");
}

#[test]
fn parts_of_a_line_can_be_see_through() {
    let grid = page("<p>a <span style='opacity: .5'>half <b>bold</b></span> end");
    assert_eq!(colors_of(&grid, "half")[0], [128; 3]);
    assert_eq!(colors_of(&grid, "bold")[0], [128; 3]);
    assert_eq!(colors_of(&grid, "a ")[0], [0; 3]);
    assert_eq!(colors_of(&grid, "end")[0], [0; 3]);
    let grid = page("<p><i style='opacity: .8'>one <b style='opacity: .75'>two</b></i>");
    is_near(colors_of(&grid, "one")[0], [51; 3]);
    is_near(colors_of(&grid, "two")[0], [102; 3]);
    // Only the background of the part itself fades.
    for inside in [
        "two",
        "<b>two</b>",
        "<b style='display: inline-block'>two</b>",
    ] {
        for first in ["one ", ""] {
            let html = format!(
                "<p><code style='background: #dddddd'>{first}<span style='background: #000; \
                color: #fff; opacity: .5'>{inside}</span></code>"
            );
            let [text, under] = colors_of(&page(&html), "two");
            is_near(under, [111; 3]);
            assert!(text[0] > 230, "{html}: {text:?}");
        }
    }
    let html = "<p><code style='background: #ddd'><b style='opacity: .5'>two</b></code>";
    is_near(colors_of(&page(html), "two")[0], [111; 3]);
    is_near(colors_of(&page(html), "two")[1], [221; 3]);
    // What is placed freely or is a box of its own is still in its element.
    for style in [
        "position: absolute; left: 80px",
        "display: inline-block",
        "position: relative",
        "",
    ] {
        let html = format!("<p>a <i style='opacity: .5'><b style='{style}'>word</b></i> b");
        assert_eq!(colors_of(&page(&html), "word")[0], [128; 3], "{style}");
        let html = html.replace(".5", "0");
        assert!(!page(&html).to_text().contains("word"), "{style}");
    }
    // So is what pages add with styles.
    let html = "<style>.x::before { content: 'new '; opacity: .5 } .y::before { content: 'old '; opacity: 0 } \
        </style><p class=x>text <p class=y>more";
    let grid = page(html);
    assert_eq!(colors_of(&grid, "new")[0], [128; 3]);
    assert_eq!(colors_of(&grid, "text")[0], [0; 3]);
    assert!(!grid.to_text().contains("old") && grid.to_text().contains("more"));
    let html = "<style>.x::before { content: 'new'; display: inline-block; opacity: .5 }</style>\
        <p><code class=x style='background: #ddd'>text</code>";
    is_near(colors_of(&page(html), "new")[0], [111; 3]);
    is_near(colors_of(&page(html), "new")[1], [221; 3]);
    // An element without a box cannot be see-through.
    let html = "<p>a <span style='display: contents; opacity: 0'>word <b style='display: \
        inline-block'>box</b></span>";
    let text = page(html).to_text();
    assert!(text.contains("word box"), "{text}");
}

#[test]
fn texts_beside_blocks_have_the_background_of_their_element_once() {
    for tag in ["span", "div"] {
        let html = format!(
            "<{tag} style='background: rgb(255 0 0 / .5); opacity: .5'>text<div>block</div>after</{tag}>"
        );
        let grid = page(&html);
        for word in ["text", "block", "after"] {
            let [text, under] = colors_of(&grid, word);
            is_near(under, [255, 192, 192]);
            assert!(text[0] > 100, "{text:?}");
        }
    }
    // Neither do they lose what is between them and their element.
    for style in [
        "",
        "display: inline-block",
        "position: relative",
        "float: left",
    ] {
        let html = |opacity: &str| {
            format!(
                "<div>text <i style='opacity: {opacity}'><b style='{style}'>word</b></i><p>block</p></div>"
            )
        };
        assert_eq!(
            colors_of(&page(&html(".5")), "word")[0],
            [128; 3],
            "{style}"
        );
        assert!(!page(&html("0")).to_text().contains("word"), "{style}");
        let html = html(".75").replace("<div>", "<div style='opacity: .8'>");
        is_near(colors_of(&page(&html), "word")[0], [102; 3]);
    }
}

#[test]
fn what_is_in_something_hidden_can_be_see_through() {
    for hidden in ["visibility: hidden", "mask: url(x.svg)"] {
        let html = |outer: &str, inner: &str| {
            format!(
                "<p>text <i style='opacity: {outer}'><span style='display: inline-block; {hidden}; opacity: \
                {inner}'><b style='visibility: visible'>word</b></span></i> end"
            )
        };
        for (outer, inner, shade) in [
            ("1", "1", 0),
            (".5", "1", 128),
            ("1", ".5", 128),
            (".8", ".75", 102),
        ] {
            let grid = page(&html(outer, inner));
            is_near(colors_of(&grid, "word")[0], [shade; 3]);
            assert_eq!(colors_of(&grid, "end")[0], [0; 3]);
        }
    }
}

#[test]
fn check_boxes_in_something_invisible_still_show_their_state() {
    let html = |style: &str| {
        format!(
            "<style>i {{ display: inline-block; width: 16px; height: 16px; border: 1px solid #000 }}</style>\
            <label><span style='{style}'><input type=checkbox checked></span><i></i> milk</label>"
        )
    };
    for style in ["opacity: 0", "opacity: 0; position: absolute"] {
        let text = page(&html(style)).to_text();
        assert_eq!(text.matches('\u{25a0}').count(), 1, "{style}: {text}");
    }
    // The page does not have to say which box belongs to it.
    let html = html("opacity: 0").replace("label", "div");
    let html = html.replace("checked>", "checked style='width: 16px; height: 16px'>");
    let text = page(&html).to_text();
    assert_eq!(text.matches('\u{25a0}').count(), 1, "{text}");
}

#[test]
fn pictures_let_through_what_is_behind_them() {
    let squares = picture("width='64' height='64'", SQUARES);
    let image = |style: &str| {
        format!("<img src=\"{squares}\" style='position: absolute; top: 0; left: 0; {style}'>")
    };
    let load = |html: &str| {
        load(&format!("<body style='margin: 0'>{html}"), 40)
            .painting
            .grid
    };
    let grid = load(&image("opacity: .5"));
    is_near(grid.background(0, 0), [255, 128, 128]);
    is_near(grid.background(7, 3), [255, 255, 128]);
    // A faint one does not hide the text that it is in front of.
    let text = "<p style='margin: 0; height: 64px'>word";
    let grid = load(&format!("{text}{}", image("opacity: .2")));
    assert!(grid.to_text().starts_with("word"));
    is_near(grid.colors(0, 0)[1], [255, 204, 204]);
    assert_eq!(grid.images_in(0..1).len(), 1);
    is_near(grid.background(0, 3), [204, 204, 255]);
    let grid = load(&format!("{text}{}", image("opacity: .7")));
    assert!(!grid.to_text().contains("word"));
    is_near(grid.background(0, 0), [255, 77, 77]);
    // Two pictures are mixed point by point.
    let halves = |across: &str| {
        let content =
            format!("<path d='M0 0h64v64h-64z' fill='#fff'/><path d='M0 0{across}z' fill='#000'/>");
        picture("width='64' height='64'", &content)
    };
    let left = halves("h4v64h-4");
    let top = halves("h64v5.33h-64");
    let both = |style: &str| {
        let html = format!(
            "<img src=\"{left}\" style='position: absolute; top: 0; left: 0'>\
            <img src=\"{top}\" style='position: absolute; top: 0; left: 0; {style}'>"
        );
        load(&html)
    };
    assert_eq!(both("").text_in(0, 0..1), "\u{1fb02}");
    let grid = both("opacity: .1");
    assert_eq!(grid.text_in(0, 0..1), "\u{258c}");
    let grid = both("opacity: .9");
    assert_eq!(grid.text_in(0, 0..1), "\u{1fb02}");
    assert!(grid.colors(0, 0)[0][0] < 60 && grid.colors(0, 0)[1][0] < 255);
    // One that is see-through itself also leaves the other one as it is.
    let clear = picture("width='64' height='64'", "<path d='M0 48h64v16h-64z'/>");
    let html = format!(
        "<img src=\"{left}\" style='position: absolute; top: 0; left: 0'>\
        <img src=\"{clear}\" style='position: absolute; top: 0; left: 0'>"
    );
    assert_eq!(load(&html).text_in(0, 0..1), "\u{258c}");
    let stained = picture(
        "width='64' height='64'",
        "<path d='M0 0h64v64h-64z' fill='#f00' fill-opacity='.6'/>",
    );
    let html = html.replace(&clear, &stained);
    assert_eq!(load(&html).text_in(0, 0..1), "\u{258c}");
    // Those behind an element do the same.
    let stained = picture(
        "width='64' height='64'",
        "<path d='M0 0h64v5.33h-64z' fill='#000' fill-opacity='.9'/>",
    );
    let html = format!(
        "<img src=\"{left}\" style='position: absolute; top: 0; left: 0'><div style=\"position: absolute; \
        top: 0; left: 0; width: 64px; height: 64px; background: url({stained})\"></div>"
    );
    assert_eq!(load(&html).text_in(0, 0..1), "\u{1fb15}");
}

#[test]
fn pictures_can_be_seen_behind_colors() {
    let squares = picture("width='64' height='64'", SQUARES);
    let stripes = picture(
        "width='64' height='64'",
        "<path d='M0 0h64v64h-64z' fill='#fff'/><path d='M0 0h4v64h-4zM8 0h4v64h-4z' fill='#000'/>",
    );
    let over = |style: &str, inside: &str| {
        let html = format!(
            "<body style='margin: 0'><img src=\"{stripes}\" style='display: block'>\
            <div style='position: absolute; top: 0; left: 0; width: 64px; height: 64px; {style}'>\
            {inside}</div>"
        );
        load(&html, 40).painting.grid
    };
    let color_only = |style: &str| over(style, "");
    // It does not matter how the page makes the color see-through.
    for style in [
        "background: #f00; opacity: .6",
        "background: rgb(255 0 0 / .6)",
    ] {
        let grid = color_only(style);
        assert_eq!(grid.text_in(0, 0..2), "\u{258c}\u{258c}", "{style}");
        let [dark, light] = grid.colors(0, 0);
        is_near(dark, [153, 0, 0]);
        is_near(light, [255, 102, 102]);
    }
    for style in [
        "background: #f00; opacity: .9",
        "background: rgb(255 0 0 / .9)",
    ] {
        let grid = color_only(style);
        assert_eq!(grid.text_in(0, 0..2), "  ", "{style}");
        is_near(grid.background(0, 0), [242, 13, 13]);
    }
    // Several of them can be in front of each other.
    let more = "<div style='height: 64px; background: rgb(0 0 0 / .5)'></div>";
    for style in [
        "background: #f00; opacity: .6",
        "background: rgb(255 0 0 / .6)",
    ] {
        assert_eq!(
            over(style, more).text_in(0, 0..2),
            "\u{258c}\u{258c}",
            "{style}"
        );
    }
    let html = format!(
        "<body style='margin: 0'><a href=x><img src=\"{stripes}\" style='display: block'></a>{0}{0}",
        cover("background: #f00; opacity: .6", "")
    );
    let twice = load(&html, 40).painting.grid;
    assert_eq!(twice.text_in(0, 0..2), "\u{258c}\u{258c}");
    // A faint one changes nothing about what can be done with the picture.
    let faint = html.replace(".6", ".3");
    let faint = load(&faint, 40).painting.grid;
    assert!(faint.action_at(0, 0).is_some() && twice.action_at(0, 0).is_none());
    assert_eq!(faint.images_in(0..1).len(), 1);
    // The color can be behind a text, which keeps its color.
    for inside in ["<p style='margin: 0; color: #fff'>word", "<b>word</b>"] {
        let grid = over("background: #000; opacity: .6", inside);
        let colors = colors_of(&grid, "word");
        assert!(is_readable(colors[0], colors[1]), "{colors:?}");
        assert_eq!(grid.text_in(1, 0..2), "\u{258c}\u{258c}");
    }
    for (style, color) in [
        ("background: #000; opacity: .6", [255; 3]),
        ("background: #fff; opacity: .6", [136; 3]),
        ("background: rgb(255 255 255 / .6)", [136; 3]),
    ] {
        let [r, g, b] = color;
        let text = format!("<p style='margin: 0; color: rgb({r} {g} {b})'>word");
        let [text, under] = colors_of(&over(style, &text), "word");
        assert_eq!(text, color, "{style}");
        assert!(is_readable(text, under));
    }
    // The picture can be in the same element.
    let html = format!(
        "<body style='margin: 0'><div style=\"opacity: .5; background: url({squares}); width: 64px; \
        height: 64px; color: #fff\">together"
    );
    let grid = load(&html, 40).painting.grid;
    for col in 0..8 {
        let [text, under] = grid.colors(col, 0);
        assert_eq!(text, WHITE);
        assert!(is_readable(text, under), "{under:?}");
    }
    // Names have room on it.
    let name =
        "<a href=x aria-label='Zoom in' style='display: block; width: 64px; height: 48px'></a>";
    for style in [
        "background: #000; opacity: .6",
        "background: rgb(0 0 0 / .6)",
    ] {
        let grid = over(style, name);
        assert!(grid.to_text().contains("Zoom in"), "{}", grid.to_text());
        let [text, under] = colors_of(&grid, "Zoom");
        assert!(is_readable(text, under));
    }
    assert!(!over("", name).to_text().contains("Zoom in"));
}

#[test]
fn faint_things_with_words_hide_the_words_behind_them() {
    let text = "<p style='margin: 0'>first row<br>second row<br>third row</p>";
    let busy = "<p style='margin: 0; padding: 16px 0'>Busy</p>";
    let grid = page(&format!(
        "{text}{}",
        cover("background: #fff; opacity: .5", busy)
    ));
    let text = grid.to_text();
    let rows: Vec<_> = text.lines().take(3).collect();
    assert_eq!(rows, ["first row", "Busy", "third row"]);
    // Spaces are no words.
    let grid = page(&format!(
        "<p style='margin: 0'>first row</p>{}",
        cover(
            "background: #fff; opacity: .5",
            "<pre style='margin: 0'>   </pre>"
        )
    ));
    assert!(grid.to_text().contains("row"), "{}", grid.to_text());
}

#[test]
fn names_of_faint_icons_are_faint() {
    let html = |opacity: &str| {
        format!(
            "<a href=x aria-label='Next page' style='display: block; width: 80px; height: 32px; \
            color: #000; opacity: {opacity}'></a>"
        )
    };
    assert_eq!(colors_of(&page(&html("1")), "Next")[0], [0; 3]);
    assert_eq!(colors_of(&page(&html(".5")), "Next")[0], [128; 3]);
    let [text, under] = colors_of(&page(&html(".1")), "Next");
    assert!(is_readable(text, under) && text[0] > 100);
    // It does not matter what has been drawn before.
    let grid = page(&format!(
        "<p style='opacity: .5'>faint</p><div style='position: relative'>{}</div>",
        html("1")
    ));
    assert_eq!(colors_of(&grid, "Next")[0], [0; 3]);
    // A small picture gives way to the name, and leaves the color that would be there without it.
    let circle = picture(
        "width='96' height='48'",
        "<circle cx='48' cy='24' r='20' fill='#00f'/>",
    );
    let html = format!(
        "<body style='margin: 0'><div style='opacity: .5; background: #f00; width: 96px'><a href=x \
        aria-label='Next page' style=\"display: block; height: 48px; background: url({circle})\"></a></div>"
    );
    let grid = load(&html, 40).painting.grid;
    assert!(grid.to_text().contains("Next page"), "{}", grid.to_text());
    for (col, row) in (0..3).flat_map(|row| (0..12).map(move |col| (col, row))) {
        is_near(grid.background(col, row), [255, 128, 128]);
    }
}

#[test]
fn videos_in_faint_elements_say_what_they_are() {
    let html = "<div style='opacity: .6'><video width=160 height=80 src=a.mp4></video></div>";
    let text = page(html).to_text();
    assert!(text.contains("Video"), "{text}");
    // Nothing that is behind them gets in the way.
    let behind =
        "<div style='position: absolute; top: 0'>".to_owned() + &"what is below<br>".repeat(5);
    let html = html.replace(".6", ".4; position: relative");
    let grid = page(&format!("{behind}</div>{html}"));
    assert!(
        grid.to_text().contains("\u{25b6} Video"),
        "{}",
        grid.to_text()
    );
}

#[test]
fn what_is_shrunk_to_nothing_is_not_shown() {
    let shows = |style: &str| {
        page(&format!("<p style='{style}'>word</p>text"))
            .to_text()
            .contains("word")
    };
    for style in [
        "transform: scale(0)",
        "transform: translateX(8px) scaleY(0)",
        "transform: matrix(0, 0, 0, 0, 0, 0)",
        "scale: 0",
        "display: inline-block; transform: scale(0)",
    ] {
        assert!(!shows(style), "{style}");
    }
    for style in [
        "transform: scale(.5)",
        "transform: none",
        "scale: 1",
        "display: inline; transform: scale(0)",
    ] {
        assert!(shows(style), "{style}");
    }
}
