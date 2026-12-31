//! Grids that use the columns or rows of the grid around them, with `subgrid` in their template. Taffy works them
//! out, and asks here what the styles say about them.

use style::Atom;
use style::values::computed::GridTemplateComponent;
use style::values::generics::grid::{LineNameListValue, RepeatCount};
use style::values::generics::length::GenericLengthPercentageOrNormal as LengthPercentageOrNormal;
use taffy::{AbstractAxis, SubgridAxis};

use crate::node::Node;

/// Whether the columns and the rows of a box are those of the grid that it is in.
pub(super) fn axes(node: &Node) -> taffy::Size<SubgridAxis> {
    let none = taffy::Size::default();
    let Some(styles) = node.primary_styles() else {
        return none;
    };
    let position = styles.get_position();
    let is_subgrid = |template: &_| matches!(template, GridTemplateComponent::Subgrid(_));
    let columns = is_subgrid(&position.grid_template_columns);
    let rows = is_subgrid(&position.grid_template_rows);
    if !(columns || rows) || node.taffy_display() != taffy::Display::Grid {
        return none;
    }
    taffy::Size {
        width: SubgridAxis {
            is_subgrid: columns,
            inherits_gap: matches!(position.column_gap, LengthPercentageOrNormal::Normal),
        },
        height: SubgridAxis {
            is_subgrid: rows,
            inherits_gap: matches!(position.row_gap, LengthPercentageOrNormal::Normal),
        },
    }
}

/// The names that come after `subgrid`, with the lines that they are for.
pub(super) fn line_names(node: &Node, axis: AbstractAxis, count: u16) -> Vec<(u32, Atom)> {
    let Some(styles) = node.primary_styles() else {
        return Vec::new();
    };
    let position = styles.get_position();
    let template = match axis {
        AbstractAxis::Inline => &position.grid_template_columns,
        AbstractAxis::Block => &position.grid_template_rows,
    };
    let GridTemplateComponent::Subgrid(list) = template else {
        return Vec::new();
    };
    let lines = usize::from(count) + 1;
    // Names that are repeated as often as there is room for them leave out no others.
    let room = lines.saturating_sub(list.expanded_line_names_length);
    let mut names = Vec::new();
    let mut line = 0;
    let mut add = |set: &[style::values::CustomIdent]| {
        line += 1;
        if line <= lines {
            names.extend(set.iter().map(|name| (line as u32, name.0.clone())));
        }
        line < lines
    };
    for value in list.line_names.iter() {
        let is_open = match value {
            LineNameListValue::LineNames(set) => add(set),
            LineNameListValue::Repeat(repeat) => {
                let times = match repeat.count {
                    RepeatCount::Number(times) => usize::try_from(times).unwrap_or(0),
                    _ => room / repeat.line_names.len().max(1),
                };
                (0..times).all(|_| repeat.line_names.iter().all(|set| add(set)))
            }
        };
        if !is_open {
            break;
        }
    }
    names
}
