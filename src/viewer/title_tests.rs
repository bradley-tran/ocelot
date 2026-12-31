//! Shows pages with large titles to a terminal that can draw them, and looks at what one would see there.

use super::live_tests::Session;
use super::tests::{arrive, press};
use super::*;
use crate::cell_font::char_width;
use crate::grid::{Grid, Half, LineStart, Piece, Style};
use crate::tests::serve_with;

/// Knows what Ocelot needs of Kitty for texts, and only that.
struct Kitty {
    rows: Vec<Vec<Cell>>,
}

#[derive(Clone, PartialEq, Debug)]
struct Cell {
    /// Empty for the cells that a letter from another cell goes on in.
    text: String,
    /// How the letter looks, as the command for that.
    look: String,
    /// Where the letter starts and how many columns it has, if it is large.
    large: Option<((usize, usize), usize)>,
}

const BLANK: Cell = Cell {
    text: String::new(),
    look: String::new(),
    large: None,
};

impl Kitty {
    fn new(cols: usize, rows: usize) -> Self {
        let blank = Cell {
            text: " ".into(),
            ..BLANK
        };
        Self {
            rows: vec![vec![blank; cols]; rows],
        }
    }

    /// Empties a cell. A large letter in it is gone as a whole.
    fn empty(&mut self, row: usize, col: usize) {
        let large = self.rows[row][col].large;
        let ((top, left), count) = large.unwrap_or(((row, col), 1));
        let height = if large.is_some() { 2 } else { 1 };
        for row in &mut self.rows[top..top + height] {
            for cell in &mut row[left..left + count] {
                *cell = Cell {
                    text: " ".into(),
                    ..BLANK
                };
            }
        }
    }

    fn hear(&mut self, commands: &str) {
        let (mut row, mut col) = (0, 0);
        let mut look = String::new();
        let mut rest = commands;
        while let Some(c) = rest.chars().next() {
            if let Some(after) = rest.strip_prefix("\x1b]66;") {
                let (command, after) = after.split_once("\x1b\\").unwrap();
                rest = after;
                let (keys, text) = command.split_once(';').unwrap();
                assert!(!text.is_empty() && text.len() <= 4096);
                assert!(!text.contains(char::is_control), "{text:?}");
                let letters: Vec<(String, usize)> = match keys.strip_prefix("s=2:w=") {
                    Some(width) => vec![(text.into(), 2 * width.parse::<usize>().unwrap())],
                    None => {
                        assert!(keys == "s=2" && text.is_ascii());
                        text.chars().map(|c| (c.to_string(), 2)).collect()
                    }
                };
                for (text, count) in letters {
                    for row in row..row + 2 {
                        (col..col + count).for_each(|col| self.empty(row, col));
                    }
                    for (y, cells) in self.rows[row..row + 2].iter_mut().enumerate() {
                        for (x, cell) in cells[col..col + count].iter_mut().enumerate() {
                            let is_first = (x, y) == (0, 0);
                            *cell = Cell {
                                text: if is_first {
                                    text.clone()
                                } else {
                                    String::new()
                                },
                                look: look.clone(),
                                large: Some(((row, col), count)),
                            };
                        }
                    }
                    col += count;
                }
                continue;
            }
            rest = &rest[c.len_utf8()..];
            if c == '\x1b' {
                let end = rest.find(|c: char| c.is_ascii_alphabetic()).unwrap();
                let command = rest[..end].strip_prefix('[').unwrap();
                let numbers = || {
                    command
                        .split(';')
                        .map(|it| it.parse::<usize>().unwrap_or(1))
                };
                match rest.as_bytes()[end] {
                    b'H' => {
                        (row, col) = (numbers().next().unwrap() - 1, numbers().nth(1).unwrap() - 1);
                    }
                    b'C' => {
                        let count = numbers().next().unwrap();
                        let skipped = &self.rows[row][col..col + count];
                        // Nothing is left of the last frame.
                        assert!(skipped.iter().all(|cell| cell.large.is_some()));
                        col += count;
                    }
                    b'K' => (col..self.rows[row].len()).for_each(|col| self.empty(row, col)),
                    b'm' if command.starts_with('0') || command.is_empty() => {
                        look = command.into();
                    }
                    b'm' => look.push_str(command),
                    b'h' | b'l' => {}
                    other => panic!("{}", other as char),
                }
                rest = &rest[end + 1..];
                continue;
            }
            let width = char_width(c);
            if width == 0 {
                self.rows[row][col - 1].text.push(c);
                continue;
            }
            (col..col + width).for_each(|col| self.empty(row, col));
            for (at, cell) in self.rows[row][col..col + width].iter_mut().enumerate() {
                *cell = Cell {
                    text: if at == 0 { c.into() } else { String::new() },
                    look: look.clone(),
                    large: None,
                };
            }
            col += width;
        }
    }

    /// The screen as text. A large `a` has `a>` in its upper row and `^^` in the lower one.
    fn text(&self) -> Vec<String> {
        let row = |(y, row): (usize, &Vec<Cell>)| {
            let cells = row.iter().enumerate().map(|(x, cell)| match cell.large {
                Some(((top, _), _)) if top < y => "^",
                Some(((_, left), _)) if left < x => ">",
                _ => cell.text.as_str(),
            });
            cells.collect::<String>().trim_end().to_owned()
        };
        self.rows.iter().enumerate().map(row).collect()
    }
}

/// Uses Ocelot in such a terminal.
struct Show {
    viewer: Viewer,
    kitty: Kitty,
    frame: String,
}

impl Show {
    /// Shows a page on 40x9 cells, where it has eight rows.
    fn of(body: &str) -> Self {
        let mut viewer = Viewer::new(40, 9, Loader::forgetful());
        viewer.has_large_titles = true;
        let url = Url::parse("https://a.test/").unwrap();
        viewer.load(Request::get(url.clone()), Target::New, Reuse::Allowed);
        let html = format!("<style>* {{ margin: 0 }}</style>{body}");
        let page = Page::with_titles(url, html, (40, 8), true).unwrap();
        arrive(&mut viewer, page);
        Self {
            viewer,
            kitty: Kitty::new(40, 9),
            frame: String::new(),
        }
    }

    /// What one sees, without the status bar.
    #[track_caller]
    fn see(&mut self) -> Vec<String> {
        let frame = self.viewer.frame();
        self.kitty.hear(self.viewer.news_in(&frame, &self.frame));
        let mut fresh = Kitty::new(40, 9);
        fresh.hear(&frame);
        assert_eq!(self.kitty.text(), fresh.text(), "something is left");
        assert!(self.kitty.rows == fresh.rows);
        self.frame = frame;
        let mut rows = self.kitty.text();
        rows.truncate(8);
        rows.truncate(
            rows.iter()
                .rposition(|row| !row.is_empty())
                .map_or(0, |last| last + 1),
        );
        rows
    }

    fn press(&mut self, keys: &str) {
        press(&mut self.viewer, keys);
    }
}

#[test]
fn titles_have_large_letters() {
    let mut show = Show::of("<h1>One; 漢é</h1><p>Text<h2>Two</h2>");
    let expected = ["O>n>e>;>  漢>>>é>", "^^^^^^^^  ^^^^^^", "Text", "Two"];
    assert_eq!(show.see(), expected);
    // Terminals that cannot do that never hear of it, whatever a page says.
    show.viewer.has_large_titles = false;
    assert!(!show.viewer.frame().contains("\x1b]"));
}

#[test]
fn half_a_title_has_small_letters() {
    let rows: String = (0..9).map(|row| format!("<p>{row}")).collect();
    let mut show = Show::of(&format!("<h1>One</h1>{rows}<h1>Two</h1>{rows}"));
    let whole = show.see();
    assert_eq!(whole[..3], ["O>n>e>", "^^^^^^", "0"]);
    show.press("j");
    assert_eq!(show.see()[..2], ["O n e", "0"]);
    show.press("j");
    assert_eq!(show.see()[0], "0");
    // Its first row comes into sight before the second one.
    show.press("jj");
    assert_eq!(show.see()[6..], ["8", "T w o"]);
    show.press("j");
    assert_eq!(show.see()[6..], ["T>w>o>", "^^^^^^"]);
    show.press("kkkkk");
    assert_eq!(show.see(), whole);
}

#[test]
fn only_letters_under_something_are_small() {
    let mut show = Show::of("<h1><a href=/a>Link</a> <a href=/b>two</a></h1><p>Text");
    assert_eq!(show.see()[..2], ["L>i>n>k>  t>w>o>", "^^^^^^^^  ^^^^^^"]);
    show.press("f");
    let seen = show.see();
    assert_eq!(seen[..2], ["S i>n>k>  A w>o>", "L ^^^^^^  t ^^^^"]);
    // Only the letter that can be seen has a line under it.
    let is_underlined = |row: usize| show.kitty.rows[row][1].look.contains(";4;");
    assert_eq!([is_underlined(0), is_underlined(1)], [false, true]);
    show.press("\x1b");
    assert_eq!(show.see()[..2], ["L>i>n>k>  t>w>o>", "^^^^^^^^  ^^^^^^"]);
}

#[test]
fn found_and_selected_titles_stay_large() {
    let mut show = Show::of("<h1>One two</h1><p>Text");
    show.press("/tw\n");
    assert_eq!(show.see()[..2], ["O>n>e>  t>w>o>", "^^^^^^  ^^^^^^"]);
    for row in &show.kitty.rows[..2] {
        let marked = row.iter().take(14).map(|cell| cell.look != row[0].look);
        let marked: Vec<_> = marked.collect();
        assert_eq!(
            marked[..14],
            [[false; 8].as_slice(), &[true; 4], &[false; 2]].concat()
        );
    }
    // The cursor starts at what was found.
    show.press("Vvl");
    assert_eq!(show.see()[..2], ["O>n>e>  t>w>o>", "^^^^^^  ^^^^^^"]);
    show.press("y");
    assert_eq!(show.viewer.copied.take(), Some((Clip::Board, "tw".into())));
}

#[test]
fn boxes_in_front_of_a_title_cover_only_their_letters() {
    let cover = |place: &str| {
        let style = format!("position: absolute; background: red; {place}");
        let html = format!("<h1>Title</h1><p>Text<div style='{style}'>ab</div>");
        Show::of(&html).see()
    };
    assert_eq!(
        cover("left: 16px; top: 0"),
        ["T>abt>l>e>", "^^i ^^^^^^", "Text"]
    );
    assert_eq!(
        cover("left: 16px; top: 16px"),
        ["T>i t>l>e>", "^^ab^^^^^^", "Text"]
    );
    assert_eq!(
        cover("left: 24px; top: 0"),
        ["T> ab l>e>", "^^i t ^^^^", "Text"]
    );
}

#[test]
fn nothing_is_left_of_large_letters() {
    let part = |at: usize| {
        let options = "<option>First<option>Second<option>Third";
        format!(
            "<h1>Large <a href=/{at}>link {at}</a></h1><p>Text <a href=/x{at}>x</a>\
             <h1>And <mark style='background: #eee'>more</mark></h1>\
             <select><option>{at}{options}</select><h2>Small {at}</h2><input value=in{at}>"
        )
    };
    let body: String = (0..6).map(part).collect();
    let mut show = Show::of(&body);
    show.see();
    let steps = [
        "j", "j", "f", "\x1b", "j", "d", "/large\n", "n", "n", "k", "V", "vjjj", "\x1b", "G", "k",
        "f", "\x1b", "u", "o", "ab", "\x1b", "g", "j", "/more\n", "nnn", "j", "\x1b", "G", "g",
    ];
    for step in steps.iter().cycle().take(3 * steps.len()) {
        show.press(step);
        let rows = show.see();
        // Only titles that are partly out of sight have small letters.
        for row in rows.iter().take(7).skip(1) {
            assert!(!row.starts_with("L a") && !row.starts_with("A n"), "{row}");
        }
    }
    // Menus open over the titles below them.
    for turn in 0..4 {
        show.press("g");
        show.press(&"j".repeat(turn));
        show.press("f");
        show.see();
        let Mode::Hints(hints) = &show.viewer.mode else {
            panic!("no labels")
        };
        let page = show.viewer.page().unwrap();
        let has_menu = |label: &&Label| {
            let row = page.borrow().painting.grid.text_in(label.spot.row, 0..40);
            row.contains('▾')
        };
        let label = hints.labels.iter().find(has_menu).unwrap().text.clone();
        show.press(&label);
        assert!(matches!(show.viewer.mode, Mode::Choose(_)), "{turn}");
        assert!(show.see().join("\n").contains("Second"));
        show.press("\x1b");
        show.see();
    }
}

#[test]
fn halves_that_do_not_belong_together_are_harmless() {
    // As only the process of a page that has been taken over would send them.
    let mut seed = 7_u32;
    let mut roll = |count: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % count
    };
    for _ in 0..3000 {
        let mut grid = Grid::new(9, 4, [255; 3]);
        for _ in 0..roll(20) {
            let letters = ['a', 'b', ' ', '漢', '\u{301}', ';', '\\'];
            let piece = Piece {
                id: roll(2),
                line: LineStart::New,
                half: [None, Some(Half::Upper), Some(Half::Lower)][roll(3) as usize],
            };
            let style = Style {
                fg: [roll(2) as u8; 3],
                bg: [255; 3],
                bold: false,
                italic: false,
                underline: roll(2) == 0,
                strike: false,
            };
            let (col, row) = (i64::from(roll(9)), i64::from(roll(4)));
            let c = letters[roll(7) as usize];
            grid.put(col, row, c, style, None, piece);
            if roll(3) == 0 {
                // Its other half.
                let half = [Some(Half::Upper), Some(Half::Lower)][roll(2) as usize];
                grid.put(col, row + 1, c, style, None, Piece { half, ..piece });
            }
            if roll(6) == 0 {
                grid.fill(col..col + 1, row..row + 1, [0.0, 0.0, 1.0, 1.0]);
            }
        }
        assert!(grid.is_valid());
        let mut marked: Vec<Marked<'_>> = (0..4).map(|_| Marked::default()).collect();
        for marked in &mut marked {
            let start = roll(9) as usize;
            match roll(4) {
                0 => marked.add(start..start + 2, "\x1b[0;7m"),
                1 => marked.cover(start..start + 1),
                _ => {}
            }
        }
        let mut frame = String::new();
        for row in 0..4_usize {
            frame.push_str(&format!("\x1b[{};1H", row + 1));
            let marks = Marks {
                above: row.checked_sub(1).map(|row| &marked[row]),
                own: Some(&marked[row]),
                below: marked.get(row + 1),
            };
            grid.write_row_with(&mut frame, row, &marks, |_, _| None);
        }
        // This checks that every command is right, and that nothing is outside of the screen.
        let mut kitty = Kitty::new(9, 4);
        kitty.hear(&frame);
        for row in &kitty.rows {
            assert_eq!(row.len(), 9);
        }
    }
}

#[test]
fn titles_in_pages_with_scripts_and_in_frames_are_large_too() {
    let html = "200 OK\r\nContent-Type: text/html\r\n\r\n<!doctype html><style>* { margin: 0; border: 0 }</style>\
        <h1 id=t></h1><iframe width=320 height=64 srcdoc=\"<style>* { margin: 0 }</style><h1>In</h1><p>x\"></iframe>\
        <script>document.getElementById('t').textContent = 'By script'</script>";
    let (url, _requests) = serve_with(move |_: &str| html.as_bytes().to_vec());
    let mut session = Session::with(Loader::forgetful(), &url);
    session.viewer.has_large_titles = true;
    // It has asked for the page before that.
    session.viewer.open(url);
    let seen = |viewer: &Viewer| {
        let mut kitty = Kitty::new(viewer.cols, viewer.height);
        kitty.hear(&viewer.frame());
        kitty.text()
    };
    session.until("the titles", |viewer| {
        let rows = seen(viewer);
        rows[0] == "B>y>  s>c>r>i>p>t>" && rows[2] == "I>n>" && rows[4] == "x"
    });
}
