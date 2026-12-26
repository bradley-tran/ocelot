//! Writes formulas in a line of text, the way people do in mails, such as `(a + b)/2` or `x^2`.
//!
//! Pages have them as MathML or as pictures. Fractions, powers and roots cannot be drawn with the letters of
//! a terminal, and without them the text would say something else: ½ would be 12.

#[cfg(test)]
mod tests;

use blitz_dom::{BaseDocument, Node, NodeData};

use crate::dom::{attr, tag};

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
    // Equations below each other are a table that has everything in it.
    let mut only = math;
    while let [part] = writer.parts(only)[..]
        && is_group(part)
    {
        only = part;
    }
    let lines = match writer.parts(only)[..] {
        [table] if tag(table) == "mtable" => writer.rows(table, false),
        _ => vec![writer.group(math, false).text],
    };
    let lines = lines.iter().map(|line| line.trim());
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    lines.join("\n")
}

/// The formula that MathJax has drawn in an element, if it says so and has not added it as a `math` element.
pub fn drawn<'a>(doc: &'a BaseDocument, container: &'a Node) -> Option<&'a str> {
    let parts = container.children.iter().filter_map(|id| doc.get_node(*id));
    let mut formula = None;
    for part in parts {
        if tag(part) == "mjx-assistive-mml" {
            return None;
        }
        formula = formula.or(attr(part, "data-latex"));
    }
    formula.map(bare).filter(|formula| !formula.is_empty())
}

/// The formula that a picture shows, if it is one and the page says which.
pub fn pictured(image: &Node) -> Option<&str> {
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
    let formula = (is_tex || is_known()).then(|| bare(formula))?;
    (!formula.is_empty()).then_some(formula)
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
            "maction" => 1,
            _ => usize::MAX,
        };
        parts.take(most).collect()
    }

    /// What is in an element, as one term. It has no spaces if it is small.
    fn group(&self, node: &'a Node, is_small: bool) -> Term {
        let mut terms = Vec::new();
        if is_group(node) || matches!(tag(node), "msqrt" | "mtd") {
            for part in self.parts(node) {
                self.collect(part, is_small, &mut terms);
            }
        } else {
            self.collect(node, is_small, &mut terms);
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
                let text = self.text(node);
                let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let space =
                    |is_there: bool| is_there.then(|| Term::new(" ", Bond::Sum, Kind::Space));
                terms.extend(space(text.starts_with(char::is_whitespace)));
                if !words.is_empty() {
                    let is_word = !words.contains(' ');
                    let bond = if is_word { Bond::Single } else { Bond::Sum };
                    terms.push(Term::new(words, bond, Kind::Text));
                }
                terms.extend(space(text.ends_with(char::is_whitespace)));
                return;
            }
            ("mspace", _) => {
                if attr(node, "width").is_some_and(|width| width.trim().starts_with('-')) {
                    return;
                }
                Term::new(" ", Bond::Sum, Kind::Space)
            }
            ("mfrac", 2) => {
                let (over, under) = (part(0, is_small), part(1, is_small));
                let line = attr(node, "linethickness").unwrap_or_default();
                if line.trim().starts_with('0') {
                    // Two things above each other, as in the numbers of combinations.
                    let text = format!("{}; {}", over.text, under.text);
                    Term::new(text, Bond::Sum, Kind::Operand)
                } else {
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
            }
            ("msqrt", _) => {
                let text = format!("√{}", self.group(node, is_small).within(Bond::Single));
                Term::new(text, Bond::Script, Kind::Operand)
            }
            ("mroot", 2) => {
                let (inner, degree) = (part(0, is_small), part(1, true));
                let text = match &*degree.text {
                    "3" => format!("∛{}", inner.within(Bond::Single)),
                    "4" => format!("∜{}", inner.within(Bond::Single)),
                    _ => {
                        let degree = degree.within(Bond::Single);
                        format!("{}^(1/{degree})", inner.within(Bond::Single))
                    }
                };
                Term::new(text, Bond::Script, Kind::Operand)
            }
            ("msub" | "munder", 2) => with_scripts(part(0, is_small), Some(part(1, true)), None),
            ("msup" | "mover", 2) => with_scripts(part(0, is_small), None, Some(part(1, true))),
            ("msubsup" | "munderover", 3) => {
                with_scripts(part(0, is_small), Some(part(1, true)), Some(part(2, true)))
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
                let rows = self.rows(node, is_small);
                Term::new(rows.join("; "), Bond::Sum, Kind::Operand)
            }
            ("mphantom" | "none" | "mprescripts" | "annotation" | "annotation-xml", _) => return,
            _ => Term::new(self.text(node).trim(), Bond::Sum, Kind::Operand),
        };
        terms.push(term);
    }

    fn rows(&self, table: &'a Node, is_small: bool) -> Vec<String> {
        let rows = self.parts(table).into_iter().map(|row| {
            // The first cell of such a row is the number of the equation.
            let start = usize::from(tag(row) == "mlabeledtr");
            let cells = self.parts(row).into_iter().skip(start);
            let cells = cells.map(|cell| self.group(cell, is_small).text);
            cells.collect::<Vec<_>>().join(" ")
        });
        rows.collect()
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
    let text: String = text.chars().filter(is_shown).collect();
    let mut chars = text.chars();
    let first = chars.next()?;
    let is_name = text.chars().all(char::is_alphabetic) && chars.next().is_some();
    let kind = match (tag, first) {
        ("mn", _) => Kind::Number,
        ("mo", _) if is_name => Kind::Large,
        (_, _) if is_name => Kind::Word,
        ("mo", _) if text.ends_with('=') => Kind::Relation,
        ("mo", _) => kind_of_sign(first),
        _ => Kind::Operand,
    };
    Some(Term::new(text, Bond::Single, kind))
}

fn kind_of_sign(sign: char) -> Kind {
    match sign {
        '(' | '[' | '{' | '⟨' | '⌈' | '⌊' => Kind::Open,
        ')' | ']' | '}' | '⟩' | '⌉' | '⌋' | '!' | '%' | '.' | '\'' | '′'..='‴' => {
            Kind::Close
        }
        '|' | '‖' | '∣' | '∥' => Kind::Fence,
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
    let mut signs = 0;
    for (index, term) in terms.iter().enumerate() {
        let is_after_operand =
            before.is_some_and(|(_, kind)| is_operand(kind) || kind == Kind::Close);
        let kind = match term.kind {
            Kind::Space => {
                has_space = true;
                continue;
            }
            Kind::Fence if is_after_operand => Kind::Close,
            Kind::Fence => Kind::Open,
            kind => kind,
        };
        let mut shown = term.text.clone();
        let space = if is_small { "" } else { " " };
        match kind {
            Kind::Joint if !is_after_operand => signs += 1,
            Kind::Joint | Kind::Relation => {
                bond = Bond::Sum;
                shown = format!("{space}{shown}{space}");
                has_space = false;
            }
            Kind::Comma => {
                bond = Bond::Sum;
                shown.push_str(space);
                has_space = false;
            }
            Kind::Close | Kind::Slash => has_space = false,
            Kind::Text => bond = Bond::Sum,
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
        if text.is_empty() || text.ends_with(' ') {
            shown = shown.trim_start().to_owned();
        } else if has_space && !shown.starts_with(' ') {
            text.push(' ');
        }
        text.push_str(&shown);
        has_space = false;
        before = Some((term, kind));
    }
    if is_enclosed(&terms) {
        bond = Bond::Single;
    } else if count == 2 && signs == 1 && terms.iter().all(|term| term.bond == Bond::Single) {
        bond = Bond::Signed;
    }
    Term::new(text.trim_end(), bond, Kind::Operand)
}

/// Whether the first and the last term are parentheses that belong together.
fn is_enclosed(terms: &[Term]) -> bool {
    let mut depth = 0;
    for (index, term) in terms.iter().enumerate() {
        match term.kind {
            Kind::Open => depth += 1,
            Kind::Close if is_end(&term.text) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return index > 0 && index + 1 == terms.len();
        }
    }
    false
}

fn is_end(sign: &str) -> bool {
    matches!(sign, ")" | "]" | "}" | "⟩" | "⌉" | "⌋")
}
