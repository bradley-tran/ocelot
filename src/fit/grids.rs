//! Tables that pages build from the boxes of a grid.

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId};
use style::values::computed::GridLine;
use taffy::DetailedLayoutInfo;

use super::tables::share_out;
use crate::cell_font::CELL_H;

/// Splits a grid that is too wide into parts below each other, if it is a table. Gives what has to be
/// added to the styles of the grid and everything in it.
pub fn split(doc: &BaseDocument, grid: &Node, room: f64) -> Option<Vec<(NodeId, String)>> {
    let DetailedLayoutInfo::Grid(info) = &grid.element_data()?.detailed_layout_info else {
        return None;
    };
    let children = grid.layout_children.borrow();
    let cells = children.iter().flatten().filter_map(|id| doc.get_node(*id));
    let is_shown = |cell: &&Node| {
        let style = cell.primary_styles();
        !cell.is_out_of_flow() && style.is_none_or(|style| !style.clone_display().is_none())
    };
    let cells: Vec<_> = cells.filter(is_shown).collect();
    // In other grids, whatever has no room goes on in the next row.
    let is_placed = |cell: &&Node| {
        let has_column = |column: &GridLine| !column.is_auto() && !column.is_span;
        let style = cell.primary_styles();
        cell.parent != Some(grid.id)
            || style.is_some_and(|style| has_column(&style.get_position().grid_column_start))
    };
    let (rows, columns) = (info.rows.positions.len(), &info.columns.positions);
    let is_table = rows > 1
        && columns.len() > 2
        && cells.len() == info.items.len()
        && cells
            .iter()
            .all(|cell| cell.is_element() && !cell.is_anonymous())
        && cells.iter().all(is_placed);
    if !is_table {
        return None;
    }
    let widths: Vec<_> = columns
        .iter()
        .map(|at| f64::from(at.end - at.start))
        .collect();
    let count = share_out(&widths, room, false, false).columns;
    let mut styles = vec![(
        grid.id,
        format!(
            "grid-template: none / repeat({count}, minmax(auto, 1fr)) !important;
            grid-auto-rows: auto !important; column-gap: 0 !important; width: 100% !important"
        ),
    )];
    for (cell, place) in cells.iter().zip(&info.items) {
        let (column, row) = (
            usize::from(place.column_start),
            usize::from(place.row_start),
        );
        let part = (column - 1) / count;
        let start = (column - 1) % count;
        let width = usize::from(place.column_end) - column;
        let height = usize::from(place.row_end) - row;
        let mut style = format!(
            "grid-area: {} / {} / span {height} / span {} !important",
            part * rows + row,
            start + 1,
            width.min(count - start)
        );
        if part > 0 && row == 1 {
            style.push_str(&format!("; margin-top: {CELL_H}px !important"));
        }
        styles.push((cell.id, style));
    }
    Some(styles)
}
