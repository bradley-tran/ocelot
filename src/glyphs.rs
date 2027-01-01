//! Reads the icons in the fonts of pages. Nobody can trust these files, so their sizes have limits. The libraries that
//! read them have no unsafe code.

use std::io::Read;
use std::sync::Arc;

use blitz_dom::node::SvgImageData;
use blitz_dom::text::{Icon, ReadIcon};
use harfrust::font::Font;
use harfrust::font::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use harfrust::{Buffer, GlyphId, ShapeOptions, ShaperFont};
use kurbo::{Affine, BezPath, Point, Shape};
use resvg::usvg;
use wuff::{decompress_woff1_with_custom_z, decompress_woff2_with_custom_brotli};

use crate::page::guarded;

/// The most bytes that a font can have once it is unpacked.
const MOST_BYTES: usize = 30 << 20;
/// The most parts that the outline of an icon can have.
const MOST_PARTS: usize = 10_000;
/// Names of icons are never longer than this.
const LONGEST_NAME: usize = 64;
/// How many units of an outline are as long as the font size.
const SCALE: f64 = 1000.0;

/// Reads a font. The result finds the icon for a letter, or for a name where the font draws a picture for it.
pub fn read(file: &[u8]) -> Option<ReadIcon> {
    let font = guarded(|| Font::new(unpack(file)?, 0)).ok()??;
    Some(ReadIcon(Arc::new(move |text| {
        guarded(|| icon(&font, text)).ok().flatten()
    })))
}

/// The font in a file, which can be packed in one of the ways that are usual for the web.
fn unpack(file: &[u8]) -> Option<Vec<u8>> {
    let too_large = || Box::from("the font is too large");
    match file.get(..4)? {
        b"wOF2" => {
            let mut unpack = |packed: &[u8], size: usize| {
                if size > MOST_BYTES {
                    return Err(too_large());
                }
                let mut font = Vec::with_capacity(size);
                // One byte more shows that the size is wrong.
                let reader = brotli::Decompressor::new(packed, 1 << 16);
                reader.take(size as u64 + 1).read_to_end(&mut font)?;
                Ok(font)
            };
            decompress_woff2_with_custom_brotli(file, &mut unpack).ok()
        }
        b"wOFF" if size_of_tables(file)? <= MOST_BYTES => {
            let mut unpack = |packed: &[u8], size: usize| {
                let mut table = Vec::new();
                let reader = flate2::read::ZlibDecoder::new(packed);
                reader.take(size as u64 + 1).read_to_end(&mut table)?;
                Ok(table)
            };
            decompress_woff1_with_custom_z(file, &mut unpack).ok()
        }
        b"wOFF" => None,
        _ => Some(file.to_vec()),
    }
}

/// How many bytes the tables in a WOFF file say that they have when they are unpacked.
fn size_of_tables(file: &[u8]) -> Option<usize> {
    const HEADER: usize = 44;
    const ENTRY: usize = 20;
    const SIZE: usize = 12;
    let count = u16::from_be_bytes(file.get(12..14)?.try_into().ok()?);
    let (entries, _) = file.get(HEADER..)?.as_chunks::<ENTRY>();
    let sizes = entries.iter().take(count.into()).map(|entry| {
        let size = entry[SIZE..SIZE + 4].try_into();
        size.map_or(0, |size| u32::from_be_bytes(size) as usize)
    });
    Some(sizes.sum())
}

/// Draws an icon in a color.
pub fn picture(icon: &Icon, [r, g, b, alpha]: [f32; 4]) -> Option<SvgImageData> {
    let [left, top, width, height] = icon.area.map(|side| f64::from(side) * SCALE);
    let [r, g, b] = [r, g, b].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    let outline = &icon.outline;
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}' \
         viewBox='{left} {top} {width} {height}'>\
         <path fill='rgb({r},{g},{b})' fill-opacity='{alpha}' transform='scale({SCALE})' d='{outline}'/></svg>"
    );
    let resolvers = usvg::Resolvers::default();
    SvgImageData::from_data(svg.as_bytes(), &usvg::Options::default(), &resolvers).ok()
}

fn icon(font: &Font, text: &str) -> Option<Icon> {
    let size = f64::from(font.units_per_em());
    if size == 0.0 || text.len() > LONGEST_NAME {
        return None;
    }
    let mut outline = Outline::default();
    let mut end = 0.0;
    for (glyph, x, y, advance) in glyphs(font, text)? {
        outline.corner = Point::new(end + x, y);
        let drawing = font.outline_glyphs().get(glyph)?;
        drawing
            .draw(&DrawOptions::new(), DrawMemory::Scratch, &mut outline)
            .ok()?;
        end += advance;
    }
    let mut path = outline.path;
    if path.elements().len() > MOST_PARTS {
        return None;
    }
    // The y axis of fonts points up.
    path.apply_affine(Affine::scale_non_uniform(SCALE / size, -SCALE / size));
    let ink = path.bounding_box();
    if !ink.is_finite() || ink.width() < 1.0 || ink.height() < 1.0 || ink.width() > 20.0 * SCALE {
        return None;
    }
    let width = end * SCALE / size;
    let (left, right) = (ink.x0.min(0.0), ink.x1.max(width));
    // In the middle of the line, whatever the font thinks.
    let height = ink.height().max(SCALE);
    let top = ink.center().y - height / 2.0;
    let area = [left, top, right - left, height].map(|side| (side / SCALE) as f32);
    path.apply_affine(Affine::scale(1.0 / SCALE));
    Some(Icon {
        width: area[2],
        area,
        outline: path.to_svg(),
    })
}

/// The glyphs for a text, each with its place and how far it is to the next one. Nothing if the font has none for a part
/// of the text, or if it only writes the name of an icon.
fn glyphs(font: &Font, text: &str) -> Option<Vec<(GlyphId, f64, f64, f64)>> {
    let mut letters = text.chars();
    if let (Some(letter), None) = (letters.next(), letters.next()) {
        let glyph = font.charmap().map_unicode(letter)?;
        let advance = font.glyph_metrics().h_advance(glyph);
        return (glyph != GlyphId::NOTDEF).then(|| vec![(glyph, 0.0, 0.0, advance.into())]);
    }
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    harfrust::shape(&ShaperFont::new(font), &mut buffer, ShapeOptions::new()).ok()?;
    let places = buffer.glyph_infos().iter().zip(buffer.glyph_positions());
    let glyphs = places.map(|(info, place)| {
        let glyph = GlyphId::new(info.glyph_id);
        let [x, y, advance] = [place.x_offset, place.y_offset, place.x_advance].map(f64::from);
        (glyph != GlyphId::NOTDEF).then_some((glyph, x, y, advance))
    });
    let glyphs: Vec<_> = glyphs.collect::<Option<_>>()?;
    // Others can be empty, to take the place of the letters.
    let has_ink = |glyph: &GlyphId| {
        let mut outline = Outline::default();
        let drawing = font.outline_glyphs().get(*glyph);
        drawing.is_some_and(|drawing| {
            let result = drawing.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut outline);
            result.is_ok() && !outline.path.is_empty()
        })
    };
    let inked = glyphs.iter().filter(|(glyph, ..)| has_ink(glyph));
    (inked.count() == 1).then_some(glyphs)
}

/// Collects an outline that starts at `corner`.
#[derive(Default)]
struct Outline {
    path: BezPath,
    corner: Point,
}

impl Outline {
    fn at(&self, x: f32, y: f32) -> Point {
        self.corner + (f64::from(x), f64::from(y))
    }
}

impl PathSink for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.at(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.at(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.quad_to(self.at(x1, y1), self.at(x, y));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (first, second) = (self.at(x1, y1), self.at(x2, y2));
        self.path.curve_to(first, second, self.at(x, y));
    }

    fn close(&mut self) {
        self.path.close_path();
    }
}

#[cfg(test)]
pub mod tests;
