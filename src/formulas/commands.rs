//! Commands that pages define themselves for their formulas.

use std::collections::HashMap;

/// The commands of a page, by their names without the backslash.
#[derive(Default)]
pub struct Commands {
    known: HashMap<String, Command>,
    /// How many commands were read so far.
    count: usize,
}

/// What a command stands for.
#[derive(Clone)]
pub struct Command {
    pub body: String,
    /// How many texts it takes. The body has them as `#1` and so on.
    pub inputs: usize,
    /// The first of them if it is left out. Otherwise it is in brackets.
    pub default: Option<String>,
    /// Whether the commands in its body have the meaning that they had before the page changed it.
    is_original: bool,
}

impl Command {
    pub fn new(body: impl Into<String>, inputs: usize) -> Self {
        Self {
            body: body.into(),
            inputs,
            default: None,
            is_original: false,
        }
    }
}

impl Commands {
    pub fn define(&mut self, name: &str, command: Command) {
        self.known.insert(name.to_owned(), command);
    }

    /// Writes out the page's own commands in a formula, and leaves out comments. Also learns the commands that
    /// the formula defines, which the ones after it can use. Gives nothing if this does not work.
    pub fn write_out(&mut self, tex: &str) -> Option<String> {
        // Commands can stand for more and more of others, without an end.
        const MOST: usize = 2_000;
        const MOST_ON_A_PAGE: usize = 200_000;
        const LONGEST: usize = 1 << 16;
        let mut done = String::new();
        let mut rest = tex.to_owned();
        for _ in 0..MOST {
            self.count += 1;
            if self.count > MOST_ON_A_PAGE {
                return None;
            }
            let Some(next) = rest.find(['\\', '%']) else {
                add(&mut done, &rest);
                return Some(done);
            };
            add(&mut done, &rest[..next]);
            let after = &rest[next..];
            let Some((name, after)) = command(after) else {
                // A comment, unless it is all there is.
                match after.split_once('\n') {
                    Some((_, after)) => rest = after.to_owned(),
                    None => {
                        done.push_str(after);
                        return Some(done);
                    }
                }
                continue;
            };
            if let Some(after) = self.learn(name, after) {
                rest = after?.to_owned();
                continue;
            }
            let Some(known) = self.known.get(name) else {
                add(&mut done, &rest[next..rest.len() - after.len()]);
                rest = after.to_owned();
                continue;
            };
            let (body, after) = known.with_inputs(after)?;
            if done.len() + body.len() + after.len() > LONGEST {
                return None;
            }
            if known.is_original {
                add(&mut done, &body);
                rest = after.to_owned();
            } else {
                let mut body = body;
                add(&mut body, after);
                rest = body;
            }
        }
        None
    }

    /// Learns a command if this one defines it, and gives what comes after that.
    fn learn<'a>(&mut self, name: &str, rest: &'a str) -> Option<Option<&'a str>> {
        match name {
            "newcommand" | "renewcommand" | "providecommand" => {
                Some(self.learn_new(rest, name == "providecommand"))
            }
            "DeclareMathOperator" => Some(self.learn_operator(rest)),
            "def" | "gdef" => Some(self.learn_plain(rest)),
            "let" => Some(self.learn_same(rest)),
            _ => None,
        }
    }

    /// Reads `{\name}[inputs][default]{body}`.
    fn learn_new<'a>(&mut self, rest: &'a str, is_spare: bool) -> Option<&'a str> {
        let (name, rest) = new_name(skip(rest, '*'))?;
        let (inputs, rest) = bracketed(rest).unwrap_or(("0", rest));
        let (default, rest) = match bracketed(rest) {
            Some((default, rest)) => (Some(default.to_owned()), rest),
            None => (None, rest),
        };
        let (body, rest) = input(rest)?;
        let command = Command {
            default,
            ..Command::new(body, inputs.trim().parse().ok()?)
        };
        if !is_spare || !self.known.contains_key(name) {
            self.define(name, command);
        }
        Some(rest)
    }

    /// Reads `{\name}{text}`.
    fn learn_operator<'a>(&mut self, rest: &'a str) -> Option<&'a str> {
        let after = skip(rest, '*');
        let star = if after.len() < rest.trim_start().len() {
            "*"
        } else {
            ""
        };
        let (name, rest) = new_name(after)?;
        let (text, rest) = input(rest)?;
        self.define(
            name,
            Command::new(format!("\\operatorname{star}{{{text}}}"), 0),
        );
        Some(rest)
    }

    /// Reads `\name#1#2{body}`.
    fn learn_plain<'a>(&mut self, rest: &'a str) -> Option<&'a str> {
        let (name, mut rest) = command(rest.trim_start())?;
        let mut inputs = 0;
        while let Some(after) = rest.strip_prefix(&format!("#{}", inputs + 1)) {
            (rest, inputs) = (after, inputs + 1);
        }
        let (body, rest) = braced(rest.trim_start())?;
        self.define(name, Command::new(body, inputs));
        Some(rest)
    }

    /// Reads `\name=\other`.
    fn learn_same<'a>(&mut self, rest: &'a str) -> Option<&'a str> {
        let (name, rest) = command(rest.trim_start())?;
        let rest = skip(rest, '=').trim_start();
        let (body, after) = input(rest)?;
        let other = command(rest).and_then(|(other, _)| self.known.get(other));
        let command = match other {
            Some(other) => other.clone(),
            None => Command {
                is_original: true,
                ..Command::new(body, 0)
            },
        };
        self.define(name, command);
        Some(after)
    }
}

impl Command {
    /// The body with the texts that come after the command, and what is left of them.
    fn with_inputs<'a>(&self, mut rest: &'a str) -> Option<(String, &'a str)> {
        let mut inputs = Vec::new();
        for index in 0..self.inputs {
            let default = self.default.as_deref().filter(|_| index == 0);
            let text;
            (text, rest) = match (default, bracketed(rest)) {
                (Some(_), Some(found)) => found,
                (Some(default), None) => (default, rest),
                (None, _) => input(rest)?,
            };
            inputs.push(text);
        }
        let mut body = String::new();
        let mut left = &*self.body;
        while let Some(next) = left.find(['\\', '#']) {
            let length = match command(&left[next..]) {
                // This can be the sign itself, which is no input.
                Some((name, _)) => 1 + name.len(),
                None => {
                    let number = left[next + 1..].chars().next()?.to_digit(10)?;
                    add(&mut body, &left[..next]);
                    add(&mut body, inputs.get((number as usize).checked_sub(1)?)?);
                    left = &left[next + 2..];
                    continue;
                }
            };
            add(&mut body, &left[..next + length]);
            left = &left[next + length..];
        }
        add(&mut body, left);
        Some((body, rest))
    }
}

/// Adds a text, without making the name of the command before it longer.
fn add(text: &mut String, more: &str) {
    let is_letter = |c: char| c.is_ascii_alphabetic();
    let name = text.trim_end_matches(is_letter);
    if more.starts_with(is_letter) && name.len() < text.len() && name.ends_with('\\') {
        text.push(' ');
    }
    text.push_str(more);
}

/// The name of the command that a text starts with, and what comes after it.
pub fn command(text: &str) -> Option<(&str, &str)> {
    let name = text.strip_prefix('\\')?;
    let after = name.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let length = match name.len() - after.len() {
        0 => name.chars().next()?.len_utf8(),
        letters => letters,
    };
    Some(name.split_at(length))
}

/// What is in the braces that a text starts with, and what comes after them.
pub fn braced(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix('{')?;
    let end = end(inner, "}")?;
    Some((&inner[..end], &inner[end + 1..]))
}

/// The same for brackets.
fn bracketed(text: &str) -> Option<(&str, &str)> {
    let inner = text.trim_start().strip_prefix('[')?;
    let end = end(inner, "]")?;
    Some((&inner[..end], &inner[end + 1..]))
}

/// Where a sign is that is not in braces.
pub fn end(text: &str, sign: &str) -> Option<usize> {
    let mut depth = 0;
    let mut is_escaped = false;
    for (index, c) in text.char_indices() {
        if is_escaped {
            is_escaped = false;
            continue;
        }
        if depth == 0 && text[index..].starts_with(sign) {
            return Some(index);
        }
        match c {
            '\\' => is_escaped = true,
            '{' => depth += 1,
            '}' => depth = i32::max(depth - 1, 0),
            _ => {}
        }
    }
    None
}

/// What a command takes: something in braces, another command or a single sign.
fn input(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    if let Some((_, after)) = command(text) {
        return Some(text.split_at(text.len() - after.len()));
    }
    let first = text.chars().next()?;
    match first {
        '{' => braced(text),
        '}' => None,
        _ => Some(text.split_at(first.len_utf8())),
    }
}

/// The name of a new command, which can be in braces.
fn new_name(text: &str) -> Option<(&str, &str)> {
    let (name, rest) = input(text)?;
    Some((command(name.trim())?.0, rest))
}

fn skip(text: &str, sign: char) -> &str {
    let text = text.trim_start();
    text.strip_prefix(sign).unwrap_or(text)
}
