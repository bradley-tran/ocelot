//! The styles of components with a shadow tree.
//!
//! A shadow tree is an element of its own here, [`SHADOW_ROOT`], and one of the children of the component that
//! it belongs to. Its stylesheets only count for what is in it, apart from `:host` and `::slotted()`, and the
//! ones of the page do not count there. Stylo does all of this when it knows where shadow trees are.

use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::sync::atomic::AtomicBool;

use blitz_traits::node_id::NodeId;
use style::author_styles::AuthorStyles;
use style::invalidation::element::restyle_hints::RestyleHint;
use style::media_queries::MediaList;
use style::servo_arc::Arc as ServoArc;
use style::stylesheets::{CssRule, DocumentStyleSheet, Origin, Stylesheet, StylesheetContents};
use style::stylist::CascadeData;

use crate::node::{NodeFlags, SpecialElementData};
use crate::{BaseDocument, Node};

/// The name of the elements that hold shadow trees.
pub const SHADOW_ROOT: &str = "ocelot-shadow";

/// What there is to know about a shadow tree
#[derive(Default)]
pub struct ShadowRootData {
    /// The elements in it that have stylesheets
    sheets: Vec<NodeId>,
    /// Stylesheets that are not in it. They come after those.
    adopted: Vec<DocumentStyleSheet>,
    styles: AuthorStyles<DocumentStyleSheet>,
    /// Whether something in the same stylesheets as before is new
    is_stale: bool,
}

/// The shadow trees of a page
#[derive(Default)]
pub(crate) struct ShadowRoots {
    all: HashSet<NodeId>,
    /// The ones whose stylesheets have changed
    changed: HashSet<NodeId>,
    /// The shadow trees that stylesheets are in, by the elements that the stylesheets belong to
    scopes: HashMap<NodeId, NodeId>,
    /// Stylesheets by their text. A page can have hundreds of the same component, and Stylo works out what is
    /// in a stylesheet once if they share it.
    contents: HashMap<String, ServoArc<StylesheetContents>>,
}

impl Node {
    pub fn is_shadow_root(&self) -> bool {
        self.shadow_root_data().is_some()
    }

    fn shadow_root_data(&self) -> Option<&ShadowRootData> {
        match &self.element_data()?.special_data {
            SpecialElementData::ShadowRoot(root) => Some(root),
            _ => None,
        }
    }

    /// What the stylesheets of a shadow tree say
    pub(crate) fn shadow_styles(&self) -> Option<&CascadeData> {
        self.shadow_root_data().map(|root| &*root.styles.data)
    }

    /// The shadow tree of a component
    pub fn shadow_root(&self) -> Option<&Node> {
        if !self.flags.contains(NodeFlags::IS_SHADOW_HOST) {
            return None;
        }
        let mut children = self.children.iter().map(|id| self.with(*id));
        children.find(|child| child.is_shadow_root())
    }

    /// The shadow tree that something on the page is in
    pub fn containing_shadow_root(&self) -> Option<&Node> {
        if !self.flags.contains(NodeFlags::IS_IN_SHADOW_TREE) {
            return None;
        }
        std::iter::successors(self.parent_node(), |node| node.parent_node())
            .find(|node| node.is_shadow_root())
    }

    /// Where a stylesheet counts that is a child of this node
    fn scope_inside(&self) -> Option<NodeId> {
        if self.is_shadow_root() {
            return Some(self.id);
        }
        self.containing_shadow_root().map(|root| root.id)
    }
}

impl BaseDocument {
    /// Notices that something has become part of the page. What is around it has to be there already.
    pub(crate) fn note_shadow_tree(&mut self, id: NodeId) {
        let node = &self.nodes[id];
        let around = node.parent_node();
        let is_inside = around.is_some_and(|parent| {
            parent.flags.contains(NodeFlags::IS_IN_SHADOW_TREE) || parent.is_shadow_root()
        });
        let host = around.map(|host| host.id).filter(|_| node.is_shadow_root());
        self.nodes[id].flags.set(NodeFlags::IS_IN_SHADOW_TREE, is_inside);
        if let Some(host) = host {
            self.nodes[host].flags.insert(NodeFlags::IS_SHADOW_HOST);
            self.shadow_roots.all.insert(id);
            self.shadow_roots.changed.insert(id);
        }
    }

    pub(crate) fn forget_shadow_tree(&mut self, id: NodeId) {
        self.shadow_roots.all.remove(&id);
        self.shadow_roots.changed.remove(&id);
    }

    /// The shadow tree that the children of a node are in. Asks nothing if the page has none.
    pub(crate) fn scope_inside(&self, id: Option<NodeId>) -> Option<NodeId> {
        if self.shadow_roots.all.is_empty() {
            return None;
        }
        self.get_node(id?)?.scope_inside()
    }

    /// Lets the stylesheets in something count where they are now, after it was moved to another tree.
    pub(crate) fn update_scopes(&mut self, id: NodeId) {
        let mut sheets = Vec::new();
        self.iter_subtree_mut(id, |id, doc| {
            doc.note_shadow_tree(id);
            if let Some(sheet) = doc.nodes_to_stylesheet.get(&id) {
                sheets.push((id, sheet.clone()));
            }
        });
        for (id, sheet) in sheets {
            self.remove_stylesheet_of_node(id);
            self.add_stylesheet_for_node(sheet, id);
        }
    }

    /// Whether a stylesheet is one of a shadow tree
    pub(crate) fn is_scoped(&self, owner: NodeId) -> bool {
        self.shadow_roots.scopes.contains_key(&owner)
    }

    /// Lets a stylesheet count in the shadow tree that its element is in. Tells whether it is in one.
    pub(crate) fn scope_stylesheet(&mut self, owner: NodeId) -> bool {
        let Some(root) = self.nodes[owner].containing_shadow_root() else {
            return false;
        };
        let root = root.id;
        self.shadow_roots.scopes.insert(owner, root);
        if let Some(data) = self.shadow_root_data_mut(root) {
            data.sheets.push(owner);
        }
        self.shadow_roots.changed.insert(root);
        true
    }

    /// The opposite, for a stylesheet that is gone. Tells whether it was one of a shadow tree.
    pub(crate) fn unscope_stylesheet(&mut self, owner: NodeId) -> bool {
        let Some(root) = self.shadow_roots.scopes.remove(&owner) else {
            return false;
        };
        if let Some(data) = self.shadow_root_data_mut(root) {
            data.sheets.retain(|id| *id != owner);
            self.shadow_roots.changed.insert(root);
        }
        true
    }

    /// Notices that something has another place in the same tree, and with it maybe the stylesheets there.
    pub(crate) fn note_move(&mut self, scope: Option<NodeId>) {
        match scope {
            Some(root) => _ = self.shadow_roots.changed.insert(root),
            None => self.page_styles.note_change(),
        }
    }

    /// What the stylesheets of all shadow trees say
    pub(crate) fn all_shadow_styles(&self) -> impl Iterator<Item = &CascadeData> {
        let roots = self.shadow_roots.all.iter();
        roots.filter_map(|id| self.nodes.get(*id)?.shadow_styles())
    }

    /// Notes that something in a stylesheet has changed, for the shadow trees that use it. Tells whether Stylo
    /// has to know about it for the page, too.
    pub(crate) fn note_sheet_change(&mut self, sheet: &DocumentStyleSheet) -> bool {
        let ShadowRoots { all, changed, .. } = &mut self.shadow_roots;
        changed.extend(all.iter().filter(|id| {
            let data = self.nodes.get(**id).and_then(Node::shadow_root_data);
            data.is_some_and(|data| {
                let mut own = data.sheets.iter();
                own.any(|id| self.nodes_to_stylesheet.get(id) == Some(sheet))
                    || data.adopted.contains(sheet)
            })
        }));
        let count = self.stylist.sheet_count(Origin::Author);
        (0..count).any(|index| self.stylist.sheet_at(Origin::Author, index) == Some(sheet))
    }

    pub(crate) fn note_all_scoped_changes(&mut self) {
        let ShadowRoots { all, changed, .. } = &mut self.shadow_roots;
        changed.extend(all.iter());
    }

    /// Notes that a stylesheet has arrived that another one asks for with `@import`.
    pub(crate) fn note_scoped_import(&mut self) {
        let guard = self.guard.read();
        let has_import = |id: &NodeId| {
            let sheet = self.nodes_to_stylesheet.get(id);
            sheet.is_some_and(|sheet| {
                let rules = &sheet.0.contents.read_with(&guard).rules;
                let mut rules = rules.read_with(&guard).0.iter();
                rules.any(|rule| matches!(rule, CssRule::Import(_)))
            })
        };
        let roots = self.shadow_roots.all.iter().filter(|id| {
            let data = self.nodes.get(**id).and_then(Node::shadow_root_data);
            data.is_some_and(|data| data.sheets.iter().any(has_import))
        });
        let roots: Vec<_> = roots.copied().collect();
        drop(guard);
        for root in roots {
            if let Some(data) = self.shadow_root_data_mut(root) {
                data.is_stale = true;
            }
            self.shadow_roots.changed.insert(root);
        }
    }

    /// Gives the page or a shadow tree stylesheets that are not in it.
    pub fn set_adopted_stylesheets(&mut self, root: NodeId, sheets: Vec<DocumentStyleSheet>) {
        // Only the last place of a stylesheet counts.
        let is_last = |(index, sheet): &(usize, &_)| !sheets[index + 1..].contains(sheet);
        let last = sheets.iter().enumerate().filter(is_last);
        let sheets: Vec<_> = last.map(|(_, sheet)| sheet.clone()).collect();
        if root == self.root_node_id {
            self.page_styles.adopt(sheets);
        } else if let Some(data) = self.shadow_root_data_mut(root)
            && data.adopted != sheets
        {
            data.adopted = sheets;
            self.shadow_roots.changed.insert(root);
        }
    }

    fn shadow_root_data_mut(&mut self, root: NodeId) -> Option<&mut ShadowRootData> {
        let element = self.nodes.get_mut(root)?.element_data_mut()?;
        match &mut element.special_data {
            SpecialElementData::ShadowRoot(data) => Some(data),
            _ => None,
        }
    }

    /// The same as [`BaseDocument::make_stylesheet`], but equal ones share what is in them.
    pub fn make_shared_stylesheet(&mut self, css: &str) -> DocumentStyleSheet {
        if let Some(contents) = self.shadow_roots.contents.get(css) {
            return DocumentStyleSheet(ServoArc::new(Stylesheet {
                contents: self.guard.wrap(contents.clone()),
                shared_lock: self.guard.clone(),
                media: ServoArc::new(self.guard.wrap(MediaList::empty())),
                disabled: AtomicBool::new(false),
                scope_root: RwLock::default(),
            }));
        }
        const MANY: usize = 1_000;
        let known = &mut self.shadow_roots.contents;
        if known.len() > MANY {
            known.retain(|_, contents| !contents.is_unique());
        }
        let sheet = self.make_stylesheet(css, Origin::Author);
        let contents = sheet.0.contents.read_with(&self.guard.read()).clone();
        self.shadow_roots.contents.insert(css.to_owned(), contents);
        sheet
    }

    /// Makes sure that nothing else changes with a stylesheet, and that Stylo notices the change.
    pub(crate) fn stop_sharing_stylesheet(&mut self, sheet: &DocumentStyleSheet) {
        let own = {
            let guard = self.guard.read();
            let contents = sheet.0.contents.read_with(&guard);
            let is_shared = !contents.is_unique();
            is_shared.then(|| contents.deep_clone(&self.guard, None, &guard))
        };
        if let Some(own) = own {
            *sheet.0.contents.write_with(&mut self.guard.write()) = own;
        }
    }

    /// Where an element of a tree is, to put several in the order of the page
    fn path_in_tree(&self, root: NodeId, id: NodeId) -> Vec<usize> {
        let nodes = std::iter::successors(self.get_node(id), |node| node.parent_node());
        let nodes = nodes.take_while(|node| node.id != root);
        let mut path: Vec<_> = nodes.map(|node| node.child_index().unwrap_or(0)).collect();
        path.reverse();
        path
    }

    /// Works out what the stylesheets of shadow trees say if any have changed.
    pub(crate) fn flush_shadow_styles(&mut self) {
        let changed = std::mem::take(&mut self.shadow_roots.changed);
        if changed.is_empty() {
            return;
        }
        for id in changed {
            let Some(data) = self.nodes.get(id).and_then(Node::shadow_root_data) else {
                continue;
            };
            let mut own = data.sheets.clone();
            if own.len() > 1 {
                own.sort_by_cached_key(|sheet| self.path_in_tree(id, *sheet));
            }
            let own = own.iter().filter_map(|id| self.nodes_to_stylesheet.get(id));
            let sheets: Vec<_> = own.chain(&data.adopted).cloned().collect();

            let mut styles = AuthorStyles::new();
            if data.is_stale {
                // Stylo uses what it knows about the same stylesheets, unless that is what there was before.
                styles.data = data.styles.data.clone();
            }
            let guard = self.guard.read();
            for sheet in sheets {
                styles.stylesheets.append_stylesheet(sheet, &guard);
            }
            styles.flush(&mut self.stylist, &guard);
            drop(guard);

            let host = self.nodes[id].parent;
            let Some(data) = self.shadow_root_data_mut(id) else {
                continue;
            };
            let is_new = !ServoArc::ptr_eq(&data.styles.data, &styles.data);
            data.styles = styles;
            data.is_stale = false;
            if let Some(host) = host.filter(|_| is_new) {
                self.nodes[host].set_restyle_hint(RestyleHint::restyle_subtree());
            }
        }
        self.stylist.remove_unique_author_data_cache_entries();
    }
}
