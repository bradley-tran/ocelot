use super::*;
use crate::tests::render;
use crate::wire;

const WHITE: Rgb = [255; 3];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const SEE_THROUGH: [f32; 4] = [0.0, 0.0, 1.0, 0.25];

fn style(grid: &Grid) -> Style {
    grid.blank.style
}

fn write(grid: &mut Grid, col: i64, row: i64, text: &str) {
    let (style, mut col) = (style(grid), col);
    for c in text.chars() {
        grid.put(col, row, c, style, None, Piece::default());
        col += char_width(c) as i64;
    }
}

fn texts(grid: &Grid) -> Vec<String> {
    (0..grid.height())
        .map(|row| grid.text_in(row, 0..grid.cols))
        .collect()
}

/// What the terminal gets for a row, without the colors.
fn text_of_row(grid: &Grid, row: usize) -> String {
    let mut out = String::new();
    grid.write_row(&mut out, row);
    let parts = out.split('\x1b').skip(1);
    parts.map(|part| part.split_once('m').unwrap().1).collect()
}

/// A grid that stores everything for each cell, which is simple but takes a lot of space.
struct Plain {
    blank: Look,
    rows: Vec<Vec<Cell>>,
}

impl Plain {
    fn new(cols: usize, rows: usize, blank: Look) -> Self {
        let cell = Cell {
            text: " ".into(),
            look: blank,
        };
        Self {
            blank,
            rows: vec![vec![cell; cols]; rows],
        }
    }

    /// The cells of an area. Wide letters that are only partly in it are gone when it gets new text.
    fn area(
        &mut self,
        cols: &Range<i64>,
        rows: &Range<i64>,
        has_new_text: bool,
    ) -> impl Iterator<Item = &mut Cell> {
        let height = self.rows.len() as i64;
        let rows = rows.start.clamp(0, height) as usize..rows.end.clamp(0, height) as usize;
        self.rows[rows].iter_mut().flat_map(move |cells| {
            let width = cells.len() as i64;
            let (start, end) = (cols.start.clamp(0, width), cols.end.clamp(0, width));
            let (start, end) = (start as usize, end as usize);
            if has_new_text && start < end {
                if cells[start].text.is_empty() {
                    cells[start - 1].text = " ".into();
                }
                if let Some(rest) = cells.get_mut(end).filter(|cell| cell.text.is_empty()) {
                    rest.text = " ".into();
                }
            }
            &mut cells[start..end]
        })
    }

    /// Checks that another grid has the same cells, and that it says the same about them.
    #[track_caller]
    fn check(&self, grid: &Grid) {
        assert!(grid.is_valid());
        let mut shown = grid.text_cells();
        for (row, cells) in self.rows.iter().enumerate() {
            let same = grid.cells(row);
            let texts = |cells: &[Cell]| -> Vec<String> {
                cells.iter().map(|cell| cell.text.clone()).collect()
            };
            assert_eq!(texts(&same), texts(cells));
            assert_eq!(grid.text_in(row, 0..cells.len()), texts(cells).concat());
            assert_eq!(text_of_row(grid, row), texts(cells).concat());
            for (col, (cell, same)) in cells.iter().zip(&same).enumerate() {
                let Cell { text, look } = cell;
                assert_eq!(same.look, *look, "{:?}", grid.rows[row]);
                let has_text = !matches!(text.as_str(), "" | " " | "▌");
                assert_eq!(grid.has_text(col as i64, row as i64), has_text);
                let is_blank = text.trim().is_empty() && look.image.is_none();
                assert_eq!(grid.is_blank(col..col + 1, row..row + 1), is_blank);
                if let Some(piece) = look.piece.filter(|_| !text.is_empty()) {
                    let shown = shown.next().unwrap();
                    assert_eq!((shown.row, shown.col, shown.piece), (row, col, piece));
                    assert_eq!(&shown.text().collect::<String>(), text);
                }
            }
            // There is no simpler way to store them.
            let runs = &grid.rows[row].runs;
            assert!(runs.windows(2).all(|two| two[0].look != two[1].look));
            assert!(runs.last().is_none_or(|run| run.look != self.blank));
        }
        assert!(shown.next().is_none());
    }

    fn put(&mut self, col: i64, row: i64, c: char, look: Look) {
        if char_width(c) == 0 {
            let cells = &mut self.rows[row as usize];
            let Some(mut col) = usize::try_from(col - 1).ok().filter(|c| *c < cells.len()) else {
                return;
            };
            while cells[col].text.is_empty() {
                col -= 1;
            }
            return cells[col].text.push(c);
        }
        let cols = col..col + char_width(c) as i64;
        if cols.start < 0 || cols.end as usize > self.rows[0].len() {
            return;
        }
        let mut text = c.to_string();
        let mut under = None;
        for cell in self.area(&cols, &(row..row + 1), true) {
            let under = *under.get_or_insert(cell.look);
            cell.text = std::mem::take(&mut text);
            cell.look = look;
            cell.look.behind = under.behind;
            let style = &mut cell.look.style;
            (style.fg, style.bg) = under.behind.set_apart(style.fg, under.style.bg);
        }
    }
}

/// Numbers that are the same in each run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as i64
    }

    /// Some places next to each other, which can be outside of the grid.
    fn range(&mut self, end: i64) -> Range<i64> {
        let start = self.roll(end + 4) - 2;
        start..start + self.roll(end)
    }
}

#[test]
fn storing_little_changes_nothing_about_the_cells() {
    const COLS: i64 = 12;
    const ROWS: i64 = 3;
    let mut dice = Dice(0x0ce1_0700);
    for _ in 0..300 {
        let mut grid = Grid::new(COLS as usize, ROWS as usize, WHITE);
        let blank = grid.blank;
        let mut plain = Plain::new(COLS as usize, ROWS as usize, blank);
        for _ in 0..40 {
            let (cols, rows) = (dice.range(COLS), dice.range(ROWS));
            let (col, row) = (dice.roll(COLS + 2) - 1, dice.roll(ROWS));
            let id = dice.roll(3) as Id;
            match dice.roll(14) {
                0 => {
                    let (color, bg) = [(RED, [255, 0, 0]), ([1.0; 4], WHITE)][id as usize % 2];
                    grid.fill(cols.clone(), rows.clone(), color);
                    for cell in plain.area(&cols, &rows, true) {
                        let style = Style {
                            bg,
                            underline: false,
                            strike: false,
                            ..cell.look.style
                        };
                        cell.text = " ".into();
                        cell.look = Look { style, ..blank };
                    }
                }
                1 => {
                    grid.color(cols.clone(), rows.clone(), SEE_THROUGH);
                    let cells = plain.area(&cols, &rows, false);
                    cells.for_each(|cell| cell.look.tint(SEE_THROUGH));
                }
                2 => {
                    grid.set_action(cols.clone(), rows.clone(), id);
                    let cells = plain.area(&cols, &rows, false);
                    cells.for_each(|cell| cell.look.action = Some(id));
                }
                3 => {
                    grid.set_image(cols.clone(), rows.clone(), id);
                    let cells = plain.area(&cols, &rows, false);
                    cells.for_each(|cell| cell.look.image = Some(id));
                }
                4 => {
                    let (cols, rows) = grid.inside(cols, rows);
                    grid.set_frame(cols.clone(), rows.clone(), id);
                    let cols = cols.start as i64..cols.end as i64;
                    let rows = rows.start as i64..rows.end as i64;
                    for cell in plain.area(&cols, &rows, true) {
                        cell.text = " ".into();
                        cell.look = Look {
                            frame: Some(id),
                            ..blank
                        };
                    }
                }
                5 => {
                    let (fg, bg) = ([id as u8; 3], [9; 3]);
                    grid.put_picture((col, row), '▌', [fg, bg], Behind::Picture, false);
                    for cell in plain.area(&(col..col + 1), &(row..row + 1), true) {
                        let style = Style {
                            fg,
                            bg,
                            ..blank.style
                        };
                        cell.text = "▌".into();
                        cell.look = Look {
                            style,
                            frame: None,
                            piece: None,
                            behind: Behind::Picture,
                            ..cell.look
                        };
                    }
                }
                6 => {
                    grid.miss_picture(cols.clone(), rows.clone());
                    for cell in plain.area(&cols, &rows, false) {
                        if cell.look.behind == Behind::Color {
                            cell.look.behind = Behind::Missing;
                        }
                    }
                }
                7 => {
                    let hides = id == 0;
                    let color = |col: usize| match (hides, col / 2 % 2) {
                        (true, 0) => RED,
                        (true, _) => [1.0; 4],
                        (_, 0) => SEE_THROUGH,
                        _ => [0.0; 4],
                    };
                    let (inside, _) = grid.inside(cols.clone(), rows.clone());
                    grid.shade(inside.clone(), row as usize, hides, color);
                    let rows = row..row + 1;
                    for (col, cell) in inside.zip(plain.area(&cols, &rows, hides)) {
                        if hides {
                            cell.text = " ".into();
                            cell.look.cover(color(col));
                        } else {
                            cell.look.tint(color(col));
                        }
                        if cell.look.behind == Behind::Color {
                            cell.look.behind = Behind::Shades;
                        }
                    }
                }
                _ => {
                    let letters = ['a', 'b', ' ', 'é', '漢', '字', '\u{301}', '\u{323}'];
                    let c = letters[dice.roll(letters.len() as i64) as usize];
                    let piece = Piece { id, goes_on: false };
                    let style = Style {
                        fg: [[0; 3], [0, 0, 90], WHITE][id as usize],
                        bold: id == 1,
                        underline: id == 2,
                        ..blank.style
                    };
                    grid.put(col, row, c, style, None, piece);
                    let look = Look {
                        style,
                        piece: Some(piece),
                        ..blank
                    };
                    plain.put(col, row, c, look);
                }
            }
            plain.check(&grid);
        }
    }
}

#[test]
fn small_pictures_can_be_taken_away_from_around_texts() {
    let mut grid = Grid::new(4, 1, [255; 3]);
    let (red, yellow) = ([255, 0, 0], [255, 255, 0]);
    for (col, behind) in [
        (0, Behind::Emblem),
        (1, Behind::Emblem),
        (2, Behind::Picture),
    ] {
        grid.put_picture((col, 0), '▌', [red, [0; 3]], behind, true);
    }
    write(&mut grid, 1, 0, "a");
    for col in 0..4 {
        grid.clear_emblem(col, 0, yellow);
    }
    assert_eq!(texts(&grid), [" a▌ "]);
    let backgrounds = [0, 2, 3].map(|col| grid.background(col, 0));
    assert_eq!(backgrounds, [yellow, [0; 3], [255; 3]]);
}

#[test]
fn cells_that_nothing_is_drawn_in_take_no_space() {
    let size = |cols, rows: i64| {
        let mut grid = Grid::new(cols, rows as usize, WHITE);
        for row in 0..rows {
            write(&mut grid, 0, row, "Some words of a long page");
        }
        wire::encode(&grid).len()
    };
    let narrow = size(100, 1000);
    assert!(narrow < 100_000, "{narrow}");
    assert!(size(1000, 1000) <= narrow + 1);

    let mut grid = Grid::new(1000, 1, WHITE);
    write(&mut grid, 0, 0, &format!("a{}", " ".repeat(999)));
    assert_eq!(grid.rows[0].letters, ['a']);
    write(&mut grid, 999, 0, "b");
    grid.fill(1..1000, 0..1, RED);
    assert_eq!(grid.rows[0].letters, ['a']);
}

#[test]
fn pages_can_be_much_longer_than_any_window() {
    let html = "<div style='height: 6400000px'>Start</div>End<br>of the page";
    let grid = render(html, 1000);
    assert_eq!(grid.height(), 400_002);
    let row = |row| grid.text_in(row, 0..12);
    let rows = [0, 399_999, 400_000, 400_001].map(row);
    let blank = " ".repeat(12);
    assert_eq!(
        rows,
        ["Start       ", &blank, "End         ", "of the page "]
    );
    // The process of a page with scripts has to send all of it.
    assert!(wire::encode(&grid).len() < wire::MAX_LENGTH / 50);
}

#[test]
fn grids_stay_the_same_when_they_are_sent() {
    let mut grid = Grid::new(12, 2, WHITE);
    grid.color(0..5, 0..1, SEE_THROUGH);
    write(&mut grid, 0, 0, "a漢e\u{301}\u{323}");
    grid.set_action(1..3, 0..1, 7);
    grid.collisions = 3;
    let sent = wire::encode(&grid);
    let got: Grid = wire::decode(&sent[4..]).unwrap();
    assert!(got.is_valid());
    assert_eq!(got.to_ansi(), grid.to_ansi());
    assert_eq!(texts(&got), ["a漢e\u{301}\u{323}        ", &" ".repeat(12)]);
    assert_eq!(got.action_at(0, 2), Some(7));
    assert_eq!((got.cols, got.height(), got.collisions), (12, 2, 3));
}

#[test]
fn covered_marks_are_not_put_back() {
    let mut grid = Grid::new(6, 1, WHITE);
    write(&mut grid, 0, 0, "a漢c");
    let texts_before = grid.mark(0..4, 0);
    assert_eq!(texts_before, ["a", "漢", "", "c"]);
    assert!(!grid.has_text(1, 0));
    assert!(grid.unmark(0..4, 0, texts_before));
    assert_eq!(texts(&grid), ["a漢c  "]);

    let texts_before = grid.mark(0..4, 0);
    write(&mut grid, 3, 0, "x");
    assert!(!grid.unmark(0..4, 0, texts_before));
    assert_eq!(texts(&grid), ["a漢x  "]);
}

#[test]
fn rows_that_do_not_fit_are_not_valid() {
    let valid = || {
        let mut grid = Grid::new(4, 1, WHITE);
        write(&mut grid, 0, 0, "漢e\u{301}");
        grid
    };
    assert!(valid().is_valid());
    type Change = fn(&mut Row);
    let wrong: [(&str, Change); 15] = [
        ("too many letters", |row| row.letters = vec!['a'; 5]),
        ("half a letter", |row| row.letters[1] = ' '),
        ("only the other half", |row| row.letters[0] = ' '),
        ("half a letter at the end", |row| {
            (row.letters, row.marks) = (vec!['漢'], Vec::new());
        }),
        ("a command", |row| row.letters[2] = '\x1b'),
        ("a mark of its own", |row| row.letters[2] = '\u{301}'),
        ("a change of direction", |row| row.letters[2] = '\u{202e}'),
        ("a soft hyphen", |row| row.letters[2] = '\u{ad}'),
        ("a letter as a mark", |row| row.marks[0].1 = 'x'),
        ("a command as a mark", |row| row.marks[0].1 = '\x07'),
        ("a mark without a letter", |row| row.marks[0].0 = 3),
        ("a mark in a letter", |row| row.marks[0].0 = 1),
        ("marks in the wrong order", |row| {
            row.marks.push((0, '\u{301}'))
        }),
        ("a run that is too long", |row| row.runs[0].end = 5),
        ("runs in the wrong order", |row| {
            row.runs.push(row.runs[0]);
        }),
    ];
    for (what, change) in wrong {
        let mut grid = valid();
        change(&mut grid.rows[0]);
        assert!(!grid.is_valid(), "{what}");
    }
}
