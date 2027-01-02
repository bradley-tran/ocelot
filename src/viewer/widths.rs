//! Shows boxes in their original width, and scrolls them sideways, see `sliders.rs`.

use blitz_dom::NodeId;

use super::mouse::Place;
use super::*;
use crate::find::Beside;
use crate::paper::{Mark, Zoom, out_of_sight};
use crate::sliders::Slider;

/// How many columns the wheel scrolls at once. Touchpads turn it often.
const WHEEL: isize = 4;

/// The box that the user has chosen last.
pub struct Widened {
    page: std::rc::Weak<RefCell<Page>>,
    node: NodeId,
}

impl Viewer {
    /// The boxes on screen that are wider on the page, with their positions in the drawing.
    fn sliders(&self) -> Vec<(usize, Slider)> {
        let Some(page) = self.page() else {
            return Vec::new();
        };
        let rows = self.top()..self.top() + self.rows;
        let is_seen = |(_, slider): &(usize, &Slider)| {
            let area = &slider.area;
            !area.is_empty() && area.rows.start < rows.end && area.rows.end > rows.start
        };
        let page = page.borrow();
        let sliders = page.painting.sliders.iter().enumerate().filter(is_seen);
        sliders
            .map(|(index, slider)| (index, slider.clone()))
            .collect()
    }

    /// Shows the box on screen in its original width, or as it was before. Labels them if there are several.
    pub(super) fn switch_width(&mut self) {
        let top = self.top();
        let sliders = self.sliders();
        let mut spots = sliders.iter().map(|(index, Slider { area, .. })| Spot {
            id: *index as u32,
            col: area.cols.start,
            row: area.rows.start.max(top),
        });
        match spots.len() {
            0 => self.message = Some("Nothing on this screen has another width on the page".into()),
            1 => {
                let spot = spots.next();
                spot.into_iter().for_each(|spot| self.switch_at(spot));
            }
            _ => {
                let mut spots: Vec<_> = spots.collect();
                spots.sort_by_key(|spot| (spot.row, spot.col));
                spots.dedup_by_key(|spot| (spot.row, spot.col));
                self.mode = Mode::Hints(Hints::new(Hint::Width, &spots, self.cols));
            }
        }
    }

    pub(super) fn slider_of(&self, spot: Spot) -> Option<Slider> {
        let page = self.page()?;
        let page = page.borrow();
        page.painting.sliders.get(spot.id as usize).cloned()
    }

    /// Does this for the box with a label.
    pub(super) fn switch_at(&mut self, spot: Spot) {
        let Some((slider, page)) = self.slider_of(spot).zip(self.page()) else {
            return;
        };
        let is_wide = !slider.is_wide;
        self.widened = is_wide.then(|| Widened {
            page: Rc::downgrade(&page),
            node: slider.node,
        });
        let size = (self.cols, self.rows, self.top());
        page.borrow_mut().widen(slider.node, is_wide, size);
        if let Some((left, right)) = self
            .keys
            .hint(Command::Left)
            .zip(self.keys.hint(Command::Right))
            .filter(|_| is_wide)
        {
            self.message = Some(format!("{left} and {right} scroll this box sideways"));
        }
        self.show_refit(self.patience);
    }

    /// Shows a PDF larger or smaller.
    pub(super) fn zoom(&mut self, zoom: Zoom) {
        let Some(page) = self.page() else { return };
        let (is_paper, is_printed) = {
            let page = page.borrow();
            (page.paper.is_some(), page.is_printed())
        };
        if !is_printed {
            self.message = Some(match is_paper {
                true => "Text always has the size of the terminal".into(),
                false => "Only a PDF can be larger or smaller here".into(),
            });
            return;
        }
        if !page.borrow_mut().zoom(zoom) {
            self.message = Some(match zoom {
                Zoom::In => "It cannot get larger".into(),
                Zoom::Out => "It cannot get smaller".into(),
                Zoom::Off => "It is as wide as the screen".into(),
            });
        }
    }

    /// Scrolls a PDF by some columns to the right or left. Gives nothing if there is none, or else whether there is
    /// more on that side.
    fn shift(&mut self, cols: isize) -> Option<bool> {
        let page = self.page()?;
        let page = &mut *page.borrow_mut();
        if !page.is_printed() {
            return None;
        }
        let (left, right) = out_of_sight(&page.painting);
        let has_more = if cols < 0 { left > 0 } else { right > 0 };
        if has_more {
            page.shift(cols as i32);
        }
        Some(has_more)
    }

    /// Scrolls a PDF sideways until some of its letters can be seen.
    pub(super) fn shift_to(&mut self, mark: &Mark) {
        let (start, end) = mark.cols;
        let screen = self.cols as f32;
        if start < 0.0 || end > screen {
            // The start counts more if not all of it fits.
            let middle = f32::midpoint(start, end.min(start + screen));
            self.shift((middle - screen / 2.0).round() as isize);
        }
    }

    /// Scrolls a box sideways that has its original width: the last one that the user has chosen, or the first one on
    /// screen.
    pub(super) fn slide(&mut self, is_right: bool) {
        let half = (self.cols / 2).max(1) as isize;
        match self.shift(if is_right { half } else { -half }) {
            Some(true) => return,
            Some(false) => {
                return self.message = Some("There is nothing more on that side".into());
            }
            None => {}
        }
        let sliders = self.sliders();
        let page = self.page();
        let is_chosen = |slider: &Slider| {
            let widened = self.widened.as_ref().zip(page.as_ref());
            widened.is_some_and(|(it, page)| {
                it.node == slider.node && std::ptr::eq(it.page.as_ptr(), Rc::as_ptr(page))
            })
        };
        let wide = || sliders.iter().map(|(_, it)| it).filter(|it| it.is_wide);
        let chosen = wide().find(|it| is_chosen(it)).or_else(|| wide().next());
        let Some(slider) = chosen else {
            let key = self.keys.hint(Command::Width);
            self.message = Some(match key.filter(|_| !sliders.is_empty()) {
                Some(key) => format!("{key} shows a box in its original width"),
                None => "Nothing on this screen scrolls sideways".into(),
            });
            return;
        };
        let cols = (slider.area.cols.len() / 2).max(1) as isize;
        self.slide_by(slider, if is_right { cols } else { -cols });
    }

    fn slide_by(&mut self, slider: &Slider, cols: isize) {
        let col = slider.col.saturating_add_signed(cols).min(slider.last);
        self.slide_back(&[(slider.node, col)]);
    }

    /// Scrolls boxes sideways until each of them has this many columns out of sight at its left.
    pub(super) fn slide_back(&mut self, slides: &[(NodeId, usize)]) {
        let Some(page) = self.page() else { return };
        let now = page.borrow().painting.slides();
        let has_moved = |(node, col): &&(NodeId, usize)| {
            let mut now = now.iter();
            now.any(|(other, now)| other == node && now != col)
        };
        let moved: Vec<_> = slides.iter().filter(has_moved).collect();
        for (node, col) in &moved {
            page.borrow_mut().slide(*node, *col);
        }
        if !moved.is_empty() {
            self.show_refit(self.patience);
        }
    }

    /// Scrolls a box sideways until something that the user has searched for can be seen.
    pub(super) fn slide_to(&mut self, beside: &Beside) {
        let Some(page) = self.page() else { return };
        let col = {
            let page = page.borrow();
            let mut sliders = page.painting.sliders.iter();
            let slider = sliders.find(|slider| slider.node == beside.node);
            slider.map(|slider| {
                let width = slider.area.cols.len();
                // What is around it helps to understand it, above all the start of its line.
                let room = width.saturating_sub(beside.cols.len());
                let before = room.min(width * 2 / 3);
                beside.cols.start.saturating_sub(before).min(slider.last)
            })
        };
        if let Some(col) = col {
            self.slide_back(&[(beside.node, col)]);
        }
    }

    /// Scrolls the box under the mouse sideways, if it has its original width.
    pub(super) fn wheel_sideways(&mut self, place: Place, is_right: bool) {
        if !matches!(self.mode, Mode::Normal | Mode::Edit { .. } | Mode::Play) {
            return;
        }
        if place.row < self.rows && self.shift(if is_right { WHEEL } else { -WHEEL }).is_some() {
            return;
        }
        let row = self.top() + place.row;
        let mut sliders = self.sliders();
        sliders.retain(|(_, slider)| {
            let area = &slider.area;
            slider.is_wide && area.rows.contains(&row) && area.cols.contains(&place.col)
        });
        // The innermost one comes last.
        if let Some((_, slider)) = sliders.last().filter(|_| place.row < self.rows) {
            self.slide_by(slider, if is_right { WHEEL } else { -WHEEL });
        }
    }

    /// Draws `…` at the edges of boxes that have more there, in the rows where something is cut off.
    pub(super) fn write_cuts(&self, out: &mut String) {
        let Some(page) = self.page() else { return };
        let page = page.borrow();
        let top = self.top();
        let covered = self.covered();
        for (_, slider) in self.sliders() {
            let (left, right) = slider.has_more();
            let Range { start, end } = slider.area.cols;
            let edges = [(left, start), (right, end - 1)];
            // The drawing can still be for a wider window.
            let edges = edges
                .iter()
                .filter(|(is_cut, col)| *is_cut && *col < self.cols);
            for col in edges.map(|it| it.1) {
                let rows =
                    slider.area.rows.start.max(top)..slider.area.rows.end.min(top + self.rows);
                for row in rows {
                    let line = row - top;
                    let mut over = covered.iter();
                    if over.any(|(at, cols)| *at == line && cols.contains(&col)) {
                        continue;
                    }
                    if let Some(style) = page.painting.grid.cut_style(row, col) {
                        let _ = write!(out, "\x1b[{};{}H{style}…", line + 1, col + 1);
                    }
                }
            }
        }
    }
}
