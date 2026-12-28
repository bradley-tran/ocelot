//! Decides where components show what is in them.
//!
//! The shadow tree of a component is an element of its own here, and one of the children of the component.
//! The other children belong in the slots of the shadow tree. The ones without a slot are not shown.

use std::collections::{HashMap, HashSet};

use blitz_dom::{
    BaseDocument, LocalName, Node, NodeData, NodeId, QualName, SHADOW_ROOT, ShadowTree, ns,
};

use crate::dom::{around, attr, tag};

/// Holds what a component shows in place of its own content.
pub const SHADOW: &str = SHADOW_ROOT;
/// Marks what a component does not show. The styles in `page.rs` use it.
const UNPLACED: &str = "ocelot-unplaced";

/// What the components of a page show.
#[derive(Default)]
pub struct Slots {
    /// Everything that is marked.
    unplaced: HashSet<NodeId>,
}

impl Slots {
    /// Finds out what belongs where in some shadow trees, for the next layout. Some children of a component
    /// can be there without the page knowing.
    pub fn fill(
        &mut self,
        doc: &mut BaseDocument,
        roots: impl Iterator<Item = NodeId>,
        is_seen: impl Fn(NodeId) -> bool,
    ) {
        let tree = |root| {
            let node = doc.get_node(root)?;
            let host = node.parent?;
            // Until there is something else to see, a component shows its content as other elements do.
            let mut children = node.children.iter().filter_map(|id| doc.get_node(*id));
            let is_ready = children.any(|node| !matches!(tag(node), "style" | "link"));
            let places = places(doc, root, &is_seen);
            let depth = around(doc, root).count();
            is_ready.then_some((depth, ShadowTree { host, root, places }))
        };
        let mut trees: Vec<_> = roots.filter_map(tree).collect();
        // Components can be parts of the shadow trees of others.
        trees.sort_unstable_by_key(|(depth, tree)| (*depth, tree.root));
        let trees: Vec<_> = trees.into_iter().map(|(_, tree)| tree).collect();

        let mut unplaced = HashSet::new();
        for (id, slot) in trees.iter().flat_map(|tree| &tree.places) {
            match slot.and_then(|slot| doc.get_node(slot)) {
                // These are only for a slot that nothing belongs in.
                Some(slot) => unplaced.extend(&slot.children),
                None => {
                    unplaced.insert(*id);
                }
            }
        }
        unplaced.retain(|id| doc.get_node(*id).is_some_and(Node::is_element));
        let name = QualName::new(None, ns!(), LocalName::from(UNPLACED));
        for id in self.unplaced.difference(&unplaced) {
            if doc.get_node(*id).is_some() {
                doc.mutate().clear_attribute(*id, name.clone());
            }
        }
        for id in unplaced.difference(&self.unplaced) {
            doc.mutate().set_attribute(*id, name.clone(), "");
        }
        self.unplaced = unplaced;
        doc.set_shadow_trees(trees);
    }
}

/// All shadow trees that there are, also those that are not a part of the page.
pub fn trees(doc: &BaseDocument) -> Vec<NodeId> {
    let nodes = doc.tree().iter();
    let trees = nodes.filter(|(_, node)| node.is_shadow_root());
    trees.map(|(id, _)| id).collect()
}

/// The slots of a shadow tree. The trees of components in it have their own.
pub fn slots(doc: &BaseDocument, root: NodeId) -> Vec<NodeId> {
    let (mut slots, mut rest) = (Vec::new(), vec![root]);
    while let Some(id) = rest.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        if id != root && tag(node) == SHADOW {
            continue;
        }
        if tag(node) == "slot" {
            slots.push(id);
        }
        rest.extend(node.children.iter().rev());
    }
    slots
}

/// The elements and texts in the component around a shadow tree, each with the slot that it belongs in.
pub fn places(
    doc: &BaseDocument,
    root: NodeId,
    is_seen: impl Fn(NodeId) -> bool,
) -> Vec<(NodeId, Option<NodeId>)> {
    let mut named = HashMap::new();
    for slot in slots(doc, root) {
        named.entry(slot_name(doc, slot)).or_insert(slot);
    }
    let host = doc.get_node(root).and_then(|root| root.parent);
    let children = host.and_then(|host| doc.get_node(host));
    let children = children.iter().flat_map(|host| &host.children);
    let places = children.filter(|id| is_seen(**id)).filter_map(|id| {
        let name = wanted_slot(doc.get_node(*id)?)?;
        Some((*id, named.get(name).copied()))
    });
    places.collect()
}

/// The slot of a shadow tree that one of the elements and texts in the component around it belongs in.
pub fn place(doc: &BaseDocument, root: NodeId, node: &Node) -> Option<NodeId> {
    let name = wanted_slot(node)?;
    let mut slots = slots(doc, root).into_iter();
    slots.find(|slot| slot_name(doc, *slot) == name)
}

fn slot_name(doc: &BaseDocument, slot: NodeId) -> &str {
    let name = doc.get_node(slot).and_then(|node| attr(node, "name"));
    name.unwrap_or_default()
}

/// The name of the slot that something in a component belongs in, if that is shown at all.
fn wanted_slot(node: &Node) -> Option<&str> {
    match &node.data {
        NodeData::Element(_) if tag(node) == SHADOW => None,
        NodeData::Element(_) => Some(attr(node, "slot").unwrap_or_default()),
        NodeData::Text(_) => Some(""),
        _ => None,
    }
}
