//! What is too wide for the window, or for an area that scrolls sideways elsewhere.

use super::*;

/// The lines of a page without its margins and the spaces at the end.
fn wide(css: &str, body: &str, cols: usize) -> Vec<String> {
    let html = format!(
        "<style>p, pre {{ margin: 0 }} table {{ border-spacing: 0 }}
        td, th {{ padding: 0 8px 0 0; text-align: left; vertical-align: top }} {css}</style>{body}"
    );
    let text = render(&html, cols).to_text();
    text.trim_end().lines().map(String::from).collect()
}

/// A row of a table.
fn row(name: &str, cells: impl IntoIterator<Item = String>) -> String {
    let cells = cells.into_iter().map(|cell| format!("<td>{cell}"));
    format!("<tr><th>{name}{}", cells.collect::<String>())
}

#[test]
fn long_lines_go_on_below() {
    let code = "<pre id=a>one two three four five\n  six</pre>end";
    let wrapped = ["one two three", "  four five", "  six", "end"];
    for css in [
        "#a { overflow-x: auto }",
        "#a { overflow: scroll }",
        // Without an area, the whole page scrolls sideways in other browsers.
        "",
    ] {
        assert_eq!(wide(css, code, 16), wrapped, "{css}");
    }
    let page = "<div id=a><pre><code>one two three four five\n  six</code></pre></div>end";
    assert_eq!(wide("#a { overflow: auto }", page, 16), wrapped);
    let text = "<div id=a><p>one two three four five</p></div>end";
    assert_eq!(
        wide("#a { overflow: auto; white-space: nowrap }", text, 16),
        ["one two three", "four five", "end"]
    );
    // Long words are broken only if they do not fit into a line.
    assert_eq!(
        wide("", "<pre>a abcdefghijkl\nabcdefghijkl</pre>", 10),
        ["a", "  abcdefgh", "  ijkl", "abcdefghij", "  kl"]
    );
}

#[test]
fn what_pages_cut_off_stays_cut_off() {
    let text = "<div id=a><p>one two three four five</p></div>end";
    for css in ["overflow: hidden", "overflow-x: clip"] {
        let css = format!("#a {{ {css}; white-space: nowrap }}");
        assert_eq!(wide(&css, text, 16), ["one two three fo", "end"], "{css}");
    }
    // Menus that come in from the side.
    let menu = "<div id=a>one two</div>end";
    for css in [
        "left: 128px",
        "left: 100%; width: 80%",
        "right: -96px; width: 80px",
    ] {
        let css = format!("#a {{ position: absolute; {css} }}");
        assert_eq!(wide(&css, menu, 16), ["end"], "{css}");
    }
}

#[test]
fn rows_of_boxes_go_on_below() {
    let cards = |style: &str| {
        let card = |name| format!("<div style='width: 56px; {style}'>{name}</div>");
        let cards: String = ["one", "two", "three", "four"].map(card).concat();
        format!("<div id=a>{cards}</div>end")
    };
    for (css, card) in [
        ("display: flex; overflow-x: auto", "flex-shrink: 0"),
        ("display: flex; overflow-x: auto", "min-width: 56px"),
        ("display: flex", "flex: none"),
    ] {
        let page = wide(&format!("#a {{ {css} }}"), &cards(card), 16);
        assert_eq!(page, ["one    two", "three  four", "end"], "{css}, {card}");
    }
    let grid = "#a { display: grid; grid-auto-flow: column; overflow: auto }";
    let below = ["one     two", "three   four", "end"];
    assert_eq!(wide(grid, &cards(""), 16), below);
    // Boxes without a place of their own around them do not matter.
    let around = cards("grid-row: 1").replace("<div id=a>", "<div id=a><section>");
    let grid = format!("{grid} section {{ display: contents }}");
    assert_eq!(wide(&grid, &around, 16), below);
}

#[test]
fn tables_made_of_grids_are_split_too() {
    let cell = |style: &str, text: String| format!("<div style='{style}'>{text}</div>");
    let columns = (1..=5).map(|column| {
        let row = |row| format!("grid-area: {row} / {column}");
        let cells = [
            cell(&row(2), format!("{column}00")),
            cell(&row(1), format!("Name{column}")),
        ];
        // Pages often have boxes without a place of their own around the cells.
        format!("<section>{}</section>", cells.concat())
    });
    let page = format!("<div id=a>{}</div>end", columns.collect::<String>());
    let css = "#a { display: grid; grid-template-columns: repeat(5, 56px); overflow: auto }
        section { display: contents }";
    assert_eq!(
        wide(css, &page, 21),
        [
            "Name1  Name2  Name3",
            "100    200    300",
            "",
            "Name4  Name5",
            "400    500",
            "end"
        ]
    );
    // The space beside it does not change that.
    let css = format!("{css} #a {{ margin-left: 24px; width: 400px }}");
    let lines = wide(&css, &page, 24);
    assert_eq!(lines[0], "   Name1  Name2  Name3");
}

#[test]
fn boxes_get_as_narrow_as_the_window() {
    let css = "#a { width: 960px } #b { min-width: 480px; padding: 0 8px }";
    let page = "<div id=a><div id=b><p>one two three four</p></div></div>";
    assert_eq!(wide(css, page, 16), [" one two three", " four"]);
    let page = "<div style='width: 480px'>one two three four</div>";
    assert_eq!(wide("", page, 16), ["one two three", "four"]);
    // The space beside them counts too.
    let beside = "<b style='float: left'>menu</b><div style='margin-left: 48px; width: 400px'>one two three four</div>";
    assert_eq!(wide("", beside, 16), ["menu  one two", "      three four"]);
    // Old pages are in the middle even if a part of them is outside of the window then.
    let css = "#a { position: absolute; left: 50%; width: 400px; margin-left: -200px }";
    let middle = "<div id=a>one two three four five six seven eight nine ten</div>";
    assert_eq!(
        wide(css, middle, 16),
        ["one two three", "four five six", "seven eight nine", "ten"]
    );
}

#[test]
fn boxes_in_cells_get_narrower_too() {
    let page = "<table><tr><td><div style='width: 480px'>one two three four</div></table>end";
    assert_eq!(wide("", page, 16), ["one two three", "four", "end"]);
}

#[test]
fn labels_that_are_placed_freely_are_not_lost() {
    let map =
        "<div id=map><p style='left: 0'>north and south</p><p style='top: 32px'>east</p></div>";
    let css = "#map { position: relative; overflow: hidden; width: 160px; height: 48px }
        #map p { position: absolute; width: 160px }";
    let page = format!("<table><tr><td>{map}</table>end");
    assert_eq!(wide(css, &page, 12), ["north and", "south", "east", "end"]);
}

#[test]
fn pictures_get_as_narrow_as_their_area() {
    for (css, height) in [
        ("#a { overflow: auto }", 4),
        ("", 4),
        // The height that the page wants would change its shape.
        (
            "#a { overflow: auto } img { width: 160px; height: 128px }",
            4,
        ),
        ("#a { overflow: hidden } ", 8),
    ] {
        let picture =
            red_and_blue().replace("width='80'%20height='64'", "width='160'%20height='128'");
        let html = format!(
            "<style>img {{ max-width: none }} {css}</style><div id=a><img src=\"{picture}\"></div>end"
        );
        let page = load(&html, 10);
        assert_eq!(page.painting.grid.height(), height + 1, "{css}");
    }
}

#[test]
fn tables_get_narrower_before_anything_else() {
    let numbers = || (1..=3).map(|number| format!("{number} 000"));
    let table = |css: &str| {
        let rows = [row("a", numbers()), row("b", numbers())].concat();
        wide(
            css,
            &format!("<div id=a><table>{rows}</table></div>end"),
            20,
        )
    };
    let narrow = ["a 1 000 2 000 3 000", "b 1 000 2 000 3 000", "end"];
    for css in [
        "",
        "#a { overflow: auto } td, th { padding: 8px 16px }",
        "td { width: 160px } table { width: 640px }",
        "table { border-spacing: 16px 0 }",
        "table { display: block; overflow: auto } td { min-width: 80px }",
    ] {
        let page = table(css);
        let page: Vec<_> = page.iter().filter(|line| !line.is_empty()).collect();
        assert_eq!(page, narrow, "{css}");
    }
    let tight = [
        "a 1   2   3",
        "  000 000 000",
        "b 1   2   3",
        "  000 000 000",
        "end",
    ];
    let rows = [row("a", numbers()), row("b", numbers())].concat();
    let page = format!("<table>{rows}</table>end");
    assert_eq!(wide("td { white-space: nowrap }", &page, 14), tight);
}

#[test]
fn wide_tables_are_split_like_on_paper() {
    let table = [
        "<tr><td colspan=8>Climate".into(),
        row("Month", (1..=7).map(|month| format!("Mon{month}"))),
        row("High", (1..=7).map(|month| format!("{month}{month}.5"))),
        "<tr><td colspan=8>Source: me".into(),
    ];
    let page = format!("<table>{}</table>end", table.concat());
    assert_eq!(
        wide("", &page, 26),
        [
            "Climate",
            "Month Mon1 Mon2 Mon3 Mon4",
            "High  11.5 22.5 33.5 44.5",
            "Source: me",
            "",
            "Month Mon5 Mon6 Mon7",
            "High  55.5 66.5 77.5",
            "end"
        ]
    );
    // There is not enough room for the names beside the rest.
    assert_eq!(
        wide("", &page, 9)[..8],
        [
            "Climate", "Month", "High", "Source:", "me", "", "Mon1", "11.5"
        ]
    );
}

#[test]
fn numbers_of_rows_are_repeated_with_the_names() {
    let line = |number, name| {
        let cells = [name, "123456", "654321", "112233"].map(String::from);
        row(number, cells)
    };
    let page = format!("<table>{}{}</table>", line("1", "Anna"), line("2", "Ben"));
    assert_eq!(
        wide("", &page, 21),
        [
            "1 Anna 123456 654321",
            "2 Ben  123456 654321",
            "",
            "1 Anna 112233",
            "2 Ben  112233"
        ]
    );
}

#[test]
fn split_tables_keep_cells_that_span_others() {
    let page = "<table>
        <tr><th rowspan=2>Name<th colspan=2>Group A<th colspan=3>Group B
        <tr><th>one<th>two<th>three<th>four<th>five
        <tr><th rowspan=2>Anna<td>1a<td>2a<td rowspan=2>3ab<td>4a<td>5a
        <tr><td>1b<td>2b<td>4b<td>5b
        </table>end";
    assert_eq!(
        wide("", page, 24),
        [
            "Name Group A   Group B",
            "     one  two  three",
            "Anna 1a   2a   3ab",
            "     1b   2b",
            "",
            "Name Group B",
            "     four five",
            "Anna 4a   5a",
            "     4b   5b",
            "end"
        ]
    );
    // Long titles are only at the start.
    let page = page.replace("Group B", "A much longer title for some of these");
    let lines = wide("", &page, 24);
    assert_eq!(lines.concat().matches("much").count(), 1);
    assert_eq!(
        lines[lines.len() - 5..lines.len() - 3],
        ["", "Name four five"]
    );
}

#[test]
fn links_in_repeated_names_work() {
    let line = |name: &str| {
        let link = format!("<a href={name}>{name}</a>");
        row(&link, (0..4).map(|_| "123456".into()))
    };
    let css = "table { border-spacing: 0 } td, th { padding: 0 8px 0 0 }";
    let page = format!(
        "<style>{css}</style><table>{}{}</table>",
        line("a"),
        line("b")
    );
    let page = open(&page, 16);
    let links = [0, 1, 3, 4].map(|row| {
        let links = page.painting.grid.actions_in(row..row + 1);
        let links = links
            .iter()
            .map(|link| &page.painting.actions[link.id as usize]);
        links.cloned().collect::<Vec<_>>()
    });
    assert_eq!(
        links,
        ["a", "b", "a", "b"].map(|name| {
            vec![Action::Open {
                address: name.into(),
                window: String::new(),
            }]
        })
    );
}

#[test]
fn only_long_words_in_tables_are_broken() {
    let address = "https://example.org/averylongnamethatneverendsforsomereason";
    let page = format!("<table><tr><td>Address<td>{address}<tr><td>Characteristic<td>none</table>");
    assert_eq!(
        wide("", &page, 30),
        [
            "Address        https://",
            "               example.org/",
            "               averylongnamet",
            "               hatneverendsfo",
            "               rsomereason",
            "Characteristic none"
        ]
    );
}

#[test]
fn long_words_do_not_break_others_in_a_table_inside() {
    let long = "averylongnamethatneverendsforsomereason";
    let inner = format!("<table><tr><td>Hamburg<td>Hanover<td>{long}</table>");
    let page = format!("<table style='white-space: nowrap'><tr><td>{inner}</table>");
    let lines = wide("", &page, 24);
    assert_eq!(
        lines[..2],
        ["Hamburg Hanover averyl", "                ongnam"]
    );
}

#[test]
fn tables_in_tables_have_enough_room() {
    let inner = [
        row("a", (0..3).map(|_| "123456".into())),
        row("b", (0..3).map(|_| "123456".into())),
    ];
    let page = format!(
        "<table><tr><td>navigation<td><table>{}</table></table>",
        inner.concat()
    );
    assert_eq!(
        wide("", &page, 18),
        [
            "navigation",
            "",
            "a 123456 123456",
            "b 123456 123456",
            "",
            "a 123456",
            "b 123456"
        ]
    );
}

#[test]
fn boxes_that_would_cover_text_stay_as_they_are() {
    let nav: String = (1..=6).map(|item| format!("<b>item {item}</b>")).collect();
    let css = "nav { position: absolute; top: 0; left: 0; right: 0; height: 16px; overflow: auto }
        div { display: flex } b { flex: none; width: 56px }
        body { padding-top: 16px }";
    let page = format!("<nav><div>{nav}</div></nav><p>first</p><p>last</p>");
    assert_eq!(wide(css, &page, 16), ["item 1 item 2 it", "first", "last"]);
    // Without a height of its own, it would get longer by itself.
    let free = css.replace("height: 16px; ", "");
    assert_eq!(
        wide(&free, &page, 16),
        ["item 1 item 2 it", "first", "last"]
    );
    // There is room for it here.
    let css = format!("{css} p {{ margin-top: 48px }}");
    let lines = wide(&css, &page, 16);
    assert_eq!(
        lines[..3],
        ["item 1 item 2", "item 3 item 4", "item 5 item 6"]
    );
}

#[test]
fn tables_that_hold_a_page_together_keep_their_widths() {
    let numbers = |count| row("a", (0..count).map(|_| "123".into()));
    let page = |count| {
        format!(
            "<table id=page width=100%><tr><td>menu<td><h2>News</h2><p>some words about it</p>
            <td><table>{}</table></table>",
            numbers(count)
        )
    };
    let css = "#page { table-layout: fixed } h2 { margin: 0; font-size: 16px }
        #page > * > * > td { width: 60% } #page > * > * > :not(:nth-child(2)) { width: 20% }";
    // It is enough here if the table on the right gets narrower.
    let spread = format!("{css} #page table td {{ padding: 0 32px }}");
    assert_eq!(
        wide(&spread, &page(1), 40),
        [
            "menu     News                     a 123",
            "         some words about it"
        ]
    );
    // Only the last column goes on below, and the others are not as wide as each other.
    assert_eq!(
        wide(css, &page(3), 40),
        [
            "menu           News",
            "               some words about it",
            "",
            "a 123 123 123"
        ]
    );
}

#[test]
fn pages_can_have_the_same_attributes() {
    let rows = [row("a", ["b".into(), "c".into()]), row("d", ["e".into()])].concat();
    for parts in [
        "",
        "1",
        "0 0 16",
        "1 1 NaN",
        "1 1 inf",
        "1 1 -5",
        "1 1 1e30",
        "0 1 16 NaN",
        "x y z",
        "65535 65535 16",
        "0 65535 16",
        "65535 1 16",
        "1 1 0 -1 inf",
        "1 1 0 1 1 1 1 1 1 1",
    ] {
        let page = format!("<table ocelot-fit=table ocelot-parts='{parts}'>{rows}</table>end");
        assert_eq!(wide("", &page, 20).last().unwrap(), "end", "{parts}");
    }
}

#[test]
fn cells_fill_their_columns() {
    // How wide they are at most only says how the columns share the room.
    let cell = |style: &str, text: &str| {
        format!(
            "<td style='{style}'><div style='overflow: hidden; white-space: nowrap'>{text}</div>"
        )
    };
    let row = |style: &str| {
        let text = cell(style, "one two three four five six seven eight");
        format!(
            "<table style='width: 100%'><tr>{}{text}</table>",
            cell("", "name")
        )
    };
    for style in [
        "max-width: 80px",
        "max-width: 0",
        "max-width: 80px; width: 66%",
    ] {
        let rows = wide("", &row(style), 40);
        assert!(
            rows.len() == 1 && rows[0].contains("one two three"),
            "{style}: {rows:?}"
        );
    }
}

#[test]
fn columns_get_the_part_of_a_table_that_they_ask_for() {
    let page = |style: &str, cells: &str| {
        let rows = format!("<table style='{style}'><tr><td colspan=3>title<tr>{cells}</table>");
        wide("td { padding: 0 }", &rows, 41)[1].clone()
    };
    let parts = "<td style='width: 25%'>a<td style='width: 75%'>b<td>c";
    // The last one only gets what it needs.
    let wanted = format!("a{}b{}c", " ".repeat(9), " ".repeat(29));
    assert_eq!(page("width: 100%", parts), wanted);
    let all = "<td>one<td style='width: 100%'>two<td>three";
    let wanted = format!("onetwo{}three", " ".repeat(30));
    assert_eq!(page("width: 100%", all), wanted);
    // Many pages ask for 1% if a column should only be as wide as it has to.
    let narrow = "<td style='width: 1%; white-space: nowrap'>one two<td>three<td>four";
    let shown = page("width: 100%", narrow);
    assert!(shown.starts_with("one twothree"), "{shown}");
    let words = "<td style='width: 1%'>one two<td>three<td>four";
    let shown = page("width: 100%", words);
    assert!(shown.starts_with("onethree"), "{shown}");
    // Without a width, the table is as wide as its content.
    assert_eq!(page("", all).replace(' ', ""), "onetwothree");
    assert!(page("", all).len() < 20);
    let columns =
        format!("</table><table style='width: 100%'><col><col style='width: 100%'><tr>{all}");
    let rows = wide(
        "td { padding: 0 }",
        &format!("<table>{columns}</table>"),
        41,
    );
    assert_eq!(rows, [format!("onetwo{}three", " ".repeat(30))]);
}

#[test]
fn rows_do_not_grow_with_what_is_as_tall_as_they_are() {
    let items: String = ["one", "two", "three", "four"]
        .map(|name| format!("<a>{name} and more</a>"))
        .concat();
    let css = "nav { display: flex; overflow-x: auto } div { display: flex; flex: 1 }
        a { flex: none; padding: 8px 16px 8px 0; height: 100% }";
    let page = wide(css, &format!("<nav><div>{items}</div></nav>end"), 30);
    assert!(page.len() < 10, "{page:?}");
    assert!(page.iter().any(|line| line.contains("four and more")));
    assert_eq!(page.last().unwrap(), "end");
}

#[test]
fn bars_make_room_for_the_rows_in_them() {
    let items: String = (1..9).map(|n| format!("<a>item {n}</a>")).collect();
    let css = "nav { display: flex; height: 48px; align-items: center } div { overflow-x: auto; display: flex; gap: 8px }
        a { flex: none }";
    let page = wide(css, &format!("<nav><div>{items}</div></nav><p>below"), 24);
    let row = |text: &str| {
        page.iter()
            .position(|line| line.contains(text))
            .expect(text)
    };
    assert!(row("item 8") < row("below"), "{page:?}");
}

#[test]
fn rows_of_cards_go_on_below_with_as_many_as_there_is_room_for() {
    let cards: String = (1..=5).map(|n| format!("<div>card {n}</div>")).collect();
    let css = "section { display: grid; grid-auto-flow: column; grid-auto-columns: 80px; gap: 0 8px; overflow-x: auto }";
    let page = wide(css, &format!("<section>{cards}</section>"), 24);
    let rows: Vec<_> = page.iter().filter(|row| !row.is_empty()).collect();
    assert_eq!(
        rows,
        ["card 1       card 2", "card 3       card 4", "card 5"]
    );
}
