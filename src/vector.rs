//! The texts in vector pictures.
//!
//! The library that draws these pictures finds a place for each letter, but the cell font has nothing
//! to draw there. The painter writes the texts over the picture instead, as it does for drawings.

use blitz_dom::node::SvgImageData;
use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use resvg::tiny_skia::{self, PathSegment, Transform};
use resvg::usvg::layout::Span;
use resvg::usvg::{
    ClipPath, FillRule, FontStyle, Group, Node, Paint, Path, Text, TextAnchor, TextChunk, TextFlow,
    TextSpan, Tree, WritingMode,
};

use crate::cell_font::{CELL_H, CELL_W, UNITS_PER_EM, char_width};
use crate::drawing::{self, Label, WEAKEST};
use crate::screen::width;

/// How high the middle of a letter is over the line that it stands on, for letters of size 1.
const MIDDLE: f64 = 0.35;
/// The size of the smallest letters that somebody could read in another browser, in pixels.
const LEAST_SIZE: f64 = 4.5;

/// The texts that can be seen in a picture. `scale` says how much of it is a pixel of the page.
pub fn labels(tree: &Tree, scale: Vec2) -> Vec<Label> {
    let mut reader = Reader {
        labels: Vec::new(),
        clips: Vec::new(),
        scale,
    };
    reader.group(tree.root(), 1.0);
    reader.labels
}

/// How much larger a small picture has to be so that its texts have room beside each other. The names
/// and values in badges are smaller elsewhere than letters are here.
pub fn zoom(svg: &SvgImageData) -> f32 {
    const HIGHEST: f32 = 3.0 * CELL_H as f32;
    const MOST: f64 = 1.75;
    // The size gets rounded to whole pixels afterwards.
    const GAP: f64 = 1.25 * CELL_W;
    let size = svg.tree.size();
    if size.height() > HIGHEST {
        return 1.0;
    }
    let mut labels = labels(&svg.tree, Vec2::new(1.0, 1.0));
    labels.retain(|label| label.direction.y.abs() < 0.1);
    let length = |label: &Label| width(label.text.trim()) as f64 * CELL_W;
    let [before, after] = [
        |label: &Label, length: f64| length * label.align,
        |label: &Label, length: f64| length * (1.0 - label.align),
    ];
    let mut zoom: f64 = 1.0;
    for label in &labels {
        zoom = zoom.max(length(label) / f64::from(size.width()));
        for next in &labels {
            let way = next.at - label.at;
            if way.x > 0.0 && way.y.abs() < CELL_H / 2.0 && next.text != label.text {
                let needed = after(label, length(label)) + GAP + before(next, length(next));
                zoom = zoom.max(needed / way.x);
            }
        }
    }
    // Others were not made to be read, or have texts over each other.
    if zoom <= MOST { zoom as f32 } else { 1.0 }
}

struct Reader<'a> {
    labels: Vec<Label>,
    /// The areas outside of which nothing is shown, each with the way to it from the picture.
    clips: Vec<(Affine, &'a ClipPath)>,
    scale: Vec2,
}

impl<'a> Reader<'a> {
    fn group(&mut self, group: &'a Group, opacity: f32) {
        let opacity = opacity * group.opacity().get();
        let around = self.clips.len();
        if let Some(clip) = group.clip_path() {
            self.clips.push((back(group.abs_transform()), clip));
        }
        for node in group.children() {
            match node {
                Node::Group(group) => self.group(group, opacity),
                Node::Path(path) => self.path(path, opacity),
                Node::Text(text) => self.text(text, opacity),
                Node::Image(_) => {}
            }
        }
        self.clips.truncate(around);
    }

    /// Hides the texts that are under a shape.
    fn path(&mut self, path: &Path, opacity: f32) {
        let Some(fill) = path.fill().filter(|_| path.is_visible()) else {
            return;
        };
        let way = back(path.abs_transform());
        let bounds = bounds(path.data());
        let area = affine(path.abs_transform()).transform_rect_bbox(bounds);
        let scale = self.scale;
        if !self.labels.iter().any(|label| label.may_reach(area, scale)) {
            return;
        }
        let opacity = opacity * fill.opacity().get() * color_of(fill.paint())[3];
        let shape = shape(path.data());
        let clips = &self.clips;
        drawing::cover(&mut self.labels, scale, area, |at| {
            let own = way * at;
            let is_under = bounds.contains(own)
                && is_inside(&shape, fill.rule(), own)
                && can_be_seen(clips, at);
            if is_under { opacity } else { 0.0 }
        });
    }

    fn text(&mut self, text: &Text, opacity: f32) {
        let sources = text.chunks().iter().enumerate();
        let sources: Vec<_> = sources
            .flat_map(|(index, chunk)| chunk.spans().iter().map(move |span| (index, chunk, span)))
            .collect();
        // The library leaves out what it has no place for. Then it is not known which is which.
        let is_known = sources.len() == text.layouted().len();
        let place = affine(text.abs_transform());
        let is_downwards = text.writing_mode() == WritingMode::TopToBottom;
        let mut lines: Vec<Line> = Vec::new();
        for (index, span) in text.layouted().iter().enumerate() {
            let source = is_known.then(|| sources[index]);
            let Some(style) = Style::of(span, source.map(|(.., span)| span), opacity) else {
                continue;
            };
            let kind = Kind::of(source, is_downwards);
            for letter in letters(span, place) {
                match lines.last_mut() {
                    Some(line) if line.goes_on(&letter) => line.add(letter, style, kind),
                    _ if letter.text.trim().is_empty() => {}
                    _ => lines.push(Line::new(letter, style, kind)),
                }
            }
        }
        for line in lines {
            if line.size(self.scale) >= LEAST_SIZE && can_be_seen(&self.clips, line.middle()) {
                drawing::write(&mut self.labels, line.label());
            }
        }
    }
}

/// A letter with the place of its middle line in the picture.
struct Letter {
    text: String,
    start: Point,
    end: Point,
}

impl Letter {
    /// The length of the size of the font.
    fn size(&self) -> f64 {
        let width = self.text.chars().map(char_width).max().unwrap_or(1).max(1);
        (self.end - self.start).hypot() * 2.0 / width as f64
    }
}

fn letters(span: &Span, place: Affine) -> impl Iterator<Item = Letter> {
    let size = f64::from(UNITS_PER_EM);
    let glyphs = span.positioned_glyphs.iter().map(move |glyph| {
        let place = place * affine(glyph.transform());
        let width = glyph.text.chars().map(char_width).max().unwrap_or(0);
        let [start, end] =
            [0.0, width as f64 / 2.0].map(|along| place * Point::new(along * size, -MIDDLE * size));
        Letter {
            text: glyph.text.clone(),
            start,
            end,
        }
    });
    // What takes no place cannot be seen on its own.
    glyphs.filter(|letter| letter.start.distance_squared(letter.end) > 0.0)
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    color: [f32; 4],
    is_bold: bool,
    is_italic: bool,
    is_outline: bool,
}

impl Style {
    /// Gives nothing for a text that cannot be seen.
    fn of(span: &Span, source: Option<&TextSpan>, opacity: f32) -> Option<Self> {
        let color = |paint: &Paint, own: f32| {
            let [r, g, b, alpha] = color_of(paint);
            let alpha = alpha * own * opacity;
            (alpha >= WEAKEST).then_some([r, g, b, alpha])
        };
        let fill = span.fill.as_ref();
        let fill = fill.and_then(|fill| color(fill.paint(), fill.opacity().get()));
        let stroke = span.stroke.as_ref();
        let stroke = stroke.and_then(|stroke| color(stroke.paint(), stroke.opacity().get()));
        let font = source.map(TextSpan::font);
        span.visible.then_some(Self {
            color: fill.or(stroke)?,
            is_bold: font.is_some_and(|font| font.weight() >= 600),
            is_italic: font.is_some_and(|font| font.style() != FontStyle::Normal),
            is_outline: fill.is_none(),
        })
    }
}

/// How a letter belongs to those around it.
#[derive(Clone, Copy, PartialEq)]
struct Kind {
    /// The part of the text that has its own place.
    chunk: Option<usize>,
    align: f64,
    /// Whether the letters do not go where they point to.
    is_bent: bool,
}

impl Kind {
    fn of(source: Option<(usize, &TextChunk, &TextSpan)>, is_downwards: bool) -> Self {
        let chunk = source.map(|(_, chunk, _)| chunk);
        let is_on_path = chunk.is_some_and(|chunk| matches!(chunk.text_flow(), TextFlow::Path(_)));
        let align = match chunk.map(TextChunk::anchor) {
            None | Some(TextAnchor::Start) => 0.0,
            Some(TextAnchor::Middle) => 0.5,
            Some(TextAnchor::End) => 1.0,
        };
        let is_bent = is_on_path || is_downwards;
        Self {
            chunk: source.map(|(index, ..)| index),
            align: if is_bent { 0.5 } else { align },
            is_bent,
        }
    }
}

/// Letters that belong together.
struct Line {
    text: String,
    start: Point,
    last: Letter,
    kind: Kind,
    /// The styles in it, each with how many letters have it.
    styles: Vec<(usize, Style)>,
}

impl Line {
    fn new(letter: Letter, style: Style, kind: Kind) -> Self {
        Self {
            text: letter.text.clone(),
            start: letter.start,
            last: letter,
            kind,
            styles: vec![(1, style)],
        }
    }

    /// Whether a letter comes right after the last one. Some pictures give each letter a place, for
    /// another font than this one.
    fn goes_on(&self, letter: &Letter) -> bool {
        const GAP: f64 = 0.6;
        const RISE: f64 = 0.5;
        let size = self.last.size().max(letter.size());
        let along = (self.last.end - self.last.start).normalize();
        let gap = letter.start - self.last.end;
        (letter.start - self.last.start).dot(along) > 0.0
            && gap.dot(along).abs() <= GAP * size
            && gap.cross(along).abs() <= RISE * size
    }

    fn add(&mut self, letter: Letter, style: Style, kind: Kind) {
        self.text.push_str(&letter.text);
        if kind.chunk != self.kind.chunk {
            self.kind.align = 0.0;
        }
        match self.styles.iter_mut().find(|(_, other)| *other == style) {
            Some((count, _)) => *count += 1,
            None => self.styles.push((1, style)),
        }
        self.last = letter;
    }

    fn middle(&self) -> Point {
        self.start.midpoint(self.last.end)
    }

    /// The size of its letters on the page, in pixels.
    fn size(&self, scale: Vec2) -> f64 {
        let along = (self.last.end - self.last.start).normalize();
        self.last.size() * Vec2::new(along.x / scale.x, along.y / scale.y).hypot()
    }

    fn label(self) -> Label {
        let length = self.last.end - self.start;
        let direction = if self.kind.is_bent {
            length
        } else {
            self.last.end - self.last.start
        };
        let most = self.styles.iter().max_by_key(|(count, _)| *count);
        let style = most.map_or(self.styles[0].1, |(_, style)| *style);
        Label {
            at: self.start + length * self.kind.align,
            text: self.text,
            align: self.kind.align,
            direction: direction.normalize(),
            color: style.color,
            is_bold: style.is_bold,
            is_italic: style.is_italic,
            is_outline: style.is_outline,
            strength: 1.0,
        }
    }
}

fn affine(transform: Transform) -> Affine {
    let Transform {
        sx,
        kx,
        ky,
        sy,
        tx,
        ty,
    } = transform;
    Affine::new([sx, ky, kx, sy, tx, ty].map(f64::from))
}

/// The way from the picture to something in it.
fn back(transform: Transform) -> Affine {
    affine(transform).inverse()
}

/// The color of something, which is about the middle one if it has several.
fn color_of(paint: &Paint) -> [f32; 4] {
    let stops = match paint {
        Paint::Color(color) => {
            let [r, g, b] =
                [color.red, color.green, color.blue].map(|part| f32::from(part) / 255.0);
            return [r, g, b, 1.0];
        }
        Paint::LinearGradient(gradient) => gradient.stops(),
        Paint::RadialGradient(gradient) => gradient.stops(),
        Paint::Pattern(_) => return [0.0; 4],
    };
    let mut sum = [0.0; 4];
    for stop in stops {
        let color = stop.color();
        let [r, g, b] = [color.red, color.green, color.blue].map(|part| f32::from(part) / 255.0);
        for (sum, part) in sum.iter_mut().zip([r, g, b, stop.opacity().get()]) {
            *sum += part / stops.len() as f32;
        }
    }
    sum
}

fn bounds(path: &tiny_skia::Path) -> Rect {
    let bounds = path.bounds();
    let [x0, y0, x1, y1] =
        [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(f64::from);
    Rect::new(x0, y0, x1, y1)
}

/// The same path with all of its parts closed, as they are when they are filled.
fn shape(path: &tiny_skia::Path) -> BezPath {
    let point = |at: tiny_skia::Point| Point::new(at.x.into(), at.y.into());
    let mut shape = BezPath::new();
    let mut is_open = false;
    for segment in path.segments() {
        if is_open && matches!(segment, PathSegment::MoveTo(_)) {
            shape.close_path();
        }
        is_open = segment != PathSegment::Close;
        match segment {
            PathSegment::MoveTo(to) => shape.move_to(point(to)),
            PathSegment::LineTo(to) => shape.line_to(point(to)),
            PathSegment::QuadTo(a, to) => shape.quad_to(point(a), point(to)),
            PathSegment::CubicTo(a, b, to) => shape.curve_to(point(a), point(b), point(to)),
            PathSegment::Close => shape.close_path(),
        }
    }
    if is_open {
        shape.close_path();
    }
    shape
}

fn is_inside(shape: &BezPath, rule: FillRule, at: Point) -> bool {
    let turns = shape.winding(at);
    match rule {
        FillRule::NonZero => turns != 0,
        FillRule::EvenOdd => turns % 2 != 0,
    }
}

fn can_be_seen(clips: &[(Affine, &ClipPath)], at: Point) -> bool {
    clips
        .iter()
        .all(|(way, clip)| lets_through(clip, *way * at))
}

fn lets_through(clip: &ClipPath, at: Point) -> bool {
    clip.clip_path().is_none_or(|clip| lets_through(clip, at))
        && is_filled(clip.root(), back(clip.transform()) * at)
}

/// Whether one of the shapes in a group is at a point.
fn is_filled(group: &Group, at: Point) -> bool {
    let at = back(group.transform()) * at;
    group.children().iter().any(|node| match node {
        Node::Group(group) => is_filled(group, at),
        Node::Path(path) => {
            let rule = path.fill().map_or(FillRule::NonZero, |fill| fill.rule());
            bounds(path.data()).contains(at) && is_inside(&shape(path.data()), rule, at)
        }
        Node::Text(_) | Node::Image(_) => false,
    })
}
