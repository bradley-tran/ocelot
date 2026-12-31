//! Compares what layouts look like after a change with what they would look like if they were new.

use std::fmt::Write;

use blitz_dom::{BaseDocument, Node, NodeId, QualName, local_name, ns};
use blitz_traits::net::{NetHandler, NetProvider};

use super::*;
use crate::page::viewport;
use crate::paint;
use crate::slots::{SHADOW, Slots};

const TAGS: [&str; 15] = [
    "div", "div", "div", "section", "p", "span", "b", "ul", "ol", "table", "table", "button",
    "input", "textarea", "hr",
];

/// The elements that can be in another one, so that there are whole tables and lists.
fn tag_inside(parent: &str, number: usize) -> &'static str {
    match parent {
        "table" => ["tr", "tr", "tr", "caption", "tbody"][number % 5],
        "tbody" => "tr",
        "tr" => ["td", "td", "th"][number % 3],
        "ul" | "ol" => "li",
        "p" | "span" | "b" | "button" => ["span", "b"][number % 2],
        _ => TAGS[number % TAGS.len()],
    }
}

/// Everything that has a meaning for boxes and texts, except what the stylesheet of all pages fixes.
const STYLES: [(&str, &[&str]); 64] = [
    (
        "display",
        &[
            "block",
            "inline",
            "inline-block",
            "none",
            "flex",
            "grid",
            "contents",
            "table",
            "flow-root",
            "list-item",
            "inline-flex",
            "table-cell",
        ],
    ),
    ("float", &["left", "right", "none"]),
    ("float", &["left", "right", "none"]),
    ("clear", &["both", "left", "none"]),
    (
        "position",
        &["static", "relative", "absolute", "fixed", "sticky"],
    ),
    ("right", &["auto", "8px"]),
    ("bottom", &["auto", "0"]),
    ("z-index", &["auto", "0", "1", "-1"]),
    (
        "transform",
        &[
            "none",
            "translate(50%, 16px)",
            "translateX(16px)",
            "rotate(30deg)",
            "scale(0.5) rotate(180deg)",
        ],
    ),
    (
        "clip-path",
        &[
            "none",
            "inset(50%)",
            "inset(16px round 24px)",
            "circle()",
            "polygon(0 0, 100% 0, 0 100%)",
        ],
    ),
    ("opacity", &["1", "0.5"]),
    ("filter", &["none", "invert(1)", "opacity(0)"]),
    ("contain", &["none", "layout", "size"]),
    ("container-type", &["normal", "inline-size", "size"]),
    ("left", &["auto", "8px", "40px"]),
    ("top", &["auto", "16px", "32px"]),
    ("width", &["auto", "80px", "200px", "50%", "max-content"]),
    ("height", &["auto", "32px", "80px", "50%"]),
    ("min-width", &["auto", "160px"]),
    ("max-width", &["none", "80px", "50%"]),
    ("min-height", &["auto", "64px"]),
    ("max-height", &["none", "32px"]),
    (
        "margin",
        &["0", "16px", "16px auto", "-16px 0", "0 0 32px 8px"],
    ),
    ("padding", &["0", "8px", "16px 0"]),
    (
        "border",
        &["none", "8px solid", "1px solid", "3px dashed red"],
    ),
    (
        "border-bottom",
        &["0", "1px solid green", "20px solid blue"],
    ),
    ("border-radius", &["0", "16px", "50%"]),
    (
        "border-image",
        &["none", "linear-gradient(red, blue) 8 fill / 8px / 8px"],
    ),
    ("white-space", &["normal", "nowrap", "pre", "pre-wrap"]),
    ("text-align", &["left", "center", "right"]),
    (
        "vertical-align",
        &["baseline", "top", "middle", "bottom", "sub"],
    ),
    ("overflow", &["visible", "hidden", "auto"]),
    ("word-break", &["normal", "break-all"]),
    ("overflow-wrap", &["normal", "anywhere"]),
    ("text-transform", &["none", "uppercase"]),
    ("text-indent", &["0", "32px"]),
    ("letter-spacing", &["normal", "8px"]),
    ("word-spacing", &["normal", "8px"]),
    ("line-height", &["normal", "32px"]),
    ("direction", &["ltr", "rtl"]),
    ("order", &["0", "1", "-1"]),
    ("flex", &["none", "1", "0 0 80px"]),
    ("flex-direction", &["row", "column", "row-reverse"]),
    ("flex-wrap", &["nowrap", "wrap"]),
    ("align-items", &["normal", "center", "baseline", "end"]),
    ("justify-content", &["normal", "center", "space-between"]),
    ("align-content", &["normal", "center"]),
    ("gap", &["0", "16px"]),
    ("grid-template-columns", &["none", "1fr 1fr", "80px auto"]),
    (
        "box-shadow",
        &[
            "none",
            "0 0 0 1px red",
            "0 1px 3px #888",
            "inset 0 -16px blue",
            "8px 16px red",
        ],
    ),
    ("box-sizing", &["content-box", "border-box"]),
    ("visibility", &["visible", "hidden"]),
    ("columns", &["auto", "2"]),
    (
        "list-style-type",
        &["disc", "decimal", "none", "lower-roman", "'- '"],
    ),
    ("counter-reset", &["none", "n", "n 4", "list-item 2"]),
    (
        "counter-increment",
        &["none", "n", "n -2", "list-item 0", "list-item 2 n"],
    ),
    ("counter-set", &["none", "n 7", "list-item 7"]),
    ("quotes", &["auto", "none", "'<' '>' '(' ')'"]),
    ("list-style-position", &["inside", "outside"]),
    ("aspect-ratio", &["auto", "2"]),
    ("table-layout", &["auto", "fixed"]),
    ("grid-template-columns", &["auto 1fr", "subgrid"]),
    ("grid-template-rows", &["none", "subgrid"]),
    (
        "grid-area",
        &["auto", "span 2 / span 2", "auto / 1 / auto / -1"],
    ),
];

/// Rules for the classes, some of which depend on what else is there.
const RULES: &str = "body { margin: 0 }
    .a::before { content: '>> ' } .b::after { content: 'end'; display: block }
    .c > * { float: left } .c + * { clear: both } .a .b { white-space: nowrap }
    .d { display: flex } .d:has(.a) { flex-direction: column } .d.b::before { content: none }
    .e { width: 50% } .e:empty { height: 32px } .e::before { content: 'x'; position: absolute; right: 0 }
    @media (max-width: 300px) { .e { width: auto; float: right } }
    @container (width > 160px) { .a { padding-left: 10cqw } .b { display: block } }
    @container (width < 100px) { .d { flex-wrap: wrap } .c { width: 24px } }
    .f { content: url(\"data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='40' height='48'/>\") }
    .g::before { content: 'g' url(\"data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='24' height='32'/>\") }
    .a.g::before { content: url(\"data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='24' height='32'/>\") }
    .c.g::before { visibility: hidden }
    .f > .g::after { content: url(gone.svg) / 'gone'; float: right }
    .h { counter-increment: n } .h::before { content: counters(n, '.') ' ' }
    .i::before { content: open-quote; counter-increment: n } .i::after { content: close-quote counter(n, upper-roman) }
    .h.i::before { display: block }
    .h > .i { counter-reset: n } .i > li::marker { content: counter(list-item) ') ' counter(n) ' ' }";

const CLASSES: [&str; 18] = [
    "a", "b", "c", "d", "e", "a b", "b d", "a e", "c d", "f", "g", "a g", "c g", "h", "h", "i",
    "h i", "",
];

/// What decides about numbers and quotation marks.
const ATTRIBUTES: [(&str, &str); 7] = [
    ("value", "5"),
    ("value", ""),
    ("start", "-1"),
    ("start", "9"),
    ("reversed", ""),
    ("type", "a"),
    ("lang", "de"),
];

const WORDS: [&str; 8] = [
    "one",
    "two three",
    "a",
    "margay",
    " ",
    "the ocelot sleeps",
    "x\ny",
    "wildcats",
];

/// What the shadow trees of components have in them. The names of the elements get the number of the component.
const SHADOWS: [&str; 7] = [
    "<style>.a { float: left } :host(.b) { display: flex } ::slotted(.a) { width: 50% }</style><slot id=eN0></slot>",
    "<b id=eN1>only this</b>",
    "one <slot id=eN0 name=s>two <i>three</i></slot><p id=eN1 class=a><slot id=eN2>four</slot></p>",
    "<div id=eN1 style='display: flex'><slot id=eN0></slot><b class=c id=eN2><slot name=s></slot></b></div>",
    "<table><tr><td id=eN1><slot id=eN0></slot><td id=eN2><slot name=s>five</slot></table>",
    "<style>.d + * { clear: both } :host > .a { display: inline } ::slotted(:first-child) { margin: 16px }</style>\
     <slot id=eN0 name=s></slot><div id=eN1 class=d><slot id=eN2></slot><u>six</u></div>",
    "<div id=eN1><ocelot-shadow style='display: contents'>in <b id=eN2><slot></slot></b></ocelot-shadow><slot id=eN0></slot></div>",
];

use Change::{Class, Insert, Move, Place, Remove, Style, Text, Width};

/// What happens to a page. Elements are known by their number.
#[derive(Debug)]
enum Change {
    Style(usize, &'static str, &'static str),
    Text(usize, &'static str),
    Class(usize, &'static str),
    Remove(usize),
    /// Puts an element at the end of another one.
    Move(usize, usize),
    Insert(usize, &'static str, usize, &'static str),
    Width(usize),
    /// Gives an element an attribute, such as a name for a slot or a number.
    Place(usize, &'static str, &'static str),
}

struct Part {
    parent: Option<usize>,
    tag: &'static str,
    class: &'static str,
    style: Vec<(&'static str, &'static str)>,
    /// The text before and after its children.
    texts: [&'static str; 2],
    /// What is in its shadow tree.
    shadow: Option<&'static str>,
    slot: &'static str,
}

struct Case {
    parts: Vec<Part>,
    changes: Vec<Change>,
}

fn random_case(seed: usize, has_components: bool) -> Case {
    let mut seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(7);
    let mut random = |limit: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % limit
    };
    let mut parts: Vec<Part> = Vec::new();
    for index in 0..5 + random(12) {
        let parent = (index > 0 && random(6) > 0).then(|| {
            // Mostly the newest ones, so that some are deep inside others.
            index - 1 - random(index).min(random(index))
        });
        parts.push(Part {
            parent,
            tag: tag_inside(parent.map_or("", |parent| parts[parent].tag), random(30)),
            class: if random(4) > 0 {
                ""
            } else {
                CLASSES[random(CLASSES.len())]
            },
            style: (0..random(4))
                .map(|_| {
                    let (name, values) = STYLES[random(STYLES.len())];
                    (name, values[random(values.len())])
                })
                .collect(),
            texts: [WORDS[random(WORDS.len())], WORDS[random(WORDS.len())]],
            shadow: (has_components && random(3) == 0).then(|| SHADOWS[random(SHADOWS.len())]),
            slot: if has_components && random(3) == 0 {
                "s"
            } else {
                ""
            },
        });
    }
    let count = parts.len();
    let changes = (0..3 + random(12))
        .map(|index| match random(16) {
            0 => Text(random(count), WORDS[random(WORDS.len())]),
            1 => Remove(random(count)),
            2 => Move(random(count), random(count)),
            3 => {
                let to = random(count);
                let tag = tag_inside(parts[to].tag, random(30));
                Insert(to, tag, count + index, WORDS[random(WORDS.len())])
            }
            4 => Width([20, 30, 40, 60][random(4)]),
            5 | 6 => Class(random(count), CLASSES[random(CLASSES.len())]),
            7 => {
                let (name, value) = ATTRIBUTES[random(ATTRIBUTES.len())];
                Place(random(count), name, value)
            }
            _ => {
                let (name, values) = STYLES[random(STYLES.len())];
                Style(random(count), name, values[random(values.len())])
            }
        })
        .collect();
    let mut case = Case { parts, changes };
    if has_components {
        // Half of the changes are about the shadow trees and what is in them.
        for change in &mut case.changes {
            let inside = 1000 + random(count) * 10 + random(3);
            match (random(4), &mut *change) {
                (0, Style(index, ..) | Class(index, _) | Text(index, _) | Remove(index)) => {
                    *index = inside;
                }
                (0, Move(_, to) | Insert(to, ..)) => *to = inside,
                (1, _) => {
                    let place = ["s", "s", "", "other"][random(4)];
                    *change = match random(3) {
                        0 => Place(inside, "name", place),
                        _ => Place(random(count), "slot", place),
                    };
                }
                _ => {}
            }
        }
    }
    case
}

impl Case {
    fn html(&self) -> String {
        let mut html = format!("<!doctype html><style>{RULES}</style><body>");
        for index in 0..self.parts.len() {
            if self.parts[index].parent.is_none() {
                self.write(index, &mut html);
            }
        }
        html
    }

    fn write(&self, index: usize, html: &mut String) {
        let Part {
            tag,
            class,
            style,
            texts,
            shadow,
            slot,
            ..
        } = &self.parts[index];
        let style: String = style
            .iter()
            .map(|(name, value)| format!("{name}:{value};"))
            .collect();
        write!(
            html,
            "<{tag} id=e{index} class='{class}' style='{style}' slot='{slot}'>"
        )
        .unwrap();
        if let Some(shadow) = shadow {
            let shadow = shadow.replace("eN", &format!("e{}", 100 + index));
            write!(
                html,
                "<{SHADOW} style='display:contents'>{shadow}</{SHADOW}>"
            )
            .unwrap();
        }
        html.push_str(texts[0]);
        for child in 0..self.parts.len() {
            if self.parts[child].parent == Some(index) {
                self.write(child, html);
            }
        }
        write!(html, "{}</{tag}>", texts[1]).unwrap();
    }
}

fn element(doc: &BaseDocument, number: usize) -> Option<NodeId> {
    doc.query_selector(&format!("#e{number}")).ok()?
}

fn change(doc: &mut BaseDocument, change: &Change) {
    match *change {
        Style(index, name, value) => {
            if let Some(id) = element(doc, index) {
                doc.mutate().set_style_property(id, name, value);
            }
        }
        Text(index, text) => {
            let Some(id) = element(doc, index) else {
                return;
            };
            let children = doc.mutate().child_ids(id);
            let is_text = |id: &&NodeId| doc.get_node(**id).is_some_and(Node::is_text_node);
            if let Some(id) = children.iter().find(is_text) {
                doc.mutate().set_node_text(*id, text);
            }
        }
        Class(index, class) => {
            if let Some(id) = element(doc, index) {
                let attribute = QualName::new(None, ns!(), local_name!("class"));
                doc.mutate().set_attribute(id, attribute, class);
            }
        }
        Remove(index) => {
            if let Some(id) = element(doc, index) {
                doc.mutate().remove_and_drop_node(id);
            }
        }
        Move(index, to) => {
            let (Some(id), Some(to)) = (element(doc, index), element(doc, to)) else {
                return;
            };
            if crate::dom::around(doc, to).all(|node| node.id != id) {
                doc.mutate().append_children(to, &[id]);
            }
        }
        Insert(to, tag, index, text) => {
            let Some(to) = element(doc, to) else { return };
            let mut mutator = doc.mutate();
            let name = QualName::new(None, ns!(html), tag.into());
            let id = mutator.create_element(name, Vec::new());
            let attribute = QualName::new(None, ns!(), local_name!("id"));
            mutator.set_attribute(id, attribute, &format!("e{index}"));
            let text = mutator.create_text_node(text);
            mutator.append_children(id, &[text]);
            mutator.append_children(to, &[id]);
        }
        Width(cols) => doc.set_viewport(viewport(cols, 40)),
        Place(index, attribute, name) => {
            if let Some(id) = element(doc, index) {
                let attribute = QualName::new(None, ns!(), attribute.into());
                doc.mutate().set_attribute(id, attribute, name);
            }
        }
    }
}

/// All boxes with their places, and the lines of the texts in them.
fn describe(doc: &mut BaseDocument) -> String {
    fn write_box(doc: &BaseDocument, id: NodeId, depth: usize, all: &mut String) {
        let Some(node) = doc.get_node(id) else {
            return;
        };
        let place = node.unrounded_layout();
        let name = crate::dom::attr(node, "id").unwrap_or(crate::dom::tag(node));
        let (at, size) = (place.location, place.size);
        write!(
            all,
            "{:1$}{name} {2}x{3} at {4} {5}",
            "",
            depth * 2,
            size.width,
            size.height,
            at.x,
            at.y
        )
        .unwrap();
        // What is not shown keeps what it had before.
        if node
            .display_style()
            .is_some_and(|display| display.is_none())
        {
            all.push('\n');
            return;
        }
        let text = node
            .element_data()
            .and_then(|element| element.inline_layout_data.as_ref());
        if let Some(text) = text.filter(|_| node.flags.is_inline_root()) {
            for line in text.layout.lines() {
                let metrics = line.metrics();
                let words = text.text.get(line.text_range()).unwrap_or("?");
                write!(
                    all,
                    " | {words:?} {} {}",
                    metrics.offset, metrics.block_min_coord
                )
                .unwrap();
            }
        }
        all.push('\n');
        for id in node.layout_children.borrow().iter().flatten() {
            write_box(doc, *id, depth + 1, all);
        }
    }
    let mut all = String::new();
    write_box(doc, doc.root_element().id, 0, &mut all);
    let ground = paint::Ground::white(40, true);
    let painting = paint::paint(doc, &Default::default(), None, &Default::default(), ground);
    all + &painting.grid.to_text()
}

fn parse(html: &str) -> (BaseDocument, Slots) {
    let mut doc = page::parse_still(
        &html.to_owned().into(),
        page::viewport(40, 40),
        None,
        None,
        "",
    );
    doc.set_net_provider(std::sync::Arc::new(Pictures));
    let mut slots = Slots::default();
    lay_out(&mut doc, &mut slots);
    (doc, slots)
}

fn lay_out(doc: &mut BaseDocument, slots: &mut Slots) {
    let mut roots = doc.query_selector_all(SHADOW).unwrap().into_vec();
    // The parser moves some of them out of tables, but a component only has one.
    let mut hosts = std::collections::HashSet::new();
    roots.retain(|id| hosts.insert(doc.get_node(*id).unwrap().parent));
    slots.fill(doc, roots.into_iter(), |_| true);
    doc.resolve_at_time_origin();
    // The pictures are there now.
    doc.handle_messages();
    doc.resolve_at_time_origin();
}

/// Has the pictures that are in their own address.
struct Pictures;

impl NetProvider for Pictures {
    fn fetch(&self, _: usize, request: blitz_traits::net::Request, handler: Box<dyn NetHandler>) {
        let address = request.url.to_string();
        match crate::net::decode_data(&request.url) {
            Ok((_, body)) => handler.bytes(address, body.into()),
            Err(error) => handler.error(address, error),
        }
    }
}

/// What differs after the changes, if anything does.
fn difference(html: &str, changes: &[Change]) -> Option<String> {
    let mut updated = parse(html);
    let mut renewed = parse(html);
    renewed.0.set_incremental_layout(false);
    for (index, next) in changes.iter().enumerate() {
        for (doc, slots) in [&mut updated, &mut renewed] {
            change(doc, next);
            lay_out(doc, slots);
        }
        let (updated, renewed) = (describe(&mut updated.0), describe(&mut renewed.0));
        if updated != renewed {
            return Some(format!("after change {index}:\n{updated}\nnew:\n{renewed}"));
        }
    }
    None
}

/// Pages that looked wrong after these changes once.
const FOUND: [(&str, &[Change]); 24] = [
    // What a picture hides can change until it is shown again.
    (
        "<ol id=e0 class=f></ol><div id=e1><div id=e3>margaywildcats</div></div>",
        &[Move(3, 0), Class(3, "c d"), Move(3, 1)],
    ),
    (
        "<ul id=e0 class=f><li><hr><div class='a g'></div></ul>",
        &[Class(0, "g")],
    ),
    (
        "<b id=e0 style='transform: translateX(16px)'><b><b style='display: flex'><span id=e7 class=e></span></b></b></b>",
        &[Class(0, "f"), Remove(7)],
    ),
    (
        "<table><tr id=e3><td class='c d'>margay</table>",
        &[Class(3, "f")],
    ),
    // Lines that were beside a box have more room when it is gone.
    (
        "<ul id=e0></ul><section>two three</section>",
        &[Style(0, "float", "left"), Remove(0)],
    ),
    // Texts are built with what decides about their lines.
    (
        "<p id=e0>the ocelot sleeps the ocelot sleeps the ocelot</p>",
        &[Style(0, "white-space", "nowrap")],
    ),
    (
        "<table id=e0><caption id=e1 class=a style='aspect-ratio: 2'>one</caption><td></table>",
        &[
            Style(0, "display", "inline"),
            Style(1, "vertical-align", "bottom"),
        ],
    ),
    // Tables are built with the sizes of their cells.
    (
        "<table id=e0><tr><td>one<td>two</table>",
        &[Style(0, "border-spacing", "16px")],
    ),
    (
        "<table style='width: 80px'><td>margay<td id=e0>the ocelot sleeps</table>",
        &[Style(0, "overflow", "hidden")],
    ),
    (
        "<table id=e0 style='width: 200px'><tr><td>a<td>the ocelot sleeps</table>",
        &[Style(0, "table-layout", "fixed")],
    ),
    // Boxes get other places without a change of their own.
    (
        "<span>the ocelot sleeps the ocelot sleeps</span><span>margay margay</span>",
        &[Width(60)],
    ),
    // What stylesheets add is still there when something else changes, or changes with it.
    (
        "<section id=e0>one</section><button><b class='a b'></b></button>",
        &[Text(0, "two three")],
    ),
    (
        "<p id=e0>one</p><span class='b d' style='display: contents'>two</span>",
        &[Style(0, "padding", "0")],
    ),
    (
        "<p id=e0 class=a>one</p>",
        &[Class(0, "e"), Class(0, "a b")],
    ),
    // Items have the same numbers however often they are counted.
    (
        "<ul id=e0><li id=e1>one<li id=e2>two</ul>",
        &[
            Style(0, "list-style-type", "decimal"),
            Move(1, 2),
            Style(0, "overflow", "hidden"),
        ],
    ),
    (
        "<ul style='list-style: decimal inside'><li id=e0>one<li>two</ul>",
        &[Remove(0)],
    ),
    // What is hidden has no lines, wherever it was before.
    (
        "<div id=e0><div id=e1><textarea></textarea></div>one</div>",
        &[Style(1, "display", "none"), Insert(0, "div", 2, "two")],
    ),
    // A box in a word comes again if the word moves to the next line.
    (
        "<div>x y<b style='float: left'>two three four five six seven eight\
         <i style='position: absolute'>wild</i></b>one</div>",
        &[Width(20), Width(40)],
    ),
    // Half of a height that depends on the content is as much as the content needs.
    (
        "<p id=e0>one</p><b class=a style='position: absolute'>\
         <i style='float: right; height: 50%'>two</i></b>",
        &[Style(0, "min-height", "64px")],
    ),
    // Boxes in lines stand on their text, also if they have been measured before.
    (
        "<div id=e0><div><span id=e1 class='a b'></span></div></div>",
        &[Class(0, "b d"), Style(1, "bottom", "0")],
    ),
    (
        "<b class=d><span><span class='a b'></span><b id=e0></b></span></b>",
        &[Class(0, "a b")],
    ),
    (
        "<ul id=e0 class=c><li>one<li id=e1>two</ul>",
        &[Move(1, 0), Class(0, ""), Remove(1)],
    ),
    // The columns of a grid can depend on what is in another one inside.
    (
        "<div style='display: grid; grid-template-columns: auto 1fr'>\
         <div style='display: grid; grid-column: span 2; grid-template-columns: subgrid'><b>one</b><i>two</i></div>\
         <div id=e0 style='display: grid; grid-column: span 2; grid-template-columns: subgrid'><b id=e1>one</b><i>two</i></div></div>",
        &[
            Text(1, "ocelots sleep"),
            Style(0, "grid-template-columns", "none"),
            Style(0, "grid-template-columns", "subgrid"),
            Remove(1),
        ],
    ),
    // The order counts for the box around, and not everything in between has one.
    (
        "<div class=d><span style='display: contents'><b id=e0>one</b></span><i>two</i></div>",
        &[Style(0, "order", "1")],
    ),
];

#[test]
fn updated_layouts_look_like_new_ones() {
    for (html, changes) in FOUND {
        let html = format!("<!doctype html><style>{RULES}</style><body>{html}");
        if let Some(difference) = difference(&html, changes) {
            panic!("{html}\n{changes:?}\n{difference}");
        }
    }
    for (seed, has_components) in (0..40)
        .map(|seed| (seed, false))
        .chain((0..40).map(|seed| (seed, true)))
    {
        let case = random_case(seed, has_components);
        let html = case.html();
        if let Some(difference) = difference(&html, &case.changes) {
            panic!(
                "{seed} {has_components}: {html}\n{:?}\n{difference}",
                case.changes
            );
        }
    }
}
