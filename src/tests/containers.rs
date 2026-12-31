//! Styles that depend on the size of the box that something is in (container queries).

use std::fmt::Write;

use blitz_dom::NodeId;

use super::*;

/// A box that others can ask for its width, with this in it.
fn wide(cols: usize, content: &str) -> String {
    let width = cols * 8;
    format!("<div style='container-type:inline-size;width:{width}px'>{content}</div>")
}

/// Which of these questions containers with this style answer with yes. Each has 40 by 5 cells.
fn answers<'a>(style: &str, questions: &[&'a str]) -> Vec<&'a str> {
    let one = |question: &&&str| {
        let html = format!(
            "<style>.box {{ width: 320px; height: 80px; {style} }} b {{ display: none }}
            @container {question} {{ b {{ display: block }} }}</style>
            <div class=box><b>yes</b></div>"
        );
        lines(&html, 80).concat().trim() == "yes"
    };
    questions.iter().filter(one).copied().collect()
}

#[test]
fn styles_depend_on_the_size_of_containers() {
    let questions = [
        "(width > 300px)",
        "(width > 320px)",
        "(width >= 20rem)",
        "(200px < width <= 320px)",
        "(min-width: 320px)",
        "(max-width: 200px)",
        "(inline-size: 320px)",
        "not (width > 320px)",
        "(width > 300px) and (width < 330px)",
        "(width > 400px) or (width < 330px)",
        "(height = 80px)",
        "(block-size > 80px)",
        "(aspect-ratio > 3)",
        "(orientation: landscape)",
        "(width > 300px) and (unknown: 1)",
        "(color)",
        "one (width > 300px)",
        "two (width > 300px)",
        "one two (width > 300px)",
        "three (width > 300px)",
        "none (width > 300px)",
        "one",
        "three",
        "style(--mood: good)",
        "style(--mood: bad)",
    ];
    let wide = [
        "(width > 300px)",
        "(width >= 20rem)",
        "(200px < width <= 320px)",
        "(min-width: 320px)",
        "(inline-size: 320px)",
        "not (width > 320px)",
        "(width > 300px) and (width < 330px)",
        "(width > 400px) or (width < 330px)",
    ];
    assert_eq!(answers("container-type: inline-size", &questions), wide);
    let both = answers("container-type: size", &questions);
    let high = [
        "(height = 80px)",
        "(aspect-ratio > 3)",
        "(orientation: landscape)",
    ];
    assert_eq!(both, [&wide[..], &high].concat());
    let named = answers("container: one two / inline-size", &questions);
    let names = ["one (width > 300px)", "two (width > 300px)", "one"];
    assert_eq!(named, [&wide[..], &names].concat());
    // Not all questions are about sizes.
    let other = answers("container-name: one; --mood: good", &questions);
    assert_eq!(other, ["one", "style(--mood: good)"]);
    // The size is the one of the content.
    let edges = "container-type: size; padding: 16px 8px; border: solid; border-width: 0 16px 0 0";
    let sizes = ["(width = 288px)", "(height = 48px)", "(width = 320px)"];
    assert_eq!(
        answers(&format!("{edges}; box-sizing: border-box"), &sizes),
        sizes[..2]
    );
}

#[test]
fn only_boxes_of_their_own_are_containers() {
    let questions = ["(width >= 0px)", "(width < 0px)"];
    let box_ = |display: &str| {
        let style = format!("container-type: inline-size; display: {display}");
        answers(&style, &questions)
    };
    for display in ["block", "inline-block", "flex", "inline-grid", "list-item"] {
        assert_eq!(box_(display), questions[..1], "{display}");
    }
    for display in ["inline", "contents", "table", "table-cell"] {
        assert_eq!(box_(display), [""; 0], "{display}");
    }
}

#[test]
fn the_nearest_container_answers() {
    let style = "<style>u, i, b { display: none }
        @container (width > 200px) { u { display: inline } }
        @container out (width > 200px) { i { display: inline } }
        @container (height > 1px) { b { display: inline } }
        .out { container: out / inline-size; width: 240px }
        .in { container: in / inline-size; width: 160px }</style>";
    let html = format!(
        "{style}<div class=out><div><u>near</u> <i>out</i> <b>never</b></div>\
        <div class=in><u>near</u> <i>out</i></div>end</div>"
    );
    assert_eq!(lines(&html, 60), ["near out", "out", "end"]);
    // A container does not ask itself, but what styles put into it does.
    let html = "<style>.box { container-type: inline-size; width: 240px }
        .box::before { content: 'narrow ' }
        @container (width > 200px) { .box { display: none } .box::before { content: 'wide ' } }</style>
        <div class=box>text</div>";
    assert_eq!(lines(html, 60), ["wide text"]);
}

#[test]
fn containers_can_depend_on_others() {
    // Each is as wide as the one around it says.
    let html = "<style>div { container-type: inline-size; width: 80px }
        @container (width: 80px) { .b { width: 160px } }
        @container (width: 160px) { .c { width: 240px } }
        @container (width: 240px) { .d { width: 320px } }
        @container (width: 320px) { b { display: none } }</style>
        <div><div class=b>b<div class=c>c<div class=d>d<b>never</b></div></div></div></div>";
    assert_eq!(lines(html, 60), ["b", "c", "d"]);
}

#[test]
fn lengths_can_be_parts_of_containers() {
    let html = |unit: &str| {
        format!(
            "<style>.box {{ width: 400px; height: 160px; container-type: size }}
            .in {{ width: 240px; container-type: inline-size }}</style><div class=box>
            <div class=in><div style='width: 50{unit}; text-align: right'>x</div></div></div>"
        )
    };
    let cols = |unit: &str| lines(&html(unit), 100)[0].len();
    // The one in between does not say how high it is.
    let expected = [
        ("cqw", 15),
        ("cqi", 15),
        ("cqh", 10),
        ("cqb", 10),
        ("cqmin", 10),
        ("cqmax", 15),
    ];
    for (unit, expected) in expected {
        assert_eq!(cols(unit), expected, "{unit}");
    }
    // Without a container it is the window.
    let html = "<div style='width: 50cqw; text-align: right'>x</div>\
        <div style='width: min(25cqi, 80px); text-align: right'>y</div>";
    assert_eq!(
        lines(html, 60),
        [format!("{:>30}", "x"), format!("{:>10}", "y")]
    );
}

#[test]
fn containers_are_as_wide_as_without_their_content() {
    let style = "<style>.box { container-type: inline-size } b { display: none }
        @container (width > 72px) { b { display: inline } }</style>";
    let page = |html: &str| lines(&format!("{style}{html}"), 40);
    // Both columns stay equal, whatever is in them.
    let grid = "<div style='display: grid; grid-template-columns: 1fr 1fr'>\
        <div class=box>aaaaaaaaaaaaaaaaaaaaaaaaa<b>+</b></div><div class=box>b<b>+</b></div></div>";
    let grid = page(grid);
    assert_eq!(grid.len(), 1);
    assert_eq!(grid[0].find("b+"), Some(20));
    // What says how wide it is, or gets a width from the box around it, has that one.
    let rows = [
        "<div class=box>a<b>+</b></div>",
        "<div class=box style='float: left; width: 80px'>a<b>+</b></div>",
        "<div class=box style='display: inline-block; min-width: 80px'>a<b>+</b></div>",
        "<div class=box style='display: inline-block; height: 16px; aspect-ratio: 5'>a<b>+</b></div>",
        "<div class=box style='position: absolute; left: 0; right: 0'>a<b>+</b></div>",
        "<div style='display: flex'><div class=box style='flex: 1'>a<b>+</b></div></div>",
        "<div style='display: flex'><div class=box style='padding-left: 80px'>a</div></div>",
        "<div style='columns: 2'><div class=box>a<b>+</b></div></div>",
        "<table style='width: 100%'><tr><td><div class=box>a<b>+</b></div></table>",
    ];
    for html in rows {
        let has_room = !html.contains("padding");
        assert_eq!(page(html)[0].contains("a+"), has_room, "{html}");
    }
    // What is in it does not keep it from becoming narrower.
    let html = "<div style='display: flex; width: 160px'><div class=box style='width: 160px'>aaaaaaaaaaaaaaa</div>\
        <div style='flex: none; width: 80px'>next</div></div>";
    assert_eq!(page(html)[0].find("next"), Some(10));
    // Otherwise it has none.
    let html = "<div style='float: left; margin-left: 40px' class=box>a b<b>+</b></div>";
    assert_eq!(page(html), ["     a", "     b"]);
    let html = "<div style='float: left; padding: 0 16px; max-width: 24px' class=box>a b</div>";
    assert_eq!(page(html), ["  a", "  b"]);
}

#[test]
fn containers_are_as_wide_as_empty_boxes() {
    let around = [
        "display: block",
        "float: left",
        "position: absolute",
        "display: inline-block",
        "display: table",
        "display: flex",
        "display: flex; width: 40px",
        "display: flex; flex-direction: column",
        "display: flex; flex-direction: column; align-items: start",
        "display: grid",
        "display: grid; justify-items: start",
        "display: grid; grid-template-columns: auto auto",
        "display: grid; grid-template-columns: max-content",
    ];
    let kinds = [
        "display: block",
        "display: flow-root",
        "display: inline-block",
        "display: flex",
        "display: grid",
        "float: left",
        "position: absolute",
        "flex: none",
        "justify-self: center",
    ];
    let widths = [
        "",
        "width: 50%",
        "width: stretch",
        "width: fit-content",
        "width: min-content",
        "min-width: 50%",
        "min-width: 80px; padding-left: 16px",
        "min-width: 80px; padding-left: 16px; box-sizing: border-box",
        "min-width: 80px; max-width: 40px",
        "max-width: 40px; padding: 0 16px",
        "width: 80px; min-width: 120px",
    ];
    let mut html = String::from(
        "<!doctype html><style>section { display: flow-root; position: relative } i { display: block }</style>",
    );
    let mut all = Vec::new();
    for around in around {
        for kind in kinds {
            for width in widths {
                let style = format!("{kind}; {width}");
                write!(
                    html,
                    "<section><div style='{around}'><i style='{style}; container-type: inline-size'>text texts\
                    <hr style='width: 300px'></i></div></section>\
                    <section><div style='{around}'><i style='{style}'></i></div></section>"
                )
                .unwrap();
                all.push(format!("{style} in {around}"));
            }
        }
    }
    let mut doc = page::parse_still(&html.into(), page::viewport(60, 40), None, None, "");
    doc.resolve_at_time_origin();
    let width = |id: &NodeId| doc.get_node(*id).unwrap().final_layout().size.width;
    let widths = |selector: &str| -> Vec<f32> {
        doc.query_selector_all(selector)
            .unwrap()
            .iter()
            .map(width)
            .collect()
    };
    let (boxes, containers) = (widths("section > div"), widths("i"));
    assert_eq!(containers.len(), 2 * all.len());
    for (index, what) in all.iter().enumerate() {
        let (full, empty) = (2 * index, 2 * index + 1);
        assert_eq!(containers[full], containers[empty], "{what}");
        assert_eq!(boxes[full], boxes[empty], "around {what}");
    }
}

#[test]
fn containers_keep_floats_and_margins_inside() {
    let page = |class: &str| {
        let html = format!(
            "<style>.box {{ container-type: inline-size }}</style><div class={class}>\
            <p style='margin: 16px 0'>one</p><b style='float: left'>float</b></div>two"
        );
        render(&html, 40).to_text()
    };
    assert_eq!(page("other").trim_end(), "\none\n\nfloattwo");
    assert_eq!(page("box").trim_end(), "\none\n\nfloat\ntwo");
    // What has a fixed place in the window keeps it.
    let html = "<br><div style='container-type: size; height: 32px; margin-left: 80px'>\
        <b style='position: fixed; left: 0; top: 0'>fixed</b><i style='position: absolute; left: 0'>x</i></div>";
    assert_eq!(lines(html, 40), ["fixed", "x"]);
}

#[test]
fn components_can_be_containers() {
    let tree = "<style>:host { display: block; container-type: inline-size } b { display: none }
        @container (width > 200px) { b { display: inline } ::slotted(i) { display: none } }</style>
        <b>wide </b><slot></slot>";
    let html = |cols: usize| {
        let card =
            format!("<x-a><template shadowrootmode=open>{tree}</template>one<i> two</i></x-a>");
        format!("<div style='width: {}px'>{card}</div>", cols * 8)
    };
    assert_eq!(lines(&(html(30) + &html(20)), 60), ["wide one", "one two"]);
    // Slots are around what is in them.
    let html =
        "<style>u { display: none } @container (width: 80px) { u { display: inline } }</style>
        <x-a><template shadowrootmode=open><div style='container-type: inline-size; width: 80px'>
        <slot></slot></div></template>one<u> two</u></x-a>";
    assert_eq!(lines(html, 60), ["one two"]);
}

#[test]
fn rules_for_containers_can_be_anywhere() {
    let html = format!(
        "<style>i {{ display: none }}
        @media all {{ @container (width: 80px) {{ .a {{ display: inline }} }} }}
        .b {{ @container (width: 80px) {{ display: inline }} }}
        @container (width: 80px) {{ @supports (width: 1cqw) {{ .c {{ display: inline }} }} }}
        @container (width: 80px) {{ @container (width > 40px) {{ .d {{ display: inline }} }} }}
        @container (width: 80px) {{ @container (width > 80px) {{ .e {{ display: inline }} }} }}
        @container {{ i {{ display: inline }} }}
        @container (width: 80px), (width: 10px) {{ .f {{ display: inline }} }}</style>{}",
        wide(
            10,
            "<i class=a>a</i><i class=b>b</i><i class=c>c</i><i class=d>d</i><i class=e>e</i><i class=f>f</i>"
        )
    );
    assert_eq!(lines(&html, 40), ["abcdf"]);
}

#[test]
fn pages_come_to_rest_in_the_end() {
    // The box is higher than it is wide once its text is there, and then the text is gone.
    let html = "<style>.box { container-type: size; width: 80px } b { display: none }
        @container (height < 32px) { b { display: block; height: 80px } }</style>
        <div class=box>text<b>more</b></div>end";
    let shown = lines(html, 40);
    assert_eq!(shown.first().map(String::as_str), Some("text"));
    assert_eq!(shown.last().map(String::as_str), Some("end"));
}
