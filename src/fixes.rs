//! Corrects a page where Blitz's layout differs from what CSS asks for.

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeData, NodeId, qual_name};
use style::computed_values::box_sizing::T as BoxSizing;
use style::properties::ComputedValues;
use style::values::computed::{LengthPercentage, Margin};
use style::values::generics::position::PreferredRatio;
use style::values::specified::box_::DisplayOutside;

use crate::cell_font::CELL_W;
use crate::dom::{attr, inside, tag};
use crate::forms::{self, Control};
use crate::screen::width;

/// Applies every correction. The page must have been laid out once, because the corrections depend
/// on its computed styles.
pub fn apply(doc: &mut BaseDocument) {
    fill_controls(doc);
    space_inline_elements(doc);
    reserve_image_space(doc);
    size_fields(doc);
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

/// Gives form controls a label, or empty space for the value that is drawn over it, where Blitz
/// would leave them without a size.
fn fill_controls(doc: &mut BaseDocument) {
    const FIELD_WIDTH: usize = 20;
    const WIDEST_MENU: usize = 40;
    // Blitz makes room for these itself, but only if they are in lower case.
    const KNOWN_FIELDS: [&str; 7] = [
        "text", "password", "email", "number", "search", "tel", "url",
    ];
    let space = |cells| "\u{a0}".repeat(cells);
    let (mut kinds, mut labels) = (Vec::new(), Vec::new());
    for node in inside(doc, doc.root_node().id) {
        let Some(control) = Control::of(node) else {
            continue;
        };
        let kind = attr(node, "type").unwrap_or("text");
        let known_kind = kind.to_ascii_lowercase();
        if tag(node) == "input" && known_kind != kind {
            kinds.push((node.id, known_kind.clone()));
        }
        let label = match control {
            Control::Select => {
                let choices = forms::choices(doc, node);
                let widths = choices.iter().map(|choice| width(&choice.label));
                // Several choices are shown side by side, with a comma and a space in between.
                let needed = if forms::takes_several(node) {
                    widths.map(|width| width + 2).sum()
                } else {
                    widths.max().unwrap_or(0)
                };
                space(needed.min(WIDEST_MENU) + 2)
            }
            Control::File => "No file chosen".into(),
            Control::Submit | Control::Reset if tag(node) == "input" => {
                let has_label = !node.children.is_empty();
                let default = if control == Control::Reset {
                    "Reset"
                } else {
                    "Submit"
                };
                let name = if known_kind == "image" {
                    "alt"
                } else {
                    "value"
                };
                match attr(node, name) {
                    _ if has_label => continue,
                    Some(label) => label.to_owned(),
                    None => default.into(),
                }
            }
            Control::Text {
                multiline: false, ..
            } if !KNOWN_FIELDS.contains(&&*known_kind) => space(FIELD_WIDTH),
            _ => continue,
        };
        labels.push((node.id, label));
    }
    for (control, kind) in kinds {
        doc.mutate()
            .set_attribute(control, qual_name!("type"), &kind);
    }
    for (control, label) in labels {
        let text = doc.create_text_node(&label);
        doc.mutate().append_children(control, &[text]);
    }
}

/// Makes text fields as wide as the page says in characters, unless its styles set a width. Blitz
/// only looks at the styles.
fn size_fields(doc: &mut BaseDocument) {
    const DEFAULT: usize = 20;
    let mut widths = Vec::new();
    for node in inside(doc, doc.root_node().id) {
        let name = match Control::of(node) {
            Some(Control::Text { multiline, .. }) if multiline => "cols",
            Some(Control::Text { .. }) => "size",
            _ => continue,
        };
        let Some(style) = node.primary_styles() else {
            continue;
        };
        if !style.get_position().width.is_auto() {
            continue;
        }
        let size = attr(node, name).and_then(|size| size.trim().parse().ok());
        let size: usize = size
            .filter(|size| (1..1000).contains(size))
            .unwrap_or(DEFAULT);
        let mut width = size as f64 * CELL_W;
        if style.clone_box_sizing() == BoxSizing::BorderBox {
            let layout = node.final_layout();
            let inset = layout.padding + layout.border;
            width += f64::from(inset.left + inset.right);
        }
        widths.push((node.id, width));
    }
    for (field, width) in widths {
        doc.set_style_property(field, "width", &format!("{width}px"));
    }
}

/// Gives images the shape that their `width` and `height` attributes promise. Blitz only learns it
/// from the image itself, so the page would jump when an image arrives late.
fn reserve_image_space(doc: &mut BaseDocument) {
    let mut shapes = Vec::new();
    for node in inside(doc, doc.root_node().id).filter(|node| tag(node) == "img") {
        let size = |name: &str| {
            let value = attr(node, name)?.trim().parse::<f64>().ok();
            value.filter(|size| *size > 0.0)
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
    inside(doc, doc.root_node().id)
        .filter(|node| node.flags.is_table_root())
        .filter_map(|table| {
            let needed = table.scrollable_overflow().x1.ceil();
            let is_narrow = needed > f64::from(table.final_layout().size.width) + 1.0;
            is_narrow.then_some((table.id, needed))
        })
        .collect()
}
