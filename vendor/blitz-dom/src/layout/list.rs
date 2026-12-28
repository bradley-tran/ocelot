use blitz_traits::node_id::NodeId;
use parley::FontFamily;
use parley_web::{CaseTransform, InlineBuilder};
use style::computed_values::list_style_position::T as ListStylePosition;
use style::computed_values::list_style_type::T as ListStyleType;
use stylo_taffy::CopyStyleGetters;

use crate::{
    BaseDocument,
    node::{ListItemLayout, ListItemLayoutPosition, Marker},
    text::parley::stylo_to_parley,
};

pub(super) const BULLET_FONT_FAMILY: &str = "Bullet, monospace, sans-serif";

/// Ocelot: gives a list item its marker, and takes it from other elements. The original did that for all items
/// of a list, and counted them while doing so.
pub(super) fn set_marker(doc: &mut BaseDocument, node_id: NodeId) {
    let layout = marker_layout(doc, node_id);
    if let Some(element) = doc.nodes[node_id].element_data_mut() {
        element.list_item_data = layout.map(Box::new);
    }
}

fn marker_layout(doc: &mut BaseDocument, node_id: NodeId) -> Option<ListItemLayout> {
    let marker = doc.counted.marker(node_id)?.clone();
    let styles = doc.nodes[node_id].primary_styles()?;
    if !styles.get_box().display.is_list_item() {
        return None;
    }
    let list_style_type = styles.get_list_style_type();
    let list_style_position = styles.clone_list_style_position();

    let position = match list_style_position {
        ListStylePosition::Inside => ListItemLayoutPosition::Inside,
        ListStylePosition::Outside => {
            let mut parley_style = stylo_to_parley::style(node_id, &styles);
            // The UA stylesheet gives `::marker` `white-space: pre` (CSS Lists 3
            // §3.1). Without it the builder collapses the trailing space of
            // "1. " away and an outside marker ends flush against the item text.
            parley_style.white_space_collapse = parley::WhiteSpaceCollapse::Preserve;

            if let Some(font_family) = font_for_bullet_style(list_style_type) {
                parley_style.font_family = font_family;
            }

            let mut font_ctx = doc.font_ctx.lock().unwrap();
            let runs = doc
                .layout_ctx
                .style_run_builder(&mut font_ctx, doc.viewport.scale(), true);
            let mut builder = InlineBuilder::new(
                runs,
                &mut doc.inline_scratch,
                parley_style,
                CaseTransform::NONE,
                String::new(),
            );
            let marker_id = node_id.as_u64();
            match &marker {
                Marker::Char(char) => {
                    let mut buf = [0u8; 4];
                    builder.push_generated_text(marker_id, char.encode_utf8(&mut buf));
                }
                Marker::String(str) => builder.push_generated_text(marker_id, str),
            };

            let mut layout = parley::Layout::new();
            builder.build_into(&mut layout);
            let width = layout.calculate_content_widths().max;
            layout.break_all_lines(Some(width));

            ListItemLayoutPosition::Outside(Box::new(layout))
        }
    };

    Some(ListItemLayout {
        marker,
        position,
        content_box_subpixel_offset: taffy::Point::ZERO,
    })
}

// Override the font to our specific bullet font when rendering bullets
fn font_for_bullet_style(list_style_type: &ListStyleType) -> Option<FontFamily<'static>> {
    if list_style_type.0.is_bullet() {
        return Some(BULLET_FONT_FAMILY.into());
    }

    None
}
