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

use crate::grid::holes::Places;
use crate::grid::{Grid, Id};
use crate::media::Media;
use crate::page::frames::FrameId;
use crate::paint::{Area, Field, Opening, Painting, Start};
use crate::pins::{self, MOST_PINS, Pin, View};
use crate::prints::{Print, Tile};
use crate::sliders::Slider;
use crate::wash::Washes;

/// How many areas of a page can scroll by themselves.
pub const MOST_PANES: usize = 100;

/// An area that scrolls by itself, or a box that stays in sight while others do, see `pins.rs`.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Pane {
    #[serde(with = "crate::dom::id")]
    pub node: NodeId,
    /// Which one of the others it is in. That comes before it.
    pub outer: Option<usize>,
    /// The hole that it is seen through. For a box that stays in sight, that is its place on the page.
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
    /// How it stays in sight, if it does.
    pub pin: Option<Pin>,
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
            && self.pin.is_none_or(|pin| {
                let height = pin.above.checked_add(rows.len());
                height.is_some_and(|height| height <= self.rows.len())
                    && pin.inset <= u32::MAX as usize
                    && self.top + pin.above as i64 == rows.start as i64
                    && self.scroll == 0
            })
    }
}

/// Everything in its place in the drawing, see [`Painting::whole`].
pub struct Laid {
    grid: Grid,
    fields: Vec<Field>,
    media: Vec<Media>,
    prints: Vec<Print>,
    openings: Vec<Opening>,
    sliders: Vec<Slider>,
    /// The areas that the pictures of the terminal are in.
    of_prints: Vec<Option<usize>>,
    /// Where all that is in each area is on the page.
    windows: Vec<Window>,
    /// How much further down each box is that stays in sight.
    shifts: Vec<usize>,
}

/// Everything that is in front of something else, or seen through a hole.
struct Stack<'a> {
    panes: &'a [Pane],
    shifts: &'a [usize],
}

impl Places for Stack<'_> {
    fn source(&self, area: usize, row: usize) -> Option<usize> {
        let pane = self.panes.get(area).filter(|pane| pane.pin.is_none())?;
        pane.source(row)
    }

    fn over(&self, outer: Option<usize>, row: usize) -> Vec<(usize, usize)> {
        let panes = self.panes.iter().zip(self.shifts).enumerate().rev();
        let panes = panes.filter(|(_, (pane, _))| pane.pin.is_some() && pane.outer == outer);
        let boxes = panes.filter_map(|(index, (pane, shift))| {
            let inside = row as i64 - pane.top - *shift as i64;
            let inside = usize::try_from(inside).ok()?;
            (inside < pane.rows.len()).then_some((index, pane.rows.start + inside))
        });
        boxes.collect()
    }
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
        self.panes.len() <= MOST_PANES + MOST_PINS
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

    /// All videos and sounds, with the frame that they are in and their place in the drawing.
    pub fn whole_media(&self) -> impl Iterator<Item = (FrameId, &Media)> {
        let media = self.laid.as_ref().map_or(&self.media, |laid| &laid.media);
        let owners = self.all_media().map(|(frame, _)| frame);
        owners.zip(media)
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
        self.arrange_rows(0..self.height());
    }

    /// The same if only these rows of the page can be different from the last time.
    pub(crate) fn arrange_rows(&mut self, rows: Range<usize>) {
        if self.panes.is_empty() {
            return;
        }
        let mut rows = rows;
        if self.laid.is_none() {
            rows = 0..self.height();
            let page = self.grid.without_rows(self.height());
            let laid = Laid {
                grid: std::mem::replace(&mut self.grid, page),
                fields: std::mem::take(&mut self.fields),
                media: std::mem::take(&mut self.media),
                prints: std::mem::take(&mut self.prints),
                openings: std::mem::take(&mut self.openings),
                sliders: std::mem::take(&mut self.sliders),
                of_prints: Vec::new(),
                windows: Vec::new(),
                shifts: Vec::new(),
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
        self.sliders.clone_from(&laid.sliders);
        self.laid = Some(laid);
        self.show_rows(rows);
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

    /// Notes what the user sees of the page, and puts the boxes that stay in sight there.
    pub fn look_at(&mut self, top: usize, rows: usize) {
        let view = View {
            top,
            rows,
            ..self.view
        };
        self.change_view(view);
    }

    /// Lets headers take room or not, depending on which way the user scrolls.
    pub fn show_headers(&mut self, is_shown: bool) {
        let view = View {
            shows_headers: is_shown,
            ..self.view
        };
        self.change_view(view);
    }

    fn change_view(&mut self, view: View) {
        if std::mem::replace(&mut self.view, view) == view {
            return;
        }
        let shifts = self.shifts();
        let is_new = |laid: &Laid| laid.shifts != shifts;
        if self.laid.as_deref().is_some_and(is_new) {
            self.show_rows(0..0);
        }
    }

    pub(crate) fn shifts(&self) -> Vec<usize> {
        pins::shifts(&self.panes, (self.height(), self.grid.cols), self.view)
    }

    /// How many rows at the top of the screen show headers and names of columns instead of what is there.
    pub fn hidden_rows(&self) -> usize {
        self.hidden_at(None, self.view.top, self.view.shows_headers)
    }

    /// The same for the page or an area, if it was scrolled like this.
    pub fn hidden_at(&self, pane: Option<usize>, scroll: usize, shows_headers: bool) -> usize {
        let view = View {
            shows_headers,
            ..self.view
        };
        let page = (self.height(), self.grid.cols);
        pins::hidden_rows(&self.panes, pane, page, view, scroll)
    }

    /// The closest row above the given one of the page or an area which can be at its top without something else
    /// hiding the given one.
    pub fn clear_top(&self, pane: Option<usize>, row: usize) -> usize {
        let is_clear = |top: &usize| self.hidden_at(pane, *top, false) <= row - top;
        let mut tops = (0..=row).rev().take(self.view.rows.max(1));
        tops.find(is_clear).unwrap_or(row)
    }

    /// Whether something in the drawing stays in sight now where the page would no longer show it.
    pub fn is_stuck(&self, row: usize) -> bool {
        let shifts = self.laid.as_ref().map(|laid| &laid.shifts);
        let mut panes = std::iter::successors(self.pane_of(row), |pane| self.panes[*pane].outer);
        shifts.is_some_and(|shifts| panes.any(|pane| shifts[pane] > 0))
    }

    /// Whether an area is on the page itself. Boxes that stay in sight do not count.
    pub fn is_outermost(&self, pane: usize) -> bool {
        let mut outer =
            std::iter::successors(self.panes[pane].outer, |pane| self.panes[*pane].outer);
        outer.all(|pane| self.panes[pane].pin.is_some())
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
        let shifts = self.shifts();
        let page = Window {
            shift: 0,
            area: Area {
                cols: 0..self.grid.cols,
                rows: 0..self.height(),
            },
        };
        let mut windows: Vec<Window> = Vec::with_capacity(self.panes.len());
        for (pane, shift) in self.panes.iter().zip(&shifts) {
            let outer = pane.outer.and_then(|outer| windows.get(outer));
            let outer = outer.unwrap_or(&page);
            let top = pane.top + *shift as i64;
            let area = match pane.pin {
                None => outer.show(&pane.area),
                // It can have more in it than its box, such as an open menu.
                Some(_) => {
                    let row = |row: i64| usize::try_from(row).unwrap_or(0);
                    outer.show(&Area {
                        cols: 0..self.grid.cols,
                        rows: row(top)..row(top + pane.rows.len() as i64),
                    })
                }
            };
            let start = (pane.rows.start + pane.scroll) as i64;
            windows.push(Window {
                shift: outer.shift + top - start,
                area,
            });
        }
        // The boxes that have moved change the rows where they were and where they are.
        let mut changed = vec![rows];
        let old = std::mem::replace(&mut laid.windows, windows);
        for (index, (old, new)) in old.iter().zip(&laid.windows).enumerate() {
            let has_moved = self.panes[index].pin.is_some() && old.shift != new.shift;
            if has_moved {
                changed.extend([old.area.rows.clone(), new.area.rows.clone()]);
            }
        }
        laid.shifts = shifts;
        let panes = &self.panes;
        let stack = Stack {
            panes,
            shifts: &laid.shifts,
        };
        changed.sort_unstable_by_key(|rows| rows.start);
        let mut done = 0;
        for rows in changed {
            let rows = rows.start.max(done)..rows.end;
            done = done.max(rows.end);
            self.grid.assemble(&laid.grid, rows, &stack);
        }

        let window = |pane: Option<usize>| laid.windows.get(pane?);
        let show = |area: &Area| {
            let window = window(pane_of(panes, area.rows.start)).filter(|_| !area.is_empty());
            window.map_or(area.clone(), |window| window.show(area))
        };
        for (index, field) in laid.fields.iter().enumerate() {
            self.fields[index].area = show(&field.area);
        }
        for (index, slider) in laid.sliders.iter().enumerate() {
            self.sliders[index].area = show(&slider.area);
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
            std::mem::swap(&mut self.sliders, &mut laid.sliders);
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
        let mut place = row as i64;
        let mut pane = self.pane_of(row);
        let mut start = top as i64;
        // What stays in sight is at its own place on the page.
        while let Some(index) = pane {
            let it = &self.panes[index];
            place += it.top - (it.rows.start + it.scroll) as i64;
            if it.pin.is_none() && start == top as i64 {
                start = start.max(it.top);
            }
            pane = it.outer;
        }
        place >= start
    }

    /// What is seen in a cell of the page, as a row of the drawing. The column is the same.
    pub fn source(&self, row: usize, col: usize) -> usize {
        let mut place = row;
        let Some(laid) = &self.laid else {
            return place;
        };
        let (grid, mut outer) = (&laid.grid, None);
        let stack = Stack {
            panes: &self.panes,
            shifts: &laid.shifts,
        };
        loop {
            let over = grid.over(place, col, &stack.over(outer, place));
            let hole = || {
                let area = grid.hole_at(place, col)?;
                Some((area, stack.source(area, place)?))
            };
            let inside = over.or_else(hole);
            // What is in others comes after them.
            match inside.filter(|(area, _)| outer.is_none_or(|outer| *area > outer)) {
                Some((area, row)) => (outer, place) = (Some(area), row),
                None => return place,
            }
        }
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
            if pane.pin.is_some() {
                // It is at its place on the page unless it can be seen elsewhere now.
                let shift = self.laid.as_ref().map_or(0, |laid| laid.shifts[index]);
                let top = pane.top + shift as i64 + start as i64;
                let top = usize::try_from(top).unwrap_or(0);
                place = top..top + place.len();
                let Some(outer) = pane.outer else { break };
                if shift == 0 {
                    continue;
                }
                let pane = &self.panes[outer];
                let top = pane.top + (top as i64 - pane.rows.start as i64) - pane.scroll as i64;
                let top = usize::try_from(top).unwrap_or(0);
                place = top..top + place.len();
                if pane.outer.is_none() {
                    break;
                }
                continue;
            }
            // One row more above and below is easier to read.
            let first = (start + place.len() + 1).saturating_sub(pane.height);
            let clear = self.clear_top(Some(index), start);
            let last = start.saturating_sub(1).max(first.min(start)).min(clear);
            let scroll = pane.scroll.clamp(first.min(last), last);
            if scroll != pane.scroll || scroll + self.hidden_at(Some(index), scroll, true) > start {
                self.show_headers(false);
            }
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
            if pane.pin.is_none() {
                self.scroll_pane(index, self.clear_top(Some(index), start));
            }
            let pane = &self.panes[index];
            let top = pane.top + start as i64 - pane.scroll as i64;
            place = usize::try_from(top).unwrap_or(0);
            if pane.outer.is_none() {
                break;
            }
        }
        self.clear_top(None, place.min(self.height()))
    }

    /// Scrolls the areas to where they are in another drawing of the same page. `is_kept` tells for which of them
    /// that counts more than what this drawing says.
    pub fn scroll_like(&mut self, other: &Self, is_kept: impl Fn(&Pane) -> bool) {
        self.view = other.view;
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
                    (&other.rows, &old.rows),
                    (&self.rows, &pane.rows),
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
            return follow((&self.rows, &all), (&new.rows, &now), row, is_as_wide);
        }
        // An article is not in any area while it is shown by itself.
        let main = self.main_pane().map(|main| &self.panes[main]);
        let first = main.map_or(row, |main| main.rows.start + main.scroll);
        let (all, now) = (0..self.whole().height(), 0..new.whole().height());
        let row = follow((&self.rows, &all), (&new.rows, &now), first, false);
        new.show_at_top(row)
    }
}

/// Finds the row of a new drawing that shows what is in a row of an old one. Takes which rows of both have the same
/// part of the page, and whether its texts are as wide in both.
pub fn follow(
    (old, old_rows): (&[Start], &Range<usize>),
    (new, new_rows): (&[Start], &Range<usize>),
    row: usize,
    is_as_wide: bool,
) -> usize {
    let is_in =
        |rows: &Range<usize>, start: &Start| rows.start <= start.row && start.row <= rows.end;
    let starts = new.iter().filter(|start| is_in(new_rows, start));
    let starts: HashMap<NodeId, &Start> = starts.map(|start| (start.node, start)).collect();
    // Boxes that open and close can go far, but what is behind them stays.
    let moved = old.iter().filter_map(|start| {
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
