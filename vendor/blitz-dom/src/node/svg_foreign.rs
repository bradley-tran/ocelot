//! The texts of HTML in the `<foreignObject>` of an `<svg>`. Many diagrams have their labels there.
//!
//! usvg leaves them out, so they are written as `<text>`, one for each line.

use std::fmt::Write;

use html_escape::encode_text_to_string;
use markup5ever::LocalName;
use style::color::ColorSpace;
use style::values::specified::box_::{DisplayInside, DisplayOutside};
use style::values::specified::text::TextAlignKeyword;
use stylo_taffy::CopyStyleGetters;

use super::{Node, NodeData};

/// The size of a line and a letter, in the coordinates of the `<svg>`
const LINE: f32 = 16.0;
const LETTER: f32 = 8.0;

impl Node {
    /// The lines of text in this element, without those that only come from a lack of room.
    pub fn svg_text_lines(&self) -> Vec<String> {
        let mut lines = vec![String::new()];
        self.collect_text_lines(&mut lines);
        for line in &mut lines {
            line.truncate(line.trim_end().len());
        }
        lines.retain(|line| !line.is_empty());
        lines
    }

    fn collect_text_lines(&self, lines: &mut Vec<String>) {
        for child in self.children.iter().map(|id| &self.tree()[*id]) {
            match &child.data {
                NodeData::Text(text) => {
                    for c in text.content.as_str().chars() {
                        let line = lines.last_mut().unwrap();
                        if !c.is_whitespace() {
                            line.push(c);
                        } else if !line.is_empty() && !line.ends_with(' ') {
                            line.push(' ');
                        }
                    }
                }
                NodeData::Element(element) => {
                    let Some(display) = child.primary_styles().map(|style| style.clone_display())
                    else {
                        continue;
                    };
                    let is_line = display.outside() == DisplayOutside::Block
                        || display.inside() == DisplayInside::TableRow;
                    match &*element.name.local {
                        _ if display.is_none() => {}
                        "br" => lines.push(String::new()),
                        "svg" | "script" | "style" => {}
                        _ if is_line => {
                            lines.push(String::new());
                            child.collect_text_lines(lines);
                            lines.push(String::new());
                        }
                        _ => child.collect_text_lines(lines),
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether a picture has something else to show instead of this `<foreignObject>`, for programs
    /// that do not know HTML.
    pub(super) fn has_replacement(&self) -> bool {
        let Some(parent) = self.parent.map(|id| &self.tree()[id]) else {
            return false;
        };
        let has_condition = self.element_data().is_some_and(|element| {
            let mut attributes = element.attrs().iter();
            attributes.any(|attr| attr.name.local.starts_with("required"))
        });
        let later = parent.children.iter().skip_while(|id| **id != self.id);
        has_condition
            && parent.data.is_element_with_tag_name(&LocalName::from("switch"))
            && later.skip(1).any(|id| self.tree()[*id].is_element())
    }

    /// Writes what is in a `<foreignObject>` in a way that usvg knows.
    pub(super) fn write_foreign_texts(&self, writer: &mut String) {
        let number = |name: &str| {
            let attributes = self.element_data().map(|element| element.attrs().iter());
            let attribute = attributes?.find(|attr| &*attr.name.local == name)?;
            attribute.value.trim_end_matches("px").parse::<f32>().ok()
        };
        let [x, y, width, height] =
            ["x", "y", "width", "height"].map(|name| number(name).unwrap_or_default());
        let room = (width / LETTER).ceil() as usize;
        let lines: Vec<_> = self
            .svg_text_lines()
            .iter()
            .flat_map(|line| wrap(line, room))
            .collect();
        let Some(style) = self.first_text_parent().and_then(Node::primary_styles) else {
            return;
        };
        let (anchor, x) = match style.clone_text_align() {
            TextAlignKeyword::Center | TextAlignKeyword::MozCenter => ("middle", x + width / 2.0),
            TextAlignKeyword::Right | TextAlignKeyword::End | TextAlignKeyword::MozRight => {
                ("end", x + width)
            }
            _ => ("start", x),
        };
        // A few lines are mostly in the middle.
        let free = height - lines.len() as f32 * LINE;
        let top = if free.abs() < LINE { y + free / 2.0 } else { y };
        let [r, g, b, alpha] = *style
            .clone_color()
            .to_color_space(ColorSpace::Srgb)
            .raw_components();
        let [r, g, b] = [r, g, b].map(|part| (part.clamp(0.0, 1.0) * 255.0).round());
        let weight = style.get_font().font_weight.value();
        for (index, line) in lines.iter().enumerate() {
            let base = top + (index as f32 + 0.85) * LINE;
            let _ = write!(
                writer,
                "<text x=\"{x}\" y=\"{base}\" text-anchor=\"{anchor}\" font-size=\"{LINE}\" \
                 font-weight=\"{weight}\" fill=\"rgba({r},{g},{b},{alpha})\" stroke=\"none\">"
            );
            encode_text_to_string(line, writer);
            writer.push_str("</text>");
        }
    }

    /// The element that the first text is in.
    fn first_text_parent(&self) -> Option<&Node> {
        let mut children = self.children.iter().map(|id| &self.tree()[*id]);
        children.find_map(|child| match &child.data {
            NodeData::Text(text) if !text.content.trim().is_empty() => Some(self),
            NodeData::Element(_) => child.first_text_parent(),
            _ => None,
        })
    }
}

/// Splits a line that has more letters than there is room for.
fn wrap(line: &str, room: usize) -> Vec<String> {
    if room < 4 || line.chars().count() <= room {
        return vec![line.to_owned()];
    }
    let mut lines = vec![String::new()];
    for word in line.split(' ') {
        let last = lines.last_mut().unwrap();
        if last.is_empty() {
            last.push_str(word);
        } else if last.chars().count() + 1 + word.chars().count() <= room {
            last.push(' ');
            last.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}
