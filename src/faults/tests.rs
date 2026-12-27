use super::*;

/// Whether the text is as the pattern wants it, or nothing for a pattern without effect.
fn fits(pattern: &str, text: &str) -> Option<bool> {
    Pattern::new(pattern).map(|pattern| pattern.fits(text))
}

#[test]
fn patterns_are_about_the_whole_text() {
    let good = [
        ("[A-Za-z]{3}", "abc"),
        ("a|bc", "bc"),
        (r"\d{5}(-\d{4})?", "12345-6789"),
        (r"[\w\-.]+", "a_b-c.d"),
        (r"[\p{L} ]+", "Hà Nội"),
        (r"[\u{e0}-\u00ff]", "é"),
        (r"[^\s@]+@[^\s@]+\.[a-z]{2,}", "a@b.test"),
        (r"(?=.*\d)(?=.*[a-z])(?!.*\s).{8,}", "abcdefg1"),
        (r"^(?=[^\(]*[\(][\)])[\(\)]+$", "()"),
        (r"https?:\/\/.+", "https://a.test"),
        (r"a\b.+\B", "a é"),
    ];
    for (pattern, text) in good {
        assert_eq!(fits(pattern, text), Some(true), "{pattern}");
    }
    let bad = [
        ("[A-Za-z]{3}", "abcd"),
        ("a|bc", "abc"),
        (r"\d", "\u{663}"),
        (r"[\w]", "é"),
        (r"(?=.*\d)(?=.*[a-z]).{8,}", "abcdefgh"),
        (r"(?=.*\d)(?=.*[a-z]).{8,}", "abcde1"),
        (r"(?!.*\s).{3}", "a b"),
        ("(?=a|b)..", "cd"),
    ];
    for (pattern, text) in bad {
        assert_eq!(fits(pattern, text), Some(false), "{pattern}");
    }
}

#[test]
fn patterns_that_browsers_do_not_accept_have_no_effect() {
    let nonsense = [
        "[a-z", "a)", "]", "[a-]", "[-a]", "[+-]", r"[\w-]", r"[\w-.]", "[a-c-e]", "[(]", "[{]",
        "[a|b]", "[a--b]", "[&&]", "[!!]", r"\-", r"\@", r"\a", "*", "\\",
    ];
    // Ocelot does not know these.
    let unknown = [r"(a)\1", "a(?=b)b", "(?=a)a|b"];
    for pattern in nonsense.into_iter().chain(unknown) {
        assert_eq!(fits(pattern, "x"), None, "{pattern}");
    }
}

#[test]
fn addresses_of_mailboxes_have_two_parts() {
    let good = ["a@b", "a.b+c@d-e.test", "é@ü.test", "'@b"];
    assert_eq!(good.map(is_email), [true; 4]);
    let bad = [
        "a", "@", "a@", "@b", "a@b@c", "a b@c", "a@b.", "a@.b", "a@-b", "a@b-.c", "a@b_c", "(a)@b",
        "a,b@c",
    ];
    assert_eq!(bad.map(is_email), [false; 13]);
    assert!(!is_email(&format!("a@{}", "b".repeat(64))));
}
