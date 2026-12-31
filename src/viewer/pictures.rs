//! Brings the pictures on screen to a terminal that can draw them.

use rustc_hash::{FxHashMap, FxHashSet};

use super::*;
use crate::film::{Made, Reel};
use crate::gallery::{Hung, Mover};
use crate::prints::{TILE, Tile};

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
            return Hung::new(cell);
        };
        let mut hung = Hung::new(cell);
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
