//! What the stylesheets of a page say about the elements of an inline `<svg>`, for usvg.
//!
//! usvg only knows the attributes and the `<style>` elements inside of the `<svg>`. The rest is added
//! to the `style` attribute of each element.

use std::fmt::Write;

use markup5ever::local_name;
use style::color::{AbsoluteColor, ColorSpace};
use style::properties::ComputedValues;
use style::values::computed::effects::Filter;
use style::values::computed::{CSSPixelLength, Color, SVGPaint, SVGPaintKind};
use style::values::generics::svg::SVGPaintFallback;
use style::values::specified::box_::DisplayInside;
use style_traits::{CssWriter, ToCss};
use stylo_taffy::CopyStyleGetters;

use super::Node;

/// Writes the declarations that usvg would not find otherwise.
///
/// Those of an element that another `<svg>` borrows depend on the color there.
pub(super) fn write_declarations(
    node: &Node,
    is_root: bool,
    has_sheet: bool,
    is_borrowed: bool,
    out: &mut String,
) {
    let Some(element) = node.element_data() else {
        return;
    };
    let Some(style) = node.primary_styles() else {
        return;
    };
    let parent = (!is_root)
        .then(|| node.parent.and_then(|id| node.tree()[id].primary_styles()))
        .flatten();
    let parent: Option<&ComputedValues> = parent.as_ref().map(|parent| &***parent);
    let tag = &*element.name.local;
    let own_style = element.attr(local_name!("style")).unwrap_or_default();
    let attribute = |name: &str| {
        let mut attributes = element.attrs().iter();
        let found = attributes.find(|attr| &*attr.name.local == name);
        found.map(|attr| &*attr.value)
    };
    // What an element says itself can be overruled, so it has to be repeated.
    let is_own = |name: &str| has_sheet || own_style.contains(name) || attribute(name).is_some();

    // What is borrowed still says `currentColor`, and so do the files with symbols.
    let color = style.clone_color();
    let is_other = || parent.is_none_or(|parent| parent.clone_color() != color);
    if !is_borrowed && tag == "use" || is_borrowed && is_other() {
        put("color", &color_css(color), out);
    }

    if tag != "stop" {
        let (new, old) = (
            style.get_inherited_svg(),
            parent.map(|parent| parent.get_inherited_svg()),
        );
        macro_rules! inherited {
            ($($name:literal $field:ident)*) => {$(
                if old.is_none_or(|old| old.$field != new.$field) || is_own($name) {
                    put($name, &css(&new.$field), out);
                }
            )*};
        }
        let is_same = old.is_some_and(|old| std::ptr::eq(old, new));
        if !is_same || has_sheet {
            for (name, paint, old) in [
                ("fill", &new.fill, old.map(|old| &old.fill)),
                ("stroke", &new.stroke, old.map(|old| &old.stroke)),
            ] {
                // The address in an attribute is already right.
                let is_address = attribute(name).is_some_and(|value| value.contains("url("));
                if (old != Some(paint) || is_own(name))
                    && !(is_address && matches!(paint.kind, SVGPaintKind::PaintServer(_)))
                {
                    put(name, &paint_css(paint, &style, is_borrowed), out);
                }
            }
            inherited! {
                "fill-opacity" fill_opacity
                "fill-rule" fill_rule
                "clip-rule" clip_rule
                "stroke-opacity" stroke_opacity
                "stroke-width" stroke_width
                "stroke-dasharray" stroke_dasharray
                "stroke-dashoffset" stroke_dashoffset
                "stroke-linecap" stroke_linecap
                "stroke-linejoin" stroke_linejoin
                "stroke-miterlimit" stroke_miterlimit
                "text-anchor" text_anchor
            }
        }
        let visibility = style.clone_visibility();
        if parent.is_none_or(|parent| parent.clone_visibility() != visibility)
            || is_own("visibility")
        {
            put("visibility", &css(&visibility), out);
        }
        write_font(&style, parent, &is_own, out);
    } else {
        let svg = style.get_svg();
        put("stop-color", &lasting_css(&svg.stop_color, &style, is_borrowed), out);
        put("stop-opacity", &css(&svg.stop_opacity), out);
    }

    let opacity = style.get_effects().opacity;
    let filters = &style.get_effects().filter.0;
    let is_known = |filter: &Filter| !matches!(filter, Filter::Url(_) | Filter::DropShadow(_));
    let has_filter = !filters.is_empty() && filters.iter().all(is_known);
    if is_root {
        // The page itself draws the box with these, so that usvg must not do it, too.
        if opacity != 1.0 {
            put("opacity", "1", out);
        }
        if has_filter {
            put("filter", "none", out);
        }
        return;
    }
    if has_filter {
        put("filter", &css(&style.slow_clone_filter()), out);
    }
    if opacity != 1.0 || is_own("opacity") {
        put("opacity", &css(&opacity), out);
    }
    // Only for what is drawn, because everything in `<defs>` can still be used.
    if style.get_box().display.inside() == DisplayInside::None && is_drawn(tag) {
        put("display", "none", out);
    }
    if (attribute("transform").is_none() || own_style.contains("transform"))
        && let Some([a, b, c, d, e, f]) = svg_matrix(&style)
    {
        put(
            "transform",
            &format!("matrix({a} {b} {c} {d} {e} {f})"),
            out,
        );
    }
}

fn write_font(
    style: &ComputedValues,
    parent: Option<&ComputedValues>,
    is_own: &impl Fn(&str) -> bool,
    out: &mut String,
) {
    let new = style.get_font();
    let old = parent.map(|parent| parent.get_font());
    if old.is_some_and(|old| std::ptr::eq(old, new)) && !is_own("font") {
        return;
    }
    let size = |font: &style::properties::style_structs::Font| font.font_size.used_size().px();
    // The root may have another size as a box on the page. usvg finds what it says itself.
    let is_known = old.is_none() && is_own("font-size");
    if !is_known && (old.map(size) != Some(size(new)) || is_own("font")) {
        put("font-size", &format!("{}px", size(new)), out);
    }
    if old.is_none_or(|old| old.font_weight != new.font_weight) || is_own("font") {
        put("font-weight", &new.font_weight.value().to_string(), out);
    }
    if old.is_none_or(|old| old.font_style != new.font_style) || is_own("font") {
        let is_normal = new.font_style == style::values::computed::FontStyle::NORMAL;
        put(
            "font-style",
            if is_normal { "normal" } else { "italic" },
            out,
        );
    }
}

/// What the `transform` of an element in an `<svg>` does, with its numbers in the order of
/// `matrix()`. Gives nothing if it does nothing or if it depends on the size of the element.
pub fn svg_matrix(style: &ComputedValues) -> Option<[f32; 6]> {
    let transform = &style.get_box().transform;
    if transform.0.is_empty() {
        return None;
    }
    let (matrix, has_depth) = transform.to_transform_3d_matrix(None).ok()?;
    let origin = &style.get_box().transform_origin;
    let origin = [&origin.horizontal, &origin.vertical].map(|at| at.to_length());
    let [x, y] = match origin {
        [Some(x), Some(y)] => [x, y].map(|at: CSSPixelLength| at.px()),
        _ => [0.0; 2],
    };
    let [a, b, c, d] = [matrix.m11, matrix.m12, matrix.m21, matrix.m22];
    let e = matrix.m41 + x - a * x - c * y;
    let f = matrix.m42 + y - b * x - d * y;
    (!has_depth).then_some([a, b, c, d, e, f])
}

fn put(name: &str, value: &str, out: &mut String) {
    let _ = write!(out, "{name}:{value}!important;");
}

fn css(value: &impl ToCss) -> String {
    let mut out = String::new();
    let _ = value.to_css(&mut CssWriter::new(&mut out));
    out
}

fn color_css(color: AbsoluteColor) -> String {
    let [r, g, b, alpha] = *color.to_color_space(ColorSpace::Srgb).raw_components();
    let [r, g, b] = [r, g, b].map(|part| (part.clamp(0.0, 1.0) * 255.0).round());
    format!("rgba({r},{g},{b},{alpha})")
}

/// A color, which stays `currentColor` in what is borrowed
fn lasting_css(color: &Color, style: &ComputedValues, is_borrowed: bool) -> String {
    if is_borrowed && color.is_currentcolor() {
        return "currentColor".into();
    }
    color_css(color.resolve_to_absolute(&style.clone_color()))
}

fn paint_css(paint: &SVGPaint, style: &ComputedValues, is_borrowed: bool) -> String {
    let color = |color: &Color| lasting_css(color, style, is_borrowed);
    match &paint.kind {
        SVGPaintKind::None => "none".into(),
        SVGPaintKind::Color(value) => color(value),
        SVGPaintKind::ContextFill => "context-fill".into(),
        SVGPaintKind::ContextStroke => "context-stroke".into(),
        SVGPaintKind::PaintServer(address) => {
            // The style engine has put the address of the page before it.
            let address = css(address);
            let address = address.trim_start_matches("url(").trim_end_matches(')');
            let address = address.trim_matches('"');
            let id = address.rsplit_once('#').map_or("", |(_, id)| id);
            let fallback = match &paint.fallback {
                SVGPaintFallback::Unset => String::new(),
                SVGPaintFallback::None => " none".into(),
                SVGPaintFallback::Color(value) => format!(" {}", color(value)),
            };
            format!("url(#{id}){fallback}")
        }
    }
}

fn is_drawn(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "circle"
            | "ellipse"
            | "foreignObject"
            | "g"
            | "image"
            | "line"
            | "path"
            | "polygon"
            | "polyline"
            | "rect"
            | "svg"
            | "switch"
            | "text"
            | "textPath"
            | "tspan"
            | "use"
    )
}
