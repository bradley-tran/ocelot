//! Shows pages with pictures to a terminal that draws these itself, and compares what one would see there with the
//! pictures.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::mpsc::Receiver;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use flate2::read::ZlibDecoder;
use image::{ImageFormat, Pixel, Rgba, RgbaImage};
use tokio::runtime::Runtime;

use super::live_tests::Session;
use super::*;
use crate::cell_font::{char_width, is_mark};
use crate::gallery::{MOST, number_of};
use crate::terminal::{Films, Skills};
use crate::tests::serve_with;

/// Pixels of a cell. With this size, a pixel of the page is one of the terminal.
pub const CELL: (usize, usize) = (8, 16);
/// The color of cells that do not show a picture of the terminal.
pub const NOTHING: [u8; 3] = [1, 2, 3];

/// Which terminal the tests use that do not say so. `tools/tests.sh` also runs them in the others.
fn usual_terminal() -> Skills {
    match std::env::var("OCELOT_TEST_TERMINAL").as_deref() {
        Ok("ghostty") => Skills::GHOSTTY,
        Ok("rio") => Skills::RIO,
        _ => Skills::KITTY,
    }
}

/// Knows what Ocelot needs of Kitty and of terminals that are like it, and only that.
pub struct Kitty {
    skills: Skills,
    /// How many bytes of pictures it can have.
    room: usize,
    pictures: HashMap<u32, Shown>,
    /// The colors that it can lay over something else, and the sizes of their pictures.
    markers: HashMap<u32, (Rgba<u8>, (u32, u32))>,
    /// What is on its way: the keys of its first command, and its base64 letters until now.
    coming: Option<(HashMap<String, String>, String)>,
}

struct Shown {
    /// All of its frames, and how long each of them takes. Most only have one.
    frames: Vec<(RgbaImage, u32)>,
    /// Whether it has more frames, or will get them soon. Only these are packed.
    is_film: bool,
    /// The frame that one sees now.
    at: usize,
    /// How often it starts again after it has begun to move, which can be never. Nothing if it stands still.
    turns: Option<u32>,
    cols: usize,
    rows: usize,
}

impl Kitty {
    pub fn new(skills: Skills) -> Self {
        Self {
            skills,
            room: MOST,
            pictures: HashMap::new(),
            markers: HashMap::new(),
            coming: None,
        }
    }

    fn hear(&mut self, commands: &str) {
        for command in commands.split_terminator("\x1b\\") {
            let command = command.strip_prefix("\x1b_G").expect(command);
            let (keys, text) = command.split_once(';').unwrap_or((command, ""));
            let keys: HashMap<_, _> = keys
                .split(',')
                .map(|it| it.split_once('=').unwrap())
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect();
            let action = keys.get("a").map(String::as_str);
            if let Some("d" | "a") = action {
                assert!(self.coming.is_none() && text.is_empty() && keys["q"] == "2");
                match action {
                    Some("d") => {
                        assert_eq!(keys["d"], "I");
                        let id = keys["i"].parse().unwrap();
                        assert!(self.pictures.remove(&id).is_some());
                    }
                    _ => self.control(&keys),
                }
                continue;
            }
            // Each part of a frame has to say that it is one.
            let is_frame = action == Some("f");
            assert!(!is_frame || self.skills.films != Films::Never);
            assert!(text.len() <= 4096 && text.len().is_multiple_of(4));
            match &mut self.coming {
                None => self.coming = Some((keys.clone(), text.to_owned())),
                Some((first, letters)) => {
                    assert_eq!(first["a"] == "f", is_frame);
                    assert_eq!(keys.len(), 1 + usize::from(is_frame));
                    letters.push_str(text);
                }
            }
            if keys["m"] == "0" {
                let (keys, text) = self.coming.take().unwrap();
                self.take(&keys, &text);
            }
        }
        for (is_film, most) in [(false, self.room), (true, 1 << 20)] {
            let pictures = self.pictures.values();
            let pictures = pictures.filter(|it| it.is_film == is_film);
            // The changes in the frames are smaller, but only counted here if the terminal makes whole frames of them.
            let count = |it: &Shown| match self.skills.films {
                Films::Whole => it.frames.len(),
                _ => 1,
            };
            let weight: usize = pictures.map(|it| it.frames[0].0.len() * count(it)).sum();
            assert!(weight <= most);
        }
    }

    /// Has a picture move or stand still.
    fn control(&mut self, keys: &HashMap<String, String>) {
        let number = |key: &str| keys.get(key).map(|it| it.parse::<u32>().unwrap());
        let shown = self.pictures.get_mut(&number("i").unwrap()).unwrap();
        if let Some(millis) = number("z") {
            shown.frames[number("r").unwrap() as usize - 1].1 = millis;
        }
        if let Some(frame) = number("c") {
            shown.at = frame as usize - 1;
        }
        match number("s") {
            Some(1) => shown.turns = None,
            Some(3) => {
                assert!(shown.frames.iter().all(|(_, millis)| *millis > 0));
                shown.turns = Some(match number("v").unwrap() {
                    0 => panic!("this does nothing"),
                    1 => u32::MAX,
                    count => count - 2,
                });
            }
            other => assert_eq!(other, None),
        }
    }

    /// Takes the pixels of a new picture or of another frame.
    fn take(&mut self, keys: &HashMap<String, String>, text: &str) {
        let number = |key: &str| keys[key].parse::<u32>().unwrap();
        assert_eq!([&keys["q"], &keys["f"]], ["2", "32"]);
        let mut bytes = BASE64.decode(text).unwrap();
        if let Some(packed) = keys.get("o") {
            assert_eq!(packed, "z");
            let mut unpacked = Vec::new();
            ZlibDecoder::new(&bytes[..])
                .read_to_end(&mut unpacked)
                .unwrap();
            bytes = unpacked;
        }
        let (id, width, height) = (number("i"), number("s"), number("v"));
        assert_eq!(bytes.len(), (width * height * 4) as usize);
        let pixels = RgbaImage::from_raw(width, height, bytes).unwrap();
        if keys["a"] == "f" {
            assert_eq!(keys["X"], "1");
            let shown = self.pictures.get_mut(&id).unwrap();
            // The rest is as in the frame before.
            assert_eq!(number("c") as usize, shown.frames.len());
            let mut frame = shown.frames.last().unwrap().0.clone();
            for (x, y, color) in pixels.enumerate_pixels() {
                frame.put_pixel(number("x") + x, number("y") + y, *color);
            }
            shown.frames.push((frame, number("z")));
            return;
        }
        if keys["a"] == "t" {
            let color = *pixels.get_pixel(0, 0);
            assert!(pixels.pixels().all(|pixel| *pixel == color));
            self.markers.insert(id, (color, (width, height)));
            return;
        }
        assert_eq!([&keys["a"], &keys["U"]], ["T", "1"]);
        assert!(!keys.contains_key("o") || self.skills.films != Films::Never);
        let shown = Shown {
            frames: vec![(pixels, 0)],
            is_film: keys.contains_key("o"),
            at: 0,
            turns: None,
            cols: number("c") as usize,
            rows: number("r") as usize,
        };
        assert!(self.pictures.insert(id, shown).is_none());
    }

    /// Lets all pictures that move go on by a frame.
    pub fn tick(&mut self) {
        for shown in self.pictures.values_mut() {
            let next = (shown.at + 1) % shown.frames.len();
            shown.at = match &mut shown.turns {
                None => shown.at,
                Some(0) if next == 0 => shown.at,
                Some(turns) => {
                    *turns -= u32::from(next == 0);
                    next
                }
            };
        }
    }

    /// How many pictures have more than one frame, and how long these take in all.
    pub fn films(&self) -> (usize, u32) {
        let films = self.pictures.values().filter(|it| it.is_film);
        let times = films
            .clone()
            .flat_map(|it| it.frames.iter().map(|(_, millis)| millis));
        (films.count(), times.sum())
    }

    /// What one sees of a frame. Only cells with pictures count. Letters do not cover anything here, so that one
    /// can compare what is behind them.
    fn look(&self, viewer: &Viewer, frame: &str) -> RgbaImage {
        let size = [viewer.cols * CELL.0, viewer.height * CELL.1].map(|side| side as u32);
        let [r, g, b] = NOTHING;
        let mut screen = RgbaImage::from_pixel(size[0], size[1], Rgba([r, g, b, 255]));
        let (mut row, mut col) = (0, 0);
        let (mut fg, mut bg) = ([0; 3], [0; 3]);
        let mut grounds = HashMap::new();
        let mut behind: HashMap<_, Behind> = HashMap::new();
        let (mut marks, mut underlays) = (Vec::new(), Vec::new());
        let mut rest = frame;
        while let Some(c) = rest.chars().next() {
            rest = &rest[c.len_utf8()..];
            if let Some(command) = rest.strip_prefix("_G").filter(|_| c == '\x1b') {
                let (command, after) = command.split_once("\x1b\\").unwrap();
                rest = after;
                if command == "a=d,d=z,q=2,z=1" {
                    assert!(marks.is_empty());
                    continue;
                }
                if let Some(mark) = Marker::of(command, "1", (row, col)) {
                    marks.push(mark);
                    continue;
                }
                if command.starts_with("a=d") {
                    assert_eq!(command, "a=d,d=z,q=2,z=-1");
                    assert!(grounds.is_empty() && behind.is_empty());
                    continue;
                }
                if !self.skills.lays_behind {
                    underlays.push(Marker::of(command, "-1", (row, col)).unwrap());
                    continue;
                }
                let part = Behind::of(command, (row, col));
                let key = (part.id, part.number);
                assert!(behind.insert(key, part).is_none(), "{key:?}");
                continue;
            }
            if let Some(command) = rest.strip_prefix("]66;s=2").filter(|_| c == '\x1b') {
                let (command, after) = command.split_once("\x1b\\").unwrap();
                rest = after;
                let (keys, text) = command.split_once(';').unwrap();
                let count = keys.strip_prefix(":w=").map(|it| it.parse().unwrap());
                let count = 2 * count.unwrap_or(text.len());
                for cell in 0..2 * count {
                    grounds.insert((row + cell / count, col + cell % count), bg);
                }
                col += count;
                continue;
            }
            if c == '\x1b' {
                let end = rest.find(|c: char| c.is_ascii_alphabetic()).unwrap();
                let (command, after) = rest.split_at(end);
                let command = command.strip_prefix('[').unwrap();
                match after.as_bytes()[0] {
                    b'H' => {
                        let (y, x) = command.split_once(';').unwrap();
                        (row, col) = (
                            y.parse::<usize>().unwrap() - 1,
                            x.parse::<usize>().unwrap() - 1,
                        );
                    }
                    b'G' => col = command.parse::<usize>().unwrap() - 1,
                    b'C' => col += command.parse::<usize>().unwrap(),
                    b'm' => {
                        let numbers = command.split(';').map(|it| it.parse().unwrap_or(0));
                        let numbers: Vec<u32> = numbers.collect();
                        for (at, part) in numbers.windows(5).enumerate() {
                            let color = [part[2], part[3], part[4]].map(|part| part as u8);
                            match part[..2] {
                                [38, 2] if at != 0 => fg = color,
                                [48, 2] if at != 0 => bg = color,
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
                rest = &after[1..];
                continue;
            }
            if c != '\u{10EEEE}' {
                for x in col..col + char_width(c) {
                    grounds.insert((row, x), bg);
                    clear(&mut screen, (row, x));
                }
                col += char_width(c);
                continue;
            }
            let numbers: Vec<_> = rest.chars().take_while(|c| is_mark(*c)).collect();
            rest = &rest[numbers.iter().map(|mark| mark.len_utf8()).sum()..];
            let [in_row, in_col] = numbers[..] else {
                panic!("{numbers:?}")
            };
            let [in_row, in_col] = [in_row, in_col].map(|mark| number_of(mark).unwrap());
            let id = u32::from_be_bytes([0, fg[0], fg[1], fg[2]]);
            let place = (in_row as usize, in_col as usize);
            self.show(&mut screen, id, place, (row, col), bg);
            grounds.insert((row, col), bg);
            col += 1;
        }
        for part in behind.values() {
            for index in 0..part.count {
                let at = (part.at.0, part.at.1 + index);
                let place = (part.place.0, part.place.1 + index);
                self.show(&mut screen, part.id, place, at, grounds[&at]);
            }
        }
        // Each of them costs Rio a picture that is not the same. They lie under the page, where nobody sees them.
        assert!(self.skills.lays_behind || marks == underlays);
        for mark in marks {
            let (color, most) = self.markers[&mark.id];
            assert!(mark.cols.len() <= most.0 as usize && mark.rows.len() <= most.1 as usize);
            for (x, y) in mark
                .cols
                .flat_map(|x| mark.rows.clone().map(move |y| (x, y)))
            {
                screen.get_pixel_mut(x, y).blend(&color);
            }
        }
        screen
    }

    /// Draws the part of a picture that belongs into a cell.
    fn show(
        &self,
        screen: &mut RgbaImage,
        id: u32,
        (in_row, in_col): (usize, usize),
        (row, col): (usize, usize),
        ground: [u8; 3],
    ) {
        let shown = &self.pictures[&id];
        assert!(in_row < shown.rows && in_col < shown.cols);
        let pixels = &shown.frames[shown.at].0;
        // Those in the picture can be larger than those on screen.
        let along = |cell: usize, side: usize, place: usize, count: usize, all: u32| {
            ((cell * side + place) * all as usize / (count * side)) as u32
        };
        for y in 0..CELL.1 {
            for x in 0..CELL.0 {
                let place = [
                    along(in_col, CELL.0, x, shown.cols, pixels.width()),
                    along(in_row, CELL.1, y, shown.rows, pixels.height()),
                ];
                let Rgba([r, g, b, alpha]) = *pixels.get_pixel(place[0], place[1]);
                let mix = |over: u8, under: u8| {
                    let alpha = f32::from(alpha) / 255.0;
                    (f32::from(over) * alpha + f32::from(under) * (1.0 - alpha)).round() as u8
                };
                let color = [mix(r, ground[0]), mix(g, ground[1]), mix(b, ground[2]), 255];
                let place = [col * CELL.0 + x, row * CELL.1 + y].map(|it| it as u32);
                screen.put_pixel(place[0], place[1], Rgba(color));
            }
        }
    }
}

fn clear(screen: &mut RgbaImage, (row, col): (usize, usize)) {
    let [r, g, b] = NOTHING;
    for y in 0..CELL.1 {
        for x in 0..CELL.0 {
            let place = [col * CELL.0 + x, row * CELL.1 + y].map(|it| it as u32);
            screen.put_pixel(place[0], place[1], Rgba([r, g, b, 255]));
        }
    }
}

/// A color that lies over a part of the screen, in pixels.
#[derive(PartialEq)]
struct Marker {
    id: u32,
    cols: Range<u32>,
    rows: Range<u32>,
}

impl Marker {
    fn of(command: &str, height: &str, (row, col): (usize, usize)) -> Option<Self> {
        let keys = command.split(',').map(|it| it.split_once('=').unwrap());
        let keys: HashMap<_, _> = keys.collect();
        if (keys["a"], keys["z"]) != ("p", height) {
            return None;
        }
        assert_eq!([keys["q"], keys["C"]], ["2", "1"]);
        let number = |key: &str| keys[key].parse::<u32>().unwrap();
        let (left, top) = (number("X"), number("Y"));
        assert!(left < CELL.0 as u32 && top < CELL.1 as u32);
        let (x, y) = ((col * CELL.0) as u32 + left, (row * CELL.1) as u32 + top);
        Some(Self {
            id: number("i"),
            cols: x..x + number("w"),
            rows: y..y + number("h"),
        })
    }
}

/// A part of a picture between the background and the letters of some cells in a row.
struct Behind {
    id: u32,
    number: u32,
    /// The row and column where it starts, and the same in the picture.
    at: (usize, usize),
    place: (usize, usize),
    count: usize,
}

impl Behind {
    fn of(command: &str, at: (usize, usize)) -> Self {
        let keys: HashMap<_, _> = command
            .split(',')
            .map(|it| it.split_once('=').unwrap())
            .collect();
        assert_eq!(
            [keys["a"], keys["q"], keys["C"], keys["z"], keys["r"]],
            ["p", "2", "1", "-1", "1"]
        );
        let number = |key: &str| keys[key].parse::<usize>().unwrap();
        let [x, y, width, height, count] = ["x", "y", "w", "h", "c"].map(number);
        assert_eq!((width, height), (count * CELL.0, CELL.1));
        assert!(x % CELL.0 == 0 && y % CELL.1 == 0);
        Self {
            id: number("i") as u32,
            number: number("p") as u32,
            at,
            place: (y / CELL.1, x / CELL.0),
            count,
        }
    }
}

/// Uses Ocelot in such a terminal.
pub struct Show {
    pub session: Session,
    pub kitty: Kitty,
}

impl Show {
    /// Starts with 80x12 cells, where the page has one row less.
    pub fn new() -> Self {
        Self::like(usual_terminal())
    }

    /// The same in the usual terminal if it can do something, or else in Kitty.
    pub fn that(can: impl Fn(Skills) -> bool) -> Self {
        let usual = usual_terminal();
        Self::like(if can(usual) { usual } else { Skills::KITTY })
    }

    /// The same in a terminal that can do this.
    pub fn like(skills: Skills) -> Self {
        let mut viewer = Viewer::new(80, 12, Loader::forgetful());
        viewer
            .gallery
            .open_with((CELL.0 as u16, CELL.1 as u16), skills);
        let session = Session {
            runtime: Runtime::new().unwrap(),
            viewer,
        };
        Self {
            session,
            kitty: Kitty::new(skills),
        }
    }

    /// Lets the terminal keep so many bytes of pictures.
    pub fn set_room(&mut self, room: usize) {
        self.session.viewer.gallery.set_room(room);
        self.kitty.room = room;
    }

    /// A page with a body, and with a picture as `/picture`.
    pub fn of(body: &str, picture: &RgbaImage) -> Self {
        let mut show = Self::new();
        show.go(&serve_page(body, picture));
        show
    }

    /// The same in a terminal that can draw it behind a text.
    pub fn behind(body: &str, picture: &RgbaImage) -> Self {
        let mut show = Self::that(|it| it.lays_behind);
        show.go(&serve_page(body, picture));
        show
    }

    /// The same for a page that runs scripts.
    pub fn with_scripts(body: &str, picture: &RgbaImage) -> Self {
        let mut show = Self::new();
        let url = serve_page(body, picture);
        let sites = &show.session.viewer.loader.scripts.sites;
        lock(sites).set(&url, true).unwrap();
        show.go(&url);
        show
    }

    /// The same where titles have large letters.
    pub fn with_titles(body: &str, picture: &RgbaImage) -> Self {
        let mut show = Self::that(|it| it.lays_behind);
        show.session.viewer.has_large_titles = true;
        show.go(&serve_page(body, picture));
        show
    }

    /// What the page has as text.
    pub fn text(&self) -> String {
        let page = self.session.viewer.page().unwrap();
        page.borrow().painting.grid.to_text()
    }

    pub fn go(&mut self, url: &Url) {
        let _guard = self.session.runtime.enter();
        self.session.viewer.open(url.clone());
        drop(_guard);
        self.session.until("the page", |viewer| {
            let page = viewer.page();
            viewer.tab.loading.is_none()
                && page.is_some_and(|page| {
                    let page = page.borrow();
                    page.is_finished() && !page.is_waiting() && !page.is_stale()
                })
        });
    }

    /// Tells the terminal something outside of a frame.
    pub fn see_news(&mut self, news: &str) {
        self.kitty.hear(news);
    }

    /// What one sees once everything is there.
    pub fn see(&mut self) -> RgbaImage {
        loop {
            let hung = self.session.viewer.hang_pictures();
            self.kitty.hear(&self.session.viewer.gallery.take_news());
            if let Some(pause) = self.session.viewer.gallery.pause() {
                std::thread::sleep(pause);
                continue;
            }
            if !self.session.viewer.gallery.is_waiting() {
                let frame = self.session.viewer.frame_with(&hung);
                return self.kitty.look(&self.session.viewer, &frame);
            }
            let last = self.session.viewer.gallery.arrived();
            self.session
                .until("a picture", |viewer| viewer.gallery.arrived() > last);
        }
    }
}

pub fn serve_page(body: &str, picture: &RgbaImage) -> Url {
    serve_and_tell(body, picture).0
}

/// Also tells what was asked for.
fn serve_and_tell(body: &str, picture: &RgbaImage) -> (Url, Receiver<String>) {
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, ImageFormat::Png).unwrap();
    serve_file(body, "png", &png.into_inner())
}

/// The same with a file in a format that has this name.
pub fn serve_file(body: &str, format: &str, file: &[u8]) -> (Url, Receiver<String>) {
    let start = format!("200 OK\r\nContent-Type: image/{format}\r\n\r\n");
    let file = [start.as_bytes(), file].concat();
    let html = format!(
        "200 OK\r\nContent-Type: text/html\r\n\r\n<!doctype html>\
         <style>* {{ margin: 0 }} img, canvas, iframe {{ display: block; border: 0 }}</style>{body}"
    );
    let answer = move |request: &str| match request.contains("/picture") {
        true => file.clone(),
        false => html.clone().into_bytes(),
    };
    serve_with(answer)
}

/// A picture where all pixels near each other are different.
pub fn picture(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let mixed = x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503).rotate_left(9);
        let [r, g, b, _] = (mixed ^ (mixed >> 13)).to_be_bytes();
        Rgba([r, g, b, 255])
    })
}

/// Compares a part of the screen with a picture that has its corner at the given pixel. Both can be out of sight.
#[track_caller]
pub fn assert_shows(
    screen: &RgbaImage,
    picture: &RgbaImage,
    (left, top): (i64, i64),
    rows: Range<i64>,
) {
    let mut count = 0;
    for (x, y, color) in picture.enumerate_pixels() {
        let (x, y) = (i64::from(x) + left, i64::from(y) + top);
        let is_seen = rows.contains(&(y.div_euclid(CELL.1 as i64)));
        if is_seen && x >= 0 && x < i64::from(screen.width()) {
            assert_eq!(screen.get_pixel(x as u32, y as u32), color, "at {x}, {y}");
            count += 1;
        }
    }
    assert!(count > 0);
}

fn is_nothing(screen: &RgbaImage, col: usize, row: usize) -> bool {
    let place = ((col * CELL.0) as u32, (row * CELL.1) as u32);
    screen.get_pixel(place.0, place.1).0[..3] == NOTHING
}

#[test]
fn every_pixel_of_a_picture_can_be_seen() {
    let source = picture(160, 96);
    let mut show = Show::of("<p>Hi<img src=/picture><p>Bye", &source);
    let screen = show.see();
    assert_shows(&screen, &source, (0, 16), 0..11);
    assert!(is_nothing(&screen, 0, 0) && is_nothing(&screen, 20, 1) && is_nothing(&screen, 0, 7));
    // The terminal keeps it.
    show.kitty.hear("");
    let count = show.session.viewer.gallery.arrived();
    show.see();
    assert_eq!(show.session.viewer.gallery.arrived(), count);
}

#[test]
fn pictures_stay_sharp_while_the_user_scrolls() {
    // This one has more rows than a tile.
    let source = picture(80, 40 * 16);
    let mut show = Show::of("<p>1<p>2<img src=/picture><p>3", &source);
    for top in 0..32 {
        let screen = show.see();
        assert_shows(&screen, &source, (0, (2 - top) * 16), 0..11);
        show.session.press("j");
    }
    assert_eq!(show.session.viewer.gallery.arrived(), 2);
}

#[test]
fn pictures_in_areas_stay_sharp_while_these_scroll() {
    let source = picture(80, 20 * 16);
    let body = "<div style='height: 100vh'><p>Head<div style='height: 96px; overflow: auto'><p>1<p>2\
        <img src=/picture><p>3</div><p style='background: #eee'>After</div>";
    let mut show = Show::new();
    show.session.viewer.has_panes = true;
    show.go(&serve_page(body, &source));
    for scroll in 0..18 {
        let screen = show.see();
        assert_shows(&screen, &source, (0, (3 - scroll) * 16), 1..7);
        assert!(is_nothing(&screen, 0, 0) && is_nothing(&screen, 0, 7));
        show.session.press("j");
    }
    // The terminal has got it once.
    assert_eq!(show.session.viewer.gallery.arrived(), 1);
}

/// The part of a picture that is behind a header is still there, so the terminal does not need it again.
#[test]
fn headers_can_be_in_front_of_pictures() {
    let source = picture(80, 20 * 16);
    let body = "<header style='position: sticky; top: 0; background: white'>Head</header>\
        <img src=/picture><div style='height: 640px'></div>";
    let mut show = Show::new();
    show.session.viewer.has_panes = true;
    show.go(&serve_page(body, &source));
    show.see();
    for step in 1..12 {
        show.session.press(if step % 3 == 0 { "k" } else { "jj" });
        let top = show.session.viewer.top() as i64;
        let screen = show.see();
        assert_eq!(is_nothing(&screen, 0, 0), step % 3 == 0, "{step}");
        assert_shows(&screen, &source, (0, (1 - top) * 16), 1..5);
    }
    assert_eq!(show.session.viewer.gallery.arrived(), 1);
}

#[test]
fn texts_and_menus_can_cover_pictures() {
    let source = picture(160, 96);
    let body = "<div style='position: relative'><a href=/x><img src=/picture></a>\
        <b style='position: absolute; left: 16px; top: 32px; background: white'>label</b></div>";
    let mut show = Show::of(body, &source);
    let screen = show.see();
    for col in 0..20 {
        assert_eq!(is_nothing(&screen, col, 2), (2..7).contains(&col), "{col}");
    }
    assert_shows(&screen, &source, (0, 0), 0..2);
    assert_shows(&screen, &source, (0, 0), 3..6);
    // The letters to pick a link with are over the start of the picture.
    show.session.press("f");
    let screen = show.see();
    assert!(is_nothing(&screen, 0, 0) && !is_nothing(&screen, 5, 0));
}

#[test]
fn one_sees_through_clear_parts() {
    let mut source = picture(160, 96);
    for (x, _, color) in source.enumerate_pixels_mut() {
        color.0[3] = if x % 16 < 6 { 0 } else { 255 };
    }
    let mut show = Show::of("<body bgcolor=#102030><img src=/picture>", &source);
    let screen = show.see();
    for (_, _, color) in source.enumerate_pixels_mut() {
        if color.0[3] == 0 {
            *color = Rgba([0x10, 0x20, 0x30, 255]);
        }
    }
    assert_shows(&screen, &source, (0, 0), 0..6);
}

#[test]
fn pictures_get_the_size_that_the_page_wants() {
    // Each pixel becomes four, and each four pixels become one.
    let small = RgbaImage::from_fn(40, 24, |x, y| {
        let is_light = (x / 10 + y / 6) % 2 == 0;
        Rgba(if is_light {
            [250, 200, 90, 255]
        } else {
            [10, 20, 90, 255]
        })
    });
    for (factor, source) in [
        (4, small.clone()),
        (
            1,
            image::imageops::resize(&small, 640, 384, image::imageops::Nearest),
        ),
    ] {
        let mut show = Show::of("<img src=/picture width=160 height=96>", &source);
        let screen = show.see();
        for (x, y, color) in small.enumerate_pixels() {
            // Colors only mix at the edges.
            if (2..8).contains(&(x % 10)) && (2..4).contains(&(y % 6)) {
                assert_eq!(
                    screen.get_pixel(x * 4 + 1, y * 4 + 1),
                    color,
                    "{factor}: {x}, {y}"
                );
            }
        }
    }
}

#[test]
fn vector_pictures_and_filters_are_sharp_too() {
    let body = "<img width=80 height=64 src=\"data:image/svg+xml,\
        %3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 40 32'%3E\
        %3Crect width='40' height='32' fill='white'/%3E%3Crect x='10' y='5' width='.5' height='20'/%3E%3C/svg%3E\">\
        <img src=/picture style='filter: invert(1)'>";
    let mut source = picture(80, 64);
    let mut show = Show::of(body, &source);
    let screen = show.see();
    for (x, y, color) in screen
        .enumerate_pixels()
        .filter(|(x, y, _)| *x < 80 && *y < 64)
    {
        let is_line = x == 20 && (10..50).contains(&y);
        assert_eq!(color.0[0], if is_line { 0 } else { 255 }, "{x}, {y}");
    }
    for color in source.pixels_mut() {
        let [r, g, b, _] = color.0;
        color.0 = [255 - r, 255 - g, 255 - b, 255];
    }
    assert_shows(&screen, &source, (0, 64), 0..11);
}

/// Where something red is on screen: its left and top edge, its width and its height.
fn red(screen: &RgbaImage) -> Option<[u32; 4]> {
    let places = screen.enumerate_pixels();
    let places = places.filter(|(.., color)| color.0[0] > 200 && color.0[1] < 60);
    let places: Vec<_> = places.map(|(x, y, _)| (x, y)).collect();
    let [left, right] =
        [places.iter().min(), places.iter().max()].map(|it| it.map(|place| place.0));
    let (top, bottom) = (
        places.iter().map(|place| place.1).min()?,
        places.iter().map(|place| place.1).max()?,
    );
    Some([left?, top, right? + 1 - left?, bottom + 1 - top])
}

#[test]
fn icons_on_pictures_are_sharp() {
    let source = RgbaImage::from_fn(160, 96, |x, y| Rgba([x as u8, y as u8 * 2, 90, 255]));
    let sign = |style: &str, shape: &str| {
        format!(
            "<svg style='position: absolute; width: 32px; height: 32px; {style}' viewBox='0 0 32 32'>{shape}</svg>"
        )
    };
    let bar = "<rect x=6 y=11 width=21 height=3 fill=red />";
    let pillar = "<rect x=15 y=3 width=3 height=25 fill=lime />";
    let veil = "<div style='position: absolute; inset: 0; background: rgba(0, 0, 0, 0.5)'></div>";
    let places = [
        format!("<img src=/picture>{}", sign("left: 64px; top: 32px", bar)),
        format!(
            "<div style='position: absolute; inset: 0; background: url(/picture)'></div>{}",
            sign("left: 64px; top: 32px", bar)
        ),
        // Two of them lie on each other.
        format!(
            "<img src=/picture>{}{}",
            sign("left: 64px; top: 32px", pillar),
            sign("left: 64px; top: 32px", bar)
        ),
        // Something dark is over the picture, but not over the icon.
        format!(
            "<img src=/picture>{veil}{}",
            sign("left: 64px; top: 32px", bar)
        ),
        // Only a part of it is on the picture.
        format!("<img src=/picture>{}", sign("left: 144px; top: 32px", bar)),
    ];
    for (index, place) in places.iter().enumerate() {
        let body = format!(
            "<body bgcolor=#102030><div style='position: relative; width: 160px; height: 96px'>{place}</div>"
        );
        let screen = Show::of(&body, &source).see();
        let left = if index == 4 { 144 } else { 64 };
        assert_eq!(red(&screen), Some([left + 6, 43, 21, 3]), "{index}");
        for (x, y, color) in screen.enumerate_pixels().filter(|(.., y, _)| *y < 96) {
            let [r, g, b, _] = color.0;
            let is_icon = (r > 200 && g < 60) || (index == 2 && g > 250 && r == 0);
            let wanted = match source.get_pixel_checked(x, y) {
                Some(color) if !is_icon => color.0,
                _ => continue,
            };
            let wanted = if index == 3 {
                wanted.map(|part| part / 2)
            } else {
                wanted
            };
            let is_near = [r, g, b]
                .iter()
                .zip(wanted)
                .all(|(own, other)| own.abs_diff(other) <= 1);
            assert!(is_near, "{index}: {x}, {y}: {:?}, not {wanted:?}", color.0);
        }
    }
}

#[test]
fn icons_keep_their_shape() {
    let red_picture = RgbaImage::from_pixel(32, 32, Rgba([255, 0, 0, 255]));
    let icons = [
        "<svg viewBox='0 0 8 8'><rect width=8 height=8 fill=red /></svg>",
        "<img src=/picture>",
        "<i class=behind></i>",
        "<i class=cut></i>",
        "<span class=behind></span>",
        "<span class=cut></span>",
    ];
    for icon in icons {
        let shown = |left: u32, top: u32, size: u32| {
            let body = format!(
                "<style>\
                 svg, img, i, span::before {{ display: block; width: {size}px; height: {size}px }}\
                 span::before {{ content: '' }}\
                 i.behind, span.behind::before {{ background: url(/picture) center / contain no-repeat }}\
                 i.cut, span.cut::before {{ background: red; mask: url(/picture) center / contain no-repeat }}\
                 </style>\
                 <a href=/x aria-label='Search for things' style='position: absolute; left: {left}px; top: {top}px'>\
                 {icon}</a>"
            );
            let mut show = Show::of(&body, &red_picture);
            let screen = show.see();
            assert!(
                !show.text().contains("Search"),
                "{icon} {size}: {}",
                show.text()
            );
            red(&screen).unwrap_or_else(|| panic!("no icon: {icon}"))
        };
        assert_eq!(shown(16, 16, 16), [16, 16, 16, 16]);
        // These have more room than they need,
        assert_eq!(shown(16, 16, 24), [16, 20, 24, 24]);
        assert_eq!(shown(24, 20, 8), [24, 20, 8, 8]);
        // and these only have one row.
        assert_eq!(shown(16, 16, 22)[1..], [16, 16, 16]);
        assert_eq!(shown(16, 16, 10), [16, 16, 16, 16]);
    }
}

#[test]
fn icons_can_be_cut_out_of_a_color() {
    let see = |style: &str| {
        let body = format!(
            "<style>body {{ background: #eee }} i {{ position: absolute; left: 16px; top: 16px; width: 32px; height: 32px; \
             -webkit-mask: center / contain url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 4 4'%3E\
             %3Cpath d='M.5 .5h3v3h-3z'/%3E%3C/svg%3E\") }}</style><i style='{style}'></i>"
        );
        let mut show = Show::of(&body, &picture(8, 8));
        let screen = show.see();
        let at = |x, y| {
            let [r, g, b, _] = screen.get_pixel(x, y).0;
            [r, g, b]
        };
        [at(18, 18), at(32, 32), at(46, 46)]
    };
    let grey = [0xee; 3];
    assert_eq!(see("background: #f00"), [grey, [255, 0, 0], grey]);
    assert_eq!(
        see("color: #00f; background: currentColor"),
        [grey, [0, 0, 255], grey]
    );
    assert_eq!(
        see("background: linear-gradient(#0f0, #0f0) #f00"),
        [grey, [0, 255, 0], grey]
    );
    assert_eq!(see("background: #f008"), [grey, [0xf7, 0x6f, 0x6f], grey]);
    // Only what is there has pixels of its own.
    assert!(!see("").contains(&[255, 0, 0]));
}

#[test]
fn one_file_can_have_many_icons() {
    let mut sprite = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
    for (x, y, color) in sprite.enumerate_pixels_mut() {
        if (20..28).contains(&x) && (4..12).contains(&y) {
            *color = Rgba([255, 0, 0, 255]);
        }
    }
    let see = |picture: &RgbaImage, place: &str| {
        let body = format!(
            "<style>a {{ position: absolute; left: 16px; top: 16px; width: 16px; height: 16px; \
             background: url(/picture) {place} }}</style><a href=/x aria-label=Help></a>"
        );
        let mut show = Show::of(&body, picture);
        let screen = show.see();
        (red(&screen), show.text().contains("Help"))
    };
    assert_eq!(see(&sprite, "-16px 0"), (Some([20, 20, 8, 8]), false));
    // There is nothing in this part of it.
    assert_eq!(see(&sprite, "-32px 0"), (None, true));
    // The layout makes the box as high as a row, so it starts again there. Old pages have something else for browsers
    // that do not know vector pictures.
    let old = "0 0 / 14px 14px; background-image: linear-gradient(transparent, transparent), url(/picture); \
        background-size: 14px 14px; height: 14px";
    let half = RgbaImage::from_fn(14, 14, |x, _| {
        Rgba([255, 0, 0, if x < 7 { 255 } else { 0 }])
    });
    assert_eq!(see(&half, old), (Some([16, 16, 8, 16]), false));
    let cut = "; background: red; mask: url(/picture); width: 14px; height: 14px";
    let upper = RgbaImage::from_fn(14, 14, |_, y| Rgba([0, 0, 0, if y < 7 { 255 } else { 0 }]));
    assert_eq!(see(&upper, cut), (Some([16, 16, 16, 8]), false));
}

#[test]
fn low_logos_are_sharp() {
    let sprite = RgbaImage::from_fn(192, 64, |x, y| match (x, y) {
        (66..69, 2..30) => Rgba([255, 0, 0, 255]),
        (60..180, 0..32) => Rgba([255, 255, 255, 255]),
        _ => Rgba([0, 0, 0, 0]),
    });
    let see = |top: u32, text: &str| {
        let body = format!(
            "<a href=/x aria-label='Our shop' style='position: absolute; left: 16px; top: 16px; width: 96px; height: 32px; \
             background: url(/picture) -64px -{top}px'>{text}</a>"
        );
        let mut show = Show::behind(&body, &sprite);
        let screen = show.see();
        let words = show.text().replace(|c: char| !c.is_ascii(), "");
        (red(&screen), words.trim().to_owned())
    };
    let logo = Some([18, 18, 3, 28]);
    assert_eq!(see(0, ""), (logo, String::new()));
    // It stays where it is if there is a text in front of it.
    assert_eq!(see(0, "&nbsp; Sale"), (logo, "Sale".to_owned()));
    // There is nothing in this part of the file.
    assert_eq!(see(32, ""), (None, "Our shop".to_owned()));
}

#[test]
fn icons_make_room_for_texts() {
    let red_picture = RgbaImage::from_pixel(32, 32, Rgba([255, 0, 0, 255]));
    let see = |body: &str| {
        let body = format!("<style>img {{ display: inline }}</style>{body}");
        let mut show = Show::of(&body, &red_picture);
        let screen = show.see();
        (red(&screen), show.text())
    };
    // What says it in words can be read and copied.
    let (place, text) = see("<img src=/picture width=16 height=16 alt=ok> or not");
    assert_eq!((place, text.trim()), (None, "ok or not"));
    let (place, text) = see("<img src=/picture width=16 height=16 alt='It is fine'> or not");
    assert_eq!(
        (place, text.trim_end()),
        (Some([0, 0, 16, 16]), "   or not")
    );
    // Nothing that is there already gets covered.
    let over = "<p>some words</p><img src=/picture width=16 height=16 style='position: absolute; left: 16px; top: 0'>";
    let (place, text) = see(over);
    assert_eq!((place, text.trim()), (None, "some words"));
    // That is also true for what comes later.
    for look in [
        "background: url(/picture)",
        "background: red; mask: url(/picture)",
    ] {
        let icon = |left: u32| {
            see(&format!(
                "<i style='{look}; display: block; width: 16px; height: 16px'></i>\
                 <b style='position: absolute; left: {left}px; top: 0'>3</b>"
            ))
        };
        assert_eq!(icon(8).0, None);
        assert_eq!(icon(24).0, Some([0, 0, 16, 16]));
    }
    // Something too small to recognize is left out.
    let (place, _) = see("<img src=/picture width=4 height=4>");
    assert_eq!(place, None);
    // Pages can have a tiny picture for each state of a box.
    let (place, text) = see(
        "<label style='position: relative; padding-left: 24px'><input type=checkbox checked style='position: absolute; opacity: 0'>\
         <i style='position: absolute; left: 0; top: 0; width: 16px; height: 16px'><svg viewBox='0 0 8 8' width=16 height=16 \
         style='display: block'><rect width=8 height=8 fill=red /></svg></i>on</label>",
    );
    assert_eq!((place, text.trim()), (None, "■  on"));
}

#[test]
fn pictures_in_frames_are_sharp() {
    let source = picture(80, 96);
    let body = "<p>Out<img src=/picture><iframe width=320 height=128 srcdoc=\"<style>* { margin: 0 }</style>\
        <p>In<p><img src=/picture>\"></iframe>";
    let mut show = Show::of(body, &source);
    // The frame becomes as high as what is in it, so the page ends with the picture.
    show.session.until("the frame", |viewer| {
        let page = viewer.page().unwrap();
        let page = page.borrow();
        page.painting.prints.len() == 2 && page.painting.grid.height() == 14
    });
    for top in [0, 3] {
        let screen = show.see();
        assert_shows(&screen, &source, (0, (1 - top) * 16), 0..7 - top);
        assert_shows(&screen, &source, (0, (8 - top) * 16), 8 - top..11);
        show.session.press("jjjj");
    }
}

#[test]
fn the_terminal_never_has_too_many_pictures() {
    let source = picture(640, 160);
    let pictures: String = (0..12)
        .map(|at| format!("<p>{at}<img src=/picture?{at}>"))
        .collect();
    let mut show = Show::of(&pictures, &source);
    for step in 0..24 {
        // First down and then up again.
        let at = if step < 12 { step } else { 23 - step };
        show.session.viewer.scroll_to(at * 11);
        let screen = show.see();
        assert_shows(&screen, &source, (0, 16), 1..11);
    }
    assert!(show.session.viewer.gallery.arrived() > 12);
    let news = show.session.viewer.gallery.close();
    show.kitty.hear(&news);
    assert!(show.kitty.pictures.is_empty());
}

#[test]
fn pictures_fit_after_the_window_has_changed() {
    let source = picture(320, 96);
    let mut show = Show::of("<img src=/picture style='float: right'>", &source);
    let screen = show.see();
    assert_shows(&screen, &source, (320, 0), 0..6);
    let _guard = show.session.runtime.enter();
    show.session.viewer.event(Event::Resize(60, 9));
    show.session.viewer.fit_page();
    drop(_guard);
    show.session.until("the new layout", |viewer| {
        let page = viewer.page().unwrap();
        let page = page.borrow();
        page.painting.grid.cols == 60
    });
    let screen = show.see();
    assert_shows(&screen, &source, (160, 0), 0..6);
}

#[test]
fn no_text_can_look_like_a_picture() {
    let body = "<title>T\u{10EEEE}\u{305}\u{305}</title><p>a\u{10EEEE}\u{305}\u{305}b\
        <p>&#x10EEEE;&#x305;<input value='&#x10EEEE;x'><img src=/picture>";
    let source = picture(80, 32);
    let mut show = Show::of(body, &source);
    let screen = show.see();
    assert_shows(&screen, &source, (0, 32), 0..11);
    let hung = show.session.viewer.hang_pictures();
    let frame = show.session.viewer.frame_with(&hung);
    assert_eq!(frame.matches('\u{10EEEE}').count(), 20);
}

/// Draws `source` on a canvas or puts it there as an image, and gives a page with both.
const SCRIPTED: &str = "<p>Hi<img src=/picture><canvas id=c width=80 height=64></canvas><iframe srcdoc=\"\
    <style>* { margin: 0 }</style><img src=/picture><script>1</script>\" width=80 height=64></iframe><script>\
    let c = document.getElementById('c').getContext('2d'), image = document.images[0];\
    let draw = () => c.drawImage(image, 0, 0);\
    image.complete ? draw() : image.onload = draw;\
    document.onclick = () => {};\
    </script>";

#[test]
fn pages_with_scripts_have_sharp_pictures_too() {
    let source = picture(80, 64);
    let mut show = Show::with_scripts(SCRIPTED, &source);
    show.session.until("all pictures", |viewer| {
        let page = viewer.page().unwrap();
        let page = page.borrow();
        page.is_live() && page.painting.prints.len() == 3
    });
    for top in 0..3 {
        let screen = show.see();
        for start in [1, 5, 9] {
            assert_shows(&screen, &source, (0, (start - top) * 16), 0..11);
        }
        show.session.press("j");
    }
}

#[test]
fn canvases_are_sharp_when_they_stand_still() {
    let body = "<canvas id=c width=80 height=64></canvas><button id=b>Go</button><p id=p>0</p><script>\
        let c = document.getElementById('c').getContext('2d'), step = 0;\
        let draw = () => { c.fillStyle = `rgb(${step * 10}, 0, 200)`; c.fillRect(0, 0, 80, 64);\
            c.fillStyle = 'white'; c.fillRect(step, 0, 1, 64); };\
        draw();\
        document.getElementById('b').onclick = () => { let move = () => {\
            step++; draw(); if (step < 12) setTimeout(move, 30);\
            else document.getElementById('p').textContent = 'done'; }; move(); };</script>";
    let expected = |step: u32| {
        RgbaImage::from_fn(80, 64, |x, _| {
            let ground = Rgba([step as u8 * 10, 0, 200, 255]);
            if x == step { Rgba([255; 4]) } else { ground }
        })
    };
    let mut show = Show::with_scripts(body, &picture(1, 1));
    assert_shows(&show.see(), &expected(0), (0, 0), 0..4);
    show.session.pick("Go");
    show.session.until("done", |viewer| {
        viewer
            .page()
            .unwrap()
            .borrow()
            .painting
            .grid
            .to_text()
            .contains("done")
    });
    assert_shows(&show.see(), &expected(12), (0, 0), 0..4);
}

#[test]
fn round_corners_cut_off_pixels() {
    let source = picture(160, 160);
    let round = "border-radius: 50%";
    let plain = format!("<img src=/picture style='{round}'>");
    let inside = format!(
        "<div style='{round}; overflow: hidden; width: 160px; height: 160px'><img src=/picture></div>"
    );
    for body in [plain, inside] {
        let mut show = Show::of(&format!("<body bgcolor=#204060>{body}"), &source);
        let screen = show.see();
        let mut counts = [0; 3];
        for (x, y, color) in source.enumerate_pixels() {
            let (dx, dy) = (f64::from(x) - 79.5, f64::from(y) - 79.5);
            let seen = screen.get_pixel(x, y);
            match dx.hypot(dy) {
                ..79.2 => assert_eq!(seen, color, "{body}: {x}, {y}"),
                // Cells without anything of the picture are ordinary ones.
                80.8.. => {
                    assert!([[0x20, 0x40, 0x60], NOTHING].contains(&[seen[0], seen[1], seen[2]]))
                }
                _ => counts[0] += 1,
            }
            counts[1] += u32::from(seen.0[..3] == NOTHING);
            counts[2] += u32::from(seen.0[..3] == [0x20, 0x40, 0x60]);
        }
        assert!(
            counts[0] < 1200 && counts[1] > 0 && counts[2] > 500,
            "{counts:?}"
        );
    }
}

#[test]
fn shapes_cut_off_pixels() {
    let source = picture(160, 160);
    // How far a pixel is inside, or outside if it is less than zero.
    type Depth = fn(f64, f64) -> f64;
    let slanted: Depth = |x, y| (144.0 - 0.45 * x - y) / 1.1;
    let ring: Depth = |x, y| {
        let from_middle = (x - 80.0).hypot(y - 80.0);
        (from_middle - 40.0).min(70.0 - from_middle)
    };
    let round: Depth = |x, y| 64.0 - (x - 80.0).hypot(y - 64.0);
    let shapes = [
        ("polygon(0 0, 100% 0, 100% 45%, 0 90%)", slanted),
        ("circle(64px at 50% 40%)", round),
        (
            "path(evenodd, \"M10 80a70 70 0 1 0 140 0a70 70 0 1 0 -140 0z\
             M40 80a40 40 0 1 0 80 0a40 40 0 1 0 -80 0z\")",
            ring,
        ),
    ];
    for (shape, depth) in shapes {
        let cut = format!("clip-path: {shape}").replace('"', "&quot;");
        let plain = format!("<img src=/picture style=\"{cut}\">");
        let box_of = |style: &str| {
            format!("<div style=\"{cut}; {style}; width: 160px; height: 160px\"></div>")
        };
        for body in [plain, box_of("background: url(/picture)")] {
            let mut show = Show::of(&format!("<body bgcolor=#204060>{body}"), &source);
            let screen = show.see();
            let mut near = 0;
            for (x, y, color) in source.enumerate_pixels() {
                let seen = screen.get_pixel(x, y);
                match depth(f64::from(x) + 0.5, f64::from(y) + 0.5) {
                    0.8.. => assert_eq!(seen, color, "{shape}: {x}, {y}"),
                    ..-0.8 => {
                        let ground = [[0x20, 0x40, 0x60], NOTHING];
                        assert!(
                            ground.contains(&[seen[0], seen[1], seen[2]]),
                            "{shape}: {x}, {y}"
                        );
                    }
                    _ => near += 1,
                }
            }
            assert!((100..1500).contains(&near), "{near}");
        }
        // The curves of a path are not split in quite the same way everywhere.
        if shape.starts_with("path") {
            continue;
        }
        // The same one in another place has the same pixels.
        let boxes = box_of("background: url(/picture)").repeat(2);
        let mut show = Show::of(&format!("<p>{boxes}"), &source);
        show.see();
        assert_eq!(show.session.viewer.gallery.arrived(), 1);
    }
}

#[test]
fn clear_parts_are_dark_on_dark_pages_unless_the_picture_is() {
    let logo = |color: [u8; 3]| {
        RgbaImage::from_fn(80, 64, |x, _| {
            let [r, g, b] = color;
            Rgba([r, g, b, if x % 8 < 4 { 255 } else { 0 }])
        })
    };
    for (color, is_dark_behind) in [([200, 40, 40], true), ([20, 20, 30], false)] {
        let mut show = Show::new();
        show.session.viewer.is_dark = true;
        show.go(&serve_page("<p>Text<img src=/picture>", &logo(color)));
        let screen = show.see();
        assert_eq!(screen.get_pixel(1, 20).0[..3], color);
        let [behind, ..] = screen.get_pixel(5, 20).0;
        assert_eq!(behind < 60, is_dark_behind, "{color:?}: {behind}");
        assert!(behind < 60 || behind == 255);
    }
}

#[test]
fn dark_icons_become_light_on_dark_pages() {
    let drawn = "<svg style='display: block' width=80 height=64><path fill=currentColor d='M0 0h4v64h-4zM8 0h4v64h-4z'/></svg>";
    let cut = "<i style='display: block; width: 32px; height: 32px; background: currentColor; \
        mask: linear-gradient(#000, #000), \
        url(\"data:image/svg+xml,%3Csvg xmlns=%27http://www.w3.org/2000/svg%27 width=%2732%27 height=%2732%27%3E\
        %3Cpath d=%27M0 0h4v32h-4zM8 0h4v32h-4z%27/%3E%3C/svg%3E\"); mask-composite: intersect'></i>";
    let show = |icon: &str, rest: &str| {
        let body =
            format!("<p>Text<div style='margin: 0; width: 80px; background: {rest}'>{icon}</div>");
        let mut show = Show::new();
        show.session.viewer.is_dark = true;
        show.go(&serve_page(&body, &picture(8, 16)));
        let screen = show.see();
        [1, 6].map(|x| screen.get_pixel(x, 40).0[0])
    };
    for icon in [drawn, cut] {
        let colors = |rest: &str| show(icon, rest);
        let [shape, ground] = colors("#fff");
        assert!(shape > 200 && ground < 60, "{shape} on {ground}");
        // It stays dark if what is behind it does not change, or if it has other colors as well.
        let [shape, ground] = colors("rgb(200, 90, 90)");
        assert!(shape < 10 && ground == 200, "{shape} on {ground}");
        let [shape, ground] = colors("#fff; color: #c22");
        assert!(shape == 204 && ground < 60, "{shape} on {ground}");
    }
}

#[test]
fn drawings_on_light_sheets_become_dark_with_their_page() {
    let colors = |ground: &str, more: &str| {
        let body = format!(
            "<p>Text</p><canvas id=c width=160 height=128></canvas><script>const pen = c.getContext('2d');
            {ground}; pen.fillRect(16, 0, 2, 128); pen.fillStyle = '#c00'; pen.fillRect(80, 16, 16, 16); {more}</script>"
        );
        let mut show = Show::new();
        show.session.viewer.is_dark = true;
        let url = serve_page(&body, &picture(8, 16));
        let sites = &show.session.viewer.loader.scripts.sites;
        lock(sites).set(&url, true).unwrap();
        show.go(&url);
        let screen = show.see();
        [5, 17, 88].map(|x| {
            let [r, g, b, _] = screen.get_pixel(x, 40).0;
            [r, g, b]
        })
    };
    let paper = "pen.fillStyle = '#fff'; pen.fillRect(0, 0, 160, 128); pen.fillStyle = '#000'";
    // Many have nothing behind their lines.
    for ground in [paper, ""] {
        let [sheet, line, red] = colors(ground, "");
        assert!(sheet[0] < 60 && line == [237; 3], "{sheet:?} {line:?}");
        assert!(red[0] > 200 && red[1] < 60 && red[2] < 60, "{red:?}");
    }
    // This one is as uneven as a photo.
    let photo = "for (let i = 0; i < 4000; i++) { pen.fillStyle = `rgb(${i * 7 % 256}, ${i * 31 % 256}, ${i * 3 % 256})`;\
                 pen.fillRect(100 + i % 50, 40 + (i / 50 | 0), 1, 1); }";
    assert_eq!(colors(paper, photo), [[255; 3], [0; 3], [204, 0, 0]],);
}

#[test]
fn pages_choose_pictures_with_enough_pixels() {
    let body = "<img width=80 srcset='/picture?small 40w, /picture?middle 80w, /picture?large 160w' sizes=80px>";
    let source = picture(80, 32);
    for (cell, expected) in [
        (None, "small"),
        (Some((8, 16)), "middle"),
        (Some((12, 26)), "large"),
    ] {
        let mut show = Show::new();
        match cell {
            Some(cell) => show.session.viewer.gallery.open_with(cell, Skills::KITTY),
            None => show.session.viewer.gallery = Gallery::default(),
        }
        let (url, requests) = serve_and_tell(body, &source);
        show.go(&url);
        let asked: Vec<_> = requests
            .try_iter()
            .filter(|it| it.contains("/picture"))
            .collect();
        assert!(asked.len() == 1 && asked[0].contains(expected), "{asked:?}");
    }
}
