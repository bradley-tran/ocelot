//! What is on screen, as the scripts of a page see it.
//!
//! Scripts measure a page as other browsers show it, where some areas scroll by themselves. The user
//! scrolls through a drawing in which these are open, see `unfold.rs`. This translates one into the
//! other, so that scripts learn how far the user has got in an area, and can move the user there.
//!
//! While the user goes down the drawing, the page scrolls until such an area is at the top of the
//! screen. Then the area scrolls to its end, and then the page goes on.
//!
//! Frames with little in them take up less room in the drawing. The page jumps ahead there.

use crate::cell_font::CELL_H;
use crate::unfold::{Area, Lost, Moved, Unfolded};

/// The open areas of the last drawing. All positions are in pixels, as if the drawing had not lost
/// anything.
#[derive(Default)]
pub struct Areas {
    pub list: Vec<Area>,
    /// What else has made the drawing longer than the page.
    moved: Vec<Moved>,
    /// What has made it shorter, from top to bottom. These are where they are in the drawing.
    lost: Vec<Lost>,
    /// How much longer the drawing is than the page.
    grown: f64,
    /// How far the page can scroll.
    last: f64,
}

impl Areas {
    /// Takes how tall the drawing and the window are.
    pub fn new(unfolded: &Unfolded, height: f64, window: f64) -> Self {
        let mut this = Self {
            list: unfolded.areas.clone(),
            moved: unfolded.moved.clone(),
            lost: unfolded.lost.clone(),
            last: unfolded.height - window,
            grown: 0.0,
        };
        this.lost
            .sort_by(|one, other| one.now.total_cmp(&other.now));
        let whole = this.with_lost(height);
        let before = (unfolded.height / CELL_H).ceil() * CELL_H;
        this.grown = (whole - before).max(0.0);
        let add = |now: &mut f64, lost: &[Lost]| *now = with_lost(*now, lost);
        for area in &mut this.list {
            add(&mut area.now, &this.lost);
        }
        for moved in &mut this.moved {
            add(&mut moved.now, &this.lost);
        }
        this
    }

    /// Where a place in the drawing would be if it had not lost anything.
    fn with_lost(&self, place: f64) -> f64 {
        with_lost(place, &self.lost)
    }

    /// The other way round.
    fn without_lost(&self, place: f64) -> f64 {
        let mut now = place;
        for lost in &self.lost {
            if now > lost.now {
                now = (now - lost.height).max(lost.now);
            }
        }
        now
    }

    /// Scrolls the areas to where they are when `top` is the first of the drawing on screen. Tells
    /// where the page is then.
    pub fn follow(&mut self, top: f64) -> f64 {
        let (page, scrolls) = self.at(self.with_lost(top));
        for (area, scroll) in self.list.iter_mut().zip(scrolls) {
            area.scroll = scroll;
        }
        page
    }

    /// Where the page and the areas are when the drawing is at `top`.
    fn at(&self, top: f64) -> (f64, Vec<f64>) {
        let mut scrolls = Vec::new();
        if self.list.is_empty() && self.moved.is_empty() {
            return (top, scrolls);
        }
        let reached = self.flow().filter(|(_, now)| *now <= top);
        let start = reached.map(|(before, _)| before).reduce(f64::max);
        let grown = self.grown_before(|_, now| now > top);
        let page = start.map_or(top, |start| start.max(top - grown));
        let page = page.min(self.last).max(0.0);
        for (index, area) in self.list.iter().enumerate() {
            if area.is_in_pane {
                scrolls.push(area.scroll);
                continue;
            }
            let scroll = (top - area.now + self.on_screen(index, page, &scrolls)).max(0.0);
            // The end of the drawing is not always the end of a row.
            let is_end = scroll > 0.0 && scroll > area.hidden - CELL_H;
            scrolls.push(if is_end { area.hidden } else { scroll });
        }
        (page, scrolls)
    }

    /// Which part of the drawing scripts want on screen that have moved the page to `page`.
    pub fn find(&self, page: f64) -> f64 {
        let place = if self.flow().any(|(before, _)| before < page) {
            page + self.grown_before(|before, _| before >= page)
        } else {
            page
        };
        self.without_lost(place)
    }

    /// Which part of the drawing scripts want on screen, if they have scrolled one of the areas that
    /// the page is about. This knows what these were like in the last drawing, and which part of that
    /// was on screen.
    pub fn find_moved(&self, last: &Self, top: f64, page: f64) -> Option<f64> {
        let (_, expected) = self.at(self.with_lost(top));
        let has_moved = |(index, area): (usize, &Area)| {
            let before = last.list.iter().find(|other| other.id == area.id);
            let distance = match before {
                Some(before) => area.offset() - before.offset(),
                // New areas show their start, even if the user was far down in the old ones.
                None => area.scroll - expected[index],
            };
            area.is_main && !area.is_in_pane && distance.abs() >= 1.0
        };
        let index = self.list.iter().enumerate().position(has_moved)?;
        let scrolls: Vec<_> = self.list.iter().map(|area| area.scroll).collect();
        let area = &self.list[index];
        let place = area.now + area.scroll - self.on_screen(index, page, &scrolls);
        Some(self.without_lost(place.max(0.0)))
    }

    /// Where things start that make the page longer, before and now. Areas in others or fixed to the
    /// window do not.
    fn flow(&self) -> impl Iterator<Item = (f64, f64)> {
        let areas = self.list.iter();
        let areas = areas.filter(|area| area.outer.is_none() && !area.is_stuck && !area.is_in_pane);
        let moved = self.moved.iter().map(|moved| (moved.before, moved.now));
        areas.map(|area| (area.before, area.now)).chain(moved)
    }

    /// How much the drawing has grown up to the first of these that is still to come.
    fn grown_before(&self, is_to_come: impl Fn(f64, f64) -> bool) -> f64 {
        let to_come = self
            .flow()
            .filter(|(before, now)| is_to_come(*before, *now));
        to_come.fold(self.grown, |grown, (before, now)| grown.min(now - before))
    }

    /// Where the window has an area, with the page at `page` and the areas before it at `scrolls`.
    fn on_screen(&self, index: usize, page: f64, scrolls: &[f64]) -> f64 {
        let area = &self.list[index];
        match area.outer {
            Some(outer) => self.on_screen(outer, page, scrolls) - scrolls[outer] + area.before,
            None if area.is_stuck => area.before,
            None => area.before - page,
        }
    }
}

/// Where a place in a drawing would be if these had not made it shorter.
fn with_lost(place: f64, lost: &[Lost]) -> f64 {
    let above = lost.iter().filter(|lost| lost.now < place);
    place + above.map(|lost| lost.height).sum::<f64>()
}
