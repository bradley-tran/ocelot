//! Turns what a person types into an address, and an address into something a person can read.

use std::net::Ipv4Addr;
use std::path::Path;

use url::{Position, Url};

use crate::cell_font::{char_width, is_mark};
use crate::files::full_path;

/// What a person wants who has typed something.
#[derive(PartialEq, Debug)]
pub enum Wish {
    Address(Url),
    /// To search the web for these words.
    Search(String),
}

/// Finds out what a person wants. Nothing that could be a secret, such as a password or the path
/// of a file, is taken for words that someone else gets to see.
pub fn understand(text: &str) -> Result<Wish, String> {
    let text = text.trim();
    if let Some(words) = text.strip_prefix('?') {
        return match words.trim() {
            "" => Err("No words given".into()),
            words => Ok(Wish::Search(words.to_owned())),
        };
    }
    let path = full_path(text);
    if path.is_file()
        && let Some(path) = path.to_str()
    {
        return parse(path).map(Wish::Address);
    }
    if ["/", "./", "../", "~/"]
        .iter()
        .any(|start| text.starts_with(start))
    {
        return Err(format!("There is no file named {text}"));
    }
    // These are whole addresses without slashes.
    const OTHERS: [&str; 5] = ["about", "data", "javascript", "mailto", "tel"];
    if !text.contains(char::is_whitespace)
        && let Some((scheme, _)) = text.split_once(':')
        && OTHERS.contains(&scheme.to_lowercase().as_str())
    {
        return Err(format!("Cannot open {scheme}: addresses"));
    }
    if text.is_empty() || is_address(text) {
        return parse(text).map(Wish::Address);
    }
    Ok(Wish::Search(text.to_owned()))
}

/// Whether a text looks more like an address than like words.
fn is_address(text: &str) -> bool {
    /// Endings that are only used in people's own networks.
    const LOCAL: [&str; 7] = [
        "home",
        "internal",
        "lan",
        "local",
        "localdomain",
        "localhost",
        "test",
    ];
    let is_scheme = |text: &str| {
        let is_part = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
        !text.is_empty() && text.chars().all(is_part)
    };
    if let Some((scheme, _)) = text.split_once("://") {
        return is_scheme(scheme);
    }
    let (site, path) = text.split_at(text.find(['/', '?', '#']).unwrap_or(text.len()));
    if site.contains(char::is_whitespace) {
        return false;
    }
    let host = match site.rsplit_once('@') {
        // This has a password, and not only the name of someone who gets mail.
        Some((user, _)) if user.contains(':') => return true,
        Some(_) => return false,
        None => site,
    };
    if host.starts_with('[') {
        return true;
    }
    let (host, has_port) = match host.rsplit_once(':') {
        Some((host, port)) => (host, port.parse::<u16>().is_ok()),
        None => (host, false),
    };
    if host.contains(':') {
        return false;
    }
    let host = host.strip_suffix('.').unwrap_or(host).to_lowercase();
    let Some((name, ending)) = host.rsplit_once('.') else {
        let has_letters = host.contains(char::is_alphabetic);
        return host == "localhost" || (has_letters && (has_port || path == "/"));
    };
    let is_known = || {
        let url = Url::parse(&format!("https://{host}")).ok()?;
        let ending = psl::suffix(url.host_str()?.as_bytes())?;
        Some(ending.is_known())
    };
    host.parse::<Ipv4Addr>().is_ok()
        || (!name.split('.').any(str::is_empty)
            && (LOCAL.contains(&ending) || is_known() == Some(true)))
}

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

/// What to paste somewhere else for a link: its address, or only who it is that gets a mail or a call.
/// Gives nothing if it only works on its own page.
pub fn portable(url: &Url) -> Option<String> {
    match url.scheme() {
        "javascript" | "blob" => None,
        "mailto" | "tel" if !url.path().is_empty() => Some(url.path().to_owned()),
        _ => Some(url.to_string()),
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
    fn words_are_not_addresses() {
        for (text, expected) in [
            ("example.com", "https://example.com/"),
            (" Example.com/a b ", "https://example.com/a%20b"),
            ("news.bbc.co.uk?x=1#y", "https://news.bbc.co.uk/?x=1#y"),
            ("example.com:8080", "https://example.com:8080/"),
            ("hànội.vn", "https://hànội.vn/"),
            ("localhost:3000/x", "http://localhost:3000/x"),
            ("127.0.0.1", "http://127.0.0.1/"),
            ("192.168.1.1/admin", "https://192.168.1.1/admin"),
            ("[::1]:80", "http://[::1]/"),
            // Computers in people's own networks.
            ("nas/", "https://nas/"),
            ("nas:8080", "https://nas:8080/"),
            ("printer.lan", "https://printer.lan/"),
            ("http://nas/a b", "http://nas/a%20b"),
            // Passwords must not get to a search engine.
            ("me:secret@files", "https://me:secret@files/"),
        ] {
            let url = Url::parse(expected).unwrap();
            assert_eq!(understand(text), Ok(Wish::Address(url)), "{text}");
        }
        for text in [
            "margay",
            "margay cat",
            "node.js",
            "3.14",
            "v1.2.3",
            "and/or",
            "std::vector",
            "c++",
            "16:9",
            "what?",
            "...",
            ".net",
            "me@example.com",
            "is example.com down",
            "how does http://example.com work",
            "about: a boy",
            "Hà Nội",
        ] {
            let words = Wish::Search(text.to_owned());
            assert_eq!(understand(text), Ok(words), "{text}");
        }
        // A question mark says that these are words.
        for (text, words) in [("?example.com", "example.com"), (" ? /etc", "/etc")] {
            let words = Wish::Search(words.to_owned());
            assert_eq!(understand(text), Ok(words));
        }
    }

    #[test]
    fn some_texts_are_neither_words_nor_addresses() {
        for (text, problem) in [
            ("", "No address given"),
            ("? ", "No words given"),
            (
                "/home/me/diary.html",
                "There is no file named /home/me/diary.html",
            ),
            ("~/no such file", "There is no file named ~/no such file"),
            ("../x", "There is no file named ../x"),
            ("ftp://a.test/", "Cannot open ftp: addresses"),
            ("mailto:me@example.com", "Cannot open mailto: addresses"),
            ("javascript:alert(1)", "Cannot open javascript: addresses"),
        ] {
            assert_eq!(understand(text), Err(problem.to_owned()));
        }
        assert!(understand("https://").is_err());
        let file = std::env::current_exe().unwrap();
        let url = Url::from_file_path(std::fs::canonicalize(&file).unwrap()).unwrap();
        let found = understand(file.to_str().unwrap());
        assert_eq!(found, Ok(Wish::Address(url)));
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
    fn links_are_copied_as_people_need_them() {
        for (address, expected) in [
            (
                "https://a.test/à b?c=d#e",
                Some("https://a.test/%C3%A0%20b?c=d#e"),
            ),
            ("mailto:me@a.test?subject=Hi", Some("me@a.test")),
            // Links that let people choose who to write to have no address.
            ("mailto:?body=x", Some("mailto:?body=x")),
            ("tel:+49-30-1234", Some("+49-30-1234")),
            ("magnet:?xt=urn:x", Some("magnet:?xt=urn:x")),
            // A real end of the line would run a command as soon as somebody pastes it into a terminal.
            ("mailto:a%0Als", Some("a%0Als")),
            ("javascript:void(0)", None),
            ("blob:https://a.test/1", None),
        ] {
            let url = Url::parse(address).unwrap();
            assert_eq!(portable(&url).as_deref(), expected);
        }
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
