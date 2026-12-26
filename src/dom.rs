//! Shorthand for reading a page's elements.

use blitz_dom::traversal::{AncestorTraverser, TreeTraverser};
use blitz_dom::{BaseDocument, Node, NodeId};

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

/// Whether an element shows a picture.
pub fn is_picture(node: &Node) -> bool {
    let element = node.element_data();
    element.is_some_and(|element| element.image_data().is_some()) || attr(node, DRAWN).is_some()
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

/// The element's text, with each run of whitespace as one space.
pub fn plain_text(node: &Node) -> String {
    let text = node.text_content();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
