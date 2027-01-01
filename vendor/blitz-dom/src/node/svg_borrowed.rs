//! What an inline `<svg>` shows that is not in it: `<use href="#search">` can mean a symbol of another `<svg>`
//! on the page, and `<use href="/icons.svg#search">` one in a file. Many sites have all their icons there.
//!
//! usvg only gets one `<svg>`, so these parts are added to its source.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;

use blitz_traits::net::{Bytes, NetHandler};
use blitz_traits::node_id::NodeId;
use html_escape::encode_quoted_attribute_to_string;
use markup5ever::{local_name, ns};
use url::Url;
use usvg::roxmltree;

use super::Node;
use crate::BaseDocument;
use crate::layout::damage::ALL_DAMAGE;
use crate::net::{Resource, ResourceHandler};

/// The most parts that one `<svg>` gets, and about how many bytes they have at most. Parts can refer to
/// others, so a small page could ask for very many.
const MOST_PARTS: usize = 200;
const MOST_BYTES: usize = 1 << 20;

/// Elements that take something from the one that their `href` names. Others have links or pictures there.
const BORROWERS: [&str; 6] =
    ["use", "textPath", "linearGradient", "radialGradient", "pattern", "filter"];

/// Where a part is
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Place {
    Page,
    /// In the file with this address
    File(String),
}

/// What the `<svg>`s of a page have borrowed
#[derive(Default)]
pub(crate) struct Borrowed {
    /// The files with symbols by their address, as soon as they have been asked for
    files: HashMap<String, Option<Arc<SymbolFile>>>,
    /// The `<svg>`s that lack a file or an element of the page with an id
    lacking: HashMap<Lack, HashSet<NodeId>>,
}

/// Something that could still arrive
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Lack {
    Element(String),
    File(String),
}

/// An `<svg>` as usvg can read it
pub(crate) struct SvgSource {
    pub text: String,
    pub lacks: Vec<Lack>,
}

/// A file with symbols
#[derive(Debug)]
pub struct SymbolFile {
    text: String,
    parts: HashMap<String, FilePart>,
    /// The ids in it and where they are, in order
    ids: Vec<(usize, String)>,
    /// The ids that it refers to and where, in order
    references: Vec<(usize, String)>,
}

#[derive(Debug)]
struct FilePart {
    range: Range<usize>,
    /// The declarations of the namespaces that it needs
    namespaces: String,
}

impl SymbolFile {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let xml = roxmltree::Document::parse_with_options(text, options)
            .map_err(|error| error.to_string())?;
        let mut file = Self {
            text: text.to_owned(),
            parts: HashMap::new(),
            ids: Vec::new(),
            references: Vec::new(),
        };
        for node in xml.descendants().filter(|node| node.is_element()) {
            let start = node.range().start;
            let is_borrower = BORROWERS.contains(&node.tag_name().name());
            for attribute in node.attributes() {
                let value = attribute.value();
                let ids = ids_in(value).map(|id| (start, id.to_owned()));
                file.references.extend(ids);
                if attribute.name() == "href" && is_borrower {
                    let id = value.strip_prefix('#').map(|id| (start, id.to_owned()));
                    file.references.extend(id);
                }
            }
            let Some(id) = node.attribute("id") else {
                continue;
            };
            file.ids.push((start, id.to_owned()));
            let mut namespaces = String::new();
            for namespace in node.namespaces().filter(|known| known.name() != Some("xml")) {
                namespaces.push_str(" xmlns");
                if let Some(name) = namespace.name() {
                    let _ = write!(namespaces, ":{name}");
                }
                namespaces.push_str("=\"");
                encode_quoted_attribute_to_string(namespace.uri(), &mut namespaces);
                namespaces.push('"');
            }
            let range = node.range();
            file.parts.entry(id.to_owned()).or_insert(FilePart { range, namespaces });
        }
        Ok(file)
    }
}

/// Those of a list in order that are in a part of the file
fn within<'a>(list: &'a [(usize, String)], range: &Range<usize>) -> impl Iterator<Item = &'a str> {
    let [start, end] =
        [range.start, range.end].map(|end| list.partition_point(|(place, _)| *place < end));
    list[start..end].iter().map(|(_, id)| id.as_str())
}

/// The ids in the `url(#id)`s of an attribute
fn ids_in(value: &str) -> impl Iterator<Item = &str> {
    value.split("url(").skip(1).filter_map(|rest| {
        let id = rest.trim_start_matches([' ', '"', '\'']).strip_prefix('#')?;
        id.split([')', '"', '\'', ' ']).next()
    })
}

/// Gets a file with symbols.
pub(crate) struct SymbolFileHandler;

impl NetHandler for ResourceHandler<SymbolFileHandler> {
    fn error(self: Box<Self>, url: String, error: String) {
        self.respond(url, Err(error));
    }

    fn bytes(self: Box<Self>, resolved_url: String, bytes: Bytes) {
        let file = SymbolFile::parse(&bytes);
        self.respond(resolved_url, file.map(|file| Resource::Symbols(Arc::new(file))));
    }
}

/// Collects what an `<svg>` and the parts that it gets refer to.
struct Search<'a> {
    doc: &'a BaseDocument,
    /// The ids that the source already has
    known: HashSet<&'a str>,
    wanted: Vec<(Place, &'a str)>,
}

impl<'a> Search<'a> {
    fn look_in(&mut self, node: &'a Node) {
        if let Some(element) = node.element_data() {
            for attribute in element.attrs() {
                if attribute.name.local == local_name!("id") {
                    self.known.insert(&attribute.value);
                }
                let ids = ids_in(&attribute.value).map(|id| (Place::Page, id));
                self.wanted.extend(ids);
            }
            let href = BORROWERS.contains(&&*element.name.local).then(|| element.svg_href());
            self.wanted.extend(href.flatten().and_then(|href| self.doc.place_of(href)));
        }
        for child in &node.children {
            self.look_in(&self.doc.nodes[*child]);
        }
    }
}

impl BaseDocument {
    /// Where a reference leads and the id there. Files only count if the page could also read them.
    fn place_of<'a>(&self, href: &'a str) -> Option<(Place, &'a str)> {
        let (address, id) = href.trim().split_once('#').filter(|(_, id)| !id.is_empty())?;
        if address.is_empty() {
            return Some((Place::Page, id));
        }
        let url = self.url.resolve_relative(address)?;
        if self.url.is_same_document(&url) {
            return Some((Place::Page, id));
        }
        let page: &Url = &self.url;
        let is_own = url.origin() == page.origin() || [&url, page].iter().all(|url| url.scheme() == "file");
        is_own.then(|| (Place::File(url.into()), id))
    }

    /// The element of the page that an `<svg>` means with an id. It can't be one around it.
    fn part_of_page(&self, id: &str, svg_id: NodeId) -> Option<&Node> {
        let is_usable = |part: &NodeId| {
            let is_svg = |element: &crate::ElementData| element.name.ns == ns!(svg);
            let mut around = std::iter::successors(Some(svg_id), |id| self.nodes[*id].parent);
            self.nodes[*part].element_data().is_some_and(is_svg) && !around.any(|id| id == *part)
        };
        let first = self.get_element_by_id(id).filter(is_usable);
        let found = first.or_else(|| self.get_elements_by_id(id).iter().copied().find(is_usable));
        found.map(|part| &self.nodes[part])
    }

    /// The source of an inline `<svg>` with everything that it uses from elsewhere, and with another width
    /// and height if they are given.
    pub(crate) fn svg_source(&self, svg_id: NodeId, size: Option<(f32, f32)>) -> SvgSource {
        const END: &str = "</svg>";
        let svg = &self.nodes[svg_id];
        let mut source = SvgSource {
            text: svg.sized_svg_source(size),
            lacks: Vec::new(),
        };
        let mut search = Search {
            doc: self,
            known: HashSet::new(),
            wanted: Vec::new(),
        };
        search.look_in(svg);

        let has_sheet = svg.has_style_element();
        let mut parts = String::new();
        let mut count = 0;
        while let Some((place, id)) = search.wanted.pop() {
            if search.known.contains(id) || count == MOST_PARTS || parts.len() > MOST_BYTES {
                continue;
            }
            match &place {
                Place::Page => {
                    let Some(part) = self.part_of_page(id, svg_id) else {
                        source.lacks.push(Lack::Element(id.to_owned()));
                        continue;
                    };
                    search.look_in(part);
                    parts.push_str("<defs>");
                    part.write_borrowed_source(has_sheet, &mut parts);
                }
                Place::File(address) => {
                    let Some(Some(file)) = self.borrowed.files.get(address) else {
                        source.lacks.push(Lack::File(address.clone()));
                        continue;
                    };
                    let Some(part) = file.parts.get(id) else {
                        continue;
                    };
                    search.known.extend(within(&file.ids, &part.range));
                    let ids = within(&file.references, &part.range);
                    search.wanted.extend(ids.map(|id| (place.clone(), id)));
                    let _ = write!(parts, "<defs{}>", part.namespaces);
                    parts.push_str(&file.text[part.range.clone()]);
                }
            }
            parts.push_str("</defs>");
            count += 1;
        }
        if count > 0 && source.text.ends_with(END) {
            source.text.truncate(source.text.len() - END.len());
            source.text.push_str(&parts);
            source.text.push_str(END);
        }
        source
    }

    /// Makes sure that an `<svg>` is drawn again when what it lacks arrives, and asks for the files.
    pub(crate) fn note_lacks(&mut self, svg_id: NodeId, lacks: Vec<Lack>) {
        for lack in lacks {
            if let Lack::File(address) = &lack
                && !self.borrowed.files.contains_key(address)
                && let Ok(url) = Url::parse(address)
            {
                self.borrowed.files.insert(address.clone(), None);
                let mut request = self.build_request(url.clone());
                let accepted = blitz_traits::net::http::HeaderValue::from_static("image/svg+xml,*/*;q=0.5");
                request.headers.insert(blitz_traits::net::http::header::ACCEPT, accepted);
                let handler = ResourceHandler::boxed(
                    self.tx.clone(),
                    self.id(),
                    None,
                    url,
                    self.shell_provider.clone(),
                    SymbolFileHandler,
                );
                self.net_provider.fetch(self.id(), request, handler);
            }
            self.borrowed.lacking.entry(lack).or_default().insert(svg_id);
        }
    }

    pub(crate) fn symbols_arrived(&mut self, address: String, file: Arc<SymbolFile>) {
        self.borrowed.files.insert(address.clone(), Some(file));
        self.redraw_svgs_that_lack(&Lack::File(address));
    }

    /// An element with this id is part of the page now.
    pub(crate) fn redraw_svgs_with_reference(&mut self, id: &str) {
        if !self.borrowed.lacking.is_empty() {
            self.redraw_svgs_that_lack(&Lack::Element(id.to_owned()));
        }
    }

    fn redraw_svgs_that_lack(&mut self, lack: &Lack) {
        for svg_id in self.borrowed.lacking.remove(lack).into_iter().flatten() {
            let Some(node) = self.nodes.get_mut(svg_id) else {
                continue;
            };
            if node.data.is_element_with_tag_name(&local_name!("svg")) {
                node.clear_layout_cache();
                node.insert_damage(ALL_DAMAGE);
            }
        }
    }
}
