//! Draws what scripts want on their canvases.
//!
//! A pen draws on a sheet, which is what a canvas shows or a picture that nobody sees. Scripts have
//! both as objects that they cannot look into. The rules of the web's own interfaces are in
//! `web/canvas.js`.

use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::rc::Rc;

use blitz_dom::node::{ImageData, RasterImageData, SvgImageData};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageReader, Limits};
use kurbo::{Affine, Arc as Curve, BezPath, PathEl, Point, Rect, Shape, StrokeOpts, Vec2};
use resvg::tiny_skia::{
    BlendMode, Color, ColorU8, FillRule, FilterQuality, GradientStop, LineCap, LineJoin,
    LinearGradient, Mask, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint,
    PremultipliedColorU8, RadialGradient, Shader, SpreadMode, Stroke, StrokeDash, SweepGradient,
    Transform,
};
use resvg::usvg;
use rquickjs::class::{JsClass, Readable, Trace, Tracer};
use rquickjs::function::Constructor;
use rquickjs::{
    Class, Ctx, FromJs, Function, IntoJs, JsLifetime, Object, Result, TypedArray, Value,
};
use style::color::{AbsoluteColor, ColorSpace};
use style::context::QuirksMode;
use style::parser::ParserContext;
use style::stylesheets::{Origin, UrlExtraData};
use style::values::specified::Color as CssColor;
use style_traits::ParsingMode;
use url::Url;

use super::document::Text;
use super::engine::{Shared, bytes_of, host_steps};
use crate::cell_font::{CELL_H, CELL_W};
use crate::drawing::{Drawing, Label, Memory, Share};
use crate::page::guarded;
use crate::screen::width;

/// Canvases with more pixels than this stay empty, as they do in other browsers.
const MOST_PIXELS: u64 = 1 << 24;
/// Photos can be larger.
const LARGEST_PICTURE: u64 = 1 << 26;
/// How many lines and curves a path can have.
const MOST_PARTS: usize = 2_000_000;
/// Letters smaller than this are not meant to be read.
const SMALLEST_LETTERS: f64 = 3.0;

/// Something that scripts can hold but not look into.
macro_rules! handles {
    ($($name:ident($inside:ty);)*) => {
        $(
            #[derive(Clone)]
            pub struct $name(pub $inside);

            // SAFETY: There is nothing in it that belongs to the engine.
            unsafe impl JsLifetime<'_> for $name {
                type Changed<'to> = $name;
            }

            impl<'js> Trace<'js> for $name {
                fn trace<'a>(&self, _: Tracer<'a, 'js>) {}
            }

            impl<'js> JsClass<'js> for $name {
                const NAME: &'static str = stringify!($name);
                type Mutable = Readable;

                fn constructor(_: &Ctx<'js>) -> Result<Option<Constructor<'js>>> {
                    Ok(None)
                }
            }

            impl<'js> FromJs<'js> for $name {
                fn from_js(_: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
                    Ok(Class::<Self>::from_value(&value)?.borrow().clone())
                }
            }

            impl<'js> IntoJs<'js> for $name {
                fn into_js(self, ctx: &Ctx<'js>) -> Result<Value<'js>> {
                    Class::instance(ctx.clone(), self)?.into_js(ctx)
                }
            }
        )*
    };
}

handles! {
    Sheet(Rc<RefCell<Drawing>>);
    Pen(Rc<RefCell<Hand>>);
    Track(Rc<RefCell<Route>>);
    Ink(Rc<InkKind>);
}

/// A path, and where the points go that are added to it.
#[derive(Clone, Default)]
pub struct Route {
    path: BezPath,
    matrix: Affine,
}

/// The path of a script, or the one that a pen is making.
struct Way(Rc<RefCell<Route>>);

impl<'js> FromJs<'js> for Way {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        Ok(Self(match Class::<Pen>::from_value(&value) {
            Ok(pen) => pen.borrow().0.borrow().route.clone(),
            Err(_) => Track::from_js(ctx, value)?.0,
        }))
    }
}

/// What something is drawn with.
pub enum InkKind {
    Plain([f32; 4]),
    Gradient(RefCell<Gradient>),
    Pattern {
        sheet: Sheet,
        /// Whether it goes on to the sides, and up and down.
        repeats: (bool, bool),
        matrix: Cell<Affine>,
    },
}

pub struct Gradient {
    kind: GradientKind,
    stops: Vec<(f32, [f32; 4])>,
}

enum GradientKind {
    Linear(Point, Point),
    Radial(Point, f64, Point, f64),
    Conic(f64, Point),
}

/// What a script can change about its pen.
#[derive(Clone)]
struct State {
    alpha: f32,
    mix: Mix,
    is_smooth: bool,
    line_width: f64,
    cap: LineCap,
    join: LineJoin,
    miter: f64,
    dashes: Vec<f64>,
    dash_offset: f64,
    fill: Ink,
    stroke: Ink,
    /// Where it can draw, if not everywhere.
    clip: Option<Rc<(Mask, Option<Share>)>>,
    letters: Letters,
}

#[derive(Clone)]
struct Letters {
    size: f64,
    is_bold: bool,
    is_italic: bool,
    /// How much of a text comes before the point where it is drawn.
    align: f64,
    /// How far the middle of the letters is below that point, for letters of size 1.
    lift: f64,
}

/// How something is mixed with what is there.
#[derive(Clone, Copy)]
struct Mix {
    mode: BlendMode,
    /// Whether it also changes what is around the thing that is drawn.
    is_wide: bool,
    /// Whether it hides the texts below it, or erases them.
    hides: bool,
}

/// A pen with everything that belongs to it.
pub struct Hand {
    sheet: Rc<RefCell<Drawing>>,
    route: Rc<RefCell<Route>>,
    state: State,
    saved: Vec<(State, Affine)>,
    memory: Memory,
}

/// What to draw, in pixels of the sheet.
enum Form<'a> {
    Fill(&'a BezPath, FillRule),
    /// The path is the one before the matrix, which also makes the line wider.
    Stroke(&'a BezPath, Affine),
}

impl State {
    fn new() -> Self {
        let black = Ink(Rc::new(InkKind::Plain([0.0, 0.0, 0.0, 1.0])));
        Self {
            alpha: 1.0,
            mix: Mix::of("source-over").unwrap_or(Mix {
                mode: BlendMode::SourceOver,
                is_wide: false,
                hides: true,
            }),
            is_smooth: true,
            line_width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter: 10.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
            fill: black.clone(),
            stroke: black,
            clip: None,
            letters: Letters {
                size: 10.0,
                is_bold: false,
                is_italic: false,
                align: 0.0,
                lift: 0.0,
            },
        }
    }
}

impl Mix {
    fn of(name: &str) -> Option<Self> {
        let (mode, is_wide, hides) = match name {
            "source-over" => (BlendMode::SourceOver, false, true),
            "source-in" => (BlendMode::SourceIn, true, true),
            "source-out" => (BlendMode::SourceOut, true, true),
            "source-atop" => (BlendMode::SourceAtop, false, true),
            "destination-over" => (BlendMode::DestinationOver, false, false),
            "destination-in" => (BlendMode::DestinationIn, true, false),
            "destination-out" => (BlendMode::DestinationOut, false, true),
            "destination-atop" => (BlendMode::DestinationAtop, true, false),
            "copy" => (BlendMode::Source, true, true),
            "xor" => (BlendMode::Xor, false, true),
            "lighter" => (BlendMode::Plus, false, false),
            "multiply" => (BlendMode::Multiply, false, false),
            "screen" => (BlendMode::Screen, false, false),
            "overlay" => (BlendMode::Overlay, false, false),
            "darken" => (BlendMode::Darken, false, false),
            "lighten" => (BlendMode::Lighten, false, false),
            "color-dodge" => (BlendMode::ColorDodge, false, false),
            "color-burn" => (BlendMode::ColorBurn, false, false),
            "hard-light" => (BlendMode::HardLight, false, false),
            "soft-light" => (BlendMode::SoftLight, false, false),
            "difference" => (BlendMode::Difference, false, false),
            "exclusion" => (BlendMode::Exclusion, false, false),
            "hue" => (BlendMode::Hue, false, false),
            "saturation" => (BlendMode::Saturation, false, false),
            "color" => (BlendMode::Color, false, false),
            "luminosity" => (BlendMode::Luminosity, false, false),
            _ => return None,
        };
        Some(Self {
            mode,
            is_wide,
            hides,
        })
    }
}

fn transform(matrix: Affine) -> Transform {
    let [a, b, c, d, e, f] = matrix.as_coeffs().map(|number| number as f32);
    Transform::from_row(a, b, c, d, e, f)
}

/// The same matrix, if it can be undone.
fn undone(matrix: Affine) -> Option<Affine> {
    let is_real = matrix.is_finite() && matrix.determinant().abs() > 1e-12;
    is_real.then(|| matrix.inverse())
}

/// The path in the form that can be drawn. There is none without a length.
fn drawable(path: &BezPath) -> Option<Path> {
    let mut builder = PathBuilder::with_capacity(path.elements().len(), path.elements().len() * 2);
    let xy = |point: Point| (point.x as f32, point.y as f32);
    for part in path.elements() {
        match *part {
            PathEl::MoveTo(to) => builder.move_to(xy(to).0, xy(to).1),
            PathEl::LineTo(to) => builder.line_to(xy(to).0, xy(to).1),
            PathEl::QuadTo(a, to) => builder.quad_to(xy(a).0, xy(a).1, xy(to).0, xy(to).1),
            PathEl::CurveTo(a, b, to) => {
                builder.cubic_to(xy(a).0, xy(a).1, xy(b).0, xy(b).1, xy(to).0, xy(to).1);
            }
            PathEl::ClosePath => builder.close(),
        }
    }
    builder.finish()
}

fn rect_path(rect: Rect) -> BezPath {
    let mut path = BezPath::new();
    path.move_to((rect.x0, rect.y0));
    path.line_to((rect.x1, rect.y0));
    path.line_to((rect.x1, rect.y1));
    path.line_to((rect.x0, rect.y1));
    path.close_path();
    path
}

fn rule(is_even_odd: bool) -> FillRule {
    if is_even_odd {
        FillRule::EvenOdd
    } else {
        FillRule::Winding
    }
}

fn is_inside(path: &BezPath, rule: FillRule, at: Point) -> bool {
    let bounds = path.control_box();
    let is_near = at.x >= bounds.x0 && at.x <= bounds.x1 && at.y >= bounds.y0 && at.y <= bounds.y1;
    is_near
        && match (path.winding(at), rule) {
            (winding, FillRule::Winding) => winding != 0,
            (winding, FillRule::EvenOdd) => winding % 2 != 0,
        }
}

impl Route {
    fn has_room(&self) -> bool {
        self.path.elements().len() < MOST_PARTS
    }

    fn move_to(&mut self, to: Point) {
        if to.is_finite() && self.has_room() {
            self.path.move_to(self.matrix * to);
        }
    }

    /// Makes sure that there is a point to go on from.
    fn begin(&mut self, at: Point) {
        if self.path.elements().is_empty() {
            self.path.move_to(self.matrix * at);
        }
    }

    fn line_to(&mut self, to: Point) {
        if to.is_finite() && self.has_room() {
            if self.path.elements().is_empty() {
                return self.move_to(to);
            }
            self.path.line_to(self.matrix * to);
        }
    }

    fn quad_to(&mut self, a: Point, to: Point) {
        if a.is_finite() && to.is_finite() && self.has_room() {
            self.begin(a);
            self.path.quad_to(self.matrix * a, self.matrix * to);
        }
    }

    fn curve_to(&mut self, a: Point, b: Point, to: Point) {
        if a.is_finite() && b.is_finite() && to.is_finite() && self.has_room() {
            self.begin(a);
            let matrix = self.matrix;
            self.path.curve_to(matrix * a, matrix * b, matrix * to);
        }
    }

    fn close(&mut self) {
        if !self.path.elements().is_empty() && self.has_room() {
            self.path.close_path();
        }
    }

    /// Where the last line ended, before the matrix.
    fn end(&self) -> Option<Point> {
        Some(undone(self.matrix)? * self.path.current_position()?)
    }

    /// How exact curves have to be for nobody to see a difference.
    fn tolerance(&self) -> f64 {
        0.05 / self.matrix.determinant().abs().sqrt().max(1e-3)
    }

    /// Adds a part of an ellipse, with a line to its start.
    fn ellipse(&mut self, middle: Point, radii: Vec2, turn: f64, start: f64, sweep: f64) {
        let curve = Curve::new(middle, radii, start, sweep, turn);
        let place = |angle: f64| {
            let away = Point::new(radii.x * angle.cos(), radii.y * angle.sin());
            middle + (Affine::rotate(turn) * away).to_vec2()
        };
        self.line_to(place(start));
        if radii.x > 0.0 && radii.y > 0.0 && sweep != 0.0 {
            let matrix = self.matrix;
            for part in curve.append_iter(self.tolerance()) {
                self.path.push(matrix * part);
            }
        } else {
            self.line_to(place(start + sweep));
        }
    }

    /// Rounds the corner that lines through these points would have.
    fn arc_to(&mut self, corner: Point, to: Point, radius: f64) {
        if !corner.is_finite() || !to.is_finite() || !radius.is_finite() {
            return;
        }
        self.begin(corner);
        let Some(from) = self.end() else {
            return;
        };
        let (back, on) = (from - corner, to - corner);
        let (before, after) = (back.hypot(), on.hypot());
        let turn = back.cross(on);
        if radius == 0.0 || before == 0.0 || after == 0.0 || turn.abs() < 1e-9 * before * after {
            return self.line_to(corner);
        }
        let half = (back.dot(on) / (before * after)).clamp(-1.0, 1.0).acos() / 2.0;
        let distance = radius / half.tan();
        let start = corner + back * (distance / before);
        let end = corner + on * (distance / after);
        let towards = back / before + on / after;
        let middle = corner + towards / towards.hypot() * (radius / half.sin());
        let first = (start - middle).atan2();
        let mut sweep = (end - middle).atan2() - first;
        // It is always the short way around.
        if sweep > std::f64::consts::PI {
            sweep -= std::f64::consts::TAU;
        } else if sweep < -std::f64::consts::PI {
            sweep += std::f64::consts::TAU;
        }
        self.ellipse(middle, Vec2::new(radius, radius), 0.0, first, sweep);
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        if [x, y, w, h].iter().all(|number| number.is_finite()) && self.has_room() {
            self.move_to(Point::new(x, y));
            self.line_to(Point::new(x + w, y));
            self.line_to(Point::new(x + w, y + h));
            self.line_to(Point::new(x, y + h));
            self.close();
        }
    }

    /// The radii are for each corner, from the left at the top and clockwise.
    fn round_rect(&mut self, [x, y, w, h]: [f64; 4], radii: [Vec2; 4]) {
        /// How far the handles of a curve are from its ends to make it a quarter of a circle.
        const ROUND: f64 = 0.447_715;
        let room = [
            (w.abs(), radii[0].x + radii[1].x),
            (h.abs(), radii[1].y + radii[2].y),
            (w.abs(), radii[2].x + radii[3].x),
            (h.abs(), radii[3].y + radii[0].y),
        ];
        let fits = room.iter().filter(|(_, wanted)| *wanted > 0.0);
        let scale = fits.fold(1.0_f64, |scale, (room, wanted)| scale.min(room / wanted));
        let signs = Vec2::new(w.signum(), h.signum());
        let [a, b, c, d] = radii.map(|r| Vec2::new(r.x * signs.x * scale, r.y * signs.y * scale));
        let (left, top, right, bottom) = (x, y, x + w, y + h);
        let at = Point::new;
        self.move_to(at(left + a.x, top));
        self.line_to(at(right - b.x, top));
        self.curve_to(
            at(right - b.x * ROUND, top),
            at(right, top + b.y * ROUND),
            at(right, top + b.y),
        );
        self.line_to(at(right, bottom - c.y));
        self.curve_to(
            at(right, bottom - c.y * ROUND),
            at(right - c.x * ROUND, bottom),
            at(right - c.x, bottom),
        );
        self.line_to(at(left + d.x, bottom));
        self.curve_to(
            at(left + d.x * ROUND, bottom),
            at(left, bottom - d.y * ROUND),
            at(left, bottom - d.y),
        );
        self.line_to(at(left, top + a.y));
        self.curve_to(
            at(left, top + a.y * ROUND),
            at(left + a.x * ROUND, top),
            at(left + a.x, top),
        );
        self.close();
        self.move_to(at(x, y));
    }

    fn add(&mut self, other: &BezPath, matrix: Affine) {
        if self.path.elements().len() + other.elements().len() <= MOST_PARTS && matrix.is_finite() {
            let matrix = self.matrix * matrix;
            self.path
                .extend(other.elements().iter().map(|part| matrix * *part));
        }
    }
}

impl Gradient {
    fn shader(&self, alpha: f32, matrix: Affine) -> Option<Shader<'static>> {
        let point = |at: Point| resvg::tiny_skia::Point::from_xy(at.x as f32, at.y as f32);
        let mut stops = self.stops.clone();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let stops: Vec<_> = stops
            .into_iter()
            .map(|(offset, color)| GradientStop::new(offset, plain_color(color, alpha)))
            .collect();
        let spread = SpreadMode::Pad;
        match self.kind {
            _ if stops.is_empty() => None,
            // Browsers do not draw these at all.
            GradientKind::Linear(from, to) if from == to => None,
            GradientKind::Linear(from, to) => {
                LinearGradient::new(point(from), point(to), stops, spread, transform(matrix))
            }
            GradientKind::Radial(from, small, to, large) if from == to && small == large => None,
            GradientKind::Radial(from, small, to, large) => RadialGradient::new(
                point(from),
                small as f32,
                point(to),
                large as f32,
                stops,
                spread,
                transform(matrix),
            ),
            GradientKind::Conic(start, middle) => {
                let matrix = matrix * Affine::rotate_about(start, middle);
                SweepGradient::new(point(middle), 0.0, 360.0, stops, spread, transform(matrix))
            }
        }
    }
}

fn plain_color([r, g, b, a]: [f32; 4], alpha: f32) -> Color {
    let [r, g, b, a] = [r, g, b, a * alpha].map(|part| part.clamp(0.0, 1.0));
    Color::from_rgba(r, g, b, a).unwrap_or(Color::TRANSPARENT)
}

impl InkKind {
    /// One color that stands for all of it, for texts.
    fn main(&self) -> [f32; 4] {
        match self {
            Self::Plain(color) => *color,
            Self::Gradient(gradient) => {
                let gradient = gradient.borrow();
                let middle = gradient.stops.get(gradient.stops.len() / 2);
                middle.map_or([0.0; 4], |(_, color)| *color)
            }
            Self::Pattern { .. } => [0.0, 0.0, 0.0, 1.0],
        }
    }

    /// How opaque it is at least.
    fn alpha(&self) -> f32 {
        match self {
            Self::Plain(color) => color[3],
            Self::Gradient(gradient) => {
                let alphas = gradient.borrow();
                let alphas = alphas.stops.iter().map(|(_, color)| color[3]);
                alphas.reduce(f32::min).unwrap_or(0.0)
            }
            Self::Pattern { .. } => 1.0,
        }
    }
}

impl Hand {
    fn new(sheet: Rc<RefCell<Drawing>>, memory: Memory) -> Self {
        Self {
            sheet,
            route: Rc::default(),
            state: State::new(),
            saved: Vec::new(),
            memory,
        }
    }

    fn matrix(&self) -> Affine {
        self.route.borrow().matrix
    }

    fn save(&mut self) {
        self.saved.push((self.state.clone(), self.matrix()));
    }

    fn restore(&mut self) {
        if let Some((state, matrix)) = self.saved.pop() {
            self.state = state;
            self.route.borrow_mut().matrix = matrix;
        }
    }

    fn reset(&mut self) {
        self.state = State::new();
        self.saved.clear();
        *self.route.borrow_mut() = Route::default();
    }

    /// The path that a script wants to use, in pixels of the sheet.
    fn path(&self, own: Option<&Track>) -> BezPath {
        match own {
            Some(own) => self.matrix() * &own.0.borrow().path,
            None => self.route.borrow().path.clone(),
        }
    }

    fn line(&self) -> Stroke {
        let state = &self.state;
        let dashes: Vec<_> = state.dashes.iter().map(|dash| *dash as f32).collect();
        Stroke {
            width: state.line_width as f32,
            miter_limit: state.miter as f32,
            line_cap: state.cap,
            line_join: state.join,
            // There is none for dashes without a length, which look like a normal line.
            dash: StrokeDash::new(dashes, state.dash_offset as f32),
        }
    }

    fn fill(&self, path: &BezPath, rule: FillRule) {
        self.draw(&Form::Fill(path, rule), &self.state.fill);
    }

    /// `path` is in pixels of the sheet.
    fn stroke(&self, path: &BezPath) {
        let matrix = self.matrix();
        if let Some(back) = undone(matrix) {
            self.draw(&Form::Stroke(&(back * path), matrix), &self.state.stroke);
        }
    }

    fn draw(&self, form: &Form<'_>, ink: &Ink) {
        let matrix = self.matrix();
        // What strokes are drawn with is moved together with the line.
        let of_ink = match form {
            Form::Fill(..) => matrix,
            Form::Stroke(..) => Affine::IDENTITY,
        };
        let alpha = self.state.alpha;
        let quality = self.quality();
        match &*ink.0 {
            InkKind::Plain(color) => {
                self.lay(form, Shader::SolidColor(plain_color(*color, alpha)), None);
            }
            InkKind::Gradient(gradient) => {
                if let Some(shader) = gradient.borrow().shader(alpha, of_ink) {
                    self.lay(form, shader, None);
                }
            }
            InkKind::Pattern {
                sheet,
                repeats,
                matrix: own,
            } => {
                let tile = sheet.0.borrow();
                let Some(picture) = tile.picture() else {
                    return;
                };
                self.sheet.borrow_mut().is_foreign |= tile.is_foreign;
                let place = transform(of_ink * own.get());
                let spread = SpreadMode::Repeat;
                let shader = Pattern::new(picture.as_ref(), spread, quality, alpha, place);
                // It can only go on in all directions, so the rest has to be cut off.
                const FAR: f64 = 1e6;
                let (w, h) = (f64::from(tile.width), f64::from(tile.height));
                let area = Rect::new(
                    if repeats.0 { -FAR } else { 0.0 },
                    if repeats.1 { -FAR } else { 0.0 },
                    if repeats.0 { FAR } else { w },
                    if repeats.1 { FAR } else { h },
                );
                let area = (*repeats != (true, true)).then(|| matrix * own.get() * rect_path(area));
                self.lay(form, shader, area.as_ref());
            }
        }
        if self.state.mix.hides {
            let alpha = ink.0.alpha() * alpha;
            match form {
                Form::Fill(path, rule) => {
                    self.cover(|at| {
                        if is_inside(path, *rule, at) {
                            alpha
                        } else {
                            0.0
                        }
                    });
                }
                // Lines are thin, so a text can still be read.
                Form::Stroke(..) => {}
            }
        }
    }

    fn quality(&self) -> FilterQuality {
        if self.state.is_smooth {
            FilterQuality::Bilinear
        } else {
            FilterQuality::Nearest
        }
    }

    /// Weakens the texts under something new, see [`Drawing::cover`].
    fn cover(&self, cover: impl Fn(Point) -> f32) {
        let is_wide = self.state.mix.is_wide;
        self.sheet.borrow_mut().cover(|at| {
            if !self.can_draw(at) {
                0.0
            } else if is_wide {
                1.0
            } else {
                cover(at)
            }
        });
    }

    /// Whether a point is where the pen can draw.
    fn can_draw(&self, at: Point) -> bool {
        self.state.clip.as_ref().is_none_or(|clip| {
            let (mask, _) = &**clip;
            let is_there = at.x >= 0.0 && at.x < f64::from(mask.width()) && at.y >= 0.0;
            let place = at.y as usize * mask.width() as usize + at.x.max(0.0) as usize;
            is_there && mask.data().get(place).is_some_and(|cover| *cover > 127)
        })
    }

    /// Draws pixels, but only inside the given path if there is one.
    fn lay(&self, form: &Form<'_>, shader: Shader<'_>, area: Option<&BezPath>) {
        let mut sheet = self.sheet.borrow_mut();
        let Some(canvas) = sheet.canvas() else {
            return;
        };
        let own_clip = self.state.clip.as_ref().map(|clip| &clip.0);
        let work = || {
            let cut = area.and_then(|area| {
                let all = own_clip.cloned();
                narrower(
                    all,
                    area,
                    FillRule::Winding,
                    canvas.width(),
                    canvas.height(),
                )
            });
            let clip = cut.as_ref().or(own_clip);
            let mix = self.state.mix;
            let paint = Paint {
                shader,
                blend_mode: if mix.is_wide {
                    BlendMode::SourceOver
                } else {
                    mix.mode
                },
                anti_alias: true,
                ..Paint::default()
            };
            let render = |target: &mut Pixmap, clip: Option<&Mask>| match form {
                Form::Fill(path, rule) => {
                    if let Some(path) = drawable(path) {
                        target.fill_path(&path, &paint, *rule, Transform::identity(), clip);
                    }
                }
                Form::Stroke(path, matrix) => {
                    if let Some(path) = drawable(path) {
                        let line = self.line();
                        target.stroke_path(&path, &paint, &line, transform(*matrix), clip);
                    }
                }
            };
            if mix.is_wide {
                if let Some(mut layer) = Pixmap::new(canvas.width(), canvas.height()) {
                    render(&mut layer, cut.as_ref());
                    let paint = PixmapPaint {
                        blend_mode: mix.mode,
                        ..PixmapPaint::default()
                    };
                    let place = Transform::identity();
                    canvas.draw_pixmap(0, 0, layer.as_ref(), &paint, place, own_clip);
                }
            } else {
                render(canvas, clip);
            }
        };
        // The numbers of scripts can be as strange as they like.
        let _ = guarded(work);
    }

    fn clip(&mut self, path: &BezPath, rule: FillRule) {
        let sheet = self.sheet.borrow();
        let (width, height) = (sheet.width, sheet.height);
        drop(sheet);
        let size = width as usize * height as usize;
        let all = self.state.clip.as_ref().map(|clip| clip.0.clone());
        let share = self.memory.take(size);
        if share.is_none() {
            return;
        }
        let mask = guarded(|| narrower(all, path, rule, width, height));
        self.state.clip = mask.ok().flatten().map(|mask| Rc::new((mask, share)));
    }

    /// Makes an area as clear as if nothing had been drawn there.
    fn clear(&self, area: Rect) {
        let path = self.matrix() * rect_path(area);
        let own_clip = self.state.clip.as_ref().map(|clip| &clip.0);
        let mut sheet = self.sheet.borrow_mut();
        // Many do this before they draw for the first time.
        if sheet.picture().is_some() {
            let ground = sheet.ground();
            let bounds = path.control_box();
            let size = Rect::new(0.0, 0.0, sheet.width.into(), sheet.height.into());
            let is_all = own_clip.is_none()
                && self.matrix().as_coeffs()[1..3] == [0.0, 0.0]
                && bounds.intersect(size) == size;
            if let Some(canvas) = sheet.canvas() {
                if is_all {
                    canvas.fill(ground);
                } else {
                    let _ = guarded(|| {
                        let paint = Paint {
                            shader: Shader::SolidColor(ground),
                            blend_mode: BlendMode::Source,
                            anti_alias: true,
                            ..Paint::default()
                        };
                        if let Some(path) = drawable(&path) {
                            let place = Transform::identity();
                            canvas.fill_path(&path, &paint, FillRule::Winding, place, own_clip);
                        }
                    });
                }
            }
        }
        drop(sheet);
        self.sheet.borrow_mut().cover(|at| {
            let is_cleared = self.can_draw(at) && is_inside(&path, FillRule::Winding, at);
            if is_cleared { 1.0 } else { 0.0 }
        });
    }

    /// Draws a part of another sheet into an area.
    fn paste(&self, source: &Sheet, from: Rect, to: Rect) {
        let is_same = Rc::ptr_eq(&source.0, &self.sheet);
        let source = source.0.borrow();
        let whole = Rect::new(0.0, 0.0, source.width.into(), source.height.into());
        let seen = from.intersect(whole);
        if from.is_zero_area() || to.is_zero_area() || seen.is_zero_area() {
            return;
        }
        let place = Affine::translate(to.origin().to_vec2())
            * Affine::scale_non_uniform(to.width() / from.width(), to.height() / from.height())
            * Affine::translate(-from.origin().to_vec2());
        let place = self.matrix() * place;
        let is_foreign = source.is_foreign;
        let labels = source.labels.clone();
        // Only the part that is wanted, so that nothing beside it shows at its edges.
        let cut = seen.expand();
        let picture = source.picture().and_then(|picture| {
            if cut == whole {
                return Some((is_same.then(|| picture.clone()), Point::ZERO));
            }
            let part = resvg::tiny_skia::IntRect::from_xywh(
                cut.x0 as i32,
                cut.y0 as i32,
                cut.width() as u32,
                cut.height() as u32,
            )?;
            Some((Some(picture.clone_rect(part)?), cut.origin()))
        });
        let area = place * rect_path(seen);
        let form = Form::Fill(&area, FillRule::Winding);
        let alpha = self.state.alpha;
        if let Some((copy, corner)) = picture {
            let held = (!is_same).then_some(source);
            let kept = held.as_ref().and_then(|source| source.picture());
            let Some(picture) = copy.as_ref().or(kept) else {
                return;
            };
            let shader = Pattern::new(
                picture.as_ref(),
                SpreadMode::Pad,
                self.quality(),
                alpha,
                transform(place * Affine::translate(corner.to_vec2())),
            );
            if self.state.mix.hides && !self.sheet.borrow().labels.is_empty() {
                let back = undone(place);
                let cover = |at: Point| {
                    let at = back.map_or(Point::ORIGIN, |back| back * at) - corner.to_vec2();
                    let is_there = seen.contains(at + corner.to_vec2());
                    let pixel = picture.pixel(at.x.max(0.0) as u32, at.y.max(0.0) as u32);
                    let pixel = pixel.filter(|_| is_there);
                    pixel.map_or(0.0, |pixel| f32::from(pixel.alpha()) / 255.0 * alpha)
                };
                // The sheet cannot be changed while this one is being looked at.
                self.sheet
                    .borrow_mut()
                    .cover(|at| if self.can_draw(at) { cover(at) } else { 0.0 });
            }
            self.lay(&form, shader, None);
        }
        let mut sheet = self.sheet.borrow_mut();
        sheet.is_foreign |= is_foreign;
        for label in labels {
            if !from.contains(label.at) {
                continue;
            }
            let at = place * label.at;
            let direction = place * (label.at + label.direction) - at;
            if direction.hypot() > 0.0 && self.can_draw(at) {
                sheet.write(Label {
                    at,
                    direction: direction / direction.hypot(),
                    strength: label.strength * alpha,
                    ..label
                });
            }
        }
    }

    fn write(&self, text: &str, at: Point, is_outline: bool) {
        let state = &self.state;
        let letters = &state.letters;
        let matrix = self.matrix();
        let at = matrix * (at + Vec2::new(0.0, letters.lift * letters.size));
        let direction = matrix * Point::new(1.0, 0.0) - matrix * Point::ZERO;
        let up = matrix * Point::new(0.0, 1.0) - matrix * Point::ZERO;
        let ink = if is_outline {
            &state.stroke
        } else {
            &state.fill
        };
        let mut color = ink.0.main();
        color[3] *= state.alpha;
        let is_seen = at.is_finite()
            && direction.hypot() > 0.0
            && up.hypot() * letters.size >= SMALLEST_LETTERS
            && color[3] > 0.05
            && !matches!(state.mix.mode, BlendMode::DestinationOut)
            && !text.trim().is_empty();
        if !is_seen {
            return;
        }
        let label = Label {
            text: text
                .chars()
                .map(|c| if c.is_whitespace() { ' ' } else { c })
                .collect(),
            at,
            align: letters.align,
            direction: direction / direction.hypot(),
            color,
            is_bold: letters.is_bold,
            is_italic: letters.is_italic,
            is_outline,
            strength: 1.0,
        };
        let mut sheet = self.sheet.borrow_mut();
        let scale = sheet.scale.get().unwrap_or(Vec2::new(1.0, 1.0));
        let whole = Rect::new(0.0, 0.0, sheet.width.into(), sheet.height.into());
        let points = label.points(scale);
        let can_draw = points.iter().filter(|at| self.can_draw(**at)).count() >= 2;
        if can_draw && points.iter().any(|at| whole.contains(*at)) {
            sheet.write(label);
        }
    }

    /// How long a text is, and how high a row is, in the pen's own pixels.
    fn measure(&self, text: &str) -> [f64; 2] {
        let scale = self
            .sheet
            .borrow()
            .scale
            .get()
            .unwrap_or(Vec2::new(1.0, 1.0));
        let matrix = self.matrix();
        let length = |x, y| (matrix * Point::new(x, y) - matrix * Point::ZERO).hypot();
        let (across, down) = (length(1.0, 0.0), length(0.0, 1.0));
        let safe = |size: f64| if size > 0.0 { size } else { 1.0 };
        [
            width(text) as f64 * CELL_W * scale.x / safe(across),
            CELL_H * scale.y / safe(down),
        ]
    }
}

/// Takes everything away from a mask that is not in the path. Without one, all of the path is there.
fn narrower(
    mask: Option<Mask>,
    path: &BezPath,
    rule: FillRule,
    width: u32,
    height: u32,
) -> Option<Mask> {
    let identity = Transform::identity();
    let path = drawable(path);
    match (mask, path) {
        (Some(mut mask), Some(path)) => {
            mask.intersect_path(&path, rule, true, identity);
            Some(mask)
        }
        (mask, path) => {
            // Nothing is in a path without a length.
            let mut new = match mask {
                Some(mut mask) => {
                    mask.clear();
                    mask
                }
                None => Mask::new(width, height)?,
            };
            if let Some(path) = path {
                new.fill_path(&path, rule, true, identity);
            }
            Some(new)
        }
    }
}

/// Reads a color, and says how scripts get it back.
fn read_color(text: &str) -> Option<([f32; 4], String)> {
    let nowhere = UrlExtraData::from(Url::parse("about:blank").ok()?);
    let context = ParserContext::new(
        Origin::Author,
        &nowhere,
        None,
        ParsingMode::DEFAULT,
        QuirksMode::NoQuirks,
        Default::default(),
        None,
        None,
        Default::default(),
    );
    let mut input = cssparser::Parser::new(text);
    let color = CssColor::parse_and_compute(&context, &mut input, None).ok()?;
    let color = color.resolve_to_absolute(&AbsoluteColor::BLACK);
    let color = color.to_color_space(ColorSpace::Srgb);
    let color = color.raw_components().map(|part| part.clamp(0.0, 1.0));
    let [r, g, b, a] = color;
    let [r, g, b] = [r, g, b].map(|part| (part * 255.0).round() as u8);
    let name = if a >= 1.0 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        let a = (a * 1000.0).round() / 1000.0;
        format!("rgba({r}, {g}, {b}, {a})")
    };
    Some((color, name))
}

fn multiplied(rgba: &[u8], width: u32, height: u32) -> Option<Pixmap> {
    let mut picture = Pixmap::new(width, height)?;
    let (pixels, _) = rgba.as_chunks();
    for (to, [r, g, b, a]) in picture.pixels_mut().iter_mut().zip(pixels) {
        *to = ColorU8::from_rgba(*r, *g, *b, *a).premultiply();
    }
    Some(picture)
}

fn unmultiplied(pixel: PremultipliedColorU8) -> [u8; 4] {
    let color = pixel.demultiply();
    [color.red(), color.green(), color.blue(), color.alpha()]
}

/// Draws a picture of the page in its own size.
fn picture_of(image: &ImageData) -> Option<Pixmap> {
    match image {
        ImageData::Raster(RasterImageData {
            width,
            height,
            data,
        }) => multiplied(data.as_ref(), *width, *height),
        ImageData::Svg(svg) => vector_picture(svg),
        ImageData::None => None,
    }
}

fn vector_picture(svg: &SvgImageData) -> Option<Pixmap> {
    let size = svg.tree.size();
    let (width, height) = (size.width().ceil() as u32, size.height().ceil() as u32);
    if !fits(width, height, LARGEST_PICTURE) {
        return None;
    }
    let mut picture = Pixmap::new(width, height)?;
    resvg::render(&svg.tree, Transform::identity(), &mut picture.as_mut());
    Some(picture)
}

fn fits(width: u32, height: u32, most: u64) -> bool {
    u64::from(width) * u64::from(height) <= most
}

/// Reads the file of a picture.
fn read_picture(bytes: &[u8]) -> Option<Pixmap> {
    let reader = ImageReader::new(Cursor::new(bytes));
    if let Ok(mut decoder) = reader.with_guessed_format().ok()?.into_decoder() {
        let (width, height) = decoder.dimensions();
        if !fits(width, height, LARGEST_PICTURE) {
            return None;
        }
        decoder.set_limits(Limits::default()).ok()?;
        let orientation = decoder.orientation();
        let mut picture = DynamicImage::from_decoder(decoder).ok()?;
        if let Ok(orientation) = orientation {
            picture.apply_orientation(orientation);
        }
        let picture = picture.into_rgba8();
        return multiplied(picture.as_raw(), picture.width(), picture.height());
    }
    // It must not reach for files on the user's computer.
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _, _| None),
        },
        ..usvg::Resolvers::default()
    };
    let svg = SvgImageData::from_data(bytes, &usvg::Options::default(), &resolvers).ok()?;
    vector_picture(&svg)
}

/// Writes a picture as a file of the given kind. Gives the kind that it has become with it.
fn encode(picture: &Pixmap, kind: &str, quality: f64) -> Option<(&'static str, Vec<u8>)> {
    let (width, height) = (picture.width(), picture.height());
    let mut file = Vec::new();
    let pixels = picture.pixels().iter();
    let kind = match kind {
        "image/jpeg" => {
            // There is no alpha, so all is in front of black.
            let rgb: Vec<_> = pixels
                .flat_map(|pixel| [pixel.red(), pixel.green(), pixel.blue()])
                .collect();
            let quality = if (0.0..=1.0).contains(&quality) {
                quality
            } else {
                0.92
            };
            let encoder = JpegEncoder::new_with_quality(&mut file, (quality * 100.0) as u8);
            encoder
                .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                .ok()?;
            "image/jpeg"
        }
        other => {
            let rgba: Vec<_> = pixels.flat_map(|pixel| unmultiplied(*pixel)).collect();
            let color = ExtendedColorType::Rgba8;
            if other == "image/webp" {
                let encoder = WebPEncoder::new_lossless(&mut file);
                encoder.write_image(&rgba, width, height, color).ok()?;
                "image/webp"
            } else {
                let encoder = PngEncoder::new(&mut file);
                encoder.write_image(&rgba, width, height, color).ok()?;
                "image/png"
            }
        }
    };
    Some((kind, file))
}

/// The part of a drawing that starts at the given pixel, as scripts read it.
fn read_pixels(drawing: &Drawing, x: i64, y: i64, width: usize, height: usize) -> Vec<u8> {
    let empty = drawing.ground().to_color_u8();
    let empty = [empty.red(), empty.green(), empty.blue(), empty.alpha()];
    let picture = drawing.picture();
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in 0..height as i64 {
        for col in 0..width as i64 {
            let place = u32::try_from(x + col).ok().zip(u32::try_from(y + row).ok());
            let is_there = place.is_some_and(|(x, y)| x < drawing.width && y < drawing.height);
            let pixel = place.and_then(|(x, y)| picture?.pixel(x, y));
            pixels.extend(match pixel {
                Some(pixel) => unmultiplied(pixel),
                None if is_there => empty,
                None => [0; 4],
            });
        }
    }
    pixels
}

/// Puts pixels as scripts have them on a drawing, whatever is there.
fn write_pixels(drawing: &mut Drawing, rgba: &[u8], row_width: usize, at: (i64, i64), part: Rect) {
    let Some(canvas) = drawing.canvas() else {
        return;
    };
    let (width, height) = (i64::from(canvas.width()), i64::from(canvas.height()));
    let (pixels, _) = rgba.as_chunks::<4>();
    let to = canvas.pixels_mut();
    for row in part.y0 as i64..part.y1 as i64 {
        for col in part.x0 as i64..part.x1 as i64 {
            let (x, y) = (at.0 + col, at.1 + row);
            if x < 0 || y < 0 || x >= width || y >= height {
                continue;
            }
            let from = pixels.get(row as usize * row_width + col as usize);
            if let Some([r, g, b, a]) = from {
                let color = ColorU8::from_rgba(*r, *g, *b, *a).premultiply();
                to[(y * width + x) as usize] = color;
            }
        }
    }
}

fn numbers<const N: usize>(all: &[f64]) -> Option<[f64; N]> {
    let all = <[f64; N]>::try_from(all).ok()?;
    all.iter().all(|number| number.is_finite()).then_some(all)
}

/// Sizes that no canvas can have give one without pixels.
fn sane((width, height): (f64, f64)) -> (u32, u32) {
    let (width, height) = (width as u32, height as u32);
    if fits(width, height, MOST_PIXELS) {
        (width, height)
    } else {
        (0, 0)
    }
}

impl Shared {
    pub fn sheet(&self, width: f64, height: f64, is_solid: bool) -> Sheet {
        let (width, height) = sane((width, height));
        let drawing = Drawing::new(width, height, is_solid, self.drawings.clone());
        Sheet(Rc::new(RefCell::new(drawing)))
    }

    /// Makes a sheet of a picture from the given address. An empty one stands for the page itself.
    pub fn sheet_of(&self, picture: Pixmap, url: &str) -> Option<Sheet> {
        let mut drawing = Drawing::of(picture, &self.drawings)?;
        drawing.is_foreign = !url.is_empty() && !self.is_own(url);
        Some(Sheet(Rc::new(RefCell::new(drawing))))
    }

    /// Whether scripts may read what is at an address without asking anyone.
    fn is_own(&self, url: &str) -> bool {
        Url::parse(url)
            .is_ok_and(|url| matches!(url.scheme(), "data" | "blob") || url.origin() == self.origin)
    }

    /// Makes a sheet of a picture that the page shows, which came from the given address.
    pub fn sheet_of_image(&self, image: &ImageData, url: &str) -> Option<Sheet> {
        let picture = guarded(|| picture_of(image)).ok().flatten()?;
        self.sheet_of(picture, url)
    }
}

/// What the web's interfaces need for canvases, on any thread.
pub fn define<'js>(ctx: &Ctx<'js>, host: &Object<'js>, shared: &Rc<Shared>) -> Result<()> {
    let read_pixels = |ctx: Ctx<'js>, sheet: Sheet, x: f64, y: f64, w: f64, h: f64| {
        let sheet = sheet.0.borrow();
        let (width, height) = sane((w, h));
        if sheet.is_foreign || width == 0 || height == 0 {
            return Ok(None);
        }
        let (x, y) = (x as i64, y as i64);
        let x = x.clamp(-(1 << 40), 1 << 40);
        let y = y.clamp(-(1 << 40), 1 << 40);
        let pixels = read_pixels(&sheet, x, y, width as usize, height as usize);
        TypedArray::<u8>::new(ctx, pixels).map(Some)
    };
    host.set("read_pixels", Function::new(ctx.clone(), read_pixels)?)?;
    let encode = |ctx: Ctx<'js>,
                  sheet: Sheet,
                  kind: Text,
                  quality: f64|
     -> Result<Option<Vec<Value<'js>>>> {
        let mut sheet = sheet.0.borrow_mut();
        let was_new = sheet.is_new;
        let file = if sheet.is_foreign {
            None
        } else {
            let picture = sheet.canvas();
            picture.and_then(|picture| encode(picture, &kind.0, quality))
        };
        sheet.is_new = was_new;
        let Some((kind, file)) = file else {
            return Ok(None);
        };
        let file = TypedArray::<u8>::new(ctx.clone(), file)?;
        Ok(Some(vec![kind.into_js(&ctx)?, file.into_js(&ctx)?]))
    };
    host.set("encode_sheet", Function::new(ctx.clone(), encode)?)?;

    host_steps! { ctx, host, shared;
        sheet = |it, width: f64, height: f64, is_solid: bool| it.sheet(width, height, is_solid);
        // The address says whether scripts may read it, see [`Shared::sheet_of`].
        read_picture = |it, bytes: TypedArray<'js, u8>, url: Text| {
            let picture = guarded(|| read_picture(&bytes_of(&bytes)));
            picture.ok().flatten().and_then(|picture| it.sheet_of(picture, &url.0))
        };
        resize_sheet = |_it, sheet: Sheet, width: f64, height: f64| {
            let (width, height) = sane((width, height));
            sheet.0.borrow_mut().resize(width, height);
        };
        sheet_size = |_it, sheet: Sheet| {
            let sheet = sheet.0.borrow();
            vec![sheet.width, sheet.height]
        };
        is_foreign = |_it, sheet: Sheet| sheet.0.borrow().is_foreign;
        // The texts of a sheet, which are not among its pixels.
        texts_of = |it, sheet: Sheet| {
            let from = sheet.0.borrow();
            (!from.labels.is_empty()).then(|| {
                let texts = it.sheet(from.width.into(), from.height.into(), false);
                texts.0.borrow_mut().labels = from.labels.clone();
                texts
            })
        };

        pen = |it, sheet: Sheet| {
            Pen(Rc::new(RefCell::new(Hand::new(sheet.0, it.drawings.clone()))))
        };
        save_pen = |_it, pen: Pen| pen.0.borrow_mut().save();
        restore_pen = |_it, pen: Pen| pen.0.borrow_mut().restore();
        reset_pen = |_it, pen: Pen| pen.0.borrow_mut().reset();
        move_pen = |_it, pen: Pen, matrix: Vec<f64>| {
            if let Some(matrix) = numbers(&matrix) {
                pen.0.borrow().route.borrow_mut().matrix = Affine::new(matrix);
            }
        };
        set_number = |_it, pen: Pen, name: Text, value: f64| {
            let state = &mut pen.0.borrow_mut().state;
            match name.0.as_str() {
                "alpha" => state.alpha = value as f32,
                "smooth" => state.is_smooth = value != 0.0,
                "width" => state.line_width = value,
                "miter" => state.miter = value,
                "offset" => state.dash_offset = value,
                "align" => state.letters.align = value,
                "lift" => state.letters.lift = value,
                "size" => state.letters.size = value,
                "bold" => state.letters.is_bold = value != 0.0,
                "italic" => state.letters.is_italic = value != 0.0,
                _ => {}
            }
        };
        // Says whether there is such a thing.
        set_word = |_it, pen: Pen, name: Text, word: Text| {
            let state = &mut pen.0.borrow_mut().state;
            let word = word.0.as_str();
            match name.0.as_str() {
                "cap" => state.cap = match word {
                    "butt" => LineCap::Butt,
                    "round" => LineCap::Round,
                    "square" => LineCap::Square,
                    _ => return false,
                },
                "join" => state.join = match word {
                    "miter" => LineJoin::Miter,
                    "round" => LineJoin::Round,
                    "bevel" => LineJoin::Bevel,
                    _ => return false,
                },
                _ => match Mix::of(word) {
                    Some(mix) => state.mix = mix,
                    None => return false,
                },
            }
            true
        };
        set_dashes = |_it, pen: Pen, dashes: Vec<f64>| {
            pen.0.borrow_mut().state.dashes = dashes;
        };
        set_ink = |_it, pen: Pen, is_stroke: bool, ink: Ink| {
            let state = &mut pen.0.borrow_mut().state;
            if is_stroke {
                state.stroke = ink;
            } else {
                state.fill = ink;
            }
        };

        color_name = |_it, text: Text| read_color(&text.0).map(|(_, name)| name);
        color = |_it, text: Text| {
            let color = read_color(&text.0).map_or([0.0; 4], |(color, _)| color);
            Ink(Rc::new(InkKind::Plain(color)))
        };
        gradient = |_it, kind: Text, at: Vec<f64>| {
            let kind = match (kind.0.as_str(), at.as_slice()) {
                ("linear", &[a, b, c, d]) => {
                    GradientKind::Linear(Point::new(a, b), Point::new(c, d))
                }
                ("radial", &[a, b, r, c, d, s]) => {
                    GradientKind::Radial(Point::new(a, b), r, Point::new(c, d), s)
                }
                (_, &[start, x, y]) => GradientKind::Conic(start, Point::new(x, y)),
                _ => return None,
            };
            let gradient = Gradient { kind, stops: Vec::new() };
            Some(Ink(Rc::new(InkKind::Gradient(RefCell::new(gradient)))))
        };
        // Says whether it is a color.
        add_stop = |_it, ink: Ink, offset: f64, color: Text| {
            let color = read_color(&color.0);
            if let (InkKind::Gradient(gradient), Some((color, _))) = (&*ink.0, &color) {
                gradient.borrow_mut().stops.push((offset as f32, *color));
            }
            color.is_some()
        };
        pattern = |it, sheet: Sheet, across: bool, down: bool| {
            // What happens to the sheet later does not change the pattern.
            let from = sheet.0.borrow();
            let copy = from.picture().and_then(|picture| {
                Drawing::of(picture.clone(), &it.drawings)
            });
            let mut copy = copy.unwrap_or_else(|| {
                Drawing::new(from.width, from.height, false, it.drawings.clone())
            });
            copy.is_foreign = from.is_foreign;
            Ink(Rc::new(InkKind::Pattern {
                sheet: Sheet(Rc::new(RefCell::new(copy))),
                repeats: (across, down),
                matrix: Cell::new(Affine::IDENTITY),
            }))
        };
        move_pattern = |_it, ink: Ink, to: Vec<f64>| {
            if let (InkKind::Pattern { matrix, .. }, Some(to)) = (&*ink.0, numbers(&to)) {
                matrix.set(Affine::new(to));
            }
        };

        track = |_it| Track(Rc::default());
        // From the way in which SVG writes them. Gives nothing for one that is wrong.
        read_track = |_it, text: Text| {
            let path = BezPath::from_svg(&text.0).unwrap_or_default();
            let route = Route { path, matrix: Affine::IDENTITY };
            Track(Rc::new(RefCell::new(route)))
        };
        begin = |_it, way: Way| way.0.borrow_mut().path = BezPath::new();
        move_to = |_it, way: Way, x: f64, y: f64| way.0.borrow_mut().move_to(Point::new(x, y));
        line_to = |_it, way: Way, x: f64, y: f64| way.0.borrow_mut().line_to(Point::new(x, y));
        quad_to = |_it, way: Way, a: f64, b: f64, x: f64, y: f64| {
            way.0.borrow_mut().quad_to(Point::new(a, b), Point::new(x, y));
        };
        curve_to = |_it, way: Way, points: Vec<f64>| {
            if let Some([a, b, c, d, x, y]) = numbers(&points) {
                let (a, b) = (Point::new(a, b), Point::new(c, d));
                way.0.borrow_mut().curve_to(a, b, Point::new(x, y));
            }
        };
        arc_to = |_it, way: Way, a: f64, b: f64, x: f64, y: f64, radius: f64| {
            way.0.borrow_mut().arc_to(Point::new(a, b), Point::new(x, y), radius);
        };
        ellipse = |_it, way: Way, shape: Vec<f64>| {
            if let Some([x, y, across, down, turn, start, sweep]) = numbers(&shape) {
                let radii = Vec2::new(across, down);
                way.0.borrow_mut().ellipse(Point::new(x, y), radii, turn, start, sweep);
            }
        };
        rect_to = |_it, way: Way, x: f64, y: f64, w: f64, h: f64| {
            way.0.borrow_mut().rect(x, y, w, h);
        };
        round_rect = |_it, way: Way, shape: Vec<f64>| {
            if let Some([x, y, w, h, a, b, c, d, e, f, g, i]) = numbers(&shape) {
                let radii = [(a, b), (c, d), (e, f), (g, i)].map(Vec2::from);
                way.0.borrow_mut().round_rect([x, y, w, h], radii);
            }
        };
        close = |_it, way: Way| way.0.borrow_mut().close();
        add_track = |_it, way: Way, other: Way, matrix: Vec<f64>| {
            if let Some(matrix) = numbers(&matrix) {
                let other = other.0.borrow().path.clone();
                way.0.borrow_mut().add(&other, Affine::new(matrix));
            }
        };

        fill = |_it, pen: Pen, own: Option<Track>, is_even_odd: bool| {
            let pen = pen.0.borrow();
            pen.fill(&pen.path(own.as_ref()), rule(is_even_odd));
        };
        stroke = |_it, pen: Pen, own: Option<Track>| {
            let pen = pen.0.borrow();
            pen.stroke(&pen.path(own.as_ref()));
        };
        clip = |_it, pen: Pen, own: Option<Track>, is_even_odd: bool| {
            let mut pen = pen.0.borrow_mut();
            let path = pen.path(own.as_ref());
            pen.clip(&path, rule(is_even_odd));
        };
        fill_rect = |_it, pen: Pen, x: f64, y: f64, w: f64, h: f64| {
            if let Some([x, y, w, h]) = numbers(&[x, y, w, h]) {
                let pen = pen.0.borrow();
                let path = pen.matrix() * rect_path(Rect::new(x, y, x + w, y + h));
                pen.fill(&path, FillRule::Winding);
            }
        };
        stroke_rect = |_it, pen: Pen, x: f64, y: f64, w: f64, h: f64| {
            if let Some([x, y, w, h]) = numbers(&[x, y, w, h]) {
                let pen = pen.0.borrow();
                pen.stroke(&(pen.matrix() * rect_path(Rect::new(x, y, x + w, y + h))));
            }
        };
        clear_rect = |_it, pen: Pen, x: f64, y: f64, w: f64, h: f64| {
            if let Some([x, y, w, h]) = numbers(&[x, y, w, h]) {
                pen.0.borrow().clear(Rect::new(x, y, x + w, y + h).abs());
            }
        };
        paste = |_it, pen: Pen, sheet: Sheet, places: Vec<f64>| {
            if let Some([x, y, w, h, tx, ty, tw, th]) = numbers(&places) {
                let from = Rect::new(x, y, x + w, y + h).abs();
                let to = Rect::new(tx, ty, tx + tw, ty + th).abs();
                pen.0.borrow().paste(&sheet, from, to);
            }
        };
        write = |_it, pen: Pen, text: Text, x: f64, y: f64, is_outline: bool| {
            pen.0.borrow().write(&text.0, Point::new(x, y), is_outline);
        };
        measure = |_it, pen: Pen, text: Text| pen.0.borrow().measure(&text.0).to_vec();
        // Whether the page knows how large the sheet is shown.
        has_scale = |_it, pen: Pen| pen.0.borrow().sheet.borrow().scale.get().is_some();
        write_pixels = |_it, sheet: Sheet, rgba: TypedArray<'js, u8>, places: Vec<f64>, texts: Option<Sheet>| {
            if let Some([row, x, y, left, top, right, bottom]) = numbers(&places) {
                let part = Rect::new(left, top, right, bottom);
                let rgba = bytes_of(&rgba);
                let at = (x as i64, y as i64);
                let mut sheet = sheet.0.borrow_mut();
                write_pixels(&mut sheet, &rgba, row as usize, at, part);
                let area = part + Vec2::new(x, y);
                sheet.cover(|at| if area.contains(at) { 1.0 } else { 0.0 });
                // They were there when a script took the pixels from here.
                for label in texts.iter().flat_map(|texts| texts.0.borrow().labels.clone()) {
                    if area.contains(label.at) {
                        sheet.write(label);
                    }
                }
            }
        };
        is_in_track = |_it, pen: Pen, own: Option<Track>, x: f64, y: f64, is_even_odd: bool| {
            is_inside(&pen.0.borrow().path(own.as_ref()), rule(is_even_odd), Point::new(x, y))
        };
        is_on_track = |_it, pen: Pen, own: Option<Track>, x: f64, y: f64| {
            let pen = pen.0.borrow();
            let Some(back) = undone(pen.matrix()) else {
                return false;
            };
            let line = kurbo::Stroke::new(pen.state.line_width)
                .with_miter_limit(pen.state.miter)
                .with_dashes(pen.state.dash_offset, pen.state.dashes.iter().copied());
            let path = back * pen.path(own.as_ref());
            let outline = kurbo::stroke(path, &line, &StrokeOpts::default(), 0.1);
            is_inside(&outline, FillRule::Winding, back * Point::new(x, y))
        };
    }
    Ok(())
}
