//! Writes the names of links, buttons and small pictures that take up space but show nothing here.

use std::ops::Range;

use blitz_dom::{CopyStyleGetters, Node, NodeData, NodeId};
use kurbo::Rect;
use rustc_hash::FxHashSet;
use style::properties::ComputedValues;

use super::backdrops::{has_mask, has_picture, letter_color};
use super::{Area, Painter, SHORTEST_NAME, cell_col, cell_row, place_of, srgb};
use crate::cell_font::{CELL_H, CELL_W, char_width};
use crate::colors::{readable, stay_apart};
use crate::dom::{attr, shown_around, shown_inside};
use crate::grid::mix;
use crate::icons;
use crate::layer::pixels;
use crate::screen::width;

/// The most rows that the name of an icon can have.
const MOST_ROWS: usize = 3;

/// Something that shows nothing, but has a name.
struct Blank<'a> {
    node: &'a Node,
    name: String,
    /// All of it, as far as it can be seen.
    area: Area,
    /// The one in the middle.
    row: usize,
    opacity: f32,
}

impl<'a> Painter<'a> {
    /// Whether this shows a picture instead of the text that is in it. Such texts have no size or color, or
    /// start far away from their box.
    pub(super) fn stands_for_text(&self, node: &Node, style: &ComputedValues) -> bool {
        let width = f64::from(node.unrounded_layout().size.width);
        let indent = pixels(&style.get_inherited_text().text_indent.length, width);
        let is_hidden = style.get_font().font_size.used_size().px() == 0.0
            || letter_color(style)[3] == 0.0
            || indent.abs() >= width.max(CELL_W);
        if !is_hidden {
            return false;
        }
        let has_picture = has_picture(style)
            || has_mask(style)
            || node.before().or_else(|| node.after()).is_some();
        let is_text = |node: &Node| matches!(&node.data, NodeData::Text(text) if !text.content.trim().is_empty());
        has_picture && shown_inside(self.doc, node.id).any(is_text)
    }

    /// Names are mostly in the middle of their icon. They can use the empty cells beside it, but never cover
    /// anything.
    pub(super) fn name_icons(&mut self) {
        let icons = self.blank_icons();
        for icon in &icons {
            self.clear_emblems(place_of(&icon.area));
        }
        for (index, icon) in icons.iter().enumerate() {
            let Blank {
                node, name, row, ..
            } = icon;
            let row = *row;
            let mut cols = icon.area.cols.clone();
            let is_free = |col: usize, beside: usize| {
                let mut others = icons.iter().enumerate();
                self.grid.is_free(col, row, beside)
                    && !others.any(|(other, icon)| {
                        other != index && icon.row == row && icon.area.cols.contains(&col)
                    })
            };
            // Each step checks one more cell, so that a space stays between the name and the rest.
            let widen = |cols: &mut Range<usize>| {
                while cols.len() < width(name)
                    && is_free(cols.end, cols.end - 1)
                    && (cols.end + 1 == self.grid.cols || is_free(cols.end + 1, cols.end))
                {
                    cols.end += 1;
                }
            };
            widen(&mut cols);
            if cols.start > 0 && self.grid.has_text(cols.start as i64 - 1, row as i64) {
                // The icon is right behind a text.
                let mut later = cols.start + 1..cols.end;
                widen(&mut later);
                if later.len() >= width(name).min(SHORTEST_NAME) {
                    cols = later;
                }
            }
            while cols.len() < width(name)
                && cols.start > 0
                && is_free(cols.start - 1, cols.start)
                && (cols.start == 1 || is_free(cols.start - 2, cols.start - 1))
            {
                cols.start -= 1;
            }
            let mut lines = vec![icons::shorten(name, cols.len())];
            if width(name) > cols.len()
                && let Some((more, room)) = self.name_in_rows(name, &icon.area)
            {
                (lines, cols) = (more, room);
            }
            if width(&lines[0]) == 1 {
                cols = icon.area.cols.clone();
            }
            let Some(computed) = node.primary_styles() else {
                continue;
            };
            let mut style = self.text_style(&computed);
            let color = srgb(&computed.clone_color());
            let action = self.own_action(node);
            self.start_piece(Some(node.id));
            let rows = &icon.area.rows;
            let first = match lines.len() {
                1 => row,
                count => rows.start + (rows.len() - count) / 2,
            };
            for (row, line) in (first..).zip(lines) {
                let mut col = cols.start + (cols.len() - width(&line).min(cols.len())) / 2;
                for c in line.chars() {
                    // Pages also hide the text of an icon by its color.
                    let under = self.grid.background(col as i64, row as i64);
                    let full = readable(color, under);
                    style.fg = stay_apart([full, under], [mix(full, under, icon.opacity), under]);
                    self.write(col as i64, row as i64, c, style, action);
                    col += char_width(c);
                }
            }
        }
    }

    /// A name in several rows, and the columns for it, if all of it has room in an area.
    fn name_in_rows(&self, name: &str, area: &Area) -> Option<(Vec<String>, Range<usize>)> {
        let mut cols = area.cols.clone();
        let is_behind_text = |row| self.grid.has_text(cols.start as i64 - 1, row as i64);
        if area.rows.clone().any(is_behind_text) {
            cols.start += 1;
        }
        let mut lines: Vec<String> = Vec::new();
        for word in name.split(' ') {
            match lines.last_mut() {
                Some(line) if width(line) + 1 + width(word) <= cols.len() => {
                    line.push(' ');
                    line.push_str(word);
                }
                _ if width(word) <= cols.len() => lines.push(word.to_owned()),
                _ => return None,
            }
        }
        // Another name can be there by now.
        let has_room = lines.len() <= area.rows.len().min(MOST_ROWS)
            && self.grid.is_blank(area.cols.clone(), area.rows.clone());
        has_room.then_some((lines, cols))
    }

    /// Everything that needs its name. This leaves out what lies over something else, and links that the page
    /// also shows in another way.
    fn blank_icons(&self) -> Vec<Blank<'a>> {
        let href = |id: NodeId| attr(self.doc.get_node(id)?, "href");
        let shown_links: FxHashSet<_> = self.shown.iter().filter_map(|id| href(*id)).collect();
        let everywhere = Rect::new(0.0, 0.0, f64::MAX, f64::MAX);
        let is_blank = |area: &Area| {
            let overlaps = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
            let is_field = self.fields.iter().any(|field| {
                overlaps(&field.area.cols, &area.cols) && overlaps(&field.area.rows, &area.rows)
            });
            !is_field && self.grid.is_blank(area.cols.clone(), area.rows.clone())
        };

        let mut icons: Vec<(NodeId, Area, usize, f32)> = Vec::new();
        let mut filled = self.shown.clone();
        for (id, place, opacity) in &self.boxes {
            let (left, top) = (cell_col(place.x0), cell_row(place.y0));
            let cols = left..cell_col(place.x1).max(left + 1);
            let rows = top..cell_row(place.y1).max(top + 1);
            let area = self.visible_cells(cols.clone(), rows, everywhere);
            let area = area.filter(|area| !filled.contains(id) && is_blank(area));
            let Some(area) = area else {
                filled.insert(*id);
                continue;
            };
            let middle = cell_row(place.center().y - CELL_H / 2.0);
            // The first box is the outermost one.
            if !icons.iter().any(|(other, ..)| other == id)
                && let Some(middle) = self.visible_cells(cols, middle..middle + 1, everywhere)
            {
                icons.push((*id, area, middle.rows.start, *opacity));
            }
        }
        let mut icons: Vec<_> = icons
            .into_iter()
            .filter(|(id, ..)| !filled.contains(id))
            .filter(|(id, ..)| href(*id).is_none_or(|href| !shown_links.contains(href)))
            .filter_map(|(id, area, row, opacity)| {
                let node = self.doc.get_node(id)?;
                let name = icons::name(self.doc, node)?;
                Some(Blank {
                    node,
                    name,
                    area,
                    row,
                    opacity,
                })
            })
            .collect();
        // Pages often listen for clicks on something around several links, which does not need all their names.
        let around = icons
            .iter()
            .flat_map(|icon| shown_around(self.doc, icon.node.id));
        let around: FxHashSet<_> = around.map(|node| node.id).collect();
        icons.retain(|icon| !around.contains(&icon.node.id));
        icons
    }
}
