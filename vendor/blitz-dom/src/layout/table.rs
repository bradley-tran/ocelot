use blitz_traits::node_id::NodeId;
use std::{collections::HashMap, range, sync::Arc};
use style::logical_geometry::WritingMode;
use style::properties::ComputedValues;
use style::values::computed::table::CaptionSide;
use stylo_taffy::CopyStyleGetters;

use atomic_refcell::AtomicRefCell;
use markup5ever::{LocalName, local_name};
use style::properties::style_structs::Border;
use style::servo_arc::Arc as ServoArc;
use style::typed_om::NumericBaseType;
use style::values::computed::calc::CalcPercentageLeaf;
use style::values::computed::length_percentage::{
    CalcLengthPercentage, CalcNode, ComputedLeaf, Unpacked as UnpackedLengthPercentage,
};
use style::values::computed::{Length, LengthPercentage};
use style::values::generics::Optional;
use style::values::specified::box_::{DisplayInside, DisplayOutside};
use style::{
    Atom, computed_values::border_collapse::T as BorderCollapse,
    computed_values::table_layout::T as TableLayout, values::computed::BorderStyle,
};
use style_traits::values::specified::AllowedNumericType;
use taffy::{
    AvailableSpace, CalcHandle, CoreStyle as _, DetailedGridInfo, LayoutInput, LayoutOutput,
    LayoutPartialTree as _, RequestedAxis, ResolveOrZero, RunMode, SizingMode, TrackSizingFunction,
    compute_grid_layout, style_helpers,
};

use crate::{BaseDocument, taffy_node_id};
use crate::layout::LayoutPassState;
use crate::node::SpecialElementData;

use super::construct::LayoutChildren;
use super::damage::{CONSTRUCT_BOX, CONSTRUCT_DESCENDENT, CONSTRUCT_FC};
use super::resolve_calc_value;

pub struct TableTreeWrapper<'a, 'doc> {
    pub(crate) doc: &'a mut LayoutPassState<'doc>,
    pub(crate) ctx: Arc<TableContext>,
}

// Deliberately not `Clone`: `style` may hold raw pointers into `calc_values`.
#[derive(Debug)]
pub struct TableContext {
    pub style: taffy::Style<Atom>,
    pub cells: Vec<TableCell>,
    /// Absolutely positioned descendants of the table's row groups and rows (and of the
    /// table itself). They take no part in the table grid.
    pub oof_children: Vec<(NodeId, taffy::Position)>,
    /// The table's captions, which are laid out above or below the table grid.
    pub captions: Vec<(NodeId, CaptionSide)>,
    pub rows: Vec<TableRow>,
    pub columns: Vec<TableColumn>,
    pub computed_grid_info: AtomicRefCell<Option<DetailedGridInfo<Atom>>>,
    pub border_style: Option<ServoArc<Border>>,
    pub border_collapse: BorderCollapse,
    /// Backing storage for `calc()` track sizes synthesised by the table layout code.
    /// Taffy stores calc values as raw pointers, so these must outlive the `style`.
    #[allow(dead_code)]
    calc_values: Vec<LengthPercentage>,
}

// #[derive(Debug, Clone, Eq, PartialEq)]
// pub enum TableItemKind {
//     Row,
//     Cell,
// }

#[derive(Debug, Clone)]
pub struct TableCell {
    // kind: TableItemKind,
    pub node_id: NodeId,
    /// Index (into `TableContext::rows`) of the row the cell originates in
    pub row: u16,
    /// Index of the column the cell originates in
    pub column: u16,
    /// The cell that is shown here again, in a table that is split into parts
    pub copy_of: Option<NodeId>,
    /// Whether it is a title for columns in more than one part of a table that is split
    runs_on: bool,
    style: taffy::Style<Atom>,
}

impl TableCell {
    /// The columns that the cell takes up.
    pub fn columns(&self) -> std::ops::Range<u16> {
        self.column..self.column + span_of(&self.style.grid_column)
    }

    /// The rows that the cell takes up.
    pub fn rows(&self) -> std::ops::Range<u16> {
        self.row..self.row.saturating_add(span_of(&self.style.grid_row))
    }
}

fn span_of(placement: &taffy::Line<taffy::GridPlacement<Atom>>) -> u16 {
    match placement.end {
        taffy::GridPlacement::Span(span) => span.max(1),
        _ => 1,
    }
}

/// Tracks the current column position while walking the table's cells, so that
/// cells are assigned the same columns Taffy's dense auto-placement will give them
/// (skipping columns still occupied by rowspan cells from earlier rows).
#[derive(Debug, Default)]
struct ColumnCursor {
    /// The column the next cell in the current row will be placed in
    col: u16,
    /// The total number of columns seen so far
    num_columns: u16,
    /// For each column, the number of rows it is occupied by a rowspan cell, with the current one
    rowspans: Vec<u16>,
}

impl ColumnCursor {
    fn start_row(&mut self) {
        self.col = 0;
        for remaining in self.rowspans.iter_mut() {
            *remaining = remaining.saturating_sub(1);
        }
    }

    /// Advance past occupied columns, returning the column of the next cell
    fn next_free(&mut self) -> u16 {
        while self.rowspans.get(self.col as usize).is_some_and(|r| *r > 0) {
            self.col += 1;
        }
        self.col
    }

    fn place(&mut self, colspan: u16, rowspan: u16) {
        let end = self.col + colspan;
        if self.rowspans.len() < end as usize {
            self.rowspans.resize(end as usize, 0);
        }
        for remaining in &mut self.rowspans[self.col as usize..end as usize] {
            *remaining = rowspan;
        }
        self.col = end;
        self.num_columns = self.num_columns.max(end);
    }
}

/// The anonymous boxes around content that is not in a cell, and around cells that are not in a
/// row (<https://www.w3.org/TR/CSS22/tables.html#anonymous-boxes>).
#[derive(Default)]
struct AnonymousParts {
    /// The cell that takes any further content that is not in a cell
    cell: Option<NodeId>,
    /// Whether the cells being collected are in a row of their own
    is_in_row: bool,
    /// Whether the current row was added for cells that are not in one
    is_in_anonymous_row: bool,
}

#[derive(Debug, Clone)]
pub struct TableColumn {
    pub node_id: NodeId,
    /// The column group (if any) that contains the column
    pub group: Option<NodeId>,
}

#[derive(Debug, Clone)]
pub struct TableRow {
    // kind: TableItemKind,
    pub node_id: NodeId,
    /// The row group (if any) that contains the row
    pub group: Option<NodeId>,
    /// The row's specified `height`, if it is a length
    pub height: Option<f32>,
    /// Whether the row or any cell originating in it (and spanning only this row) has a
    /// specified length `height`. Such rows do not receive excess table height when there
    /// are unconstrained rows to receive it instead.
    pub is_constrained: bool,
    /// Whether the row was added for cells that are not in one. Its node is then the first of them.
    is_anonymous: bool,
}

impl TableContext {
    /// The rows, columns, and groups of them, with the tracks of the grid that each one takes up.
    /// Those in more than one part of a table that is split are there more than once.
    fn bands(&self) -> impl Iterator<Item = (NodeId, Band)> + '_ {
        let rows = self.rows.iter().enumerate();
        let rows = rows.flat_map(|(index, row)| {
            let own = (!row.is_anonymous).then_some(row.node_id);
            let nodes = own.into_iter().chain(row.group);
            nodes.map(move |node| (node, Band::Row(index)))
        });
        let columns = self.columns.iter().enumerate();
        let columns = columns.flat_map(|(index, column)| {
            let nodes = std::iter::once(column.node_id).chain(column.group);
            nodes.map(move |node| (node, Band::Column(index)))
        });
        rows.chain(columns)
    }

    /// The elements that [`place_bands`] gives a place in the table.
    pub(crate) fn band_nodes(&self) -> Vec<NodeId> {
        let mut nodes: Vec<_> = self.bands().map(|(node, _)| node).collect();
        nodes.dedup();
        nodes
    }
}

/// A row or a column of the grid of a table, by its index.
#[derive(Debug, Clone, Copy)]
enum Band {
    Row(usize),
    Column(usize),
}

/// Notes where the rows and columns of a table are, for scripts that ask for it. They take no part in the
/// layout, so nothing else gives them a place.
fn place_bands(
    doc: &mut LayoutPassState<'_>,
    ctx: &TableContext,
    table: NodeId,
    captions_above: f32,
) {
    let grid = ctx.computed_grid_info.borrow();
    let Some(grid) = &*grid else {
        return;
    };
    let whole = |tracks: &[taffy::Line<f32>]| {
        Some(taffy::Line {
            start: tracks.first()?.start,
            end: tracks.last()?.end,
        })
    };
    let (columns, rows) = (&grid.columns.positions, &grid.rows.positions);
    let (Some(width), Some(height)) = (whole(columns), whole(rows)) else {
        return;
    };
    let mut places: Vec<(NodeId, taffy::Rect<f32>)> = Vec::new();
    let mut known: HashMap<NodeId, usize> = HashMap::new();
    for (node, band) in ctx.bands() {
        let (x, y) = match band {
            Band::Row(index) => (Some(&width), rows.get(index)),
            Band::Column(index) => (columns.get(index), Some(&height)),
        };
        let (Some(x), Some(y)) = (x, y) else {
            continue;
        };
        let place = *known.entry(node).or_insert_with(|| {
            let place = taffy::Rect {
                left: x.start,
                right: x.end,
                top: y.start,
                bottom: y.end,
            };
            places.push((node, place));
            places.len() - 1
        });
        let place = &mut places[place].1;
        place.left = place.left.min(x.start);
        place.right = place.right.max(x.end);
        place.top = place.top.min(y.start);
        place.bottom = place.bottom.max(y.end);
    }
    for (node, place) in places {
        let node = &mut doc.nodes[node];
        node.layout_parent.set(Some(table));
        *node.unrounded_layout_mut() = taffy::Layout {
            location: taffy::Point {
                x: place.left,
                y: place.top + captions_above,
            },
            size: taffy::Size {
                width: place.right - place.left,
                height: place.bottom - place.top,
            },
            ..taffy::Layout::new()
        };
    }
}

/// The used width of one border side: border widths are not adjusted for
/// border-style in computed styles, so a border with `none`/`hidden` style
/// must be treated as zero-width.
/// The writing mode the table's grid runs in (the table's own)
#[cfg_attr(not(feature = "writing-mode"), allow(unused_variables))]
fn table_wm(doc: &BaseDocument, table_root_node_id: NodeId) -> WritingMode {
    #[cfg(feature = "writing-mode")]
    {
        if doc.try_root_element().map(|root| root.id) == Some(table_root_node_id) {
            doc.root_layout_wm(table_root_node_id)
        } else {
            doc.nodes[table_root_node_id].writing_mode()
        }
    }
    #[cfg(not(feature = "writing-mode"))]
    {
        WritingMode::empty()
    }
}

/// Convert a table part's style into the table's writing mode
fn table_taffy_style(style: &ComputedValues, table_wm: WritingMode) -> taffy::Style<Atom> {
    stylo_taffy::to_taffy_style_in(style, table_wm)
}

fn side_width(width: app_units::Au, style: BorderStyle) -> f32 {
    if style.none_or_hidden() {
        0.0
    } else {
        width.to_f32_px()
    }
}

/// Build a `calc(<percent> + <length>)` track sizing function. The calc value is
/// boxed and stored in `calc_values` so that the raw pointer Taffy holds stays valid.
fn percent_plus_length(
    calc_values: &mut Vec<LengthPercentage>,
    percent: f32,
    length: f32,
) -> TrackSizingFunction {
    let node = CalcNode::Sum(
        vec![
            CalcNode::Leaf(ComputedLeaf::Percentage(CalcPercentageLeaf::new(
                percent,
                Optional::Some(NumericBaseType::Length),
            ))),
            CalcNode::Leaf(ComputedLeaf::Length(Length::new(length))),
        ]
        .into(),
    );
    let value = LengthPercentage::new_calc(node, AllowedNumericType::NonNegative);
    let dim = match value.unpack() {
        UnpackedLengthPercentage::Calc(calc) => {
            let ptr = calc as *const CalcLengthPercentage as *const ();
            // SAFETY: the pointer targets the heap allocation owned by `value`, which
            // is kept alive by `calc_values` for as long as the TableContext exists.
            unsafe {
                taffy::Dimension::from_raw(taffy::CompactLength::calc(CalcHandle::from_ptr(ptr)))
            }
        }
        UnpackedLengthPercentage::Length(len) => style_helpers::length(len.px()),
        UnpackedLengthPercentage::Percentage(p) => style_helpers::percent(p.0),
    };
    calc_values.push(value);
    dim.into()
}

pub(crate) fn build_table_context(
    doc: &mut BaseDocument,
    table_root_node_id: NodeId,
    out: &mut LayoutChildren,
) -> (TableContext, Vec<NodeId>) {
    let mut captions: Vec<(NodeId, CaptionSide)> = Vec::new();
    let mut anonymous = AnonymousParts::default();
    let mut cells: Vec<TableCell> = Vec::new();
    let mut oof_children: Vec<(NodeId, taffy::Position)> = Vec::new();
    let mut rows: Vec<TableRow> = Vec::new();
    let mut row = 0u16;
    let mut cursor = ColumnCursor::default();

    let wm = table_wm(doc, table_root_node_id);
    let root_node = &mut doc.nodes[table_root_node_id];

    let children = std::mem::take(&mut root_node.children);
    let (before, after) = (root_node.before(), root_node.after());

    let Some(stylo_styles) = root_node.primary_styles() else {
        panic!("Ignoring table because it has no styles");
    };

    let mut style = table_taffy_style(&stylo_styles, wm);
    style.item_is_table = true;
    // Use `dense` row-flow so that each cell scans the row from its
    // leftmost column for the first free track. Without `dense`,
    // `place_definite_secondary_axis_item` keeps a per-item secondary
    // cursor across rows, which means cells in later rows do not
    // backfill columns freed up by rowspan cells from earlier rows.
    style.grid_auto_flow = taffy::GridAutoFlow::RowDense;
    style.grid_auto_columns = Vec::new();
    style.grid_auto_rows = Vec::new();

    // The fixed table layout algorithm only applies when the table has a non-auto width
    let is_fixed = match stylo_styles.clone_table_layout() {
        TableLayout::Fixed => !style.size.width.is_auto(),
        TableLayout::Auto => false,
    };

    let border_collapse = stylo_styles.clone_border_collapse();
    let border_spacing = stylo_styles.clone_border_spacing().0;

    drop(stylo_styles);

    let mut columns: Vec<TableColumn> = Vec::new();
    let mut column_sizes: Vec<taffy::TrackSizingFunction> = Vec::new();
    for child_id in children.iter().copied() {
        collect_columns(doc, child_id, wm, &mut columns, &mut column_sizes);
    }
    // Otherwise, a column gets as much as a percentage says once the others have what they need. This is only
    // so if the table says how wide it is, because the percentages of the others make them wider.
    let has_shares = !is_fixed && !style.size.width.is_auto();
    let share = |percent: f32| -> TrackSizingFunction {
        match has_shares {
            // Pages ask for 1% if a column should only be as wide as it has to.
            true => style_helpers::minmax(
                style_helpers::min_content(),
                style_helpers::percent(percent),
            ),
            false => style_helpers::auto(),
        }
    };
    if !is_fixed {
        for column in column_sizes.iter_mut() {
            if column.max.into_raw().tag() == taffy::CompactLength::PERCENT_TAG {
                *column = share(column.max.into_raw().value());
            }
        }
    }
    let mut first_cell_border: Option<ServoArc<Border>> = None;
    // Percentage widths set on cells: (column index, percentage, padding + border). In the fixed table
    // layout algorithm, these are only those in the first row.
    let mut percent_columns: Vec<(u16, f32, f32)> = Vec::new();
    let mut calc_values: Vec<LengthPercentage> = Vec::new();
    // Header row groups are laid out before other rows, and footer row groups after
    let row_group_order = |doc: &BaseDocument, child_id: NodeId| -> u8 {
        let display = doc.nodes[child_id]
            .primary_styles()
            .map(|s| s.clone_display());
        match display.map(|d| d.inside()) {
            Some(DisplayInside::TableHeaderGroup) => 0,
            Some(DisplayInside::TableFooterGroup) => 2,
            _ => 1,
        }
    };
    for order in 0..3 {
        let children = before.iter().chain(children.iter()).chain(after.iter());
        for child_id in children.copied() {
            if row_group_order(doc, child_id) != order {
                continue;
            }
            collect_table_cells(
                doc,
                child_id,
                wm,
                is_fixed,
                border_collapse,
                &mut row,
                &mut cursor,
                &mut cells,
                &mut oof_children,
                &mut rows,
                &mut column_sizes,
                &mut first_cell_border,
                &mut percent_columns,
                table_root_node_id,
                &mut captions,
                &mut anonymous,
                out,
            );
        }
        anonymous = AnonymousParts::default();
    }
    let remaining_column = if is_fixed {
        style_helpers::minmax(style_helpers::length(0.0), style_helpers::fr(1.0))
    } else {
        style_helpers::auto()
    };
    // Trailing `<col>` columns which contain no cells and have no definite width
    // (i.e. would be zero-width) are dropped, so they don't add border-spacing.
    while column_sizes.len() > cursor.num_columns as usize
        && column_sizes
            .last()
            .is_some_and(|c| c.min.into_raw().tag() == taffy::CompactLength::AUTO_TAG)
    {
        column_sizes.pop();
        columns.pop();
    }
    let mut num_columns = cursor.num_columns.max(column_sizes.len() as u16);
    if let Some(parts) = Parts::of(doc, table_root_node_id)
        && parts.split(
            doc,
            table_root_node_id,
            num_columns,
            &mut cells,
            &mut rows,
            out,
        )
    {
        num_columns = parts.lead + parts.columns;
        columns.clear();
        column_sizes = parts.column_sizes();
        percent_columns.clear();
    }
    column_sizes.resize(num_columns as usize, remaining_column);
    if is_fixed {
        // In the fixed table layout algorithm, percentage column widths resolve against
        // the table's content width minus the horizontal border-spacing between columns,
        // whereas Taffy resolves percentage tracks against the container's inner width
        // (from which only the outer border-spacing has been removed via padding). Fold
        // the inner border-spacing into the percentage using `calc(N% - N * spacing)`.
        let spacing_x = match border_collapse {
            BorderCollapse::Separate => border_spacing.width.px(),
            BorderCollapse::Collapse => 0.0,
        };
        let inner_spacing = spacing_x * num_columns.saturating_sub(1) as f32;
        let mut percent_track = |percent: f32, extra: f32| -> TrackSizingFunction {
            let extra = extra - percent * inner_spacing;
            if extra == 0.0 {
                style_helpers::percent(percent)
            } else {
                percent_plus_length(&mut calc_values, percent, extra)
            }
        };

        for column in column_sizes.iter_mut() {
            if column.max.is_auto() {
                *column = remaining_column;
            } else if column.max.into_raw().tag() == taffy::CompactLength::PERCENT_TAG {
                *column = percent_track(column.max.into_raw().value(), 0.0);
            }
        }

        // Percentage widths on cells apply to the cell's content box, so the
        // cell's horizontal padding and border must be added to the column width.
        for (col_idx, percent, extra) in percent_columns {
            if let Some(column) = column_sizes.get_mut(col_idx as usize) {
                *column = percent_track(percent, extra);
            }
        }
    } else {
        percent_columns.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (col_idx, percent, _) in percent_columns {
            if let Some(column) = column_sizes.get_mut(col_idx as usize)
                && (column.max.is_auto()
                    || column.max.into_raw().tag() == taffy::CompactLength::PERCENT_TAG)
            {
                *column = share(percent);
            }
        }
    }

    style.grid_template_columns = column_sizes.into_iter().map(|dim| dim.into()).collect();
    // A row's `height` is a minimum: the row grows to fit the content of its cells.
    // Excess table height is distributed to unconstrained rows (via the stretching of
    // `auto` tracks) if there are any, and to all rows otherwise. So constrained rows
    // use a `max-content` (rather than `auto`) maximum when there are unconstrained rows.
    let has_unconstrained_rows = rows.iter().any(|row| !row.is_constrained);
    style.grid_template_rows = rows
        .iter()
        .map(|row| {
            let min = match row.height {
                Some(height) => style_helpers::length(height),
                None => style_helpers::auto(),
            };
            let max = if row.is_constrained && has_unconstrained_rows {
                style_helpers::max_content()
            } else {
                style_helpers::auto()
            };
            style_helpers::minmax(min, max)
        })
        .collect();

    style.gap = match border_collapse {
        BorderCollapse::Separate => {
            // In the separated borders model, `border-spacing` also applies between
            // the table border and the outermost cells, in addition to between cells.
            let spacing_x = border_spacing.width.px();
            let spacing_y = border_spacing.height.px();
            let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
            style.padding = taffy::Rect {
                left: style_helpers::length(padding.left + spacing_x),
                right: style_helpers::length(padding.right + spacing_x),
                top: style_helpers::length(padding.top + spacing_y),
                bottom: style_helpers::length(padding.bottom + spacing_y),
            };
            taffy::Size {
                width: style_helpers::length(spacing_x),
                height: style_helpers::length(spacing_y),
            }
        }
        BorderCollapse::Collapse => first_cell_border
            .as_ref()
            .map(|border| {
                let x = side_width(border.border_left_width.0, border.border_left_style).max(
                    side_width(border.border_right_width.0, border.border_right_style),
                );
                let y = side_width(border.border_top_width.0, border.border_top_style).max(
                    side_width(border.border_bottom_width.0, border.border_bottom_style),
                );
                taffy::Size {
                    width: style_helpers::length(x),
                    height: style_helpers::length(stylo_taffy::border_height(y)),
                }
            })
            .unwrap_or(taffy::Size::ZERO.map(style_helpers::length)),
    };

    if border_collapse == BorderCollapse::Collapse {
        style.border = taffy::Rect {
            left: style.gap.width,
            right: style.gap.width,
            top: style.gap.height,
            bottom: style.gap.height,
        };
    }

    let captions_at = |side| {
        let captions = captions.iter().filter(move |caption| caption.1 == side);
        captions.map(|(node_id, _)| *node_id)
    };
    let layout_children = captions_at(CaptionSide::Top)
        .chain(cells.iter().map(|cell| cell.node_id))
        .chain(captions_at(CaptionSide::Bottom))
        .chain(oof_children.iter().map(|(node_id, _)| *node_id))
        .collect();
    let root_node = &mut doc.nodes[table_root_node_id];
    root_node.children = children;

    (
        TableContext {
            style,
            cells,
            oof_children,
            captions,
            rows,
            columns,
            computed_grid_info: AtomicRefCell::new(None),
            border_collapse,
            border_style: first_cell_border,
            calc_values,
        },
        layout_children,
    )
}

/// How a table that is too wide is split into parts below each other, like on paper. These numbers
/// come from the attribute [`Parts::ATTRIBUTE`].
pub(crate) struct Parts {
    /// How many columns at the start of the table all of its parts have, for the names of the rows.
    lead: u16,
    /// How many other columns each part has.
    columns: u16,
    /// The space between the parts, in pixels.
    gap: f32,
    /// How wide the columns of the table want to be in relation to each other. Without these, each
    /// one follows from what is in it.
    widths: Vec<f32>,
}

impl Parts {
    pub(crate) const ATTRIBUTE: &str = "ocelot-parts";

    fn of(doc: &BaseDocument, table_root_node_id: NodeId) -> Option<Self> {
        let mut node = &doc.nodes[table_root_node_id];
        while node.is_anonymous() {
            node = &doc.nodes[node.parent?];
        }
        let value = node.attr(LocalName::from(Self::ATTRIBUTE))?;
        let mut numbers = value.split(' ');
        let (lead, columns) = (numbers.next()?, numbers.next()?);
        // Pages can have this attribute too, with anything in it.
        let is_size = |size: &f32| (0.0..=f32::from(u16::MAX)).contains(size);
        let mut sizes = numbers.map_while(|size| size.parse().ok().filter(is_size));
        let parts = Self {
            lead: lead.parse().ok()?,
            columns: columns.parse().ok()?,
            gap: sizes.next()?,
            widths: sizes.collect(),
        };
        (parts.columns > 0).then_some(parts)
    }

    /// How wide the columns of the parts are, if the table wants that.
    fn column_sizes(&self) -> Vec<TrackSizingFunction> {
        let (lead, columns) = (usize::from(self.lead), usize::from(self.columns));
        let (names, others) = self.widths.split_at(lead.min(self.widths.len()));
        let widest = |column: usize| {
            let widths = others.iter().skip(column).step_by(columns).copied();
            widths.fold(0.0, f32::max)
        };
        let others = (0..columns.min(others.len())).map(widest);
        let widths = names.iter().copied().chain(others);
        let size = |width| style_helpers::minmax(style_helpers::auto(), style_helpers::fr(width));
        widths.map(size).collect()
    }

    /// Moves the cells to where they are in the parts. Cells that are in more than one part are
    /// there only once. The others get a box as large as the cell, with [`TableCell::copy_of`].
    fn split(
        &self,
        doc: &mut BaseDocument,
        table_root_node_id: NodeId,
        num_columns: u16,
        cells: &mut Vec<TableCell>,
        rows: &mut Vec<TableRow>,
        out: &mut LayoutChildren,
    ) -> bool {
        let lead = self.lead;
        if num_columns <= lead.saturating_add(self.columns) || num_columns > i16::MAX as u16 {
            return false;
        }
        let count = usize::from((num_columns - lead).div_ceil(self.columns));
        if (rows.len() + 1) * count > i16::MAX as usize {
            return false;
        }
        let all_cells = std::mem::take(cells);
        let all_rows = std::mem::take(rows);
        for first in (lead..num_columns).step_by(self.columns.into()) {
            let is_first = first == lead;
            let own = first..(first + self.columns).min(num_columns);
            let rows_of = |cell: &TableCell| {
                let rows = cell.rows();
                usize::from(rows.start)..usize::from(rows.end).min(all_rows.len())
            };
            // Titles and notes for the whole table are only in the first part.
            let is_for_all =
                |cell: &TableCell| cell.column <= lead && cell.columns().end >= num_columns;
            let is_in_part = |cell: &&TableCell| {
                let columns = cell.columns();
                columns.start < own.end && columns.end > own.start && !is_for_all(cell)
            };
            let mut is_kept = vec![is_first; all_rows.len()];
            for cell in all_cells.iter().filter(is_in_part) {
                is_kept[rows_of(cell)].fill(true);
            }
            if !is_kept.contains(&true) {
                continue;
            }
            if !is_first {
                rows.push(TableRow {
                    node_id: all_rows[0].node_id,
                    group: None,
                    height: Some(self.gap),
                    is_constrained: true,
                    is_anonymous: true,
                });
            }
            let mut lines = Vec::with_capacity(all_rows.len() + 1);
            for (row, is_kept) in all_rows.iter().zip(is_kept) {
                lines.push(rows.len());
                if is_kept {
                    rows.push(row.clone());
                }
            }
            lines.push(rows.len());

            for cell in &all_cells {
                let columns = cell.columns();
                let in_lead = columns.start.min(lead)..columns.end.min(lead);
                let in_own =
                    columns.start.clamp(own.start, own.end)..columns.end.clamp(own.start, own.end);
                let from = rows_of(cell);
                let (row, end) = (lines[from.start], lines[from.end]);
                let width = in_lead.len() + in_own.len();
                if width == 0 || row == end {
                    continue;
                }
                let is_original = if cell.column < lead {
                    is_first
                } else {
                    own.contains(&cell.column)
                };
                let column = if in_lead.is_empty() {
                    lead + in_own.start - own.start
                } else {
                    in_lead.start
                };
                let part_of = |column: u16| (column.max(lead) - lead) / self.columns;
                let runs_on = columns.end > lead
                    && (columns.start < lead || part_of(columns.start) != part_of(columns.end - 1))
                    && !is_for_all(cell);
                let mut cell = cell.clone();
                cell.runs_on = runs_on;
                if !is_original {
                    let copy = out.create_anonymous_box(table_root_node_id, doc);
                    if let Some(element) = doc.nodes[copy].element_data_mut() {
                        element.special_data = SpecialElementData::CopyOf(cell.node_id);
                    }
                    cell.copy_of = Some(cell.node_id);
                    cell.node_id = copy;
                }
                cell.row = row as u16;
                cell.column = column;
                cell.style.grid_row = taffy::Line {
                    start: style_helpers::line(row as i16 + 1),
                    end: style_helpers::span((end - row) as u16),
                };
                cell.style.grid_column = taffy::Line {
                    start: style_helpers::line(column as i16 + 1),
                    end: style_helpers::span(width as u16),
                };
                cells.push(cell);
            }
        }
        true
    }
}

/// Titles for columns in more than one part of a table are repeated if they are not wider than this.
const SHORT_TITLE: f32 = 160.0;

/// Collect `<col>` elements (and `display: table-column` elements) along with their
/// widths, which take precedence over cell widths in the fixed table layout algorithm.
/// Columns without a specified width are recorded as `auto`.
fn collect_columns(
    doc: &mut BaseDocument,
    node_id: NodeId,
    wm: WritingMode,
    columns: &mut Vec<TableColumn>,
    column_sizes: &mut Vec<TrackSizingFunction>,
) {
    let node = &doc.nodes[node_id];
    if !node.is_element() {
        return;
    }
    let Some(display) = node.display_style() else {
        return;
    };

    match display.inside() {
        DisplayInside::TableColumnGroup => {
            let first_column = columns.len();
            let children = std::mem::take(&mut doc.nodes[node_id].children);
            for child_id in children.iter().copied() {
                collect_columns(doc, child_id, wm, columns, column_sizes);
            }
            doc.nodes[node_id].children = children;
            for column in &mut columns[first_column..] {
                column.group.get_or_insert(node_id);
            }
        }
        DisplayInside::TableColumn => {
            let style = table_taffy_style(&node.primary_styles().unwrap(), wm);
            let span: u16 = node
                .attr(local_name!("span"))
                .and_then(|val| val.parse::<u16>().ok())
                .map(|v| v.max(1))
                .unwrap_or(1);
            let column: TrackSizingFunction = match style.size.width.tag() {
                taffy::CompactLength::LENGTH_TAG => {
                    // A definite `max-width` clamps the column width; a zero width is treated as auto
                    let mut width = style.size.width.value();
                    if style.max_size.width.into_raw().tag() == taffy::CompactLength::LENGTH_TAG {
                        width = width.min(style.max_size.width.into_raw().value());
                    }
                    if width > 0.0 {
                        style_helpers::length(width)
                    } else {
                        style_helpers::auto()
                    }
                }
                taffy::CompactLength::PERCENT_TAG => {
                    style_helpers::percent(style.size.width.value())
                }
                // Browsers treat calc() widths on columns as auto
                _ => style_helpers::auto(),
            };
            // A definite `min-width` on a column acts as a floor on its width
            let column = match style.min_size.width.into_raw().tag() {
                taffy::CompactLength::LENGTH_TAG if column.max.is_auto() => style_helpers::minmax(
                    style_helpers::length(style.min_size.width.into_raw().value()),
                    style_helpers::auto(),
                ),
                _ => column,
            };
            for _ in 0..span {
                columns.push(TableColumn {
                    node_id,
                    group: None,
                });
                column_sizes.push(column);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_table_cells(
    doc: &mut BaseDocument,
    node_id: NodeId,
    wm: WritingMode,
    is_fixed: bool,
    border_collapse: BorderCollapse,
    row: &mut u16,
    cursor: &mut ColumnCursor,
    cells: &mut Vec<TableCell>,
    oof_children: &mut Vec<(NodeId, taffy::Position)>,
    rows: &mut Vec<TableRow>,
    columns: &mut Vec<TrackSizingFunction>,
    first_cell_border: &mut Option<ServoArc<Border>>,
    percent_columns: &mut Vec<(u16, f32, f32)>,
    table_root_node_id: NodeId,
    captions: &mut Vec<(NodeId, CaptionSide)>,
    anonymous: &mut AnonymousParts,
    out: &mut LayoutChildren,
) {
    // Puts something that is not a part of a table into an anonymous cell
    macro_rules! add_to_anonymous_cell {
        () => {{
            let cell = anonymous.cell.unwrap_or_else(|| {
                let cell = out.create_anonymous_box(table_root_node_id, doc);
                start_anonymous_row(cell, anonymous, row, cursor, rows);
                let col = cursor.next_free();
                if *row == 1 && columns.len() <= col as usize {
                    columns.resize(col as usize + 1, style_helpers::auto());
                }
                let mut style = table_taffy_style(&doc.nodes[cell].primary_styles().unwrap(), wm);
                if is_fixed {
                    style.min_size.width = style_helpers::length(0.0);
                }
                style.grid_row = taffy::Line {
                    start: style_helpers::line(*row as i16),
                    end: style_helpers::span(1),
                };
                cells.push(TableCell {
                    node_id: cell,
                    row: row.saturating_sub(1),
                    column: col,
                    copy_of: None,
                    runs_on: false,
                    style,
                });
                cursor.place(1, 1);
                anonymous.cell = Some(cell);
                cell
            });
            doc.nodes[cell].children.push(node_id);
        }};
    }

    let node = &mut doc.nodes[node_id];

    if node.is_text_node() {
        if !node.is_whitespace_node() {
            add_to_anonymous_cell!();
        } else if let Some(cell) = anonymous.cell {
            doc.nodes[cell].children.push(node_id);
        }
        return;
    }
    // The boxes for `::before` and `::after` are anonymous ones
    if !node.is_element() && !node.is_anonymous() {
        return;
    }

    let Some(display) = node.display_style() else {
        #[cfg(feature = "tracing")]
        tracing::info!("Ignoring table descendent because it has no styles");
        return;
    };

    if display.outside() == DisplayOutside::None {
        node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
        return;
    }

    // Absolutely positioned boxes are out-of-flow: they are laid out by their containing
    // block rather than as part of the table grid.
    let position = node.primary_styles().unwrap().clone_position();
    if position.is_absolutely_positioned() {
        oof_children.push((node_id, stylo_taffy::convert::position(position)));
        return;
    }

    if display.outside() == DisplayOutside::TableCaption {
        let side = node.primary_styles().unwrap().slow_clone_caption_side();
        captions.push((node_id, side));
        *anonymous = AnonymousParts::default();
        return;
    }

    match display.inside() {
        DisplayInside::TableRowGroup
        | DisplayInside::TableHeaderGroup
        | DisplayInside::TableFooterGroup
        | DisplayInside::Contents => {
            // It has no box of its own, so what it had before is not up to date anymore
            *doc.nodes[node_id].layout_children.borrow_mut() = None;
            let is_group = display.inside() != DisplayInside::Contents;
            if is_group {
                *anonymous = AnonymousParts::default();
            }
            let first_row = rows.len();
            let children = std::mem::take(&mut doc.nodes[node_id].children);
            for child_id in children.iter().copied() {
                collect_table_cells(
                    doc,
                    child_id,
                    wm,
                    is_fixed,
                    border_collapse,
                    row,
                    cursor,
                    cells,
                    oof_children,
                    rows,
                    columns,
                    first_cell_border,
                    percent_columns,
                    table_root_node_id,
                    captions,
                    anonymous,
                    out,
                );
            }
            doc.nodes[node_id].children = children;
            if is_group {
                *anonymous = AnonymousParts::default();
                for row in &mut rows[first_row..] {
                    row.group.get_or_insert(node_id);
                }
            }
        }
        DisplayInside::TableRow => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            *node.layout_children.borrow_mut() = None;
            *row += 1;
            cursor.start_row();
            *anonymous = AnonymousParts {
                is_in_row: true,
                ..Default::default()
            };

            let height = node.primary_styles().and_then(|style| {
                let height = stylo_taffy::convert::dimension(style.get_height());
                (height.tag() == taffy::CompactLength::LENGTH_TAG).then(|| height.value())
            });
            rows.push(TableRow {
                node_id,
                group: None,
                height,
                is_constrained: height.is_some(),
                is_anonymous: false,
            });

            let children = std::mem::take(&mut doc.nodes[node_id].children);
            for child_id in children.iter().copied() {
                collect_table_cells(
                    doc,
                    child_id,
                    wm,
                    is_fixed,
                    border_collapse,
                    row,
                    cursor,
                    cells,
                    oof_children,
                    rows,
                    columns,
                    first_cell_border,
                    percent_columns,
                    table_root_node_id,
                    captions,
                    anonymous,
                    out,
                );
            }
            doc.nodes[node_id].children = children;
            *anonymous = AnonymousParts::default();
        }
        DisplayInside::TableCell => {
            anonymous.cell = None;
            start_anonymous_row(node_id, anonymous, row, cursor, rows);
            // node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            let stylo_style = &doc.nodes[node_id].primary_styles().unwrap();
            let node = &doc.nodes[node_id];
            let colspan: u16 = node
                .attr(local_name!("colspan"))
                .and_then(|val| val.parse().ok())
                .unwrap_or(1);
            let rowspan: u16 = node
                .attr(local_name!("rowspan"))
                .and_then(|val| val.parse::<u16>().ok())
                .map(|v| v.clamp(1, 65534))
                .unwrap_or(1);
            let mut style = table_taffy_style(stylo_style, wm);
            let col = cursor.next_free();

            // In the collapsed borders model the borders are laid out as gutters between
            // the cells (see the table's `gap`) rather than as part of the cells
            if border_collapse == BorderCollapse::Collapse {
                style.border = taffy::Rect::ZERO.map(style_helpers::length);
            }

            if first_cell_border.is_none() {
                *first_cell_border = Some(stylo_style.clone_border());
            }

            // In the fixed table layout algorithm the widths of columns are not
            // affected by cell contents, so cells must not impose a min-content
            // floor on their tracks.
            if is_fixed {
                style.min_size.width = style_helpers::length(0.0);
            }

            if !is_fixed
                && colspan == 1
                && style.size.width.tag() == taffy::CompactLength::PERCENT_TAG
            {
                percent_columns.push((col, style.size.width.value(), 0.0));
            }

            // Column widths from `<col>` elements take precedence over cell widths
            let col_needs_width =
                (col as usize) >= columns.len() || columns[col as usize].max.is_auto();
            if *row == 1 && col_needs_width {
                let column: TrackSizingFunction = match style.size.width.tag() {
                    taffy::CompactLength::LENGTH_TAG => {
                        let len = style.size.width.value();
                        let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
                        let border = style.border.resolve_or_zero(None, resolve_calc_value);
                        match style.box_sizing {
                            taffy::BoxSizing::ContentBox => style_helpers::length(
                                len + padding.left + padding.right + border.left + border.right,
                            ),
                            taffy::BoxSizing::BorderBox => style_helpers::length(len),
                        }
                    }
                    taffy::CompactLength::PERCENT_TAG => {
                        if is_fixed {
                            let extra = match style.box_sizing {
                                taffy::BoxSizing::ContentBox => {
                                    let padding =
                                        style.padding.resolve_or_zero(None, resolve_calc_value);
                                    let border =
                                        style.border.resolve_or_zero(None, resolve_calc_value);
                                    padding.left + padding.right + border.left + border.right
                                }
                                taffy::BoxSizing::BorderBox => 0.0,
                            };
                            // Resolved in `build_table_context` once the column count is known
                            percent_columns.push((col, style.size.width.value(), extra));
                            style_helpers::percent(style.size.width.value())
                        } else {
                            style_helpers::auto()
                        }
                    }
                    taffy::CompactLength::AUTO_TAG => style_helpers::auto(),
                    // Dimension values are always length, percentage, auto or calc(),
                    // so any other tag is a calc() value. Pass it through so that
                    // Taffy resolves it against the table's inner width.
                    _ => style.size.width.into(),
                };
                if (col as usize) < columns.len() {
                    if !column.max.is_auto() {
                        columns[col as usize] = column;
                    }
                } else {
                    columns.resize(col as usize, style_helpers::auto());
                    columns.push(column);
                }
            }

            // The margin properties do not apply to table-internal elements
            style.margin = taffy::Rect::ZERO.map(style_helpers::length);

            // Let Taffy auto-place the column. Combined with
            // `grid_auto_flow: RowDense` set on the table root, each cell
            // scans from the first track in its row for a free position,
            // which makes cells automatically skip columns occupied by
            // rowspan cells from earlier rows.
            style.grid_column = taffy::Line {
                start: style_helpers::auto(),
                end: style_helpers::span(colspan),
            };
            style.grid_row = taffy::Line {
                start: style_helpers::line(*row as i16),
                end: style_helpers::span(rowspan),
            };
            if rowspan == 1 && style.size.height.tag() == taffy::CompactLength::LENGTH_TAG {
                if let Some(row) = rows.last_mut() {
                    row.is_constrained = true;
                }
            }

            style.size.width = style_helpers::auto();
            style.item_is_cell = true;
            cells.push(TableCell {
                node_id,
                row: row.saturating_sub(1),
                column: col,
                copy_of: None,
                runs_on: false,
                style,
            });

            cursor.place(colspan, rowspan);
        }
        DisplayInside::Flow
        | DisplayInside::FlowRoot
        | DisplayInside::Flex
        | DisplayInside::Grid
        | DisplayInside::GridLanes
        | DisplayInside::Table
        | DisplayInside::Ruby
        | DisplayInside::RubyBase
        | DisplayInside::RubyBaseContainer
        | DisplayInside::RubyText
        | DisplayInside::RubyTextContainer
        | DisplayInside::WebkitBox => {
            add_to_anonymous_cell!();
        }
        DisplayInside::TableColumnGroup | DisplayInside::TableColumn => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            //Ignore
        }
        DisplayInside::Math => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Ignore unsupported MathML layout.
        }
        DisplayInside::None => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Ignore
        }
    }
}

/// Starts a row for a cell that is not in one, unless the cell before it did so already.
fn start_anonymous_row(
    cell: NodeId,
    anonymous: &mut AnonymousParts,
    row: &mut u16,
    cursor: &mut ColumnCursor,
    rows: &mut Vec<TableRow>,
) {
    if anonymous.is_in_row || anonymous.is_in_anonymous_row {
        return;
    }
    anonymous.is_in_anonymous_row = true;
    *row += 1;
    cursor.start_row();
    rows.push(TableRow {
        node_id: cell,
        group: None,
        height: None,
        is_constrained: false,
        is_anonymous: true,
    });
}

/// Lays out a table's grid, and its captions above and below it. Also returns how far the grid is
/// moved down by the captions above it.
pub(crate) fn compute_table_layout(
    doc: &mut LayoutPassState<'_>,
    ctx: Arc<TableContext>,
    node_id: taffy::NodeId,
    inputs: LayoutInput,
) -> (LayoutOutput, f32) {
    let mut table = TableTreeWrapper { doc, ctx };
    let ctx = Arc::clone(&table.ctx);
    let is_final = inputs.run_mode == RunMode::PerformLayout;
    if ctx.captions.is_empty() {
        let output = compute_grid_layout(&mut table, node_id, inputs);
        if is_final {
            place_bands(table.doc, &ctx, crate::dom_node_id(node_id), 0.0);
        }
        return (output, 0.0);
    }

    let margins: Vec<taffy::Rect<f32>> = ctx
        .captions
        .iter()
        .map(|(caption, _)| {
            let style = table.doc.child_layout_style(&table.doc.nodes[*caption]);
            style
                .margin()
                .resolve_or_zero(inputs.parent_size.width, resolve_calc_value)
        })
        .collect();
    let caption_inputs = |run_mode, axis, width: Option<f32>, margin: &taffy::Rect<f32>| {
        let width = width.map(|width| (width - margin.left - margin.right).max(0.0));
        LayoutInput {
            run_mode,
            sizing_mode: SizingMode::InherentSize,
            axis,
            known_dimensions: taffy::Size {
                width,
                height: None,
            },
            known_dimensions_are_definite: taffy::Size {
                width: true,
                height: true,
            },
            parent_size: taffy::Size {
                width,
                height: None,
            },
            available_space: taffy::Size {
                width: width.map_or(AvailableSpace::MinContent, AvailableSpace::Definite),
                height: AvailableSpace::MaxContent,
            },
            vertical_margins_are_collapsible: taffy::Line::FALSE,
        }
    };

    // The table is as wide as its grid, but not narrower than the longest word of its captions.
    // Its captions never make it wider than that, however long they are.
    let mut grid_inputs = inputs;
    let mut size_inputs = inputs;
    size_inputs.run_mode = RunMode::ComputeSize;
    size_inputs.axis = RequestedAxis::Horizontal;
    size_inputs.known_dimensions.height = None;
    let width = match inputs.known_dimensions.width {
        Some(width) => width,
        None => {
            let grid_width = compute_grid_layout(&mut table, node_id, size_inputs)
                .size
                .width;
            let mut width = grid_width;
            for ((caption, _), margin) in ctx.captions.iter().zip(&margins) {
                let inputs = caption_inputs(
                    RunMode::ComputeSize,
                    RequestedAxis::Horizontal,
                    None,
                    margin,
                );
                let output = table
                    .doc
                    .compute_child_layout(taffy_node_id(*caption), inputs);
                width = width.max(output.size.width + margin.left + margin.right);
            }
            if width > grid_width {
                grid_inputs.known_dimensions.width = Some(width);
            }
            width
        }
    };

    let mut heights = Vec::with_capacity(ctx.captions.len());
    let (mut above, mut below) = (0.0, 0.0);
    for ((caption, side), margin) in ctx.captions.iter().zip(&margins) {
        let inputs = caption_inputs(
            RunMode::ComputeSize,
            RequestedAxis::Both,
            Some(width),
            margin,
        );
        let output = table
            .doc
            .compute_child_layout(taffy_node_id(*caption), inputs);
        let height = output.size.height + margin.top + margin.bottom;
        heights.push(height);
        match side {
            CaptionSide::Top => above += height,
            CaptionSide::Bottom => below += height,
        }
    }
    if let Some(height) = &mut grid_inputs.known_dimensions.height {
        *height = (*height - above - below).max(0.0);
    }

    let mut output = compute_grid_layout(&mut table, node_id, grid_inputs);
    let grid_height = output.size.height;
    output.size.height += above + below;
    let baselines = &mut output.baselines;
    for baseline in [&mut baselines.first, &mut baselines.last] {
        *baseline = baseline.map(|baseline| baseline + above);
    }
    if !is_final {
        return (output, above);
    }
    place_bands(table.doc, &ctx, crate::dom_node_id(node_id), above);

    output
        .oof_candidates
        .translate(taffy::Point { x: 0.0, y: above });
    for cell in &ctx.cells {
        let node = table.doc.node_from_id_mut(taffy_node_id(cell.node_id));
        node.unrounded_layout_mut().location.y += above;
    }
    let (mut next_above, mut next_below) = (0.0, above + grid_height);
    for (index, (caption, side)) in ctx.captions.iter().enumerate() {
        let margin = margins[index];
        let inputs = caption_inputs(
            RunMode::PerformLayout,
            RequestedAxis::Both,
            Some(width),
            &margin,
        );
        let caption_id = taffy_node_id(*caption);
        let mut caption_output = table.doc.compute_child_layout(caption_id, inputs);
        let next = match side {
            CaptionSide::Top => &mut next_above,
            CaptionSide::Bottom => &mut next_below,
        };
        let location = taffy::Point {
            x: margin.left,
            y: *next + margin.top,
        };
        *next += heights[index];
        let (padding, border) = {
            let style = table.doc.child_layout_style(&table.doc.nodes[*caption]);
            let width = Some(width);
            (
                style.padding().resolve_or_zero(width, resolve_calc_value),
                style.border().resolve_or_zero(width, resolve_calc_value),
            )
        };
        table.doc.set_unrounded_layout(
            caption_id,
            &taffy::Layout {
                order: (ctx.cells.len() + index) as u32,
                location,
                size: caption_output.size,
                scrollable_overflow_rect: caption_output.scrollable_overflow_rect,
                scrollbar_size: taffy::Size::ZERO,
                border,
                padding,
                margin,
            },
        );
        caption_output.oof_candidates.translate(location);
        for candidate in caption_output.oof_candidates.iter() {
            output.oof_candidates.push(*candidate);
        }
    }
    (output, above)
}

pub struct RangeIter(range::RangeIter<usize>);

impl Iterator for RangeIter {
    type Item = taffy::NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(taffy::NodeId::from)
    }
}

impl taffy::TraversePartialTree for TableTreeWrapper<'_, '_> {
    type ChildIter<'a>
        = RangeIter
    where
        Self: 'a;

    #[inline(always)]
    fn child_ids(&self, _node_id: taffy::NodeId) -> Self::ChildIter<'_> {
        RangeIter(range::Range::from(0..self.ctx.cells.len()).into_iter())
    }

    #[inline(always)]
    fn child_count(&self, _node_id: taffy::NodeId) -> usize {
        self.ctx.cells.len()
    }

    #[inline(always)]
    fn get_child_id(&self, _node_id: taffy::NodeId, index: usize) -> taffy::NodeId {
        index.into()
    }
}
impl taffy::TraverseTree for TableTreeWrapper<'_, '_> {}

impl taffy::LayoutPartialTree for TableTreeWrapper<'_, '_> {
    type CoreContainerStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    type CustomIdent = Atom;

    fn get_core_container_style(&self, _node_id: taffy::NodeId) -> &taffy::Style<Atom> {
        &self.ctx.style
    }

    fn resolve_calc_value(&self, calc: CalcHandle, parent_size: f32) -> f32 {
        resolve_calc_value(calc, parent_size)
    }

    fn set_unrounded_layout(&mut self, node_id: taffy::NodeId, layout: &taffy::Layout) {
        let node_id = crate::taffy_node_id(self.ctx.cells[usize::from(node_id)].node_id);
        self.doc.set_unrounded_layout(node_id, layout)
    }

    fn compute_child_layout(
        &mut self,
        node_id: taffy::NodeId,
        inputs: taffy::tree::LayoutInput,
    ) -> taffy::LayoutOutput {
        let cell = &self.ctx.cells[usize::from(node_id)];
        let (is_copy, runs_on) = (cell.copy_of.is_some(), cell.runs_on);
        let node_id = crate::taffy_node_id(cell.copy_of.unwrap_or(cell.node_id));
        let known = inputs.known_dimensions;
        if runs_on && inputs.run_mode == RunMode::ComputeSize {
            // A short title has room for all of it in each part, and a long one is only in the first.
            let mut inputs = inputs;
            inputs.known_dimensions = taffy::Size::NONE;
            inputs.available_space.width = AvailableSpace::MaxContent;
            let title = self.doc.compute_child_layout(node_id, inputs);
            let is_short = title.size.width <= SHORT_TITLE;
            if is_short && known.width.is_none() {
                return title;
            } else if !is_short && is_copy {
                return LayoutOutput::from_outer_size(known.unwrap_or(taffy::Size::ZERO));
            }
        }
        if !is_copy {
            return self.doc.compute_child_layout(node_id, inputs);
        }
        // A copy only takes up space, and must not change the layout of the original.
        let size = match (inputs.run_mode, known.width, known.height) {
            (RunMode::PerformLayout, Some(width), Some(height)) => taffy::Size { width, height },
            _ => {
                let mut inputs = inputs;
                inputs.run_mode = RunMode::ComputeSize;
                self.doc.compute_child_layout(node_id, inputs).size
            }
        };
        LayoutOutput::from_outer_size(size)
    }
}

impl taffy::LayoutGridContainer for TableTreeWrapper<'_, '_> {
    type GridContainerStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    type GridItemStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    fn get_grid_container_style(&self, node_id: taffy::NodeId) -> Self::GridContainerStyle<'_> {
        self.get_core_container_style(node_id)
    }

    fn get_grid_child_style(&self, child_node_id: taffy::NodeId) -> Self::GridItemStyle<'_> {
        &self.ctx.cells[usize::from(child_node_id)].style
    }

    fn set_detailed_grid_info(
        &mut self,
        _node_id: taffy::NodeId,
        detailed_grid_info: DetailedGridInfo<Atom>,
    ) {
        *self.ctx.computed_grid_info.borrow_mut() = Some(detailed_grid_info);
    }
}
