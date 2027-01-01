//! A font with no visible glyphs whose advances are exactly the terminal's cell widths.
//!
//! The layout engine measures text with this font, so a line that fits in the layout also fits in
//! the terminal. The terminal draws the actual glyphs with the user's own font.

use blitz_dom::text::{NARROW_ICONS, WIDE_ICONS};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Size of one terminal cell in CSS pixels.
pub const CELL_W: f64 = 8.0;
pub const CELL_H: f64 = 16.0;
/// Distance from the top of a cell to the text baseline, in CSS pixels.
pub const BASELINE: f64 = 12.0;

pub const FAMILY: &str = "Ocelot Cell";

/// Whether a character only controls layout. Terminals have no use for these, some show them wrong,
/// and the ones for text direction could make an address look like another.
pub fn is_layout_control(c: char) -> bool {
    matches!(
        c,
        '\u{AD}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
    )
}

pub const UNITS_PER_EM: u16 = 1024;
const NARROW: u16 = UNITS_PER_EM / 2;
const ASCENT: i16 = 768;
const DESCENT: i16 = -256;

/// Character map groups give consecutive characters consecutive glyphs. Repeating each width this
/// many times lets one group cover a whole run of characters without a glyph per character.
const BLOCK: u32 = 256;
const GLYPHS: u16 = 1 + 3 * BLOCK as u16;
/// How many bytes the outlines of a glyph take.
const GLYPH_SIZE: u16 = 36;

/// Cells the terminal advances for `c`. Private-use characters come from icon fonts, which a
/// terminal cannot show, so they take no space.
pub fn char_width(c: char) -> usize {
    if is_private_use(c) {
        0
    } else {
        c.width().unwrap_or(0)
    }
}

/// Cells that the layout has for `c`. Unlike the terminal, it has characters for icons, see `glyphs.rs`.
pub fn room_for(c: char) -> usize {
    match c as u32 {
        code if NARROW_ICONS.contains(&code) => 1,
        code if WIDE_ICONS.contains(&code) => 2,
        _ => char_width(c),
    }
}

/// What comes after a sign that should look like an emoji, or like a letter.
pub const AS_EMOJI: char = '\u{FE0F}';
pub const AS_TEXT: char = '\u{FE0E}';

/// Whether a sign that is as wide as a letter is twice as wide as an emoji.
pub fn can_be_emoji(c: char) -> bool {
    let text = String::from_iter([c, AS_EMOJI]);
    char_width(c) == 1 && text.width() == 2
}

/// Whether a mark never changes how many cells a terminal has for its letter, and never joins it with the next one.
pub fn is_accent(c: char) -> bool {
    matches!(
        c,
        '\u{300}'..='\u{34E}'
            | '\u{350}'..='\u{36F}'
            | '\u{591}'..='\u{5C7}'
            | '\u{610}'..='\u{61A}'
            | '\u{64B}'..='\u{670}'
            | '\u{E31}'..='\u{E4E}'
            | '\u{3099}'..='\u{309A}'
    )
}

/// Whether a character adds something to the one before it, such as an accent.
pub fn is_mark(c: char) -> bool {
    // These cannot be seen.
    let is_ignored = matches!(
        c,
        '\u{34F}'
            | '\u{61C}'
            | '\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200C}'..='\u{200D}'
            | '\u{2028}'..='\u{2029}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    );
    c.width() == Some(0) && !is_layout_control(c) && !is_private_use(c) && !is_ignored
}

pub fn is_private_use(c: char) -> bool {
    matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{10FFFF}')
}

pub fn build() -> Vec<u8> {
    // Tables must be listed in tag order.
    assemble(&[
        (b"OS/2", os2()),
        (b"cmap", cmap()),
        (b"glyf", glyf()),
        (b"head", head()),
        (b"hhea", hhea()),
        (b"hmtx", hmtx()),
        (b"loca", loca()),
        (b"maxp", maxp()),
        (b"name", name()),
        (b"post", post()),
    ])
}

#[derive(Default)]
struct Buf(Vec<u8>);

impl Buf {
    fn u16s(&mut self, values: &[u16]) -> &mut Self {
        self.0.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        self
    }
    fn i16s(&mut self, values: &[i16]) -> &mut Self {
        self.0.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        self
    }
    fn u32s(&mut self, values: &[u32]) -> &mut Self {
        self.0.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        self
    }
    fn zeros(&mut self, count: usize) -> &mut Self {
        self.0.resize(self.0.len() + count, 0);
        self
    }
    fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.0)
    }
}

fn assemble(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let count = tables.len() as u16;
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut out = Buf::default();
    out.u32s(&[0x0001_0000]);
    out.u16s(&[
        count,
        search_range,
        entry_selector,
        count * 16 - search_range,
    ]);

    let mut offset = 12 + 16 * tables.len();
    for (tag, data) in tables {
        out.0.extend_from_slice(*tag);
        out.u32s(&[checksum(data), offset as u32, data.len() as u32]);
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in tables {
        out.0.extend_from_slice(data);
        out.zeros(data.len().next_multiple_of(4) - data.len());
    }
    out.take()
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn cmap() -> Vec<u8> {
    let mut groups: Vec<[u32; 3]> = Vec::new();
    let mut previous_width = None;
    for c in '\0'..=char::MAX {
        let code = c as u32;
        let width = room_for(c) as u32;
        match groups.last_mut() {
            Some([start, end, _])
                if previous_width == Some(width) && *end + 1 == code && code - *start < BLOCK =>
            {
                *end = code;
            }
            _ => groups.push([code, code, 1 + width * BLOCK]),
        }
        previous_width = Some(width);
    }

    let mut out = Buf::default();
    // Version, one subtable: Windows platform, full Unicode, at offset 12.
    out.u16s(&[0, 1, 3, 10]).u32s(&[12]);
    out.u16s(&[12, 0]);
    out.u32s(&[16 + 12 * groups.len() as u32, 0, groups.len() as u32]);
    out.u32s(groups.as_flattened());
    out.take()
}

/// Two outlines without any area for each glyph, so that nothing is ever drawn. The part that reads
/// vector pictures throws texts away if their letters have no outlines at all.
fn glyf() -> Vec<u8> {
    const ON_CURVE: u8 = 1;
    let mut glyph = Buf::default();
    glyph.i16s(&[2, 0, 0, NARROW as i16, ASCENT]);
    // The last points of the outlines, and no instructions.
    glyph.u16s(&[1, 3, 0]);
    glyph.0.extend([ON_CURVE; 4]);
    glyph.i16s(&[0, 0, NARROW as i16, 0]);
    glyph.i16s(&[0, 0, ASCENT, 0]);
    let glyph = glyph.take();
    assert_eq!(glyph.len(), usize::from(GLYPH_SIZE));
    glyph.repeat(GLYPHS.into())
}

/// Where each glyph starts, in units of two bytes.
fn loca() -> Vec<u8> {
    let mut out = Buf::default();
    let starts: Vec<_> = (0..=GLYPHS).map(|glyph| glyph * (GLYPH_SIZE / 2)).collect();
    out.u16s(&starts);
    out.take()
}

fn hmtx() -> Vec<u8> {
    let mut out = Buf::default();
    out.u16s(&[NARROW, 0]);
    for width in [0, NARROW, NARROW * 2] {
        for _ in 0..BLOCK {
            out.u16s(&[width, 0]);
        }
    }
    out.take()
}

fn head() -> Vec<u8> {
    let mut out = Buf::default();
    out.u32s(&[0x0001_0000, 0x0001_0000, 0, 0x5F0F_3CF5]);
    out.u16s(&[0, UNITS_PER_EM]);
    out.zeros(16); // Created and modified dates.
    out.i16s(&[0, DESCENT, UNITS_PER_EM as i16, ASCENT]);
    out.u16s(&[0, 8, 2, 0, 0]);
    out.take()
}

fn hhea() -> Vec<u8> {
    let mut out = Buf::default();
    out.u32s(&[0x0001_0000]);
    out.i16s(&[ASCENT, DESCENT, 0]);
    out.u16s(&[NARROW * 2]);
    out.zeros(22);
    out.u16s(&[GLYPHS]);
    out.take()
}

fn maxp() -> Vec<u8> {
    let mut out = Buf::default();
    out.u32s(&[0x0001_0000]);
    // Four points in two outlines are the most that a glyph has.
    out.u16s(&[GLYPHS, 4, 2]).zeros(22);
    out.take()
}

fn os2() -> Vec<u8> {
    let mut out = Buf::default();
    out.u16s(&[4, NARROW, 400, 5, 0]);
    out.zeros(20); // Subscript, superscript and strikeout metrics.
    out.zeros(2 + 10 + 16 + 4); // Family class, PANOSE, Unicode ranges and vendor.
    out.u16s(&[0x40, 0x20, 0xFFFF]);
    out.i16s(&[ASCENT, DESCENT, 0]);
    out.u16s(&[ASCENT as u16, DESCENT.unsigned_abs()]);
    out.zeros(8); // Code page ranges.
    out.u16s(&[NARROW, ASCENT as u16, 0, 0x20, 1]);
    out.take()
}

fn name() -> Vec<u8> {
    let family: Vec<u16> = FAMILY.encode_utf16().collect();
    let mut out = Buf::default();
    out.u16s(&[0, 1, 18]);
    out.u16s(&[3, 1, 0x409, 1, family.len() as u16 * 2, 0]);
    out.u16s(&family);
    out.take()
}

fn post() -> Vec<u8> {
    let mut out = Buf::default();
    out.u32s(&[0x0003_0000, 0]);
    out.i16s(&[-128, 64]);
    out.u32s(&[1]).zeros(16);
    out.take()
}
