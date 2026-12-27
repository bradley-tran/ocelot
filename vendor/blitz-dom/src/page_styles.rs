//! Keeps the stylesheets of a page in the order that they have there.
//!
//! The order decides which of two equal rules counts. Scripts add stylesheets in any order and at any place,
//! and also move them, so the order is only worked out when styles are.

use std::collections::HashSet;

use blitz_traits::node_id::NodeId;
use style::dom::TNode;
use style::stylesheets::{DocumentStyleSheet, Origin};

use crate::BaseDocument;
use crate::stylo::BlitzNode;

/// The stylesheets of a page, without those in shadow trees
#[derive(Default)]
pub(crate) struct PageStyles {
    /// Stylesheets that are not an element of the page. They come after those.
    adopted: Vec<DocumentStyleSheet>,
    /// Whether there may be others now, or another order.
    is_changed: bool,
}

impl PageStyles {
    pub(crate) fn note_change(&mut self) {
        self.is_changed = true;
    }

    pub(crate) fn adopt(&mut self, sheets: Vec<DocumentStyleSheet>) {
        self.adopted = sheets;
        self.is_changed = true;
    }
}

impl BaseDocument {
    /// The elements that have stylesheets for the page, in its order
    fn page_stylesheet_owners(&self) -> Vec<NodeId> {
        let owners = self.nodes_to_stylesheet.keys().copied();
        let mut owners: Vec<_> = owners.filter(|id| !self.is_scoped(*id)).collect();
        owners.sort_by_cached_key(|id| self.tree_path(*id));
        owners
    }

    /// Tells Stylo about the stylesheets that are new, gone or somewhere else.
    pub(crate) fn flush_page_styles(&mut self) {
        if !std::mem::take(&mut self.page_styles.is_changed) {
            return;
        }
        let owners = self.page_stylesheet_owners();
        let mut moved = Vec::new();
        for id in &owners {
            let parent = self.nodes[*id].parent_node().map(BlitzNode);
            let parent = parent.and_then(|parent| parent.as_element());
            let root = parent.map(|parent| selectors::Element::opaque(&parent));
            let sheet = &self.nodes_to_stylesheet[id].0;
            if sheet.set_scope_root(root) {
                moved.push(sheet.heap_ptr());
            }
        }
        let own = owners.iter().map(|id| &self.nodes_to_stylesheet[id]);
        let sheets: Vec<_> = own.chain(&self.page_styles.adopted).cloned().collect();

        let guard = self.guard.read();
        let stylist = &mut self.stylist;
        let address = |sheet: &DocumentStyleSheet| sheet.0.heap_ptr();
        let kept: HashSet<_> = sheets.iter().map(address).collect();
        let mut known = HashSet::new();
        for index in (0..stylist.sheet_count(Origin::Author)).rev() {
            let sheet = stylist.sheet_at(Origin::Author, index).unwrap().clone();
            if kept.contains(&address(&sheet)) {
                known.insert(address(&sheet));
            } else {
                stylist.remove_stylesheet(sheet, &guard);
            }
        }
        for (index, sheet) in sheets.into_iter().enumerate() {
            let Some(next) = stylist.sheet_at(Origin::Author, index).cloned() else {
                stylist.append_stylesheet(sheet, &guard);
                continue;
            };
            if next == sheet {
                continue;
            }
            if known.contains(&address(&sheet)) {
                stylist.remove_stylesheet(sheet.clone(), &guard);
            }
            stylist.insert_stylesheet_before(sheet, next, &guard);
        }
        if moved.iter().any(|sheet| known.contains(sheet)) {
            // A `@scope` can be about another element now.
            stylist.force_stylesheet_origins_dirty(Origin::Author.into());
        }
    }
}
