//! Turns what a person types into an address, and an address into something a person can read.

use std::path::Path;

use url::{Position, Url};

use crate::cell_font::{char_width, is_mark};

/// Accepts a full URL, a local file, or an address without `https://`.
pub fn parse(text: &str) -> Result<Url, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("No address given".into());
    }
    if Path::new(text).is_file()
        && let Ok(path) = std::fs::canonicalize(text)
    {
        return Url::from_file_path(path).map_err(|()| format!("Not a usable path: {text}"));
    }
    let full = if text.contains("://") {
        text.to_owned()
    } else {
        // Local servers rarely have a certificate.
        let is_local = ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
            text.strip_prefix(host)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
        });
        format!("{}://{text}", if is_local { "http" } else { "https" })
    };
    let url =
        Url::parse(&full).map_err(|error| format!("Not a valid address: {text} ({error})"))?;
    match url.scheme() {
        "http" | "https" | "file" => Ok(url),
        scheme => Err(format!("Cannot open {scheme}: addresses")),
    }
}

/// An address with letters where it has codes for them, such as `/Hà_Nội` for `/H%C3%A0_N%E1%BB%99i`.
/// Codes that keep it unambiguous stay, such as the ones for a space or a slash.
pub fn readable(url: &Url) -> String {
    let site = &url[..Position::BeforePath];
    let mut out = site.to_owned();
    let mut rest = &url[Position::BeforePath..];
    while let Some(start) = rest.find('%') {
        let (before, coded) = rest.split_at(start);
        out.push_str(before);
        let bytes: Vec<u8> = coded.as_bytes().chunks(3).map_while(decode).collect();
        if bytes.is_empty() {
            out.push('%');
            rest = &coded[1..];
            continue;
        }
        let mut codes = coded;
        let mut take = |count: usize| {
            let (taken, left) = codes.split_at(count * 3);
            codes = left;
            taken
        };
        for part in bytes.utf8_chunks() {
            for c in part.valid().chars() {
                let code = take(c.len_utf8());
                if is_readable(c, &out) {
                    out.push(c);
                } else {
                    out.push_str(code);
                }
            }
            out.push_str(take(part.invalid().len()));
        }
        rest = codes;
    }
    out + rest
}

/// An address for a person to change. It is only made readable if that leads back to the same one.
pub fn editable(url: &Url) -> String {
    let text = readable(url);
    if parse(&text).as_ref() == Ok(url) {
        text
    } else {
        url.to_string()
    }
}

/// Text with the bytes that its codes stand for.
pub fn percent_decode(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = rest.get(..3).and_then(decode);
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &rest[3..] } else { tail };
    }
    bytes
}

/// The byte that a code such as `%C3` stands for.
fn decode(code: &[u8]) -> Option<u8> {
    let [b'%', digits @ ..] = code else {
        return None;
    };
    let is_code = digits.len() == 2 && digits.iter().all(u8::is_ascii_hexdigit);
    let digits = std::str::from_utf8(digits).ok().filter(|_| is_code)?;
    u8::from_str_radix(digits, 16).ok()
}

/// Whether a character can be told apart from others after what comes before it.
fn is_readable(c: char, before: &str) -> bool {
    let is_blank =
        c.is_whitespace() || matches!(c, '\u{115F}' | '\u{2800}' | '\u{3164}' | '\u{FFA0}');
    let has_letter = || before.ends_with(|last: char| !last.is_ascii_punctuation());
    !c.is_ascii() && !is_blank && (char_width(c) > 0 || (is_mark(c) && has_letter()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(url: &str) -> String {
        readable(&Url::parse(url).unwrap())
    }

    #[test]
    fn addresses_can_be_read() {
        for (coded, expected) in [
            (
                "https://vi.wikipedia.org/wiki/H%C3%A0_N%E1%BB%99i?a=%C3%A9#%e7%8c%ab",
                "https://vi.wikipedia.org/wiki/Hà_Nội?a=é#猫",
            ),
            (
                "https://a.test/%E0%B9%84%E0%B8%97%E0%B8%A2",
                "https://a.test/ไทย",
            ),
            // Vowels and accents that are characters of their own.
            (
                "https://a.test/%E0%B8%81%E0%B8%B4/e%CC%81",
                "https://a.test/กิ/e\u{301}",
            ),
            (
                "https://a.test/plain?x=1&y=+",
                "https://a.test/plain?x=1&y=+",
            ),
        ] {
            assert_eq!(shown(coded), expected);
        }
    }

    #[test]
    fn codes_with_a_purpose_stay() {
        for address in [
            // A space, a slash, a percent sign, and letters that do not need a code.
            "https://a.test/a%20b%2Fc%25C3%41",
            // Not UTF-8, cut short, and not a code at all.
            "https://a.test/%E4%C3x%C3",
            "https://a.test/%C3%A?%zz%+1%",
            // Characters that cannot be seen, or that change the direction of what follows.
            "https://a.test/%C2%A0%E3%80%80%E2%80%8B%E2%80%AE%E2%A0%80%E3%85%A4%C2%85%EF%B8%8F",
            // A stroke through the slash before it.
            "https://a.test/%CC%B8",
            // The name of a site has to be recognized, whatever comes before it.
            "https://b.test%E2%88%95@a.test/",
            "https://xn--h-0ga.test/",
        ] {
            assert_eq!(shown(address), address);
        }
        assert_eq!(
            shown("https://a.test/%C3%A0%20%C3%A0%2F%C3"),
            "https://a.test/à%20à%2F%C3"
        );
    }

    #[test]
    fn a_readable_address_leads_to_the_same_page() {
        let same = |address: &str| {
            let url = Url::parse(address).unwrap();
            let text = editable(&url);
            assert_eq!(parse(&text).as_ref(), Ok(&url));
            text
        };
        assert_eq!(
            same("https://a.test/%C3%A0?%C3%A0#%C3%A0"),
            "https://a.test/à?à#à"
        );
        // Some servers may tell these from the usual codes.
        assert_eq!(same("https://a.test/%c3%a0"), "https://a.test/%c3%a0");
        same("file:///tmp/%C3%A0%20b.html");
    }
}
