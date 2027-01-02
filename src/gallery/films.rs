//! Pictures that move. The terminal gets all of their frames once and then plays them itself, also while Ocelot
//! waits for something. It lets them rest while they are out of sight.

use std::vec::IntoIter;

use super::*;
use crate::film::{Film, Frame, Made, Reel};
use crate::terminal;

/// How many bytes of frames the terminal gets to keep. Kitty has more room for these than for other pictures.
const MOST: usize = if cfg!(test) { 1 << 20 } else { 256 << 20 };
/// The same for terminals that have one room for all. Ghostty and its like have 320 MB, also for the pictures that do
/// not move, and for a video.
const MOST_IN_ONE_ROOM: usize = if cfg!(test) { 1 << 20 } else { 144 << 20 };
/// How many letters of frames are sent at once. The user can do something in between.
const PORTION: usize = if cfg!(test) { 1 << 14 } else { 1 << 20 };
/// Large films take a while. After this time, a page has forgotten about one.
const PATIENCE: Duration = Duration::from_secs(60);
/// How many pictures are remembered that do not move.
const MOST_NOTES: usize = 1024;

type Name = (PageId, Reel);

/// What has become of a picture that could move.
enum State {
    /// It is on screen, but could soon be somewhere else.
    Fresh {
        since: Instant,
    },
    /// The page has been asked for its frames. `size` is how many columns and rows it has.
    Asked {
        at: Instant,
        size: (u32, u32),
    },
    /// The page did not have it, in the given one of its drawings.
    Missing {
        drawing: usize,
    },
    /// It cannot move, whatever happens.
    Still,
    /// There was no room for so many bytes beside the others on screen.
    Crowded {
        weight: usize,
    },
    Here(Show),
}

/// A film that the terminal has, or at least the start of it.
struct Show {
    id: u32,
    /// How many columns and rows it has.
    cells: (u32, u32),
    weight: usize,
    /// When it was last on screen, in the count of [`Gallery::round`].
    seen: u64,
    /// What the terminal still has to get, and how many frames it has.
    rest: IntoIter<Frame>,
    sent: usize,
    plays: u32,
    /// How long it moves in all. Nothing if it has no end.
    length: Option<Duration>,
    /// Since when it has been moving. Nothing if it stands still.
    since: Option<Instant>,
}

impl Show {
    /// Whether all has been shown, as far as one can tell.
    fn is_over(&self) -> bool {
        let since = self.since.zip(self.length);
        since.is_some_and(|(since, length)| since.elapsed() >= length)
    }
}

/// A picture on a page that can move.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Mover {
    page: PageId,
    /// See [`Print::film`]. The same file can be in several places, which all do the same.
    file: u64,
    reel: Reel,
}

impl Mover {
    /// Gives nothing for a picture that cannot move. A cell has the given size, in pixels.
    pub fn of(page: PageId, print: &Print, cell: (u16, u16)) -> Option<Self> {
        let key = print.key;
        let reel = Reel { key, cell };
        print.film.map(|file| Self { page, file, reel })
    }

    pub fn reel(self) -> Reel {
        self.reel
    }

    /// Which file of which page it is.
    pub fn file(self) -> (PageId, u64) {
        (self.page, self.file)
    }
}

/// Knows which films the terminal has.
#[derive(Default)]
pub(super) struct Films {
    states: FxHashMap<Name, State>,
    /// How many bytes the terminal has.
    weight: usize,
    /// Whether pictures only move if the user wants that.
    are_still: bool,
    /// What the user has said about the files of a page.
    wishes: FxHashMap<(PageId, u64), bool>,
}

impl Films {
    fn may_move(&self, mover: Mover) -> bool {
        let wish = self.wishes.get(&mover.file());
        wish.copied().unwrap_or(!self.are_still)
    }

    /// Whether a page is still working on another one.
    fn is_busy(&self, page: PageId) -> bool {
        let mut own = self.states.iter().filter(|((other, _), _)| *other == page);
        own.any(|(_, state)| matches!(state, State::Asked { at, .. } if at.elapsed() < PATIENCE))
    }

    /// Whether there is still room for so many bytes beside all that is on screen.
    fn has_room(&self, weight: usize, round: u64, most: usize) -> bool {
        let shows = self.states.values().filter_map(|state| match state {
            State::Here(show) if show.seen + 1 >= round => Some(show.weight),
            _ => None,
        });
        shows.sum::<usize>() + weight <= most
    }

    #[cfg(test)]
    pub fn are_waiting(&self) -> bool {
        let mut states = self.states.values();
        states.any(|state| matches!(state, State::Asked { .. }))
    }
}

impl Gallery {
    fn most_films(&self) -> usize {
        match self.skills.films {
            terminal::Films::Never => 0,
            terminal::Films::Changes => MOST,
            terminal::Films::Whole => MOST_IN_ONE_ROOM,
        }
    }

    /// How many bytes of films the terminal has then.
    fn weight_of(&self, film: &Film) -> usize {
        match self.skills.films {
            terminal::Films::Whole => film.whole_weight(),
            _ => film.weight(),
        }
    }

    /// Decides whether pictures move by themselves.
    pub fn let_move(&mut self, may_move: bool) {
        self.films.are_still = !may_move;
    }

    /// Forgets the films that have gone out of sight before the terminal had all of them.
    pub(super) fn tidy_films(&mut self) {
        let round = self.round;
        let is_left = |show: &Show| show.rest.len() > 0 && show.seen + 1 < round;
        let states = self.films.states.iter();
        let left: Vec<_> = states
            .filter(|(_, state)| matches!(state, State::Here(show) if is_left(show)))
            .map(|(name, _)| *name)
            .collect();
        for name in left {
            self.forget_film(name);
        }
        if self.films.states.len() > MOST_NOTES {
            let is_worth_it = |state: &State| matches!(state, State::Here(_) | State::Asked { .. });
            self.films.states.retain(|_, state| is_worth_it(state));
        }
    }

    /// The number of a picture on screen with all of its frames, if the terminal has it. It has this many columns
    /// and rows. If the page has to be asked for the frames, `is_wanted` gets true. `drawing` says which drawing of
    /// the page this is about.
    pub fn find_film(
        &mut self,
        mover: Mover,
        size: (u32, u32),
        drawing: usize,
        is_wanted: &mut bool,
    ) -> Option<u32> {
        if self.skills.films == terminal::Films::Never {
            return None;
        }
        let name = (mover.page, mover.reel);
        let may_move = self.films.may_move(mover);
        let most = self.most_films();
        let now = Instant::now();
        match self.films.states.get(&name) {
            Some(State::Here(_)) => return self.go_on_showing(name, may_move),
            Some(State::Still) => return None,
            Some(State::Asked { at, .. }) if at.elapsed() < PATIENCE => return None,
            Some(State::Asked { .. }) => {
                self.films.states.insert(name, State::Still);
                return None;
            }
            _ if !may_move => return None,
            Some(State::Missing { drawing: last }) if *last == drawing => return None,
            Some(State::Crowded { weight }) if !self.films.has_room(*weight, self.round, most) => {
                return None;
            }
            Some(State::Fresh { since }) if since.elapsed() < CALM => {
                self.wait(CALM.saturating_sub(now - *since));
                return None;
            }
            None | Some(State::Missing { .. }) => {
                self.films.states.insert(name, State::Fresh { since: now });
                self.wait(CALM);
                return None;
            }
            Some(State::Fresh { .. } | State::Crowded { .. }) => {}
        }
        // Each one needs a processor for a while, so the next one has to wait.
        if !self.films.is_busy(mover.page) {
            let asked = State::Asked { at: now, size };
            self.films.states.insert(name, asked);
            *is_wanted = true;
        }
        None
    }

    /// Sends more of a film if some of it is missing, or else has it move or stand still as the user wants.
    fn go_on_showing(&mut self, name: Name, may_move: bool) -> Option<u32> {
        let State::Here(mut show) = self.films.states.remove(&name)? else {
            return None;
        };
        show.seen = self.round;
        while self.news.len() < PORTION
            && let Some(frame) = show.rest.next()
        {
            self.send_frame(&mut show, &frame);
        }
        let id = show.id;
        let is_whole = show.rest.len() == 0;
        match (is_whole, may_move, show.since) {
            (false, ..) => self.wait(Duration::from_millis(1)),
            (true, true, None) => {
                // One means that there is no end. All others are one more than how often it is shown.
                let count = show.plays.saturating_add(1);
                let _ = write!(self.news, "\x1b_Ga=a,q=2,i={id},s=3,v={count}\x1b\\");
                show.since = Some(Instant::now());
            }
            (true, false, Some(_)) => {
                let _ = write!(self.news, "\x1b_Ga=a,q=2,i={id},s=1\x1b\\");
                show.since = None;
            }
            (true, true, Some(_)) | (true, false, None) => {}
        }
        self.films.states.insert(name, State::Here(show));
        is_whole.then_some(id)
    }

    /// Gives the terminal the next frame of a film.
    fn send_frame(&mut self, show: &mut Show, frame: &Frame) {
        let (id, millis) = (show.id, frame.millis);
        let (width, height) = frame.size;
        if show.sent == 0 {
            let (cols, rows) = show.cells;
            let keys =
                format!("a=T,U=1,q=2,f=32,o=z,i={id},s={width},v={height},c={cols},r={rows}");
            self.send(&keys, "", &frame.pixels);
            // The first one cannot say this by itself.
            let _ = write!(self.news, "\x1b_Ga=a,q=2,i={id},r=1,z={millis}\x1b\\");
        } else {
            let ((x, y), before) = (frame.corner, show.sent);
            let keys = format!(
                "q=2,f=32,o=z,i={id},s={width},v={height},x={x},y={y},c={before},X=1,z={millis}"
            );
            self.send(&keys, "a=f,", &frame.pixels);
        }
        show.sent += 1;
    }

    /// Takes the frames that a page has worked out, if it was asked for them. `drawing` is the one that the page
    /// shows now.
    pub fn take_film(&mut self, (page, reel): Name, made: Made, drawing: usize) {
        let name = (page, reel);
        let Some(State::Asked { size, .. }) = self.films.states.get(&name) else {
            return;
        };
        let cells = *size;
        #[cfg(test)]
        {
            self.arrived += 1;
        }
        let pixels = |cells: u32, cell: u16| cells.saturating_mul(u32::from(cell));
        let (width, height) = (pixels(cells.0, reel.cell.0), pixels(cells.1, reel.cell.1));
        let state = match made {
            Made::Film(film) if film.size.0 <= width && film.size.1 <= height => {
                self.hang_film(film, cells)
            }
            Made::Gone => State::Missing { drawing },
            Made::Film(_) | Made::Nothing => State::Still,
        };
        self.films.states.insert(name, state);
    }

    fn hang_film(&mut self, film: Film, cells: (u32, u32)) -> State {
        let weight = self.weight_of(&film);
        if weight > self.most_films() {
            return State::Still;
        }
        if !self.make_room_for_film(weight) {
            return State::Crowded { weight };
        }
        self.films.weight += weight;
        let length = Duration::from_millis(film.length()).checked_mul(film.plays);
        State::Here(Show {
            id: self.next_id(),
            cells,
            weight,
            seen: self.round,
            rest: film.frames.into_iter(),
            sent: 0,
            plays: film.plays,
            length: length.filter(|_| film.plays > 0),
            since: None,
        })
    }

    /// Has the terminal forget the films that were not on screen for the longest time, until there is enough room.
    /// Tells whether there is.
    fn make_room_for_film(&mut self, weight: usize) -> bool {
        let (round, most) = (self.round, self.most_films());
        let states = self.films.states.iter();
        let old = states.filter_map(|(name, state)| match state {
            State::Here(show) if show.seen < round => Some((show.seen, *name)),
            _ => None,
        });
        let mut old: Vec<_> = old.collect();
        old.sort_unstable_by_key(|(seen, _)| *seen);
        for (_, name) in old {
            if self.films.weight + weight <= most {
                break;
            }
            self.forget_film(name);
        }
        self.films.weight + weight <= most
    }

    fn forget_film(&mut self, name: Name) {
        if let Some(State::Here(show)) = self.films.states.remove(&name) {
            self.films.weight -= show.weight;
            if show.sent > 0 {
                self.news.push_str(&removal(show.id));
            }
        }
    }

    pub(super) fn forget_films(&mut self) {
        let names: Vec<_> = self.films.states.keys().copied().collect();
        for name in names {
            self.forget_film(name);
        }
    }

    /// Whether a picture moves now, or will soon. Nothing if it never can.
    pub fn is_moving(&self, mover: Mover) -> Option<bool> {
        if self.skills.films == terminal::Films::Never {
            return None;
        }
        let may_move = self.films.may_move(mover);
        match self.films.states.get(&(mover.page, mover.reel)) {
            Some(State::Still) => None,
            Some(State::Here(show)) => Some(may_move && !show.is_over()),
            _ => Some(may_move),
        }
    }

    /// Has a picture move or stand still. One that is over starts from the beginning.
    pub fn set_moving(&mut self, mover: Mover, may_move: bool) {
        self.films.wishes.insert(mover.file(), may_move);
        if let Some(State::Here(show)) = self.films.states.get_mut(&(mover.page, mover.reel))
            && may_move
            && show.is_over()
        {
            let _ = write!(self.news, "\x1b_Ga=a,q=2,i={},s=1,c=1\x1b\\", show.id);
            show.since = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: Print = Print {
        key: 1,
        corner: (0, 0),
        size: (4, 3),
        is_lively: false,
        is_dark: false,
        light: None,
        before: None,
        is_sheet: false,
        film: Some(5),
        is_screen: false,
    };
    const CELL: (u16, u16) = (2, 5);

    fn film(side: u32, frames: usize) -> Film {
        let size = (side, 15);
        let pixels = crate::film::packed(&vec![7; (side * 15 * 4) as usize]);
        let frame = Frame {
            corner: (0, 0),
            size,
            millis: 100,
            pixels,
        };
        Film {
            size,
            plays: 0,
            frames: vec![frame; frames],
        }
    }

    /// Looks for a picture of page 1 until the page would be asked, or as often as nothing changes about it.
    fn ask(gallery: &mut Gallery, print: &Print, drawing: usize) -> (Option<u32>, bool) {
        let mover = Mover::of(1, print, CELL).unwrap();
        loop {
            gallery.start_round();
            let mut is_wanted = false;
            let found = gallery.find_film(mover, print.size, drawing, &mut is_wanted);
            match gallery.pause() {
                Some(pause) => std::thread::sleep(pause),
                None => return (found, is_wanted),
            }
        }
    }

    fn reel(print: &Print) -> Reel {
        Mover::of(1, print, CELL).unwrap().reel()
    }

    #[test]
    fn only_what_was_asked_for_gets_to_the_terminal() {
        let mut gallery = Gallery::default();
        let name = (1, reel(&PICTURE));
        let good = || Made::Film(film(8, 2));
        gallery.take_film(name, good(), 1);
        assert_eq!(ask(&mut gallery, &PICTURE, 1), (None, true));
        assert_eq!(ask(&mut gallery, &PICTURE, 1), (None, false));
        // This is from another page, or for cells of another size.
        gallery.take_film((2, name.1), good(), 1);
        let cell = (1, 1);
        gallery.take_film((1, Reel { cell, ..name.1 }), good(), 1);
        assert_eq!(ask(&mut gallery, &PICTURE, 1), (None, false));
        assert_eq!(gallery.take_news(), "");
        // The page has changed in the meantime. It gets another chance after it has been drawn again.
        gallery.take_film(name, Made::Gone, 1);
        assert_eq!(ask(&mut gallery, &PICTURE, 1), (None, false));
        assert_eq!(ask(&mut gallery, &PICTURE, 2), (None, true));
        gallery.take_film(name, good(), 2);
        assert_eq!(ask(&mut gallery, &PICTURE, 2), (Some(1), false));
        let news = gallery.take_news();
        assert!(news.starts_with("\x1b_Ga=T,U=1,q=2,f=32,o=z,i=1,s=8,v=15,c=4,r=3,m=0;"));
        assert!(news.contains("\x1b_Ga=f,q=2,f=32,o=z,i=1,s=8,v=15,x=0,y=0,c=1,X=1,z=100,m=0;"));
        assert!(news.ends_with("\x1b_Ga=a,q=2,i=1,s=3,v=1\x1b\\"));
        assert_eq!(gallery.close(), "\x1b_Ga=d,d=I,q=2,i=1\x1b\\");
    }

    #[test]
    fn what_does_not_fit_is_never_asked_for_again() {
        // One is wider than its place, and the other one needs more than there is.
        let wide = Print {
            size: (256, 3),
            key: 2,
            ..PICTURE
        };
        for (print, made) in [
            (&PICTURE, Made::Film(film(9, 2))),
            (&PICTURE, Made::Nothing),
            (&wide, Made::Film(film(512, 200))),
        ] {
            let mut gallery = Gallery::default();
            assert_eq!(ask(&mut gallery, print, 1), (None, true));
            gallery.take_film((1, reel(print)), made, 1);
            assert_eq!(ask(&mut gallery, print, 2), (None, false));
            let mover = Mover::of(1, print, CELL).unwrap();
            assert_eq!(gallery.is_moving(mover), None);
            assert_eq!(gallery.close(), "");
        }
    }

    #[test]
    fn some_terminals_need_more_room_for_the_same() {
        // Each frame only changes one pixel, but the terminal may keep all of it.
        let size = (512, 100);
        let frame = |size: (u32, u32)| Frame {
            corner: (0, 0),
            size,
            millis: 100,
            pixels: crate::film::packed(&vec![7; (size.0 * size.1 * 4) as usize]),
        };
        let mut frames = vec![frame((1, 1)); 10];
        frames[0] = frame(size);
        let print = Print {
            size: (256, 20),
            ..PICTURE
        };
        for (skills, has_room) in [(Skills::KITTY, true), (Skills::GHOSTTY, false)] {
            let mut gallery = Gallery {
                skills,
                ..Gallery::default()
            };
            assert_eq!(ask(&mut gallery, &print, 1), (None, true));
            let film = Film {
                size,
                plays: 0,
                frames: frames.clone(),
            };
            gallery.take_film((1, reel(&print)), Made::Film(film), 1);
            assert_eq!(ask(&mut gallery, &print, 1).0.is_some(), has_room);
        }
    }

    #[test]
    fn a_page_makes_one_film_after_the_other() {
        let mut gallery = Gallery::default();
        let second = Print { key: 2, ..PICTURE };
        assert_eq!(ask(&mut gallery, &PICTURE, 1), (None, true));
        assert_eq!(ask(&mut gallery, &second, 1), (None, false));
        gallery.take_film((1, reel(&PICTURE)), Made::Nothing, 1);
        assert_eq!(ask(&mut gallery, &second, 1), (None, true));
    }

    #[test]
    fn large_films_come_in_parts() {
        let mut gallery = Gallery::default();
        let noise: Vec<u8> = (0..8 * 15 * 4_u32)
            .map(|at| (at.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        let mut film = film(8, 100);
        for frame in &mut film.frames {
            frame.pixels = crate::film::packed(&noise);
        }
        assert!(film.is_valid());
        let mover = Mover::of(1, &PICTURE, CELL).unwrap();
        assert_eq!(ask(&mut gallery, &PICTURE, 1), (None, true));
        gallery.take_film((1, mover.reel()), Made::Film(film.clone()), 1);
        let mut rounds = 0;
        loop {
            gallery.start_round();
            let found = gallery.find_film(mover, PICTURE.size, 1, &mut false);
            assert!(gallery.take_news().len() < PORTION + 2000);
            rounds += 1;
            match found {
                Some(id) => break assert_eq!(id, 1),
                None => assert!(gallery.pause().is_some()),
            }
        }
        assert!(rounds > 2);
        // One that goes out of sight before all of it is there is taken back.
        let mut gallery = Gallery::default();
        assert_eq!(ask(&mut gallery, &PICTURE, 1), (None, true));
        gallery.take_film((1, mover.reel()), Made::Film(film), 1);
        gallery.start_round();
        gallery.find_film(mover, PICTURE.size, 1, &mut false);
        gallery.take_news();
        gallery.start_round();
        gallery.start_round();
        assert_eq!(gallery.take_news(), "\x1b_Ga=d,d=I,q=2,i=1\x1b\\");
        assert_eq!(gallery.films.weight, 0);
    }
}
