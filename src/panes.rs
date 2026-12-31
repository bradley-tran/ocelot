//! The areas of a page that scroll by themselves, such as a list beside the text.
//!
//! All that is in such an area is drawn once, in rows below those of the page. The page has a hole in its place.
//! What the user sees is put together from both, so that nothing has to be drawn again when they scroll. An area can
//! have others in it, which have their rows further down.
//!
//! Places in the drawing are therefore not always places on the page. `Painting::whole` has the first ones, and
//! `Painting::grid` the others.

use std::collections::HashMap;
use std::ops::Range;

use blitz_dom::NodeId;
use serde::{Deserialize, Serialize};

use crate::grid::{Grid, Id};
use crate::media::Media;
use crate::page::frames::FrameId;
use crate::paint::{Area, Field, Opening, Painting, Start};
use crate::prints::{Print, Tile};
use crate::wash::Washes;

/// How many areas of a page can scroll by themselves.
pub const MOST_PANES: usize = 100;

/// An area that scrolls by itself.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Pane {
    #[serde(with = "crate::dom::id")]
    pub node: NodeId,
    /// Which one of the others it is in. That comes before it.
    pub outer: Option<usize>,
    /// The hole that it is seen through.
    pub area: Area,
    /// The row where it starts, which can be above the hole.
    pub top: i64,
    /// Where all that is in it has been drawn.
    pub rows: Range<usize>,
    /// How many rows of that it has room for.
    pub height: usize,
    /// The first one of these, counted from the start of the others.
    pub scroll: usize,
    /// Whether it takes up most of the window, so that it is what the page is about.
    pub is_main: bool,
    /// What the page calls it. Empty if it does not say.
    pub name: String,
    /// Whether a script has scrolled it since the last drawing.
    pub is_moved: bool,
}

impl Pane {
    /// How far it can scroll.
    pub fn last(&self) -> usize {
        self.rows.len().saturating_sub(self.height)
    }

    /// The row that is seen in a row of the hole.
    fn source(&self, row: usize) -> Option<usize> {
        let place = self.rows.start as i64 + self.scroll as i64 + row as i64 - self.top;
        let place = usize::try_from(place).ok()?;
        self.rows.contains(&place).then_some(place)
    }

    /// Whether it can be one of those of a page. `before` are the ones before it.
    fn is_valid(&self, page: usize, whole: &Grid, before: &[Self]) -> bool {
        let around = match self.outer {
            Some(outer) => before.get(outer).map(|outer| &outer.rows),
            None => Some(&(0..page)),
        };
        let start = before.last().map_or(page, |last| last.rows.end);
        let Area { cols, rows } = &self.area;
        let is_in = |place: &Range<usize>| {
            rows.start >= place.start && rows.end <= place.end && rows.start < rows.end
        };
        around.is_some_and(is_in)
            && cols.start < cols.end
            && cols.end <= whole.cols
            && self.rows.start >= start
            && self.rows.start <= self.rows.end
            && self.rows.end <= whole.height()
            && self.scroll <= self.last()
            && self.top.unsigned_abs() <= u64::from(u32::MAX)
    }
}

/// Everything in its place in the drawing, see [`Painting::whole`].
pub struct Laid {
    grid: Grid,
    fields: Vec<Field>,
    media: Vec<Media>,
    prints: Vec<Print>,
    openings: Vec<Opening>,
    /// The areas that the pictures of the terminal are in.
    of_prints: Vec<Option<usize>>,
    /// Where all that is in each area is on the page.
    windows: Vec<Window>,
}

/// Where an area is on the page.
#[derive(Clone)]
struct Window {
    /// How much further down everything in it is than in the drawing.
    shift: i64,
    /// What can be seen of it.
    area: Area,
}

impl Window {
    /// Where something in the area can be seen.
    fn show(&self, place: &Area) -> Area {
        place.seen_through((0, self.shift), &self.area)
    }
}

impl Painting {
    /// How many rows the page has.
    pub fn height(&self) -> usize {
        self.page_rows.unwrap_or(self.grid.height())
    }

    /// Where the elements of the page start that are not in its areas.
    pub fn own_rows(&self) -> impl Iterator<Item = &Start> + Clone {
        let height = self.height();
        let rows = self.rows.iter();
        rows.filter(move |start| start.row <= height)
    }

    /// The page with all that is in its areas, whether that can be seen or not.
    pub fn whole(&self) -> &Grid {
        self.laid.as_ref().map_or(&self.grid, |laid| &laid.grid)
    }

    /// Whether the areas are where they can be. The process of a page can say anything.
    pub fn has_valid_panes(&self) -> bool {
        let page = self.height();
        let mut panes = self.panes.iter().enumerate();
        self.panes.len() <= MOST_PANES
            && page <= self.grid.height()
            && self.panes.is_empty() == self.page_rows.is_none()
            && self.grid.has_holes(self.panes.len())
            && panes.all(|(index, pane)| pane.is_valid(page, &self.grid, &self.panes[..index]))
    }

    /// All text fields and menus, with the frame that they are in and their place in the drawing.
    pub fn whole_fields(&self) -> impl Iterator<Item = (FrameId, &Area)> {
        let fields = self.laid.as_ref().map_or(&self.fields, |laid| &laid.fields);
        let owners = self.all_fields().map(|(frame, _)| frame);
        owners.zip(fields.iter().map(|field| &field.area))
    }

    /// All frames with their places in the drawing.
    pub fn whole_openings(&self) -> &[Opening] {
        let laid = self.laid.as_ref();
        laid.map_or(&self.openings, |laid| &laid.openings)
    }

    /// What lies over a tile of a picture, whether that can be seen or not. Otherwise the terminal would need the
    /// picture again with every step.
    pub fn washes(&self, id: Id, tile: &Tile) -> Option<Washes> {
        let print = self.drawn_print(id)?;
        Some(self.whole().washes(id, print, tile))
    }

    /// Whether nothing lies over a picture of the terminal in the drawing.
    pub fn is_bare(&self, id: Id) -> bool {
        let print = self.drawn_print(id);
        print.is_some_and(|print| self.whole().is_bare(id, print))
    }

    /// A picture of the terminal with its place in the drawing.
    fn drawn_print(&self, id: Id) -> Option<&Print> {
        let prints = self.laid.as_ref().map_or(&self.prints, |laid| &laid.prints);
        prints.get(id as usize)
    }

    /// The area that the page is about, if it has one that can scroll.
    pub fn main_pane(&self) -> Option<usize> {
        let mut panes = self.panes.iter();
        panes.position(|pane| pane.is_main && pane.last() > 0)
    }

    /// How far that has scrolled.
    pub fn main_scroll(&self) -> usize {
        self.main_pane().map_or(0, |main| self.panes[main].scroll)
    }

    /// Which area something in the drawing is in.
    pub fn pane_of(&self, row: usize) -> Option<usize> {
        pane_of(&self.panes, row)
    }

    /// Puts the page together, with its areas where they are scrolled to.
    pub fn arrange(&mut self) {
        if self.panes.is_empty() {
            return;
        }
        if self.laid.is_none() {
            let page = self.grid.without_rows(self.height());
            let laid = Laid {
                grid: std::mem::replace(&mut self.grid, page),
                fields: std::mem::take(&mut self.fields),
                media: std::mem::take(&mut self.media),
                prints: std::mem::take(&mut self.prints),
                openings: std::mem::take(&mut self.openings),
                of_prints: Vec::new(),
                windows: Vec::new(),
            };
            self.laid = Some(Box::new(laid));
        }
        let Some(mut laid) = self.laid.take() else {
            return;
        };
        let prints = laid.grid.rows_of_prints(laid.prints.len());
        let of_print = |row: Option<usize>| self.pane_of(row?);
        laid.of_prints = prints.into_iter().map(of_print).collect();
        self.fields.clone_from(&laid.fields);
        self.media.clone_from(&laid.media);
        self.prints.clone_from(&laid.prints);
        self.openings.clone_from(&laid.openings);
        self.laid = Some(laid);
        self.show_rows(0..self.height());
    }

    /// Undoes [`Painting::arrange`].
    pub fn take_apart(&mut self) {
        self.swap_whole();
        self.laid = None;
    }

    /// Scrolls an area. Tells whether that has changed anything.
    pub fn scroll_pane(&mut self, pane: usize, scroll: usize) -> bool {
        let Some(it) = self.panes.get_mut(pane) else {
            return false;
        };
        let scroll = scroll.min(it.last());
        if std::mem::replace(&mut it.scroll, scroll) == scroll || self.laid.is_none() {
            return false;
        }
        let rows = self.window(pane).map(|area| area.rows.clone());
        self.show_rows(rows.unwrap_or(0..0));
        true
    }

    /// What can be seen of an area on the page. It is empty if that is nothing.
    pub fn window(&self, pane: usize) -> Option<&Area> {
        let laid = self.laid.as_ref()?;
        laid.windows.get(pane).map(|window| &window.area)
    }

    /// Brings some rows of the page up to date, and all places.
    fn show_rows(&mut self, rows: Range<usize>) {
        let Some(mut laid) = self.laid.take() else {
            return;
        };
        let mut windows: Vec<Window> = Vec::with_capacity(self.panes.len());
        for pane in &self.panes {
            let outer = pane.outer.and_then(|outer| windows.get(outer));
            let area = outer.map_or(pane.area.clone(), |outer| outer.show(&pane.area));
            let shift = outer.map_or(0, |outer| outer.shift);
            let start = (pane.rows.start + pane.scroll) as i64;
            windows.push(Window {
                shift: shift + pane.top - start,
                area,
            });
        }
        laid.windows = windows;
        let panes = &self.panes;
        let source = |pane: usize, row: usize| panes.get(pane)?.source(row);
        self.grid.assemble(&laid.grid, rows, &source);

        let window = |pane: Option<usize>| laid.windows.get(pane?);
        let show = |area: &Area| {
            let window = window(pane_of(panes, area.rows.start)).filter(|_| !area.is_empty());
            window.map_or(area.clone(), |window| window.show(area))
        };
        for (index, field) in laid.fields.iter().enumerate() {
            self.fields[index].area = show(&field.area);
        }
        for (index, media) in laid.media.iter().enumerate() {
            let area = media.area.as_ref().map(show);
            self.media[index].area = area.filter(|area| !area.is_empty());
        }
        for (index, print) in laid.prints.iter().enumerate() {
            let shift = window(laid.of_prints[index]).map_or(0, |window| window.shift);
            self.prints[index].corner.1 = print.corner.1 + shift;
        }
        for (index, opening) in laid.openings.iter().enumerate() {
            let window = window(pane_of(panes, opening.area.rows.start));
            let shift = window.map_or(0, |window| window.shift);
            self.openings[index].area = show(&opening.area);
            self.openings[index].corner.1 = opening.corner.1 + shift;
        }
        self.laid = Some(laid);
    }

    /// Changes the drawing itself instead of what can be seen of it. The page has to be put together afterwards.
    pub(crate) fn change_whole(&mut self, change: impl FnOnce(&mut Self)) {
        self.swap_whole();
        change(self);
        self.swap_whole();
    }

    fn swap_whole(&mut self) {
        if let Some(laid) = &mut self.laid {
            std::mem::swap(&mut self.grid, &mut laid.grid);
            std::mem::swap(&mut self.fields, &mut laid.fields);
            std::mem::swap(&mut self.media, &mut laid.media);
            std::mem::swap(&mut self.prints, &mut laid.prints);
            std::mem::swap(&mut self.openings, &mut laid.openings);
        }
    }

    /// Where some cells of the drawing can be seen on the page.
    pub fn seen(&self, row: usize, cols: Range<usize>) -> Option<(usize, Range<usize>)> {
        let Some(pane) = self.pane_of(row) else {
            return Some((row, cols));
        };
        let window = self.laid.as_ref()?.windows.get(pane)?;
        let area = window.show(&Area {
            cols,
            rows: row..row + 1,
        });
        (!area.is_empty()).then_some((area.rows.start, area.cols))
    }

    /// Whether some of a row of the drawing can be seen in some rows of the page.
    pub fn sees(&self, row: usize, rows: &Range<usize>) -> bool {
        let seen = self.seen(row, 0..self.grid.cols);
        seen.is_some_and(|(row, _)| rows.contains(&row))
    }

    /// The row of the page where something in the drawing is, even if it is out of sight in its area.
    pub fn place_of(&self, row: usize) -> i64 {
        let window = self.pane_of(row).and_then(|pane| {
            let laid = self.laid.as_ref()?;
            laid.windows.get(pane)
        });
        row as i64 + window.map_or(0, |window| window.shift)
    }

    /// The first row of an area that can be seen on the page, or of the page itself. Takes the one at the top of the
    /// screen.
    pub fn first_seen(&self, pane: Option<usize>, top: usize) -> usize {
        let window = pane.and_then(|pane| self.window(pane));
        window.map_or(top, |area| area.rows.start.max(top))
    }

    /// Whether something in the drawing comes after what is at the top of the screen, or of its area.
    pub fn is_ahead(&self, row: usize, top: usize) -> bool {
        let pane = self.pane_of(row);
        let start = pane.map_or(0, |pane| self.panes[pane].top);
        self.place_of(row) >= start.max(top as i64)
    }

    /// What is seen in a cell of the page, as a row of the drawing. The column is the same.
    pub fn source(&self, row: usize, col: usize) -> usize {
        let mut place = row;
        let whole = self.whole();
        for (index, pane) in self.panes.iter().enumerate() {
            if whole.hole_at(place, col) == Some(index)
                && let Some(row) = pane.source(place)
            {
                place = row;
            }
        }
        place
    }

    /// The areas that a cell of the page is in, from the innermost one.
    pub fn panes_at(&self, row: usize, col: usize) -> impl Iterator<Item = usize> + '_ {
        let pane = self.pane_of(self.source(row, col));
        std::iter::successors(pane, |pane| self.panes[*pane].outer)
    }

    /// Scrolls the areas that something in the drawing is in until it can be seen, but not further than that takes.
    /// Gives its row on the page.
    pub fn reveal(&mut self, rows: Range<usize>) -> usize {
        let mut place = rows;
        while let Some(index) = self.pane_of(place.start) {
            let pane = &self.panes[index];
            let start = place.start - pane.rows.start;
            // One row more above and below is easier to read.
            let first = (start + place.len() + 1).saturating_sub(pane.height);
            let last = start.saturating_sub(1).max(first.min(start));
            let scroll = pane.scroll.clamp(first.min(last), last);
            self.scroll_pane(index, scroll);
            let pane = &self.panes[index];
            let top = pane.top + start as i64 - pane.scroll as i64;
            let top = usize::try_from(top).unwrap_or(0);
            place = top..top + place.len();
            if pane.outer.is_none() {
                break;
            }
        }
        place.start.min(self.height())
    }

    /// Scrolls the areas that a row of the drawing is in until it is at their top, as far as they can. Gives its row
    /// on the page.
    pub fn show_at_top(&mut self, row: usize) -> usize {
        let mut place = row;
        while let Some(index) = self.pane_of(place) {
            let pane = &self.panes[index];
            let start = place - pane.rows.start;
            self.scroll_pane(index, start);
            let pane = &self.panes[index];
            let top = pane.top + start as i64 - pane.scroll as i64;
            place = usize::try_from(top).unwrap_or(0);
            if pane.outer.is_none() {
                break;
            }
        }
        place.min(self.height())
    }

    /// Scrolls the areas to where they are in another drawing of the same page. `is_kept` tells for which of them
    /// that counts more than what this drawing says.
    pub fn scroll_like(&mut self, other: &Self, is_kept: impl Fn(&Pane) -> bool) {
        for index in 0..self.panes.len() {
            let pane = &self.panes[index];
            let old = other.panes.iter().find(|old| old.node == pane.node);
            let Some(old) = old.filter(|_| is_kept(pane)) else {
                continue;
            };
            let mut scroll = old.scroll;
            if scroll > 0 && self.grid.cols != other.grid.cols {
                // Text has wrapped differently.
                let row = follow(
                    (other, &old.rows),
                    (self, &pane.rows),
                    old.rows.start + scroll,
                    false,
                );
                scroll = row.saturating_sub(pane.rows.start);
            }
            let pane = &mut self.panes[index];
            pane.scroll = scroll.min(pane.last());
        }
    }

    /// Finds the row of a new drawing of the page that shows what is in the given row of the page now, and scrolls
    /// the areas there. Takes whether one of them has only the article of the page.
    pub fn follow(&self, row: usize, new: &mut Self, has_other_extent: bool) -> usize {
        if !has_other_extent {
            let (all, now) = (0..self.height(), 0..new.height());
            let is_as_wide = self.grid.cols == new.grid.cols;
            return follow((self, &all), (new, &now), row, is_as_wide);
        }
        // An article is not in any area while it is shown by itself.
        let main = self.main_pane().map(|main| &self.panes[main]);
        let first = main.map_or(row, |main| main.rows.start + main.scroll);
        let (all, now) = (0..self.whole().height(), 0..new.whole().height());
        let row = follow((self, &all), (new, &now), first, false);
        new.show_at_top(row)
    }
}

/// Finds the row of a new drawing that shows what is in a row of an old one. Takes which rows of both have the same
/// part of the page, and whether its texts are as wide in both.
fn follow(
    (old, old_rows): (&Painting, &Range<usize>),
    (new, new_rows): (&Painting, &Range<usize>),
    row: usize,
    is_as_wide: bool,
) -> usize {
    let is_in =
        |rows: &Range<usize>, start: &Start| rows.start <= start.row && start.row <= rows.end;
    let starts = new.rows.iter().filter(|start| is_in(new_rows, start));
    let starts: HashMap<NodeId, &Start> = starts.map(|start| (start.node, start)).collect();
    // Boxes that open and close can go far, but what is behind them stays.
    let moved = old.rows.iter().filter_map(|start| {
        let new = starts.get(&start.node).filter(|_| is_in(old_rows, start))?;
        (start.is_lifted == new.is_lifted).then_some((start.row, new.row))
    });
    // The last element that starts at this row or above it.
    let (before, now) = moved
        .clone()
        .filter(|(old, _)| *old <= row)
        .max_by_key(|(old, _)| *old)
        .unwrap_or((old_rows.start, new_rows.start));
    let inside = row.saturating_sub(before);
    if is_as_wide {
        return now + inside;
    }
    // Text has wrapped differently, so go equally far towards the next element.
    let next = moved
        .filter(|(old, _)| *old > row)
        .min_by_key(|(old, _)| *old)
        .unwrap_or((old_rows.end, new_rows.end));
    let length = next.0.saturating_sub(before).max(1);
    now + inside * next.1.saturating_sub(now) / length
}

/// Which of some areas a row of the drawing is in.
fn pane_of(panes: &[Pane], row: usize) -> Option<usize> {
    let next = panes.partition_point(|pane| pane.rows.start <= row);
    let last = next.checked_sub(1)?;
    (row < panes[last].rows.end).then_some(last)
}
