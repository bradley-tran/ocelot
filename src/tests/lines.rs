//! Ordinary borders, and other lines that are thinner than a cell.

use super::backdrops::picture;
use super::*;
use crate::grid::Rgb;

const RED: Rgb = [255, 0, 0];

/// All rows, with what is drawn in them.
fn drawn(html: &str, cols: usize) -> Vec<String> {
    let text = load(html, cols).painting.grid.to_text();
    text.lines().map(|line| line.trim_end().into()).collect()
}

/// A box that is 10 cells wide, below an empty row.
fn boxed(style: &str, content: &str) -> Vec<String> {
    let html = format!(
        "<div style='box-sizing: border-box; width: 80px; margin: 16px 0; {style}'>{content}</div>x"
    );
    drawn(&html, 20)
}

#[test]
fn boxes_have_frames() {
    let frame = |style: &str| boxed(&format!("padding: 16px; {style}"), "text");
    assert_eq!(
        frame("border: 1px solid"),
        ["", "┌────────┐", "│ text   │", "└────────┘", "", "x"]
    );
    assert_eq!(
        frame("border: 1px solid; border-radius: 4px"),
        ["", "╭────────╮", "│ text   │", "╰────────╯", "", "x"]
    );
    assert_eq!(frame("border: 1px dashed")[1], "┌┄┄┄┄┄┄┄┄┐");
    assert_eq!(
        frame("border: 3px double")[1..3],
        ["╔════════╗", "║ text   ║"]
    );
    assert_eq!(
        frame("border: 3px solid")[1..3],
        ["┏━━━━━━━━┓", "┃ text   ┃"]
    );
    for style in [
        "border: 1px none",
        "border: 1px hidden",
        "border: 1px solid transparent",
        "border: 0 solid",
    ] {
        assert_eq!(frame(style), ["", "", "  text", "", "", "x"], "{style}");
    }
}

#[test]
fn frames_are_like_those_beside_them() {
    // Two boxes that touch share a line, so that both are drawn in the same way.
    let html = "<style>div { display: flex; margin: 16px 0 } p { margin: 0; padding: 16px; border: 1px solid }</style>
        <div><p>a</p><p>b</p></div>x";
    let rows = drawn(html, 20);
    assert_eq!(rows[..3], ["▁▁▁▁▁▁▁▁▁▁▁", "▏    ▏    ▕", "▏ a  ▏ b  ▕"]);
    // The color behind a box can change along it.
    let html = "<body style='background: linear-gradient(#bbb, #fff, #bbb)'>
        <div style='margin: 16px; height: 96px; border: 1px solid; background: white'></div>";
    assert_eq!(drawn(html, 10)[..2], ["  ▁▁▁▁▁▁", "  ▏    ▕"]);
    // One side is too wide for a line in the middle of a cell.
    let rows = boxed(
        "padding: 16px; border: 1px solid; border-left-width: 6px",
        "text",
    );
    assert_eq!(rows[..3], ["▁▁▁▁▁▁▁▁▁▁", "▊        ▕", "▊  text  ▕"]);
    // A single row has no room for it.
    let rows = boxed("height: 16px; border: 1px solid", "");
    assert_eq!(rows[..3], ["▁▁▁▁▁▁▁▁▁▁", "▏        ▕", "▔▔▔▔▔▔▔▔▔▔"]);
    let rows = boxed("height: 32px; border: 1px solid", "");
    assert_eq!(rows[1..3], ["┌────────┐", "└────────┘"]);
    // Something covers a part of it.
    let html = "<div style='width: 64px; height: 48px; border: 1px solid; margin: 16px 0'></div>
        <div style='position: absolute; left: 40px; top: 0; width: 80px; height: 160px; background: white'></div>";
    assert_eq!(drawn(html, 20)[..3], ["▁▁▁▁▁", "▏", "▏"]);
}

#[test]
fn frames_are_around_what_is_in_them() {
    let html = |content: &str| {
        format!(
            "<style>* {{ border: 0 }} #it {{ display: block; margin: 16px; width: 80px; height: 32px; border: 1px solid }}</style>{content}"
        )
    };
    let around = |content: &str| {
        let rows = drawn(&html(content), 20);
        assert_eq!(
            [&rows[0], &rows[3]],
            ["  ▁▁▁▁▁▁▁▁▁▁", "  ▔▔▔▔▔▔▔▔▔▔"],
            "{rows:?}"
        );
        assert!(
            rows[1].starts_with(" ▕") && rows[1].ends_with('▏'),
            "{rows:?}"
        );
    };
    around("<iframe id=it srcdoc=''></iframe>");
    let picture = picture(
        "viewBox='0 0 80 32'",
        "<path d='M0 0h80v32h-80z' fill='#00f'/>",
    );
    around(&format!("<img id=it src=\"{picture}\">"));
    around(&format!(
        "<div id=it style=\"background: url({picture})\"></div>"
    ));
}

#[test]
fn frames_need_no_room_of_their_own() {
    let frame = ["▁▁▁▁▁▁▁▁▁▁", "▏text    ▕", "▔▔▔▔▔▔▔▔▔▔", "x"];
    assert_eq!(boxed("border: 1px solid; padding: 0 8px", "text"), frame);
    // A box with a color of its own has the line at its edge.
    let grid = load(
        "<div style='margin: 16px; width: 80px; padding: 16px; background: #ddd; border: 1px solid red'>text</div>",
        30,
    );
    let text = grid.painting.grid.to_text();
    let rows: Vec<_> = text.lines().map(str::trim_end).collect();
    assert_eq!(rows[0], "  ▁▁▁▁▁▁▁▁▁▁▁▁▁▁");
    assert_eq!(
        rows[1..4],
        ["  ▏            ▕", "  ▏ text       ▕", "  ▏            ▕"]
    );
    assert_eq!(rows[4], "  ▔▔▔▔▔▔▔▔▔▔▔▔▔▔");
    assert_eq!(grid.painting.grid.colors(2, 2), [RED, [221; 3]]);
    assert_eq!(grid.painting.grid.colors(5, 0), [RED, [255; 3]]);
    // Where a text leaves no room above, there is no line below either.
    let html =
        "above above<div style='width: 80px; padding: 0 8px; border: 1px solid'>text</div><br>x";
    assert_eq!(drawn(html, 20), ["above above", "▏text      ▕", "", "x"]);
}

#[test]
fn lines_are_where_there_is_room() {
    let line = "▁".repeat(10);
    let below = "▔".repeat(10);
    assert_eq!(
        boxed("border-bottom: 1px solid", "text"),
        ["", "text", &below, "x"]
    );
    assert_eq!(
        boxed("border-top: 1px solid", "text"),
        [&line, "text", "", "x"]
    );
    assert_eq!(
        boxed("border-left: 1px solid; padding-left: 16px", "text")[1],
        "▏ text"
    );
    assert_eq!(
        boxed("border-left: 4px solid; padding-left: 16px", "text")[1],
        "▌  text"
    );
    assert_eq!(boxed("border-right: 1px solid", "text")[1], "text     ▕");
    // Beside the box, if a text starts at its edge.
    let html = "<div style='margin-left: 16px; border-left: 1px solid'>text<br>more</div>";
    assert_eq!(drawn(html, 20), [" ▕text", " ▕more"]);
    // No line goes through a text, or through the spaces in it.
    let html = "one two<div style='border-top: 1px solid'>three four</div>";
    assert_eq!(drawn(html, 20), ["one two", "three four"]);
    // Not even beside one, which would look like a part of it.
    let html = "one two<div style='border-top: 1px solid; padding-left: 40px'>three</div>";
    assert_eq!(drawn(html, 20), ["one two", "     three"]);
    // A bar beside most of a text is there, and one that would only fill its gaps is not.
    let html = "<div style='border-left: 1px solid; padding-left: 16px'>a<br>b<p style='margin: 0 0 0 -16px'>c</p>d</div>";
    assert_eq!(drawn(html, 20), ["▏ a", "▏ b", "c", "▏ d"]);
    let html = "<div style='border-left: 1px solid'>a<br>b<br><br>c</div>";
    assert_eq!(drawn(html, 20), ["a", "b", "", "c"]);
    let html = "one two<div style='position: absolute; top: 0; left: 24px; width: 2px; height: 16px; background: red'></div>";
    assert_eq!(drawn(html, 20), ["one two"]);
    let html = "one<div style='border-top: 1px solid; width: 80px'>&nbsp;</div>two";
    assert_eq!(drawn(html, 20), ["one", "▔▔▔▔▔▔▔▔▔▔", "two"]);
    // Two lines can be at both edges of a row, unless one of them can go somewhere else.
    let html = "<div style='border-bottom: 1px solid; width: 80px'>a</div>
        <div style='margin-top: 16px; width: 64px; border: 1px solid; background: #ddd; padding: 16px 8px'>b</div>";
    assert_eq!(
        drawn(html, 20)[1..4],
        ["▔▔▔▔▔▔▔▔▔▔", "▏▔▔▔▔▔▔▔▔▕", "▏b       ▕"]
    );
    // A word can be in a line that has nothing else around it.
    let html = "one two<div style='height: 0; border-top: 1px solid'></div><p style='margin: 0; padding-left: 40px'>three</p>";
    assert_eq!(drawn(html, 20), ["one two", "▔▔▔▔▔three▔▔▔▔▔▔▔▔▔▔"]);
}

#[test]
fn rules_are_lines() {
    let rule = "▁".repeat(12);
    let middle = "─".repeat(12);
    assert_eq!(
        drawn("<p>one</p><hr><p>two</p>", 12),
        ["", "one", &rule, "", "two", ""]
    );
    assert_eq!(drawn("one<hr>two", 12), ["one", &middle, "two"]);
    let style = "border: 0; margin: 16px 0; height: 1px; background: red";
    assert_eq!(drawn(&format!("one<hr style='{style}'>two"), 12)[1], rule);
    // Beside a text, they are level with it.
    let html = "<style>p { display: flex; align-items: center; margin: 0 }
        p::before, p::after { content: ''; flex: 1; height: 1px; background: red; margin: 0 8px }</style><p>or</p>";
    assert_eq!(drawn(html, 16), [" ───── or ─────"]);
    for line in ["min-height: 2px; background: red", "border-top: 1px solid"] {
        let html = html
            .replace("height: 1px; background: red", line)
            .replace("<p>", "<br><p>")
            + "<br>x";
        assert_eq!(drawn(&html, 16)[..3], ["", " ───── or ─────", ""], "{line}");
    }
    let html = "<hr style='border: 0; border-top: 1px dashed'><p>x</p>";
    assert_eq!(drawn(html, 6)[0], "┄┄┄┄┄┄");
    let html = "<div style='width: 3px; height: 32px; margin-left: 16px; background: red'></div>";
    assert_eq!(drawn(html, 16), ["  ▍", "  ▍"]);
}

#[test]
fn thick_borders_fill_cells() {
    let grid = load(
        "<div style='width: 64px; height: 32px; border: 16px solid red; background: #ddd'></div>",
        20,
    );
    let grid = grid.painting.grid;
    let row = |row: i64| -> String {
        let letter = |color| {
            if color == RED {
                'r'
            } else if color == [221; 3] {
                '.'
            } else {
                ' '
            }
        };
        (0..13)
            .map(|col| letter(grid.background(col, row)))
            .collect()
    };
    assert_eq!(
        [0, 1, 2, 3].map(row),
        [
            "rrrrrrrrrrrr ",
            "rr........rr ",
            "rr........rr ",
            "rrrrrrrrrrrr "
        ]
    );
    // Half a row is as much as this one is high.
    let rows = boxed("border-bottom: 8px solid", "text");
    assert_eq!(rows[1..3], ["text", &"▄".repeat(10)]);
}

#[test]
fn tables_have_lines() {
    let table = |style: &str, cell: &str| {
        let html = format!(
            "<style>td {{ {cell} }}</style><table style='margin: 16px 0; {style}'><tr><td>a<td>b<tr><td>cc<td>d</table>x"
        );
        drawn(&html, 20)
    };
    // Rows without space between them have no lines there.
    assert_eq!(
        table(
            "border-collapse: collapse",
            "border: 1px solid; padding: 0 8px"
        ),
        ["▁▁▁▁▁▁▁▁", "▏a  ▏ b▕", "▏cc ▏ d▕", "▔▔▔▔▔▔▔▔", "x"]
    );
    let rows = table(
        "border-collapse: collapse",
        "border-bottom: 1px solid; padding: 8px",
    );
    assert_eq!(rows[2..6], [" a   b", "▔▔▔▔▔▔▔", " cc  d", "▔▔▔▔▔▔▔"]);
    // Both cells find the same place for the line between them.
    let html = "<table style='border-collapse: collapse'><tr><td>aaa<td>bbb</table>";
    let html =
        format!("<style>td {{ border: 3px solid; border-width: 0 3px; padding: 0 }}</style>{html}");
    assert_eq!(drawn(&html, 20), ["aaa ▍bbb▍"]);
    for width in 24..34 {
        let html = html.replacen("<td>", &format!("<td style='width: {width}px'>"), 1);
        let row = drawn(&html, 20).concat().replace(['a', 'b', ' '], "");
        assert_eq!(row.chars().count(), 2, "{width}: {row}");
    }
    // The lines of rows are drawn as well.
    let html = "<table style='border-collapse: collapse'><thead style='border-bottom: 1px solid'><tr><td>aaa<td>b</thead>
        <tr><td style='padding-top: 16px'>c<td>d</table>";
    assert_eq!(drawn(html, 20)[..2], ["aaa b", "▔▔▔▔▔"]);
    let html = html.replace(
        "<td>b</thead>",
        "<td>b<tr><td style='padding-top: 16px'>e<td>f</thead>",
    );
    assert_eq!(drawn(&html, 20)[..4], ["aaa b", "", "e  f", "▔▔▔▔▔"]);
}

#[test]
fn lines_are_behind_what_covers_them() {
    let covered = |style: &str| {
        let html = format!(
            "<div style='height: 48px; width: 96px'><hr style='margin: 16px 0'></div>
            <div style='position: absolute; left: 32px; width: 32px; {style}'></div>"
        );
        drawn(&html, 12)[0].clone() + &drawn(&html, 12)[1]
    };
    let line = "▁▁▁▁▁▁▁▁▁▁▁▁";
    assert_eq!(covered("top: 0; height: 48px"), line);
    assert_eq!(
        covered("top: 0; height: 48px; background: white"),
        "▁▁▁▁    ▁▁▁▁"
    );
    assert_eq!(
        covered("top: 0; height: 48px; background: linear-gradient(white, #fefefe)"),
        "▁▁▁▁    ▁▁▁▁"
    );
    assert_eq!(
        covered("top: 0; height: 48px; background: rgb(255 255 255 / 20%)"),
        line
    );
    // Only what is beside something else is still there.
    assert_eq!(covered("top: 0; height: 16px; background: white"), line);
}

#[test]
fn what_is_cut_off_has_no_lines() {
    let inside = |outer: &str, inner: &str| {
        let html = format!(
            "<br><div style='overflow: hidden; width: 80px; {outer}'><div style='{inner}'></div></div><br>x"
        );
        drawn(&html, 20)
    };
    let boxed = "height: 32px; border: 1px solid; margin-";
    let nothing = |rows: Vec<String>| rows.concat() == "x";
    assert!(nothing(inside("height: 0", &format!("{boxed}top: 0"))));
    assert!(nothing(inside("height: 0", "border-top: 1px solid")));
    assert!(nothing(inside(
        "height: 32px",
        &format!("{boxed}top: 32px")
    )));
    assert!(nothing(inside(
        "height: 32px; display: flow-root",
        &format!("{boxed}top: -32px")
    )));
    assert!(nothing(inside(
        "height: 32px",
        &format!("{boxed}left: 80px")
    )));
    assert!(nothing(inside(
        "height: 32px",
        &format!("width: 80px; {boxed}left: -80px")
    )));
    // The frame of a box that is cut off below is open there.
    let rows = inside("height: 32px", "height: 64px; border: 1px solid");
    assert_eq!(rows[1..3], ["▏        ▕"; 2]);
    // A rule at the end of a box is still a part of it.
    let rows = inside("height: 32px", "margin-top: 32px; border-top: 1px solid");
    assert_eq!(rows[2], "▁".repeat(10));
}

#[test]
fn arrows_are_not_lines() {
    for style in [
        "width: 0; border: 8px solid transparent; border-top-color: red",
        "width: 0; border-left: 40px solid transparent; border-right: 40px solid transparent; border-top: 6px solid",
        "width: 40px; height: 40px; border-right: 2px solid; border-bottom: 2px solid; transform: rotate(45deg)",
        "width: 10px; height: 16px; border-right: 2px solid; border-bottom: 2px solid",
        "width: 16px; height: 16px; border: 1px solid",
    ] {
        let html = format!("<div style='margin: 16px 40px; {style}'></div>");
        let rows = drawn(&html, 30);
        assert!(rows.iter().all(String::is_empty), "{style}: {rows:?}");
        let grid = load(&html, 30).painting.grid;
        assert!(
            (0..30).all(|col| grid.background(col, 1) == [255; 3]),
            "{style}"
        );
    }
}

#[test]
fn some_sides_can_be_clear() {
    // Such as a tab, even if there is no room for all lines that it could have.
    let html = "above above<div style='width: 80px; border: 1px solid transparent; border-bottom-color: red'>tab</div><br>x";
    assert_eq!(drawn(html, 20), ["above above", "tab", "▔▔▔▔▔▔▔▔▔▔", "x"]);
    // Or a line beside something small.
    let html = "a<span style='display: inline-block; width: 10px; height: 16px; margin-left: 16px; border-left: 1px solid'></span>b";
    assert_eq!(drawn(html, 20), ["a  ▏b"]);
}

#[test]
fn fields_have_no_lines() {
    for field in [
        "<input>",
        "<textarea></textarea>",
        "<select></select>",
        "<input type=file>",
        "<input type=checkbox>",
    ] {
        let html = format!(
            "<style>* {{ border: 1px solid; width: 80px; margin: 16px }} html, body {{ all: unset }}</style>{field}"
        );
        let rows = drawn(&html, 30).concat();
        assert!(!rows.contains(['▁', '▏', '▕', '▔', '─']), "{field}: {rows}");
    }
}

#[test]
fn masked_boxes_have_no_lines() {
    let html = "<div style='margin: 16px; border: 1px solid; mask: linear-gradient(#000, #0001)'>text</div>";
    assert_eq!(drawn(html, 20), ["", "  text", ""]);
}

#[test]
fn lines_need_a_color_of_their_own() {
    let box_of = |style: &str| {
        let style = format!("width: 80px; margin: 16px; padding: 0 8px; {style}");
        drawn(&format!("<div style='{style}'>text</div>"), 20)
    };
    let plain = ["", "   text", ""];
    let is_plain = |rows: Vec<String>| {
        rows.iter()
            .map(String::as_str)
            .eq(plain[..rows.len()].iter().copied())
    };
    assert!(is_plain(box_of("background: #06c; border: 1px solid #06c")));
    assert!(is_plain(box_of("background: #06c; border: 1px solid #fff")));
    assert!(is_plain(box_of("border: 1px solid #fff")));
    assert!(!is_plain(box_of(
        "background: #06c; border: 1px solid #fa0"
    )));
    // Half of it is what is behind the box.
    let html = "<div style='margin: 16px; opacity: .5; border-top: 1px solid #000'>text</div>";
    let [fg, bg] = load(html, 20).painting.grid.colors(3, 0);
    assert!((126..=129).contains(&fg[0]) && bg == [255; 3], "{fg:?}");
}

#[test]
fn links_can_be_underlined_with_a_border() {
    let is_underlined = |style: &str| {
        let html = format!("<p>a <a href=x style='text-decoration: none; {style}'>link</a></p>");
        let text = load(&html, 20).painting.grid.to_ansi();
        text.contains("\x1b[0;4;")
    };
    assert!(!is_underlined(""));
    assert!(is_underlined("border-bottom: 1px solid red"));
    assert!(!is_underlined("border-bottom: 1px solid transparent"));
    assert!(!is_underlined("border: 1px solid red"));
    // The line below a block is not a part of its text.
    let html = "<div style='border-bottom: 1px solid red'>a <i>b</i><p>c</p></div>";
    assert!(!load(html, 20).painting.grid.to_ansi().contains(";4;"));
}

#[test]
fn plain_dumps_have_no_lines() {
    let manner = page::Manner {
        has_backdrops: false,
        ..manner(20)
    };
    let html = "one<hr>two<div style='border: 1px solid; padding: 16px'>text</div>
        <i style='border: 1px solid; padding: 0 8px'>key</i> <b style='background: red; padding: 0 4px'>code</b>";
    let text = load_as(html, manner).painting.grid.to_text();
    let is_plain = |c: char| c.is_ascii() || c == '\u{a0}';
    assert!(text.chars().all(is_plain), "{text}");
}
