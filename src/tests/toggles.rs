//! Check boxes, radio buttons and switches that pages draw themselves.

use super::*;

/// What a page shows of some toggles, with one space for each gap. The styles are those that such pages have.
fn shown(html: &str) -> String {
    words(&render(&styled(html), 60))
}

fn words(grid: &Grid) -> String {
    let text = grid.to_text();
    let rows = text
        .lines()
        .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "));
    rows.filter(|row| !row.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn styled(html: &str) -> String {
    let style = "<style>
        button { padding: 0; border: 0; background: none } p { margin: 0 }
        .box { display: inline-block; width: 16px; height: 16px; border: 1px solid; box-sizing: border-box }
        .track { display: inline-block; width: 48px; height: 16px; background: #ccc }
        .cut { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0, 0, 0, 0) }
        .clear { opacity: 0; margin: 0 }
    </style>";
    format!("{style}{html}")
}

/// The rows of a page as they are, without spaces at their ends.
fn rows(html: &str) -> Vec<String> {
    let text = render(html, 40).to_text();
    text.lines().map(|row| row.trim_end().to_owned()).collect()
}

#[test]
fn roles_that_can_be_on_have_a_mark() {
    let mark = |role: &str, checked: &str| {
        shown(&format!(
            "<button class=box role='{role}' aria-checked='{checked}'></button> it"
        ))
    };
    for role in [
        "checkbox",
        "switch",
        "menuitemcheckbox",
        "option",
        "treeitem",
    ] {
        let marks = ["false", "true", "mixed"].map(|checked| mark(role, checked));
        assert_eq!(marks, ["□ it", "■ it", "◪ it"], "{role}");
    }
    for role in ["radio", "menuitemradio"] {
        let marks = ["false", "true", "mixed"].map(|checked| mark(role, checked));
        assert_eq!(marks, ["○ it", "● it", "● it"], "{role}");
    }
    // These cannot be on, or do not say whether they are.
    for (role, checked) in [
        ("button", "true"),
        ("tab", "true"),
        ("checkbox", ""),
        ("", "true"),
    ] {
        assert_eq!(mark(role, checked), "it", "{role} {checked}");
    }
    assert_eq!(shown("<button class=box role=checkbox></button> it"), "it");
    assert_eq!(shown("<input type=checkbox aria-checked=mixed> it"), "◪ it");
}

#[test]
fn the_mark_is_in_the_box_that_belongs_to_a_toggle() {
    let toggle = |inside: &str| {
        shown(&format!(
            "<div role=checkbox aria-checked=true style='padding: 0 16px'>{inside}</div>"
        ))
    };
    assert_eq!(toggle("<i class=box></i> milk"), "■ milk");
    assert_eq!(toggle("milk <i class=box></i>"), "milk ■");
    assert_eq!(toggle("milk <u><b><i class=box></i></b></u>"), "milk ■");
    // The first one that can be a box counts, and the text in others stays.
    assert_eq!(
        toggle("<i class=box>5</i> <i class=track></i> milk"),
        "5 ■ milk"
    );
    // Without a box, it is in front of the text.
    assert_eq!(toggle("milk"), "■ milk");
    // These are too large or too small, or only a line below something.
    assert_eq!(
        toggle("milk <i class=track style='width: 80px'></i>"),
        "■ milk"
    );
    assert_eq!(
        toggle("milk <i class=track style='width: 6px'></i>"),
        "■ milk"
    );
    assert_eq!(
        toggle("milk <i class=box style='height: 80px'></i>"),
        "■ milk"
    );
    let line = "<i class=box style='border-width: 0 0 1px'></i>";
    assert_eq!(toggle(&format!("milk {line}")), "■ milk");
    // Other ways to draw a box.
    for style in [
        "border: 0; background: #eee",
        "border: 0; box-shadow: 0 0 0 1px #000",
        "border: 0; background-image: linear-gradient(red, blue)",
        "border: 0; mask-image: url(a.svg)",
    ] {
        let boxed = format!("milk <i class=box style='{style}'></i>");
        assert_eq!(toggle(&boxed), "milk ■", "{style}");
    }
    // A letter from an icon font is a drawing. Nobody sees the other two.
    let bare = |more: &str| toggle(&format!("milk <i class=box style='border: 0; {more}</i>"));
    assert_eq!(bare("'>\u{e835}"), "milk ■");
    assert_eq!(bare("'>"), "■ milk");
    assert_eq!(bare("'>&nbsp;"), "■ milk");
    assert_eq!(bare("text-indent: -200px; overflow: hidden'>x"), "■ milk");
    for style in ["border-color: transparent", "border-style: none"] {
        let clear = format!("milk <i class=box style='{style}'></i>");
        assert_eq!(toggle(&clear), "■ milk", "{style}");
    }
    // A box counts more than a drawing, and that more than a photo.
    let (drawing, photo) = ("<svg width=16 height=16></svg>", photo(16));
    assert_eq!(
        toggle(&format!("{drawing} milk <i class=box></i>")),
        "milk ■"
    );
    // Only pages that are loaded have their photos.
    let toggle = |inside: &str| {
        let html =
            format!("<div role=checkbox aria-checked=true style='padding: 0 16px'>{inside}</div>");
        words(&load(&styled(&html), 60).painting.grid)
    };
    assert_eq!(toggle(&format!("{photo} milk {drawing}")), "milk ■");
    assert_eq!(toggle(&format!("milk {photo}")), "milk ■");
}

/// A picture that is not a part of the page itself.
fn photo(size: u32) -> String {
    let svg = "<svg xmlns=%22http://www.w3.org/2000/svg%22 width=%2232%22 height=%2232%22><rect width=%2232%22 height=%2216%22/></svg>";
    let svg = svg.replace(' ', "%20");
    format!("<img width={size} height={size} src='data:image/svg+xml,{svg}'>")
}

#[test]
fn toggles_without_a_place_for_it_have_no_mark() {
    let toggle = |style: &str, inside: &str| {
        rows(&format!(
            "<div role=checkbox aria-checked=true style='{style}'>{inside}</div>"
        ))
        .concat()
    };
    assert_eq!(toggle("width: 16px; border: 1px solid", "5"), "5");
    assert_eq!(toggle("height: 16px", ""), "");
    // The empty cell belongs to something else.
    assert_eq!(toggle("margin-left: 16px", "milk"), "  milk");
}

#[test]
fn a_toggle_gets_one_mark() {
    // The box of the control inside is the one of the toggle.
    let html = "<div role=option aria-checked=true style='padding: 0 24px'><input type=checkbox checked> milk</div>";
    assert_eq!(shown(html), "■ milk");
    let html = "<div role=switch aria-checked=true><label>milk <input type=checkbox checked hidden>
        <i class=track><i class=box></i></i></label></div>";
    assert_eq!(shown(html), "milk ■");
    let html = "<input type=checkbox id=a> <label for=a><i class=box></i> milk</label>";
    assert_eq!(shown(html), "□ milk");
    let html = "<label><i class=track role=switch aria-checked=true style='text-align: right'><i class=box></i></i>
        milk <input type=checkbox checked hidden></label>";
    assert_eq!(shown(html), "■ milk");
    // Some libraries keep a real one beside their own, only for the form.
    let html = "<p style='position: relative'><button class=box role=checkbox aria-checked=true></button>
        <input class=clear type=checkbox aria-hidden=true checked style='width: 16px; height: 16px'></p> milk";
    assert_eq!(shown(html), "■\nmilk");
    // Everything in this track is a box.
    let html = "<label>milk <input type=checkbox checked hidden><i class=track><i class=box></i></i></label>";
    assert_eq!(shown(html), "milk ■");
    let html = "<label>milk <button id=a class=box role=switch aria-checked=true></button> <i class=box></i></label>";
    assert_eq!(shown(html), "milk ■");
}

#[test]
fn labels_show_the_state_of_hidden_controls() {
    for hidden in [
        "style='display: none'",
        "class=cut",
        "class=clear style='width: 0; height: 0'",
    ] {
        let inside = |kind: &str| {
            shown(&format!(
                "<label><input type={kind} {hidden}><i class=track></i> milk</label>"
            ))
        };
        assert_eq!(inside("checkbox"), "□ milk", "{hidden}");
        assert_eq!(inside("'radio' checked"), "● milk", "{hidden}");
        // It can also be somewhere else, and the box can come from a style.
        let style = "<style>label::before { content: ''; display: inline-block; width: 14px;
            height: 14px; border: 1px solid; margin-right: 6px }</style>";
        let beside =
            format!("{style}<input id=a type=checkbox checked {hidden}><label for=a>milk</label>");
        assert_eq!(shown(&beside), "■ milk", "{hidden}");
    }
    // The text of the label is where the page has moved it.
    let moved = "<input id=a type=checkbox class=cut>
        <p style='transform: translate(0, 32px)'><label for=a><i class=box></i> milk</label></p>";
    assert_eq!(shown(moved), "□ milk");
    // A drawing is the box if it is all that there is.
    let html = "<label><input type=checkbox hidden><svg width=16 height=16></svg> milk</label>";
    assert_eq!(shown(html), "□ milk");
}

#[test]
fn labels_that_open_something_have_no_mark() {
    let hidden = "<input id=a type=checkbox class=cut>";
    // A menu, an arrow behind the name of a part, and something with a drawing.
    let labels = [
        (
            "<label for=a class=track><i class=box></i></label> it",
            "it",
        ),
        (
            "<label for=a>Part <i class=box style='width: 8px; height: 8px'></i></label>",
            "Part",
        ),
        (
            "<label for=a>Part <i class=box style='border-width: 0 1px 1px 0'></i></label>",
            "Part",
        ),
        (
            "<label for=a>Part <svg width=16 height=16></svg></label>",
            "Part",
        ),
        ("<label for=a>Part</label>", "Part"),
    ];
    for (label, text) in labels {
        assert_eq!(shown(&format!("{hidden}{label}")), text, "{label}");
    }
    // This one says that it is a button.
    let menu = "<div style='position: relative; height: 32px'>
        <input id=a type=checkbox role=button class=clear style='position: absolute; width: 32px; height: 32px'>
        <label for=a><i class=cut>Main menu</i><i style='display: block; width: 100px; height: 32px'></i></label></div>";
    assert_eq!(shown(menu), "Main menu");
    // This one is cut off, so nothing of it is where it would be.
    let place = "position: absolute; width: 16px; height: 16px; margin: 0";
    let cut = format!(
        "<p style='height: 16px'><input type=checkbox style='{place}; clip: rect(0, 0, 0, 0)'></p>it"
    );
    assert_eq!(shown(&cut), "it");
    let cut = cut.replace("clip: rect(0, 0, 0, 0)", "clip-path: inset(50%)");
    assert_eq!(shown(&cut), "it");
    let hidden = format!(
        "<p style='height: 16px'><input type=checkbox style='{place}; opacity: 0; visibility: hidden'></p>it"
    );
    assert_eq!(shown(&hidden), "it");
    // A control that can be seen always has its mark.
    assert_eq!(
        shown("<input type=checkbox role=button checked> it"),
        "■ it"
    );
}

#[test]
fn boxes_beside_a_control_without_a_label_need_a_role() {
    let page = |role: &str| {
        let input = format!("<input type=checkbox {role} class=clear style='width: 0; height: 0'>");
        shown(&format!("<div>{input}<i class=track></i></div> it"))
    };
    assert_eq!(page("role=switch"), "□\nit");
    assert_eq!(page("role=button"), "it");
    assert_eq!(page(""), "it");
    let html =
        "<div><button role=switch aria-checked=true class=cut></button><i class=track></i></div>";
    assert_eq!(shown(html), "■");
    // What is in the label of something else does not belong to it.
    let html = "<div><input type=checkbox role=switch class=clear style='width: 0; height: 0'>
        <label for=b><i class=track></i></label></div> it";
    assert_eq!(shown(html), "it");
}

#[test]
fn drawings_of_boxes_make_room_for_the_mark() {
    let icon =
        "<svg viewBox='0 0 24 24' width=32 height=32><path d='M3 3h18v18H3z M6 6v12h12V6z'/></svg>";
    let place = "position: absolute; left: 0; top: 0; width: 32px; height: 32px";
    let page = |checked: &str, text: &str| {
        let input =
            format!("<input type=checkbox {checked} style='opacity: 0; margin: 0; {place}'>");
        rows(&format!(
            "<div style='position: relative; height: 32px'>{input}{icon}{text}</div>"
        ))
    };
    let beside = "<b style='position: absolute; left: 40px; top: 0'>milk</b>";
    for (checked, mark) in [("", "□"), ("checked", "■")] {
        let rows = page(checked, beside);
        assert_eq!(rows[0].trim_end(), format!("{mark}    milk"));
        assert_eq!(rows[1], "");
    }
    // A text that is over the drawing stays, and then there is no room.
    let over = "<b style='position: absolute; left: 0; top: 0'>milk</b>";
    assert!(page("", over).concat().contains("milk"));
    assert!(!page("", over).concat().contains('□'));
}

#[test]
fn see_through_controls_have_the_mark_in_the_box_at_their_place() {
    let control = |size: &str| {
        format!(
            "<input type=checkbox style='opacity: 0; margin: 0; position: absolute; left: 0; top: 0; {size}'>"
        )
    };
    let place = "<div style='position: relative; height: 48px'>";
    let boxed = "border: 1px solid; box-sizing: border-box; width: 16px; height: 16px";
    let small = control("width: 48px; height: 48px");
    // Only one mark, and not in the box of something else.
    let html = format!(
        "<i style='display: block; {boxed}'></i>{place}{small}<i style='position: absolute; left: 16px; top: 16px; {boxed}'></i></div>"
    );
    assert_eq!(rows(&html), ["", "", "  □", ""]);
    // One that lies over a whole area says nothing about what is in there.
    let large = control("width: 160px; height: 16px");
    let html = format!(
        "{place}{large}<i style='position: absolute; left: 80px; top: 0; {boxed}'></i></div>"
    );
    assert_eq!(rows(&html)[0], "□");
    // Photos stay as they are, and names are only for those that have no text at all.
    let html = format!("{place}{small}{}</div>", photo(32));
    assert_eq!(words(&load(&html, 40).painting.grid), "");
    let named = "<input type=checkbox aria-label=Milk style='opacity: 0; margin: 0; width: 16px; height: 16px'>";
    assert_eq!(rows(named)[0], "□");
}

#[test]
fn only_drawings_make_room() {
    let blue = [0, 0, 255];
    let toggle = |inside: &str| {
        let toggle = format!(
            "<div role=checkbox aria-checked=true style='position: relative; height: 32px'>{inside}</div>"
        );
        render(&toggle, 40)
    };
    let drawing = "<path d='M3 3h18v18H3z M6 6v12h12V6z'/></svg>";
    let track =
        "position: absolute; left: 16px; top: 0; width: 48px; height: 32px; background: blue";
    // The color of the box stays, also with a drawing that is too small to be shown.
    for inside in [
        "",
        &format!("<svg viewBox='0 0 24 24' width=16 height=32>{drawing}"),
    ] {
        let grid = toggle(&format!("<i style='{track}'>{inside}</i>"));
        assert_eq!(grid.background(2, 0), blue);
        assert_eq!(grid.background(7, 1), blue);
        assert!(grid.to_text().contains("\n  ■"), "{}", grid.to_text());
    }
    // Other drawings stay too, and those with a text.
    let small = "position: absolute; left: 0; top: 0; width: 16px; height: 16px; background: blue";
    let other = "<svg viewBox='0 0 24 24' width=32 height=32 style='position: absolute; left: 80px; top: 0'>";
    let grid = toggle(&format!("<i style='{small}'></i>{other}{drawing}"));
    assert!(
        grid.to_text().trim_end().chars().count() > 10,
        "{}",
        grid.to_text()
    );
    let behind =
        "<svg viewBox='0 0 24 12' width=64 height=32 style='position: absolute; left: 0; top: 0'>";
    let text = "<b style='position: absolute; left: 32px; top: 0'>ab</b>";
    let grid = toggle(&format!("{behind}{drawing}<i style='{small}'></i>{text}"));
    assert!(grid.to_text().contains("ab"), "{}", grid.to_text());
}

#[test]
fn the_mark_is_beside_the_text() {
    // Most of the box is in the row above.
    let html = "<div style='position: relative; height: 48px'>
        <button role=checkbox aria-checked=true style='position: absolute; top: 5px; left: 0; width: 16px;
            height: 16px; border: 1px solid; box-sizing: border-box'></button>
        <span style='position: absolute; top: 16px; left: 24px'>milk</span></div>";
    assert_eq!(rows(html)[..2], ["", "■  milk"]);
    // A box with space around it on all sides has the mark in the middle.
    let html = "<button role=checkbox aria-checked=true style='width: 40px; height: 40px; border: 0; padding: 0; background: none'>";
    assert_eq!(rows(html)[1], "  ■");
    // There is a space between the mark and the text, if there is room for it.
    let html = "<div role=checkbox aria-checked=true style='padding-left: 24px'>milk</div>";
    assert_eq!(rows(html)[0], " ■ milk");
    let html = "<div role=checkbox aria-checked=true style='padding-left: 8px'>milk</div>";
    assert_eq!(rows(html)[0], "■milk");
    assert_eq!(
        rows("<div role=checkbox aria-checked=true>milk</div>")[0],
        "milk"
    );
    let html = "tea<span role=checkbox aria-checked=true style='display: inline-block; padding-left: 16px'>milk</span>";
    assert_eq!(rows(html)[0], "tea ■milk");
}

#[test]
fn toggles_without_a_text_have_their_name_beside_them() {
    let switch =
        |more: &str| format!("<button class=track role=switch aria-checked=true {more}</button>");
    assert_eq!(shown(&switch("aria-label='Dark mode'>")), "■ Dark mode");
    assert_eq!(shown(&switch("><i class=cut>Dark mode</i>")), "■ Dark mode");
    let small = "<button role=radio aria-checked=true aria-label=Red
        style='border: 0; padding: 0; width: 16px; height: 16px'></button>";
    assert_eq!(rows(small)[0], "● Red");
    // It is there already.
    let named = switch("aria-label='dark mode'>");
    assert_eq!(shown(&format!("Dark Mode {named}")), "Dark Mode ■");
    assert_eq!(shown(&switch("aria-label=x aria-labelledby=a>")), "■");
    // There is only room on the other side, or none.
    let right = format!("<div style='text-align: right'>{named}</div>");
    assert_eq!(shown(&right), "dark mode ■");
    assert_eq!(shown(&format!("{named}Text")), "■ Text");
    let short = format!("<div style='width: 120px; text-align: right'>{named}<b>Text</b></div>");
    assert_eq!(shown(&short), "■ Text");
    let cut = format!("{named}<span style='margin-left: 72px'>Text</span>");
    assert_eq!(shown(&cut), "■ dark m… Text");
    let long = "aria-label='What pages can say about how they look, and what they do all day long'";
    let long = switch(&format!("{long} style='position: absolute; right: 0'>"));
    let long = shown(&format!("<div style='position: relative'>Text{long}</div>"));
    assert_eq!(
        long,
        "Text What pages can say about how they look, and wha… ■"
    );
    // The text can be in another row.
    let below = "<div role=switch aria-checked=true style='width: 160px'>
        <i class=track style='display: block'></i><p>Dark mode</p></div>";
    assert_eq!(shown(below), "■\nDark mode");
}

#[test]
fn names_of_icons_do_not_touch_the_text_before_them() {
    let page = |width: usize, more: &str| {
        let style =
            format!("display: inline-block; width: {width}px; height: 16px; vertical-align: top");
        rows(&format!(
            "Find<a href=x aria-label='Settings' style='{style}'></a>{more}"
        ))
        .swap_remove(0)
    };
    assert_eq!(page(64, ""), "Find Settings");
    assert_eq!(page(64, "it"), "Find Settin…it");
    // There would not be enough left of this one.
    assert_eq!(page(48, "it"), "FindSetti…it");
}

#[test]
fn what_covers_a_toggle_also_covers_its_mark() {
    let page = |over: &str| {
        shown(&format!(
            "<div style='position: relative; height: 96px'>
                <p><button class=box role=checkbox aria-checked=true></button></p>
                <p><label><input type=checkbox class=cut><i class=track></i> milk</label></p>{over}</div>"
        ))
    };
    assert_eq!(page(""), "■\n□ milk");
    let cover = |color: &str| {
        page(&format!(
            "<div style='position: absolute; inset: 0; background: {color}'></div>"
        ))
    };
    assert_eq!(cover("#eee"), "");
    assert_eq!(cover("rgb(0 0 0 / .2)"), "■\n□ milk");
    // These are behind it or somewhere else.
    let beside = page(
        "<div style='position: absolute; top: 40px; width: 100%; height: 40px; background: #eee'></div>",
    );
    assert_eq!(beside, "■\n□ milk");
    let behind = "<div style='height: 64px; background: #eee'><button class=box role=checkbox aria-checked=true></button> it";
    assert_eq!(shown(behind), "■ it");
    // What a page draws for a control is not something that covers it.
    let tile = "<label style='position: relative; display: block; height: 64px'>
        <input type=checkbox class=clear style='position: absolute; width: 16px; height: 16px'>
        <i style='position: relative; display: block; height: 64px; background: #eee'></i></label>";
    assert_eq!(shown(tile), "□");
}

#[test]
fn marks_can_be_picked() {
    let uses = |html: &str| {
        let page = open(html, 40);
        let grid = &page.painting.grid;
        let text = grid.to_text();
        let (row, line) = text
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(['□', '■']))
            .unwrap();
        let col = line.chars().position(|c| "□■".contains(c)).unwrap();
        let action = grid
            .action_at(row, col)
            .map(|id| &page.painting.actions[id as usize]);
        matches!(action, Some(Action::Use(_)))
    };
    // So can the cells beside it that a drawing had before, and the name.
    let page = open(
        "<label style='position: relative'><input type=checkbox hidden aria-label='Dark mode'>
        <svg viewBox='0 0 24 24' width=32 height=32><path d='M3 3h18v18H3z'/></svg></label>",
        40,
    );
    let grid = &page.painting.grid;
    let row = grid
        .to_text()
        .lines()
        .position(|line| line.contains("□"))
        .unwrap();
    assert_eq!(grid.text_in(row, 0..14), " □   Dark mode");
    for col in [0, 1, 3, 13] {
        assert!(grid.action_at(row, col).is_some(), "{col}");
    }
    let track =
        "<i style='display: inline-block; width: 48px; height: 16px; background: #ccc'></i>";
    assert!(uses(&format!(
        "<label><input type=checkbox hidden>{track} milk</label>"
    )));
    assert!(uses(
        "<input type=checkbox style='opacity: 0; width: 16px; height: 16px'> milk"
    ));
    let input = "<input type=checkbox role=switch style='opacity: 0; width: 0; height: 0'>";
    assert!(uses(&format!("<div>{input}{track}</div>")));
    // Without scripts, nothing happens to this one.
    assert!(!uses(
        "<button type=button role=checkbox aria-checked=true style='width: 16px; height: 16px'>"
    ));
}
