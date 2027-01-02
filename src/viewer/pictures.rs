//! Brings the pictures on screen to a terminal that can draw them.

use rustc_hash::{FxHashMap, FxHashSet};

use super::*;
use crate::film::{Made, Reel};
use crate::gallery::{Hung, Mover};
use crate::paper::Mark;
use crate::prints::{Tile, tile_of};

impl Viewer {
    /// Finds out which of the pictures on screen the terminal has, and asks the page for the pixels of the
    /// others.
    pub(super) fn hang_pictures(&mut self) -> Hung {
        let mut place = None;
        let mut hung = self.hang_page(&mut place);
        self.hang_show(place, &mut hung);
        hung
    }

    /// The same for the pictures of the page. Tells where that has a video that plays.
    fn hang_page(&mut self, video: &mut Option<(Id, (u32, u32))>) -> Hung {
        let hides_page = matches!(self.mode, Mode::List(_) | Mode::Files(..));
        let page = self.page().filter(|_| !hides_page);
        let entry = self.tab.history.get(self.tab.current);
        let Some(cell) = self.gallery.cell() else {
            return Hung::default();
        };
        let (Some(page), Some(entry)) = (page, entry) else {
            return Hung::new(cell, self.gallery.skills());
        };
        let mut hung = Hung::new(cell, self.gallery.skills());
        if page.borrow().is_printed() && (self.tab.find.is_some() || self.selection.is_some()) {
            for color in self.palette.shades {
                hung.add_marker(color, self.gallery.marker(color));
            }
        }
        self.gallery.start_round();
        let (mut wanted, mut wanted_films) = (Vec::new(), Vec::new());
        let mut page = page.borrow_mut();
        let mut seen = FxHashSet::default();
        let rows = entry.scroll..entry.scroll + self.rows;
        let mut films = FxHashMap::default();
        for (col, row, id) in page.painting.grid.sharp_cells(rows) {
            let Some((frame, print)) = page.painting.print(id) else {
                continue;
            };
            if print.is_screen {
                video.get_or_insert((id, print.size));
                continue;
            }
            // As long as a film is not there, one sees its first frame.
            let film = films.entry(id).or_insert_with(|| {
                let (part, mover) = page.mover(id, cell)?;
                let mut is_wanted = false;
                let (size, drawing) = (print.size, part.drawings);
                let film = self.gallery.find_film(mover, size, drawing, &mut is_wanted);
                if is_wanted {
                    wanted_films.push((frame, mover.reel()));
                }
                film
            });
            if let Some(number) = *film {
                hung.add_film(id, number);
                continue;
            }
            let Some((col, row)) = print.place(col, row) else {
                continue;
            };
            let (cols, rows) = tile_of(print.size);
            let place = (col / cols, row / rows);
            if !seen.insert((id, place)) {
                continue;
            }
            let Some(part) = page.part(frame) else {
                continue;
            };
            let mut tile = Tile {
                key: print.key,
                place,
                cell,
                wash: 0,
            };
            let Some(washes) = page.painting.washes(id, &tile) else {
                continue;
            };
            tile.wash = washes.digest();
            let mut is_wanted = false;
            let name = (part.id, tile);
            let found = self
                .gallery
                .find(name, print, washes, part.drawings, &mut is_wanted);
            if let Some(number) = found {
                hung.add(id, place, number);
            }
            if is_wanted {
                wanted.push((frame, tile));
            }
        }
        for (frame, tile) in wanted {
            page.develop(frame, tile);
        }
        for (frame, reel) in wanted_films {
            page.film(frame, reel);
        }
        hung
    }

    /// Colors what the user has searched for and selected in a PDF, letter by letter.
    pub(super) fn write_markers(&self, out: &mut String, hung: &Hung) {
        let Some(page) = self.page() else { return };
        if !page.borrow().is_printed() {
            return;
        }
        let rows = self.top()..self.top() + self.rows;
        let covered = self.covered();
        let mut count = 0;
        let mut write = |mark: Mark, color| {
            let (own, cols) = mark.cells();
            if own.start >= rows.end || own.end <= rows.start {
                return;
            }
            if mark.cols.1 <= 0.0 || mark.cols.0 >= self.cols as f32 {
                return;
            }
            let is_covered = covered.iter().any(|(row, its)| {
                own.contains(&(rows.start + row)) && its.start < cols.end && cols.start < its.end
            });
            if is_covered {
                return;
            }
            let within = |(start, end): (f32, f32), first: usize, count: usize| {
                let place = |at: f32| (at - first as f32).clamp(0.0, count as f32);
                (place(start), place(end))
            };
            let mark = Mark {
                rows: within(mark.rows, rows.start, self.rows),
                cols: within(mark.cols, 0, self.cols),
            };
            hung.write_marker(out, mark, color, &mut count);
        };
        let [found, current, selected] = self.palette.shades;
        if let Some(find) = &self.tab.find {
            for (index, its) in find.found.iter().enumerate() {
                let is_current = find.current == Some(index);
                let color = if is_current { current } else { found };
                its.marks.iter().for_each(|mark| write(*mark, color));
            }
        }
        if let Some(selection) = self.selected() {
            let (cursor, marks) = selection.marks(rows.clone());
            marks.for_each(|mark| write(mark, selected));
            if let Some(cursor) = cursor.filter(|_| matches!(self.mode, Mode::Select)) {
                write(cursor, current);
            }
        }
    }

    /// Gives the terminal all frames of a picture that a page has worked out.
    pub(super) fn take_film(
        &mut self,
        page: &Rc<RefCell<Page>>,
        frame: FrameId,
        reel: Reel,
        made: Made,
    ) {
        if let Some(part) = page.borrow().part(frame) {
            self.gallery.take_film((part.id, reel), made, part.drawings);
        }
    }

    /// Gives the terminal the pixels of a picture that a page has worked out.
    pub(super) fn take_pixels(
        &mut self,
        page: &Rc<RefCell<Page>>,
        frame: FrameId,
        tile: Tile,
        pixels: Vec<u8>,
    ) {
        if let Some(part) = page.borrow().part(frame) {
            self.gallery.take((part.id, tile), pixels, part.drawings);
        }
    }
}

impl Page {
    /// A picture on the page that can move, and the part of the page that it is in. A picture stands still where
    /// something lies over it, because the terminal only has a whole one for that.
    pub(super) fn mover(&self, print: Id, cell: (u16, u16)) -> Option<(&Self, Mover)> {
        let (frame, found) = self.painting.print(print)?;
        let part = self.part(frame)?;
        let mover = Mover::of(part.id, found, cell)?;
        (self.painting.is_bare(print)).then_some((part, mover))
    }
}
