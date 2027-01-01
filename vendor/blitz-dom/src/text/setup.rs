//! Shows all text in one font, whatever a page asks for.

use std::sync::OnceLock;

use style::properties::ComputedValues;
use style::values::computed::font::SingleFontFamily;

use super::ReadIcon;

/// How an embedder that has only one font wants text to be shown.
pub struct TextSetup {
    /// The font family to use.
    pub font: &'static str,
    /// Some fonts draw a symbol where a page has its name. Says what to show for a text in such a font,
    /// given the name of the font and the text.
    pub symbol: fn(&str, &str) -> Option<&'static str>,
    /// Reads the file of a font with icons, for documents that have `DocumentConfig::has_icon_fonts`.
    pub read_icons: fn(&[u8]) -> Option<ReadIcon>,
}

static SETUP: OnceLock<TextSetup> = OnceLock::new();

/// Decides this for all documents. Only has an effect the first time.
pub fn set_up_text(setup: TextSetup) {
    let _ = SETUP.set(setup);
}

pub(crate) fn only_font() -> Option<&'static str> {
    SETUP.get().map(|setup| setup.font)
}

pub(crate) fn read_icons(font: &[u8]) -> Option<ReadIcon> {
    SETUP.get().and_then(|setup| (setup.read_icons)(font))
}

/// What to show instead of a text with a style, if its font draws a symbol for it.
pub fn symbol(style: &ComputedValues, text: &str) -> Option<&'static str> {
    let setup = SETUP.get()?;
    let families = &style.get_font().font_family.families;
    let SingleFontFamily::FamilyName(name) = families.iter().next()? else {
        return None;
    };
    (setup.symbol)(name.name.as_str(), text)
}
