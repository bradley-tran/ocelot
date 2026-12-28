//! The pictures that pages have behind their texts, and the texts in front of them.

use super::*;
use crate::colors::is_readable;

/// The address of a picture with the given content.
pub fn picture(size: &str, content: &str) -> String {
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' {size}>{content}</svg>");
    let mut address = String::from("data:image/svg+xml,");
    for c in svg.chars() {
        match c {
            '#' | '<' | '>' | ' ' | '\'' | '(' | ')' => {
                address.push_str(&format!("%{:02x}", u32::from(c)));
            }
            _ => address.push(c),
        }
    }
    address
}

/// Four squares of 32 pixels: red and green above blue and yellow.
pub const SQUARES: &str = "<path d='M0 0h32v32h-32z' fill='#f00'/><path d='M32 0h32v32h-32z' fill='#0f0'/>\
    <path d='M0 32h32v32h-32z' fill='#00f'/><path d='M32 32h32v32h-32z' fill='#ff0'/>";

fn squares() -> String {
    picture("width='64' height='64'", SQUARES)
}

/// A page with a box of 20 columns and 6 rows that has a picture behind it.
fn boxed(style: &str, inside: &str) -> Grid {
    let html = format!(
        "<div style=\"box-sizing: border-box; width: 160px; height: 96px; background: \
        url({}); {style}\">{inside}</div>",
        squares()
    );
    load(&html, 24).painting.grid
}

/// The colors of the first cells as letters, or a question mark for one that is made of several.
fn look(grid: &Grid, cols: usize, rows: usize) -> Vec<String> {
    let color = |col, row| match grid.background(col as i64, row as i64) {
        _ if !grid.is_empty(col as i64, row as i64) => '?',
        [255, 0, 0] => 'r',
        [0, 255, 0] => 'g',
        [0, 0, 255] => 'b',
        [255, 255, 0] => 'y',
        [255, 255, 255] => '.',
        _ => '?',
    };
    (0..rows)
        .map(|row| (0..cols).map(|col| color(col, row)).collect())
        .collect()
}

#[track_caller]
fn check(style: &str, rows: [&str; 6]) {
    let expected = rows.map(|row| format!("{row:.<24}"));
    assert_eq!(look(&boxed(style, ""), 24, 6), expected, "{style}");
}

#[test]
fn pictures_are_where_the_page_wants_them() {
    let [above, below] = ["rrrrggggrrrrggggrrrr", "bbbbyyyybbbbyyyybbbb"];
    check("", [above, above, below, below, above, above]);
    check(
        "background-repeat: repeat-x",
        [above, above, below, below, "", ""],
    );
    let [above, below] = ["rrrrgggg", "bbbbyyyy"];
    let once = "background-repeat: no-repeat";
    check(once, [above, above, below, below, "", ""]);
    check(
        "background-repeat: repeat-y",
        [above, above, below, below, above, above],
    );
    let [above, below] = ["......rrrrgggg", "......bbbbyyyy"];
    check(
        &format!("{once}; background-position: center"),
        ["", above, above, below, below, ""],
    );
    let [above, below] = ["...........rrrrgggg", "...........bbbbyyyy"];
    check(
        &format!("{once}; background-position: right 8px bottom 16px"),
        ["", above, above, below, below, ""],
    );
    let [above, below] = ["rrrrgggg....rrrrgggg", "bbbbyyyy....bbbbyyyy"];
    check(
        "background-repeat: space",
        [above, above, below, below, "", ""],
    );
}

#[test]
fn pictures_have_the_size_that_the_page_wants() {
    let once = "background-repeat: no-repeat; background-size";
    let above = "rrrrrrrrrrgggggggggg";
    let below = "bbbbbbbbbbyyyyyyyyyy";
    check(
        "background-size: cover",
        [above, above, above, above, above, below],
    );
    check(
        "background-size: 100% 100%",
        [above, above, above, below, below, below],
    );
    let [above, below] = ["rrrrrrgggggg", "bbbbbbyyyyyy"];
    check(
        &format!("{once}: contain"),
        [above, above, above, below, below, below],
    );
    check(
        &format!("{once}: 60% auto"),
        [above, above, above, below, below, below],
    );
    check(
        &format!("{once}: auto 96px"),
        [above, above, above, below, below, below],
    );
    check(
        &format!("{once}: 96px 32px"),
        [above, below, "", "", "", ""],
    );
    // It becomes a bit smaller or larger so that there is a whole number of them.
    check(
        "background-repeat: round no-repeat; background-size: 96px 32px",
        [
            "rrrrrgggggrrrrrggggg",
            "bbbbbyyyyybbbbbyyyyy",
            "",
            "",
            "",
            "",
        ],
    );
    let [above, below] = ["rrrrrrrrrrgggggggggg", "bbbbbbbbbbyyyyyyyyyy"];
    check(
        "background-repeat: round no-repeat; background-size: 128px auto",
        [above, above, above, above, above, below],
    );
    let [above, below] = ["rrrrrrgggggg", "bbbbbbyyyyyy"];
    check(
        "background-repeat: no-repeat round; background-size: auto 80px",
        [above, above, above, below, below, below],
    );
}

#[test]
fn pictures_can_leave_out_the_edges_of_a_box() {
    let edges = "padding: 16px 24px; background-repeat: no-repeat";
    let [above, below] = ["...rrrrgggg", "...bbbbyyyy"];
    check(
        &format!("{edges}; background-origin: content-box"),
        ["", above, above, below, below, ""],
    );
    check(
        &format!("{edges}; background-clip: content-box"),
        ["", "...rgggg", "...byyyy", "...byyyy", "", ""],
    );
    check(
        "border: 16px solid transparent; background-repeat: no-repeat",
        [
            "",
            "..rrrrgggg",
            "..rrrrgggg",
            "..bbbbyyyy",
            "..bbbbyyyy",
            "",
        ],
    );
    // What a box cuts off belongs to it as well.
    let html = format!(
        "<div style='overflow: hidden; width: 80px; height: 32px'><div style=\"margin: -32px 0 0 -16px; \
        height: 200px; background: url({})\"></div></div>",
        squares()
    );
    let grid = load(&html, 12).painting.grid;
    assert_eq!(
        look(&grid, 12, 3),
        ["bbyyyybbbb..", "bbyyyybbbb..", "............"]
    );
}

#[test]
fn vector_pictures_can_leave_their_size_to_the_page() {
    let page = |size: &str, style: &str| {
        let html = format!(
            "<div style=\"width: 160px; height: 96px; background: url({}) no-repeat; {style}\"></div>",
            picture(size, SQUARES)
        );
        let rows = look(&load(&html, 24).painting.grid, 24, 6);
        let rows = rows.iter().map(|row| row.trim_end_matches('.').to_owned());
        rows.collect::<Vec<_>>()
    };
    let [above, below] = ["rrrrrrgggggg", "bbbbbbyyyyyy"];
    let fitted = [above, above, above, below, below, below];
    // With proportions but without a size, it is as large as possible.
    assert_eq!(page("viewBox='0 0 64 64'", ""), fitted);
    assert_eq!(page("viewBox='0 0 64 64' width='100%'", ""), fitted);
    assert_eq!(page("viewBox='0 0 64 64' width='96'", ""), fitted);
    assert_eq!(page("viewBox='0 0 64 64' height='96'", ""), fitted);
    // One that only has a height keeps that.
    let [above, below] = ["rrrrrrgggggg", "bbbbbbyyyyyy"];
    assert_eq!(
        page("height='64'", "background-size: 96px auto"),
        [above, above, below, below, "", ""]
    );
    let [above, below] = ["rrrrgggg", "bbbbyyyy"];
    assert_eq!(
        page("width='64'", "background-size: auto 96px"),
        [above, above, above, below, below, below]
    );
    // Without them, it fills the box.
    let [above, below] = ["rrrrrrrrrrgggggggggg", "bbbbbbbbbbyyyyyyyyyy"];
    let stretched = "viewBox='0 0 64 64' preserveAspectRatio='none'";
    assert_eq!(
        page(stretched, "background-size: 100% 100%"),
        [above, above, above, below, below, below]
    );
    // Its content can keep its proportions in a place with others.
    let [above, below] = ["....rrrrrrgggggg", "....bbbbbbyyyyyy"];
    assert_eq!(
        page("viewBox='0 0 64 64'", "background-size: 100% 100%"),
        [above, above, above, below, below, below]
    );
}

#[test]
fn pages_can_offer_several_versions_of_a_picture() {
    let (one, two) = (squares(), picture("width='64' height='64'", ""));
    let [above, below] = ["rrrrggggrrrrggggrrrr", "bbbbyyyybbbbyyyybbbb"];
    for set in [
        format!("image-set(url({one}) 1x, url({two}) 2x)"),
        format!("-webkit-image-set(url({two}) 2x, url({one}) 1x)"),
        format!("image-set('{two}' type('image/avif'), '{one}' type('image/png'))"),
    ] {
        check(
            &format!("background-image: {set}"),
            [above, above, below, below, above, above],
        );
    }
    // The best one can have more pixels than its place.
    let dense = format!("background: image-set(url({one}) 2x) no-repeat");
    check(&dense, ["rrgg", "bbyy", "", "", "", ""]);
    let shades = "background: image-set(linear-gradient(#00f, #00f) 1x)";
    check(shades, ["bbbbbbbbbbbbbbbbbbbb"; 6]);
}

#[test]
fn patterns_become_colors() {
    let mean = [127, 127, 63];
    for style in [
        "background-size: 16px",
        // They are small in one direction only, but repeated in both.
        "background-size: 80px 32px",
        "background-size: 16px 80px",
    ] {
        let grid = boxed(style, "");
        for (col, row) in (0..20).flat_map(|col| (0..6).map(move |row| (col, row))) {
            let color = grid.background(col, row);
            let is_near = color.iter().zip(mean).all(|(a, b)| a.abs_diff(b) <= 2);
            assert!(is_near && grid.is_empty(col, row), "{style}: {color:?}");
        }
    }
    // A strip that is only repeated beside itself is like a gradient.
    let strip = "background-size: 16px 100%; background-repeat: repeat-x";
    let grid = boxed(strip, "");
    assert_eq!(grid.background(3, 1), [128, 128, 0]);
    assert_eq!(grid.background(16, 4), [128, 128, 128]);
    // Paper and cloth do not have to disturb the text in front of them.
    let paper = |other: &str| {
        let content = format!(
            "<path d='M0 0h80v80h-80z' fill='#ddd'/><path d='M0 0h40v80h-40z' fill='{other}'/>"
        );
        let html = format!(
            "<div style=\"width: 200px; height: 96px; background: url({})\"></div>",
            picture("width='80' height='80'", &content)
        );
        let grid = load(&html, 25).painting.grid;
        [grid.background(1, 1), grid.background(8, 1)]
    };
    assert_eq!(paper("#e2e2e2"), [[224; 3], [224; 3]]);
    assert_eq!(paper("#aaa"), [[170; 3], [221; 3]]);
}

#[test]
fn texts_on_pictures_keep_their_colors() {
    for color in ["#fff", "#000", "#f00", "#00f"] {
        for text in ["word", "<b>word</b>", "<p style='margin: 0'>word</p>"] {
            let grid = boxed(&format!("color: {color}"), text);
            assert!(grid.to_text().starts_with("word"));
            let looks = [0, 1, 2, 3].map(|col| grid.colors(col, 0));
            assert!(looks.iter().all(|look| *look == looks[0]), "{looks:?}");
            let [text, under] = looks[0];
            let expected = match color {
                "#fff" => [255; 3],
                "#000" => [0; 3],
                "#f00" => [255, 0, 0],
                _ => [0, 0, 255],
            };
            assert_eq!(text, expected);
            assert!(is_readable(text, under), "{color} on {under:?}");
        }
    }
    // The rest of the picture stays as it is.
    let grid = boxed("color: #f00", "word");
    assert_eq!(grid.background(4, 0), [0, 255, 0]);
    assert_eq!(grid.background(0, 1), [255, 0, 0]);
}

#[test]
fn pictures_can_be_behind_a_whole_page() {
    let page = |style: &str, inside: &str| {
        let html = format!(
            "<style>{style} {{ background: #00f url({}) no-repeat; color: #fff }}</style>{inside}",
            squares()
        );
        load(&html, 12).painting.grid
    };
    let text = "<p style='margin: 0; height: 160px'>word</p>";
    for owner in ["body", "html"] {
        let grid = page(owner, text);
        assert_eq!(
            &look(&grid, 12, 10)[1..4],
            ["rrrrggggbbbb", "bbbbyyyybbbb", "bbbbyyyybbbb"]
        );
        assert_eq!(look(&grid, 12, 10)[9], "bbbbbbbbbbbb");
        assert_eq!(grid.colors(0, 0)[0], [255; 3], "{owner}");
        assert_eq!(grid.height(), 10);
    }
    // It belongs to the page and not to the body, wherever that starts.
    let grid = page("body { margin: 16px !important } body", text);
    assert_eq!(look(&grid, 12, 10)[0], "rrrrggggbbbb");
    // It ends where the page does, and not where something reaches out of that.
    let html = format!(
        "<style>html {{ background: url({}) 0 100% no-repeat }}</style><p style='margin: 0; height: 80px'></p>\
        <p style='position: absolute; top: 128px'>word</p>",
        squares()
    );
    let rows = look(&load(&html, 12).painting.grid, 12, 5);
    assert_eq!(rows[..2], ["............", "rrrrgggg...."]);
    assert_eq!(rows[4], "bbbbyyyy....");
    // The root element has its own.
    let both = format!(
        "<style>html {{ background: #fff }} body {{ width: 32px; background: url({}) }}</style>{text}",
        squares()
    );
    assert_eq!(
        look(&load(&both, 12).painting.grid, 12, 10)[1],
        "rrrr........"
    );
}

#[test]
fn pictures_that_stay_in_the_window_are_on_each_screen() {
    // The window has 40 rows.
    let style = |place: &str| format!("background: url({}) {place} no-repeat fixed", squares());
    let html = format!(
        "<body style=\"{}\"><p style='height: 1920px'>",
        style("0 0")
    );
    let grid = load(&html, 12).painting.grid;
    let rows = look(&grid, 12, 120);
    for (index, row) in rows.iter().enumerate() {
        let expected = match index % 40 {
            0 | 1 => "rrrrgggg....",
            2 | 3 => "bbbbyyyy....",
            _ => "............",
        };
        assert_eq!(row, expected, "{index}");
    }
    // A small area shows the part that is behind it when it is in the middle of the window.
    let html = format!(
        "<div style=\"margin: 800px 0 0 16px; width: 80px; height: 64px; {}\">",
        style("50% 50%")
    );
    let grid = load(&html, 12).painting.grid;
    let rows = look(&grid, 12, 54);
    let [above, below] = ["..rrrrgggg..", "..bbbbyyyy.."];
    assert_eq!(rows[49..54], ["............", above, above, below, below]);
}

#[test]
fn pictures_hide_what_they_cover() {
    let over = |style: &str, picture: &str| {
        let html = format!(
            "<p style='margin: 0'><a href=x>word</a></p><div style=\"position: absolute; top: 0; left: 0; \
            width: 64px; height: 64px; background: url({picture}); {style}\"></div>"
        );
        load(&html, 24).painting.grid
    };
    let grid = over("", &squares());
    assert_eq!(look(&grid, 8, 4)[0], "rrrrgggg");
    assert_eq!(grid.action_at(0, 0), None);
    // Many pages have some noise in front of everything.
    let shade = |alpha: &str| {
        let content = format!("<path d='M0 0h64v64h-64z' fill='#f00' fill-opacity='{alpha}'/>");
        picture("width='64' height='64'", &content)
    };
    let grid = over("", &shade("0.2"));
    assert!(grid.to_text().starts_with("word"));
    assert_eq!(grid.background(0, 0), [255, 204, 204]);
    assert_eq!(grid.background(5, 0), [255, 204, 204]);
    assert!(grid.action_at(0, 0).is_some());
    let grid = over("opacity: 0.2", &squares());
    assert!(grid.to_text().starts_with("word"));
    assert_eq!(grid.background(0, 0), [255, 204, 204]);
    assert_eq!(grid.background(0, 2), [204, 204, 255]);
    let grid = over("", &shade("0.8"));
    assert!(!grid.to_text().contains("word"));
    assert_eq!(grid.background(0, 0), [255, 51, 51]);
    // What cannot be seen changes nothing.
    let grid = over("", &picture("width='64' height='64'", ""));
    assert_eq!(grid.colors(0, 0)[1], [255; 3]);
    assert!(grid.action_at(0, 0).is_some());
    // The one of a text in a line can reach into the line before it.
    let html = format!(
        "<p style='margin: 0; line-height: 16px'>above<br><span style=\"padding: 16px 0; \
        background: url({})\"><b style='display: inline-block'>word</b></span>",
        squares()
    );
    let text = load(&html, 24).painting.grid.to_text();
    assert!(text.contains("above") && text.contains("word"), "{text}");
    let html = format!(
        "<p style='margin: 0; line-height: 16px'>above<br><span style=\"display: inline-block; \
        height: 48px; width: 96px; margin: -16px 0; background: url({})\"></span>",
        squares()
    );
    let grid = load(&html, 24).painting.grid;
    assert!(grid.to_text().contains("above"), "{}", grid.to_text());
    assert_ne!(grid.background(0, 0), [255; 3]);
    // One can also see what a faint one shows.
    let circle = picture(
        "width='96' height='96'",
        "<circle cx='48' cy='48' r='40' fill='#00f' fill-opacity='0.3'/>",
    );
    let grid = over("", &circle);
    assert!(look(&grid, 12, 6).concat().contains('?'));
    assert!((0..12).any(|col| !grid.is_empty(col, 1)));
}

#[test]
fn small_pictures_give_way_to_names() {
    let circle = picture(
        "viewBox='0 0 64 64'",
        "<path d='M0 0h64v64h-64z' fill='#0f0'/><circle cx='32' cy='32' r='20' fill='#00f'/>",
    );
    // The name is in the second row.
    let shows_circle = |grid: &Grid| look(grid, 12, 3)[2].contains(['b', '?']);
    let link = |height: u32, inside: &str| {
        let html = format!(
            "<a href=x aria-label=Home style=\"display: block; width: 96px; height: {height}px; \
            background: url({circle}) 0 0 / 100% 100%\">{inside}</a>"
        );
        load(&html, 24).painting.grid
    };
    let grid = link(48, "");
    assert_eq!(grid.to_text().trim(), "Home");
    assert!(!shows_circle(&grid));
    // One can see what a large one shows, and texts beside a small one are enough.
    let grid = link(64, "");
    assert!(!grid.to_text().contains("Home") && shows_circle(&grid));
    let grid = link(48, "word");
    assert!(!grid.to_text().contains("Home") && shows_circle(&grid));
    // Pages have several ways to hide the text that a picture stands for.
    for style in [
        "font-size: 0",
        "color: transparent",
        "text-indent: -9999px",
        "text-indent: 100%; white-space: nowrap; overflow: hidden",
    ] {
        let title = |tag: &str, height: u32| {
            let html = format!(
                "<{tag} style=\"display: block; margin: 0; width: 96px; height: {height}px; \
                background: url({circle}) 0 0 / 100% 100%; {style}\">Name</{tag}>"
            );
            load(&html, 24).painting.grid
        };
        let grid = title("h1", 48);
        assert_eq!(grid.to_text().trim(), "Name", "{style}");
        assert!(!shows_circle(&grid), "{style}");
        assert_eq!(title("a href=x", 48).to_text().trim(), "Name", "{style}");
        let grid = title("h1", 96);
        assert!(!grid.to_text().contains("Name"), "{style}");
        assert!(shows_circle(&grid), "{style}");
    }
    // Only the picture of the link itself is in the way of its name.
    let html = format!(
        "<div style=\"height: 48px; width: 192px; background: url({circle}) 96px 0 / 96px 48px no-repeat\">\
        <a href=x aria-label=Home style='display: block; width: 32px; height: 16px'></a></div>"
    );
    let grid = load(&html, 24).painting.grid;
    assert!(grid.to_text().starts_with("Home"), "{}", grid.to_text());
    assert!(look(&grid, 24, 3)[2][12..].contains(['b', '?']));
    // It can be a bit larger than the link.
    let html = format!(
        "<a href=x aria-label=Home style='display: block; width: 88px; height: 40px'>\
        <i style=\"display: block; width: 96px; height: 48px; background: url({circle}) 0 0 / 100% 100%\"></i></a>"
    );
    let grid = load(&html, 24).painting.grid;
    assert_eq!(grid.to_text().trim(), "Home");
    // What covers it stays.
    let html = format!(
        "<a href=x aria-label=Home style=\"display: block; width: 96px; height: 48px; \
        background: url({circle}) 0 0 / 100% 100%\"></a>\
        <div style='position: absolute; top: 0; width: 96px; height: 48px; background: #ff0'></div>"
    );
    let grid = load(&html, 24).painting.grid;
    assert_eq!(look(&grid, 12, 3)[2], "yyyyyyyyyyyy");
}

#[test]
fn hidden_texts_can_be_partly_beside_their_picture() {
    let circle = picture(
        "width='48' height='64'",
        "<circle cx='24' cy='32' r='24' fill='#00f'/>",
    );
    let title = |color: &str| {
        let html = format!(
            "<h1 style=\"margin: 0; width: 160px; height: 64px; color: {color}; \
            background: url({circle}) 32px 0 no-repeat\"><br>A long title</h1>"
        );
        load(&html, 24).painting.grid.to_text()
    };
    assert!(title("#000").contains("A long title"));
    let text = title("transparent");
    assert!(!text.contains(char::is_alphabetic), "{text}");
}

#[test]
fn toggles_have_a_mark_instead_of_a_small_picture() {
    let html = |size: u32| {
        let circle = picture(
            "viewBox='0 0 64 64'",
            "<circle cx='32' cy='32' r='32' fill='#00f'/>",
        );
        format!(
            "<button role=checkbox aria-checked=true style=\"display: block; border: 0; padding: 0; \
            width: {size}px; height: {size}px; background: url({circle})\"></button>"
        )
    };
    let text = load(&html(48), 24).painting.grid.to_text();
    assert_eq!(text.trim(), "■");
    // The text in it stays.
    let html = html(48).replace("></button>", ">On</button>");
    let text = load(&html, 24).painting.grid.to_text();
    assert!(text.contains("■") && text.contains("On"), "{text}");
}

#[test]
fn tiny_pictures_are_left_out() {
    let icon = |size: u32, content: &str| {
        let html = format!(
            "<div style=\"width: {size}px; height: {size}px; background: url({}) 0 0 / 100% 100%\"></div>",
            picture("viewBox='0 0 64 64'", content)
        );
        let grid = load(&html, 24).painting.grid;
        look(&grid, 24, 3)
            .iter()
            .any(|row| row.contains(|c| c != '.'))
    };
    let line = "<path d='M0 0h20v64h-20z' fill='#f00'/>";
    assert!(!icon(16, SQUARES));
    assert!(icon(32, SQUARES));
    assert!(!icon(32, line));
    assert!(icon(48, line));
    // The place of a picture does not make it larger, and it needs room in both directions.
    let shows = |size: &str, place: &str| {
        let html = format!(
            "<div style=\"width: 160px; height: 96px; background: url({}) {place} / {size} no-repeat\"></div>",
            picture(
                "viewBox='0 0 64 64' preserveAspectRatio='none'",
                &format!("<g fill-opacity='0.4'>{SQUARES}</g>")
            )
        );
        let grid = load(&html, 24).painting.grid;
        look(&grid, 24, 6).concat().contains(|c| c != '.')
    };
    for place in ["0 0", "100% 100%", "center"] {
        assert!(shows("48px 48px", place), "{place}");
        for size in ["16px 16px", "96px 16px", "16px 96px"] {
            assert!(!shows(size, place), "{size} {place}");
        }
    }
    // The background of a button does not have to be high.
    let html = format!(
        "<div style=\"width: 160px; height: 16px; color: #fff; background: url({})\">word</div>",
        picture(
            "width='64' height='16'",
            "<path d='M0 0h64v16h-64z' fill='#00f'/>"
        )
    );
    let grid = load(&html, 24).painting.grid;
    assert_eq!(grid.colors(0, 0), [[255; 3], [0, 0, 255]]);
    assert_eq!(look(&grid, 24, 1)[0], "????bbbbbbbbbbbbbbbb....");
    // Without them, texts can still be read, but others than those keep their color.
    for (color, expected) in [("#fff", [0; 3]), ("#bbb", [187; 3])] {
        let html = format!(
            "<div style=\"width: 160px; color: {color}; background: url({}) 0 0 / 16px 16px no-repeat\">word</div>",
            picture("viewBox='0 0 64 64'", SQUARES)
        );
        let grid = load(&html, 24).painting.grid;
        assert_eq!(grid.colors(0, 0), [expected, [255; 3]], "{color}");
    }
}

#[test]
fn names_can_be_on_a_faint_picture() {
    let content = "<path d='M0 0h200v200h-200z' fill='#333'/><circle r='90' fill='#393939'/>";
    let html = |content: &str| {
        format!(
            "<div style=\"height: 64px; background: url({}) 0 0 / 100% 100%; color: #fff\">\
            <a href=x aria-label='Long name' style='display: block; width: 16px; height: 16px'></a></div>",
            picture("viewBox='0 0 200 200' preserveAspectRatio='none'", content)
        )
    };
    let text = |content: &str| {
        let text = load(&html(content), 24).painting.grid.to_text();
        text.lines().next().unwrap_or_default().to_owned()
    };
    assert!(text(content).starts_with("Long name"));
    // The stripes beside the icon are half as wide as a cell, so all these cells look the same.
    let strong = (2..24).map(|col| {
        let (left, width) = (f64::from(col) * 200.0 / 24.0, 200.0 / 48.0);
        format!("<path d='M{left} 0h{width}v200h-{width}z' fill='#a00'/>")
    });
    assert!(!text(&strong.collect::<String>()).contains("Long name"));
}

#[test]
fn letters_can_be_filled_with_a_picture() {
    let html = format!(
        "<h1 style=\"margin: 0; width: 64px; color: transparent; background: url({}); \
        -webkit-background-clip: text\">abcdefgh</h1>",
        squares()
    );
    let grid = load(&html, 24).painting.grid;
    assert!(grid.to_text().starts_with("abcdefgh"));
    assert_eq!(grid.colors(1, 0), [[255, 0, 0], [255; 3]]);
    // Green is hard to read on white.
    let [text, under] = grid.colors(6, 0);
    assert_eq!((text[0], text[2], under), (0, 0, [255; 3]));
    assert!(text[1] < 255 && is_readable(text, under), "{text:?}");
}

#[test]
fn texts_without_colors_have_no_pictures_around_them() {
    let html = |inside: &str| {
        format!(
            "<!doctype html><body style='margin: 0'><div style=\"height: 96px; background: url({}) 3px 3px\">\
            word</div>{inside}",
            squares()
        )
    };
    let frame = html("").replace('"', "&quot;");
    let html = html(&format!(
        "<iframe style='border: 0; display: block; width: 100%; height: 96px' srcdoc=\"{frame}\"></iframe>"
    ));
    let path = std::env::temp_dir().join(format!("ocelot-backdrop-{}.html", std::process::id()));
    std::fs::write(&path, html).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let text = |has_backdrops| {
        let manner = page::Manner {
            has_backdrops,
            ..manner(24)
        };
        let request = Request::get(Url::from_file_path(&path).unwrap());
        runtime.block_on(async {
            let page = page::Loader::forgetful().load(request, manner).await;
            let mut page = page.unwrap();
            crate::finish(&mut page).await.unwrap();
            let text = page.painting.grid.to_text();
            let lines = text
                .lines()
                .map(|line| line.trim().to_owned())
                .collect::<Vec<_>>();
            [0, 6].map(|row| lines[row..row + 6].join(""))
        })
    };
    let (plain, drawn) = (text(false), text(true));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(plain, ["word"; 2]);
    assert!(drawn.iter().all(|text| text.len() > 20), "{drawn:?}");
}

#[test]
fn many_pictures_do_not_take_much_memory() {
    let html = format!(
        "<div style=\"height: 32000px; width: 960px; background: url({}) 0 0 / 100% 100%\"></div>\
        <div style=\"height: 640px; background: url({}) 0 0 / 100% 100%\"></div>",
        squares(),
        squares()
    );
    let grid = load(&html, 120).painting.grid;
    // The first one is too large for a color in each cell, and then there is room for the second one.
    assert_eq!(grid.background(0, 500), [128, 128, 0]);
    assert_eq!(grid.background(119, 1500), [128, 128, 128]);
    assert_eq!(grid.background(0, 2001), [255, 0, 0]);
    assert_eq!(grid.background(119, 2001), [0, 255, 0]);
}

#[test]
fn boxes_can_be_much_wider_than_the_window() {
    let squares = picture("viewBox='0 0 64 64' preserveAspectRatio='none'", SQUARES);
    for size in ["64px 64px", "100% 100%"] {
        let html = format!(
            "<div style=\"height: 64px; width: 1000000000px; background: url({squares}) 0 0 / {size}\"></div>"
        );
        let start = std::time::Instant::now();
        let grid = load(&html, 24).painting.grid;
        assert!(start.elapsed().as_secs() < 5, "{size}");
        assert_eq!(grid.background(0, 0), [255, 0, 0], "{size}");
        assert_eq!(grid.background(0, 3), [0, 0, 255], "{size}");
    }
}
