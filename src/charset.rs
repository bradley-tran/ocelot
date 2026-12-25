//! Reads text in all the ways in which sites store letters.

use std::borrow::Cow;

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252, X_USER_DEFINED};
use url::Url;

/// Which bytes stand for which letters.
pub type Charset = &'static Encoding;

/// What a server says with its content type, such as `text/html; charset=utf-8`.
pub fn of_type(content_type: &str) -> Option<Charset> {
    Encoding::for_label(label(content_type)?.as_bytes())
}

/// Whether a file can be text. Other files have zeros at the start, but so has text in which every
/// letter takes two bytes.
pub fn is_text(bytes: &[u8], server: Option<Charset>) -> bool {
    let marked = Encoding::for_bom(bytes).map(|(charset, _)| charset);
    let is_wide = marked.or(server).is_some_and(is_wide);
    is_wide || !bytes[..bytes.len().min(4096)].contains(&0)
}

/// How the letters of a page are stored. The server knows best, then the page itself. If neither of
/// them says anything, the letters have to show it.
pub fn of_page(bytes: &[u8], server: Option<Charset>, kind: &str, site: &Url) -> Charset {
    if let Some((charset, _)) = Encoding::for_bom(bytes) {
        return charset;
    }
    if let Some(charset) = server {
        return charset;
    }
    let is_xml = kind.ends_with("xml");
    // The names of elements and character sets are the same in all character sets.
    let text = encoding_rs::mem::decode_latin1(bytes);
    let declared = match kind {
        "" | "text/html" => in_html(&text).or_else(|| in_xml(&text)),
        _ if is_xml => in_xml(&text),
        _ => None,
    };
    match declared {
        // These cannot be right, or nobody could have read this far.
        Some(charset) if is_wide(charset) => UTF_8,
        Some(charset) if charset == X_USER_DEFINED => WINDOWS_1252,
        Some(charset) => charset,
        None if is_xml => UTF_8,
        None => guess(bytes, site),
    }
}

/// Reads a script or something else that belongs to a page. If the server does not say how, it is
/// like the page.
pub fn read<'a>(bytes: &'a [u8], content_type: &str, page: Charset) -> Cow<'a, str> {
    of_type(content_type).unwrap_or(page).decode(bytes).0
}

/// Changes a stylesheet to UTF-8, unless Blitz can read it as it is.
pub fn convert_style<'a>(bytes: &'a [u8], content_type: &str, page: Charset) -> Cow<'a, [u8]> {
    // Blitz follows the mark at the start of a file, and then this rule.
    let rule = bytes.strip_prefix(b"@charset \"");
    let charset = match (of_type(content_type), rule) {
        (None, Some(_)) => return bytes.into(),
        (server, _) => server.unwrap_or(page),
    };
    if charset == UTF_8 && rule.is_none() {
        return bytes.into();
    }
    let (text, _, _) = charset.decode(bytes);
    format!("\u{feff}{text}").into_bytes().into()
}

/// What a page with this character set sends to a server in the query of an address.
pub fn encode_query(text: &str, page: Charset) -> Cow<'_, [u8]> {
    let (bytes, _, lacks_letters) = page.encode(text);
    if !lacks_letters {
        return bytes;
    }
    let mut query = Vec::new();
    for c in text.chars() {
        let mut letter = [0; 4];
        match page.encode(c.encode_utf8(&mut letter)) {
            (bytes, _, false) => query.extend_from_slice(&bytes),
            // Browsers send the character's number as HTML has it, which is `&#…;`.
            _ => query.extend_from_slice(format!("%26%23{}%3B", u32::from(c)).as_bytes()),
        }
    }
    query.into()
}

/// Whether every letter takes two bytes or more, even the ones in the names of elements.
fn is_wide(charset: Charset) -> bool {
    charset == UTF_16LE || charset == UTF_16BE
}

/// The name of the character set in a content type.
fn label(content_type: &str) -> Option<&str> {
    let lower = content_type.to_ascii_lowercase();
    lower.match_indices("charset").find_map(|(at, word)| {
        let rest = content_type[at + word.len()..].trim_start();
        let value = rest.strip_prefix('=')?.trim_start();
        match value.chars().next()? {
            quote @ ('"' | '\'') => value[1..].split(quote).next(),
            _ => value.split([';', ' ', '\t', '\n', '\r']).next(),
        }
    })
}

/// What the first line of an XML file says.
fn in_xml(text: &str) -> Option<Charset> {
    let (all, _) = attributes(text.trim_ascii_start().strip_prefix("<?xml")?);
    Encoding::for_label(value(&all, "encoding")?.as_bytes())
}

/// What a page says in a `<meta>` element before its body.
fn in_html(mut text: &str) -> Option<Charset> {
    while let Some(start) = text.find('<') {
        text = &text[start + 1..];
        if text.starts_with("!--") {
            // The dashes at the start can also be the ones at the end.
            text = &text[text[1..].find("-->")? + 4..];
            continue;
        }
        let end = text.find(|c: char| !c.is_ascii_alphanumeric());
        let (name, rest) = text.split_at(end.unwrap_or(text.len()));
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let (all, after) = attributes(rest);
        text = after;
        match name.to_ascii_lowercase().as_str() {
            "meta" => {
                if let Some(charset) = in_meta(&all) {
                    return Some(charset);
                }
            }
            // What looks like an element in there is none.
            name @ ("script" | "style" | "title") => {
                let is_end = |at: usize| {
                    let found = text.as_bytes().get(at + 2..at + 2 + name.len());
                    found.is_some_and(|found| found.eq_ignore_ascii_case(name.as_bytes()))
                };
                let end = text.match_indices("</").find(|(at, _)| is_end(*at));
                text = &text[end?.0..];
            }
            "body" => return None,
            _ => {}
        }
    }
    None
}

fn in_meta(attributes: &[(String, &str)]) -> Option<Charset> {
    let name = value(attributes, "charset").or_else(|| {
        value(attributes, "http-equiv")
            .filter(|kind| kind.trim().eq_ignore_ascii_case("content-type"))
            .and_then(|_| label(value(attributes, "content")?))
    });
    Encoding::for_label(name?.as_bytes())
}

fn value<'a>(attributes: &[(String, &'a str)], name: &str) -> Option<&'a str> {
    let found = attributes.iter().find(|(other, _)| other == name);
    found.map(|(_, value)| *value)
}

/// The attributes of an element whose name comes before the text, and what follows the element.
fn attributes(mut text: &str) -> (Vec<(String, &str)>, &str) {
    let is_space = |c: char| c.is_ascii_whitespace();
    let mut all = Vec::new();
    loop {
        text = text.trim_start_matches(|c| is_space(c) || c == '/');
        if text.is_empty() {
            return (all, text);
        }
        if let Some(after) = text.strip_prefix('>') {
            return (all, after);
        }
        let is_end = |c| is_space(c) || matches!(c, '=' | '/' | '>');
        let mut ends = text.char_indices().skip(1).filter(|(_, c)| is_end(*c));
        let (name, rest) = text.split_at(ends.next().map_or(text.len(), |(at, _)| at));
        let name = name.to_ascii_lowercase();
        let Some(rest) = rest.trim_start_matches(is_space).strip_prefix('=') else {
            all.push((name, ""));
            text = rest;
            continue;
        };
        let rest = rest.trim_start_matches(is_space);
        let (value, after) = match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => rest[1..].split_once(quote).unwrap_or((&rest[1..], "")),
            _ => {
                let end = rest.find(|c| is_space(c) || c == '>');
                rest.split_at(end.unwrap_or(rest.len()))
            }
        };
        all.push((name, value));
        text = after;
    }
}

/// The most likely character set for a text. Countries have their own, so the site matters too.
fn guess(bytes: &[u8], site: &Url) -> Charset {
    // Other character sets hardly ever look like this one.
    if std::str::from_utf8(bytes).is_ok() {
        return UTF_8;
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let country = site
        .domain()
        .and_then(|name| name.trim_end_matches('.').rsplit('.').next());
    detector.guess(country.map(str::as_bytes), Utf8Detection::Allow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &[u8], kind: &str) -> &'static str {
        let site = Url::parse("https://a.test/").unwrap();
        of_page(html, of_type(kind), kind.split(';').next().unwrap(), &site).name()
    }

    #[test]
    fn pages_say_how_to_read_them() {
        for (html, expected) in [
            ("<meta charset=shift_jis>", "Shift_JIS"),
            (
                "<!doctype html><HTML><Meta foo CHARSET = 'EUC-KR' />",
                "EUC-KR",
            ),
            (
                "<meta http-equiv='Content-Type' content='text/html; charset=windows-1251'>",
                "windows-1251",
            ),
            (
                "<meta content='text/html;charset=\"Big5\"' http-equiv=content-type>",
                "Big5",
            ),
            // The first one that makes sense counts.
            (
                "<meta charset=nonsense><meta charset=gb2312><meta charset=big5>",
                "GBK",
            ),
            ("<meta name=x content='charset=big5'>", "UTF-8"),
            // Only elements count.
            (
                "<!-- <meta charset=big5> --><!--><meta charset=koi8-r>",
                "KOI8-R",
            ),
            (
                "<script>'<meta charset=big5>'</SCRIPT ><meta charset=koi8-r>",
                "KOI8-R",
            ),
            ("<title><meta charset=big5></title>", "UTF-8"),
            ("<a title='<meta charset=big5>'>", "UTF-8"),
            ("<body><meta charset=big5>", "UTF-8"),
            ("<!-- <meta charset=big5>", "UTF-8"),
            ("<meta charset", "UTF-8"),
            ("<meta charset='big5", "Big5"),
            ("<", "UTF-8"),
            // A page that can be read like this is not stored in one of these.
            ("<meta charset=utf-16>", "UTF-8"),
            ("<meta charset=x-user-defined>", "windows-1252"),
            ("<?xml version='1.0' encoding='euc-jp'?><p>", "EUC-JP"),
            (
                "<?xml version='1.0' encoding='euc-jp'?><meta charset=big5>",
                "Big5",
            ),
        ] {
            assert_eq!(page(html.as_bytes(), "text/html"), expected, "{html}");
        }
        let xml = "<?xml version='1.0' encoding='euc-jp'?><meta charset='big5'/>";
        assert_eq!(page(xml.as_bytes(), "application/xhtml+xml"), "EUC-JP");
        assert_eq!(page(b"<meta charset=big5>", "text/plain"), "UTF-8");
    }

    #[test]
    fn servers_know_better_than_pages() {
        let html = b"<meta charset=big5>";
        for (kind, expected) in [
            ("text/html; charset=EUC-KR", "EUC-KR"),
            ("text/html;x=y; Charset=\"euc-kr\"", "EUC-KR"),
            ("text/html; charset = latin1 ", "windows-1252"),
            ("text/html; charset=", "Big5"),
            ("text/html; charset=what", "Big5"),
            ("text/html; charset", "Big5"),
        ] {
            assert_eq!(page(html, kind), expected, "{kind}");
        }
        // A mark at the start is even better.
        let marked = b"\xef\xbb\xbf<meta charset=big5>";
        assert_eq!(page(marked, "text/html; charset=euc-kr"), "UTF-8");
        assert_eq!(page(b"\xff\xfeH\0i\0", "text/plain"), "UTF-16LE");
    }

    #[test]
    fn letters_show_how_they_are_stored() {
        let russian = "Съешь же ещё этих мягких французских булок, да выпей чаю";
        let japanese = "いろはにほへと ちりぬるを わかよたれそ つねならむ カタカナ 漢字";
        let german = "Zwölf Boxkämpfer jagen Viktor quer über den großen Sylter Deich";
        for (text, name) in [
            (russian, "windows-1251"),
            (russian, "KOI8-U"),
            (japanese, "Shift_JIS"),
            (japanese, "EUC-JP"),
            (german, "windows-1252"),
            (german, "UTF-8"),
            (japanese, "UTF-8"),
        ] {
            let charset = Encoding::for_label(name.as_bytes()).unwrap();
            let (bytes, _, _) = charset.encode(text);
            assert_eq!(page(&bytes, "text/html"), name);
            assert_eq!(page(&bytes, "text/plain"), name);
        }
        for site in [
            "http://1.2.3.4/",
            "http://[::1]/",
            "http://x./",
            "file:///a",
        ] {
            guess(b"\xe4", &Url::parse(site).unwrap());
        }
    }

    #[test]
    fn stylesheets_become_readable() {
        let koi8 = Encoding::for_label(b"koi8-r").unwrap();
        let style = |text: &[u8], kind: &str, page| convert_style(text, kind, page).into_owned();
        let read = "\u{feff}a{content:\"да\"}".as_bytes();
        let stored = b"a{content:\"\xc4\xc1\"}";
        assert_eq!(style(stored, "text/css", koi8), read);
        assert_eq!(style(stored, "text/css;charset=koi8-r", UTF_8), read);
        assert_eq!(style(stored, "text/css", UTF_8), stored);
        // Blitz reads this rule itself, but the server knows better.
        let rule = b"@charset \"big5\";a{}";
        assert_eq!(style(rule, "text/css", koi8), rule);
        let read = "\u{feff}@charset \"big5\";a{}".as_bytes();
        assert_eq!(style(rule, "text/css;charset=utf-8", koi8), read);
        // A mark at the start counts most of all.
        let marked = "\u{feff}a{content:\"да\"}".as_bytes();
        assert_eq!(style(marked, "text/css", koi8), marked);
    }

    #[test]
    fn addresses_have_the_letters_of_the_page() {
        let query = |text: &str| encode_query(text, WINDOWS_1252).into_owned();
        assert_eq!(query("größe"), b"gr\xf6\xdfe");
        assert_eq!(query("ö&я=1"), b"\xf6&%26%231103%3B=1");
        assert_eq!(&*encode_query("я", UTF_16LE), "я".as_bytes());
    }
}
