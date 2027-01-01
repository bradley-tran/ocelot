use hayro::hayro_syntax::Pdf;

use super::*;
use crate::pdf::look_through;
use crate::pdf::tests::{Made, made, write, write_lines};

fn read(page: Made) -> Leaf {
    let pdf = Pdf::new(made(&[page], &["<< >>"])).unwrap();
    let (reader, width) = look_through(&pdf.pages()[0]);
    let leaf = reader.leaf(width as f32);
    assert!(leaf.is_valid());
    leaf
}

/// The text of each passage. `|` is where a line wraps, and `~` is a hyphen that is only there for that.
fn passages(leaf: &Leaf) -> Vec<String> {
    let text = |passage: &Passage| {
        let lines = passage.lines.iter().map(|line| {
            let start = match line.start {
                LineStart::New => "",
                LineStart::Wrapped => "|",
                LineStart::InWord => "",
            };
            let text = match line.is_split {
                true => line.text.trim_end_matches('-').to_owned() + "~",
                false => line.text.clone(),
            };
            start.to_owned() + &text
        });
        lines.collect()
    };
    leaf.passages.iter().map(text).collect()
}

#[test]
fn columns_are_read_one_after_the_other() {
    let left = [
        "The left column has several lines",
        "of text, and a word that is sepa-",
        "rated at the end of a well-",
        "known line.",
    ];
    let right = [
        "The right column is beside it and",
        "comes after all of the left one,",
        "although its lines are level.",
    ];
    let content = write(50.0, 740.0, 24.0, "A title over both")
        + &write_lines(50.0, 700.0, 12.0, &left)
        + &write_lines(320.0, 700.0, 12.0, &right)
        + &write(
            50.0,
            600.0,
            12.0,
            "This line says that well-known goes over the whole width of both columns.",
        );
    let leaf = read(Made::new(content));
    assert_eq!(
        passages(&leaf),
        [
            "A title over both",
            "The left column has several lines|of text, and a word that is sepa~rated at the end of a \
             well-known line.",
            "The right column is beside it and|comes after all of the left one,|although its lines are \
             level.",
            "This line says that well-known goes over the whole width of both columns.",
        ]
    );
    assert_eq!(leaf.passages[0].kind, Kind::Title(2));
    assert_eq!(leaf.passages[1].kind, Kind::Text);
}

#[test]
fn tables_and_lists_keep_their_lines() {
    let mut content = String::new();
    for (row, cells) in [["Name", "Price"], ["Tea", "3.50"], ["Coffee", "4"]]
        .iter()
        .enumerate()
    {
        for (col, cell) in cells.iter().enumerate() {
            content += &write(
                50.0 + 200.0 * col as f64,
                700.0 - 20.0 * row as f64,
                12.0,
                cell,
            );
        }
    }
    let list = [
        "Chapter one . . . . . . . . . . . . . . . . . . . . . . . . . 1",
        "Chapter two . . . . . . . . . . . . . . . . . . . . . . . . . 12",
        "1. The first of these things needs more room than one line",
        "has to offer",
        "2. The second one does not",
    ];
    content += &write_lines(50.0, 600.0, 12.0, &list);
    let leaf = read(Made::new(content));
    assert_eq!(
        passages(&leaf),
        [
            "Name",
            "Price",
            "Tea",
            "3.50",
            "Coffee",
            "4",
            list[0],
            list[1],
            "1. The first of these things needs more room than one line|has to offer",
            list[4],
        ]
    );
    let kinds: Vec<_> = leaf.passages[..6].iter().map(|it| it.kind).collect();
    assert_eq!(kinds, [1, 1, 2, 2, 3, 3].map(Kind::Cell));
}

/// Such as the facts about an animal in an encyclopedia, which have short lines of their own.
#[test]
fn boxes_beside_a_text_are_no_table() {
    let text = ["This is a longer text that goes"; 10];
    let facts = ["Name: cat", "Legs: 4", "Tails: 1", "Ears: 2", "Lives: 9"];
    let content = write_lines(50.0, 700.0, 12.0, &text) + &write_lines(350.0, 695.0, 10.0, &facts);
    let leaf = read(Made::new(content));
    assert_eq!(passages(&leaf)[0], text.join("|"));
    assert!(
        leaf.passages
            .iter()
            .all(|it| !matches!(it.kind, Kind::Cell(_)))
    );
}

#[test]
fn letters_have_their_places() {
    let leaf = read(Made::new(write(300.0, 400.0, 20.0, "ill")));
    let line = &leaf.passages[0].lines[0];
    // The page is 600 points wide and 800 high.
    let unit = |points: f64| points / 600.0 * f64::from(WIDTH);
    let is_near = |units: f64, points: f64| (units - unit(points)).abs() < unit(1.0);
    assert!(is_near(line.places[0].0.into(), 300.0));
    // An `i` and an `l` of Helvetica are 0.222 of their height wide.
    assert!(
        is_near(line.places[2].1.into(), 300.0 + 3.0 * 4.44),
        "{line:?}"
    );
    assert!(
        is_near(line.sides.0.into(), 384.0) && is_near(line.sides.1.into(), 404.4),
        "{line:?}"
    );
    // The same page on its side.
    let turned = read(Made::new("BT /F1 20 Tf 0 1 -1 0 300 400 Tm (ill) Tj ET"));
    let line = &turned.passages[0].lines[0];
    assert!(line.is_upright && line.text == "ill");
    assert!(
        is_near(
            f64::from(line.places[0].0) * f64::from(COARSE),
            400.0 - 4.44
        ),
        "{line:?}"
    );
    assert!(is_near(line.sides.0.into(), 284.0), "{line:?}");
    let lying = read(Made::new("BT /F1 20 Tf 0 1 -1 0 300 400 Tm (ill) Tj ET").with("/Rotate 90"));
    assert!(!lying.passages[0].lines[0].is_upright);
}

#[test]
fn letters_that_are_drawn_over_each_other_are_one() {
    // A bold text, and accents as TeX draws them.
    let content = write(50.0, 700.0, 12.0, "Bold")
        + &write(50.3, 700.0, 12.0, "Bold")
        + "BT /F1 12 Tf 50 650 Td [(f\\250) 333 (ur)] TJ ET\n";
    assert_eq!(passages(&read(Made::new(content))), ["Bold", "für"]);
}
