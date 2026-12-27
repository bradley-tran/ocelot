//! Formulas that a page has as TeX in its text, such as `$\frac{a}{b}$`. A script would draw them, so without
//! scripts people would see the TeX.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::ops::Range;

use blitz_dom::node::Attribute;
use blitz_dom::{BaseDocument, DocumentMutator, LocalName, Node, NodeData, NodeId, QualName, ns};

use super::commands::{braced, command, end};
use super::library::{Library, Marks};
use super::{Rows, tex};
use crate::dom::{attr, inside, tag};

/// Marks a formula that is written out already. It only has text in it, so it is not what others expect.
pub const WRITTEN: &str = "ocelot-written";

/// Whether the scripts of a page draw the formulas in its text, if they run. They need the TeX for that.
pub fn are_drawn(doc: &BaseDocument) -> bool {
    // MathJax has these since version 3. Older ones often need more than ten seconds. They can only look for
    // formulas in the text themselves, so nothing is wrong if they find fewer.
    const NEWER: [&str; 8] = [
        "mathjax@3",
        "mathjax@4",
        "tex-chtml",
        "tex-svg",
        "tex-mml-chtml",
        "tex-mml-svg",
        "katex",
        "KaTeX",
    ];
    let (addresses, texts) = library_parts(doc);
    let mut parts = addresses.iter().chain(&texts);
    parts.any(|part| NEWER.iter().any(|name| part.contains(name)))
}

/// The addresses and the texts of scripts that have to do with a library for formulas.
fn library_parts(doc: &BaseDocument) -> (Vec<String>, Vec<String>) {
    let (mut addresses, mut texts) = (Vec::new(), Vec::new());
    for node in inside(doc, doc.root_node().id) {
        let address = match tag(node) {
            "script" => attr(node, "src"),
            "link" => attr(node, "href"),
            _ => continue,
        };
        addresses.extend(
            address
                .filter(|address| names_library(address))
                .map(str::to_owned),
        );
        // Some start the library as soon as it is there.
        let onload = attr(node, "onload").map(str::to_owned);
        let parts = [Some(node.text_content()), onload];
        texts.extend(
            parts
                .into_iter()
                .flatten()
                .filter(|text| names_library(text)),
        );
    }
    (addresses, texts)
}

/// Writes the formulas in a page's text as the others. This is for a page that has just been read and whose
/// scripts do not draw them. What is not known stays as it is.
pub fn write_in_text(doc: &mut BaseDocument) {
    let mut places = Vec::new();
    collect(doc, &mut places);
    if places.is_empty() {
        return;
    }
    let (addresses, scripts) = library_parts(doc);
    let has_library = !addresses.is_empty() || !scripts.is_empty();
    let mut writer = Writer {
        library: Library::new(scripts.iter().map(String::as_str)),
        has_library,
        numbers: if has_library {
            numbers(&places)
        } else {
            HashMap::new()
        },
        wasted: 0,
    };
    // One that is certain says that the page has them.
    writer.has_library = has_library
        || places.iter().any(|place| match place {
            Place::Text { pieces, .. } => !writer.find(&whole(pieces), false).is_empty(),
            _ => false,
        });
    for place in places {
        match place {
            Place::Text { pieces, is_known } => writer.write_text(doc, &pieces, is_known),
            Place::All {
                text,
                tex,
                is_apart,
            } => {
                if let Some(formula) = writer.written(&tex) {
                    let part = Part::formula(formula, is_apart);
                    put(doc, text, vec![part]);
                }
            }
            Place::Script {
                script,
                preview,
                tex,
                is_apart,
            } => writer.write_script(doc, script, preview, &tex, is_apart),
        }
    }
}

/// The equations that a text names, by their names in the TeX.
fn numbers(places: &[Place]) -> HashMap<String, Number> {
    let (mut named, mut labels) = (Vec::new(), Vec::new());
    for place in places {
        let text = match place {
            Place::Text { pieces, .. } => whole(pieces),
            Place::All { tex, .. } | Place::Script { tex, .. } => tex.clone(),
        };
        let mut rest = &*text;
        // The number before a name, if there is no command between them.
        let mut number = None;
        while let Some(next) = rest.find('\\')
            && let Some((name, after)) = command(&rest[next..])
        {
            rest = after;
            let before = number.take();
            let Some((input, after)) = braced(after) else {
                continue;
            };
            match name {
                "ref" | "eqref" => named.push(input.to_owned()),
                "tag" => number = Some(input.to_owned()),
                "label" => {
                    let tag = after.trim_start().strip_prefix("\\tag");
                    let tag = tag.and_then(braced).map(|(tag, _)| tag.to_owned());
                    labels.push((input.to_owned(), before.or(tag)));
                }
                _ => continue,
            }
            rest = after;
        }
    }
    let labels = labels
        .into_iter()
        .filter(|(label, _)| named.contains(label));
    let numbers = labels.map(|(label, number)| (label, number.map_or(Number::Name, Number::Own)));
    numbers.collect()
}

/// Whether a text names one of the libraries that draw formulas.
fn names_library(text: &str) -> bool {
    let names = [
        "MathJax",
        "mathjax",
        "Mathjax",
        "KaTeX",
        "katex",
        "renderMathInElement",
    ];
    names.iter().any(|name| text.contains(name))
}

/// Where there can be formulas.
enum Place {
    /// Text without elements in it, apart from line breaks.
    Text {
        pieces: Vec<Piece>,
        /// Whether the elements around it say that it has a formula.
        is_known: bool,
    },
    /// A text that is a formula as a whole.
    All {
        text: NodeId,
        tex: String,
        is_apart: bool,
    },
    /// A script that is no program but a formula.
    Script {
        script: NodeId,
        /// What the page shows until the formula is there.
        preview: Option<NodeId>,
        tex: String,
        is_apart: bool,
    },
}

struct Piece {
    node: NodeId,
    /// Nothing for a line break.
    text: Option<String>,
}

impl Piece {
    fn text(&self) -> &str {
        self.text.as_deref().unwrap_or("\n")
    }
}

fn whole(pieces: &[Piece]) -> String {
    pieces.iter().map(Piece::text).collect()
}

fn collect(doc: &BaseDocument, places: &mut Vec<Place>) {
    /// What the elements around a text say about it.
    #[derive(Clone, Copy, Default)]
    struct Around {
        is_known: bool,
        is_left_alone: bool,
        is_code: bool,
    }
    let mut open = vec![(doc.root_node().id, Around::default())];
    while let Some((id, around)) = open.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        let mut around = around;
        let classes: Vec<_> = attr(node, "class")
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        let has = |name: &str| classes.contains(&name);
        let children = || node.children.iter().filter_map(|id| doc.get_node(*id));
        let is_formula = has("language-math") || has("math") && (has("inline") || has("display"));
        if is_formula || tag(node) == "var" {
            // Some pages say it like this, and have nothing around the formula.
            let has_marks = |text: &str| {
                let marks = ["$", "\\(", "\\["];
                marks.iter().any(|open| text.trim_start().starts_with(open))
            };
            // This can also be a name in an explanation.
            let is_tex = |text: &str| {
                has_commands(text) || ["_{", "^{"].iter().any(|sign| text.contains(sign))
            };
            let parts: Vec<_> = children().collect();
            if let [part] = parts[..]
                && let NodeData::Text(text) = &part.data
                && !has_marks(&text.content)
                && (is_formula || is_tex(&text.content))
            {
                places.push(Place::All {
                    text: part.id,
                    tex: text.content.clone(),
                    is_apart: has("display"),
                });
                continue;
            }
        }
        match tag(node) {
            "script" => {
                let kind = attr(node, "type").unwrap_or_default();
                if kind.starts_with("math/tex") {
                    places.push(Place::Script {
                        script: id,
                        preview: preview(doc, node),
                        tex: node.text_content(),
                        is_apart: kind.contains("mode=display"),
                    });
                }
                continue;
            }
            "style" | "textarea" | "select" | "option" | "math" | "svg" | "mjx-container"
            | "template" => continue,
            "pre" | "code" => around.is_code = true,
            "math-renderer" => around.is_known = true,
            _ => {}
        }
        // Both libraries' own names, and those of programs that write pages for them.
        if has("tex2jax_ignore") || has("mathjax_ignore") {
            around.is_left_alone = true;
        }
        if has("math") || has("arithmatex") {
            around.is_known = true;
        }
        if around.is_known || has("tex2jax_process") || has("mathjax_process") {
            around.is_left_alone = false;
        }
        let mut pieces = Vec::new();
        let mut add = |pieces: Vec<Piece>| {
            let has_signs = |piece: &Piece| piece.text().contains(['$', '\\']);
            if !around.is_left_alone && !around.is_code && pieces.iter().any(has_signs) {
                places.push(Place::Text {
                    pieces,
                    is_known: around.is_known,
                });
            }
        };
        for child in children() {
            let text = match &child.data {
                NodeData::Text(text) => Some(text.content.clone()),
                NodeData::Comment { .. } => continue,
                _ if tag(child) == "wbr" => continue,
                _ if tag(child) == "br" => None,
                _ => {
                    add(std::mem::take(&mut pieces));
                    continue;
                }
            };
            pieces.push(Piece {
                node: child.id,
                text,
            });
        }
        add(pieces);
        open.extend(node.children.iter().rev().map(|id| (*id, around)));
    }
}

/// The mark that a text starts with, if nothing else comes right after it.
fn mark(text: &str) -> Option<char> {
    let mut signs = text.chars();
    let mark = signs.next().filter(|c| ".,;:".contains(*c))?;
    signs.next().is_none_or(char::is_whitespace).then_some(mark)
}

/// The element before a formula that MathJax would empty.
fn preview(doc: &BaseDocument, script: &Node) -> Option<NodeId> {
    let siblings = &doc.get_node(script.parent?)?.children;
    let index = siblings.iter().position(|id| *id == script.id)?;
    let before = siblings[..index].iter().rev();
    let mut before = before.filter_map(|id| doc.get_node(*id));
    let before = before.find(
        |node| !matches!(&node.data, NodeData::Text(text) if text.content.trim().is_empty()),
    )?;
    let classes = attr(before, "class").unwrap_or_default();
    classes.contains("MathJax_Preview").then_some(before.id)
}

/// What a text becomes.
enum Part {
    Text(String),
    /// A formula that has lines of its own.
    Lines {
        rows: Rows,
        is_apart: bool,
    },
}

impl Part {
    fn formula(rows: Rows, is_apart: bool) -> Self {
        if is_apart || rows.cells.len() > 1 {
            Self::Lines { rows, is_apart }
        } else {
            Self::Text(rows.text())
        }
    }
}

struct Found {
    place: Range<usize>,
    formula: Rows,
    is_apart: bool,
}

struct Writer {
    library: Library,
    /// Whether there can be formulas that nothing else shows to be one.
    has_library: bool,
    numbers: HashMap<String, Number>,
    /// How much text was read in vain to find the end of a formula.
    wasted: usize,
}

/// What an equation is called that the text names somewhere.
enum Number {
    Own(String),
    /// A script would count the equations. Here, its name in the TeX has to do.
    Name,
}

impl Writer {
    fn written(&mut self, tex: &str) -> Option<Rows> {
        let tex = self.with_numbers(tex, true);
        let tex = self.library.commands.write_out(&tex)?;
        tex::rows(&tex)
    }

    /// Finds the formulas in a text that are known as a whole. Without a library to draw them, only what
    /// cannot be anything else is one.
    fn find(&mut self, text: &str, has_library: bool) -> Vec<Found> {
        let mut found = Vec::new();
        let mut at = 0;
        while let Some(next) = text[at..].find(|c| c == '\\' || self.can_open(c)) {
            at += next;
            let rest = &text[at..];
            let before = text[..at].chars().next_back();
            let Some((length, inner, is_apart)) = self.formula(rest, before, has_library) else {
                let mut signs = rest.chars();
                if signs.next() == Some('\\') {
                    // What comes after it is only a sign, such as in `\$`.
                    signs.next();
                }
                at = text.len() - signs.as_str().len();
                continue;
            };
            let mut end = at + length;
            if let Some(mut formula) = self.written(inner) {
                // The mark after equations within a sentence would have a line of its own.
                if !is_apart
                    && let Some(mark) = mark(&text[end..])
                    && let Some(cell) = formula.cells.last_mut().and_then(|row| row.last_mut())
                {
                    cell.push(mark);
                    end += mark.len_utf8();
                }
                found.push(Found {
                    place: at..end,
                    formula,
                    is_apart,
                });
            }
            at = end;
        }
        found
    }

    /// Puts in the numbers of equations, at the equation itself and where a text names it.
    fn with_numbers(&self, text: &str, is_formula: bool) -> String {
        let mut done = String::new();
        let mut rest = text;
        while !self.numbers.is_empty()
            && let Some(next) = rest.find('\\')
            && let Some((name, after)) = command(&rest[next..])
        {
            let input = braced(after).and_then(|(label, after)| {
                let (label, number) = self.numbers.get_key_value(label)?;
                let shown = match number {
                    Number::Own(number) => number,
                    Number::Name => label,
                };
                let shown = match (name, number) {
                    ("ref", _) => shown.clone(),
                    ("eqref", _) => format!("({shown})"),
                    ("label", Number::Name) if is_formula => {
                        return Some((format!("\\tag{{{shown}}}"), after));
                    }
                    _ => return None,
                };
                Some(match is_formula {
                    true => (format!("\\text{{{shown}}}"), after),
                    false => (shown, after),
                })
            });
            let command = &rest[next..rest.len() - after.len()];
            let (shown, after) = input.unwrap_or_else(|| (command.to_owned(), after));
            done.push_str(&rest[..next]);
            done.push_str(&shown);
            rest = after;
        }
        done + rest
    }

    fn can_open(&self, sign: char) -> bool {
        let mut marks = self.library.marks.iter();
        marks.any(|marks| marks.open.starts_with(sign))
    }

    /// The formula that a text starts with: how long it is with its marks, its TeX, and whether it gets a line
    /// of its own.
    fn formula<'a>(
        &mut self,
        text: &'a str,
        before: Option<char>,
        has_library: bool,
    ) -> Option<(usize, &'a str, bool)> {
        // Longer ones are a mistake.
        const LONGEST: usize = 20_000;
        // This takes a fraction of a second. No page with formulas has so many without an end.
        const MOST_WASTED: usize = 100_000_000;
        if self.wasted > MOST_WASTED {
            return None;
        }
        let text = &text[..text.floor_char_boundary(LONGEST)];
        if let Some(rest) = text.strip_prefix("\\begin{") {
            let (name, _) = rest.split_once('}')?;
            let end = format!("\\end{{{name}}}");
            let Some(length) = text.find(&end).map(|start| start + end.len()) else {
                self.wasted += text.len();
                return None;
            };
            let inner = &text[..length];
            return Some((length, inner, true));
        }
        let mut marks = self.library.marks.iter();
        let marks = marks.find(|marks| text.starts_with(&marks.open))?;
        let rest = &text[marks.open.len()..];
        let Some(end) = end(rest, &marks.close) else {
            self.wasted += rest.len();
            return None;
        };
        let inner = &rest[..end];
        let length = marks.open.len() + inner.len() + marks.close.len();
        let after = text[length..].chars().next();
        let is_formula = !inner.trim().is_empty()
            && (has_library || marks.is_named || has_commands(inner))
            && (marks.open != "$" || is_between_dollars(marks, before, inner, after));
        is_formula.then_some((length, inner, marks.is_apart))
    }

    fn write_text(&mut self, doc: &mut BaseDocument, pieces: &[Piece], is_known: bool) {
        let text = whole(pieces);
        let found = self.find(&text, self.has_library || is_known);
        let has_escapes = self.library.marks.iter().any(|marks| {
            // Pages with these around their formulas have to write it like this for an amount of money.
            marks.open == "$" && marks.is_named
        });
        let plain = |text: &str| {
            let text = self.with_numbers(text, false);
            match has_escapes {
                true => text.replace("\\$", "$"),
                false => text,
            }
        };
        let mut found = found.into_iter().peekable();
        let mut start = 0;
        // Where the text goes on that is not part of a formula.
        let mut at = 0;
        for piece in pieces {
            let end = start + piece.text().len();
            let mut parts = Vec::new();
            while let Some(formula) = found.next_if(|formula| formula.place.start < end) {
                parts.push(Part::Text(plain(&text[at.max(start)..formula.place.start])));
                parts.push(Part::formula(formula.formula, formula.is_apart));
                at = formula.place.end;
            }
            if piece.text.is_none() {
                if at >= end {
                    doc.mutate().remove_and_drop_node(piece.node);
                }
            } else {
                parts.push(Part::Text(plain(&text[at.clamp(start, end)..end])));
                put(doc, piece.node, parts);
            }
            start = end;
        }
    }

    fn write_script(
        &mut self,
        doc: &mut BaseDocument,
        script: NodeId,
        preview: Option<NodeId>,
        tex: &str,
        is_apart: bool,
    ) {
        // Programs that read the page as XML need this. It has a line with a comment as its other half.
        let tex = tex.trim();
        let tex = tex.strip_suffix("%]]>").unwrap_or(tex).trim();
        let formula = self.written(tex);
        if let Some(preview) = preview {
            let node = doc.get_node(preview);
            let is_shown = node.is_some_and(|node| !node.text_content().trim().is_empty());
            if formula.is_none() && is_shown {
                return;
            }
            doc.mutate().remove_and_drop_all_children(preview);
        }
        let part = Part::formula(formula.unwrap_or_else(|| Rows::from(tex)), is_apart);
        let node = create(doc, part);
        doc.mutate().insert_nodes_after(script, &[node]);
    }
}

/// The names of the commands in a formula.
fn commands(tex: &str) -> impl Iterator<Item = &str> {
    let mut rest = tex;
    std::iter::from_fn(move || {
        let (name, after) = command(&rest[rest.find('\\')?..])?;
        rest = after;
        Some(name)
    })
}

/// Whether a formula has a command with a name. Other texts can have a backslash and one letter.
fn has_commands(tex: &str) -> bool {
    commands(tex).any(|name| name.len() > 1)
}

/// Whether there is a formula between two dollar signs, and not text between two amounts of money.
fn is_between_dollars(
    marks: &Marks,
    before: Option<char>,
    inner: &str,
    after: Option<char>,
) -> bool {
    let is_tex = has_commands(inner);
    if !is_tex && has_words(inner) || commands(inner).any(|name| matches!(name, "(" | "[")) {
        return false;
    }
    if marks.is_named {
        return true;
    }
    let has_values = inner.contains(char::is_alphanumeric);
    // As in `CO$_2$` and `2$\times$3`.
    let fits_before = !before.is_some_and(char::is_alphanumeric)
        || inner.starts_with(['\\', '_', '^', '{'])
        || !has_values;
    let fits_after = match after {
        // As in `$\sim$5`.
        Some(c) if c.is_numeric() => is_tex || !has_values,
        // As in `$n$th`.
        Some(c) if c.is_alphabetic() => inner.ends_with(|c: char| c.is_alphanumeric() || c == '}'),
        _ => true,
    };
    fits_before
        && fits_after
        && (is_tex || !inner.starts_with(char::is_whitespace))
        && !inner.ends_with(char::is_whitespace)
}

/// Whether a text has a word right beside another one or a number. In a formula there would be a sign between
/// them.
fn has_words(text: &str) -> bool {
    let parts: Vec<_> = text.split_whitespace().collect();
    let is_word =
        |part: &str| part.chars().nth(1).is_some() && part.chars().all(char::is_alphabetic);
    let is_value = |c: char| c.is_alphanumeric() || matches!(c, '€' | '£' | '¥' | '%');
    parts.windows(2).any(|pair| {
        is_word(pair[0]) && pair[1].starts_with(is_value)
            || is_word(pair[1]) && pair[0].ends_with(is_value)
    })
}

/// Puts these where a text was.
fn put(doc: &mut BaseDocument, text: NodeId, parts: Vec<Part>) {
    let mut joined: Vec<Part> = Vec::new();
    for part in parts {
        match (joined.last_mut(), part) {
            (Some(Part::Text(before)), Part::Text(text)) => before.push_str(&text),
            (_, part) => joined.push(part),
        }
    }
    let mut joined = joined.into_iter().peekable();
    let first = match joined.next_if(|part| matches!(part, Part::Text(_))) {
        Some(Part::Text(text)) => text,
        _ => String::new(),
    };
    doc.mutate().set_node_text(text, &first);
    let others: Vec<_> = joined.map(|part| create(doc, part)).collect();
    if !others.is_empty() {
        doc.mutate().insert_nodes_after(text, &others);
    }
}

fn create(doc: &mut BaseDocument, part: Part) -> NodeId {
    let mut doc = doc.mutate();
    let (rows, is_apart) = match part {
        Part::Text(text) => return doc.create_text_node(&text),
        Part::Lines { rows, is_apart } => (rows, is_apart),
    };
    let inner = if rows.cells.len() > 1 {
        let table = element(&mut doc, "mtable", &[]);
        for texts in &rows.cells {
            let row = element(&mut doc, "mtr", &[]);
            for (column, text) in texts.iter().enumerate() {
                let side = ("columnalign", rows.side(column).name());
                let cell = element(&mut doc, "mtd", &[side]);
                let text = doc.create_text_node(text);
                doc.append_children(cell, &[text]);
                doc.append_children(row, &[cell]);
            }
            doc.append_children(table, &[row]);
        }
        table
    } else {
        doc.create_text_node(&rows.text())
    };
    let manner = [(WRITTEN, ""), ("display", "block")];
    let count = 1 + usize::from(is_apart);
    let math = element(&mut doc, "math", &manner[..count]);
    doc.append_children(math, &[inner]);
    math
}

fn element(doc: &mut DocumentMutator, name: &str, attributes: &[(&str, &str)]) -> NodeId {
    let name = QualName::new(None, ns!(mathml), LocalName::from(name));
    let attributes = attributes.iter().map(|(name, value)| Attribute {
        name: QualName::new(None, ns!(), LocalName::from(*name)),
        value: (*value).into(),
    });
    doc.create_element(name, attributes.collect())
}
