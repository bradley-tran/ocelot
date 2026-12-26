//! Where the parts of an inline `<svg>` are, for scripts that measure them.
//!
//! Another library draws the whole picture, so Blitz has no boxes for what is in it. Charts and
//! diagrams need to know how large their texts are, though, to make room for them.

use blitz_dom::node::{ImageData, svg_matrix};
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId, ns};
use kurbo::{
    Affine, BezPath, Circle, Ellipse, Line, ParamCurve, ParamCurveArclen, Point, Rect, Shape, Size,
};
use style::computed_values::text_anchor::T as TextAnchor;

use crate::cell_font::{CELL_H, CELL_W, char_width};
use crate::dom::{around, attr, inside, tag};

/// How many `<use>` can lead to each other. Some lead to themselves.
const MOST_USES: usize = 8;
/// How exact the lengths of curves are, in pixels.
const ACCURACY: f64 = 0.01;

/// An `<svg>` that is not in another one, with all that is in it.
pub struct Shapes<'a> {
    doc: &'a BaseDocument,
    pub svg: &'a Node,
    /// The size of the place that it has.
    place: Size,
}

/// Which coordinates a place should be in.
#[derive(Clone, Copy, PartialEq)]
pub enum Around {
    /// Those of the closest `<svg>`.
    Closest,
    /// Those of the outermost `<svg>`, from the corner of its place on the page.
    Outermost,
}

impl<'a> Shapes<'a> {
    /// The `<svg>` that an element belongs to.
    pub fn around(doc: &'a BaseDocument, id: NodeId) -> Option<Self> {
        let is_svg = |node: &&Node| tag(node) == "svg";
        let own = doc.get_node(id).filter(is_svg);
        let svg = around(doc, id).filter(is_svg).last().or(own)?;
        let layout = svg.unrounded_layout();
        let inset = layout.border + layout.padding;
        let place = Size::new(
            (layout.size.width - inset.left - inset.right).into(),
            (layout.size.height - inset.top - inset.bottom).into(),
        );
        Some(Self { doc, svg, place })
    }

    /// What an element covers, in its own coordinates.
    pub fn bounds(&self, node: &Node) -> Option<Rect> {
        self.bounds_in(node, 0)
    }

    fn bounds_in(&self, node: &Node, uses: usize) -> Option<Rect> {
        if !is_shown(node) {
            return None;
        }
        let element = node.element_data()?;
        if element.name.ns != ns!(svg) {
            return self.html(node);
        }
        match tag(node) {
            "rect" | "image" | "foreignObject" => Some(self.own_area(node)),
            "text" => join(self.runs(node).into_iter().map(|run| run.area)),
            "tspan" | "textPath" => {
                let text = around(self.doc, node.id).find(|node| tag(node) == "text")?;
                let parts: Vec<_> = inside(self.doc, node.id).map(|node| node.id).collect();
                let runs = self.runs(text).into_iter();
                join(
                    runs.filter(|run| parts.contains(&run.node))
                        .map(|run| run.area),
                )
            }
            "use" => {
                let address = attr(node, "href")?;
                let id = address.trim().strip_prefix('#')?;
                let target = self.doc.get_node(self.doc.get_element_by_id(id)?)?;
                let area = match tag(target) {
                    _ if uses >= MOST_USES => return None,
                    "symbol" => self.children(target, uses + 1)?,
                    _ => self.placed(target, uses + 1)?,
                };
                Some(area + self.own_area(node).origin().to_vec2())
            }
            "g" | "a" | "svg" | "switch" => self.children(node, uses),
            _ => Some(self.outline(node)?.bounding_box()),
        }
    }

    fn children(&self, node: &Node, uses: usize) -> Option<Rect> {
        let children = node.children.iter();
        let children = children.filter_map(|id| self.doc.get_node(*id));
        join(children.filter_map(|child| self.placed(child, uses)))
    }

    /// What an element covers, in the coordinates of the one around it.
    fn placed(&self, node: &Node, uses: usize) -> Option<Rect> {
        let area = self.bounds_in(node, uses)?;
        Some(self.step(node).transform_rect_bbox(area))
    }

    /// The area that attributes describe.
    fn own_area(&self, node: &Node) -> Rect {
        let whole = self.view_box().size();
        let [x, width] = ["x", "width"].map(|name| length(node, name, whole.width));
        let [y, height] = ["y", "height"].map(|name| length(node, name, whole.height));
        Rect::from_origin_size((x, y), (width.max(0.0), height.max(0.0)))
    }

    /// The line around a shape.
    pub fn outline(&self, node: &Node) -> Option<BezPath> {
        let whole = self.view_box().size();
        let [x, x1, x2] = ["cx", "x1", "x2"].map(|name| length(node, name, whole.width));
        let [y, y1, y2] = ["cy", "y1", "y2"].map(|name| length(node, name, whole.height));
        let path = match tag(node) {
            "path" => BezPath::from_svg(attr(node, "d")?).ok()?,
            "rect" => self.own_area(node).to_path(ACCURACY),
            "circle" => {
                let radius = length(node, "r", whole.width);
                Circle::new((x, y), radius).to_path(ACCURACY)
            }
            "ellipse" => {
                let [rx, ry] = ["rx", "ry"].map(|name| length(node, name, whole.width));
                Ellipse::new((x, y), (rx, ry), 0.0).to_path(ACCURACY)
            }
            "line" => Line::new((x1, y1), (x2, y2)).to_path(ACCURACY),
            name @ ("polyline" | "polygon") => {
                let points = attr(node, "points")?;
                let numbers = points.split(|c: char| c == ',' || c.is_whitespace());
                let numbers: Vec<f64> = numbers.filter_map(|part| part.parse().ok()).collect();
                let mut points = numbers.as_chunks().0.iter().map(|&[x, y]| Point::new(x, y));
                let mut path = BezPath::new();
                path.move_to(points.next()?);
                points.for_each(|at| path.line_to(at));
                if name == "polygon" {
                    path.close_path();
                }
                path
            }
            _ => return None,
        };
        (!path.elements().is_empty()).then_some(path)
    }

    /// The way from the coordinates of an element to those of an `<svg>` around it.
    pub fn way(&self, node: &Node, to: Around) -> Affine {
        let mut way = self.step(node);
        if node.id == self.svg.id {
            return way;
        }
        for node in around(self.doc, node.id) {
            if node.id == self.svg.id || (to == Around::Closest && tag(node) == "svg") {
                return self.view(node) * way;
            }
            way = self.step(node) * way;
        }
        way
    }

    /// The way from the coordinates of an element to those of the one around it.
    fn step(&self, node: &Node) -> Affine {
        if node.id == self.svg.id {
            return self.view(node);
        }
        let own = node.primary_styles().and_then(|style| svg_matrix(&style));
        let own = own.map_or(Affine::IDENTITY, |parts| Affine::new(parts.map(f64::from)));
        if tag(node) == "svg" {
            let corner = self.own_area(node).origin().to_vec2();
            own * Affine::translate(corner) * self.view(node)
        } else {
            own
        }
    }

    /// What the `viewBox` of an `<svg>` does.
    fn view(&self, node: &Node) -> Affine {
        let Some(area) = view_box(node) else {
            return Affine::IDENTITY;
        };
        let place = if node.id == self.svg.id {
            self.place
        } else {
            self.own_area(node).size()
        };
        let element = node.element_data();
        if let Some(ImageData::Svg(svg)) = element.and_then(|element| element.image_data()) {
            let view = svg.view_transform(place.width as f32, place.height as f32);
            let parts = [view.sx, view.ky, view.kx, view.sy, view.tx, view.ty];
            return Affine::new(parts.map(f64::from));
        }
        let scale = (place.width / area.width()).min(place.height / area.height());
        let room = place.to_vec2() - area.size().to_vec2() * scale;
        Affine::translate(room / 2.0)
            * Affine::scale(scale)
            * Affine::translate(-area.origin().to_vec2())
    }

    /// The part of its coordinates that the outermost `<svg>` shows.
    fn view_box(&self) -> Rect {
        view_box(self.svg).unwrap_or_else(|| self.place.to_rect())
    }

    /// The size of a cell in the coordinates of the outermost `<svg>`.
    fn cell(&self) -> Size {
        let scale = self.view(self.svg).as_coeffs()[0];
        let scale = if scale > 0.0 && scale.is_finite() {
            scale
        } else {
            1.0
        };
        Size::new(CELL_W, CELL_H) / scale
    }

    /// How long the texts in an element are if they are written behind each other.
    pub fn text_length(&self, node: &Node) -> f64 {
        let mut text = String::new();
        self.write_text(node, &mut text);
        let words: Vec<_> = text.split_whitespace().collect();
        let letters: usize = words
            .iter()
            .flat_map(|word| word.chars())
            .map(char_width)
            .sum();
        (letters + words.len().saturating_sub(1)) as f64 * self.cell().width
    }

    fn write_text(&self, node: &Node, out: &mut String) {
        for child in node.children.iter().filter_map(|id| self.doc.get_node(*id)) {
            if child.is_text_node() {
                out.push_str(&child.text_content());
            } else if is_part_of_text(child) {
                self.write_text(child, out);
            }
        }
    }

    /// The parts of a text with their places.
    fn runs(&self, text: &Node) -> Vec<Run> {
        let mut writer = Writer {
            cell: self.cell(),
            whole: self.view_box().size(),
            ..Writer::default()
        };
        writer.element(self.doc, text);
        writer.finish();
        writer.runs
    }

    /// About how much place HTML needs that is in a picture. It is not laid out.
    fn html(&self, node: &Node) -> Option<Rect> {
        let frame = around(self.doc, node.id).find(|node| tag(node) == "foreignObject")?;
        let lines = node.svg_text_lines();
        let longest = lines
            .iter()
            .map(|line| line.chars().map(char_width).sum::<usize>());
        let cell = self.cell();
        let size = Size::new(
            longest.max().unwrap_or(0) as f64 * cell.width,
            lines.len() as f64 * cell.height,
        );
        Some(Rect::from_origin_size(self.own_area(frame).origin(), size))
    }
}

pub fn length_of(outline: &BezPath) -> f64 {
    outline.perimeter(ACCURACY)
}

/// The point that is a given way along a line.
pub fn point_at(outline: &BezPath, mut way: f64) -> Point {
    let mut last = Point::ORIGIN;
    for segment in outline.segments() {
        let length = segment.arclen(ACCURACY);
        if way <= length {
            return segment.eval(segment.inv_arclen(way.max(0.0), ACCURACY));
        }
        way -= length;
        last = segment.end();
    }
    last
}

/// A part of a text that is in the same element, without what is in other elements there.
struct Run {
    node: NodeId,
    area: Rect,
}

/// Goes through a text like a pen that writes it.
#[derive(Default)]
struct Writer {
    cell: Size,
    whole: Size,
    pen: Point,
    runs: Vec<Run>,
    /// The first part of what is aligned together.
    start: usize,
    align: f64,
    /// Whether the last letter was followed by a space, which only counts if something comes after it.
    has_space: bool,
}

impl Writer {
    fn element(&mut self, doc: &BaseDocument, node: &Node) {
        if !is_shown(node) {
            return;
        }
        let place = |name: &str, whole| attr(node, name).map(|_| length(node, name, whole));
        let (x, y) = (place("x", self.whole.width), place("y", self.whole.height));
        if x.is_some() || y.is_some() || self.runs.is_empty() {
            self.finish();
            let anchor = node.primary_styles();
            let anchor = anchor.map(|style| style.get_inherited_svg().text_anchor);
            self.align = match anchor {
                Some(TextAnchor::Middle) => 0.5,
                Some(TextAnchor::End) => 1.0,
                _ => 0.0,
            };
        }
        self.pen.x = x.unwrap_or(self.pen.x) + length(node, "dx", self.whole.width);
        self.pen.y = y.unwrap_or(self.pen.y) + length(node, "dy", self.whole.height);
        for child in node.children.iter().filter_map(|id| doc.get_node(*id)) {
            if is_part_of_text(child) {
                self.element(doc, child);
            } else if child.is_text_node() {
                self.text(doc, node, &child.text_content());
            }
        }
    }

    fn text(&mut self, doc: &BaseDocument, node: &Node, text: &str) {
        let mut letters = 0;
        for c in text.chars() {
            if c.is_whitespace() {
                self.has_space |= letters > 0 || self.runs.len() > self.start;
                continue;
            }
            let space = usize::from(std::mem::take(&mut self.has_space));
            if letters == 0 {
                // This one is between two parts.
                self.pen.x += space as f64 * self.cell.width;
            } else {
                letters += space;
            }
            letters += char_width(c);
        }
        if letters == 0 {
            return;
        }
        let style = node.primary_styles();
        let size = style.map_or(0.0, |style| style.get_font().font_size.used_size().px());
        let size = Size::new(
            letters as f64 * self.cell.width,
            self.cell.height.max(size.into()),
        );
        let corner = self.pen - (0.0, size.height * rise(doc, node));
        let area = Rect::from_origin_size(corner, size);
        self.runs.push(Run {
            node: node.id,
            area,
        });
        self.pen.x += size.width;
    }

    /// Aligns what has been written since the last time.
    fn finish(&mut self) {
        let runs = &mut self.runs[self.start..];
        if let Some(whole) = join(runs.iter().map(|run| run.area)) {
            let shift = whole.width() * self.align;
            for run in runs {
                run.area = run.area - kurbo::Vec2::new(shift, 0.0);
            }
            self.pen.x -= shift;
        }
        self.start = self.runs.len();
        self.has_space = false;
    }
}

/// How much of a text is over the line that it is written on.
fn rise(doc: &BaseDocument, node: &Node) -> f64 {
    let own = attr(node, "dominant-baseline");
    let line = own.or_else(|| {
        around(doc, node.id)
            .take_while(|node| tag(node) != "svg")
            .find_map(|node| attr(node, "dominant-baseline"))
    });
    match line {
        Some("middle" | "central") => 0.5,
        Some("hanging" | "text-before-edge") => 0.0,
        Some("text-after-edge") => 1.0,
        _ => 0.75,
    }
}

/// Whether an element in a text also has some of it. Others describe it, such as `<title>`.
fn is_part_of_text(node: &Node) -> bool {
    matches!(tag(node), "tspan" | "textPath" | "a")
}

fn is_shown(node: &Node) -> bool {
    let display = node.primary_styles().map(|style| style.clone_display());
    display.is_some_and(|display| !display.is_none())
}

fn join(areas: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    areas.into_iter().reduce(|a, b| a.union(b))
}

/// The first number of an attribute. `whole` is what a percentage is part of.
fn length(node: &Node, name: &str, whole: f64) -> f64 {
    let value = attr(node, name).unwrap_or_default().trim();
    let end = value.find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+' | 'e' | 'E'));
    let (number, unit) = value.split_at(end.unwrap_or(value.len()));
    // An `em` looks like the start of an exponent.
    let number = number.trim_end_matches(['e', 'E']).parse().unwrap_or(0.0);
    match unit {
        "%" => number * whole / 100.0,
        "m" | "rem" => number * CELL_H,
        _ => number,
    }
}

fn view_box(node: &Node) -> Option<Rect> {
    let value = attr(node, "viewBox")?;
    let numbers = value.split(|c: char| c == ',' || c.is_whitespace());
    let numbers: Vec<f64> = numbers.filter_map(|part| part.parse().ok()).collect();
    let &[x, y, width, height] = numbers.as_array()?;
    (width > 0.0 && height > 0.0).then(|| Rect::from_origin_size((x, y), (width, height)))
}
