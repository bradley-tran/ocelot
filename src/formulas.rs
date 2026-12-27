//! Writes formulas in a line of text, the way people do in mails, such as `(a + b)/2` or `x^2`.
//!
//! Pages have them as MathML or as pictures. Fractions, powers and roots cannot be drawn with the letters of
//! a terminal, and without them the text would say something else: ½ would be 12.

mod commands;
mod drafts;
mod in_text;
mod library;
#[cfg(test)]
mod tests;
mod tex;

use blitz_dom::{BaseDocument, Node, NodeData, NodeId};

use crate::dom::{attr, tag};
pub use drafts::{Drafts, WRITTEN};
pub use in_text::{TextWriter, draft_in_text, write_in_text};

/// How much holds a part of a formula together. What comes later needs parentheses earlier.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Bond {
    Single,
    /// A number or letter with a sign.
    Signed,
    /// Something with an index or a power.
    Script,
    Product,
    Sum,
}

/// What a part of a formula is to the parts beside it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Operand,
    Number,
    Fraction,
    /// The name of a function.
    Word,
    /// Words between formulas.
    Text,
    Space,
    /// Works on what follows, such as a sum.
    Large,
    Relation,
    /// Joins what is before and after it, such as a plus.
    Joint,
    /// The same, but binds more and has no space around it.
    Slash,
    Comma,
    Open,
    /// Also marks that follow something, such as `!`.
    Close,
    /// Looks the same at both ends.
    Fence,
}

/// The text of a space that is wide enough to keep two formulas apart.
const GAP: &str = " \u{a0} ";

/// Where a column has its text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Center,
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Center => "center",
        }
    }
}

/// Formulas below each other. They can have columns, for example to line up at the equals sign.
pub struct Rows {
    pub cells: Vec<Vec<String>>,
    /// The sides of the columns. After the last one, they start again.
    sides: Vec<Side>,
}

impl Rows {
    /// The text without columns, with a line for each row.
    pub fn text(&self) -> String {
        lines(&self.cells, " ").join("\n")
    }

    pub fn side(&self, column: usize) -> Side {
        let sides = self.sides.iter().cycle();
        sides.copied().nth(column).unwrap_or(Side::Center)
    }
}

impl From<&str> for Rows {
    fn from(text: &str) -> Self {
        Self {
            cells: vec![vec![text.to_owned()]],
            sides: Vec::new(),
        }
    }
}

/// The columns that have a text in any row.
fn shown_columns(rows: &[Vec<String>]) -> Vec<usize> {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let is_shown = |column: &usize| {
        let mut cells = rows.iter().filter_map(|row| row.get(*column));
        cells.any(|cell| !cell.is_empty())
    };
    (0..count).filter(is_shown).collect()
}

/// Puts the cells of each row into one text.
fn lines(rows: &[Vec<String>], gap: &str) -> Vec<String> {
    let line = |row: &Vec<String>| {
        let cells = row.iter().map(String::as_str);
        let cells: Vec<_> = cells.filter(|cell| !cell.is_empty()).collect();
        cells.join(gap)
    };
    rows.iter().map(line).collect()
}

struct Term {
    text: String,
    bond: Bond,
    kind: Kind,
}

impl Term {
    fn new(text: impl Into<String>, bond: Bond, kind: Kind) -> Self {
        let text = text.into();
        Self { text, bond, kind }
    }

    /// The text, in parentheses if more holds it together than this.
    fn within(&self, most: Bond) -> String {
        if self.bond <= most {
            self.text.clone()
        } else {
            format!("({})", self.text)
        }
    }
}

/// The text for a `math` element.
pub fn written(doc: &BaseDocument, math: &Node) -> String {
    let writer = Writer { doc };
    match writer.only_table(math) {
        Some((_, table)) => lines(&writer.rows(table, false), " ").join("\n"),
        None => writer.group(math, false).text,
    }
}

/// A formula with rows that line up. The page's own elements are its table.
pub struct Aligned {
    /// The formula, and the elements in it that only hold the table.
    pub around: Vec<NodeId>,
    pub table: NodeId,
    pub cells: Vec<Cell>,
}

pub struct Cell {
    pub node: NodeId,
    /// Nothing if the cell has its text already.
    pub text: Option<String>,
    /// Words that say how it is set, for the styles in `page.rs`.
    pub manner: String,
}

impl Cell {
    /// One that is not shown.
    fn gone(node: &Node) -> Self {
        Self {
            node: node.id,
            text: None,
            manner: "gone".to_owned(),
        }
    }
}

/// The table for a `math` element that has equations below each other.
pub fn aligned(doc: &BaseDocument, math: &Node) -> Option<Aligned> {
    let writer = Writer { doc };
    let (around, table) = writer.only_table(math)?;
    let texts = writer.rows(table, false);
    let columns = shown_columns(&texts);
    // Older versions of KaTeX say nothing about sides.
    let tex_sides = writer.annotated(math).and_then(|tex| tex::sides(&tex));
    let tex_sides = Rows {
        cells: Vec::new(),
        sides: tex_sides.unwrap_or_default(),
    };
    if texts.len() < 2 || columns.len() < 2 {
        return None;
    }
    let mut cells = Vec::new();
    for row in writer.parts(table) {
        let parts = writer.parts(row);
        let (numbers, parts) = parts.split_at(numbers_in(row).min(parts.len()));
        cells.extend(numbers.iter().map(|number| Cell::gone(number)));
        let side = |column: usize| match parts.get(column) {
            Some(cell) => writer
                .side(table, row, cell, column)
                .unwrap_or_else(|| tex_sides.side(column)),
            None => Side::Center,
        };
        for (column, cell) in parts.iter().enumerate() {
            let Some(place) = columns.iter().position(|it| *it == column) else {
                cells.push(Cell::gone(cell));
                continue;
            };
            let before = place.checked_sub(1).map(|before| side(columns[before]));
            let gap = match (before, side(column)) {
                (None, _) => "",
                // This is one equation.
                (Some(Side::Right), Side::Left | Side::Center) => " near",
                (Some(Side::Center), Side::Left) => " near",
                _ => " far",
            };
            let last = if place + 1 == columns.len() {
                " last"
            } else {
                ""
            };
            cells.push(Cell {
                node: cell.id,
                text: (!writer.parts(cell).is_empty()).then(|| writer.cell(cell, false)),
                manner: format!("{}{gap}{last}", side(column).name()),
            });
        }
    }
    Some(Aligned {
        around,
        table: table.id,
        cells,
    })
}

/// How many cells of a row have the number of the equation and nothing of it.
fn numbers_in(row: &Node) -> usize {
    usize::from(tag(row) == "mlabeledtr")
}

/// The formula that MathJax has drawn in an element, if it says so and has not added it as a `math` element.
pub fn drawn(doc: &BaseDocument, container: &Node) -> Option<String> {
    let parts = container.children.iter().filter_map(|id| doc.get_node(*id));
    let mut formula = None;
    for part in parts {
        if tag(part) == "mjx-assistive-mml" {
            return None;
        }
        formula = formula.or(attr(part, "data-latex"));
    }
    let formula = bare(formula?);
    (!formula.is_empty()).then(|| readable(formula))
}

/// The formula of a preview that the second version of MathJax draws until it is done, which can take ten
/// seconds. The TeX is in a script after it.
pub fn previewed(doc: &BaseDocument, preview: &Node) -> Option<String> {
    let nodes =
        |ids: &[NodeId]| -> Vec<_> { ids.iter().filter_map(|id| doc.get_node(*id)).collect() };
    let class = |node| attr(node, "class").unwrap_or_default();
    if class(preview) != "MathJax_Preview" {
        return None;
    }
    let inner = nodes(&preview.children);
    inner
        .iter()
        .find(|node| class(node).starts_with("MJXp-math"))?;
    let siblings = nodes(&doc.get_node(preview.parent?)?.children);
    let mut after = siblings.iter().skip_while(|node| node.id != preview.id);
    let script = after.find(|node| tag(node) == "script")?;
    attr(script, "type")?
        .starts_with("math/tex")
        .then(|| readable(bare(&script.text_content())))
}

/// The formula that a picture shows, if it is one and the page says which.
pub fn pictured(image: &Node) -> Option<String> {
    let formula = attr(image, "alt")?.trim();
    let is_tex = formula.starts_with('$') && formula.ends_with('$');
    let is_known = || {
        let names = attr(image, "class").unwrap_or_default();
        let mut names = names.split(|c: char| !c.is_ascii_alphabetic());
        names.any(|name| {
            let name = name.to_ascii_lowercase();
            let ends = ["latex", "formula", "equation"];
            matches!(&*name, "tex" | "math") || ends.iter().any(|end| name.ends_with(end))
        })
    };
    // Nothing else has such commands.
    let has_commands = || {
        let is_name = |text: &str| text.starts_with(|c: char| c.is_ascii_alphabetic());
        formula.split('\\').skip(1).any(is_name) && tex::written(formula).is_some()
    };
    let formula = (is_tex || is_known() || has_commands()).then(|| bare(formula))?;
    (!formula.is_empty()).then(|| readable(formula))
}

/// Writes TeX as the other formulas, if all of it is known. Some pages write formulas in another way, also
/// with braces, and these stay as they are.
fn readable(formula: &str) -> String {
    let has_scripts = formula.contains("_{") || formula.contains("^{");
    let is_tex = formula.contains('\\') || has_scripts && !has_words(formula);
    let text = is_tex.then(|| tex::written(formula)).flatten();
    match text {
        // Unlike a line feed, this also starts a line where spaces are not kept.
        Some(text) if !text.is_empty() => text.replace('\n', "\u{2028}"),
        _ => formula.to_owned(),
    }
}

/// Whether a text has words with a space between them. In TeX these would be letters without spaces.
fn has_words(text: &str) -> bool {
    let mut words = text.split(' ').peekable();
    while let Some(word) = words.next() {
        let is_word = word.chars().count() > 1 && word.chars().all(char::is_alphabetic);
        let is_followed = words
            .peek()
            .is_some_and(|next| next.starts_with(char::is_alphabetic));
        if is_word && is_followed {
            return true;
        }
    }
    false
}

/// Leaves out what only says how to set a formula.
fn bare(mut formula: &str) -> &str {
    loop {
        let before = formula;
        formula = formula.trim();
        for style in ["\\displaystyle", "\\textstyle"] {
            let rest = formula.strip_prefix(style);
            formula = rest
                .filter(|rest| !rest.starts_with(char::is_alphabetic))
                .unwrap_or(formula);
        }
        for (start, end) in [("$", "$"), ("\\(", "\\)"), ("\\[", "\\]")] {
            let inner = formula.strip_prefix(start);
            formula = inner
                .and_then(|inner| inner.strip_suffix(end))
                .unwrap_or(formula);
        }
        if let Some(inner) = formula.strip_prefix('{')
            && let Some(inner) = inner.strip_suffix('}')
            && is_balanced(inner)
        {
            formula = inner;
        }
        if formula == before {
            return formula;
        }
    }
}

/// Whether every brace has its partner.
fn is_balanced(tex: &str) -> bool {
    let mut depth = 0;
    let mut chars = tex.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => _ = chars.next(),
            '{' => depth += 1,
            '}' if depth == 0 => return false,
            '}' => depth -= 1,
            _ => {}
        }
    }
    depth == 0
}

/// Whether an element only holds others together.
fn is_group(node: &Node) -> bool {
    matches!(
        tag(node),
        "math" | "mrow" | "mstyle" | "mpadded" | "menclose" | "merror" | "semantics" | "maction"
    )
}

struct Writer<'a> {
    doc: &'a BaseDocument,
}

impl<'a> Writer<'a> {
    /// The elements in another one that belong to the formula.
    fn parts(&self, node: &'a Node) -> Vec<&'a Node> {
        let children = node.children.iter().filter_map(|id| self.doc.get_node(*id));
        let parts = children.filter(|child| child.element_data().is_some());
        // The others say the same in another way.
        let most = match tag(node) {
            "maction" | "semantics" => 1,
            _ => usize::MAX,
        };
        parts.take(most).collect()
    }

    /// An element as one term. It has no spaces if it is small.
    fn group(&self, node: &'a Node, is_small: bool) -> Term {
        let mut terms = Vec::new();
        self.collect(node, is_small, &mut terms);
        join(terms, is_small)
    }

    /// What something is raised or lowered beside. The parts before it are added to the list.
    fn base(&self, node: &'a Node, is_small: bool, terms: &mut Vec<Term>) -> Term {
        let mut inner = Vec::new();
        self.collect(node, is_small, &mut inner);
        split_base(inner, is_small, terms)
    }

    /// What is in an element, as one term.
    fn inside(&self, node: &'a Node, is_small: bool) -> Term {
        let mut terms = Vec::new();
        for part in self.parts(node) {
            self.collect(part, is_small, &mut terms);
        }
        join(terms, is_small)
    }

    fn collect(&self, node: &'a Node, is_small: bool, terms: &mut Vec<Term>) {
        if is_group(node) {
            for part in self.parts(node) {
                self.collect(part, is_small, terms);
            }
            return;
        }
        let parts = self.parts(node);
        let part = |index: usize, is_small| match parts.get(index) {
            Some(part) => self.group(part, is_small),
            None => Term::new("", Bond::Single, Kind::Operand),
        };
        let term = match (tag(node), parts.len()) {
            ("mi" | "mn" | "mo" | "ms", _) => match token(tag(node), &self.text(node)) {
                Some(term) => term,
                None => return,
            },
            ("mtext", _) => {
                words(&self.text(node), terms);
                return;
            }
            ("mspace", _) => {
                let width = attr(node, "width").unwrap_or_default().trim();
                let ems = width.strip_suffix("em").and_then(|ems| ems.parse().ok());
                match ems.unwrap_or(0.0) {
                    _ if width.starts_with('-') => return,
                    1.0.. => Term::new(GAP, Bond::Sum, Kind::Space),
                    _ => Term::new(" ", Bond::Sum, Kind::Space),
                }
            }
            ("mfrac", 2) => {
                let (over, under) = (part(0, is_small), part(1, is_small));
                let line = attr(node, "linethickness").unwrap_or_default();
                if line.trim().starts_with('0') {
                    one_above_the_other(&over, &under)
                } else {
                    fraction(over, under)
                }
            }
            ("msqrt", _) => root(&self.inside(node, is_small), None),
            ("mroot", 2) => root(&part(0, is_small), Some(&part(1, true))),
            ("msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover", 2..=3) => {
                // Marks such as arrows are above all of it.
                let base = match tag(node) {
                    "msub" | "msup" | "msubsup" => self.base(parts[0], is_small, terms),
                    _ => part(0, is_small),
                };
                let (below, above) = match tag(node) {
                    "msub" | "munder" => (Some(part(1, true)), None),
                    "msup" | "mover" => (None, Some(part(1, true))),
                    _ => (Some(part(1, true)), Some(part(2, true))),
                };
                with_scripts(base, below, above)
            }
            ("mmultiscripts", 1..) => {
                let scripts: Vec<_> = parts[1..].iter().collect();
                let mut sides = scripts.split(|part| tag(part) == "mprescripts");
                let after = sides.next().unwrap_or_default();
                let before = sides.next().unwrap_or_default();
                let add = |mut term: Term, scripts: &[&&'a Node]| {
                    for pair in scripts.chunks(2) {
                        let mut pair = pair.iter().map(|part| self.group(part, true));
                        term = with_scripts(term, pair.next(), pair.next());
                    }
                    term
                };
                if !before.is_empty() {
                    let nothing = Term::new("", Bond::Single, Kind::Operand);
                    terms.push(add(nothing, before));
                }
                add(part(0, is_small), after)
            }
            ("mfenced", _) => {
                let inner = parts.iter().map(|part| self.group(part, is_small).text);
                let inner = inner.collect::<Vec<_>>().join(", ");
                let open = attr(node, "open").unwrap_or("(");
                let close = attr(node, "close").unwrap_or(")");
                Term::new(format!("{open}{inner}{close}"), Bond::Single, Kind::Operand)
            }
            ("mtable", _) => {
                let rows = lines(&self.rows(node, is_small), " ").join("; ");
                Term::new(rows, Bond::Sum, Kind::Operand)
            }
            ("mphantom" | "none" | "mprescripts" | "annotation" | "annotation-xml", _) => return,
            _ => Term::new(self.text(node).trim(), Bond::Sum, Kind::Operand),
        };
        terms.push(term);
    }

    /// The table that is all there is in a formula, and what is around it.
    fn only_table(&self, math: &'a Node) -> Option<(Vec<NodeId>, &'a Node)> {
        let mut around = vec![math.id];
        let mut only = math;
        loop {
            let [part] = self.parts(only)[..] else {
                return None;
            };
            if tag(part) == "mtable" {
                return Some((around, part));
            }
            is_group(part).then_some(())?;
            around.push(part.id);
            only = part;
        }
    }

    /// The text of the cells in the rows of a table that are not empty.
    fn rows(&self, table: &'a Node, is_small: bool) -> Vec<Vec<String>> {
        let rows = self.parts(table).into_iter().map(|row| {
            let cells = self.parts(row).into_iter().skip(numbers_in(row));
            cells.map(|cell| self.cell(cell, is_small)).collect()
        });
        let is_empty = |row: &Vec<String>| row.iter().all(String::is_empty);
        rows.filter(|row| !is_empty(row)).collect()
    }

    fn cell(&self, cell: &'a Node, is_small: bool) -> String {
        if self.parts(cell).is_empty() {
            // It is written out already, see `in_text.rs`.
            return self.text(cell);
        }
        self.inside(cell, is_small).text
    }

    /// The side of a cell. Every program that writes formulas has another way to say it.
    fn side(&self, table: &Node, row: &Node, cell: &Node, column: usize) -> Option<Side> {
        let named = |names: &str| match names {
            "left" => Some(Side::Left),
            "right" => Some(Side::Right),
            "center" => Some(Side::Center),
            _ => None,
        };
        let listed = |node: &Node, column: usize| {
            let names: Vec<_> = attr(node, "columnalign")?.split_whitespace().collect();
            // The last one is for all others.
            named(names.get(column).or(names.last())?)
        };
        let styled = || {
            let (_, style) = attr(cell, "style")?.split_once("text-align:")?;
            named(style.split(';').next()?.trim())
        };
        let classed = || {
            let mut names = attr(cell, "class")?.split_whitespace();
            names.find_map(|name| match name {
                // On Wikipedia, and with Temml.
                "mwe-math-columnalign-l" | "tml-left" => Some(Side::Left),
                "mwe-math-columnalign-r" | "tml-right" => Some(Side::Right),
                _ => None,
            })
        };
        let side = listed(cell, 0).or_else(styled).or_else(classed);
        let side = side.or_else(|| listed(row, column));
        side.or_else(|| listed(table, column))
    }

    /// The TeX that a formula was made from, if it says so.
    fn annotated(&self, math: &Node) -> Option<String> {
        let parts = self.parts(math);
        let [semantics] = parts[..] else {
            return None;
        };
        let mut children = semantics.children.iter();
        let tex = children.find_map(|id| {
            let child = self.doc.get_node(*id)?;
            (attr(child, "encoding") == Some("application/x-tex")).then_some(child)
        })?;
        Some(self.text(tex))
    }

    fn text(&self, node: &'a Node) -> String {
        let mut text = String::new();
        for child in node.children.iter().filter_map(|id| self.doc.get_node(*id)) {
            match &child.data {
                NodeData::Text(content) => text.push_str(&content.content),
                NodeData::Element(_) => text.push_str(&self.text(child)),
                _ => {}
            }
        }
        text
    }
}

/// A letter, number, name or sign. Gives nothing for signs that nobody sees.
fn token(tag: &str, text: &str) -> Option<Term> {
    let is_shown =
        |c: &char| !c.is_whitespace() && !matches!(c, '\u{200b}' | '\u{2060}'..='\u{2064}');
    let is_in_name = |c: char| c.is_alphabetic() || c.is_whitespace();
    let text = if text.chars().all(is_in_name) {
        // Such as "lim sup".
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        text.chars().filter(is_shown).collect()
    };
    let mut chars = text.chars();
    let first = chars.next()?;
    let is_name = text.chars().all(is_in_name) && chars.next().is_some();
    let kind = match (tag, first) {
        ("mn", _) => Kind::Number,
        ("mo", _) if is_name => Kind::Large,
        (_, _) if is_name => Kind::Word,
        ("mo", _) if text.ends_with('=') => Kind::Relation,
        _ => kind_of_sign(first),
    };
    Some(Term::new(text, Bond::Single, kind))
}

fn kind_of_sign(sign: char) -> Kind {
    match sign {
        '(' | '[' | '{' | '⟨' | '⌈' | '⌊' => Kind::Open,
        ')' | ']' | '}' | '⟩' | '⌉' | '⌋' | '!' | '%' | '.' | '\'' | '′'..='‴' => {
            Kind::Close
        }
        '|' | '‖' => Kind::Fence,
        ',' | ';' | ':' => Kind::Comma,
        '/' | '∕' => Kind::Slash,
        '+' | '-' | '−' | '±' | '×' | '÷' | '·' | '*' | '∓'..='∙' | '∧'..='∪' | '≀' => {
            Kind::Joint
        }
        '⊌'..='⊐' | '⊓'..='⊡' | '⋄'..='⋌' | '⋎' | '⋏' | '⋒' | '⋓' => {
            Kind::Joint
        }
        '=' | '<' | '>' | '←'..='⇿' | '⟵'..='⟿' | '∈'..='∍' | '∝' => Kind::Relation,
        '∣'..='∦' | '∷'..='⊋' | '⊑' | '⊒' | '⊢'..='⊸' | '⋐' | '⋑' | '⋖'..='⋭' => {
            Kind::Relation
        }
        '⩽'..='⫋' => Kind::Relation,
        '∏'..='∑' | '∫'..='∳' | '⋀'..='⋃' | '⨀'..='⨜' => Kind::Large,
        _ => Kind::Operand,
    }
}

/// Adds words, and the spaces beside them.
fn words(text: &str, terms: &mut Vec<Term>) {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let space = |is_there: bool| is_there.then(|| Term::new(" ", Bond::Sum, Kind::Space));
    terms.extend(space(text.starts_with(char::is_whitespace)));
    if !words.is_empty() {
        let is_word = !words.contains(' ');
        let bond = if is_word { Bond::Single } else { Bond::Sum };
        terms.push(Term::new(words, bond, Kind::Text));
    }
    terms.extend(space(text.ends_with(char::is_whitespace)));
}

fn fraction(over: Term, under: Term) -> Term {
    let over = match over.kind {
        Kind::Fraction => over.within(Bond::Script),
        _ => over.within(Bond::Product),
    };
    let under = match under.bond {
        Bond::Signed => under.within(Bond::Single),
        _ => under.within(Bond::Script),
    };
    Term::new(format!("{over}/{under}"), Bond::Product, Kind::Fraction)
}

/// Two things without a line between them, as in the numbers of combinations.
fn one_above_the_other(over: &Term, under: &Term) -> Term {
    let text = format!("{}; {}", over.text, under.text);
    Term::new(text, Bond::Sum, Kind::Operand)
}

/// A root, which is a square root if there is no degree.
fn root(inner: &Term, degree: Option<&Term>) -> Term {
    let inner = inner.within(Bond::Single);
    let text = match degree.map(|degree| (&*degree.text, degree)) {
        None | Some(("", _)) => format!("√{inner}"),
        Some(("3", _)) => format!("∛{inner}"),
        Some(("4", _)) => format!("∜{inner}"),
        Some((_, degree)) => format!("{inner}^(1/{})", degree.within(Bond::Single)),
    };
    Term::new(text, Bond::Script, Kind::Operand)
}

/// Joins what something is raised or lowered beside. If it ends with a parenthesis or a line, that is only
/// this end, as in `f(x)|₀`. What is before it is added to the list.
fn split_base(mut terms: Vec<Term>, is_small: bool, before: &mut Vec<Term>) -> Term {
    let is_fence = |term: &Term| term.kind == Kind::Fence;
    if let Some((last, rest)) = terms.split_last()
        && (last.kind == Kind::Close || is_fence(last) && !rest.iter().any(is_fence))
        && last.text.chars().all(is_end)
    {
        let base = terms.split_off(terms.len() - 1);
        before.append(&mut terms);
        return join(base, is_small);
    }
    join(terms, is_small)
}

/// Adds what is below and above something.
fn with_scripts(base: Term, below: Option<Term>, above: Option<Term>) -> Term {
    let there = |script: Option<Term>| script.filter(|script| !script.text.is_empty());
    let (mut below, mut above) = (there(below), there(above));
    let Term { bond, kind, .. } = base;
    let mut text = base.text.clone();
    for script in [&mut below, &mut above] {
        if let Some(mark) = script.as_ref().and_then(|script| accent(&script.text)) {
            *script = None;
            if let Some(mark) = mark {
                text = text.chars().flat_map(|c| [c, mark]).collect();
            }
        }
    }
    if below.is_none() && above.is_none() {
        return Term::new(text, bond, kind);
    }
    if bond > Bond::Single {
        text = format!("({text})");
    }
    if let Some(below) = below {
        text = format!("{text}_{}", below.within(Bond::Signed));
    }
    let is_mark = |c| matches!(c, '′'..='‴' | '⁗' | '\'' | '*' | '∗' | '†' | '‡');
    match above {
        Some(above) if above.text.chars().all(is_mark) => text.push_str(&above.text),
        Some(above) if matches!(&*above.text, "∘" | "°") => text.push('°'),
        Some(above) => text = format!("{text}^{}", above.within(Bond::Signed)),
        None => {}
    }
    let kind = match kind {
        Kind::Number | Kind::Fraction | Kind::Text => Kind::Operand,
        kind => kind,
    };
    Term::new(text, Bond::Script, kind)
}

/// The mark that puts such a sign on the letter before it. Braces have none and only group something.
fn accent(sign: &str) -> Option<Option<char>> {
    Some(Some(match sign {
        "¯" | "‾" | "ˉ" | "―" | "\u{304}" | "\u{305}" => '\u{305}',
        "^" | "ˆ" | "\u{302}" => '\u{302}',
        "~" | "˜" | "\u{303}" => '\u{303}',
        "→" | "\u{20d7}" => '\u{20d7}',
        "˙" | "." | "\u{307}" => '\u{307}',
        "¨" | "\u{308}" => '\u{308}',
        "ˇ" | "\u{30c}" => '\u{30c}',
        "_" | "\u{332}" => '\u{332}',
        "⏞" | "⏟" | "︷" | "︸" | "⎴" | "⎵" => return Some(None),
        _ => return None,
    }))
}

/// Puts terms next to each other, with spaces and parentheses where they help or change the meaning.
fn join(mut terms: Vec<Term>, is_small: bool) -> Term {
    terms.retain(|term| !term.text.is_empty());
    let count = terms.iter().filter(|term| term.kind != Kind::Space).count();
    if count == 0 {
        return Term::new("", Bond::Single, Kind::Operand);
    }
    if count == 1 {
        terms.retain(|term| term.kind != Kind::Space);
        return terms.remove(0);
    }
    let is_operand = |kind| {
        use Kind::{Fraction, Number, Operand, Word};
        matches!(kind, Operand | Number | Fraction | Word)
    };
    let mut text = String::new();
    let mut bond = Bond::Product;
    let mut before: Option<(&Term, Kind)> = None;
    let mut has_space = false;
    let mut has_gap = false;
    let mut signs = 0;
    let mut is_in_fence = false;
    // How many parentheses are open. What is in them is already held together.
    let mut depth = 0_usize;
    for (index, term) in terms.iter().enumerate() {
        let is_after_operand =
            before.is_some_and(|(_, kind)| is_operand(kind) || kind == Kind::Close);
        let is_after_function = before.is_some_and(|(_, kind)| kind == Kind::Word);
        let kind = match term.kind {
            Kind::Space => {
                has_space = true;
                has_gap |= term.text == GAP && !is_small;
                continue;
            }
            Kind::Fence if is_after_function => Kind::Open,
            Kind::Fence if is_after_operand && has_space && !is_in_fence => Kind::Open,
            Kind::Fence if is_after_operand => Kind::Close,
            Kind::Fence => Kind::Open,
            // Several dots stand for something.
            Kind::Close if term.text.starts_with('.') && !is_after_operand => Kind::Operand,
            kind => kind,
        };
        if term.kind == Kind::Fence {
            is_in_fence = kind == Kind::Open;
        }
        let mut shown = term.text.clone();
        let space = if is_small { "" } else { " " };
        match kind {
            Kind::Joint if !is_after_operand => signs += 1,
            Kind::Joint | Kind::Relation => {
                shown = format!("{space}{shown}{space}");
                has_space = false;
            }
            Kind::Comma => {
                shown.push_str(space);
                has_space = false;
            }
            Kind::Open => depth += 1,
            Kind::Close => {
                has_space = false;
                // It can have a power.
                if term.text.starts_with(is_end) {
                    depth = depth.saturating_sub(1);
                }
            }
            Kind::Slash => has_space = false,
            Kind::Fraction => {
                let after = terms[index + 1..].iter().find(|it| it.kind != Kind::Space);
                let goes_on = after.is_some_and(|it| {
                    let is_more = it.text.starts_with(['…', '⋯']);
                    is_operand(it.kind) && !is_more || it.kind == Kind::Open
                });
                let is_mixed = before.is_some_and(|(_, kind)| kind == Kind::Number)
                    && shown.chars().all(|c| c.is_ascii_digit() || c == '/');
                if is_mixed {
                    has_space = true;
                } else if is_after_operand || goes_on {
                    shown = format!("({shown})");
                }
            }
            _ => {}
        }
        let is_loose = matches!(
            kind,
            Kind::Joint | Kind::Relation | Kind::Comma | Kind::Text
        );
        let is_sign = kind == Kind::Joint && !is_after_operand;
        if depth == 0 && (is_loose && !is_sign || term.bond == Bond::Sum) {
            bond = Bond::Sum;
        }
        if let Some((before, before_kind)) = before {
            let is_word = |c: char| c.is_alphanumeric() || matches!(c, '√'..='∜');
            let touches = before.text.ends_with(is_word) && shown.starts_with(is_word);
            let is_apart = |kind| matches!(kind, Kind::Word | Kind::Text | Kind::Large);
            let are_numbers = before_kind == Kind::Number && kind == Kind::Number;
            let is_script = before.bond == Bond::Script;
            has_space |=
                touches && (is_apart(before_kind) || is_apart(kind) || are_numbers || is_script);
            let is_call = kind == Kind::Open && !is_script && before.text.ends_with(is_word);
            has_space |= before_kind == Kind::Large && !is_small && !is_call;
            has_space |= kind == Kind::Large && !is_small && is_after_operand;
            has_space |= before_kind == Kind::Text
                && before.text.ends_with(is_word)
                && !matches!(kind, Kind::Close | Kind::Comma);
            has_space |= kind == Kind::Text
                && shown.starts_with(is_word)
                && !matches!(before_kind, Kind::Open);
        }
        if has_gap && !text.is_empty() {
            text.truncate(text.trim_end().len());
            text.push_str(GAP);
            shown = shown.trim_start().to_owned();
        } else if text.is_empty() || text.ends_with(' ') {
            shown = shown.trim_start().to_owned();
            if matches!(kind, Kind::Close | Kind::Comma) {
                text.truncate(text.trim_end().len());
            }
        } else if has_space && !shown.starts_with(' ') {
            text.push(' ');
        }
        text.push_str(&shown);
        (has_space, has_gap) = (false, false);
        before = Some((term, kind));
    }
    if depth > 0 {
        bond = Bond::Sum;
    }
    if let Some(enclosed) = enclosed(&terms) {
        bond = enclosed;
    } else if count == 2 && signs == 1 && terms.iter().all(|term| term.bond == Bond::Single) {
        bond = Bond::Signed;
    }
    Term::new(text.trim_end(), bond, Kind::Operand)
}

/// What holds terms together if the first and the last are parentheses that belong together. The last can
/// have a power.
fn enclosed(terms: &[Term]) -> Option<Bond> {
    let (last, rest) = terms.split_last()?;
    let bond = if last.text.chars().all(is_end) {
        Bond::Single
    } else {
        Bond::Script
    };
    if last.kind == Kind::Fence {
        let is_fence = |term: &Term| term.kind == Kind::Fence;
        return (is_fence(rest.first()?) && !rest[1..].iter().any(is_fence)).then_some(bond);
    }
    let mut depth = 0;
    for (index, term) in terms.iter().enumerate() {
        match term.kind {
            Kind::Open => depth += 1,
            Kind::Close if term.text.starts_with(is_end) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return (index > 0 && index == rest.len()).then_some(bond);
        }
    }
    None
}

fn is_end(sign: char) -> bool {
    matches!(sign, ')' | ']' | '}' | '⟩' | '⌉' | '⌋' | '|' | '‖')
}
