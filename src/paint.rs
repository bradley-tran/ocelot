//! Draws a laid-out page onto a grid of terminal cells.
//!
//! This follows the order in which Blitz's own painter visits the page, so overlapping elements
//! end up in the right order.

use blitz_dom::node::{ImageData, ListItemLayoutPosition, Marker, TextBrush};
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId};
use kurbo::{Point, Rect, Size, Vec2};
use parley::{GlyphRun, Layout, PositionedLayoutItem};
use style::color::{AbsoluteColor, ColorSpace};
use style::computed_values::{position::T as Position, visibility::T as Visibility};
use style::properties::ComputedValues;
use style::values::computed::{Image, Overflow, TextDecorationLine, font::FontStyle};
use style::values::specified::box_::DisplayOutside;

use crate::cell_font::{BASELINE, CELL_H, CELL_W, char_width};
use crate::grid::{Grid, Rgb, Style, blend};

const WHITE: Rgb = [255; 3];
const IMAGE_COLOR: [f32; 4] = [0.5, 0.5, 0.5, 0.35];
/// Stops a broken layout from asking for an enormous grid.
const MAX_ROWS: f64 = 50_000.0;

pub fn paint(doc: &BaseDocument, cols: usize) -> Grid {
    let Some(root) = doc.try_root_element() else {
        return Grid::new(cols, 0, WHITE);
    };
    let height = root
        .scrollable_overflow()
        .y1
        .max(f64::from(root.final_layout().size.height));
    let rows = (height / CELL_H).ceil().clamp(0.0, MAX_ROWS) as usize;
    let grid = Grid::new(cols, rows, canvas_color(doc, root));
    let mut painter = Painter {
        doc,
        grid,
        markers: Vec::new(),
    };
    painter.element(root, Point::ZERO, Rect::new(0.0, 0.0, f64::MAX, f64::MAX));
    painter.grid
}

/// The page background comes from the root element, or from the body if the root has none.
fn canvas_color(doc: &BaseDocument, root: &Node) -> Rgb {
    let body = root
        .children
        .iter()
        .filter_map(|id| doc.get_node(*id))
        .find(|node| {
            node.element_data()
                .is_some_and(|element| &*element.name.local == "body")
        });
    [Some(root), body]
        .into_iter()
        .flatten()
        .filter_map(|node| Some(background_color(&**node.primary_styles()?)))
        .find(|color| color[3] > 0.0)
        .map_or(WHITE, |color| blend(color, WHITE))
}

struct Painter<'a> {
    doc: &'a BaseDocument,
    grid: Grid,
    /// List markers waiting for the first line of text in their item, which sets their row.
    markers: Vec<ListMarker>,
}

struct ListMarker {
    text: String,
    col: i64,
    style: Style,
    clip: Rect,
}

impl Painter<'_> {
    /// `origin` is where the box that contains this element starts, in page pixels.
    fn element(&mut self, node: &Node, origin: Point, clip: Rect) {
        let Some(element) = node.element_data() else {
            return;
        };
        let Some(style) = node.primary_styles() else {
            return;
        };
        let hidden_input = &*element.name.local == "input" && attr(node, "type") == Some("hidden");
        if style.clone_display().outside() == DisplayOutside::None
            || style.get_effects().opacity == 0.0
            || hidden_input
        {
            return;
        }

        let layout = node.final_layout();
        let shift = node
            .transform()
            .as_deref()
            .map_or(Vec2::ZERO, |t| t.translation());
        let origin = origin + Vec2::new(layout.location.x.into(), layout.location.y.into()) + shift;
        let size = Size::new(layout.size.width.into(), layout.size.height.into());
        let border_box = Rect::from_origin_size(origin, size);
        if is_clipped_away(&style, size) {
            return;
        }

        let visible = style.get_inherited_box().visibility == Visibility::Visible;
        // A masked background is an icon cut out of a solid color, which would show as a block.
        let masks = &style.get_svg().mask_image.0;
        let is_masked = masks.iter().any(|mask| !matches!(mask, Image::None));
        if visible && !is_masked && !node.is_inline_with_only_block_children() {
            self.fill(border_box.intersect(clip), background_color(&style));
        }

        let is_root = self
            .doc
            .try_root_element()
            .is_some_and(|root| root.id == node.id);
        let clip = if is_root {
            clip
        } else {
            clip_overflow(&style, border_box, clip)
        };
        let scroll = node.scroll_offset();
        let scrolled = origin - Vec2::new(scroll.x, scroll.y);
        let content = scrolled
            + Vec2::new(
                (layout.border.left + layout.padding.left).into(),
                (layout.border.top + layout.padding.top).into(),
            );

        if visible {
            if matches!(
                element.image_data(),
                Some(ImageData::Raster(_) | ImageData::Svg(_))
            ) {
                self.image(node, border_box.intersect(clip), &style);
            }
            if element.text_input_data().is_some() || &*element.name.local == "input" {
                let label = attr(node, "value")
                    .or(attr(node, "placeholder"))
                    .unwrap_or_default();
                let row = cell_row(border_box.center().y - CELL_H / 2.0);
                let area = border_box.intersect(clip);
                self.label(
                    label,
                    cell_col(content.x),
                    row,
                    area,
                    self.text_style(&style),
                );
            }
        }
        let waiting = self.markers.len();
        if visible
            && let Some(item) = element.list_item_data.as_deref()
            && let ListItemLayoutPosition::Outside(_) = &item.position
        {
            let text = match &item.marker {
                Marker::Char(c) => c.to_string(),
                Marker::String(text) => text.trim().to_owned(),
            };
            let width: usize = text.chars().map(char_width).sum();
            let col = cell_col(content.x) - width as i64 - 1;
            self.markers.push(ListMarker {
                text,
                col,
                style: self.text_style(&style),
                clip,
            });
        }

        if node.flags.is_inline_root()
            && let Some(text) = &element.inline_layout_data
        {
            let offset = text.content_box_subpixel_offset;
            let start = content
                + Vec2::new(
                    offset.x.into(),
                    f64::from(offset.y) + f64::from(text.block_offset),
                );
            self.text(&text.layout, &text.text, start, node.id, clip);
        }
        self.children(node, scrolled, clip);
        // An item without text still shows its marker.
        self.draw_markers(waiting, cell_row(content.y));
    }

    fn draw_markers(&mut self, from: usize, row: i64) {
        for marker in self.markers.split_off(from.min(self.markers.len())) {
            self.label(&marker.text, marker.col, row, marker.clip, marker.style);
        }
    }

    fn children(&mut self, node: &Node, origin: Point, clip: Rect) {
        let stacking = node.stacking_context.as_deref();
        for child in stacking
            .into_iter()
            .flat_map(|context| context.neg_z_hoisted_children())
        {
            let offset = child.position(node.tree(), node.id);
            self.child(
                child.node_id,
                origin + Vec2::new(offset.x.into(), offset.y.into()),
                clip,
            );
        }
        for id in node.paint_children.borrow().iter().flatten() {
            let offset = node.tree()[*id]
                .lifted_paint_offset(node.id)
                .unwrap_or_default();
            self.child(
                *id,
                origin + Vec2::new(offset.x.into(), offset.y.into()),
                clip,
            );
        }
        for child in stacking
            .into_iter()
            .flat_map(|context| context.pos_z_hoisted_children())
        {
            let offset = child.position(node.tree(), node.id);
            self.child(
                child.node_id,
                origin + Vec2::new(offset.x.into(), offset.y.into()),
                clip,
            );
        }
    }

    fn child(&mut self, id: NodeId, origin: Point, clip: Rect) {
        if let Some(node) = self.doc.get_node(id) {
            self.element(node, origin, clip);
        }
    }

    fn text(
        &mut self,
        layout: &Layout<TextBrush>,
        text: &str,
        origin: Point,
        inline_root: NodeId,
        clip: Rect,
    ) {
        for line in layout.lines() {
            // Text shaped together is split into one glyph run per style. Each of them only knows
            // the whole shaped run, so count how much of it the previous ones covered.
            let (mut shaped_run, mut covered) = (None, 0);
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                if shaped_run.replace(run.run().index()) != Some(run.run().index()) {
                    covered = 0;
                }
                let clusters: Vec<_> = run
                    .run()
                    .visual_clusters()
                    .skip(covered)
                    .take_while(|cluster| cluster.style_index() == run.style_index())
                    .map(|cluster| (cluster.text_range(), f64::from(cluster.advance())))
                    .collect();
                covered += clusters.len();
                let clusters = clusters
                    .into_iter()
                    .map(|(range, advance)| (text.get(range).unwrap_or_default(), advance));
                self.run(&run, clusters, origin, inline_root, clip);
            }
        }
    }

    /// `clusters` holds the text and width of each user-visible character in the run.
    fn run<'t>(
        &mut self,
        run: &GlyphRun<'_, TextBrush>,
        clusters: impl Iterator<Item = (&'t str, f64)>,
        origin: Point,
        inline_root: NodeId,
        clip: Rect,
    ) {
        let node_id = run.style().brush.id;
        let Some(node) = self.doc.get_node(node_id) else {
            return;
        };
        let Some(computed) = node.primary_styles() else {
            return;
        };
        if computed.get_inherited_box().visibility != Visibility::Visible {
            return;
        }

        let left = origin.x + f64::from(run.offset());
        let top = origin.y + f64::from(run.baseline()) - BASELINE;
        let row = cell_row(top);
        self.draw_markers(0, row);

        if node_id != inline_root {
            let area = Rect::new(left, top, left + f64::from(run.advance()), top + CELL_H);
            self.fill(area.intersect(clip), background_color(&computed));
        }

        let mut style = self.text_style(&computed);
        let decoration = self.decoration(node_id, inline_root);
        style.underline = decoration.contains(TextDecorationLine::UNDERLINE);
        style.strike = decoration.contains(TextDecorationLine::LINE_THROUGH);

        let mut x = left;
        for (text, advance) in clusters {
            if contains(clip, x + advance / 2.0, top + CELL_H / 2.0) {
                let mut col = cell_col(x);
                for c in text.chars() {
                    self.write(col, row, c, style);
                    col += char_width(c) as i64;
                }
            }
            x += advance;
        }
    }

    /// Draws text that Blitz's layout has no cell positions for, such as list markers.
    fn label(&mut self, text: &str, mut col: i64, row: i64, clip: Rect, style: Style) {
        for c in text.chars() {
            let (x, y) = ((col as f64 + 0.5) * CELL_W, (row as f64 + 0.5) * CELL_H);
            if contains(clip, x, y) {
                self.write(col, row, c, style);
            }
            col += char_width(c) as i64;
        }
    }

    fn image(&mut self, node: &Node, area: Rect, computed: &ComputedValues) {
        // Tracking pixels and spacers are too small to show.
        if area.width() < CELL_W || area.height() < CELL_H / 2.0 {
            return;
        }
        self.fill(area, IMAGE_COLOR);
        let alt = attr(node, "alt").unwrap_or_default();
        self.label(
            alt,
            cell_col(area.x0),
            cell_row(area.y0),
            area,
            self.text_style(computed),
        );
    }

    fn write(&mut self, col: i64, row: i64, c: char, mut style: Style) {
        let under = self.grid.background(col, row);
        style.bg = under;
        self.grid.put(col, row, c, style);
    }

    fn fill(&mut self, area: Rect, color: [f32; 4]) {
        if color[3] > 0.0 && area.width() > 0.0 && area.height() > 0.0 {
            self.grid.fill(
                cell_col(area.x0)..cell_col(area.x1),
                cell_row(area.y0)..cell_row(area.y1),
                color,
            );
        }
    }

    fn text_style(&self, computed: &ComputedValues) -> Style {
        let font = computed.get_font();
        let color = srgb(&computed.clone_color());
        Style {
            fg: blend(color, WHITE),
            bg: WHITE,
            bold: font.font_weight.value() >= 600.0,
            italic: font.font_style != FontStyle::NORMAL,
            underline: false,
            strike: false,
        }
    }

    /// Decorations are not inherited, but an element's decoration also covers the text inside its
    /// children.
    fn decoration(&self, from: NodeId, inline_root: NodeId) -> TextDecorationLine {
        let mut lines = TextDecorationLine::empty();
        let mut current = Some(from);
        while let Some(node) = current.and_then(|id| self.doc.get_node(id)) {
            if let Some(style) = node.primary_styles() {
                lines |= style.get_text().text_decoration_line;
            }
            current = node.parent.filter(|_| node.id != inline_root);
        }
        lines
    }
}

fn attr<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.attrs()?
        .iter()
        .find(|attr| &*attr.name.local == name)
        .map(|attr| &*attr.value)
}

fn cell_col(x: f64) -> i64 {
    (x / CELL_W).round() as i64
}

fn cell_row(y: f64) -> i64 {
    (y / CELL_H).round() as i64
}

fn contains(clip: Rect, x: f64, y: f64) -> bool {
    x >= clip.x0 && x < clip.x1 && y >= clip.y0 && y < clip.y1
}

fn srgb(color: &AbsoluteColor) -> [f32; 4] {
    *color.to_color_space(ColorSpace::Srgb).raw_components()
}

fn background_color(style: &ComputedValues) -> [f32; 4] {
    srgb(
        &style
            .get_background()
            .background_color
            .resolve_to_absolute(&style.clone_color()),
    )
}

fn clip_overflow(style: &ComputedValues, border_box: Rect, clip: Rect) -> Rect {
    let mut clip = clip;
    if !matches!(style.get_box().overflow_x, Overflow::Visible) {
        clip.x0 = clip.x0.max(border_box.x0);
        clip.x1 = clip.x1.min(border_box.x1);
    }
    if !matches!(style.get_box().overflow_y, Overflow::Visible) {
        clip.y0 = clip.y0.max(border_box.y0);
        clip.y1 = clip.y1.min(border_box.y1);
    }
    clip
}

/// Pages hide text meant only for screen readers by shrinking it to a pixel and clipping it.
fn is_clipped_away(style: &ComputedValues, size: Size) -> bool {
    let positioned = matches!(
        style.get_box().position,
        Position::Absolute | Position::Fixed
    );
    positioned
        && size.width <= 1.0
        && size.height <= 1.0
        && !matches!(style.get_box().overflow_x, Overflow::Visible)
}
