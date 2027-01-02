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

#[test]
fn joined_letters_do_not_move_what_comes_after_them() {
    let shown = |text: &str| {
        let grid = render(text, 12);
        let mut out = String::new();
        grid.write_row_with(&mut out, 0, &Marks::default(), |_, _| None);
        let parts = out.split('\x1b').skip(1);
        let parts = parts.map(|part| match part.split_once('m') {
            Some((code, text)) if !code.contains('G') => text.to_owned(),
            _ => format!("<{}", part.trim_start_matches('[').replace('G', ">")),
        });
        parts.collect::<String>()
    };
    // A heart is as wide as a letter, and as an emoji it is twice as wide.
    assert_eq!(shown("a ♥ b"), "a ♥ b       ");
    assert_eq!(shown("a ♥\u{FE0F} b"), "a   <3>♥\u{FE0F}<5> b      ");
    assert_eq!(shown("a ♥\u{FE0F}b"), "a   <3>♥\u{FE0F}<5>b       ");
    assert_eq!(shown("⌚\u{FE0E} b"), "  <1>⌚<3> b        ");
    // Terminals make one sign of these, or several.
    assert_eq!(shown("👍🏽 b"), "    <1>👍🏽<5> b      ");
    let family = "👨\u{200D}👩\u{200D}👧";
    assert_eq!(
        shown(&format!("{family} b")),
        format!("      <1>{family}<7> b    ")
    );
    assert_eq!(shown("क्ष b"), "  <1>क्ष<3> b        ");
    // Accents change nothing.
    assert_eq!(shown("e\u{301} กั b"), "e\u{301} กั b       ");
    // Files and other programs only get the text.
    assert_eq!(
        text_of_row(&render("a ♥\u{FE0F} b", 12), 0),
        "a ♥\u{FE0F} b      "
    );
    // What people copy or search for has no more spaces than the page.
    let hearts = render("♥\u{FE0F}♥\u{FE0F} b♥\u{FE0F}c", 12);
    let letters = hearts
        .text_cells()
        .map(|cell| (cell.col, cell.letter, cell.width()));
    assert_eq!(
        letters.collect::<Vec<_>>(),
        [
            (0, '♥', 2),
            (2, '♥', 2),
            (4, ' ', 1),
            (5, 'b', 1),
            (6, '♥', 2),
            (8, 'c', 1)
        ]
    );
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
                    grid.put_picture((col, row), '▌', [fg, bg], Behind::Picture, false, None);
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
                            cell.look.cover(color(col), None);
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
                    let piece = Piece {
                        id,
                        ..Piece::default()
                    };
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

/// Draws something in a random place.
fn draw(grid: &mut Grid, dice: &mut Dice) {
    let (cols, rows) = (dice.range(12), dice.range(3));
    let (col, row) = (dice.roll(14) - 1, dice.roll(3));
    let id = dice.roll(200) as Id;
    let shade = id as f32 / 200.0;
    match dice.roll(9) {
        0 => grid.fill(cols, rows, [shade, 0.5, 0.2, 1.0]),
        1 => grid.fill(cols, rows, [0.1, 0.5, shade, 0.7]),
        2 => grid.color(cols, rows, SEE_THROUGH),
        3 => grid.set_action(cols, rows, id),
        4 | 5 => {
            let c = ['▌', '\u{1fb0a}', ' '][id as usize % 3];
            let colors = [[id as u8; 3], [9, 99, 200 - id as u8]];
            let behind = [Behind::Picture, Behind::Emblem][id as usize % 2];
            grid.put_picture((col, row), c, colors, behind, id % 5 == 0, None);
        }
        _ => {
            let (mut col, piece) = (
                col,
                Piece {
                    id,
                    ..Piece::default()
                },
            );
            for c in [['a', 'b'], ['漢', '字'], ['e', '\u{301}'], ['x', ' ']][id as usize % 4] {
                let style = style(grid);
                grid.put(col, row, c, style, None, piece);
                col += char_width(c) as i64;
            }
        }
    }
}

#[test]
fn groups_let_through_what_was_there_before_them() {
    let mut dice = Dice(0x0ce1_0701);
    for turn in 0..2000 {
        let mut before = Grid::new(12, 3, WHITE);
        for _ in 0..dice.roll(12) {
            draw(&mut before, &mut dice);
        }
        let mut full = before.clone();
        let mut grid = before.clone();
        grid.start_group();
        let seed = dice.roll(1 << 40) as u64 + 1;
        let count = dice.roll(8);
        for grid in [&mut full, &mut grid] {
            let mut dice = Dice(seed);
            (0..count).for_each(|_| draw(grid, &mut dice));
        }
        let opacity = [1.0, 0.8, 0.6, 0.3, 0.1][turn % 5];
        grid.end_group(opacity, None);
        assert!(grid.is_valid() && grid.groups.is_empty());
        for row in 0..3 {
            let runs = &grid.rows[row].runs;
            assert!(runs.windows(2).all(|two| two[0].look != two[1].look));
            assert!(runs.last().is_none_or(|run| run.look != grid.blank));
            let [before, full, cells] = [&before, &full, &grid].map(|grid| grid.cells(row));
            for ((before, full), cell) in before.iter().zip(&full).zip(&cells) {
                let is_same = |a: &Cell, b: &Cell| (&a.text, a.look) == (&b.text, b.look);
                if opacity == 1.0 || is_same(before, full) {
                    assert!(is_same(cell, full), "{:?} {:?}", cell.look, full.look);
                    continue;
                }
                let is_text = |cell: &Cell| cell.look.piece.is_some();
                let is_plain = |cell: &Cell| is_text(cell) || cell.text == " ";
                if is_plain(before) && is_plain(full) && !full.look.behind.makes_room() {
                    let bg = mix(full.look.style.bg, before.look.style.bg, opacity);
                    assert_eq!(cell.look.style.bg, bg);
                }
                // What has been written last can be read.
                if is_text(full) && full.look.piece != before.look.piece {
                    assert_eq!((&cell.text, cell.look.piece), (&full.text, full.look.piece));
                } else if is_text(cell) {
                    assert!(opacity <= 0.5 || is_text(full));
                    assert_eq!(cell.look.piece, before.look.piece);
                    assert!([&before.text, &full.text].contains(&&cell.text));
                }
            }
        }
    }
}

#[test]
fn masks_leave_parts_of_groups() {
    let mut dice = Dice(0x3a5c_0911);
    let purposes = [
        Purpose::Fade,
        Purpose::Hint,
        Purpose::Shape(Behind::Emblem),
        Purpose::Shape(Behind::Picture),
    ];
    for turn in 0..2000 {
        let mut before = Grid::new(12, 3, WHITE);
        for _ in 0..dice.roll(12) {
            draw(&mut before, &mut dice);
        }
        let mut full = before.clone();
        let mut grid = before.clone();
        grid.start_group();
        let seed = dice.roll(1 << 40) as u64 + 1;
        let count = dice.roll(8);
        for grid in [&mut full, &mut grid] {
            let mut dice = Dice(seed);
            (0..count).for_each(|_| draw(grid, &mut dice));
        }
        // One for each cell, or for each row.
        let count = if turn % 3 == 0 { 3 } else { 36 };
        let shares = (0..count).map(|_| match dice.roll(5) {
            0 | 1 => [0.0; 6],
            2 | 3 => [1.0; 6],
            _ => std::array::from_fn(|_| dice.roll(5) as f32 / 4.0),
        });
        let shares: Vec<Share> = shares.collect();
        let purpose = purposes[turn % 4];
        let Some(mask) = Mask::new(0..12, 0..3, shares.clone(), purpose) else {
            assert!(shares.iter().all(|share| *share == [0.0; 6]));
            continue;
        };
        grid.end_group(1.0, Some(&mask));
        assert!(grid.is_valid() && grid.groups.is_empty());
        for row in 0..3 {
            let runs = &grid.rows[row].runs;
            assert!(runs.windows(2).all(|two| two[0].look != two[1].look));
            assert!(runs.last().is_none_or(|run| run.look != grid.blank));
            let [before, full, cells] = [&before, &full, &grid].map(|grid| grid.cells(row));
            let has_words = (before.iter().zip(&full)).any(|(before, full)| {
                let piece = full.look.piece;
                piece.is_some() && piece != before.look.piece && !matches!(&*full.text, " " | "")
            });
            for (col, cell) in cells.iter().enumerate() {
                let (before, full) = (&before[col], &full[col]);
                let share = shares[if count == 3 { row } else { row * 12 + col }];
                let is_narrow = before
                    .text
                    .chars()
                    .next()
                    .is_some_and(|c| char_width(c) == 1);
                let is_behind = purpose == Purpose::Hint && !has_words;
                if share == [1.0; 6] && !(is_behind && before.look.piece.is_some()) {
                    assert_eq!((&cell.text, cell.look.style), (&full.text, full.look.style));
                    let is_shape = |look: Look| purpose == Purpose::Shape(look.behind);
                    let is_plain = matches!(full.look.behind, Behind::Color | Behind::Shades);
                    let is_same = (&before.text, before.look) == (&full.text, full.look);
                    if matches!(purpose, Purpose::Shape(_)) && is_plain && !is_same {
                        assert!(is_shape(cell.look), "{:?}", cell.look);
                    } else if !is_same {
                        assert_eq!(cell.look.behind, full.look.behind);
                    }
                }
                // Texts are never hidden.
                let is_text = full.look.piece.is_some() && full.look.piece != before.look.piece;
                if share == [0.0; 6] && !is_text && is_narrow {
                    let style = |look: Look| (look.style, look.piece, look.behind);
                    assert_eq!(
                        (&cell.text, style(cell.look)),
                        (&before.text, style(before.look))
                    );
                }
                if is_text {
                    assert_eq!((&cell.text, cell.look.piece), (&full.text, full.look.piece));
                }
            }
        }
    }
}

#[test]
fn what_is_beside_a_mask_is_like_its_edge() {
    let shares = vec![[0.5; 6], [1.0; 6], [0.25; 6], [0.75; 6]];
    let mask = Mask::new(1..3, 1..3, shares, Purpose::Fade).unwrap();
    let opacity = |row| [0, 1, 2, 3].map(|col| mask.opacity(col, row));
    assert_eq!([0, 1].map(opacity), [[0.5, 0.5, 1.0, 1.0]; 2]);
    assert_eq!([2, 3].map(opacity), [[0.25, 0.25, 0.75, 0.75]; 2]);
    let mut grid = Grid::new(4, 4, WHITE);
    grid.start_group();
    grid.fill(0..4, 0..4, [0.0, 0.0, 0.0, 1.0]);
    grid.end_group(0.5, Some(&mask));
    let shades = |row| [0, 1, 2, 3].map(|col| grid.background(col, row)[0]);
    assert_eq!(
        [0, 3].map(shades),
        [[191, 191, 128, 128], [223, 223, 159, 159]]
    );
    assert!(mask.emblem().is_none());
    let shape = |behind| Mask::new(1..3, 0..1, vec![[1.0; 6]], Purpose::Shape(behind)).unwrap();
    assert_eq!(shape(Behind::Emblem).emblem(), Some((1..3, 0..1)));
    assert!(shape(Behind::Picture).emblem().is_none());
}

#[test]
fn blocks_that_are_text_are_no_picture() {
    let mut grid = Grid::new(4, 1, WHITE);
    let (colors, piece) = (
        [[9; 3], [99; 3]],
        Piece {
            id: 7,
            ..Piece::default()
        },
    );
    grid.put_picture((0, 0), '▌', colors, Behind::Picture, true, None);
    grid.put(1, 0, '▌', style(&grid), None, piece);
    grid.put(2, 0, ' ', style(&grid), None, piece);
    let blocks = grid.blocks(0, 0).unwrap();
    assert_eq!(
        blocks,
        std::array::from_fn(|block| [[9.0; 3], [99.0; 3]][block % 2])
    );
    assert_eq!(grid.blocks(1, 0), None);
    assert_eq!(grid.blocks(2, 0), Some([[255.0; 3]; 6]));
    grid.put(3, 0, '\u{301}', style(&grid), None, piece);
    assert_eq!(grid.blocks(2, 0), None);
}

#[test]
fn frames_in_groups_keep_their_room() {
    for opacity in [0.3, 0.7] {
        let mut grid = Grid::new(4, 2, WHITE);
        write(&mut grid, 0, 0, "text");
        grid.start_group();
        grid.set_frame(1..3, 0..2, 5);
        grid.end_group(opacity, None);
        for row in &grid.rows {
            let frame = |col| row.look(col).and_then(|look| look.frame);
            assert_eq!([0, 1, 2, 3].map(frame), [None, Some(5), Some(5), None]);
        }
        assert_eq!(texts(&grid), ["t  t", "    "]);
    }
}

#[test]
fn texts_have_the_same_look_as_the_spaces_in_them() {
    let mut grid = Grid::new(4, 1, WHITE);
    write(&mut grid, 0, 0, "a  b");
    grid.start_group();
    grid.color(0..4, 0..1, [0.1, 0.1, 0.1, 0.95]);
    grid.end_group(0.3, None);
    assert_eq!(grid.rows[0].runs.len(), 1);
    assert_eq!(texts(&grid), ["a  b"]);
}

#[test]
fn pictures_behind_colors_are_still_uneven() {
    let mut grid = Grid::new(4, 1, WHITE);
    for col in 0..4 {
        let shade = 100 + 4 * col as u8;
        let colors = [[shade; 3], [shade + 8; 3]];
        grid.put_picture((col, 0), '▌', colors, Behind::Picture, true, None);
    }
    grid.fill(0..3, 0..1, [0.0, 0.0, 0.0, 0.6]);
    assert_eq!(grid.text_in(0, 0..4), "▌▌▌▌");
    assert!(grid.is_free(0, 0, 1) && grid.is_free(1, 0, 2));
    assert!(!grid.is_free(2, 0, 3));
}

#[test]
fn groups_can_be_in_each_other() {
    let mut grid = Grid::new(8, 2, WHITE);
    grid.start_group();
    grid.start_group();
    grid.fill(0..4, 0..1, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(grid.background_before(0, 0), WHITE);
    grid.end_group(0.5, None);
    assert_eq!(grid.background(0, 0), [128; 3]);
    grid.fill(2..6, 0..2, [0.0, 0.0, 0.0, 1.0]);
    grid.end_group(0.5, None);
    let shades = |row| [0, 2, 5, 7].map(|col| grid.background(col, row)[0]);
    assert_eq!(shades(0), [192, 128, 128, 255]);
    assert_eq!(shades(1), [255, 128, 128, 255]);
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
        grid.put_picture((col, 0), '▌', [red, [0; 3]], behind, true, None);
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

#[test]
fn lines_are_nothing_to_read() {
    let line = Line {
        color: [0.0, 0.0, 0.0, 1.0],
        width: 1.0,
        stroke: Stroke::Solid,
        is_outside: false,
    };
    let mut grid = Grid::new(6, 3, WHITE);
    let frame = Frame {
        cols: 0..6,
        rows: 0..3,
        sides: [Some(line); 4],
        is_round: false,
        middle: None,
        is_in_text: false,
    };
    grid.add_frame(frame, 0..6, 0..3);
    grid.draw_lines();
    assert_eq!(grid.to_text().lines().next(), Some("┌────┐"));
    assert!(grid.is_blank(0..6, 0..3));
    assert_eq!(grid.text_cells().count(), 0);
    // A page can have the same letters as a text.
    let piece = Piece::default();
    grid.put(2, 1, '─', grid.blank.style, None, piece);
    assert!(!grid.is_blank(0..6, 0..3));
}

#[test]
fn equal_rows_travel_only_once() {
    let mut grid = Grid::new(80, 100_000, [255; 3]);
    grid.put_sheet(2..70, 10..90_000, 0);
    let bytes = wire::encode(&grid);
    assert!(bytes.len() < 400, "{}", bytes.len());
    let mut other: Grid = wire::decode(&bytes[4..]).unwrap();
    assert!(grid.rows == other.rows);
    // They all get dark colors, too.
    other.darken(|_| InTheDark::Turns);
    let mut single = Grid::new(80, 12, [255; 3]);
    single.put_sheet(2..70, 10..12, 0);
    single.darken(|_| InTheDark::Turns);
    assert!(other.rows[9] == single.rows[9] && other.rows[10] == single.rows[10]);
    assert!(other.rows[89_999] == single.rows[10] && other.rows[90_000] == single.rows[9]);
    assert!(single.rows[9] != single.rows[10]);

    // Nobody can fill the memory with a short message.
    let mut more = Grid::new(80, 0, [255; 3]);
    more.rows = vec![grid.rows[20].clone(); (1 << 22) + 1];
    assert!(wire::decode::<Grid>(&wire::encode(&more)[4..]).is_err());
}
