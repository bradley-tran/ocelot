//! Finds fonts of the computer for the letters that the user fills in on a PDF. The process of the PDF can open no files, so
//! Ocelot sends it what it needs.

use std::fmt::Write;
use std::process::{Command, Stdio};

use crate::wire::{Font, FontClass, FontStyle, FontWish};

/// The program that knows all fonts. Every desktop has it.
const FINDER: &str = "fc-match";
/// So many letters are enough to find the right font.
const MOST_LETTERS: usize = 200;
/// Files that are larger than this are not worth the wait.
const LARGEST: u64 = 64 << 20;

/// The font that fits best, or nothing if the program is missing.
pub fn find(wish: &FontWish) -> Option<Font> {
    let mut finder = Command::new(FINDER);
    finder
        .args(["-f", "%{file}\n%{index}", &pattern(wish)])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let found = finder.output().ok()?;
    let found = String::from_utf8(found.stdout).ok()?;
    let (file, index) = found.split_once('\n')?;
    if std::fs::metadata(file).ok()?.len() > LARGEST {
        return None;
    }
    Some(Font {
        data: std::fs::read(file).ok()?,
        // The rest of the number is for fonts that come in several weights.
        index: index.trim().parse::<u32>().ok()? & 0xFFFF,
    })
}

/// Describes a font as that program wants it. Forms mostly use the first names, and many fonts have the same widths.
fn pattern(wish: &FontWish) -> String {
    let FontStyle {
        class,
        is_bold,
        is_italic,
    } = wish.style;
    let mut pattern = match class {
        FontClass::Sans => r"Helvetica,Arial,sans\-serif",
        FontClass::Serif => "Times,Times New Roman,serif",
        FontClass::Fixed => "Courier,Courier New,monospace",
    }
    .to_owned();
    pattern.push_str(if is_bold { ":bold" } else { ":medium" });
    pattern.push_str(if is_italic { ":italic" } else { ":roman" });
    pattern.push_str(":scalable=true:variable=false:color=false");
    for (index, letter) in wish.letters.chars().take(MOST_LETTERS).enumerate() {
        let start = if index == 0 { ":charset=" } else { " " };
        let _ = write!(pattern, "{start}{:x}", u32::from(letter));
    }
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_part_of_the_question() {
        let wish = |letters: &str| FontWish {
            style: FontStyle::default(),
            letters: letters.into(),
        };
        assert!(pattern(&wish("")).ends_with("color=false"));
        assert!(pattern(&wish("ễơ")).ends_with(":charset=1ec5 1a1"));
    }
}
