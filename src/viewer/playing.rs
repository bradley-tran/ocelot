//! Plays a video or sound on the page itself, see `player/inside.rs`. The user can stop it, go to another part of it and
//! so on with keys that only the player has. `Esc` gives the keys back to the page, and the video goes on.

use std::rc::Weak;

use super::mouse::Place;
use super::*;
use crate::film;
use crate::player::{End, Inside, Out, Size, State, Video};

/// A page has this long to make room for a video. After that, it fills the screen.
const PLACE_PATIENCE: Duration = Duration::from_secs(1);
/// If nobody has seen the video for this long, there are no more frames of it until somebody does.
const REST: Duration = Duration::from_secs(1);
/// The frames never have more pixels than this. The terminal makes them larger if it has to.
const MOST_PIXELS: Size = (1920, 1080);
/// How many seconds a key goes forward or back.
const SKIP: f64 = 5.0;
/// By how many percent a key changes the volume.
const LOUDER: f64 = 5.0;
/// What the user can do, for the status bar. The first one that has room there is shown.
const HELP: [&str; 4] = [
    "space: pause, left right: skip, up down: volume, m: mute, f: whole screen, w: window, x: end, Esc: page",
    "space: pause, f: whole screen, w: window, x: end, Esc: page",
    "space: pause, x: end, Esc: page",
    "",
];

/// What plays now.
pub struct Show {
    inside: Inside,
    video: Video,
    /// Nothing if there was no page.
    page: Option<Weak<RefCell<Page>>>,
    /// The player on the page that this is for.
    element: Option<Element>,
    picture: Option<Picture>,
    /// What the terminal still has from before, by the numbers that it knows.
    old: Vec<u32>,
    start: Instant,
    /// Whether the page has made room for it at some time.
    has_place: bool,
    /// Whether the user wants to have it on the whole screen.
    is_whole: bool,
    /// When it was last on screen.
    seen: Instant,
    rest: Option<Rest>,
}

/// What the terminal shows the video in.
struct Picture {
    id: u32,
    cells: (u32, u32),
    size: Size,
}

/// What is different while nobody sees a video.
#[derive(Clone, Copy, PartialEq)]
enum Rest {
    /// There is only the sound.
    Sound,
    /// It stands still, because it has none.
    Paused,
}

/// How loud the user wants everything to be.
#[derive(Clone, Copy)]
pub struct Loudness {
    volume: f64,
    is_muted: bool,
}

impl Show {
    fn state(&self) -> &State {
        &self.inside.state
    }

    /// Whether this plays a video, which can have a player on the page.
    pub fn is_of(&self, video: &Video, element: Option<Element>) -> bool {
        self.element == element && (element.is_some() || self.video == *video)
    }

    /// Whether it is on this page.
    fn is_on(&self, page: &Rc<RefCell<Page>>) -> bool {
        let own = self.page.as_ref();
        own.is_some_and(|own| std::ptr::eq(own.as_ptr(), Rc::as_ptr(page)))
    }

    /// Stops it, or lets it go on. If it is over, it starts again.
    fn toggle(&mut self) {
        if self.state().is_over {
            self.inside.go_to(0.0);
            self.inside.pause(false);
        } else {
            self.inside.pause(!self.state().is_paused);
        }
    }

    fn wake(&mut self) {
        self.seen = Instant::now();
        match self.rest.take() {
            Some(Rest::Sound) => self.inside.draw(true),
            Some(Rest::Paused) => self.inside.pause(false),
            None => {}
        }
    }

    fn lie_down(&mut self) {
        let has_started = self.state().time.is_some() && self.state().has_picture == Some(true);
        if self.rest.is_some() || !has_started || self.seen.elapsed() < REST {
            return;
        }
        self.rest = if self.state().has_sound {
            self.inside.draw(false);
            Some(Rest::Sound)
        } else if !self.state().is_paused {
            self.inside.pause(true);
            Some(Rest::Paused)
        } else {
            return;
        };
    }

    /// The mark for what it does now, and how far it is.
    fn progress(&self) -> String {
        let state = self.state();
        let mark = match state {
            State { is_over: true, .. } => "■",
            State {
                is_paused: true, ..
            } => "❚❚",
            _ => "▶",
        };
        let wait = if state.is_waiting { "…" } else { "" };
        let time = state.time.map(time_text).unwrap_or_else(|| "…".into());
        let length = state
            .length
            .map(|length| format!(" / {}", time_text(length)));
        format!("{mark} {time}{wait}{}", length.unwrap_or_default())
    }
}

/// A time like `1:23`, or `1:02:03`.
fn time_text(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// How many pixels the frames should have for a place on the screen.
fn pixels((cols, rows): (u32, u32), cell: (u16, u16)) -> Size {
    let width = f64::from(cols) * f64::from(cell.0);
    let height = f64::from(rows) * f64::from(cell.1);
    let (most_width, most_height) = (f64::from(MOST_PIXELS.0), f64::from(MOST_PIXELS.1));
    let share = (most_width / width).min(most_height / height).min(1.0);
    let part = |side: f64| (side * share).round().max(1.0) as u16;
    (part(width), part(height))
}

impl Viewer {
    /// Starts to play something without a window. `element` is the player on the page that it belongs to.
    pub(super) fn start_show(&mut self, video: &Video, element: Option<Element>) {
        self.end_show();
        let Some(cell) = self.gallery.cell() else {
            return;
        };
        // The page may show it in a smaller place, but the user can always have it on the whole screen.
        let size = pixels((self.cols as u32, self.rows as u32), cell);
        let mut inside = match self.player.play_inside(video, size, self.out.clone()) {
            Ok(inside) => inside,
            Err(message) => return self.message = Some(message),
        };
        if let Some(Loudness { volume, is_muted }) = self.loudness {
            inside.set_volume(volume);
            inside.mute(is_muted);
        }
        let page = self.page();
        self.show = Some(Show {
            inside,
            video: video.clone(),
            page: page.as_ref().map(Rc::downgrade),
            element,
            picture: None,
            old: Vec::new(),
            start: Instant::now(),
            has_place: false,
            is_whole: false,
            seen: Instant::now(),
            rest: None,
        });
        self.message = None;
        self.mode = Mode::Play;
        let Some(element) = element else { return };
        if let Some(rows) = page.and_then(|page| page.borrow().drawn_media(element)) {
            self.show_drawn(rows);
        }
        self.make_room(element, true);
    }

    /// Tells the page of the player that something plays there, or no longer.
    fn make_room(&mut self, element: Element, is_on: bool) {
        let page = self.show.as_ref().and_then(|show| show.page.as_ref());
        let Some(page) = page.and_then(Weak::upgrade) else {
            return;
        };
        let Element { frame, node } = element;
        if frame == 0 {
            let top = self.top();
            page.borrow_mut().play(node, is_on, top);
            if self.page().is_some_and(|other| Rc::ptr_eq(&other, &page)) {
                self.show_refit(self.patience);
            }
            return;
        }
        let result = page.borrow_mut().within(frame, |page| {
            page.play(node, is_on, 0);
            page.show_refit(0, None)
        });
        if let Some(Some(Err(message))) = result {
            self.message = Some(message);
        }
    }

    pub(super) fn end_show(&mut self) {
        if let Some(element) = self.show.as_ref().and_then(|show| show.element) {
            self.make_room(element, false);
        }
        let Some(show) = self.show.take() else {
            return;
        };
        let ids = show.picture.map(|picture| picture.id);
        for id in show.old.into_iter().chain(ids) {
            self.gallery.close_screen(id);
        }
        if let Mode::Play = self.mode {
            self.mode = Mode::Normal;
        }
    }

    /// Ends what plays together with Ocelot.
    pub(super) fn finish_show(&mut self) {
        if let Some(show) = self.show.take() {
            let ids = show.picture.map(|picture| picture.id);
            ids.into_iter().for_each(|id| self.gallery.close_screen(id));
            show.inside.finish();
        }
    }

    /// Ends what plays if the user has left its page, or if it is over and they do something else.
    pub(super) fn tend_show(&mut self) {
        let Some(show) = &self.show else { return };
        let has_keys = matches!(self.mode, Mode::Play);
        let is_there = show.page.as_ref().is_none_or(|own| {
            let tabs = std::iter::once(&self.tab).chain(&self.others);
            let mut pages = tabs.filter_map(Tab::page);
            pages.any(|page| {
                std::ptr::eq(own.as_ptr(), Rc::as_ptr(&page))
                    && (show.element).is_none_or(|element| page.borrow().has_media(element))
            })
        });
        if !is_there || (show.state().is_over && !has_keys) {
            self.end_show();
        }
    }

    /// Takes notice of what the player has said. Gives something if it has ended.
    pub(super) fn follow_show(&mut self, end: Option<End>) {
        if let Some(show) = &self.show {
            let State {
                volume, is_muted, ..
            } = *show.state();
            if show.state().time.is_some() {
                self.loudness = Some(Loudness { volume, is_muted });
            }
        }
        let Some(end) = end else { return };
        let problem = self.show.as_ref().map(|show| show.video.problem());
        self.end_show();
        if end == End::Failed {
            self.message = problem;
        }
    }

    /// Whether there is nothing on screen but the video. That is so if the user wants it, or if the page has no place
    /// for it.
    fn fills_screen(&self) -> bool {
        let has_keys = matches!(self.mode, Mode::Play);
        self.show.as_ref().is_some_and(|show| {
            let is_homeless = || {
                let is_late = show.start.elapsed() >= PLACE_PATIENCE;
                !show.has_place && (show.element.is_none() || is_late)
            };
            let has_picture = show.state().has_picture == Some(true);
            has_keys && has_picture && (show.is_whole || is_homeless())
        })
    }

    /// Finds the place for the video that plays. `place` is where the page has it on screen, as a picture on the list of
    /// the page with that many columns and rows.
    pub(super) fn hang_show(&mut self, place: Option<(Id, (u32, u32))>, hung: &mut Hung) {
        let fills_screen = self.fills_screen();
        let page = self.page();
        let (Some(show), Some(cell)) = (&mut self.show, self.gallery.cell()) else {
            return;
        };
        let place = place.filter(|_| page.is_some_and(|page| show.is_on(&page)));
        show.has_place |= place.is_some();
        let (print, cells) = if fills_screen {
            let most = |cells: usize| (cells as u32).min(film::LARGEST);
            (None, (most(self.cols), most(self.rows)))
        } else if let Some((print, cells)) = place {
            (Some(print), cells)
        } else {
            return show.lie_down();
        };
        show.wake();
        let size = pixels(cells, cell);
        let is_same = |it: &&Picture| (it.cells, it.size) == (cells, size);
        let id = match show.picture.as_ref().filter(is_same) {
            Some(picture) => picture.id,
            None => {
                let id = self.gallery.open_screen(cells, size);
                let picture = Picture { id, cells, size };
                show.old
                    .extend(show.picture.replace(picture).map(|it| it.id));
                show.inside.resize(size);
                id
            }
        };
        match print {
            Some(print) => hung.add_film(print, id),
            None => hung.fill_screen(id, cells),
        }
    }

    /// Sends the frames to where the video is now, after the terminal has learned about that. Gives what it has to know
    /// after that.
    pub(super) fn direct_show(&mut self) -> String {
        let Some(show) = &mut self.show else {
            return String::new();
        };
        let picture = show.picture.as_ref().filter(|_| show.rest.is_none());
        show.inside.show_in(picture.map(|picture| picture.id));
        for id in show.old.drain(..) {
            self.gallery.close_screen(id);
        }
        self.gallery.take_news()
    }

    /// How long nothing has to be done about the video.
    pub(super) fn show_pause(&self) -> Option<Duration> {
        let show = self.show.as_ref()?;
        let left = |since: Instant, most: Duration| most.checked_sub(since.elapsed());
        let place = left(show.start, PLACE_PATIENCE).filter(|_| !show.has_place);
        let rest = left(show.seen, REST).filter(|_| show.rest.is_none());
        [place, rest].into_iter().flatten().min()
    }

    /// Gives the keys to the player. Tells whether there is one.
    pub(super) fn take_player(&mut self) -> bool {
        if self.show.is_some() {
            self.mode = Mode::Play;
        }
        self.show.is_some()
    }

    pub(super) fn play_key(&mut self, key: KeyEvent) -> Flow {
        let is_plain = !(key.modifiers).intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        self.mode = Mode::Play;
        let Some(show) = self.show.as_mut().filter(|_| is_plain) else {
            return self.page_key(key);
        };
        let volume = show.state().volume;
        match key.code {
            KeyCode::Char(' ') => show.toggle(),
            KeyCode::Left => show.inside.skip(-SKIP),
            KeyCode::Right => show.inside.skip(SKIP),
            KeyCode::Up => show.inside.set_volume(volume + LOUDER),
            KeyCode::Down => show.inside.set_volume(volume - LOUDER),
            KeyCode::Char('m') => show.inside.mute(!show.state().is_muted),
            KeyCode::Char('f') if show.state().has_picture == Some(true) => {
                show.is_whole = !show.is_whole;
            }
            KeyCode::Char('f') => {}
            KeyCode::Char('w') => self.move_to_window(),
            KeyCode::Char('x') => self.end_show(),
            KeyCode::Esc => {
                show.is_whole = false;
                self.mode = Mode::Normal;
            }
            _ => return self.page_key(key),
        }
        self.follow_show(None);
        Flow::Continue
    }

    /// Does what a key does on the page, because the player has nothing to do with it. It gets the next one again.
    fn page_key(&mut self, key: KeyEvent) -> Flow {
        self.mode = Mode::Normal;
        let flow = self.normal_key(key);
        if matches!(self.mode, Mode::Normal) {
            self.take_player();
        }
        flow
    }

    /// Goes on with the video in a window.
    fn move_to_window(&mut self) {
        let Some(show) = &self.show else { return };
        let (video, time) = (show.video.clone(), show.state().time);
        match self.player.play(&video, time) {
            Ok(()) => {
                self.end_show();
                self.message = Some(format!("Playing {} in mpv", video.name()));
            }
            Err(message) => self.message = Some(message),
        }
    }

    /// Stops the video or lets it go on if the user has clicked on it. Tells whether they have.
    pub(super) fn click_show(&mut self, Place { row, col }: Place) -> bool {
        let can_see = matches!(self.mode, Mode::Normal | Mode::Play | Mode::Select);
        if row >= self.rows || !can_see {
            return false;
        }
        let top = self.top();
        let is_hit = self.fills_screen()
            || self
                .show
                .as_ref()
                .zip(self.page())
                .is_some_and(|(show, page)| {
                    let page = page.borrow();
                    let print = page.painting.grid.print_at(top + row, col);
                    let print = print.and_then(|print| page.painting.print(print));
                    show.has_place && print.is_some_and(|(_, print)| print.is_screen)
                });
        if let Some(show) = self.show.as_mut().filter(|_| is_hit) {
            show.toggle();
            self.leave_mode();
            self.mode = Mode::Play;
        }
        is_hit
    }

    /// Goes to a part of the video, from 0 to 1.
    pub(super) fn go_to_part(&mut self, part: f64) {
        if let Some(show) = &mut self.show {
            show.inside.go_to(part);
        }
    }

    /// What the status bar says about something that plays while the page has the keys.
    pub(super) fn show_text(&self) -> Option<String> {
        const LONGEST: usize = 20;
        let show = self.show.as_ref()?;
        let is_here = self.page().is_some_and(|page| show.is_on(&page));
        let progress = show.progress();
        Some(match is_here {
            true => format!(" {progress} "),
            false => format!(
                " {} {progress} ",
                shorten_middle(&show.video.name(), LONGEST)
            ),
        })
    }

    /// The status bar while the player has the keys.
    pub(super) fn show_status(&self) -> Option<Status> {
        /// The bar for the time has at least so many cells, and at most so many.
        const BAR: (usize, usize) = (10, 60);
        let show = self.show.as_ref()?;
        let state = show.state();
        let right = match state.is_muted {
            true => " Muted ".to_owned(),
            false => format!(" Volume {:.0}% ", state.volume),
        };
        let space = self.cols.saturating_sub(width(&right));
        let name = show.video.name();
        let start = match state.time {
            Some(_) => format!(" {}  ", show.progress()),
            None if show.video.is_page => " mpv looks for a video on this page  ".into(),
            None => format!(" Loading {name}  "),
        };
        let needs = |help: &str| match help {
            "" => 0,
            help => width(help) + 4,
        };
        let has_bar = state.time.is_some() && state.length.is_some();
        let least = if has_bar { BAR.0 + 2 } else { 0 };
        let left = space.saturating_sub(width(&start));
        let help = (HELP.iter()).find(|help| needs(help) + least <= left);
        let help = help.copied().unwrap_or_default();
        let mut left_over = left.saturating_sub(needs(help));
        // The name is the first thing that is left out.
        let name = match state.time {
            Some(_) if left_over >= least + width(&name) + 2 => format!("{name}  "),
            _ => String::new(),
        };
        left_over -= width(&name);
        let cells = left_over.saturating_sub(2).min(BAR.1);
        let part = state
            .time
            .zip(state.length)
            .map(|(time, length)| time / length);
        let part = part.filter(|_| cells >= BAR.0);
        let bar = part.map(|part| {
            let done = (part.clamp(0.0, 1.0) * cells as f64).round() as usize;
            "━".repeat(done) + &"─".repeat(cells - done) + "  "
        });
        let bar_start = width(&start) + width(&name);
        let help = match help {
            "" => String::new(),
            help => format!("({help})"),
        };
        // The help is found by the two spaces before it.
        let text = format!("{start}{name}{}{help}", bar.as_deref().unwrap_or_default());
        Some(Status {
            left: fit(&text, space),
            right: fit(&right, self.cols - space),
            keys: (0, String::new()),
            bar: bar.map(|_| bar_start..bar_start + cells),
        })
    }
}

/// Waits for news from the player, or forever if nothing plays.
pub async fn show_news(show: Option<&mut Show>) -> Option<End> {
    match show {
        Some(show) => show.inside.news().await,
        None => std::future::pending().await,
    }
}

/// What writes to the terminal of the user.
pub fn terminal_out() -> Out {
    Arc::new(|text| {
        use std::io::Write;
        let mut out = io::stdout().lock();
        // If nobody sees it any more, Ocelot is about to end.
        let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    })
}

#[cfg(test)]
mod tests;
