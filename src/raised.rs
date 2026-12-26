//! Marks raised and lowered text where it would say something else in the same line: 10² would be 102.
//!
//! The marks are those of formulas, such as `10^2` and `a_(n+1)`, see `formulas.rs`. Most raised and lowered
//! text needs none: `17th`, `H2O` and `[1]` say the same as before.

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeData, NodeId};
use style::computed_values::float::T as Float;

use crate::cell_font::char_width;
use crate::dom::tag;
use crate::fixes::is_out_of_flow;

/// The text of a page in the order in which it is read.
enum Piece<'a> {
    Text(&'a str),
    /// The start of a raised or lowered element, and where its end is.
    Start(&'a Node, usize),
    End,
    /// What comes next is not beside what was before.
    Break,
}

/// The text that raised and lowered elements need beside them, with whether it is before the element or after
/// it. Takes which nodes are not a part of the page.
pub fn marks(
    doc: &BaseDocument,
    is_added: impl Fn(NodeId) -> bool,
) -> HashMap<(NodeId, bool), String> {
    let mut reader = Reader {
        doc,
        is_added,
        pieces: Vec::new(),
        apart: Vec::from_iter(doc.try_root_element()),
    };
    while let Some(node) = reader.apart.pop() {
        reader.pieces.push(Piece::Break);
        reader.read_inside(node);
    }
    let pieces = reader.pieces;
    let mut marks = HashMap::new();
    for (index, piece) in pieces.iter().enumerate() {
        let Piece::Start(node, end) = *piece else {
            continue;
        };
        let place = Place {
            before: before(&pieces[..index]),
            inner: pieces[index..end].iter().filter_map(text).collect(),
            next: next(&pieces[end..]),
        };
        let (start, end) = if tag(node) == "sup" {
            place.raised()
        } else {
            place.lowered()
        };
        for (mark, is_before) in [(start, true), (end, false)] {
            if !mark.is_empty() {
                marks.insert((node.id, is_before), mark.to_owned());
            }
        }
    }
    marks
}

struct Reader<'a, F> {
    doc: &'a BaseDocument,
    is_added: F,
    pieces: Vec<Piece<'a>>,
    /// What has a place of its own, and is not beside the text around it.
    apart: Vec<&'a Node>,
}

impl<'a, F: Fn(NodeId) -> bool> Reader<'a, F> {
    fn read(&mut self, node: &'a Node) {
        if (self.is_added)(node.id) {
            return;
        }
        if let NodeData::Text(text) = &node.data {
            self.pieces.push(Piece::Text(&text.content));
            return;
        }
        let Some(style) = node.primary_styles() else {
            return;
        };
        let display = style.clone_display();
        if display.is_none() {
            return;
        }
        if is_out_of_flow(node) || style.clone_float() != Float::None {
            self.apart.push(node);
            return;
        }
        let start = self.pieces.len();
        if !display.is_inline_flow() || tag(node) == "br" {
            self.pieces.push(Piece::Break);
            self.read_inside(node);
            self.pieces.push(Piece::Break);
        } else if matches!(tag(node), "sup" | "sub") {
            self.pieces.push(Piece::Start(node, start));
            self.read_inside(node);
            self.pieces[start] = Piece::Start(node, self.pieces.len());
            self.pieces.push(Piece::End);
        } else {
            self.read_inside(node);
        }
    }

    fn read_inside(&mut self, node: &'a Node) {
        for child in node.children.iter().filter_map(|id| self.doc.get_node(*id)) {
            self.read(child);
        }
    }
}

fn text<'a>(piece: &Piece<'a>) -> Option<&'a str> {
    match piece {
        Piece::Text(text) => Some(text),
        _ => None,
    }
}

/// The end of the text before an element.
fn before(pieces: &[Piece<'_>]) -> String {
    /// More than this is only needed if every letter has an element of its own.
    const MOST: usize = 6;
    let near = pieces.iter().rev();
    let near = near.take_while(|piece| !matches!(piece, Piece::Break));
    let mut texts: Vec<_> = near.filter_map(text).take(MOST).collect();
    texts.reverse();
    let mut before = texts.concat();
    let is_unseen = |c: char| !c.is_whitespace() && char_width(c) == 0;
    before.truncate(before.trim_end_matches(is_unseen).len());
    before
}

/// The first letter after an element, unless there is raised or lowered text.
fn next(pieces: &[Piece<'_>]) -> Option<char> {
    for piece in pieces {
        match piece {
            Piece::Text("") => {}
            Piece::Text(text) => return text.chars().next(),
            Piece::End => {}
            Piece::Start(..) | Piece::Break => return None,
        }
    }
    None
}

/// What raised or lowered text says.
#[derive(PartialEq, Eq)]
enum Content {
    Number,
    /// A number with a sign at one of its ends.
    Signed,
    /// A letter or a name.
    Name,
    /// Letters and numbers with signs between them.
    Term,
    Other,
}

impl Content {
    fn of(text: &str) -> Self {
        let is_sign = |c| matches!(c, '+' | '-' | '−' | '–');
        let is_digit = |c: char| c.is_ascii_digit();
        let is_number = |text: &str| {
            text.starts_with(is_digit)
                && text.chars().all(|c| is_digit(c) || matches!(c, ',' | '.'))
        };
        if is_number(text) {
            return Self::Number;
        }
        if is_number(text.trim_start_matches(is_sign)) || is_number(text.trim_end_matches(is_sign))
        {
            return Self::Signed;
        }
        if !text.is_empty() && text.chars().all(char::is_alphabetic) {
            return Self::Name;
        }
        let is_in_term = |c: char| {
            let is_operator =
                matches!(c, '·' | '⋅' | '×' | '*' | '/' | '^' | '=' | '(' | ')' | ',');
            c.is_alphanumeric() || c.is_whitespace() || is_sign(c) || is_operator
        };
        // Longer ones are words.
        let has_words = text
            .split(|c: char| !c.is_alphabetic())
            .any(|name| name.chars().count() > 2);
        if !has_words && text.contains(char::is_alphanumeric) && text.chars().all(is_in_term) {
            return Self::Term;
        }
        Self::Other
    }
}

/// Raised or lowered text and what is beside it.
struct Place {
    before: String,
    inner: String,
    next: Option<char>,
}

impl Place {
    /// The letters right before the element.
    fn name(&self) -> &str {
        let rest = self.before.trim_end_matches(char::is_alphabetic);
        &self.before[rest.len()..]
    }

    /// A space, if what comes next would become a part of the same number or name.
    fn gap(&self) -> &'static str {
        let is_joined = match self.inner.trim_end().chars().next_back() {
            Some(last) if last.is_ascii_digit() => self.next.is_some_and(|c| c.is_ascii_digit()),
            Some(last) if last.is_alphabetic() => self.next.is_some_and(char::is_alphanumeric),
            _ => false,
        };
        if is_joined { " " } else { "" }
    }

    /// The marks for raised text, before and after it.
    fn raised(&self) -> (&'static str, &'static str) {
        let inner = self.inner.trim();
        let content = Content::of(inner);
        let last = self.before.chars().next_back().unwrap_or(' ');
        let follows = last.is_alphanumeric() || matches!(last, ')' | ']' | '}');
        // Notes can come after the end of a sentence.
        let follows_text =
            follows || matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '”' | '’' | '»');
        match content {
            // This is a fraction, and the number before it is not a part of that.
            Content::Number if self.next == Some('⁄') => {
                (if last.is_ascii_digit() { " " } else { "" }, "")
            }
            Content::Number if self.is_isotope() => ("", self.gap()),
            Content::Number | Content::Signed if follows_text => ("^", self.gap()),
            Content::Number => ("", self.gap()),
            Content::Name if self.has_power(inner) => match inner.chars().count() {
                1 => ("^", self.gap()),
                _ => ("^(", ")"),
            },
            Content::Term if follows && !inner.contains(',') => ("^(", ")"),
            _ => ("", ""),
        }
    }

    /// Whether a raised number belongs to the name of the element after it, as in `δ¹⁴C` and `(n,p)¹⁴C`.
    fn is_isotope(&self) -> bool {
        let is_in_reaction = || {
            let reaction = self.before.strip_suffix(')');
            let reaction = reaction.and_then(|before| before.rsplit_once('('));
            reaction.is_some_and(|(_, parts)| parts.contains(','))
        };
        self.next.is_some_and(char::is_uppercase)
            && (self.before.ends_with(',')
                || matches!(self.name(), "δ" | "Δ" | "ε")
                || is_in_reaction())
    }

    /// Whether raised letters are a power, and not the end of a word such as `17th`, `XIXe` or `no`.
    fn has_power(&self, inner: &str) -> bool {
        let mut letters = inner.chars();
        let (Some(letter), None) = (letters.next(), letters.next()) else {
            return self.name() == "e";
        };
        // This is `m` in a time such as 23ʰ 56ᵐ, or how bright a star is, such as 2.9ᵐ.
        let is_unit = || {
            let is_in_number = |c: char| c.is_ascii_digit() || matches!(c, ',' | '.');
            let rest = self.before.trim_end_matches(is_in_number);
            self.before[rest.len()..].contains([',', '.']) || rest.trim_end().ends_with('h')
        };
        let is_variable = matches!(letter, 'i'..='k' | 'n' | 'p' | 'q' | 'x'..='z')
            || (letter == 'm' && !is_unit());
        let mut name = self.name().chars();
        match (name.next(), name.next()) {
            (None, _) => {
                is_variable
                    && self
                        .before
                        .ends_with(|c: char| c.is_ascii_digit() || c == ')')
            }
            (Some('e'), None) => true,
            (Some(name), None) if name.is_lowercase() => !matches!(letter, 'a' | 'e' | 'o'),
            (Some(_), None) => is_variable || letter == 'T',
            _ => false,
        }
    }

    /// The marks for lowered text, before and after it.
    fn lowered(&self) -> (&'static str, &'static str) {
        let inner = self.inner.trim();
        let last = self.before.chars().next_back().unwrap_or(' ');
        let is_after_digit = last.is_ascii_digit();
        let is_after_letter = self.name().chars().count() == 1 || self.name() == "log";
        match Content::of(inner) {
            Content::Number if is_after_digit => ("_", self.gap()),
            Content::Number => ("", self.gap()),
            Content::Name if is_after_digit || is_after_letter => ("_", self.gap()),
            Content::Signed | Content::Term if last.is_alphanumeric() || last == ')' => ("_(", ")"),
            _ => ("", ""),
        }
    }
}
