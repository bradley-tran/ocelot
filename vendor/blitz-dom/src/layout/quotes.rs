//! Ocelot: the quotation marks of each language, from the Unicode Common Locale Data Repository
//! (<https://www.unicode.org/copyright.html>) by way of Firefox.

/// The outer pair and the one inside of it
pub(crate) type Marks = [char; 4];

const OTHERS: Marks = ['“', '”', '‘', '’'];

const LANGUAGES: [(&str, Marks); 25] = [
    ("agq ff", ['„', '”', '‚', '’']),
    (
        "am az-arab az-cyrl fa fr-ch gsw jgo kkj mzn rm sdh",
        ['«', '»', '‹', '›'],
    ),
    ("ar lld ms-arab syr ur", ['”', '“', '’', '‘']),
    (
        "ast blo bm br ca cv dyo el es-us eu ewo ie it kab kk lij mg mua nnh pms pt-pt sc sg ti",
        ['«', '»', '“', '”'],
    ),
    ("bas be bua ky ru sah tyv uk", ['«', '»', '„', '“']),
    ("bg lt sgs", ['„', '“', '„', '“']),
    (
        "bs-cyrl cs de dsb et hr hsb is lb luy mk sk sl",
        ['„', '“', '‚', '‘'],
    ),
    ("bs", ['„', '”', '‘', '’']),
    ("dua ksf no nb nn rw", ['«', '»', '‘', '’']),
    ("eo", ['“', '”', '«', '»']),
    ("fi he lag rn sn sv", ['”', '”', '’', '’']),
    ("fr-ca", ['«', '»', '”', '“']),
    ("fr hy yav", ['«', '»', '«', '»']),
    ("hu", ['„', '”', '»', '«']),
    ("ia ti-er tn", ['‘', '’', '“', '”']),
    ("ja yue zh-hant zh-tw zh-hk zh-mo", ['「', '」', '『', '』']),
    ("ka", ['„', '“', '«', '»']),
    ("kk-arab", ['»', '«', '›', '‹']),
    ("nl", ['‘', '’', '‘', '’']),
    ("nmg pl ro", ['„', '”', '«', '»']),
    ("shi zgh", ['«', '»', '„', '”']),
    ("sr", ['„', '”', '’', '’']),
    ("st", ['“', '’', '“', '”']),
    ("tk", ['“', '”', '“', '”']),
    ("uz", ['“', '”', '’', '‘']),
];

/// The marks for a text in a language, which can also name a script or a country.
pub(crate) fn marks_of(language: Option<&str>) -> Marks {
    let language = language.unwrap_or_default().to_ascii_lowercase();
    let (main, more) = language.split_once('-').unwrap_or((&language, ""));
    let find = |name: &str| {
        let mut all = LANGUAGES.iter();
        all.find(|(names, _)| names.split(' ').any(|it| it == name))
            .map(|(_, marks)| *marks)
    };
    let mut more = more.split('-').filter(|part| !part.is_empty());
    let exact = more.find_map(|part| find(&format!("{main}-{part}")));
    exact.or_else(|| find(main)).unwrap_or(OTHERS)
}

#[cfg(test)]
mod tests {
    use super::marks_of;

    #[test]
    fn languages_have_their_own_marks() {
        for (language, marks) in [
            (None, "“”‘’"),
            (Some(""), "“”‘’"),
            (Some("vi"), "“”‘’"),
            (Some("de"), "„“‚‘"),
            (Some("DE-at"), "„“‚‘"),
            (Some("fr"), "«»«»"),
            (Some("fr-CH"), "«»‹›"),
            (Some("zh-CN"), "“”‘’"),
            (Some("zh-Hant-TW"), "「」『』"),
            (Some("zh-TW"), "「」『』"),
        ] {
            assert_eq!(
                marks_of(language).iter().collect::<String>(),
                marks,
                "{language:?}"
            );
        }
    }
}
