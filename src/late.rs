//! Pictures that pages leave to their scripts, which load each of them when the user gets near it. A page
//! that runs no scripts would only show a placeholder.

use blitz_dom::{BaseDocument, LocalName, Node, NodeId, QualName, ns};
use rustc_hash::FxHashSet;

use crate::dom::{attr, inside, tag};

/// Marks pictures that this module has made visible. The styles in `page.rs` use it.
const LATE: &str = "ocelot-late";
/// Marks pictures that the page also shows in another way. The styles in `page.rs` use it.
const COVERED: &str = "ocelot-covered";

/// Where scripts look for the address of a picture. The names come from the usual libraries for this.
const SOURCES: [&str; 9] = [
    "data-src",
    "data-lazy-src",
    "data-original",
    "data-original-src",
    "data-default-src",
    "data-lazy",
    "data-img-src",
    "data-image-src",
    "data-echo",
];
/// The same for lists of versions.
const SOURCE_SETS: [&str; 5] = [
    "data-srcset",
    "data-lazy-srcset",
    "data-original-srcset",
    "data-original-set",
    "data-src-set",
];
/// Some addresses leave out the width, for scripts to fill in one that suits the screen. All sites offer
/// this one.
const WIDTH: &str = "480";

/// Gives the pictures their real addresses. Leaves out the ones that the page shows again for browsers
/// without scripts.
pub fn show(doc: &mut BaseDocument) {
    let everything = || inside(doc, doc.root_node().id);
    let mut offered = FxHashSet::default();
    for noscript in everything().filter(|node| tag(node) == "noscript") {
        offered.extend(pictures_in(doc, noscript).filter_map(|image| attr(image, "src")));
    }
    let mut changes = Vec::new();
    for image in everything().filter(|node| tag(node) == "img" && is_placeholder(node)) {
        let parent = image.parent.and_then(|id| doc.get_node(id));
        let picture = parent.filter(|parent| tag(parent) == "picture");
        let (mut source, mut set) = (first(image, &SOURCES), first(image, &SOURCE_SETS));
        if source.is_none()
            && set.is_none()
            && let Some(parent) = parent.filter(|parent| tag(parent).contains('-'))
        {
            // The address can also be in the component that shows the picture.
            source = first(parent, &["src"]);
            set = first(parent, &["srcset"]);
        }
        let versions = picture.iter().flat_map(|picture| &picture.children);
        let versions = versions.filter_map(|id| {
            let version = doc.get_node(*id).filter(|node| tag(node) == "source")?;
            let set = first(version, &SOURCE_SETS)?;
            let is_missing = is_empty(attr(version, "srcset"));
            is_missing.then_some((version.id, set))
        });
        let versions: Vec<_> = versions.collect();
        if source.is_none() && set.is_none() && versions.is_empty() {
            continue;
        }
        let is_offered = source.as_deref().is_some_and(|url| offered.contains(url))
            || comes_again(doc, picture.unwrap_or(image));
        if is_offered {
            changes.push((image.id, COVERED, String::new()));
            continue;
        }
        changes.push((image.id, LATE, String::new()));
        for (version, set) in versions {
            changes.push((version, "srcset", set));
        }
        // This would win against the address.
        if set.is_some() || attr(image, "srcset").is_some() {
            changes.push((image.id, "srcset", set.unwrap_or_default()));
        }
        if let Some(source) = source {
            changes.push((image.id, "src", source));
        }
    }
    let mut mutator = doc.mutate();
    for (id, attribute, value) in changes {
        let name = QualName::new(None, ns!(), LocalName::from(attribute));
        mutator.set_attribute(id, name, &value);
    }
}

/// Whether an image waits for a script to give it an address.
fn is_placeholder(image: &Node) -> bool {
    let class = attr(image, "class").unwrap_or_default();
    let is_lazy = class.to_lowercase().contains("lazy");
    is_empty(attr(image, "srcset")) && (is_lazy || is_empty(attr(image, "src")))
}

/// Whether an address is missing, or part of the page itself.
fn is_empty(address: Option<&str>) -> bool {
    let address = address.unwrap_or_default().trim();
    address.is_empty() || address.starts_with("data:")
}

/// The first of some attributes that is there and can be used.
fn first(node: &Node, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        let value = attr(node, name)?.replace("{width}", WIDTH);
        // Templates have something else in the place of an address.
        let is_address = !is_empty(Some(&value)) && !value.contains(['{', '<']);
        is_address.then_some(value)
    })
}

/// Whether the page has the same picture for browsers without scripts right after an element.
fn comes_again(doc: &BaseDocument, element: &Node) -> bool {
    let parent = element.parent.and_then(|id| doc.get_node(id));
    let siblings = parent.iter().flat_map(|parent| &parent.children);
    let siblings = siblings.skip_while(|id| **id != element.id).skip(1);
    let next = siblings
        .filter_map(|id: &NodeId| doc.get_node(*id))
        .find(|node| node.is_element());
    next.is_some_and(|next| tag(next) == "noscript" && pictures_in(doc, next).next().is_some())
}

/// The pictures that an element shows, without the ones that only count visitors.
fn pictures_in<'a>(doc: &'a BaseDocument, element: &Node) -> impl Iterator<Item = &'a Node> {
    inside(doc, element.id).filter(|node| tag(node) == "img" && !is_dot(node))
}

/// Whether a picture is only there to count visitors.
pub fn is_dot(image: &Node) -> bool {
    let size = |name| attr(image, name).map(str::trim);
    ["width", "height"]
        .map(size)
        .iter()
        .any(|size| matches!(size, Some("0" | "1")))
}
