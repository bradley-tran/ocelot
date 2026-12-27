//! Reads HTML the way browsers do.
//!
//! For pages that run scripts, what is in a `<noscript>` is only text. Read as a part of the page, it would load
//! things that nobody sees, and end the `<head>` where it does not belong in there. Libraries that take over
//! what the server has written find other elements than they expect in both cases, and start all over again.
//!
//! Components can bring their shadow trees along in `<template shadowrootmode>`. Such a tree takes the place of
//! its template, see [`SHADOW`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;

use blitz_dom::{BaseDocument, DocumentConfig, DocumentMutator, NodeId, ns};
use blitz_html::DocumentHtmlParser;
use html5ever::driver::{ParseOpts, parse_document, parse_fragment_for_element};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tokenizer::TokenizerOpts;
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeBuilderOpts, TreeSink};
use html5ever::{Attribute, LocalName, QualName};

use crate::slots::SHADOW;

/// The elements that can have a shadow tree, apart from custom ones.
const HOSTS: [&str; 18] = [
    "article",
    "aside",
    "blockquote",
    "body",
    "div",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "main",
    "nav",
    "p",
    "section",
    "span",
];

fn options(runs_scripts: bool) -> ParseOpts {
    ParseOpts {
        // A byte order mark only says something at the start of a file, and has gone by now. The parser
        // would also leave it out at the start of each part, where it belongs to the text.
        tokenizer: TokenizerOpts {
            discard_bom: false,
            ..Default::default()
        },
        tree_builder: TreeBuilderOpts {
            scripting_enabled: runs_scripts,
            drop_doctype: true,
            ..Default::default()
        },
    }
}

pub fn read_page(html: &str, config: DocumentConfig, runs_scripts: bool) -> BaseDocument {
    let mut doc = BaseDocument::new(config);
    let mut mutator = doc.mutate();
    let trees = Trees::default();
    let sink = Sink::new(&mut mutator, Some(&trees));
    parse_document(sink, options(runs_scripts)).one(StrTendril::from(html));
    drop_templates(&mut mutator, trees);
    drop(mutator);
    doc
}

/// Puts HTML from a script into an element, after what is in there. Browsers only read shadow trees if the
/// script says that it wants them. Gives these.
pub fn read_part(
    mutator: &mut DocumentMutator,
    element: NodeId,
    html: &str,
    has_trees: bool,
) -> Vec<NodeId> {
    let trees = Trees::default();
    let sink = Sink::new(mutator, has_trees.then_some(&trees));
    let html = StrTendril::from(html);
    parse_fragment_for_element(sink, options(true), element, true, None).one(html);
    let trees = drop_templates(mutator, trees);
    // The parser leaves everything in a new node at the end of the document.
    let root = mutator.doc.root_node().id;
    if let Some(made) = mutator.last_child_id(root) {
        let children = mutator.child_ids(made);
        mutator.append_children(element, &children);
        mutator.remove_and_drop_node(made);
    }
    trees
}

/// Gives the shadow trees. Their templates are no part of the page, so nobody needs them anymore.
fn drop_templates(mutator: &mut DocumentMutator, trees: Trees) -> Vec<NodeId> {
    let trees = trees.roots.into_inner().into_iter();
    let trees = trees.map(|(template, tree)| {
        mutator.remove_and_drop_node(template);
        tree
    });
    trees.collect()
}

/// The shadow trees that were found.
#[derive(Default)]
struct Trees {
    /// The trees, by the elements that they belong to.
    hosts: RefCell<HashMap<NodeId, NodeId>>,
    /// The trees, by their templates.
    roots: RefCell<HashMap<NodeId, NodeId>>,
}

/// Makes a page of what the parser finds. Blitz does all of it, apart from shadow trees.
struct Sink<'t, 'm, 'doc> {
    page: DocumentHtmlParser<'m, 'doc>,
    /// Not there if templates of shadow trees are like all others.
    trees: Option<&'t Trees>,
}

impl<'t, 'm, 'doc> Sink<'t, 'm, 'doc> {
    fn new(mutator: &'m mut DocumentMutator<'doc>, trees: Option<&'t Trees>) -> Self {
        let page = DocumentHtmlParser::new(mutator);
        Self { page, trees }
    }
}

impl<'m, 'doc> TreeSink for Sink<'_, 'm, 'doc> {
    type Output = ();
    type Handle = NodeId;
    type ElemName<'a>
        = <DocumentHtmlParser<'m, 'doc> as TreeSink>::ElemName<'a>
    where
        Self: 'a;

    fn allow_declarative_shadow_roots(&self, _: &NodeId) -> bool {
        self.trees.is_some()
    }

    /// Makes a shadow tree for an element. If there cannot be one, its template is like all others.
    fn attach_declarative_shadow(
        &self,
        host: &NodeId,
        template: &NodeId,
        attrs: &[Attribute],
    ) -> bool {
        let Some(trees) = self.trees else {
            return false;
        };
        let can_have_one = {
            let name = self.page.elem_name(host);
            name.ns == ns!(html) && (HOSTS.contains(&&*name.local) || name.local.contains('-'))
        };
        if !can_have_one || trees.hosts.borrow().contains_key(host) {
            return false;
        }
        let name = QualName::new(None, ns!(html), LocalName::from(SHADOW));
        let says_how = |attr: &&Attribute| attr.name.local.starts_with("shadowroot");
        let attrs = attrs.iter().filter(says_how).cloned().collect();
        let root = self.create_element(name, attrs, ElementFlags::default());
        self.append(host, NodeOrText::AppendNode(root));
        trees.hosts.borrow_mut().insert(*host, root);
        trees.roots.borrow_mut().insert(*template, root);
        true
    }

    fn get_template_contents(&self, template: &NodeId) -> NodeId {
        let root = |trees: &Trees| trees.roots.borrow().get(template).copied();
        let root = self.trees.and_then(root);
        root.unwrap_or_else(|| self.page.get_template_contents(template))
    }

    fn finish(self) {
        self.page.finish();
    }

    fn parse_error(&self, message: Cow<'static, str>) {
        self.page.parse_error(message);
    }

    fn get_document(&self) -> NodeId {
        self.page.get_document()
    }

    fn elem_name<'a>(&'a self, element: &'a NodeId) -> Self::ElemName<'a> {
        self.page.elem_name(element)
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> NodeId {
        self.page.create_element(name, attrs, flags)
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.page.create_comment(text)
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> NodeId {
        self.page.create_pi(target, data)
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        self.page.append(parent, child);
    }

    fn append_before_sibling(&self, sibling: &NodeId, new: NodeOrText<NodeId>) {
        self.page.append_before_sibling(sibling, new);
    }

    fn append_based_on_parent_node(
        &self,
        element: &NodeId,
        previous: &NodeId,
        child: NodeOrText<NodeId>,
    ) {
        self.page
            .append_based_on_parent_node(element, previous, child);
    }

    fn append_doctype_to_document(&self, name: StrTendril, public: StrTendril, system: StrTendril) {
        self.page.append_doctype_to_document(name, public, system);
    }

    fn same_node(&self, one: &NodeId, other: &NodeId) -> bool {
        self.page.same_node(one, other)
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.page.set_quirks_mode(mode);
    }

    fn add_attrs_if_missing(&self, element: &NodeId, attrs: Vec<Attribute>) {
        self.page.add_attrs_if_missing(element, attrs);
    }

    fn remove_from_parent(&self, node: &NodeId) {
        self.page.remove_from_parent(node);
    }

    /// The parser moves what is in an element when tags end in the wrong order. A shadow tree stays.
    fn reparent_children(&self, from: &NodeId, to: &NodeId) {
        self.page.reparent_children(from, to);
        let hosts = self.trees.map(|trees| trees.hosts.borrow());
        if let Some(tree) = hosts.and_then(|hosts| hosts.get(from).copied()) {
            self.page.append(from, NodeOrText::AppendNode(tree));
        }
    }
}
