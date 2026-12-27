//! Lays out components with a shadow tree. What is in such a component appears where the slots of its
//! shadow tree are.
//!
//! Selectors and scripts see the page as it was written, with the shadow tree as one more child of the
//! component. What is in a slot inherits from there, though. Only while boxes are made and placed, the children
//! of components and slots are the ones that are shown there.

use blitz_traits::node_id::NodeId;
use std::collections::{HashMap, HashSet};
use markup5ever::local_name;
use thin_vec::{ThinVec, thin_vec};

use crate::layout::damage::ALL_DAMAGE;
use crate::node::NodeFlags;
use crate::stylo::BlitzNode;
use crate::{BaseDocument, Node};
use style::invalidation::element::restyle_hints::RestyleHint;

/// Where everything in a component is shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShadowTree {
    /// The component. The shadow tree is one of its children.
    pub host: NodeId,
    pub root: NodeId,
    /// The other children, each with the slot for it. The ones without a slot are not shown.
    pub places: Vec<(NodeId, Option<NodeId>)>,
}

impl ShadowTree {
    fn slots(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.places.iter().filter_map(|(_, slot)| *slot)
    }
}

/// What the components of a page show
#[derive(Default)]
pub(crate) struct Slots {
    trees: Vec<ShadowTree>,
    /// What components and slots show instead of their children.
    shown: HashMap<NodeId, Vec<NodeId>>,
    /// What everything is shown in that is not shown in its parent.
    places: HashMap<NodeId, NodeId>,
    /// The children that the elements really have, while others stand in for them.
    kept: Vec<(NodeId, ThinVec<NodeId>)>,
    /// What is in each slot, for Stylo. Nodes stay where they are while it works, and it is empty at all other
    /// times.
    nodes: HashMap<NodeId, Vec<BlitzNode<'static>>>,
}

impl Node {
    /// The slot that this is shown in
    pub fn slot(&self) -> Option<&Node> {
        let parent = self.parent_node()?;
        if !parent.flags.contains(NodeFlags::IS_SHADOW_HOST) {
            return None;
        }
        let slot = self.tree().slots.places.get(&self.id)?;
        let slot = self.tree().get(*slot)?;
        slot.flags.is_in_document().then_some(slot)
    }

    /// What this gets its styles after: the slot that it is shown in, or its parent
    pub(crate) fn styled_parent(&self) -> Option<&Node> {
        self.slot().or_else(|| self.parent_node())
    }

    /// What is shown in this slot, or was when somebody last looked
    pub(crate) fn shown_in_slot(&self) -> &[NodeId] {
        let shown = self.is_slot().then(|| self.tree().slots.shown.get(&self.id));
        shown.flatten().map_or(&[], |shown| shown)
    }

    pub(crate) fn is_slot(&self) -> bool {
        self.data.is_element_with_tag_name(&local_name!("slot"))
    }

    /// What is in a slot, while Stylo is at work
    pub(crate) fn slotted_nodes(&self) -> &[BlitzNode<'_>] {
        let nodes = &self.tree().slots.nodes;
        nodes.get(&self.id).map_or(&[], |nodes| nodes)
    }
}

impl BaseDocument {
    /// Says what all components show. Counts from the next layout on.
    pub fn set_shadow_trees(&mut self, trees: Vec<ShadowTree>) {
        let slots = &mut self.nodes.slots;
        if slots.trees == trees {
            return;
        }
        let old = std::mem::take(&mut slots.trees);
        let (was, is): (HashSet<_>, HashSet<_>) = (old.iter().collect(), trees.iter().collect());
        let changed = was.symmetric_difference(&is);
        let changed = changed.flat_map(|tree| tree.slots().chain([tree.host]));
        let changed: Vec<_> = changed.collect();
        for id in changed {
            if let Some(node) = self.nodes.get_mut(id) {
                node.insert_damage(ALL_DAMAGE);
            }
        }
        let slots = &mut self.nodes.slots;
        slots.shown.clear();
        let mut old = std::mem::take(&mut slots.places);
        let mut moved = Vec::new();
        for tree in &trees {
            slots.shown.insert(tree.host, vec![tree.root]);
            for (id, slot) in &tree.places {
                if let Some(slot) = slot {
                    slots.shown.entry(*slot).or_default().push(*id);
                    slots.places.insert(*id, *slot);
                    if old.remove(id) != Some(*slot) {
                        moved.push(*id);
                    }
                }
            }
        }
        slots.trees = trees;
        // What is in another slot now inherits something else.
        for id in moved.into_iter().chain(old.into_keys()) {
            if let Some(node) = self.nodes.get_mut(id) {
                node.set_restyle_hint(RestyleHint::restyle_subtree());
            }
        }
    }

    /// Gives Stylo a list of what is in each slot, until the opposite is called. No node may come or go in
    /// between.
    pub(crate) fn list_slotted_nodes(&mut self) {
        let shown = self.nodes.slots.shown.iter();
        let lists = shown.map(|(slot, shown)| {
            let nodes = shown.iter().filter_map(|id| self.nodes.get(*id));
            let nodes = nodes.map(|node| {
                // SAFETY: the list is dropped before the nodes can change, see above.
                BlitzNode(unsafe { &*std::ptr::from_ref(node) })
            });
            (*slot, nodes.collect())
        });
        let lists = lists.collect();
        self.nodes.slots.nodes = lists;
    }

    pub(crate) fn forget_slotted_nodes(&mut self) {
        self.nodes.slots.nodes.clear();
    }

    /// The children of an element as people see them. In components these are in the shadow tree, and slots
    /// have what is in the component.
    pub fn shown_children<'a>(&'a self, node: &'a Node) -> &'a [NodeId] {
        self.nodes.slots.shown.get(&node.id).map_or(&node.children[..], |shown| shown)
    }

    /// The element that something is in as people see it.
    pub fn shown_parent(&self, node: &Node) -> Option<NodeId> {
        self.nodes.slots.places.get(&node.id).copied().or(node.parent)
    }

    /// Gives components and slots the children that are shown there.
    pub(crate) fn fill_slots(&mut self) {
        let trees = std::mem::take(&mut self.nodes.slots.trees);
        for tree in &trees {
            let is_there = |id| self.nodes.contains_key(id);
            let is_whole = is_there(tree.host)
                && self.nodes.get(tree.root).and_then(|node| node.parent) == Some(tree.host);
            if is_whole {
                self.fill(tree);
            }
        }
        self.nodes.slots.trees = trees;
    }

    fn fill(&mut self, tree: &ShadowTree) {
        let host = &self.nodes[tree.host];
        // Texts have no damage of their own, so it is on the element around them.
        let is_damaged = host.damage().is_some_and(|damage| !damage.is_empty());
        let mut content: Vec<(NodeId, ThinVec<NodeId>)> = Vec::new();
        // Nothing is known about children that somebody has added since. They stay before the next one.
        let mut new = ThinVec::new();
        let mut places = tree.places.iter();
        for child in host.children.iter().filter(|child| **child != tree.root) {
            let place = places.as_slice().iter().position(|(id, _)| id == child);
            let slot = place.and_then(|index| places.nth(index)).map(|(_, slot)| *slot);
            match slot {
                Some(Some(slot)) if self.nodes.contains_key(slot) => {
                    new.push(*child);
                    match content.iter_mut().find(|(id, _)| *id == slot) {
                        Some((_, content)) => content.append(&mut new),
                        None => content.push((slot, std::mem::take(&mut new))),
                    }
                }
                Some(_) => {}
                None => new.push(*child),
            }
        }
        if let Some((_, last)) = content.last_mut() {
            last.append(&mut new);
        }

        for (slot, content) in content {
            let has_changed = is_damaged
                || content.iter().any(|id| {
                    let node = &self.nodes[*id];
                    node.has_damaged_descendants()
                        || node.damage().is_some_and(|damage| !damage.is_empty())
                });
            let node = &mut self.nodes[slot];
            let own = std::mem::replace(&mut node.children, content);
            self.nodes.slots.kept.push((slot, own));
            if is_damaged {
                self.nodes[slot].insert_damage(ALL_DAMAGE);
            } else if has_changed {
                self.nodes[slot].mark_damaged();
            }
        }
        let own = std::mem::replace(&mut self.nodes[tree.host].children, thin_vec![tree.root]);
        self.nodes.slots.kept.push((tree.host, own));
    }

    /// Gives components and slots their own children back.
    pub(crate) fn empty_slots(&mut self) {
        while let Some((id, children)) = self.nodes.slots.kept.pop() {
            if let Some(node) = self.nodes.get_mut(id) {
                node.children = children;
            }
        }
    }
}
