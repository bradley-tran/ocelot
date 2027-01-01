//! Small fonts with icons, and what becomes of them.

use std::io::Write;

use super::*;

/// The size of the letters in these fonts.
const EM: i16 = 1000;

/// A font in which each letter is a box. It has the letter, how wide it is, and the left, bottom, right and top of its
/// box, which can be empty.
pub struct Sample<'a> {
    pub letters: &'a [(char, u16, [i16; 4])],
    /// A name that stands for the first letter instead. All of its characters have to be in `letters`.
    pub name: &'a str,
}

/// A font with one icon that fills the whole size.
pub const PLAIN: Sample<'static> = Sample {
    letters: &[('\u{E001}', 1000, [0, 0, 1000, 1000])],
    name: "",
};

impl Sample<'_> {
    /// The tables of the font, in the order of their names.
    fn tables(&self) -> Vec<(&'static [u8; 4], Vec<u8>)> {
        // The first glyph is for letters that the font does not have.
        let count = self.letters.len() as u16 + 1;
        let mut glyf = Vec::new();
        let mut loca = vec![0, 0];
        for (_, _, [left, bottom, right, top]) in self.letters {
            if left < right {
                let (width, height) = (right - left, top - bottom);
                let header = [1, *left, *bottom, *right, *top, 3, 0];
                glyf.extend(header.iter().flat_map(|value| value.to_be_bytes()));
                glyf.extend([1; 4]);
                let (across, up) = ([*left, 0, width, 0], [*bottom, height, 0, -height]);
                glyf.extend(
                    [across, up]
                        .as_flattened()
                        .iter()
                        .flat_map(|it| it.to_be_bytes()),
                );
                glyf.extend([0; 2]);
            }
            loca.push(glyf.len() as u32);
        }
        let mut head = words(&[1, 0, 1, 0, 0, 0, 0x5F0F, 0x3CF5, 0, EM as u16]);
        head.extend(words(&[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2000, 2000, 0, 8, 2, 1, 0,
        ]));
        let mut hhea = words(&[1, 0, 1000, 0, 0, 2000, 0, 0, 2000, 1, 0, 0]);
        hhea.extend(words(&[0, 0, 0, 0, 0, count]));
        let mut maxp = words(&[1, 0, count, 4, 1, 0, 0, 1]);
        maxp.extend(words(&[0; 8]));
        let widths = self
            .letters
            .iter()
            .flat_map(|(_, width, area)| [*width, area[0] as u16]);
        let hmtx: Vec<_> = [500, 0].into_iter().chain(widths).collect();

        let mut groups: Vec<_> = (1..)
            .zip(self.letters)
            .map(|(glyph, it)| (it.0, glyph))
            .collect();
        groups.sort_unstable();
        let groups = groups
            .iter()
            .flat_map(|(c, glyph)| [*c as u32, *c as u32, *glyph]);
        let groups: Vec<u32> = groups.collect();
        let mut cmap = words(&[0, 1, 3, 10, 0, 12, 12, 0]);
        let size = 16 + 4 * groups.len() as u32;
        cmap.extend(
            [size, 0, groups.len() as u32 / 3]
                .iter()
                .flat_map(|it| it.to_be_bytes()),
        );
        cmap.extend(groups.iter().flat_map(|it| it.to_be_bytes()));

        let mut tables = vec![(b"cmap", cmap), (b"glyf", glyf), (b"head", head)];
        tables.extend([(b"hhea", hhea), (b"hmtx", words(&hmtx))]);
        let loca = loca.iter().flat_map(|offset: &u32| offset.to_be_bytes());
        tables.extend([(b"loca", loca.collect()), (b"maxp", maxp)]);
        if !self.name.is_empty() {
            tables.insert(0, (b"GSUB", self.names()));
        }
        tables
    }

    /// Says that the letters of the name become the first icon.
    fn names(&self) -> Vec<u8> {
        let glyph = |c| {
            self.letters
                .iter()
                .position(|(letter, ..)| *letter == c)
                .unwrap() as u16
                + 1
        };
        let glyphs: Vec<_> = self.name.chars().map(glyph).collect();
        // Where the scripts, the features and the lookups are.
        let mut table = vec![1, 0, 10, 30, 44];
        let tag = |tag: &[u8; 4]| [tag[0], tag[2]].map(usize::from).map(|at| at as u16 * 256);
        let [d, l] = [tag(b"DFLT"), tag(b"liga")];
        table.extend([1, d[0] + u16::from(b'F'), d[1] + u16::from(b'T'), 8]);
        // The script has one language, which has the first feature.
        table.extend([4, 0, 0, 0xFFFF, 1, 0]);
        table.extend([
            1,
            l[0] + u16::from(b'i'),
            l[1] + u16::from(b'a'),
            8,
            0,
            1,
            0,
        ]);
        table.extend([1, 4, 4, 0, 1, 8]);
        // One set of names, which has one. The list of first letters comes after it.
        let size = 8 + 4 + 4 + 2 * (glyphs.len() as u16 - 1);
        table.extend([1, size, 1, 8, 1, 4, 1, glyphs.len() as u16]);
        table.extend(&glyphs[1..]);
        table.extend([1, 1, glyphs[0]]);
        words(&table)
    }

    pub fn font(&self) -> Vec<u8> {
        let tables = self.tables();
        let mut offset = 12 + 16 * tables.len();
        let mut font = [&[0, 1, 0, 0][..], &words(&[tables.len() as u16, 0, 0, 0])].concat();
        for (name, table) in &tables {
            font.extend(*name);
            let about = [0, offset as u32, table.len() as u32];
            font.extend(about.iter().flat_map(|value| value.to_be_bytes()));
            offset += table.len().next_multiple_of(4);
        }
        for (_, table) in &tables {
            font.extend(table);
            font.resize(font.len().next_multiple_of(4), 0);
        }
        font
    }

    /// The font packed in the older way. Its tables say that they are so much larger than they are.
    fn woff(&self, more: u32) -> Vec<u8> {
        let tables = self.tables();
        let (mut list, mut all) = (Vec::new(), Vec::new());
        for (name, table) in &tables {
            let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
            packed.write_all(table).unwrap();
            let packed = packed.finish().unwrap();
            let packed = if packed.len() < table.len() {
                &packed
            } else {
                table
            };
            list.extend(*name);
            let offset = 44 + 20 * tables.len() + all.len();
            let size = table.len() as u32 + more;
            let about = [offset as u32, packed.len() as u32, size, 0];
            list.extend(about.iter().flat_map(|value| value.to_be_bytes()));
            all.extend(packed);
            all.resize(all.len().next_multiple_of(4), 0);
        }
        let size = (44 + list.len() + all.len()) as u32;
        let mut font = [&b"wOFF\0\x01\0\0"[..], &size.to_be_bytes()].concat();
        font.extend(words(&[tables.len() as u16, 0]));
        font.extend((self.font().len() as u32).to_be_bytes());
        font.resize(44, 0);
        [font, list, all].concat()
    }

    /// The same in the newer way.
    pub fn woff2(&self, more: u32) -> Vec<u8> {
        let tables = self.tables();
        let mut list = Vec::new();
        for (name, table) in &tables {
            // Some tables can be written in another way, which these are not.
            let is_plain = matches!(*name, b"glyf" | b"loca");
            list.push(63 | if is_plain { 3 << 6 } else { 0 });
            list.extend(*name);
            let size = table.len() as u32 + more;
            let parts = (0..5).rev().map(|part| (size >> (7 * part) & 127) as u8);
            let parts: Vec<_> = parts.skip_while(|part| *part == 0).collect();
            let (last, others) = parts.split_last().unwrap();
            list.extend(others.iter().map(|part| part | 128));
            list.push(*last);
        }
        let all: Vec<u8> = tables.iter().flat_map(|(_, table)| table.clone()).collect();
        let mut packed = Vec::new();
        let mut writer = brotli::CompressorWriter::new(&mut packed, 4096, 5, 22);
        writer.write_all(&all).unwrap();
        drop(writer);
        let size = (48 + list.len() + packed.len()).next_multiple_of(4) as u32;
        let mut font = [&b"wOF2\0\x01\0\0"[..], &size.to_be_bytes()].concat();
        font.extend(words(&[tables.len() as u16, 0]));
        font.extend((self.font().len() as u32).to_be_bytes());
        font.extend((packed.len() as u32).to_be_bytes());
        font.resize(48, 0);
        let mut font = [font, list, packed].concat();
        font.resize(font.len().next_multiple_of(4), 0);
        font
    }
}

fn words(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

/// The width and the area of the icon for a text, and its outline.
fn look(font: &[u8], text: &str) -> Option<(f32, [f32; 4], String)> {
    let icon = (read(font)?.0)(text)?;
    Some((icon.width, icon.area, icon.outline))
}

#[test]
fn packed_fonts_have_the_same_icons() {
    let font = PLAIN.font();
    let (width, area, outline) = look(&font, "\u{E001}").unwrap();
    assert_eq!((width, area), (1.0, [0.0, -1.0, 1.0, 1.0]));
    assert_eq!(outline, "M0,0 L0,-1 L1,-1 L1,0 Z");
    for packed in [PLAIN.woff(0), PLAIN.woff2(0)] {
        assert_eq!(look(&packed, "\u{E001}").unwrap().2, outline);
    }
    assert!(look(&font, "\u{E002}").is_none());
    assert!(look(&font, "a").is_none());
}

#[test]
fn icons_are_in_the_middle_of_their_line() {
    let font = Sample {
        letters: &[
            ('a', 500, [100, 0, 400, 200]),
            ('b', 800, [-100, -500, 900, 1500]),
        ],
        name: "",
    };
    // A low one has the height of a line around it, and one that sticks out keeps all of its parts.
    assert_eq!(look(&font.font(), "a").unwrap().1, [0.0, -0.6, 0.5, 1.0]);
    assert_eq!(look(&font.font(), "b").unwrap().1, [-0.1, -1.5, 1.0, 2.0]);
}

#[test]
fn names_can_stand_for_icons() {
    let empty = [0; 4];
    let font = Sample {
        letters: &[
            ('\u{E001}', 1000, [0, 0, 1000, 1000]),
            ('o', 600, empty),
            ('n', 600, empty),
        ],
        name: "on",
    };
    let font = font.font();
    assert_eq!(look(&font, "on"), look(&font, "\u{E001}"));
    assert!(look(&font, "on").is_some());
    // It has no icon for this, only letters.
    assert!(look(&font, "no").is_none());
    assert!(look(&font, &"on".repeat(40)).is_none());
}

#[test]
fn fonts_that_are_broken_or_huge_have_no_icons() {
    for font in [PLAIN.font(), PLAIN.woff(0), PLAIN.woff2(0)] {
        for end in 0..font.len() - 4 {
            let _ = look(&font[..end], "\u{E001}");
        }
        for at in 0..font.len() {
            let mut font = font.clone();
            font[at] ^= 0xFF;
            let _ = look(&font, "\u{E001}");
        }
    }
    for huge in [PLAIN.woff(50 << 20), PLAIN.woff2(50 << 20), PLAIN.woff2(1)] {
        assert!(look(&huge, "\u{E001}").is_none());
    }
    assert!(look(b"", "a").is_none());
    assert!(look(b"<!doctype html>", "a").is_none());
}
