//! Scrolling, also in the areas of a page that do so by themselves, see `panes.rs`.
//!
//! The wheel scrolls what is under the mouse. The keys scroll the page, unless the user has chosen an area or there is
//! nothing but one area that can scroll.

use blitz_dom::NodeId;

use super::*;
use crate::panes::Pane;

/// The area that the user wants the keys to scroll.
pub struct Chosen {
    /// The page that it is on.
    page: std::rc::Weak<RefCell<Page>>,
    node: NodeId,
}

/// Where the areas of a page are, and which row of it is at the top of the screen.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Places {
    areas: Vec<(NodeId, usize)>,
    /// How far the area has scrolled that the page is about. This is all that is left when it is loaded again.
    pub main: usize,
}

impl Places {
    pub fn of(page: &Page) -> Self {
        let panes = page.painting.panes.iter();
        let panes = panes.filter(|pane| pane.last() > 0);
        Self {
            areas: panes.map(|pane| (pane.node, pane.scroll)).collect(),
            main: page.painting.main_scroll(),
        }
    }

    /// What is left of this once the page is no longer there.
    pub fn of_main(main: usize) -> Self {
        Self {
            areas: Vec::new(),
            main,
        }
    }

    /// Goes back to where the areas were.
    pub fn restore(&self, page: &mut Page) {
        for (node, scroll) in &self.areas {
            let mut panes = page.painting.panes.iter();
            if let Some(pane) = panes.position(|pane| pane.node == *node) {
                page.painting.scroll_pane(pane, *scroll);
            }
        }
    }
}

/// Finds where a row of the drawing would be at the top of the screen: the row of the page that has to be there, and
/// where the areas are then. Nothing has moved afterwards.
pub fn aim(page: &mut Page, row: usize) -> (usize, Places) {
    let before = Places::of(page);
    let row = page.painting.show_at_top(row);
    let after = Places::of(page);
    before.restore(page);
    (row, after)
}

impl Viewer {
    /// The area that the user has chosen, if it is still there.
    pub(super) fn chosen_area(&self) -> Option<usize> {
        let chosen = self.chosen.as_ref()?;
        let page = self.page()?;
        if !std::ptr::eq(chosen.page.as_ptr(), Rc::as_ptr(&page)) {
            return None;
        }
        let page = page.borrow();
        let mut panes = page.painting.panes.iter();
        panes.position(|pane| pane.node == chosen.node && pane.last() > 0)
    }

    /// The area that the keys scroll. If the page has almost nothing else, that is the one that it is about.
    pub(super) fn moving_area(&self) -> Option<usize> {
        /// Pages can be a little longer than the window, because their parts take up whole rows.
        const LITTLE: usize = 3;
        if let Some(area) = self.chosen_area() {
            return Some(area);
        }
        if self.last_scroll() > LITTLE {
            return None;
        }
        let page = self.page()?;
        let page = page.borrow();
        let panes = page.painting.panes.iter().enumerate();
        let mut panes =
            panes.filter(|(index, pane)| pane.last() > 0 && page.painting.is_outermost(*index));
        match (panes.next(), panes.next()) {
            (Some((only, _)), None) => Some(only),
            _ => page.painting.main_pane(),
        }
    }

    /// Scrolls an area. Tells whether it was not at its end yet.
    pub(super) fn scroll_area(&self, area: usize, rows: isize) -> bool {
        let Some(page) = self.page() else {
            return false;
        };
        let mut page = page.borrow_mut();
        let Some(pane) = page.painting.panes.get(area) else {
            return false;
        };
        let scroll = pane.scroll.saturating_add_signed(rows);
        page.painting.scroll_pane(area, scroll)
    }

    /// Scrolls what the keys are for.
    pub(super) fn move_by(&mut self, rows: isize) {
        let is_chosen = self.chosen_area().is_some();
        let area = self.moving_area();
        let has_moved = area.is_some_and(|area| self.scroll_area(area, rows));
        if !has_moved && !is_chosen {
            self.scroll_by(rows);
        }
        self.show_headers(rows < 0);
    }

    /// Scrolls by about a screen, but shows everything that has been behind a header until now.
    pub(super) fn move_screen(&mut self, rows: isize) {
        let area = self.moving_area();
        let Some(page) = self.page() else { return };
        let hidden = {
            let painting = &page.borrow().painting;
            let top = area.map_or(self.top(), |area| painting.panes[area].scroll);
            match rows < 0 {
                true => painting.hidden_at(area, top, painting.view.shows_headers),
                false => painting.hidden_at(area, top.saturating_add_signed(rows), false),
            }
        };
        let rows = match area {
            Some(area) => {
                let height = page.borrow().painting.panes[area].height;
                let least = height.saturating_sub(1).max(1) as isize;
                rows.clamp(-least, least)
            }
            None => rows,
        };
        let length = rows.unsigned_abs().saturating_sub(hidden).max(1) as isize;
        self.move_by(length * rows.signum());
    }

    /// Goes to the start or the end of it.
    pub(super) fn move_to(&mut self, row: usize) {
        if let Some(area) = self.moving_area()
            && let Some(page) = self.page()
        {
            page.borrow_mut().painting.scroll_pane(area, row);
        }
        if self.chosen_area().is_none() {
            self.scroll_to(row);
        }
    }

    /// Scrolls what is at a place on the screen: the innermost area there that is not at its end, or the page.
    pub(super) fn scroll_at(&mut self, place: mouse::Place, rows: isize) {
        let areas = self.areas_at(place);
        if !areas.iter().any(|area| self.scroll_area(*area, rows)) {
            self.scroll_by(rows);
        }
        self.show_headers(rows < 0);
    }

    /// The areas that a place on the screen is in, from the innermost one.
    fn areas_at(&self, place: mouse::Place) -> Vec<usize> {
        if place.row >= self.rows {
            return Vec::new();
        }
        let row = self.top() + place.row;
        self.page().map_or(Vec::new(), |page| {
            let page = page.borrow();
            page.painting.panes_at(row, place.col).collect()
        })
    }

    /// Notes which area the user has clicked in. The keys scroll it from now on, or the page again.
    pub(super) fn choose_at(&mut self, place: mouse::Place) {
        let areas = self.areas_at(place);
        let Some(page) = self.page() else { return };
        let node = {
            let page = page.borrow();
            let mut areas = areas.iter().map(|area| &page.painting.panes[*area]);
            areas.find(|pane| pane.last() > 0).map(|pane| pane.node)
        };
        self.chosen = node.map(|node| Chosen {
            page: Rc::downgrade(&page),
            node,
        });
    }

    /// Lets the keys scroll the next area on screen.
    pub(super) fn next_area(&mut self) {
        let Some(page) = self.page() else { return };
        let rows = self.top()..self.top() + self.rows;
        let current = self.chosen_area();
        let node = {
            let page = page.borrow();
            let painting = &page.painting;
            let is_seen = |index: usize, pane: &Pane| {
                let area = painting.window(index).filter(|area| !area.is_empty());
                pane.last() > 0
                    && area.is_some_and(|area| {
                        area.rows.start < rows.end && area.rows.end > rows.start
                    })
            };
            let panes = painting.panes.iter().enumerate();
            let mut seen = panes.filter(|(index, pane)| is_seen(*index, pane));
            let first = seen.clone().next();
            let next = seen.find(|(index, _)| current.is_none_or(|current| *index > current));
            next.or(first).map(|(_, pane)| pane.node)
        };
        let Some(node) = node else {
            self.message = Some("Nothing on this screen scrolls by itself".into());
            return;
        };
        self.chosen = Some(Chosen {
            page: Rc::downgrade(&page),
            node,
        });
    }

    /// Lets the keys scroll the page again. Tells whether they have done something else before.
    pub(super) fn leave_area(&mut self) -> bool {
        let is_chosen = self.chosen_area().is_some();
        self.chosen = None;
        is_chosen
    }

    /// What the status bar says about the area that the user has chosen.
    pub(super) fn area_text(&self) -> Option<String> {
        let area = self.chosen_area()?;
        let page = self.page()?;
        let page = page.borrow();
        let name = one_line(&page.painting.panes[area].name);
        let name = match name.as_str() {
            "" => String::new(),
            name => format!(" “{}”", shorten(name, 40)),
        };
        let next = self.keys.hint(Command::NextArea);
        let next = next.map_or(String::new(), |key| format!("{key}: next area, "));
        Some(format!(
            "The keys scroll this area{name}  ({next}Esc: the page)"
        ))
    }

    /// How far the user has got in what the keys scroll, and how far that goes.
    pub(super) fn progress(&self) -> (usize, usize) {
        let page = self.page();
        let area = self.moving_area().zip(page.as_ref());
        area.map_or((self.top(), self.last_scroll()), |(area, page)| {
            let pane = &page.borrow().painting.panes[area];
            (pane.scroll, pane.last())
        })
    }

    /// Scrolls so that some rows of the drawing are on screen, if they are not. Gives the first one of them on the
    /// page.
    pub(super) fn show_drawn(&mut self, rows: Range<usize>) {
        let Some(page) = self.page() else { return };
        let count = rows.len();
        let first = rows.start;
        let start = page.borrow_mut().painting.reveal(rows);
        let is_stuck = page.borrow().painting.is_stuck(first);
        if !is_stuck || !self.sees_drawn(first) {
            self.show_rows(start..start + count);
        }
    }

    /// Whether the user can see some of a row of the drawing.
    pub(super) fn sees_drawn(&self, row: usize) -> bool {
        let (top, rows) = (self.top(), self.rows);
        self.page()
            .is_some_and(|page| page.borrow().painting.sees(row, &(top..top + rows)))
    }

    /// Draws a mark at the right edge of each area on screen that tells how far it has scrolled. It only takes cells
    /// that show nothing.
    pub(super) fn write_marks(&self, out: &mut String) {
        let Some(page) = self.page() else { return };
        let page = page.borrow();
        let painting = &page.painting;
        let (top, chosen) = (self.top(), self.moving_area());
        let covered = self.covered();
        for (index, pane) in painting.panes.iter().enumerate() {
            let Some(area) = painting.window(index) else {
                continue;
            };
            if pane.last() == 0 || area.is_empty() || area.cols.len() < 3 {
                continue;
            }
            let col = area.cols.end - 1;
            if col >= self.cols {
                // The drawing is still for a wider window.
                continue;
            }
            let length = pane.rows.len();
            let size = (pane.height * pane.height).div_ceil(length).max(1);
            let start = pane.scroll * (pane.height - size.min(pane.height)) / pane.last();
            let start = painting.place_of(pane.rows.start + pane.scroll) + start as i64;
            for row in start..start + size as i64 {
                let Ok(row) = usize::try_from(row) else {
                    continue;
                };
                let Some(line) = row.checked_sub(top).filter(|line| *line < self.rows) else {
                    continue;
                };
                let is_covered =
                    |(at, cols): &(usize, Range<usize>)| *at == line && cols.contains(&col);
                let is_ours = || painting.pane_of(painting.source(row, col)) == Some(index);
                if !area.rows.contains(&row) || covered.iter().any(is_covered) || !is_ours() {
                    continue;
                }
                let is_chosen = chosen == Some(index);
                if let Some(style) = painting.grid.mark_style(row, col, is_chosen) {
                    let _ = write!(out, "\x1b[{};{}H{style}▐", line + 1, col + 1);
                }
            }
        }
    }
}
