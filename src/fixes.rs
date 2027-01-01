//! Corrects a page where Blitz's layout differs from what CSS asks for.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use blitz_dom::{
    BaseDocument, CopyStyleGetters, ElementData, LocalName, Node, NodeData, NodeId, QualName, ns,
    qual_name,
};
use style::computed_values::box_sizing::T as BoxSizing;
use style::computed_values::table_layout::T as TableLayout;
use style::properties::ComputedValues;
use style::values::computed::{LengthPercentage, Margin, Size};
use style::values::generics::position::PreferredRatio;
use style::values::specified::box_::{DisplayInside, DisplayOutside, Overflow};

use crate::cell_font::CELL_W;
use crate::dom::{around, attr, inside, is_shown, tag};
use crate::forms::{self, Control};
use crate::formulas;
use crate::late::is_dot;
use crate::page::lay_out;
use crate::paint::is_clipped_away;
use crate::policy::BLOCKED;
use crate::raised;
use crate::screen::width;

/// Marks names that are written from top to bottom. The styles in `page.rs` use it.
const UPRIGHT: &str = "ocelot-upright";
/// Marks what stays too narrow for its content, however wide it is.
const SPILLING: &str = "ocelot-spilling";
/// Marks pictures and formulas that text says instead. The styles in `page.rs` use it.
const SAID: &str = "ocelot-said";
/// Marks the elements of a formula that only hold its table, the table, and the cells with how they are
/// set. The styles use these as well.
const AROUND: &str = "ocelot-around";
const ROWS: &str = "ocelot-rows";
const CELL: &str = "ocelot-cell";
/// Marks pictures that cannot be loaded, whose description is shown. The styles and Blitz use it.
const DESCRIBED: &str = ElementData::DESCRIBED;
/// What that mark says if the page has placed the picture freely, so that it keeps its size.
const PLACED: &str = "placed";
/// What the mark of a table says if its rows are lines of text, because they do not fit side by side.
const LINES: &str = "lines";

/// The text that was added to a page to correct it. The page's scripts must not see it.
pub struct Fixes {
    has_pictures: bool,
    /// Spaces and marks beside inline elements and text for pictures, with whether they are before the
    /// element or after it.
    spaces: HashMap<(NodeId, bool), Added>,
    /// What gives form controls their size, and what formulas say.
    labels: HashMap<NodeId, Added>,
    /// What pictures say that cannot be loaded.
    descriptions: HashMap<NodeId, Added>,
    nodes: HashSet<NodeId>,
}

struct Added {
    node: NodeId,
    text: String,
}

impl Fixes {
    /// Takes whether the page shows pictures and not only text.
    pub fn new(has_pictures: bool) -> Self {
        Self {
            has_pictures,
            spaces: HashMap::new(),
            labels: HashMap::new(),
            descriptions: HashMap::new(),
            nodes: HashSet::new(),
        }
    }

    /// Applies every correction. The page must have been laid out before, because the corrections
    /// depend on its computed styles. This can be repeated after the page has changed.
    pub fn apply(&mut self, doc: &mut BaseDocument) {
        let kinds = Kinds::of(doc);
        let Said {
            formulas,
            pictures,
            marks,
        } = said(doc, &kinds, self.has_pictures);
        mark_said(doc, &kinds, &marks);
        self.fill_controls(doc, &kinds, formulas);
        self.describe(doc, &kinds.images);
        self.space_inline_elements(doc, pictures);
        reserve_image_space(doc, &kinds.images);
        size_fields(doc, &kinds.controls);
        stand_up_sideways_names(doc, &kinds.cells);
        refit(doc);
    }

    /// Whether a node is not part of the page itself.
    pub fn is_added(&self, node: NodeId) -> bool {
        self.nodes.contains(&node)
    }

    fn create(&mut self, doc: &mut BaseDocument, text: String) -> Added {
        let node = doc.create_text_node(&text);
        self.nodes.insert(node);
        Added { node, text }
    }

    fn drop(&mut self, doc: &mut BaseDocument, added: &Added) {
        self.nodes.remove(&added.node);
        if doc.get_node(added.node).is_some() {
            doc.mutate().remove_and_drop_node(added.node);
        }
    }
}

/// The elements of a page that can need a correction, each in page order. Long pages have hundreds of thousands of
/// others, so this only goes through all of them once.
#[derive(Default)]
struct Kinds {
    images: Vec<NodeId>,
    /// What can be a formula.
    formulas: Vec<NodeId>,
    /// What can have a mark that says something about a formula or a picture.
    marked: Vec<NodeId>,
    controls: Vec<NodeId>,
    /// The cells of tables.
    cells: Vec<NodeId>,
}

impl Kinds {
    fn of(doc: &BaseDocument) -> Self {
        let mut this = Self::default();
        for node in inside(doc, doc.root_node().id).filter(|node| node.is_element()) {
            let name = tag(node);
            let is_image = name == "img";
            if is_image {
                this.images.push(node.id);
            }
            if is_image || matches!(name, "math" | "mjx-container" | "span") {
                this.formulas.push(node.id);
            }
            // All elements in formulas that can have a mark start with this letter, apart from one.
            if is_image || name.starts_with('m') || matches!(name, "semantics" | "span") {
                this.marked.push(node.id);
            }
            if Control::of(node).is_some() {
                this.controls.push(node.id);
            }
            let style = node.primary_styles();
            if style.is_some_and(|it| it.clone_display().inside() == DisplayInside::TableCell) {
                this.cells.push(node.id);
            }
        }
        this
    }
}

/// The nodes with these numbers.
fn nodes<'a>(doc: &'a BaseDocument, ids: &'a [NodeId]) -> impl Iterator<Item = &'a Node> {
    ids.iter().filter_map(|id| doc.get_node(*id))
}

/// A table or a cell of one that is too narrow for what is in it.
struct Narrow {
    node: NodeId,
    /// Its width now, as the page can set it.
    width: f32,
    missing: f32,
}

/// The tables in a layout, each in page order.
#[derive(Default)]
struct Tables {
    /// Those that are elements of the page.
    own: Vec<NodeId>,
    /// Also those around rows that the page has without a table.
    all: Vec<NodeId>,
    /// Those of formulas.
    formulas: Vec<NodeId>,
}

impl Tables {
    fn of(doc: &BaseDocument) -> Self {
        let mut this = Self::default();
        for node in inside(doc, doc.root_node().id).filter(|node| node.is_element()) {
            if node.flags.is_table_root() {
                this.own.push(node.id);
                this.all.push(node.id);
            }
            let added = nodes(doc, &node.anonymous_blocks);
            let added = added.filter(|node| node.flags.is_table_root());
            this.all.extend(added.map(|node| node.id));
            if attr(node, ROWS).is_some() {
                this.formulas.push(node.id);
            }
        }
        this
    }
}

/// Lays out a corrected page again after its viewport changed.
pub fn refit(doc: &mut BaseDocument) {
    // Widening something can make the table around it too narrow.
    const MAX_PASSES: usize = 5;
    let mut widened = HashMap::new();
    for _ in 0..MAX_PASSES {
        lay_out(doc);
        let mut tables = Tables::of(doc);
        if set_rows(doc, &tables.formulas) {
            lay_out(doc);
            tables = Tables::of(doc);
        }
        // With wide enough columns, most tables need nothing else.
        let columns = narrow_columns(doc, &tables.all);
        let (property, narrow) = if columns.is_empty() {
            ("min-width", narrow_tables(doc, &tables.own))
        } else {
            ("width", columns)
        };
        if narrow.is_empty() {
            return;
        }
        for Narrow {
            node,
            width,
            missing,
        } in narrow
        {
            let before = widened.insert(node, missing);
            match before.filter(|before| missing > before / 2.0) {
                None => {
                    let width = (width + missing).ceil();
                    doc.set_style_property(node, property, &format!("{width}px"));
                }
                // Its content grows along, so this would never end.
                Some(before) => {
                    mark(doc, node, SPILLING);
                    if property == "width" {
                        doc.set_style_property(node, property, &format!("{}px", width - before));
                    } else {
                        doc.remove_style_property(node, property);
                    }
                }
            }
        }
    }
    lay_out(doc);
}

fn mark(doc: &mut BaseDocument, node: NodeId, name: &str) {
    mark_as(doc, node, name, "");
}

fn mark_as(doc: &mut BaseDocument, node: NodeId, name: &str, value: &str) {
    let name = QualName::new(None, ns!(), LocalName::from(name));
    doc.mutate().set_attribute(node, name, value);
}

/// Gives an element this mark, or takes it away.
fn set_mark(doc: &mut BaseDocument, node: NodeId, name: &str, value: Option<&str>) {
    match value {
        Some(value) => mark_as(doc, node, name, value),
        None => {
            let name = QualName::new(None, ns!(), LocalName::from(name));
            doc.mutate().clear_attribute(node, name);
        }
    }
}

/// What text says instead of elements.
#[derive(Default)]
struct Said {
    formulas: HashMap<NodeId, String>,
    pictures: HashMap<NodeId, String>,
    marks: HashMap<(NodeId, &'static str), String>,
}

/// The text for the formulas of a page, and for its pictures that say something in the middle of a text.
/// Most small pictures only repeat what is beside them, as flags do, so these stay as they are.
fn said(doc: &BaseDocument, kinds: &Kinds, has_pictures: bool) -> Said {
    let Said {
        mut formulas,
        mut pictures,
        mut marks,
    } = Said::default();
    for node in nodes(doc, &kinds.formulas) {
        if tag(node) == "math" {
            if let Some(aligned) = formulas::aligned(doc, node) {
                let around = aligned.around.into_iter();
                marks.extend(around.map(|id| ((id, AROUND), String::new())));
                marks.insert((aligned.table, ROWS), String::new());
                for cell in aligned.cells {
                    marks.insert((cell.node, CELL), cell.manner);
                    formulas.extend(cell.text.map(|text| (cell.node, text)));
                }
                continue;
            }
            let text = formulas::written(doc, node);
            if !text.is_empty() {
                formulas.insert(node.id, text);
            }
        } else if tag(node) == "mjx-container" {
            if let Some(text) = formulas::drawn(doc, node) {
                formulas.insert(node.id, text);
            }
        } else if tag(node) == "span" {
            if let Some(text) = formulas::previewed(doc, node) {
                formulas.insert(node.id, text);
            }
        } else if tag(node) == "img" {
            // Where there are pictures, one that stands for a sign is drawn or has its text in the same place.
            let sign = attr(node, "alt").map(str::trim).filter(|text| {
                !has_pictures && !text.is_empty() && !text.contains(char::is_alphanumeric)
            });
            let sign = sign.map(str::to_owned);
            let is_hidden = node
                .primary_styles()
                .is_none_or(|style| style.clone_display().is_none());
            if let Some(text) = formulas::pictured(node).or(sign)
                && (!is_hidden || !has_pictures || attr(node, SAID).is_some())
            {
                pictures.insert(node.id, text);
            }
        }
    }
    let said = formulas.keys().chain(pictures.keys());
    marks.extend(said.map(|id| ((*id, SAID), String::new())));
    Said {
        formulas,
        pictures,
        marks,
    }
}

/// Sets these marks and no others.
fn mark_said(
    doc: &mut BaseDocument,
    kinds: &Kinds,
    marks: &HashMap<(NodeId, &'static str), String>,
) {
    let mut wrong = Vec::new();
    for node in nodes(doc, &kinds.marked) {
        for name in [SAID, AROUND, ROWS, CELL] {
            let (is, should_be) = (attr(node, name), marks.get(&(node.id, name)));
            let is_right = match should_be {
                // Its value depends on the layout.
                Some(_) if name == ROWS => is.is_some(),
                should_be => is == should_be.map(String::as_str),
            };
            if !is_right {
                wrong.push((node.id, name, should_be));
            }
        }
    }
    for (node, name, should_be) in wrong {
        set_mark(doc, node, name, should_be.map(String::as_str));
    }
}

/// Lets the rows of formulas line up where there is enough space, and says whether that changed something.
fn set_rows(doc: &mut BaseDocument, tables: &[NodeId]) -> bool {
    let mut wrong = Vec::new();
    for table in nodes(doc, tables) {
        let mut outside = around(doc, table.id);
        let Some(math) = outside.find(|node| tag(node) == "math") else {
            continue;
        };
        let space = math.final_layout().size.width / CELL_W as f32;
        let (columns, last) = columns(doc, table);
        // Only the last column can go on in the next line, which needs some space to be readable.
        let least = (space / 3.0).max(16.0);
        let needed = columns as f32 + (last as f32).min(least);
        let value = if needed > space { LINES } else { "" };
        if attr(table, ROWS) != Some(value) {
            wrong.push((table.id, value));
        }
    }
    for (table, value) in &wrong {
        mark_as(doc, *table, ROWS, value);
    }
    !wrong.is_empty()
}

/// How many cells wide the columns of a formula are with the gaps between them, and the last one.
fn columns(doc: &BaseDocument, table: &Node) -> (usize, usize) {
    fn children<'a>(doc: &'a BaseDocument, node: &'a Node) -> impl Iterator<Item = &'a Node> {
        node.children.iter().filter_map(|id| doc.get_node(*id))
    }
    let (mut widths, mut last) = (Vec::new(), 0);
    for row in children(doc, table) {
        let cells = children(doc, row).filter_map(|cell| Some((cell, attr(cell, CELL)?)));
        for (column, (cell, manner)) in cells.enumerate() {
            let texts = children(doc, cell).filter_map(|node| match &node.data {
                NodeData::Text(text) => Some(width(&text.content)),
                _ => None,
            });
            let text = texts.sum();
            let has = |name| manner.split(' ').any(|word| word == name);
            if widths.len() <= column {
                widths.push(0);
            }
            let gap = match () {
                () if has("near") => 1,
                () if has("far") => 3,
                () => 0,
            };
            if has("last") {
                widths[column] = gap;
                last = last.max(text);
            } else {
                widths[column] = widths[column].max(gap + text);
            }
        }
    }
    (widths.iter().sum(), last)
}

/// Something that affects the space between two pieces of text, in page order.
enum Item {
    Text {
        starts_word: bool,
        ends_word: bool,
    },
    /// The start or end of an inline element, with its margin, border and padding on that side. A space can
    /// go before or after some node there.
    Edge {
        place: Option<(NodeId, bool)>,
        width: f64,
    },
    /// The edge of anything that is not inline text.
    Break,
}

/// The spaces that a page needs beside its inline elements.
fn spaces(doc: &BaseDocument, fixes: &Fixes) -> HashMap<(NodeId, bool), String> {
    let mut items = vec![Item::Break];
    if let Some(root) = doc.try_root_element() {
        collect_items(doc, fixes, root, &mut items);
    }
    items.push(Item::Break);

    let mut spaces = HashMap::new();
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
            Item::Edge { place, width } if *width > 0.0 => *place,
            _ => None,
        });
        if let Some(place) = edge.filter(|_| cells > 0) {
            spaces.insert(place, "\u{a0}".repeat(cells));
        }
        before = after;
    }
    spaces
}

impl Fixes {
    /// Turns horizontal margins and padding on inline elements into spaces, because Blitz's text
    /// layout leaves them out. Without this, words that a page separates only with a margin run
    /// together.
    /// Also puts the text for pictures before them, and marks beside raised and lowered text.
    fn space_inline_elements(&mut self, doc: &mut BaseDocument, pictures: HashMap<NodeId, String>) {
        let mut needed = spaces(doc, self);
        let pictures = pictures.into_iter();
        needed.extend(pictures.map(|(image, text)| ((image, true), text)));
        needed.extend(raised::marks(doc, |node| self.is_added(node)));
        // Leave alone what is still right, so that a small change does not lay out everything.
        let is_in_place = |(element, is_before): (NodeId, bool), space: NodeId| {
            let parent = doc.get_node(element)?.parent?;
            let siblings = &doc.get_node(parent)?.children;
            let at = siblings.iter().position(|id| *id == element)?;
            let at = if is_before {
                at.checked_sub(1)?
            } else {
                at + 1
            };
            siblings.get(at).map(|id| *id == space)
        };
        let (kept, gone) =
            std::mem::take(&mut self.spaces)
                .into_iter()
                .partition(|(place, space)| {
                    needed.get(place) == Some(&space.text)
                        && is_in_place(*place, space.node) == Some(true)
                });
        self.spaces = kept;
        let gone: HashMap<_, _> = gone;
        for space in gone.values() {
            self.drop(doc, space);
        }
        needed.retain(|place, _| !self.spaces.contains_key(place));
        for ((element, is_before), text) in needed {
            let space = self.create(doc, text);
            let mut mutator = doc.mutate();
            if is_before {
                mutator.insert_nodes_before(element, &[space.node]);
            } else {
                mutator.insert_nodes_after(element, &[space.node]);
            }
            drop(mutator);
            self.spaces.insert((element, is_before), space);
        }
    }
}

fn collect_items(doc: &BaseDocument, fixes: &Fixes, node: &Node, items: &mut Vec<Item>) {
    if fixes.is_added(node.id) {
        return;
    }
    if let NodeData::Text(text) = &node.data {
        collect_text(text.shown(), items);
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
    if attr(node, AROUND).is_some() {
        // This becomes a table, but its styles can be from before that.
        items.push(Item::Break);
        return;
    }
    let edge = |is_start, width| Item::Edge {
        place: Some((node.id, is_start)),
        width,
    };
    let is_inline = edges.is_some();
    let own = |id: &&NodeId| !fixes.is_added(**id);

    items.push(edges.map_or(Item::Break, |(start, _)| edge(true, start)));
    if let Some(before) = node.before().and_then(|id| doc.get_node(id)) {
        let first = node.children.iter().find(own);
        let places = [
            is_inline.then_some((node.id, true)),
            first.map(|id| (*id, true)),
        ];
        collect_pseudo(doc, before, places, items);
    }
    for child in node.children.iter().filter_map(|id| doc.get_node(*id)) {
        collect_items(doc, fixes, child, items);
    }
    if let Some(after) = node.after().and_then(|id| doc.get_node(id)) {
        let last = node.children.iter().rfind(own);
        let places = [
            last.map(|id| (*id, false)),
            is_inline.then_some((node.id, false)),
        ];
        collect_pseudo(doc, after, places, items);
    }
    items.push(edges.map_or(Item::Break, |(_, end)| edge(false, end)));
}

fn collect_text(text: &str, items: &mut Vec<Item>) {
    if !text.is_empty() {
        items.push(Item::Text {
            starts_word: text.starts_with(char::is_alphanumeric),
            ends_word: text.ends_with(char::is_alphanumeric),
        });
    }
}

/// Looks at a `::before` or `::after`. Nothing can go right beside it, but there are places nearby.
fn collect_pseudo(
    doc: &BaseDocument,
    pseudo: &Node,
    places: [Option<(NodeId, bool)>; 2],
    items: &mut Vec<Item>,
) {
    let texts = pseudo
        .children
        .iter()
        .filter_map(|id| doc.get_node(*id)?.text_data());
    let text = texts.map(|text| &*text.content).collect::<String>();
    let Some(style) = pseudo.primary_styles().filter(|_| !text.trim().is_empty()) else {
        return;
    };
    if !style.clone_display().is_inline_flow() {
        items.push(Item::Break);
        return;
    }
    let (start, end) = inline_edges(&style);
    let [before, after] = places;
    items.push(Item::Edge {
        place: before,
        width: start,
    });
    collect_text(&text, items);
    items.push(Item::Edge {
        place: after,
        width: end,
    });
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

impl Fixes {
    /// Gives form controls a label, or empty space for the value that is drawn over it, where Blitz
    /// would leave them without a size. Formulas get their text in the same way.
    fn fill_controls(
        &mut self,
        doc: &mut BaseDocument,
        kinds: &Kinds,
        formulas: HashMap<NodeId, String>,
    ) {
        let (wrong, mut needed) = control_labels(doc, &kinds.controls, self);
        needed.extend(formulas);
        for (control, kind) in wrong {
            doc.mutate()
                .set_attribute(control, qual_name!("type"), &kind);
        }
        let labels = std::mem::take(&mut self.labels);
        self.labels = self.fill(doc, labels, needed);
    }

    /// Shows the descriptions of the pictures that cannot be loaded, and only of those. This can be repeated
    /// on its own after more of them have failed.
    pub fn describe_pictures(&mut self, doc: &mut BaseDocument) {
        let images = inside(doc, doc.root_node().id).filter(|node| tag(node) == "img");
        let images: Vec<_> = images.map(|node| node.id).collect();
        self.describe(doc, &images);
    }

    fn describe(&mut self, doc: &mut BaseDocument, images: &[NodeId]) {
        if !self.has_pictures {
            return;
        }
        let (mut needed, mut marks) = (HashMap::new(), Vec::new());
        for image in nodes(doc, images) {
            let text = description(image).filter(|text| !self.is_beside(doc, image, text));
            let mark = text.is_some().then(|| match is_out_of_flow(image) {
                true => PLACED,
                false => "",
            });
            if attr(image, DESCRIBED) != mark {
                marks.push((image.id, mark));
            }
            needed.extend(text.map(|text| (image.id, text)));
        }
        for (image, mark) in marks {
            set_mark(doc, image, DESCRIBED, mark);
        }
        let descriptions = std::mem::take(&mut self.descriptions);
        self.descriptions = self.fill(doc, descriptions, needed);
    }

    /// Whether the text closest to a picture has these words by themselves, such as the name of an author or
    /// the title of an article. In a sentence they are not enough: "Click [save] to save" needs both.
    fn is_beside(&self, doc: &BaseDocument, image: &Node, words: &str) -> bool {
        /// How many elements and texts to look at in each box. There can be thousands of pictures in it.
        const MOST: usize = 200;
        for element in around(doc, image.id) {
            // Many links have such a text only for screen readers.
            let is_seen = |text: &Node| {
                let mut boxes = around(doc, text.id).take_while(|node| node.id != element.id);
                boxes.all(|node| is_shown(node) && !is_for_screen_readers(node))
            };
            let nodes = inside(doc, element.id).take(MOST);
            let mut texts = nodes
                .filter_map(|node| match &node.data {
                    NodeData::Text(text) if !text.content.trim().is_empty() => {
                        (!self.is_added(node.id) && is_seen(node)).then_some(&text.content)
                    }
                    _ => None,
                })
                .peekable();
            if texts.peek().is_some() {
                let words = words.to_lowercase();
                return texts.any(|text| {
                    let text = text.to_lowercase();
                    text.split_whitespace().eq(words.split(' '))
                });
            }
        }
        false
    }

    /// Puts these texts into elements instead of the ones that were there before, and gives all that are
    /// there now.
    fn fill(
        &mut self,
        doc: &mut BaseDocument,
        before: HashMap<NodeId, Added>,
        needed: HashMap<NodeId, String>,
    ) -> HashMap<NodeId, Added> {
        let is_in_place = |element: NodeId, added: NodeId| {
            doc.get_node(element)
                .is_some_and(|node| node.children.contains(&added))
        };
        let (mut texts, gone): (HashMap<_, _>, HashMap<_, _>) =
            before.into_iter().partition(|(element, added)| {
                needed.get(element) == Some(&added.text) && is_in_place(*element, added.node)
            });
        for added in gone.values() {
            self.drop(doc, added);
        }
        for (element, text) in needed {
            if let Entry::Vacant(place) = texts.entry(element) {
                let added = self.create(doc, text);
                doc.mutate().append_children(element, &[added.node]);
                place.insert(added);
            }
        }
        texts
    }
}

fn is_for_screen_readers(node: &Node) -> bool {
    let size = node.unrounded_layout().size;
    let size = kurbo::Size::new(size.width.into(), size.height.into());
    let style = node.primary_styles();
    style.is_some_and(|style| is_clipped_away(&style, size))
}

/// What to show instead of a picture, if that is known to be missing.
fn description(image: &Node) -> Option<String> {
    let problem = image.element_data()?.image_problem.as_deref()?;
    // Nobody misses the pictures of ads, or those that the page itself calls decoration.
    let is_extra = is_dot(image) || attr(image, "aria-hidden") == Some("true");
    if problem == BLOCKED || is_extra {
        return None;
    }
    let words = attr(image, "alt")?.split_whitespace().collect::<Vec<_>>();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The kinds of controls that have to be written differently, and the text that controls need.
fn control_labels(
    doc: &BaseDocument,
    controls: &[NodeId],
    fixes: &Fixes,
) -> (Vec<(NodeId, String)>, HashMap<NodeId, String>) {
    const FIELD_WIDTH: usize = 20;
    const FILE_WIDTH: usize = 24;
    const WIDEST_MENU: usize = 40;
    // Blitz makes room for these itself, but only if they are in lower case.
    const KNOWN_FIELDS: [&str; 7] = [
        "text", "password", "email", "number", "search", "tel", "url",
    ];
    let space = |cells| "\u{a0}".repeat(cells);
    let (mut kinds, mut labels) = (Vec::new(), HashMap::new());
    for node in nodes(doc, controls) {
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
            Control::File => space(FILE_WIDTH),
            Control::Submit | Control::Reset if tag(node) == "input" => {
                let has_label = node.children.iter().any(|id| !fixes.is_added(*id));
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
        labels.insert(node.id, label);
    }
    (kinds, labels)
}

/// Makes text fields as wide as the page says in characters, unless its styles set a width. Blitz
/// only looks at the styles.
fn size_fields(doc: &mut BaseDocument, controls: &[NodeId]) {
    const DEFAULT: usize = 20;
    let mut widths = Vec::new();
    for node in nodes(doc, controls) {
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
fn reserve_image_space(doc: &mut BaseDocument, images: &[NodeId]) {
    let mut shapes = Vec::new();
    for node in nodes(doc, images) {
        let size = |name: &str| {
            let value = node.element_data()?.size_attr(name.into())?;
            let value = value.trim().parse::<f64>().ok();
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

/// The tables that are too narrow. Blitz keeps the width the page asked for, so the content would
/// spill over whatever is beside the table.
fn narrow_tables(doc: &BaseDocument, tables: &[NodeId]) -> Vec<Narrow> {
    nodes(doc, tables)
        .filter_map(|table| {
            let width = table.unrounded_layout().size.width;
            narrow(table, width, needed_width(doc, table) - width)
        })
        .collect()
}

fn narrow(node: &Node, width: f32, missing: f32) -> Option<Narrow> {
    // Less than this covers nothing.
    const TOLERANCE: f32 = 0.5;
    let is_narrow = missing > TOLERANCE && attr(node, SPILLING).is_none();
    is_narrow.then_some(Narrow {
        node: node.id,
        width,
        missing,
    })
}

/// The cells with a width that is too small for what is in their column. For a page such a width is
/// only the least, but Blitz takes it as the final one, so a long word or a picture would cover the
/// next column.
fn narrow_columns(doc: &BaseDocument, tables: &[NodeId]) -> Vec<Narrow> {
    let mut columns = Vec::new();
    for table in nodes(doc, tables) {
        let keeps_widths = table.primary_styles().is_none_or(|style| {
            style.clone_table_layout() == TableLayout::Fixed
                && !style.get_position().width.is_auto()
        });
        if keeps_widths {
            continue;
        }
        let cells = table.layout_children.borrow();
        let cells = cells.iter().flatten().filter_map(|id| doc.get_node(*id));
        let cells: Vec<_> = cells.filter(|node| !is_caption(node)).collect();
        let cells = || cells.iter().copied();
        let place = |cell: &Node| cell.unrounded_layout().location;
        let is_wide = |cell: &Node| attr(cell, "colspan").is_some_and(|span| span.trim() != "1");
        let top = cells().next().map(|cell| place(cell).y);
        for cell in cells() {
            let Some(inset) = set_width_inset(cell) else {
                continue;
            };
            let mut needed = needed_width(doc, cell);
            // The cells in the first row set the width of the whole column.
            if Some(place(cell).y) == top {
                needed = cells()
                    .filter(|other| place(other).x == place(cell).x && !is_wide(other))
                    .map(|other| needed_width(doc, other))
                    .fold(needed, f32::max);
            }
            let width = cell.unrounded_layout().size.width;
            columns.extend(narrow(cell, width - inset, needed - width));
        }
    }
    columns
}

fn is_caption(node: &Node) -> bool {
    node.primary_styles()
        .is_some_and(|style| style.clone_display().outside() == DisplayOutside::TableCaption)
}

/// How much wider a cell is than the length that the page set as its width, if it did.
fn set_width_inset(cell: &Node) -> Option<f32> {
    let style = cell.primary_styles()?;
    let position = style.get_position();
    let Size::LengthPercentage(width) = &position.width else {
        return None;
    };
    width.0.to_length()?;
    Some(match position.box_sizing {
        BoxSizing::BorderBox => 0.0,
        BoxSizing::ContentBox => horizontal_inset(cell),
    })
}

/// How much of a node's width is not for its content.
fn horizontal_inset(node: &Node) -> f32 {
    let layout = node.unrounded_layout();
    let inset = layout.padding + layout.border;
    inset.left + inset.right
}

/// The width that a box needs for what is in it, with the lines of text as they are now. What a page
/// places freely does not count, because it can be anywhere.
fn needed_width(doc: &BaseDocument, node: &Node) -> f32 {
    let layout = node.unrounded_layout();
    let inset = layout.padding + layout.border;
    let text = node
        .element_data()
        .and_then(|element| element.inline_layout_data.as_deref())
        .filter(|_| node.flags.is_inline_root());
    let end = if let Some(text) = text {
        inset.left + text.layout.width()
    } else {
        let children = node.layout_children.borrow();
        let children = children.iter().flatten().filter_map(|id| doc.get_node(*id));
        let end = |child: &Node| {
            let layout = child.unrounded_layout();
            let width = layout.size.width.max(needed_width(doc, child));
            layout.location.x + width + layout.margin.right.min(0.0)
        };
        children
            .filter(|child| !is_out_of_flow(child))
            .map(end)
            .fold(0.0, f32::max)
    };
    let hides_rest = node
        .primary_styles()
        .is_some_and(|style| style.get_box().overflow_x != Overflow::Visible);
    if hides_rest { 0.0 } else { end + inset.right }
}

pub fn is_out_of_flow(node: &Node) -> bool {
    node.primary_styles()
        .is_some_and(|style| style.get_box().position.is_absolutely_positioned())
}

/// Marks names that a page has turned sideways to put them next to the rows of a table. The page
/// leaves no room for their width, so they would cover what is there.
fn stand_up_sideways_names(doc: &mut BaseDocument, cells: &[NodeId]) {
    let is_sideways = |node: &Node| {
        node.transform().as_deref().is_some_and(|transform| {
            let [across, along, ..] = transform.as_coeffs();
            along.abs() > across.abs()
        })
    };
    let names: Vec<_> = nodes(doc, cells)
        .flat_map(|cell| cell.children.iter().filter_map(|id| doc.get_node(*id)))
        .filter(|node| is_out_of_flow(node) && is_sideways(node))
        .map(|node| node.id)
        .collect();
    for name in names {
        mark(doc, name, UPRIGHT);
    }
}
