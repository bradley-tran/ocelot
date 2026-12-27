//! Reads HTML the way browsers do that run scripts.
//!
//! What is in a `<noscript>` is only text then. Read as a part of the page, it would load things that
//! nobody sees, and end the `<head>` where it does not belong in there. Libraries that take over what the
//! server has written find other elements than they expect in both cases, and start all over again.

use blitz_dom::{BaseDocument, DocumentConfig, DocumentMutator, NodeId};
use blitz_html::DocumentHtmlParser;
use html5ever::driver::{ParseOpts, parse_document, parse_fragment_for_element};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tokenizer::TokenizerOpts;
use html5ever::tree_builder::TreeBuilderOpts;

fn options() -> ParseOpts {
    ParseOpts {
        // A byte order mark only says something at the start of a file, and has gone by now. The parser
        // would also leave it out at the start of each part, where it belongs to the text.
        tokenizer: TokenizerOpts {
            discard_bom: false,
            ..Default::default()
        },
        tree_builder: TreeBuilderOpts {
            scripting_enabled: true,
            drop_doctype: true,
            ..Default::default()
        },
    }
}

pub fn read_page(html: &str, config: DocumentConfig) -> BaseDocument {
    let mut doc = BaseDocument::new(config);
    let mut mutator = doc.mutate();
    parse_document(DocumentHtmlParser::new(&mut mutator), options()).one(StrTendril::from(html));
    drop(mutator);
    doc
}

/// Puts HTML into an element.
pub fn read_part(mutator: &mut DocumentMutator, element: NodeId, html: &str) {
    let sink = DocumentHtmlParser::new(mutator);
    parse_fragment_for_element(sink, options(), element, true, None).one(StrTendril::from(html));
    // The parser leaves everything in a new node at the end of the document.
    let root = mutator.doc.root_node().id;
    let Some(made) = mutator.last_child_id(root) else {
        return;
    };
    let children = mutator.child_ids(made);
    mutator.append_children(element, &children);
    mutator.remove_and_drop_node(made);
}
