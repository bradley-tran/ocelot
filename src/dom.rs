//! Shorthand for a page's elements.

use blitz_dom::traversal::{AncestorTraverser, TreeTraverser};
use blitz_dom::{BaseDocument, CopyStyleGetters, ElementData, Node, NodeId};
use style::computed_values::visibility::T as Visibility;

use crate::filters::opacity_of;
use crate::slots::SHADOW;

pub fn attr<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.attrs()?
        .iter()
        .find(|attr| &*attr.name.local == name)
        .map(|attr| &*attr.value)
}

/// The element's name, or nothing for text.
pub fn tag(node: &Node) -> &str {
    node.element_data()
        .map_or("", |element| &*element.name.local)
}

/// Marks canvases that scripts have drawn on.
pub const DRAWN: &str = "ocelot-drawn";

/// Whether an element is not hidden, as far as its own styles say.
pub fn is_shown(node: &Node) -> bool {
    node.primary_styles().is_some_and(|style| {
        let display = style.clone_display();
        !display.is_none()
            && opacity_of(&style) != 0.0
            && style.get_inherited_box().visibility == Visibility::Visible
    })
}

/// Whether an element shows a picture.
pub fn is_picture(node: &Node) -> bool {
    let element = node.element_data();
    element.is_some_and(|element| element.shown_image().is_some()) || attr(node, DRAWN).is_some()
}

/// Whether an element shows the description of a picture that cannot be loaded.
pub fn is_described(node: &Node) -> bool {
    node.element_data().is_some_and(ElementData::is_described)
}

/// Whether an element shows another page.
pub fn is_frame(node: &Node) -> bool {
    matches!(tag(node), "iframe" | "frame")
}

/// The element and everything inside it, in page order.
pub fn inside(doc: &BaseDocument, node: NodeId) -> impl Iterator<Item = &Node> {
    TreeTraverser::new_with_root(doc, node).filter_map(|id| doc.get_node(id))
}

/// The elements around this one, starting with the closest.
pub fn around(doc: &BaseDocument, node: NodeId) -> impl Iterator<Item = &Node> {
    AncestorTraverser::new(doc, node)
        .filter(move |id| *id != node)
        .filter_map(|id| doc.get_node(id))
}

/// The shadow tree that a node is in. Nothing if that is the page itself.
pub fn tree_of(doc: &BaseDocument, node: NodeId) -> Option<NodeId> {
    let tree = around(doc, node).find(|node| tag(node) == SHADOW);
    tree.map(|node| node.id)
}

/// The elements around this one that are in the same tree. What is in a component has nothing to do with the
/// elements around the component.
pub fn near(doc: &BaseDocument, node: NodeId) -> impl Iterator<Item = &Node> {
    around(doc, node).take_while(|node| tag(node) != SHADOW)
}

/// The element with an id that another one means, which has to be in the same tree.
pub fn named_near<'a>(doc: &'a BaseDocument, node: &Node, id: &str) -> Option<&'a Node> {
    let tree = tree_of(doc, node.id);
    let all = doc.get_elements_by_id(id).iter();
    let mut found = all.copied().filter(|found| tree_of(doc, *found) == tree);
    let first = found.next()?;
    let first = match found.next() {
        None => first,
        Some(_) => {
            let root = tree.unwrap_or(doc.root_node().id);
            let is_wanted =
                |node: &&Node| attr(node, "id") == Some(id) && tree_of(doc, node.id) == tree;
            return inside(doc, root).find(is_wanted);
        }
    };
    doc.get_node(first)
}

/// The same as people see them. What is in a component is in its shadow tree then.
pub fn shown_around(doc: &BaseDocument, node: NodeId) -> impl Iterator<Item = &Node> {
    let parent = |node: &Node| doc.shown_parent(node).and_then(|id| doc.get_node(id));
    std::iter::successors(doc.get_node(node).and_then(parent), move |node| {
        parent(node)
    })
}

/// The element and everything inside it as people see it, in the order of the page.
pub fn shown_inside(doc: &BaseDocument, node: NodeId) -> impl Iterator<Item = &Node> {
    let mut rest = vec![node];
    std::iter::from_fn(move || {
        while let Some(id) = rest.pop() {
            if let Some(node) = doc.get_node(id) {
                rest.extend(doc.shown_children(node).iter().rev());
                return Some(node);
            }
        }
        None
    })
}

/// The text inside an element as people see it.
pub fn shown_text(doc: &BaseDocument, node: NodeId) -> String {
    let texts = shown_inside(doc, node).filter_map(|node| {
        let parent = node.parent.and_then(|id| doc.get_node(id));
        let text = &node.text_data()?.content;
        let is_text = parent.is_none_or(|parent| !matches!(tag(parent), "style" | "script"));
        is_text.then_some(text.as_str())
    });
    texts.collect()
}

/// The element's text, with each run of whitespace as one space.
pub fn plain_text(node: &Node) -> String {
    let text = node.text_content();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Elements are not in more others than this. Chrome and Safari have the same limit.
const DEEPEST: usize = 512;

/// Puts elements next to each other that are in too many others, where they would take the time and the
/// memory of a whole book. This is for documents that have not been laid out yet.
pub fn flatten(doc: &mut BaseDocument) {
    let mut rest = vec![(doc.root_node().id, 1)];
    while let Some((id, depth)) = rest.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        if depth < DEEPEST {
            rest.extend(node.children.iter().map(|child| (*child, depth + 1)));
        } else if node.children.iter().any(|child| has_children(doc, *child)) {
            put_side_by_side(doc, id);
        }
    }
}

fn has_children(doc: &BaseDocument, id: NodeId) -> bool {
    doc.get_node(id)
        .is_some_and(|node| !node.children.is_empty())
}

/// Leaves only text in the children of an element. The order of everything stays the same.
fn put_side_by_side(doc: &mut BaseDocument, parent: NodeId) {
    let mut rest = take_children(doc, parent, 0);
    let mut children = Vec::new();
    while let Some(id) = rest.pop() {
        let is_text = |id: &NodeId| doc.get_node(*id).is_some_and(|node| node.is_text_node());
        let inner = doc.get_node(id).map(|node| node.children.iter());
        let texts = inner.map_or(0, |inner| inner.take_while(|id| is_text(id)).count());
        rest.extend(take_children(doc, id, texts));
        children.push(id);
    }
    for id in &children {
        if let Some(node) = doc.get_node_mut(*id) {
            node.parent = Some(parent);
        }
    }
    if let Some(node) = doc.get_node_mut(parent) {
        node.children = children.into();
    }
}

/// Takes the children of an element out of it that come after the first few. The first is at the end.
fn take_children(doc: &mut BaseDocument, id: NodeId, first: usize) -> Vec<NodeId> {
    let node = doc.get_node_mut(id);
    node.map_or(Vec::new(), |node| {
        node.children.drain(first..).rev().collect()
    })
}

/// Sends element ids to and from the process of a page.
pub mod id {
    use blitz_dom::NodeId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(id: &NodeId, to: S) -> Result<S::Ok, S::Error> {
        id.as_u64().serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<NodeId, D::Error> {
        u64::deserialize(from).map(NodeId::from_u64)
    }
}

/// Like [`id`], for something that may not be there.
pub mod maybe_id {
    use blitz_dom::NodeId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(id: &Option<NodeId>, to: S) -> Result<S::Ok, S::Error> {
        id.map(|id| id.as_u64()).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<NodeId>, D::Error> {
        Ok(Option::<u64>::deserialize(from)?.map(NodeId::from_u64))
    }
}

/// Like [`id`], for lists.
pub mod ids {
    use blitz_dom::NodeId;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(ids: &[NodeId], to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(ids.iter().map(|id| id.as_u64()))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<NodeId>, D::Error> {
        let ids = Vec::<u64>::deserialize(from)?;
        Ok(ids.into_iter().map(NodeId::from_u64).collect())
    }
}
