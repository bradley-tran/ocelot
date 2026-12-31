//! Compares the styles of components after changes with the ones that a new page has.

use std::fmt::Write;

use blitz_dom::{BaseDocument, CopyStyleGetters, NodeId, QualName, ns};

use super::*;
use crate::dom::{attr, tag};
use crate::slots::{Slots, trees};

/// Selectors for stylesheets inside and outside of components.
const INSIDE: [&str; 28] = [
    ":host",
    ":host",
    ":host(.a)",
    ":host([slot])",
    ":host(:first-child)",
    ":host(:not(.a)) b",
    ":host(.b:last-child) .a",
    ":host(x-a.a) i",
    ":host > b",
    "::slotted(*)",
    "::slotted(.a)",
    "::slotted(:nth-child(2))",
    "[name]::slotted(i)",
    ".a::slotted(*)",
    "x-a::part(p)",
    "x-a.a::part(q)",
    ".a",
    ".a .b",
    ".a > .b",
    ".b + *",
    ".a ~ i",
    "b:first-child",
    "i:last-child",
    "b:only-child",
    "x-a:empty",
    "i:not(.a)",
    "slot",
    "*",
];
const OUTSIDE: [&str; 14] = [
    ".a",
    ".a .b",
    ".b > i",
    ".b + *",
    "x-a",
    "x-a:first-child",
    "x-a.a::part(p)",
    ".b x-a::part(p q)",
    "x-a::part(r)",
    "x-a:nth-child(2)::part(p)",
    "body > :empty",
    "i:only-child",
    "b:not(.b)",
    "slot",
];
const DECLARATIONS: [&str; 12] = [
    "color: red",
    "color: lime !important",
    "color: var(--v, blue)",
    "color: var(--v, gray)",
    "--v: aqua",
    "--v: teal",
    "font-style: italic",
    "font-style: normal",
    "margin-left: 8px",
    "margin-left: 16px !important",
    "text-transform: uppercase",
    "display: block",
];
/// What makes containers, and depends on them.
const CONTAINERS: [&str; 14] = [
    "container-type: inline-size; display: block",
    "container-type: inline-size; display: block",
    "container-type: inline-size; display: block; width: 50%",
    "container: n / inline-size; display: block; width: 80px",
    "container-type: inline-size; float: left",
    "container-type: normal",
    "container-type: size; display: block; height: 32px; width: 160px",
    "container-name: n",
    "container-name: none",
    "width: 160px; display: block",
    "margin-left: 10cqw",
    "margin-left: 50cqh",
    "padding-left: 5cqi; display: block",
    "display: inline-block; width: 25cqw",
];
const CONDITIONS: [&str; 8] = [
    "(width > 100px)",
    "(width < 100px)",
    "(200px < width < 330px)",
    "n (width > 100px)",
    "n (width < 160px)",
    "n",
    "(height < 100px)",
    "style(--v: teal)",
];
const CLASSES: [&str; 5] = ["a", "b", "a b", "", ""];

struct Random {
    number: usize,
    has_containers: bool,
}

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.number = self.number.wrapping_mul(6_364_136_223_846_793_005);
        self.number = self.number.wrapping_add(1);
        (self.number >> 33) % limit
    }

    fn pick<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.below(all.len())]
    }

    fn rules(&mut self, selectors: &[&str]) -> String {
        let count = 1 + self.below(4);
        let rule = |_| {
            let declaration = match self.has_containers && self.below(2) == 0 {
                true => self.pick(&CONTAINERS),
                false => self.pick(&DECLARATIONS),
            };
            let rule = format!("{} {{ {declaration} }}", self.pick(selectors));
            match self.has_containers && self.below(3) == 0 {
                true => format!("@container {} {{ {rule} }}", self.pick(&CONDITIONS)),
                false => rule,
            }
        };
        (0..count).map(rule).collect()
    }

    /// Writes an element. All of them have a number.
    fn element(&mut self, depth: usize, count: &mut usize, html: &mut String) {
        let is_component = depth < 4 && self.below(5) < 2;
        let tag = match is_component {
            true => "x-a",
            false => self.pick(&["b", "i", "i", "slot"]),
        };
        self.open(tag, count, html);
        if is_component && self.below(4) > 0 {
            html.push_str("<template shadowrootmode=open>");
            for _ in 0..self.below(3) {
                self.open("style", count, html);
                write!(html, "{}</style>", self.rules(&INSIDE)).unwrap();
            }
            self.content(depth, count, html);
            html.push_str("</template>");
        }
        self.content(depth, count, html);
        write!(html, "</{tag}>").unwrap();
    }

    fn open(&mut self, tag: &str, count: &mut usize, html: &mut String) {
        write!(html, "<{tag} id=e{count} class='{}'", self.pick(&CLASSES)).unwrap();
        *count += 1;
        for (name, value) in [("slot", "s"), ("name", "s"), ("part", "p"), ("part", "p q")] {
            if self.below(6) == 0 {
                write!(html, " {name}='{value}'").unwrap();
            }
        }
        if self.below(8) == 0 {
            html.push_str(" exportparts='p, q: r'");
        }
        html.push('>');
    }

    fn content(&mut self, depth: usize, count: &mut usize, html: &mut String) {
        for _ in 0..self.below(4) {
            match self.below(4) {
                0 => html.push_str("text"),
                _ if depth < 5 && *count < 40 => self.element(depth + 1, count, html),
                _ => {}
            }
        }
    }

    /// Changes something about one of the elements. Tells what.
    fn change(&mut self, doc: &mut BaseDocument, count: &mut usize) -> String {
        let find = |number: usize| {
            let found = doc.query_selector(&format!("#e{number}")).ok()?;
            Some((format!("e{number}"), found?))
        };
        let (one, other) = (find(self.below(*count)), find(self.below(*count)));
        let Some((name, id)) = one else {
            return String::new();
        };
        let is_style = |id| doc.get_node(id).is_some_and(|node| tag(node) == "style");
        let own = |name: &str| QualName::new(None, ns!(), name.into());
        match self.below(12) {
            _ if is_style(id) && self.below(2) == 0 => {
                let rules = self.rules(&INSIDE);
                let mut mutator = doc.mutate();
                mutator.remove_and_drop_all_children(id);
                let text = mutator.create_text_node(&rules);
                mutator.append_children(id, &[text]);
                format!("{name} says {rules}")
            }
            0 => {
                doc.mutate().remove_and_drop_node(id);
                format!("{name} is gone")
            }
            1 | 2 => {
                let Some((to, place)) = other.filter(|(_, to)| !is_style(*to)) else {
                    return String::new();
                };
                if place == id || around(doc, place).any(|node| node.id == id) {
                    return String::new();
                }
                doc.mutate().append_children(place, &[id]);
                format!("{name} moves to {to}")
            }
            3 if !is_style(id) => {
                let mut html = String::new();
                self.element(4, count, &mut html);
                let first = doc
                    .get_node(id)
                    .and_then(|node| node.children.first().copied());
                let mut mutator = doc.mutate();
                let name_new = QualName::new(None, ns!(html), "b".into());
                let new = mutator.create_element(name_new, Vec::new());
                crate::html::read_part(&mut mutator, new, &html, true);
                match first.filter(|_| self.below(2) == 0) {
                    Some(first) => mutator.insert_nodes_before(first, &[new]),
                    None => mutator.append_children(id, &[new]),
                }
                format!("{name} gets {html}")
            }
            4..7 => {
                let attribute = self.pick(&["slot", "name", "part", "exportparts"]);
                let value = self.pick(&["s", "p", "p q", "q", "q: p", ""]);
                match value {
                    "" => doc.mutate().clear_attribute(id, own(attribute)),
                    _ => doc.mutate().set_attribute(id, own(attribute), value),
                }
                format!("{name} has {attribute} {value}")
            }
            _ => {
                let class = self.pick(&CLASSES);
                doc.mutate().set_attribute(id, own("class"), class);
                format!("{name} has class {class}")
            }
        }
    }
}

/// The styles of all elements, in the order of the page.
fn styles(doc: &BaseDocument) -> Vec<(String, Option<String>)> {
    fn add(doc: &BaseDocument, id: NodeId, all: &mut Vec<(String, Option<String>)>) {
        let node = doc.get_node(id).unwrap();
        if !node.is_element() || tag(node) == "style" {
            return;
        }
        let style = node.primary_styles().map(|style| {
            let color = style.clone_color().components;
            let slope = style.get_font().font_style;
            let left = (
                &style.get_margin().margin_left,
                &style.get_padding().padding_left,
            );
            let width = &style.get_position().width;
            let case = style.get_inherited_text().text_transform;
            format!(
                "{color:?} {slope:?} {left:?} {width:?} {:?} {case:?}",
                style.clone_display()
            )
        });
        all.push((attr(node, "id").unwrap_or(tag(node)).to_owned(), style));
        for child in &node.children {
            add(doc, *child, all);
        }
    }
    let mut all = Vec::new();
    add(doc, doc.root_element().id, &mut all);
    all
}

/// Writes the page as it is now, without what Ocelot has added.
fn write_html(doc: &BaseDocument, id: NodeId, html: &mut String) {
    let node = doc.get_node(id).unwrap();
    if let Some(text) = node.text_data() {
        return html.push_str(text.content.as_str());
    }
    write!(html, "<{}", tag(node)).unwrap();
    for own in node.attrs().into_iter().flatten() {
        if !own.name.local.starts_with("ocelot-") {
            write!(html, " {}='{}'", own.name.local, own.value).unwrap();
        }
    }
    html.push('>');
    for child in &node.children {
        write_html(doc, *child, html);
    }
    write!(html, "</{}>", tag(node)).unwrap();
}

fn read(html: &str, cols: usize) -> BaseDocument {
    page::parse_still(
        &html.to_owned().into(),
        page::viewport(cols, 40),
        None,
        None,
        "",
    )
}

/// Changes a page a few times. Says what is wrong with it if something is.
fn difference(seed: usize, has_containers: bool) -> Option<String> {
    let mut random = Random {
        number: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(7),
        has_containers,
    };
    let mut cols = 40;
    let mut html = format!(
        "<!doctype html><style>{}</style><body>",
        random.rules(&OUTSIDE)
    );
    let mut count = 0;
    while count < 12 {
        random.element(0, &mut count, &mut html);
    }
    let (mut doc, mut slots) = (read(&html, cols), Slots::default());
    let mut said = html;
    for index in 0..8 {
        if has_containers && random.below(4) == 0 {
            cols = [20, 30, 40, 60][random.below(4)];
            doc.set_viewport(page::viewport(cols, 40));
            write!(said, "\n{index}: {cols} columns").unwrap();
        } else if index > 0 {
            let change = random.change(&mut doc, &mut count);
            write!(said, "\n{index}: {change}").unwrap();
        }
        let roots = trees(&doc);
        slots.fill(&mut doc, roots.into_iter(), |_| true);
        doc.resolve_at_time_origin();
        let mut now = String::new();
        write_html(&doc, doc.root_element().id, &mut now);
        let mut new = read(&now, cols);
        new.resolve_at_time_origin();
        let (old, new) = (styles(&doc), styles(&new));
        for (old, new) in old.iter().zip(&new) {
            // Nobody looks at the styles of what is not shown.
            if old.0 != new.0 || (new.1.is_some() && old.1 != new.1) {
                return Some(format!("{said}\n{old:?}\nnew: {new:?}\n{now}"));
            }
        }
        if old.len() != new.len() {
            return Some(format!("{said}\nother elements\n{now}"));
        }
    }
    None
}

#[test]
fn changed_components_have_the_styles_of_new_ones() {
    for seed in 0..30 {
        if let Some(difference) = difference(seed, false) {
            panic!("{seed}: {difference}");
        }
    }
}

#[test]
fn changed_containers_have_the_styles_of_new_ones() {
    for seed in 0..30 {
        if let Some(difference) = difference(seed, true) {
            panic!("{seed}: {difference}");
        }
    }
}
