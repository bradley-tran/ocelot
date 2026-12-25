//! Corrects a page where Blitz's layout differs from what CSS asks for.

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeData, NodeId};
use style::properties::ComputedValues;
use style::values::computed::{LengthPercentage, Margin};
use style::values::generics::position::PreferredRatio;
use style::values::specified::box_::DisplayOutside;

use crate::cell_font::CELL_W;

/// Applies every correction. The page must have been laid out once, because the corrections depend
/// on its computed styles.
pub fn apply(doc: &mut BaseDocument) {
    space_inline_elements(doc);
    reserve_image_space(doc);
    refit(doc);
}

/// Lays out a corrected page again after its viewport changed.
pub fn refit(doc: &mut BaseDocument) {
    doc.resolve_at_time_origin();
    widen_tables(doc);
}

/// Something that affects the space between two pieces of text, in page order.
enum Item {
    Text {
        starts_word: bool,
        ends_word: bool,
    },
    /// The start or end of an inline element, with its margin, border and padding on that side.
    Edge {
        node: NodeId,
        is_start: bool,
        width: f64,
    },
    /// The edge of anything that is not inline text.
    Break,
}

/// Turns horizontal margins and padding on inline elements into spaces, because Blitz's text layout
/// leaves them out. Without this, words that a page separates only with a margin run together.
fn space_inline_elements(doc: &mut BaseDocument) {
    let mut items = vec![Item::Break];
    if let Some(root) = doc.try_root_element() {
        collect_items(doc, root, &mut items);
    }
    items.push(Item::Break);

    let mut insertions = Vec::new();
    let mut before = 0;
    for after in 1..items.len() {
        if matches!(items[after], Item::Edge { .. }) {
            continue;
        }
        let edges = &items[before + 1..after];
        let gap: f64 = edges
            .iter()
            .map(|item| match item {
                Item::Edge { width, .. } => *width,
                _ => 0.0,
            })
            .sum();
        // Between two words even a small gap needs a cell. Elsewhere it can round to nothing.
        let joins_words = matches!(
            items[before],
            Item::Text {
                ends_word: true,
                ..
            }
        ) && matches!(
            items[after],
            Item::Text {
                starts_word: true,
                ..
            }
        );
        let cells = ((gap / CELL_W).round() as usize).max((joins_words && gap >= 2.0).into());
        let edge = edges.iter().find_map(|item| match item {
            Item::Edge {
                node,
                is_start,
                width,
            } if *width > 0.0 => Some((*node, *is_start)),
            _ => None,
        });
        if let Some((node, is_start)) = edge.filter(|_| cells > 0) {
            insertions.push((node, is_start, "\u{a0}".repeat(cells)));
        }
        before = after;
    }

    for (node, is_start, spaces) in insertions {
        let text = doc.create_text_node(&spaces);
        let mut mutator = doc.mutate();
        if is_start {
            mutator.insert_nodes_before(node, &[text]);
        } else {
            mutator.insert_nodes_after(node, &[text]);
        }
    }
}

fn collect_items(doc: &BaseDocument, node: &Node, items: &mut Vec<Item>) {
    if let NodeData::Text(text) = &node.data {
        if !text.content.is_empty() {
            items.push(Item::Text {
                starts_word: text.content.starts_with(char::is_alphanumeric),
                ends_word: text.content.ends_with(char::is_alphanumeric),
            });
        }
        return;
    }
    let edges = {
        let Some(style) = node.primary_styles() else {
            return;
        };
        let display = style.clone_display();
        if display.outside() == DisplayOutside::None {
            return;
        }
        display.is_inline_flow().then(|| inline_edges(&style))
    };
    let edge = |is_start, width| Item::Edge {
        node: node.id,
        is_start,
        width,
    };

    items.push(edges.map_or(Item::Break, |(start, _)| edge(true, start)));
    for child in node.children.iter().filter_map(|id| doc.get_node(*id)) {
        collect_items(doc, child, items);
    }
    items.push(edges.map_or(Item::Break, |(_, end)| edge(false, end)));
}

/// Space an inline element adds on its left and right, in pixels.
fn inline_edges(style: &ComputedValues) -> (f64, f64) {
    let length = |value: &LengthPercentage| {
        value
            .to_length()
            .map_or(0.0, |length| f64::from(length.px()))
    };
    let margin = |value: &Margin| match value {
        Margin::LengthPercentage(value) => length(value),
        _ => 0.0,
    };
    let (margins, padding) = (style.get_margin(), style.get_padding());
    (
        (margin(&margins.margin_left) + length(&padding.padding_left.0)).max(0.0),
        (margin(&margins.margin_right) + length(&padding.padding_right.0)).max(0.0),
    )
}

/// Gives images the shape that their `width` and `height` attributes promise. Blitz only learns it
/// from the image itself, so the page would jump when an image arrives late.
fn reserve_image_space(doc: &mut BaseDocument) {
    let mut shapes = Vec::new();
    let mut pending: Vec<NodeId> = doc
        .try_root_element()
        .map(|root| root.id)
        .into_iter()
        .collect();
    while let Some(node) = pending.pop().and_then(|id| doc.get_node(id)) {
        pending.extend(&node.children);
        let Some(element) = node.element_data().filter(|e| &*e.name.local == "img") else {
            continue;
        };
        let size = |name: &str| {
            let attrs = element.attrs().iter();
            let value = attrs
                .filter(|attr| &*attr.name.local == name)
                .map(|attr| &*attr.value);
            value
                .filter_map(|value| value.trim().parse::<f64>().ok())
                .find(|size| *size > 0.0)
        };
        let has_ratio = node
            .primary_styles()
            .is_none_or(|style| style.get_position().aspect_ratio.ratio != PreferredRatio::None);
        if let (Some(width), Some(height), false) = (size("width"), size("height"), has_ratio) {
            shapes.push((node.id, format!("auto {width} / {height}")));
        }
    }
    for (image, ratio) in shapes {
        doc.set_style_property(image, "aspect-ratio", &ratio);
    }
}

/// Makes every table at least as wide as its content. Blitz keeps the width the page asked for, so
/// the content would spill over whatever is beside the table.
fn widen_tables(doc: &mut BaseDocument) {
    // Widening a table can make the table around it too narrow.
    const MAX_PASSES: usize = 4;
    for _ in 0..MAX_PASSES {
        let narrow = narrow_tables(doc);
        if narrow.is_empty() {
            return;
        }
        for (table, width) in narrow {
            doc.set_style_property(table, "min-width", &format!("{width}px"));
        }
        doc.resolve_at_time_origin();
    }
}

/// Tables whose content is wider than they are, with the width they need.
fn narrow_tables(doc: &BaseDocument) -> Vec<(NodeId, f64)> {
    let mut found = Vec::new();
    let mut pending: Vec<NodeId> = doc
        .try_root_element()
        .map(|root| root.id)
        .into_iter()
        .collect();
    while let Some(node) = pending.pop().and_then(|id| doc.get_node(id)) {
        if node.flags.is_table_root() {
            let needed = node.scrollable_overflow().x1.ceil();
            if needed > f64::from(node.final_layout().size.width) + 1.0 {
                found.push((node.id, needed));
            }
        }
        pending.extend(&node.children);
    }
    found
}
