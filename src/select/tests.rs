use super::*;
use crate::tests::render;

fn read(html: &str, cols: usize) -> Reading {
    Reading::new(&render(
        &format!("<style>* {{ margin: 0; padding: 0 }}</style>{html}"),
        cols,
    ))
}

/// All text of a page as it is copied.
fn copied(html: &str, cols: usize) -> String {
    let reading = read(html, cols);
    reading.text(0..reading.letters.len())
}

/// Where a text starts on the page.
fn place_of(reading: &Reading, text: &str) -> usize {
    let mut all = 0..reading.letters.len();
    let is_there = |at: &usize| reading.text(*at..reading.letters.len()).starts_with(text);
    all.find(is_there).unwrap()
}

#[test]
fn paragraphs_are_copied_as_one_line() {
    let html = "<p>One two three four five<p>Donaudampfschifffahrt is well-known<br>and <b>new</b>";
    let text = "One two three four five\nDonaudampfschifffahrt is well-known\nand new";
    for cols in [80, 24, 13] {
        assert_eq!(copied(html, cols), text, "{cols}");
    }
    let html = "<p style='margin-bottom: 1em; overflow-wrap: anywhere'>Donaudampfschiff ahoi<p>b";
    assert_eq!(copied(html, 6), "Donaudampfschiff ahoi\n\nb");
    // Marks stay with their letters, however the page has them.
    let html = "<p>Tiếng Việt, tie\u{302}\u{301}ng Việt và <i>Hà</i>&nbsp;Nội";
    let text = "Tiếng Việt, tie\u{302}\u{301}ng Việt và Hà Nội";
    assert_eq!([copied(html, 80), copied(html, 8)], [text, text]);
    // Between these letters, there are no spaces.
    assert_eq!(copied("<p>日本語の文章です。", 6), "日本語の文章です。");
}

#[test]
fn code_keeps_its_lines_and_its_indentation() {
    let html = "<p>Code:<pre>fn a() {\n    <b>b</b>( 1,  2 );\n\n\n    c();   \n}</pre>";
    let text = "Code:\nfn a() {\n    b( 1,  2 );\n\n\n    c();\n}";
    assert_eq!(copied(html, 40), text);
    let wraps = html.replace("<pre", "<pre style='white-space: pre-wrap'");
    assert_eq!(copied(&wraps, 12), text.replace("1,  2", "1, 2"));
    // Some pages have an element for each line.
    let html = "<pre><div>if a:</div><div>    b</div></pre>";
    assert_eq!(copied(html, 40), "if a:\n    b");
}

#[test]
fn table_cells_are_copied_with_tabs() {
    let cells = |row: &str| format!("<tr><td>{row}1<td>{row}2 and <i>more</i><td>{row}3");
    let html = format!("<p>Table<table>{}{}</table><p>End", cells("a"), cells("b"));
    let text = "Table\na1\ta2 and more\ta3\nb1\tb2 and more\tb3\nEnd";
    for cols in [80, 16] {
        assert_eq!(copied(&html, cols), text, "{cols}");
    }
    let lines = "<style>td { border: 1px solid; padding: 16px }</style>";
    let text = "Table\n\na1\ta2 and more\ta3\nb1\tb2 and more\tb3\n\nEnd";
    assert_eq!(copied(&format!("{lines}{html}"), 80), text);
}

#[test]
fn what_is_in_a_sentence_stays_there() {
    let html = "<p>Press <button>Save</button>, then <span style='display: inline-block; border: 1px solid'>\
        Ctrl</span> or <img alt=':)' width=16 height=16> to go on";
    assert_eq!(copied(html, 80), "Press Save, then Ctrl or :) to go on");
    assert_eq!(copied(html, 13), "Press Save, then Ctrl or :) to go on");
    let html =
        "<style>li { display: inline-block; margin: 0 8px }</style><ul><li>Home<li>About us</ul>";
    assert_eq!(copied(html, 80), "Home About us");
    // Cards beside each other are read one by one.
    let card = |name: &str| format!("<div style='display: inline-block'><p>{name}<p>Price</div>");
    let html = format!("{} {}", card("Tea"), card("Milk"));
    assert_eq!(copied(&html, 80), "Tea\nPrice\n\nMilk\nPrice");
    // The marks of a list belong to its items.
    let html = "<ol style='padding-left: 32px'><li>One two<li>Three</ol>";
    assert_eq!(copied(html, 10), "1. One two\n2. Three");
}

#[test]
fn text_has_the_order_of_the_page() {
    // This is drawn after everything else.
    let html = "<h1 style='position: relative; z-index: 1'>Title</h1><p>One<p style='position: relative'>Two\
        <p>Three";
    assert_eq!(copied(html, 40), "Title\nOne\nTwo\nThree");
    let html = "<div style='display: flex'><div style='width: 80px'>Side bar here</div><div>\
        <p>Main text<p>goes on</div></div><p>End";
    let text = copied(html, 40);
    assert_eq!(text, "Side bar here\tMain text\ngoes on\nEnd");
    let columns =
        "<div style='display: flex'><div><p>One<p>Two</div><div><p>Three<p>Four</div></div>";
    assert_eq!(copied(columns, 40), "One\nTwo\n\nThree\nFour");
    let html = "<p class=a>One<style>.a::before { content: 'Zero '; display: block }\
        .a::after { content: 'Two'; display: block }</style><p>Three";
    assert_eq!(copied(html, 40), "Zero\nOne\nTwo\nThree");
}

#[test]
fn only_what_can_be_seen_is_copied() {
    assert_eq!(
        copied("<p>a<i hidden>b</i><i style='opacity: 0'>c</i>d", 20),
        "a d"
    );
    assert_eq!(copied("<p style='visibility: hidden'>a", 20), "");
    let cover = "position: absolute; left: 0; top: 0; width: 40px; height: 16px; background: red";
    let html = format!("<p>Hidden text<div style='{cover}'></div>");
    assert_eq!(copied(&html, 20), "n text");
}

#[test]
fn a_part_of_the_text_can_be_copied() {
    let html = "<p>One <b>two</b> three four<p>Five tiếng";
    let reading = read(html, 9);
    let from = place_of(&reading, "two");
    let to = place_of(&reading, "Five");
    assert_eq!(reading.text(from..to + 1), "two three four\nF");
    assert_eq!(reading.text(to + 4..reading.letters.len()), "tiếng");
    // These cells get another color.
    let cells: Vec<_> = reading.cells(from..to + 1).collect();
    assert_eq!(cells, [(0, 4..7), (1, 0..5), (2, 0..4), (3, 0..1)]);
    assert_eq!(
        reading.cells(from..from + 1).collect::<Vec<_>>(),
        [(0, 4..5)]
    );
    let wide = read("<p>日本語", 20);
    assert_eq!(wide.cells(1..2).collect::<Vec<_>>(), [(0, 2..4)]);
}

/// Where the steps lead to one after the other, as the text from there on.
fn walk(reading: &Reading, from: &str, steps: &[Step]) -> Vec<String> {
    let mut at = place_of(reading, from);
    let mut col = reading.place(at).1;
    let mut texts = Vec::new();
    for step in steps {
        at = reading.go(at, *step, col);
        if !matches!(step, Step::Rows { .. }) {
            col = reading.place(at).1;
        }
        let end = (at + 5).min(reading.letters.len());
        texts.push(reading.text(at..end));
    }
    texts
}

#[test]
fn words_and_lines_can_be_passed_over() {
    let reading = read("<p>One two(three) four<p>Five_a, six", 14);
    let next = Step::Word { back: false };
    let words = walk(&reading, "One", &[next; 10]);
    let expected = [
        "two(t", "(thre", "three", ") four", "four\nF", "Five_", ", six", "six", "x", "x",
    ];
    assert_eq!(words, expected);
    let back = walk(&reading, "x", &[Step::Word { back: true }; 9]);
    let starts = [
        "six", ", six", "Five_", "four\nF", ") four", "three", "(thre", "two(t", "One t",
    ];
    assert_eq!(back, starts);
    let ends = walk(&reading, "One", &[Step::WordEnd; 3]);
    assert_eq!(ends, ["e two", "o(thr", "(thre"]);
    let line = walk(
        &reading,
        "three",
        &[Step::LineStart, Step::LineEnd, Step::Top, Step::Bottom],
    );
    assert_eq!(line, ["One t", ") four", "One t", "x"]);
    let (back, next) = (Step::Piece { back: true }, Step::Piece { back: false });
    let pieces = walk(&reading, "three", &[next, next, back, back, back]);
    assert_eq!(pieces, ["Five_", "x", "Five_", "One t", "One t"]);
    let letters = [Step::Letter { back: true }, Step::Letter { back: false }];
    assert_eq!(walk(&reading, "Five", &letters), ["r\nFive", "Five_"]);
}

#[test]
fn the_cursor_stays_in_its_column() {
    let html = "<div style='display: flex'><div style='width: 160px'><h2>Head</h2><p>Some long text\
        <br><br>ends here now</div><div style='width: 80px'>Side bar with much more text</div></div>";
    let reading = read(html, 40);
    let rows = |count, back| Step::Rows { count, back };
    let (down, up) = (rows(1, false), rows(1, true));
    // Neither the short title nor the empty line lead to the side.
    let steps = walk(&reading, "text\n", &[up, down, down, up, up]);
    assert_eq!(
        steps,
        ["d\nSome", "text\n\ne", "now\tSi", "text\n\ne", "d\nSome"]
    );
    let steps = walk(
        &reading,
        "bar",
        &[down, down, up, rows(5, false), rows(9, true)],
    );
    assert_eq!(steps, ["much m", "text", "much m", "text", "bar wi"]);
    assert_eq!(walk(&reading, "ends", &[down, down]), ["ends ", "ends "]);
    // Below the last line, there is only what is beside it.
    let reading = read(&html.replace("ends here now", ""), 40);
    let steps = walk(&reading, "long", &[down, down]);
    assert_eq!(steps, ["more ", "more "]);
}

#[test]
fn places_mean_the_nearest_letter() {
    let html = "<div style='display: flex'><div style='width: 160px'><p>Some text<br>ends<br><br><p>Next\
        </div><div>Side<br>bar<br>with<br>more</div></div>";
    let reading = read(html, 40);
    let start = place_of(&reading, "Some");
    let at = |row, col, start| {
        let letter = reading.nearest((row, col), start).unwrap();
        (reading.place(letter), reading.letters[letter].c)
    };
    assert_eq!(at(0, 5, None), ((0, 5), 't'));
    assert_eq!(at(0, 12, None), ((0, 8), 't'));
    assert_eq!(at(0, 18, None), ((0, 20), 'S'));
    assert_eq!(at(1, 18, Some(start)), ((1, 3), 's'));
    // Between two paragraphs, all of the line above is meant.
    assert_eq!(at(2, 0, Some(start)), ((1, 3), 's'));
    assert_eq!(at(9, 0, Some(start)), ((3, 3), 't'));
    // Something else is meant only if the user points to it.
    assert_eq!(at(2, 21, Some(start)), ((2, 21), 'i'));
    assert!(read("", 40).nearest((0, 0), None).is_none());
    assert_eq!(
        reading
            .first_in(|row| (1..4).contains(&row))
            .map(|at| reading.place(at)),
        Some((1, 0))
    );
    assert_eq!(reading.first_in(|row| (4..9).contains(&row)), None);
}

#[test]
fn text_is_found_again_when_the_page_changes() {
    let old = read("<p>Reply<p>One two three<p>Reply<p>End", 40);
    let find = |html: &str, cols: usize, letter: usize| {
        let new = read(html, cols);
        new.find_again(&old, letter).map(|at| new.place(at))
    };
    let two = place_of(&old, "two");
    assert_eq!(old.place(two), (1, 4));
    // It can have other lines, or be further down.
    assert_eq!(find("<p>Reply<p>One two three", 6, two), Some((2, 0)));
    assert_eq!(
        find("<p>New<p>More<p>Reply<p>One <b>two</b>", 40, two),
        Some((3, 4))
    );
    // More text can follow, but not come before it.
    assert_eq!(find("<p>One twofold", 40, two), Some((0, 4)));
    assert_eq!(find("<p>Not one two three<p>One t", 40, two + 1), None);
    // The nearest one of those that are the same is meant.
    let reply = two + "two threeReply".len() - 1;
    assert_eq!(old.place(reply), (2, 4));
    assert_eq!(
        find("<p>Reply<p>One<p>Reply<p>Reply<p>Reply", 40, reply),
        Some((2, 4))
    );
}
