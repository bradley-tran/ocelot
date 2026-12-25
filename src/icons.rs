//! Names for links and buttons that are only an icon.

use blitz_dom::{BaseDocument, Node, NodeData};

use crate::cell_font::char_width;
use crate::dom::{attr, inside, tag};
use crate::screen::{fit, width};

/// What a page calls a link or button for people who cannot see its icon. Gives nothing if the page
/// has no name for it, or if it only repeats something beside it.
pub fn name(doc: &BaseDocument, icon: &Node) -> Option<String> {
    let is_extra = match tag(icon) {
        // Pages put links like these beside their headings and pictures.
        "a" => {
            attr(icon, "aria-hidden") == Some("true")
                || attr(icon, "href").is_some_and(|href| href.starts_with('#'))
        }
        // These sit beside the text that they open and close.
        "summary" => true,
        _ => false,
    };
    if is_extra {
        return None;
    }
    let mut text = String::new();
    for part in inside(doc, icon.id) {
        let parent = part.parent.and_then(|id| doc.get_node(id));
        if let NodeData::Text(content) = &part.data
            && !parent.is_some_and(|node| matches!(tag(node), "style" | "script"))
        {
            text.push_str(&content.content);
        }
    }
    let labels = inside(doc, icon.id).flat_map(|node| {
        ["aria-label", "title", "alt"]
            .into_iter()
            .filter_map(|name| attr(node, name).map(str::to_owned))
    });
    let name = std::iter::once(text).chain(labels).find_map(|name| {
        // Icon fonts use characters that have no meaning elsewhere.
        let is_visible = |c: &char| c.is_whitespace() || char_width(*c) > 0;
        let name: String = name.chars().filter(is_visible).collect();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        (!name.is_empty()).then_some(name)
    })?;
    Some(match name.to_lowercase().as_str() {
        // These come once per line, where a word would be in the way.
        "upvote" | "up vote" | "vote up" => "▲".into(),
        "downvote" | "down vote" | "vote down" => "▼".into(),
        _ => name,
    })
}

/// Shortens a name to the number of cells there is room for.
pub fn shorten(name: &str, cols: usize) -> String {
    /// With less than this, too little of the name is left to recognize it.
    const SHORTEST: usize = 4;
    if width(name) <= cols {
        name.to_owned()
    } else if cols >= SHORTEST {
        format!("{}…", fit(name, cols - 1).trim_end())
    } else {
        "◆".into()
    }
}
