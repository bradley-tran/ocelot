//! How languages write dates and numbers, and what they call countries and more, for scripts.

/// Has a line for each language, and a few more for what all of them need. `web/languages.mjs` makes it.
const LANGUAGES: &str = include_str!("web/languages.json");

/// Has a line for each language with the names of countries, languages and more. `web/names.mjs` makes it.
const NAMES: &str = include_str!("web/names.json");

/// The names and the texts of all lines.
fn lines(text: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    text.lines().filter_map(|line| {
        let (name, text) = line.trim_start().strip_prefix('"')?.split_once("\": ")?;
        Some((name, text.trim_end_matches(',')))
    })
}

/// What there is to know about a language, or one in a country, such as `pt` or `pt-PT`, as JSON.
pub fn look(name: &str) -> Option<&'static str> {
    let mut lines = lines(LANGUAGES);
    lines.find_map(|(other, text)| (other == name).then_some(text))
}

/// The names of countries and more in a language, or in one in a country, as JSON.
pub fn naming(language: &str) -> Option<&'static str> {
    let mut lines = lines(NAMES);
    lines.find_map(|(other, text)| (other == language).then_some(text))
}

/// All languages, and those in countries that have something of their own.
#[cfg(test)]
pub fn names() -> Vec<&'static str> {
    let shared = ["decimals", "digits", "plurals", "weeks", "zones"];
    lines(LANGUAGES)
        .map(|(name, _)| name)
        .filter(|name| !shared.contains(name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_found_by_name() {
        assert!(look("vi").is_some_and(|text| {
            text.starts_with("{\"parent\":\"en-001\"")
                && text.contains("Thứ Hai")
                && text.ends_with('}')
        }));
        assert!(look("pt-PT").is_some_and(|text| text.starts_with("{\"parent\":\"pt\"")));
        // This country has nothing of its own.
        assert_eq!(look("vi-VN"), None);
        assert_eq!(look("xx"), None);
        assert!(look("digits").is_some_and(|text| text.contains("٠١٢٣٤٥٦٧٨٩")));
        assert!(names().len() > 300);
        assert!(naming("vi").is_some_and(|text| text.contains("|DE=Đức|")));
        assert_eq!(naming("vi-VN"), None);
    }
}
