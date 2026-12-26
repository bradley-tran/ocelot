//! What a page's scripts tell MathJax or KaTeX, which draw the formulas in a page's text. No script has to run
//! for this, because these settings are simple lists in the page.

use super::commands::{Command, Commands};

/// What is around a formula in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marks {
    pub open: String,
    pub close: String,
    /// Whether the formula gets its own line.
    pub is_apart: bool,
    /// Whether these are certainly around formulas, because the page itself says so.
    pub is_named: bool,
}

pub struct Library {
    /// Those that others start with come after them.
    pub marks: Vec<Marks>,
    pub commands: Commands,
}

impl Library {
    /// Takes the text of the scripts that are in the page.
    pub fn new<'a>(scripts: impl Iterator<Item = &'a str>) -> Self {
        let mut library = Self {
            marks: Vec::new(),
            commands: Commands::default(),
        };
        let (mut apart, mut within, mut has_within) = (Vec::new(), Vec::new(), false);
        for script in scripts {
            for value in settings(script, "displayMath") {
                apart.extend(pairs(value, true).unwrap_or_default());
            }
            for value in settings(script, "inlineMath") {
                if let Some(pairs) = pairs(value, false) {
                    has_within = true;
                    within.extend(pairs);
                }
            }
            for value in settings(script, "delimiters") {
                let sides = sides(value);
                has_within |= !sides.is_empty();
                apart.extend(sides);
            }
            for name in ["macros", "Macros"] {
                for value in settings(script, name) {
                    library.learn(value);
                }
            }
        }
        // The first ones win.
        let usual = [
            ("$$", "$$", true),
            ("\\[", "\\]", true),
            ("\\(", "\\)", false),
            // Blogs at WordPress.com show pictures for these, unless something is wrong.
            ("$latex ", "$", false),
            ("$", "$", false),
        ];
        // A page that names others does not mean this one.
        let usual = usual
            .into_iter()
            .filter(|(open, ..)| *open != "$" || !has_within);
        let usual = usual.map(|(open, close, is_apart)| Marks {
            open: open.to_owned(),
            close: close.to_owned(),
            is_apart,
            is_named: open == "$latex ",
        });
        for marks in apart.into_iter().chain(within).chain(usual) {
            if !marks.open.trim().is_empty() && !marks.close.trim().is_empty() {
                library.marks.push(marks);
            }
        }
        library
            .marks
            .sort_by_key(|marks| std::cmp::Reverse(marks.open.len()));
        library
    }

    /// Learns the commands in `{name: "body", other: ["body", 1]}`.
    fn learn(&mut self, value: &str) {
        let mut reader = Reader { rest: value };
        let mut depth = 0;
        while let Some(part) = reader.next() {
            match part {
                Part::Sign('{' | '[' | '(') => depth += 1,
                Part::Sign('}' | ']' | ')') => depth -= 1,
                Part::Text(name) if depth == 1 => self.learn_one(&name, &mut reader),
                Part::Word(name) if depth == 1 => self.learn_one(name, &mut reader),
                _ => {}
            }
            if depth <= 0 {
                return;
            }
        }
    }

    fn learn_one(&mut self, name: &str, reader: &mut Reader) {
        let mut after = *reader;
        if after.next() != Some(Part::Sign(':')) {
            return;
        }
        *reader = after;
        let name = name.strip_prefix('\\').unwrap_or(name);
        // A script can also put a text together, which cannot be known without running it.
        let is_whole = |after: Reader| {
            let next = { after }.next();
            matches!(next, Some(Part::Sign(',' | '}' | ']')))
        };
        let command = match after.next() {
            Some(Part::Text(body)) if is_whole(after) => {
                // KaTeX does not say how many texts there are.
                let inputs = (1..=9).rev().find(|n| body.contains(&format!("#{n}")));
                Command::new(body, inputs.unwrap_or(0))
            }
            Some(Part::Sign('[')) => {
                let Some(Part::Text(body)) = after.next().filter(|_| is_whole(after)) else {
                    return;
                };
                let mut command = Command::new(body, 0);
                while let Some(Part::Sign(',')) = after.next() {
                    match after.next() {
                        Some(Part::Word(number)) => command.inputs = number.parse().unwrap_or(0),
                        Some(Part::Text(text)) => command.default = Some(text),
                        _ => break,
                    }
                }
                command
            }
            _ => return,
        };
        self.commands.define(name, command);
    }
}

/// The values of a setting, each with everything that comes after it.
fn settings<'a>(script: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    let places = script.match_indices(name);
    places.filter_map(move |(index, _)| {
        let before = &script[..index];
        let line = before.rsplit('\n').next().unwrap_or(before);
        if before.ends_with(|c: char| c.is_alphanumeric()) || line.trim_start().starts_with("//") {
            return None;
        }
        let after = script[index + name.len()..].trim_start_matches(['"', '\'']);
        let value = after.trim_start().strip_prefix([':', '='])?.trim_start();
        value.starts_with(['[', '{']).then_some(value)
    })
}

/// Reads `[["$", "$"], ["\\(", "\\)"]]`, also with something around it.
fn pairs(value: &str, is_apart: bool) -> Option<Vec<Marks>> {
    let texts = Reader { rest: value }.until_closed();
    let texts = texts.into_iter().filter_map(|part| match part {
        Part::Text(text) if text != "[+]" && text != "[-]" => Some(text),
        _ => None,
    });
    let texts: Vec<_> = texts.collect();
    let (pairs, rest) = texts.as_chunks();
    let marks = pairs.iter().map(|[open, close]| Marks {
        open: open.clone(),
        close: close.clone(),
        is_apart,
        is_named: true,
    });
    rest.is_empty().then(|| marks.collect())
}

/// Reads `[{left: "$$", right: "$$", display: true}]`.
fn sides(value: &str) -> Vec<Marks> {
    let mut all: Vec<Marks> = Vec::new();
    let mut parts = Reader { rest: value }.until_closed().into_iter();
    while let Some(part) = parts.next() {
        let name = match &part {
            Part::Text(name) => name,
            Part::Word(name) => *name,
            Part::Sign(_) => continue,
        };
        if !matches!(name, "left" | "right" | "display") {
            continue;
        }
        parts.next();
        let is_not = parts.as_slice().first() == Some(&Part::Sign('!'));
        if is_not {
            parts.next();
        }
        match (name, parts.next()) {
            ("left", Some(Part::Text(open))) => all.push(Marks {
                open,
                close: String::new(),
                is_apart: false,
                is_named: true,
            }),
            ("right", Some(Part::Text(close))) => {
                if let Some(marks) = all.last_mut() {
                    marks.close = close;
                }
            }
            ("display", Some(Part::Word(value))) => {
                if let Some(marks) = all.last_mut() {
                    // Programs that make scripts smaller write `!0`.
                    marks.is_apart = value == if is_not { "0" } else { "true" };
                }
            }
            _ => {}
        }
    }
    all
}

/// Part of a script.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part<'a> {
    Text(String),
    /// A name or a number.
    Word(&'a str),
    Sign(char),
}

#[derive(Clone, Copy)]
struct Reader<'a> {
    rest: &'a str,
}

impl<'a> Reader<'a> {
    /// The parts of the list that starts here.
    fn until_closed(&mut self) -> Vec<Part<'a>> {
        // No page needs more.
        const MOST: usize = 500;
        let mut depth = 0;
        let mut parts = Vec::new();
        while let Some(part) = self.next()
            && parts.len() < MOST
        {
            match part {
                Part::Sign('{' | '[') => depth += 1,
                Part::Sign('}' | ']') => depth -= 1,
                _ => {}
            }
            parts.push(part);
            if depth <= 0 {
                break;
            }
        }
        parts
    }

    fn next(&mut self) -> Option<Part<'a>> {
        loop {
            self.rest = self.rest.trim_start();
            if let Some(comment) = self.rest.strip_prefix("//") {
                self.rest = comment.split_once('\n')?.1;
            } else if let Some(comment) = self.rest.strip_prefix("/*") {
                self.rest = comment.split_once("*/")?.1;
            } else {
                break;
            }
        }
        if let Some(rest) = self.rest.strip_prefix("String.raw`") {
            let text;
            (text, self.rest) = rest.split_once('`')?;
            return Some(Part::Text(text.to_owned()));
        }
        let first = self.rest.chars().next()?;
        if matches!(first, '"' | '\'' | '`') {
            return self.text(first).map(Part::Text);
        }
        let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
        let length = self.rest.len() - self.rest.trim_start_matches(is_name).len();
        let part;
        (part, self.rest) = self.rest.split_at(length.max(first.len_utf8()));
        Some(match length {
            0 => Part::Sign(first),
            _ => Part::Word(part),
        })
    }

    /// Reads a text in quotes.
    fn text(&mut self, quote: char) -> Option<String> {
        let mut text = String::new();
        let mut chars = self.rest[1..].chars();
        loop {
            match chars.next()? {
                '\\' => match chars.next()? {
                    'n' | 'r' | 't' | '\n' => text.push(' '),
                    kind @ ('u' | 'x') => {
                        let length = if kind == 'u' { 4 } else { 2 };
                        let code = chars.as_str().get(..length)?;
                        text.push(char::from_u32(u32::from_str_radix(code, 16).ok()?)?);
                        chars = chars.as_str()[length..].chars();
                    }
                    c => text.push(c),
                },
                c if c == quote => break,
                c => text.push(c),
            }
        }
        self.rest = chars.as_str();
        Some(text)
    }
}
