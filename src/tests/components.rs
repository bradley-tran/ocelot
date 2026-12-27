//! Components that are written in the HTML of a page, with their shadow trees and styles.

use super::*;

/// A component with this in its shadow tree, and this in itself.
fn component(name: &str, tree: &str, content: &str) -> String {
    format!("<{name}><template shadowrootmode=open>{tree}</template>{content}</{name}>")
}

/// The texts of a page that have a color, with its name.
fn colored(html: &str) -> Vec<String> {
    const COLORS: [(&str, &str); 4] = [
        ("255;0;0", "red"),
        ("0;0;255", "blue"),
        ("0;255;0", "lime"),
        ("0;0;0", "black"),
    ];
    let html = format!("<style>p {{ margin: 0 }}</style>{html}");
    let ansi = render(&html, 40).to_ansi();
    let texts = ansi.split("\x1b[").filter_map(|part| {
        let (style, text) = part.split_once('m')?;
        let (_, color) = style.split_once("38;2;")?;
        let (_, name) = COLORS
            .iter()
            .find(|(color_, _)| color.starts_with(color_))?;
        Some(format!("{name}: {}", text.trim()))
    });
    texts.filter(|text| !text.ends_with(": ")).collect()
}

#[test]
fn trees_in_the_html_are_shown() {
    let card = "<b>[<slot name=title>No title</slot>]</b><div><slot></slot></div>end";
    let html = [
        component(
            "x-card",
            card,
            "text <i slot=title>Title</i>more<u slot=gone>never</u>",
        ),
        // These can be in others, and hand on what they get.
        component(
            "x-outer",
            &component(
                "x-inner",
                "(<slot name=b></slot>)",
                "<slot name=a slot=b></slot>",
            ),
            "<i slot=a>passed on</i>never",
        ),
        // Scripts could not look into this one.
        "<section>never<template shadowrootmode=closed>closed</template></section>".into(),
        // What is in the tree comes first in the HTML, but not everybody does that.
        "<p>inside<template shadowrootmode=open>before <slot></slot> after</template></p>".into(),
    ];
    let shown = [
        "[Title]",
        "text more",
        "end",
        "(passed on)",
        "closed",
        "before inside after",
    ];
    assert_eq!(lines(&html.join(""), 40), shown);
}

#[test]
fn trees_stay_in_their_elements() {
    // The link ends too early, so that the parser puts what is in the box into a second one.
    let html =
        "<a href=/x><div><template shadowrootmode=open>[<slot></slot>]</template>one</a> two</div>";
    assert_eq!(lines(html, 40), ["[one two]"]);
}

#[test]
fn some_templates_are_no_shadow_trees() {
    let tree = "<template shadowrootmode=open>tree</template>";
    for (html, shown) in [
        ("<div><template>never</template>text</div>", "text"),
        (
            "<div><template shadowrootmode=other>never</template>text</div>",
            "text",
        ),
        // Only some elements can have one, and only one.
        (&*format!("<em>{tree}text</em>"), "text"),
        (
            &*format!("<div>{tree}<template shadowrootmode=open>never</template>text</div>"),
            "tree",
        ),
        // It is not a part of the page.
        (
            &*format!("<template><div>{tree}</div></template>text"),
            "text",
        ),
        // This one is in the head of the page, and the other one is not.
        (&*format!("{tree}text"), "text"),
        (&*format!("<body>{tree}text"), "tree"),
    ] {
        assert_eq!(lines(html, 40), [shown], "{html}");
    }
}

#[test]
fn trees_have_styles_of_their_own() {
    let style = "<style>b { color: red } :host { color: blue } :host(.other) { color: lime }
        ::slotted(i) { color: red }</style>";
    let tree = format!("{style}<b>bold</b><p>own</p><slot></slot>");
    let html = [
        "<style>b, p, .a { color: lime }</style><b>page</b>",
        &component("x-a", &tree, "text<br><i>slot</i><br><b>content</b>"),
        &component("x-a class=other", &tree, "text"),
        "<b>end</b>",
    ];
    assert_eq!(
        colored(&html.join("")),
        [
            "lime: page",
            "red: bold",
            "blue: own",
            "blue: text",
            "red: slot",
            "lime: content",
            "red: bold",
            "lime: own",
            "lime: text",
            "lime: end",
        ]
    );
}

#[test]
fn pages_can_style_parts_of_components() {
    let inner = component(
        "x-in",
        "<b part='one two'>one</b><p part=three>three</p>",
        "",
    );
    let inner = inner.replacen("<x-in>", "<x-in exportparts='one, three: other'>", 1);
    let tree = format!("<p part=two>two</p>{inner}<p class=two>none</p>");
    let html = format!(
        "<style>x-out::part(two) {{ color: red }} x-out::part(one) {{ color: blue }}
        x-out::part(three), x-in::part(one) {{ color: red }} ::part(other) {{ color: lime }}</style>{}",
        component("x-out", &tree, "")
    );
    assert_eq!(
        colored(&html),
        ["red: two", "blue: one", "lime: three", "black: none"]
    );
}

#[test]
fn styles_come_through_slots() {
    // A button has its color inside of the component, where the page cannot see it.
    let button =
        "<style>div { color: red; text-transform: uppercase } slot { font-weight: bold }</style>
        <div><slot></slot></div>";
    let html = component("x-button", button, "<i>go</i> on");
    assert_eq!(colored(&html), ["red: GO", "red: ON"]);
    let ansi = render(&html, 20).to_ansi();
    assert!(ansi.contains("\x1b[0;1;3;"), "{ansi:?}");

    // Variables come the same way, and also into the trees.
    let html = format!(
        "<style>x-a {{ --color: red }} i {{ color: var(--color) }}</style>{}",
        component(
            "x-a",
            "<style>div { --color: blue } b { color: var(--color) }</style><b>own</b><div><slot></slot></div>",
            "<i>slot</i>"
        )
    );
    assert_eq!(colored(&html), ["red: own", "blue: slot"]);

    // What is at the top of a tree can also ask for what the component has.
    let html = component(
        "x-a style='display:block;padding-left:32px'",
        "<style>div { padding-left: inherit }</style><div>text</div>",
        "",
    );
    assert_eq!(render(&html, 40).to_text(), "        text\n");
}

#[test]
fn selectors_do_not_see_trees() {
    let html = format!(
        "<style>x-a > i:first-child, body > :last-child i {{ color: red }} x-a:empty {{ display: none }}
        x-a b, x-a > ocelot-shadow, :not(x-a) > u {{ color: lime }}</style>{}<div>{}</div>",
        component("x-a", "<b>tree</b> <slot></slot>", "<i>first</i> <i>second</i>"),
        component(
            "x-a",
            "<style>p:first-of-type { color: blue } div p, body p, x-a p { color: lime } :host > u { color: red }</style>
            <p>one</p><p>two</p><u>three</u>",
            ""
        )
    );
    assert_eq!(
        colored(&html),
        ["black: tree", "red: first", "black: second"]
    );
    let html = html.replace("x-a:empty", "x-b:empty");
    assert_eq!(
        colored(&html)[3..],
        ["blue: one", "black: two", "red: three"]
    );
    // This is for all elements, but a tree is none.
    let html = format!(
        "<style>body * {{ display: block; padding-left: 16px }}</style>{}",
        component("x-a", "tree", "")
    );
    assert_eq!(render(&html, 40).to_text(), "  tree\n");
}

#[test]
fn text_in_trees_has_the_size_of_cells() {
    let style = "b, i { font-size: 40px } b::before { content: 'before '; font-size: 60px }";
    let html = component(
        "x-a",
        &format!("<style>{style}</style><b>two</b> <i>three</i> <slot></slot>"),
        "four",
    );
    assert_eq!(lines(&html, 40), ["before two three four"]);
}

#[test]
fn trees_load_their_stylesheets() {
    let tree = "<link rel=stylesheet href=/a.css><style>@import '/b.css'; u { display: none }</style>\
        <b>never</b><i>never</i><u>never</u>shown";
    let html = component("x-a", tree, "") + "<b>bold</b>";
    let page = format!("200 OK\r\nContent-Type: text/html\r\n\r\n{html}");
    let (server, _) = serve_with(move |request| match request.split(' ').nth(1) {
        Some("/") => page.clone(),
        Some("/a.css") => "200 OK\r\nContent-Type: text/css\r\n\r\nb { display: none }".into(),
        _ => "200 OK\r\nContent-Type: text/css\r\n\r\ni { display: none }".into(),
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let loading = page::Loader::forgetful().load(Request::get(server), manner(40));
    let page = runtime.block_on(loading).unwrap();
    assert_eq!(page.painting.grid.to_text().trim(), "shownbold");
}

#[test]
fn stylesheets_of_trees_follow_the_window() {
    let html = component(
        "x-a",
        "<style>@media (max-width: 200px) { b { display: none } } @supports (color: red) { i { display: none } }</style>
        <style media='(min-width: 200px)'>u { display: none }</style><b>wide</b><i>never</i><u>narrow</u>",
        "",
    );
    let mut page = open(&html, 40);
    assert_eq!(page.painting.grid.to_text().trim(), "wide");
    page.refit(20, 40, 0).unwrap();
    assert_eq!(page.painting.grid.to_text().trim(), "narrow");
    page.refit(40, 40, 0).unwrap();
    assert_eq!(page.painting.grid.to_text().trim(), "wide");
}

#[test]
fn only_scripts_define_components() {
    // Pages often say what they look like until then.
    let html = "<style>:not(:defined) { color: red } p:defined, x-b:defined { color: lime }</style>
        <x-a>one</x-a><br><x-b>two</x-b><p>three</p>";
    assert_eq!(colored(html), ["red: one", "red: two", "lime: three"]);
}

#[test]
fn everything_in_components_can_be_read() {
    // Areas in components scroll what is in their slots.
    let html = component(
        "x-a",
        "<style>div { height: 32px; overflow: auto }</style><div><slot></slot></div>end",
        "<p>one</p><p>two</p><p>three</p>",
    );
    assert_eq!(lines(&html, 20), ["one", "two", "three", "end"]);

    // Their lines wrap although nothing outside can say that.
    let html = component(
        "x-a",
        "<style>:host, b { white-space: nowrap }</style><b>one two three</b> <slot></slot>",
        "four five six",
    );
    assert_eq!(lines(&html, 9), ["one two", "three", "four five", "six"]);
}

#[test]
fn styles_of_components_are_not_their_text() {
    let table = |first: &str| {
        format!(
            "<table><tr><th>Name<th>First year<th>Second year<th>Third year<tr><td>{first}<td>1111<td>2222<td>3333
            <tr><td>Beta<td>4444<td>5555<td>6666</table>"
        )
    };
    let style = "i { color: red } ".repeat(200);
    let cell = component(
        "x-a",
        &format!("<style>{style}</style><slot></slot>"),
        "Alpha",
    );
    // A table with that much text in a cell would only put the parts of the page next to each other.
    for cols in [16, 20] {
        assert_eq!(lines(&table(&cell), cols), lines(&table("Alpha"), cols));
    }
}
