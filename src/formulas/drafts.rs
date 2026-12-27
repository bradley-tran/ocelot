//! Formulas that are shown where a page has TeX in its text. The page's scripts can still find the TeX,
//! because a library may need seconds to draw it.

use std::collections::HashSet;

use blitz_dom::node::Attribute;
use blitz_dom::{BaseDocument, DocumentMutator, LocalName, Node, NodeData, NodeId, QualName, ns};

use super::Rows;
use crate::dom::{around, attr, inside};

/// Marks formulas that a page keeps, and the scripts that they are from. No script must find these, because
/// it would draw them once more.
pub const WRITTEN: &str = "ocelot-written";
/// Marks what is not shown because a formula is there. The styles in `page.rs` use it.
const COVERED: &str = "ocelot-covered";

#[derive(Default)]
pub struct Drafts {
    drafts: Vec<Draft>,
    /// Everything in them that is not a part of the page.
    nodes: HashSet<NodeId>,
}

/// What is shown instead of a text, of a few with line breaks between them, or of a script with TeX.
#[derive(Default)]
pub struct Draft {
    texts: Vec<NodeId>,
    script: Option<NodeId>,
    /// Whether the TeX is not known, so that it is shown as it is.
    pub is_unknown: bool,
    covered: Vec<NodeId>,
    /// What is after a text or a script.
    added: Vec<(NodeId, Vec<NodeId>)>,
}

/// What a text becomes.
pub enum Part {
    Text(String),
    /// A formula that has lines of its own.
    Lines {
        rows: Rows,
        is_apart: bool,
    },
}

impl Part {
    pub fn formula(rows: Rows, is_apart: bool) -> Self {
        if is_apart || rows.cells.len() > 1 {
            Self::Lines { rows, is_apart }
        } else {
            Self::Text(rows.text())
        }
    }
}

impl Draft {
    /// Shows these where a text is.
    pub fn put(&mut self, doc: &mut BaseDocument, text: NodeId, parts: Vec<Part>) {
        let mut joined: Vec<Part> = Vec::new();
        for part in parts {
            match (joined.last_mut(), part) {
                (Some(Part::Text(before)), Part::Text(text)) => before.push_str(&text),
                (_, part) => joined.push(part),
            }
        }
        let mut joined = joined.into_iter().peekable();
        let first = match joined.next_if(|part| matches!(part, Part::Text(_))) {
            Some(Part::Text(text)) => text,
            _ => String::new(),
        };
        let content = doc.get_node(text).and_then(Node::text_data);
        if joined.peek().is_none() && content.is_some_and(|text| text.content == first) {
            return;
        }
        doc.mutate().set_stand_in(text, Some(&first));
        self.texts.push(text);
        self.add(doc, text, joined.collect());
    }

    /// Shows these after a script.
    pub fn put_after(&mut self, doc: &mut BaseDocument, script: NodeId, part: Part) {
        self.script = Some(script);
        self.add(doc, script, vec![part]);
    }

    fn add(&mut self, doc: &mut BaseDocument, after: NodeId, parts: Vec<Part>) {
        let nodes: Vec<_> = parts.into_iter().map(|part| create(doc, part)).collect();
        if !nodes.is_empty() {
            doc.mutate().insert_nodes_after(after, &nodes);
            self.added.push((after, nodes));
        }
    }

    /// Hides an element.
    pub fn cover(&mut self, doc: &mut BaseDocument, node: NodeId) {
        doc.mutate().set_attribute(node, own_name(COVERED), "");
        self.covered.push(node);
    }

    /// Whether the page still has the TeX, and nothing else shows the formula.
    fn is_needed(&self, doc: &BaseDocument) -> bool {
        let is_covered = |text: &NodeId| {
            let text = doc.get_node(*text).and_then(Node::text_data);
            text.is_some_and(|text| text.stand_in.is_some())
        };
        let is_in_place = |(after, nodes): &(NodeId, Vec<NodeId>)| {
            let parent = doc.get_node(*after).and_then(|node| node.parent);
            let Some(parent) = parent.and_then(|id| doc.get_node(id)) else {
                return false;
            };
            let mut siblings = parent.children.iter();
            siblings.any(|id| id == after) && siblings.as_slice().starts_with(nodes)
        };
        self.texts.iter().all(is_covered)
            && self.added.iter().all(is_in_place)
            && !self.script.is_some_and(|script| is_drawn(doc, script))
    }

    /// Hides what MathJax shows before a script while it is working.
    fn cover_preview(&mut self, doc: &mut BaseDocument) {
        let preview = self.script.and_then(|script| preview(doc, script));
        if let Some(preview) = preview.filter(|preview| !self.covered.contains(preview)) {
            self.cover(doc, preview);
        }
    }
}

impl Drafts {
    pub fn push(&mut self, doc: &BaseDocument, draft: Draft) {
        let added = draft.added.iter().flat_map(|(_, nodes)| nodes);
        let nodes = added.flat_map(|id| inside(doc, *id)).map(|node| node.id);
        self.nodes.extend(nodes);
        self.drafts.push(draft);
    }

    /// Whether a node is not part of the page itself.
    pub fn is_added(&self, node: NodeId) -> bool {
        self.nodes.contains(&node)
    }

    /// Makes the formulas a part of the page, so that its scripts do not find their TeX. What remains are the
    /// scripts whose TeX is not known.
    pub fn keep(self, doc: &mut BaseDocument) -> Self {
        let mut rest = Self::default();
        for draft in self.drafts {
            if draft.is_unknown {
                rest.push(doc, draft);
                continue;
            }
            for text in draft.texts {
                let data = doc.get_node(text).and_then(Node::text_data);
                if let Some(shown) = data.map(|text| text.shown().to_owned()) {
                    doc.mutate().set_node_text(text, &shown);
                }
            }
            if let Some(script) = draft.script {
                doc.mutate().set_attribute(script, own_name(WRITTEN), "");
            }
        }
        rest
    }

    /// Takes away those that are not needed anymore, because a script has drawn the formula or changed the
    /// text.
    pub fn check(&mut self, doc: &mut BaseDocument) {
        for mut draft in std::mem::take(&mut self.drafts) {
            if draft.is_needed(doc) {
                draft.cover_preview(doc);
                self.drafts.push(draft);
                continue;
            }
            for text in draft.texts {
                if doc.get_node(text).is_some() {
                    doc.mutate().set_stand_in(text, None);
                }
            }
            for node in draft.covered {
                if doc.get_node(node).is_some() {
                    doc.mutate().clear_attribute(node, own_name(COVERED));
                }
            }
            for node in draft.added.into_iter().flat_map(|(_, nodes)| nodes) {
                let nodes: Vec<_> = inside(doc, node).map(|node| node.id).collect();
                for id in &nodes {
                    self.nodes.remove(id);
                }
                if doc.get_node(node).is_some() {
                    doc.mutate().remove_and_drop_node(node);
                }
            }
        }
    }
}

/// The element before a script that MathJax empties when it is done.
pub fn preview(doc: &BaseDocument, script: NodeId) -> Option<NodeId> {
    let siblings = &doc.get_node(doc.get_node(script)?.parent?)?.children;
    let index = siblings.iter().position(|id| *id == script)?;
    let drawn = drawn(doc, script).map(|node| node.id);
    let before = siblings[..index].iter().rev();
    let mut before = before.filter_map(|id| doc.get_node(*id));
    let before = before.find(|node| match &node.data {
        NodeData::Text(text) => !text.content.trim().is_empty(),
        _ => drawn != Some(node.id),
    })?;
    let classes = attr(before, "class").unwrap_or_default();
    classes.contains("MathJax_Preview").then_some(before.id)
}

/// What the second version of MathJax has drawn for a script, which is right before that.
fn drawn(doc: &BaseDocument, script: NodeId) -> Option<&Node> {
    let script = doc.get_node(script)?;
    let name = format!("{}-Frame", attr(script, "id")?);
    let frame = doc.get_node(doc.get_element_by_id(&name)?)?;
    let mut parts = std::iter::once(frame).chain(around(doc, frame.id));
    parts.find(|node| node.parent == script.parent)
}

/// Whether that is ready. Until then, it has a class such as `MathJax_Processing` and is not shown.
fn is_drawn(doc: &BaseDocument, script: NodeId) -> bool {
    let drawn = drawn(doc, script);
    drawn.is_some_and(|node| !attr(node, "class").is_some_and(|class| class.contains("rocess")))
}

fn create(doc: &mut BaseDocument, part: Part) -> NodeId {
    let mut doc = doc.mutate();
    let (rows, is_apart) = match part {
        Part::Text(text) => return doc.create_text_node(&text),
        Part::Lines { rows, is_apart } => (rows, is_apart),
    };
    let inner = if rows.cells.len() > 1 {
        let table = element(&mut doc, "mtable", &[]);
        for texts in &rows.cells {
            let row = element(&mut doc, "mtr", &[]);
            for (column, text) in texts.iter().enumerate() {
                let side = ("columnalign", rows.side(column).name());
                let cell = element(&mut doc, "mtd", &[side]);
                let text = doc.create_text_node(text);
                doc.append_children(cell, &[text]);
                doc.append_children(row, &[cell]);
            }
            doc.append_children(table, &[row]);
        }
        table
    } else {
        doc.create_text_node(&rows.text())
    };
    let manner = [(WRITTEN, ""), ("display", "block")];
    let count = 1 + usize::from(is_apart);
    let math = element(&mut doc, "math", &manner[..count]);
    doc.append_children(math, &[inner]);
    math
}

fn element(doc: &mut DocumentMutator, name: &str, attributes: &[(&str, &str)]) -> NodeId {
    let name = QualName::new(None, ns!(mathml), LocalName::from(name));
    let attributes = attributes.iter().map(|(name, value)| Attribute {
        name: own_name(name),
        value: (*value).into(),
    });
    doc.create_element(name, attributes.collect())
}

fn own_name(name: &str) -> QualName {
    QualName::new(None, ns!(), LocalName::from(name))
}
