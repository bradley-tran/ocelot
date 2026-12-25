//! Draws a laid-out page onto a grid of terminal cells.
//!
//! This follows the order in which Blitz's own painter visits the page, so overlapping elements
//! end up in the right order.

use std::collections::{HashMap, HashSet};

use blitz_dom::node::{ImageData, ListItemLayoutPosition, Marker, TextBrush};
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId};
use kurbo::{Point, Rect, Size, Vec2};
use parley::{GlyphRun, Layout, PositionedLayoutItem};
use style::color::{AbsoluteColor, ColorSpace};
use style::computed_values::{
    object_fit::T as ObjectFit, position::T as Position, visibility::T as Visibility,
};
use style::properties::ComputedValues;
use style::values::computed::{Image, Overflow, TextDecorationLine, font::FontStyle};
use style::values::specified::box_::DisplayOutside;

use crate::cell_font::{BASELINE, CELL_H, CELL_W, char_width};
use crate::grid::{Grid, Id, Rgb, Style, blend};
use crate::picture::{Picture, Placement};

const WHITE: Rgb = [255; 3];
const IMAGE_COLOR: [f32; 4] = [0.5, 0.5, 0.5, 0.35];
/// Stops a broken layout from asking for an enormous grid.
const MAX_ROWS: f64 = 50_000.0;

pub struct Painting {
    pub grid: Grid,
    pub links: Vec<String>,
    /// The address of each image.
    pub images: Vec<String>,
    pub anchors: HashMap<String, usize>,
    /// The row where each element starts, in the order they were drawn.
    pub rows: Vec<(NodeId, usize)>,
}

pub fn paint(doc: &BaseDocument, cols: usize) -> Painting {
    let mut painter = Painter {
        doc,
        grid: Grid::new(cols, 0, WHITE),
        markers: Vec::new(),
        links: Vec::new(),
        images: Vec::new(),
        link_nodes: HashMap::new(),
        anchors: HashMap::new(),
        anchored: HashSet::new(),
        rows: Vec::new(),
    };
    if let Some(root) = doc.try_root_element() {
        let height = f64::from(root.final_layout().size.height);
        let height = root.scrollable_overflow().y1.max(height);
        let rows = (height / CELL_H).ceil().clamp(0.0, MAX_ROWS) as usize;
        painter.grid = Grid::new(cols, rows, canvas_color(doc, root));
        painter.element(root, Point::ZERO, Rect::new(0.0, 0.0, f64::MAX, f64::MAX));
    }
    Painting {
        grid: painter.grid,
        links: painter.links,
        images: painter.images,
        anchors: painter.anchors,
        rows: painter.rows,
    }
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
    links: Vec<String>,
    images: Vec<String>,
    /// The number given to each link element.
    link_nodes: HashMap<NodeId, Id>,
    anchors: HashMap<String, usize>,
    /// Elements whose row has been recorded.
    anchored: HashSet<NodeId>,
    rows: Vec<(NodeId, usize)>,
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
        self.anchor(node, cell_row(origin.y));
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
            let inset = layout.border + layout.padding;
            let content_box = Rect::new(
                border_box.x0 + f64::from(inset.left),
                border_box.y0 + f64::from(inset.top),
                border_box.x1 - f64::from(inset.right),
                border_box.y1 - f64::from(inset.bottom),
            );
            self.image(node, content_box, clip, &style);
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

        self.anchor(node, row);
        let link = self.link_of(node);
        let mut style = self.text_style(&computed);
        let decoration = self.decoration(node_id, inline_root);
        style.underline = decoration.contains(TextDecorationLine::UNDERLINE);
        style.strike = decoration.contains(TextDecorationLine::LINE_THROUGH);

        let mut x = left;
        for (text, advance) in clusters {
            if contains(clip, x + advance / 2.0, top + CELL_H / 2.0) {
                let mut col = cell_col(x);
                for c in text.chars() {
                    self.write(col, row, c, style, link);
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
                self.write(col, row, c, style, None);
            }
            col += char_width(c) as i64;
        }
    }

    fn image(&mut self, node: &Node, content: Rect, clip: Rect, computed: &ComputedValues) {
        let Some(element) = node.element_data() else {
            return;
        };
        let data = element.image_data();
        let natural = match data {
            Some(ImageData::Raster(image)) => Size::new(image.width.into(), image.height.into()),
            Some(ImageData::Svg(svg)) => Size::new(
                svg.tree.size().width().into(),
                svg.tree.size().height().into(),
            ),
            // An image that is missing still shows where it belongs.
            _ if &*element.name.local == "img" => content.size(),
            _ => return,
        };
        if content.is_zero_area() || natural.is_zero_area() {
            return;
        }
        let whole = fit_object(computed.clone_object_fit(), content, natural);
        let shown = whole.intersect(content);
        let cells = |area: Rect| {
            (
                cell_col(area.x0)..cell_col(area.x1),
                cell_row(area.y0)..cell_row(area.y1),
            )
        };
        let (cols, rows) = cells(shown);
        let (visible_cols, visible_rows) = cells(shown.intersect(clip));
        if visible_cols.is_empty() || visible_rows.is_empty() {
            return;
        }

        let alt = attr(node, "alt").unwrap_or_default();
        let alt_style = self.text_style(computed);
        // Icons this small would only be a smudge. Their description may say it better.
        if cols.end - cols.start < 3 || rows.end - rows.start < 2 {
            if alt.chars().map(char_width).sum::<usize>() as i64 <= cols.end - cols.start {
                self.label(alt, cols.start, rows.start, clip, alt_style);
            }
        } else {
            let picture = match data {
                Some(ImageData::Raster(image)) => Some(Picture::from_raster(image)),
                Some(ImageData::Svg(svg)) => Picture::from_svg(svg, whole.width(), whole.height()),
                _ => None,
            };
            if let Some(picture) = picture {
                let scale_x = picture.width as f64 / whole.width();
                let scale_y = picture.height as f64 / whole.height();
                let source = Rect::new(
                    (shown.x0 - whole.x0) * scale_x,
                    (shown.y0 - whole.y0) * scale_y,
                    (shown.x1 - whole.x0) * scale_x,
                    (shown.y1 - whole.y0) * scale_y,
                );
                let place = Placement { cols, rows, source };
                picture.draw(&mut self.grid, &place, |col, row| {
                    visible_cols.contains(&col) && visible_rows.contains(&row)
                });
            } else {
                self.fill(shown.intersect(clip), IMAGE_COLOR);
                self.label(
                    alt,
                    cols.start,
                    rows.start,
                    shown.intersect(clip),
                    alt_style,
                );
            }
            if let Some(source) = largest_source(node) {
                let id = self.images.len() as Id;
                self.images.push(source);
                self.grid
                    .set_image(visible_cols.clone(), visible_rows.clone(), id);
            }
        }
        if let Some(link) = self.link_of(node) {
            self.grid.set_link(visible_cols, visible_rows, link);
        }
    }

    /// Records where an element starts, so that `#fragment` links can scroll to it.
    fn anchor(&mut self, node: &Node, row: i64) {
        // Table rows and inline elements are not drawn on their own. They start where the first
        // thing inside them does, so record them together with it.
        let mut current = Some(node);
        let row = usize::try_from(row).unwrap_or(0);
        while let Some(node) = current.filter(|node| self.anchored.insert(node.id)) {
            self.rows.push((node.id, row));
            for name in [attr(node, "id"), attr(node, "name")].into_iter().flatten() {
                self.anchors.entry(name.to_owned()).or_insert(row);
            }
            current = node.parent.and_then(|id| self.doc.get_node(id));
        }
    }

    /// The link that an element is in, if any.
    fn link_of(&mut self, node: &Node) -> Option<Id> {
        let mut current = Some(node);
        while let Some(node) = current {
            let is_link = node
                .element_data()
                .is_some_and(|element| &*element.name.local == "a");
            if let Some(href) = attr(node, "href").filter(|_| is_link) {
                return Some(*self.link_nodes.entry(node.id).or_insert_with(|| {
                    self.links.push(href.to_owned());
                    self.links.len() as Id - 1
                }));
            }
            current = node.parent.and_then(|id| self.doc.get_node(id));
        }
        None
    }

    fn write(&mut self, col: i64, row: i64, c: char, mut style: Style, link: Option<Id>) {
        let under = self.grid.background(col, row);
        style.bg = under;
        self.grid.put(col, row, c, style, link);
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

/// Where a whole image goes, given the box it should fit. Parts outside the box are cut off.
fn fit_object(fit: ObjectFit, content: Rect, natural: Size) -> Rect {
    let across = content.width() / natural.width;
    let down = content.height() / natural.height;
    let scale = match fit {
        ObjectFit::Fill => return content,
        ObjectFit::Contain => across.min(down),
        ObjectFit::Cover => across.max(down),
        ObjectFit::None => 1.0,
        ObjectFit::ScaleDown => across.min(down).min(1.0),
    };
    Rect::from_center_size(content.center(), natural * scale)
}

/// The address of the largest version of an image that the page offers.
fn largest_source(node: &Node) -> Option<String> {
    let mut best = (1.0, attr(node, "src").map(str::to_owned));
    // Each version is an address and then a width such as `500w` or a density such as `2x`.
    let mut words = attr(node, "srcset").unwrap_or_default().split_whitespace();
    while let Some(source) = words.next() {
        if source.ends_with(',') {
            continue; // No size means the normal one.
        }
        let size = words.next().unwrap_or_default().trim_end_matches(',');
        let size = size.trim_end_matches(['w', 'x']).parse().unwrap_or(1.0);
        if size > best.0 || best.1.is_none() {
            best = (size, Some(source.to_owned()));
        }
    }
    best.1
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
