//! Tables that are too wide.
//!
//! First they get as narrow as they can without breaking words. If that is not enough, they are split
//! into parts below each other, like on paper, with the names of the rows in each part.

use std::ops::Range;

use blitz_dom::node::SpecialElementData;
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId};
use style::values::specified::box_::DisplayInside;

use super::{BREAK, LEAST_CELLS, NARROW, Parts, Round, TABLE, TIGHT, Wide};
use crate::cell_font::{CELL_W, char_width};
use crate::dom::{shown_around, shown_inside, shown_text, tag};
use crate::paint::size_of_text;

/// Words are only broken if they take up more of the room than this, and are longer than this.
const LONG_WORD: f64 = 1.0 / 3.0;
const LONG_WORD_CELLS: f64 = 20.0;

/// Tables in other tables have enough room if it is this part of the window.
const ENOUGH: f64 = 0.6;

/// Every column is below the one before it.
const ONE_BY_ONE: Parts = Parts {
    lead: 0,
    columns: 1,
    widths: Vec::new(),
};

/// A table with something in it that is too wide.
pub struct Table<'a> {
    node: &'a Node,
    /// The element that it belongs to. Boxes without a tag of their own cannot be marked.
    pub element: NodeId,
    /// Where it is among everything around the thing that is too wide.
    index: usize,
    /// How wide it can be.
    room: f64,
}

/// The tables around something, from the inside out.
pub fn around<'a>(doc: &'a BaseDocument, wide: &Wide) -> Vec<Table<'a>> {
    let places = wide.chain.iter().enumerate();
    let tables = places.filter_map(|(index, (id, place))| {
        let node = doc.get_node(*id)?;
        let mut element = node;
        while element.is_anonymous() {
            element = doc.get_node(element.parent?)?;
        }
        node.flags.is_table_root().then_some(Table {
            node,
            element: element.id,
            index,
            room: wide.end - place.x0,
        })
    });
    tables.collect()
}

impl Round<'_> {
    /// Adds what has to change about these tables. Gives the part of all that is around the thing
    /// for which something can be done now.
    pub fn fit_tables(&mut self, tables: &[Table<'_>]) -> Range<usize> {
        let mut range = 0..usize::MAX;
        let split = self.table_to_split(tables);
        let mut can_help = false;
        for table in tables {
            let words = self.marks(table.element).words;
            let is_layout = self.is_layout(table);
            if is_layout && can_help {
                // Maybe it is enough if the tables in it get narrower.
                range.end = table.index;
                break;
            }
            if words & first_step(is_layout) == 0 {
                // What is in it can only get narrower together with it.
                range.start = table.index;
            }
            can_help |= !is_layout && words & TIGHT == 0;
            if !self.next.contains_key(&table.element) {
                let can_split = split == Some(table.index);
                self.fit_table(table, is_layout, can_split);
            }
        }
        range
    }

    pub fn is_layout(&mut self, table: &Table<'_>) -> bool {
        let doc = self.doc;
        let is_layout = || is_layout(doc, table.node);
        *self.layouts.entry(table.node.id).or_insert_with(is_layout)
    }

    /// Whether a table cannot get any narrower than what is in it.
    pub fn is_done(&self, table: &Table<'_>) -> bool {
        let words = self.marks(table.element).words;
        words & (TIGHT | NARROW) != 0 && columns_of(table.node).len() <= 1
    }

    /// Which table has to be split first. Tables that put the parts of a page next to each other leave
    /// little room for others in them.
    fn table_to_split(&self, tables: &[Table<'_>]) -> Option<usize> {
        let window = f64::from(self.doc.viewport().window_size.0);
        let has_columns = |table: &&Table<'_>| columns_of(table.node).len() > 1;
        let is_whole = |table: &&&Table<'_>| self.marks(table.element).parts.is_none();
        let tables: Vec<_> = tables.iter().filter(has_columns).collect();
        let whole: Vec<_> = tables.iter().filter(is_whole).collect();
        let table = match whole[..] {
            [inner, ..] if inner.room >= window * ENOUGH => inner,
            [.., outer] => outer,
            // The parts of the innermost one can get narrower.
            [] => tables.first()?,
        };
        Some(table.index)
    }

    fn fit_table(&mut self, table: &Table<'_>, is_layout: bool, can_split: bool) {
        let (doc, room) = (self.doc, table.room);
        let mut marks = self.marks(table.element);
        if room < LEAST_CELLS * CELL_W {
            return;
        }
        if marks.words & first_step(is_layout) == 0 {
            marks.words |= first_step(is_layout);
        } else if marks.words & TIGHT == 0 && !is_layout {
            marks.words |= TIGHT;
        } else {
            let mut long = Vec::new();
            if marks.words & BREAK == 0 && !is_layout {
                marks.words |= BREAK;
                let limit = (room * LONG_WORD).max(LONG_WORD_CELLS * CELL_W);
                let cells = table.node.layout_children.borrow();
                let cells = cells.iter().flatten().copied();
                long = cells.filter(|id| has_long_word(doc, *id, limit)).collect();
            }
            for cell in &long {
                self.add(*cell, BREAK);
            }
            if long.is_empty() && can_split {
                marks.parts = Some(match marks.parts {
                    None => {
                        let has_names = !is_layout && has_names(doc, table.node);
                        let has_numbers = has_names && has_numbers(doc, table.node);
                        let columns = columns_of(table.node);
                        let mut parts = share_out(&columns, room, has_names, has_numbers);
                        if is_layout {
                            parts.widths = columns;
                        }
                        parts
                    }
                    Some(mut parts) if parts.columns > 1 => {
                        parts.columns -= 1;
                        parts
                    }
                    Some(_) => ONE_BY_ONE,
                });
            }
        }
        self.next.insert(table.element, marks);
    }
}

/// What changes first about a table. The parts of a page keep the widths that the page wants, as far
/// as possible.
fn first_step(is_layout: bool) -> u16 {
    if is_layout { NARROW } else { TABLE }
}

/// How wide the columns of a table are.
fn columns_of(table: &Node) -> Vec<f64> {
    let Some(SpecialElementData::TableRoot(table)) =
        table.element_data().map(|it| &it.special_data)
    else {
        return Vec::new();
    };
    let grid = table.computed_grid_info.borrow();
    let places = grid.iter().flat_map(|grid| &grid.columns.positions);
    let ends = places.clone().skip(1).map(|next| next.start);
    let ends = ends.chain(places.clone().last().map(|last| last.end));
    let widths = places.zip(ends);
    widths
        .map(|(place, end)| (end - place.start).into())
        .collect()
}

/// Shares out the columns of a table among parts that are not wider than the room.
pub fn share_out(columns: &[f64], room: f64, has_names: bool, has_numbers: bool) -> Parts {
    let fitting = |lead: usize| {
        let (names, others) = columns.split_at(lead);
        // Columns that are below each other are as wide as the widest one of them.
        let width = |count: usize| {
            let place = |place| others.iter().skip(place).step_by(count);
            let widths = (0..count).map(|index| place(index).copied().fold(0.0, f64::max));
            names.iter().sum::<f64>() + widths.sum::<f64>()
        };
        let fits = |count: &usize| width(*count) <= room;
        let most = (1..others.len()).rev().find(fits)?;
        // The last part is not much smaller than the others if that does not take more parts.
        let even = others.len().div_ceil(others.len().div_ceil(most));
        Some(if fits(&even) { even } else { most })
    };
    let leads = [
        (2, has_names && has_numbers && columns.len() > 3),
        (1, has_names && columns.len() > 2),
        (0, true),
    ];
    let mut leads = leads.into_iter().filter(|(_, is_wanted)| *is_wanted);
    let found = leads.find_map(|(lead, _)| {
        let is_narrow = columns[..lead].iter().sum::<f64>() <= room / 2.0;
        let columns = fitting(lead).filter(|_| is_narrow)?;
        Some(Parts {
            lead,
            columns,
            widths: Vec::new(),
        })
    });
    found.unwrap_or(ONE_BY_ONE)
}

/// The cells in the first column of a table.
fn first_column<'a>(doc: &'a BaseDocument, table: &Node) -> Vec<&'a Node> {
    let Some(SpecialElementData::TableRoot(table)) =
        table.element_data().map(|it| &it.special_data)
    else {
        return Vec::new();
    };
    let cells = table.cells.iter().filter(|cell| cell.column == 0);
    cells
        .filter_map(|cell| doc.get_node(cell.node_id))
        .collect()
}

/// Whether a table only puts the parts of a page next to each other. Pages from before there were
/// other ways to do that still have such tables.
fn is_layout(doc: &BaseDocument, table: &Node) -> bool {
    const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
    const LONG_TEXT: usize = 2000;
    let Some(SpecialElementData::TableRoot(data)) = table.element_data().map(|it| &it.special_data)
    else {
        return false;
    };
    let has_title =
        |cell: &Node| shown_inside(doc, cell.id).any(|node| HEADINGS.contains(&tag(node)));
    let cells = data.cells.iter().filter(|cell| cell.copy_of.is_none());
    let mut cells = cells.filter_map(|cell| doc.get_node(cell.node_id));
    cells.any(|cell| has_title(cell) || shown_text(doc, cell.id).len() > LONG_TEXT)
}

/// Whether a table has names for its rows in the first column.
fn has_names(doc: &BaseDocument, table: &Node) -> bool {
    let cells = first_column(doc, table);
    let has_table =
        |cell: &&Node| shown_inside(doc, cell.id).any(|node| node.flags.is_table_root());
    cells.len() > 1 && !cells.iter().any(has_table)
}

/// Whether the first column of a table only counts its rows, below a title for that.
fn has_numbers(doc: &BaseDocument, table: &Node) -> bool {
    let cells = first_column(doc, table);
    let mut texts = cells.iter().skip(1).map(|cell| shown_text(doc, cell.id));
    let is_number = |text: &str| {
        text.contains(|c: char| c.is_ascii_digit()) && !text.contains(char::is_alphabetic)
    };
    cells.len() > 1 && texts.all(|text| is_number(&text) || text.trim().is_empty())
}

/// Whether there is a word in a cell that is wider than this, but not only in another table there.
fn has_long_word(doc: &BaseDocument, id: NodeId, limit: f64) -> bool {
    let texts = shown_inside(doc, id).filter_map(|node| {
        let text = node.element_data()?.inline_layout_data.as_ref()?;
        let mut boxes = shown_around(doc, node.id).take_while(|around| around.id != id);
        let is_own = node.id == id || !(is_part(node) || boxes.any(is_part));
        (node.flags.is_inline_root() && is_own).then_some(text)
    });
    texts.into_iter().any(|text| {
        let cell = size_of_text(&text.layout) as f64 * CELL_W;
        // Lines can also end after these, and between the letters of scripts without spaces.
        let words = text
            .text
            .split(|c: char| c.is_whitespace() || "-/\u{200b}".contains(c) || char_width(c) > 1);
        let longest = words.map(|word| word.chars().map(char_width).sum::<usize>());
        longest
            .max()
            .is_some_and(|width| width as f64 * cell > limit)
    })
}

pub fn is_part(node: &Node) -> bool {
    node.flags.is_table_root()
        || node.primary_styles().is_some_and(|style| {
            matches!(
                style.clone_display().inside(),
                DisplayInside::TableRow
                    | DisplayInside::TableRowGroup
                    | DisplayInside::TableHeaderGroup
                    | DisplayInside::TableFooterGroup
                    | DisplayInside::TableCell
            )
        })
}
