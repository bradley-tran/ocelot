//! What is wrong with what someone has entered in a form. Browsers do not send it then, and pages mark it.

use std::cell::RefCell;
use std::collections::HashMap;

use blitz_dom::{BaseDocument, Node};
use regex::Regex;
use url::Url;

use crate::dom::{attr, near, tag};
use crate::forms::{self, Entered};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fault {
    Missing,
    /// It is not an address.
    WrongKind,
    WrongPattern,
    TooShort,
    TooLong,
    TooLow,
    TooHigh,
    BetweenSteps,
    NoNumber,
    /// A script has found something.
    Other,
}

impl Fault {
    /// What it is called in the `validity` of a field.
    pub fn name(self) -> &'static str {
        match self {
            Self::Missing => "valueMissing",
            Self::WrongKind => "typeMismatch",
            Self::WrongPattern => "patternMismatch",
            Self::TooShort => "tooShort",
            Self::TooLong => "tooLong",
            Self::TooLow => "rangeUnderflow",
            Self::TooHigh => "rangeOverflow",
            Self::BetweenSteps => "stepMismatch",
            Self::NoNumber => "badInput",
            Self::Other => "customError",
        }
    }

    pub fn is_about_range(self) -> bool {
        matches!(self, Self::TooLow | Self::TooHigh)
    }
}

/// The radio buttons that only one can be picked of.
#[derive(Clone, Copy, Default)]
pub struct Group {
    pub is_required: bool,
    pub is_picked: bool,
}

impl Group {
    pub fn of(doc: &BaseDocument, button: &Node) -> Self {
        let mut group = Self::default();
        group.add(button);
        forms::rivals(doc, button).for_each(|other| group.add(other));
        group
    }

    pub fn add(&mut self, button: &Node) {
        self.is_required |= attr(button, "required").is_some();
        self.is_picked |= forms::is_checked(button);
    }
}

/// The type of a field or a button, or the name of another element.
pub fn kind(node: &Node) -> &str {
    #[rustfmt::skip]
    const FIELDS: [&str; 22] = [
        "button", "checkbox", "color", "date", "datetime-local", "email", "file", "hidden", "image", "month",
        "number", "password", "radio", "range", "reset", "search", "submit", "tel", "text", "time", "url", "week",
    ];
    let (known, other) = match tag(node) {
        "input" => (&FIELDS[..], "text"),
        "button" => (&["button", "reset"][..], "submit"),
        name => return name,
    };
    let kind = attr(node, "type").unwrap_or_default();
    let kind = known.iter().find(|known| known.eq_ignore_ascii_case(kind));
    kind.copied().unwrap_or(other)
}

/// Whether someone types in this kind of field.
pub fn is_typed_in(kind: &str) -> bool {
    has_moments(kind) || has_letters(kind) || matches!(kind, "number" | "textarea")
}

/// Whether browsers show a `placeholder` in this kind of field.
pub fn has_hint(kind: &str) -> bool {
    is_typed_in(kind) && !has_moments(kind)
}

fn has_letters(kind: &str) -> bool {
    matches!(
        kind,
        "text" | "search" | "url" | "tel" | "email" | "password"
    )
}

fn has_moments(kind: &str) -> bool {
    matches!(kind, "date" | "month" | "week" | "time" | "datetime-local")
}

/// Whether what someone has entered here can be wrong at all.
pub fn is_checked_over(doc: &BaseDocument, control: &Node) -> bool {
    let is_native = matches!(tag(control), "input" | "button" | "select" | "textarea")
        && !matches!(kind(control), "button" | "hidden" | "reset");
    (is_native || forms::is_component(control))
        && (tag(control) == "select" || attr(control, "readonly").is_none())
        && !forms::is_disabled(doc, control)
        && !near(doc, control.id).any(|node| tag(node) == "datalist")
}

/// Whether a field only takes numbers or times from a part of all of them.
pub fn has_range(control: &Node) -> bool {
    let kind = kind(control);
    let has_limit = || attr(control, "min").or(attr(control, "max")).is_some();
    kind == "range" || ((kind == "number" || has_moments(kind)) && has_limit())
}

impl Entered {
    /// What is wrong with a control. The group is the one of a radio button.
    pub fn faults(&self, doc: &BaseDocument, control: &Node, group: Group) -> Vec<Fault> {
        let mut faults = Vec::new();
        if !is_checked_over(doc, control) {
            return faults;
        }
        if self.is_rejected(control.id) {
            faults.push(Fault::Other);
        }
        let kind = kind(control);
        let is_required = attr(control, "required").is_some();
        let text = match kind {
            "submit" | "image" | "color" => return faults,
            _ if forms::is_component(control) => return faults,
            "checkbox" | "radio" | "file" | "select" => {
                let is_missing = match kind {
                    "checkbox" => is_required && !forms::is_checked(control),
                    "radio" => group.is_required && !group.is_picked,
                    "file" => is_required && self.files(control).is_empty(),
                    _ => is_required && self.lacks_choice(doc, control),
                };
                faults.extend(is_missing.then_some(Fault::Missing));
                return faults;
            }
            _ => self.text(control),
        };
        if text.is_empty() {
            faults.extend((is_required && kind != "range").then_some(Fault::Missing));
            return faults;
        }
        match kind {
            "email" | "url" => {
                let is_good = |text: &str| match kind {
                    "email" => is_email(text),
                    _ => Url::parse(text).is_ok(),
                };
                let takes_several = kind == "email" && forms::takes_several(control);
                let is_right = if takes_several {
                    text.split(',').all(|part| is_good(part.trim()))
                } else {
                    is_good(text.trim())
                };
                faults.extend((!is_right).then_some(Fault::WrongKind));
            }
            "number" | "range" => faults.extend(number_faults(control, kind, &text)),
            _ if has_moments(kind) => faults.extend(moment_faults(control, kind, &text)),
            _ => {}
        }
        if has_letters(kind)
            && let Some(pattern) = attr(control, "pattern")
        {
            let is_right = |text: &str| self.patterns.fits(pattern, text);
            let is_right = if kind == "email" && forms::takes_several(control) {
                text.split(',').all(|part| is_right(part.trim()))
            } else {
                is_right(&text)
            };
            faults.extend((!is_right).then_some(Fault::WrongPattern));
        }
        // Only the user has to keep to these.
        if self.is_typed(control.id) && (has_letters(kind) || kind == "textarea") {
            let limit = |name| attr(control, name)?.trim().parse::<usize>().ok();
            let length = text.encode_utf16().count();
            let is_short = limit("minlength").is_some_and(|least| length < least);
            let is_long = limit("maxlength").is_some_and(|most| length > most);
            faults.extend(is_short.then_some(Fault::TooShort));
            faults.extend(is_long.then_some(Fault::TooLong));
        }
        faults
    }

    /// Whether a menu only shows its first line, which says what to choose there.
    fn lacks_choice(&self, doc: &BaseDocument, select: &Node) -> bool {
        let chosen = self.chosen(doc, select);
        let Some(first) = forms::options(doc, select).next() else {
            return true;
        };
        let is_line = !forms::takes_several(select)
            && attr(select, "size").is_none_or(|size| matches!(size.trim(), "" | "0" | "1"))
            && first.parent == Some(select.id)
            && forms::value_of(first).is_empty();
        chosen.is_empty() || (is_line && chosen == [first.id])
    }
}

fn number(text: &str) -> Option<f64> {
    let number = text.trim().parse::<f64>().ok();
    number.filter(|number| number.is_finite())
}

fn number_faults(field: &Node, kind: &str, text: &str) -> Vec<Fault> {
    /// Decimals are not exact, so numbers this close to a step are on it.
    const NEAR: f64 = 1e-6;
    let Some(value) = number(text) else {
        return vec![Fault::NoNumber];
    };
    let limit = |name| attr(field, name).and_then(number);
    let mut faults = Vec::new();
    if limit("min").is_some_and(|least| value < least) {
        faults.push(Fault::TooLow);
    }
    if limit("max").is_some_and(|most| value > most) {
        faults.push(Fault::TooHigh);
    }
    let step = attr(field, "step").unwrap_or_default().trim();
    if kind == "number" && !step.eq_ignore_ascii_case("any") {
        let step = number(step).filter(|step| *step > 0.0).unwrap_or(1.0);
        let start = limit("min").or_else(|| limit("value")).unwrap_or(0.0);
        let steps = (value - start) / step;
        if (steps - steps.round()).abs() > NEAR {
            faults.push(Fault::BetweenSteps);
        }
    }
    faults
}

/// The numbers in a date or a time, starting with the largest unit. Gives nothing if some are missing.
fn moment(kind: &str, text: &str) -> Option<[u32; 7]> {
    let parts = text.trim().split(['-', ':', '.', ' ', 'T', 'W']);
    let numbers = parts
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().ok());
    let numbers = numbers.collect::<Option<Vec<u32>>>()?;
    let expected = match kind {
        "date" => 3..=3,
        "month" | "week" => 2..=2,
        "time" => 2..=4,
        _ => 5..=7,
    };
    let mut moment = [0; 7];
    let is_right = expected.contains(&numbers.len());
    is_right.then(|| moment[..numbers.len()].copy_from_slice(&numbers))?;
    Some(moment)
}

fn moment_faults(field: &Node, kind: &str, text: &str) -> Vec<Fault> {
    let Some(value) = moment(kind, text) else {
        return Vec::new();
    };
    let limit = |name| moment(kind, attr(field, name)?);
    let (least, most) = (limit("min"), limit("max"));
    let mut faults = Vec::new();
    faults.extend((least.is_some_and(|least| value < least)).then_some(Fault::TooLow));
    faults.extend((most.is_some_and(|most| value > most)).then_some(Fault::TooHigh));
    // Times can go past midnight.
    if kind == "time" && least > most && most.is_some() && faults.len() < 2 {
        faults.clear();
    }
    faults
}

/// Whether browsers take this for the address of a mailbox. They do not mind letters of other languages.
fn is_email(text: &str) -> bool {
    let is_name =
        |c: char| c.is_ascii_alphanumeric() || !c.is_ascii() || ".!#$%&'*+/=?^_`{|}~-".contains(c);
    let is_label = |label: &str| {
        let is_part = |c: char| c.is_ascii_alphanumeric() || !c.is_ascii() || c == '-';
        (1..=63).contains(&label.len())
            && label.chars().all(is_part)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    text.split_once('@').is_some_and(|(name, place)| {
        !name.is_empty() && name.chars().all(is_name) && place.split('.').all(is_label)
    })
}

/// The patterns of the fields that have been filled in so far. Nothing is known about those that browsers
/// or Ocelot cannot read.
#[derive(Default)]
pub struct Patterns(RefCell<HashMap<String, Option<Pattern>>>);

impl Patterns {
    /// Whether a text is as a pattern wants it. Without a pattern that makes sense, every text is.
    fn fits(&self, pattern: &str, text: &str) -> bool {
        let mut known = self.0.borrow_mut();
        if !known.contains_key(pattern) {
            known.insert(pattern.to_owned(), Pattern::new(pattern));
        }
        let pattern = known.get(pattern).and_then(Option::as_ref);
        pattern.is_none_or(|pattern| pattern.fits(text))
    }
}

struct Pattern {
    /// What it looks for first, and whether that has to be there. The library cannot look ahead.
    ahead: Vec<(Regex, bool)>,
    whole: Regex,
}

impl Pattern {
    fn new(source: &str) -> Option<Self> {
        let source = translated(source)?;
        let mut rest = &source[..];
        let is_look = |text: &str| text.starts_with("(?=") || text.starts_with("(?!");
        rest = rest
            .strip_prefix('^')
            .filter(|rest| is_look(rest))
            .unwrap_or(rest);
        let mut ahead = Vec::new();
        while is_look(rest) {
            let is_wanted = rest.starts_with("(?=");
            let (_, inner) = rest.split_at("(?=".len());
            let (end, _) = marks(inner).find(|(_, mark)| *mark == (0, ')'))?;
            ahead.push((
                Regex::new(&format!("^(?:{})", &inner[..end])).ok()?,
                is_wanted,
            ));
            rest = &inner[end + 1..];
        }
        if !ahead.is_empty() && marks(rest).any(|(_, mark)| mark == (0, '|')) {
            // Only the first choice looks ahead.
            return None;
        }
        let whole = Regex::new(&format!("^(?:{rest})$")).ok()?;
        Some(Self { ahead, whole })
    }

    fn fits(&self, text: &str) -> bool {
        let mut ahead = self.ahead.iter();
        ahead.all(|(part, is_wanted)| part.is_match(text) == *is_wanted)
            && self.whole.is_match(text)
    }
}

/// The letters of a pattern that mean something, with their places and how many brackets they are in.
/// Those within square brackets only stand for themselves.
fn marks(pattern: &str) -> impl Iterator<Item = (usize, (usize, char))> {
    let (mut depth, mut lists, mut is_escaped) = (0_usize, 0_usize, false);
    pattern.char_indices().filter_map(move |(at, c)| {
        if std::mem::take(&mut is_escaped) {
            return None;
        }
        let before = depth;
        match c {
            '\\' => is_escaped = true,
            '[' => lists += 1,
            ']' => lists = lists.saturating_sub(1),
            _ if lists > 0 => {}
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => return Some((at, (before, c))),
        }
        (lists == 0 && matches!(c, '(' | ')')).then_some((at, (before, c)))
    })
}

/// Writes a pattern the way the library reads it. Gives nothing for one that browsers do not accept. They
/// are strict with these, because they read them with the `v` flag.
fn translated(source: &str) -> Option<String> {
    /// What there is in a list before a `-`
    #[derive(PartialEq)]
    enum Last {
        Letter,
        Dash,
        Other,
    }
    const SIGNS: &str = "^$\\.*+?()[]{}|/";
    const LIST_SIGNS: &str = "&-!#%,:;<=>@`~";
    const NOT_TWICE: &str = "&!#$%*+,.:;<=>?@^`~";
    let mut pattern = String::new();
    let (mut lists, mut last) = (0_usize, Last::Other);
    let mut letters = source.chars().peekable();
    while let Some(c) = letters.next() {
        let before = std::mem::replace(&mut last, Last::Other);
        // The end of a range cannot start another one.
        let as_letter = match before {
            Last::Dash => Last::Other,
            _ => Last::Letter,
        };
        match c {
            '\\' => match letters.next()? {
                'd' => pattern.push_str("[0-9]"),
                'D' => pattern.push_str("[^0-9]"),
                'w' => pattern.push_str("[0-9A-Za-z_]"),
                'W' => pattern.push_str("[^0-9A-Za-z_]"),
                'b' if lists == 0 => pattern.push_str(r"(?-u:\b)"),
                'B' if lists == 0 => pattern.push_str(r"(?-u:\B)"),
                c @ ('s' | 'S') => pattern.extend(['\\', c]),
                c @ ('p' | 'P' | 'u' | 'x') => {
                    pattern.extend(['\\', c]);
                    if letters.peek() == Some(&'{') {
                        pattern.extend(letters.by_ref().take_while(|c| *c != '}'));
                        pattern.push('}');
                    }
                    if matches!(c, 'u' | 'x') {
                        last = as_letter;
                    }
                }
                c if "nrtfv".contains(c)
                    || SIGNS.contains(c)
                    || (lists > 0 && LIST_SIGNS.contains(c)) =>
                {
                    pattern.extend(['\\', c]);
                    last = as_letter;
                }
                _ => return None,
            },
            '[' => {
                lists += 1;
                pattern.push(c);
                pattern.extend(letters.next_if_eq(&'^'));
            }
            ']' if lists == 0 || before == Last::Dash => return None,
            ']' => {
                lists -= 1;
                pattern.push(c);
            }
            _ if lists == 0 => pattern.push(c),
            '-' if before == Last::Letter => {
                pattern.push(c);
                last = Last::Dash;
            }
            '(' | ')' | '{' | '}' | '/' | '|' | '-' => return None,
            _ if NOT_TWICE.contains(c) && letters.peek() == Some(&c) => return None,
            _ => {
                pattern.push(c);
                last = as_letter;
            }
        }
    }
    Some(pattern)
}

#[cfg(test)]
mod tests;
