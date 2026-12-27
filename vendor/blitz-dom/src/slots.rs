//! Lays out components with a shadow tree. What is in such a component appears where the slots of its
//! shadow tree are.
//!
//! Styles and scripts see the page as it was written, with the shadow tree as one more child of the
//! component. Only while boxes are made and placed, the children of components and slots are the ones that
//! are shown there.

use blitz_traits::node_id::NodeId;
use std::collections::{HashMap, HashSet};
use thin_vec::{ThinVec, thin_vec};

use crate::{BaseDocument, Node};
use crate::layout::damage::ALL_DAMAGE;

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
}

impl BaseDocument {
    /// Says what all components show. Counts from the next layout on.
    pub fn set_shadow_trees(&mut self, trees: Vec<ShadowTree>) {
        if self.slots.trees == trees {
            return;
        }
        let old = std::mem::take(&mut self.slots.trees);
        let (was, is): (HashSet<_>, HashSet<_>) = (old.iter().collect(), trees.iter().collect());
        let changed = was.symmetric_difference(&is);
        let changed = changed.flat_map(|tree| tree.slots().chain([tree.host]));
        let changed: Vec<_> = changed.collect();
        for id in changed {
            if let Some(node) = self.nodes.get_mut(id) {
                node.insert_damage(ALL_DAMAGE);
            }
        }
        self.slots.shown.clear();
        self.slots.places.clear();
        for tree in &trees {
            self.slots.shown.insert(tree.host, vec![tree.root]);
            for (id, slot) in &tree.places {
                if let Some(slot) = slot {
                    self.slots.shown.entry(*slot).or_default().push(*id);
                    self.slots.places.insert(*id, *slot);
                }
            }
        }
        self.slots.trees = trees;
    }

    /// The children of an element as people see them. In components these are in the shadow tree, and slots
    /// have what is in the component.
    pub fn shown_children<'a>(&'a self, node: &'a Node) -> &'a [NodeId] {
        self.slots.shown.get(&node.id).map_or(&node.children[..], |shown| shown)
    }

    /// The element that something is in as people see it.
    pub fn shown_parent(&self, node: &Node) -> Option<NodeId> {
        self.slots.places.get(&node.id).copied().or(node.parent)
    }

    /// Gives components and slots the children that are shown there.
    pub(crate) fn fill_slots(&mut self) {
        let trees = std::mem::take(&mut self.slots.trees);
        for tree in &trees {
            let is_there = |id| self.nodes.contains_key(id);
            let is_whole = is_there(tree.host)
                && self.nodes.get(tree.root).and_then(|node| node.parent) == Some(tree.host);
            if is_whole {
                self.fill(tree);
            }
        }
        self.slots.trees = trees;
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
            self.slots.kept.push((slot, own));
            if is_damaged {
                self.nodes[slot].insert_damage(ALL_DAMAGE);
            } else if has_changed {
                self.nodes[slot].mark_damaged();
            }
        }
        let own = std::mem::replace(&mut self.nodes[tree.host].children, thin_vec![tree.root]);
        self.slots.kept.push((tree.host, own));
    }

    /// Gives components and slots their own children back.
    pub(crate) fn empty_slots(&mut self) {
        while let Some((id, children)) = self.slots.kept.pop() {
            if let Some(node) = self.nodes.get_mut(id) {
                node.children = children;
            }
        }
    }
}
