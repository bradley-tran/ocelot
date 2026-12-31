//! Brings the pictures on screen to a terminal that can draw them.

use rustc_hash::FxHashSet;

use super::*;
use crate::gallery::Hung;
use crate::prints::{TILE, Tile};

impl Viewer {
    /// Finds out which of the pictures on screen the terminal has, and asks the page for the pixels of the
    /// others.
    pub(super) fn hang_pictures(&mut self) -> Hung {
        let hides_page = matches!(self.mode, Mode::List(_) | Mode::Files(..));
        let page = self.page().filter(|_| !hides_page);
        let entry = self.tab.history.get(self.tab.current);
        let (Some(cell), Some(page), Some(entry)) = (self.gallery.cell(), page, entry) else {
            return Hung::default();
        };
        let mut hung = Hung::new(cell);
        self.gallery.start_round();
        let mut wanted = Vec::new();
        let mut page = page.borrow_mut();
        let mut seen = FxHashSet::default();
        let rows = entry.scroll..entry.scroll + self.rows;
        for (col, row, id) in page.painting.grid.sharp_cells(rows) {
            let Some((frame, print)) = page.painting.print(id) else {
                continue;
            };
            let Some((col, row)) = print.place(col, row) else {
                continue;
            };
            let place = (col / TILE.0, row / TILE.1);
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
            let washes = page.painting.grid.washes(id, print, &tile);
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
        hung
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
