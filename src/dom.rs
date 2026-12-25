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
