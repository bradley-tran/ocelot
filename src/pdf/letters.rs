//! The letters of what is filled in on a PDF. The fonts in forms often have no letters like `ễ`, and they say that in many
//! ways. So these come from a font of the computer, which Ocelot sends here. Only the shapes that are needed get into the
//! file, as a font that is made of drawings. Programs still find the text, because the font says which letter each
//! drawing is.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

use super::changes::{Book, Dict, Value, number, pack};
use crate::wire::{FontStyle, FontWish};

/// How many units of the shapes are as long as the letters are high.
const UNITS: f64 = 1000.0;
/// How many letters such a font can have.
const MOST_IN_FONT: usize = 250;
/// How many fonts Ocelot is asked for because of one text. More do not help if none of these has a letter.
const MOST_FONTS: usize = 8;

/// A font of the computer.
struct Face {
    data: Vec<u8>,
    index: u32,
}

/// The shape of a letter as the language of PDFs has it.
#[derive(Default)]
struct Shape {
    path: String,
    last: (f32, f32),
    /// The left, lower, right and upper side.
    sides: Option<[f32; 4]>,
}

impl Shape {
    fn go(&mut self, points: &[(f32, f32)], what: &str) {
        for (x, y) in points {
            let sides = self.sides.get_or_insert([*x, *y, *x, *y]);
            *sides = [
                sides[0].min(*x),
                sides[1].min(*y),
                sides[2].max(*x),
                sides[3].max(*y),
            ];
            let _ = write!(self.path, "{} {} ", x.round(), y.round());
            self.last = (*x, *y);
        }
        self.path.push_str(what);
        self.path.push('\n');
    }
}

impl OutlinePen for Shape {
    fn move_to(&mut self, x: f32, y: f32) {
        self.go(&[(x, y)], "m");
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.go(&[(x, y)], "l");
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let near = |(from_x, from_y): (f32, f32)| {
            (
                from_x + (cx - from_x) * 2.0 / 3.0,
                from_y + (cy - from_y) * 2.0 / 3.0,
            )
        };
        self.go(&[near(self.last), near((x, y)), (x, y)], "c");
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.go(&[(ax, ay), (bx, by), (x, y)], "c");
    }

    fn close(&mut self) {
        self.path.push_str("h\n");
    }
}

impl Face {
    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, self.index).ok()
    }

    /// How wide a letter is, as a share of how high the letters are. Nothing if the font does not have it.
    fn width(&self, c: char) -> Option<f64> {
        let font = self.font()?;
        let glyph = font.charmap().map(c)?;
        let metrics = font.glyph_metrics(Size::new(UNITS as f32), LocationRef::default());
        Some(f64::from(metrics.advance_width(glyph)?) / UNITS)
    }

    fn shape(&self, c: char) -> Shape {
        let mut shape = Shape::default();
        let mut draw = || {
            let font = self.font()?;
            let outline = font.outline_glyphs().get(font.charmap().map(c)?)?;
            let size = Size::new(UNITS as f32);
            let settings = DrawSettings::unhinted(size, LocationRef::default());
            outline.draw(settings, &mut shape).ok()
        };
        // A letter without a shape stays empty, as the space does.
        let _ = draw();
        shape
    }
}

/// All fonts that Ocelot has sent.
#[derive(Default)]
pub struct Faces {
    known: HashMap<FontStyle, Vec<Face>>,
    /// What no font has.
    missing: BTreeSet<char>,
    /// What Ocelot has been asked for and has not sent yet.
    asked: Option<FontWish>,
}

impl Faces {
    /// What is still needed to write a text.
    fn wish(&self, style: FontStyle, text: &str) -> Option<FontWish> {
        let faces = self.known.get(&style).map_or(&[][..], Vec::as_slice);
        let is_new = |c: &char| {
            !c.is_control()
                && !self.missing.contains(c)
                && faces.iter().all(|face| face.width(*c).is_none())
        };
        let letters: BTreeSet<char> = text.chars().filter(is_new).collect();
        let is_needed = !letters.is_empty() || faces.is_empty();
        is_needed.then(|| FontWish {
            style,
            letters: letters.into_iter().collect(),
        })
    }

    /// Asks for a font if that is needed to write a text, unless this has been done. Tells whether one has to wait.
    pub fn ask(&mut self, style: FontStyle, text: &str, send: impl FnOnce(FontWish)) -> bool {
        if self.asked.is_some() {
            return true;
        }
        let Some(wish) = self.wish(style, text) else {
            return false;
        };
        self.asked = Some(wish.clone());
        send(wish);
        true
    }

    pub fn waits(&self) -> bool {
        self.asked.is_some()
    }

    /// Takes the font that Ocelot has found.
    pub fn take(&mut self, font: Option<(Vec<u8>, u32)>) {
        let Some(wish) = self.asked.take() else {
            return;
        };
        let faces = self.known.entry(wish.style).or_default();
        let face = font.map(|(data, index)| Face { data, index });
        let has = |c: char| face.as_ref().is_some_and(|face| face.width(c).is_some());
        let is_useful = wish.letters.chars().any(has) || faces.is_empty();
        // The font that fits most of the letters comes first, so there is nothing better for the others then.
        if !wish.letters.chars().any(has) || faces.len() >= MOST_FONTS {
            self.missing.extend(wish.letters.chars());
        }
        if let Some(face) = face.filter(|face| is_useful && face.font().is_some()) {
            faces.push(face);
        } else if faces.is_empty() {
            // Without any font, a field stays empty, but its value is still there.
            faces.push(Face {
                data: Vec::new(),
                index: 0,
            });
        }
    }

    /// Whether some letters of a text cannot be drawn.
    pub fn lack(&self, text: &str) -> bool {
        text.chars().any(|c| self.missing.contains(&c))
    }

    fn face(&self, style: FontStyle, c: char) -> Option<&Face> {
        let mut faces = self.known.get(&style)?.iter();
        faces.find(|face| face.width(c).is_some())
    }

    /// How wide a letter is, as a share of how high the letters are.
    pub fn width(&self, style: FontStyle, c: char) -> f64 {
        let width = self.face(style, c).and_then(|face| face.width(c));
        width.unwrap_or(0.5)
    }
}

/// Collects the letters that a field needs.
pub struct Script<'a> {
    faces: &'a Faces,
    style: FontStyle,
    letters: Vec<char>,
    numbers: HashMap<char, usize>,
}

impl<'a> Script<'a> {
    pub fn new(faces: &'a Faces, style: FontStyle) -> Self {
        Self {
            faces,
            style,
            letters: Vec::new(),
            numbers: HashMap::new(),
        }
    }

    /// Writes some letters beside each other.
    pub fn write(&mut self, out: &mut String, text: &str, size: f64, (x, y): (f64, f64)) {
        let _ = writeln!(out, "1 0 0 1 {} {} Tm", number(x), number(y));
        let mut font = None;
        for c in text.chars().filter(|c| !c.is_control()) {
            let letters = &mut self.letters;
            let index = *self.numbers.entry(c).or_insert_with(|| {
                letters.push(c);
                letters.len() - 1
            });
            let (own, code) = (index / MOST_IN_FONT, index % MOST_IN_FONT + 1);
            if font != Some(own) {
                out.push_str(font.map_or("", |_| "> Tj\n"));
                let _ = write!(out, "/L{own} {} Tf <", number(size));
                font = Some(own);
            }
            let _ = write!(out, "{code:02X}");
        }
        out.push_str(font.map_or("", |_| "> Tj\n"));
    }

    /// Adds the fonts with the letters to the file. Gives them by their names, and everything that was added.
    pub fn finish(self, book: &mut Book) -> (Dict, Vec<Value>) {
        let mut added = Vec::new();
        let mut fonts = Dict::default();
        for (index, letters) in self.letters.chunks(MOST_IN_FONT).enumerate() {
            let font = self.font(book, letters, &mut added);
            fonts.set(format!("L{index}"), font);
        }
        (fonts, added)
    }

    fn font(&self, book: &mut Book, letters: &[char], added: &mut Vec<Value>) -> Value {
        let mut add = |value: Value| {
            let value = book.add(value);
            added.push(value.clone());
            value
        };
        let mut shapes = Dict::default();
        let mut names = vec![Value::Number(1.0)];
        let mut widths = Vec::new();
        let mut all = [0.0_f32; 4];
        for c in letters {
            let width = (self.faces.width(self.style, *c) * UNITS).round();
            let shape = self.faces.face(self.style, *c);
            let shape = shape.map_or_else(Shape::default, |face| face.shape(*c));
            let sides = shape.sides.unwrap_or_default();
            let sides = [
                sides[0].floor(),
                sides[1].floor(),
                sides[2].ceil(),
                sides[3].ceil(),
            ];
            all = [
                all[0].min(sides[0]),
                all[1].min(sides[1]),
                all[2].max(sides[2]),
                all[3].max(sides[3]),
            ];
            let [left, lower, right, upper] = sides;
            let fill = if shape.path.is_empty() { "" } else { "f" };
            let drawing = format!(
                "{width} 0 {left} {lower} {right} {upper} d1\n{}{fill}",
                shape.path
            );
            let name = match u32::from(*c) {
                code @ ..0x10000 => format!("uni{code:04X}"),
                code => format!("u{code:X}"),
            };
            shapes.set(&name, add(pack(drawing.as_bytes())));
            names.push(Value::name(name));
            widths.push(width);
        }
        let meaning = add(pack(meaning(letters).as_bytes()));
        let encoding = Dict::default()
            .with("Type", Value::name("Encoding"))
            .with("Differences", Value::List(names));
        let font = Dict::default()
            .with("Type", Value::name("Font"))
            .with("Subtype", Value::name("Type3"))
            .with("FontBBox", Value::numbers(all.map(f64::from)))
            .with(
                "FontMatrix",
                Value::numbers([1.0 / UNITS, 0.0, 0.0, 1.0 / UNITS, 0.0, 0.0]),
            )
            .with("CharProcs", Value::Dict(shapes))
            .with("Encoding", Value::Dict(encoding))
            .with("FirstChar", Value::Number(1.0))
            .with("LastChar", Value::Number(letters.len() as f64))
            .with("Widths", Value::numbers(widths))
            .with("Resources", Value::Dict(Dict::default()))
            .with("ToUnicode", meaning);
        add(Value::Dict(font))
    }
}

/// Says which letters the drawings of a font are.
fn meaning(letters: &[char]) -> String {
    let mut out = "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
        /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
        /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
        1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
        .to_owned();
    for (part, letters) in letters.chunks(100).enumerate() {
        let _ = writeln!(out, "{} beginbfchar", letters.len());
        for (index, c) in letters.iter().enumerate() {
            let _ = write!(out, "<{:02X}> <", part * 100 + index + 1);
            for unit in c.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "{unit:04X}");
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }
    out + "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
}
