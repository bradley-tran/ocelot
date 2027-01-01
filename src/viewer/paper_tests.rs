//! Uses PDFs as a person would, in a terminal that draws pictures and in one that does not.

use image::{Rgba, RgbaImage};

use super::live_tests::{Session, screen};
use super::picture_tests::{CELL, Show};
use super::*;
use crate::pdf::tests::{Made, endless, made, write, write_lines};
use crate::tests::serve_with;

/// Serves a file, with something more in the head of the answer.
fn serve_paper(file: Vec<u8>, head: &str) -> Url {
    let head = format!("200 OK\r\nContent-Type: application/pdf\r\n{head}\r\n");
    serve_with(move |_| [head.as_bytes(), &file].concat()).0
}

/// Three pages. The first one has a split word, a link to the last page and one to a site.
fn paper() -> Vec<u8> {
    let lines = [
        "This text has one word that is sepa-",
        "rated, and a link to the last page.",
    ];
    let first = write_lines(50.0, 740.0, 20.0, &lines) + "0 0 1 rg 300 500 60 40 re f";
    let links = "/Annots [ << /Type /Annot /Subtype /Link /Rect [200 710 300 735] /Dest [105 0 R /XYZ 0 400 0] >> \
        << /Type /Annot /Subtype /Link /Rect [50 500 200 540] /A << /S /URI /URI (https://example.org/) >> >> ]";
    made(
        &[
            Made::new(first).with(links),
            Made::new(write(
                50.0,
                700.0,
                20.0,
                "The second page is separated too.",
            )),
            Made::new(write(50.0, 380.0, 20.0, "The end")),
        ],
        &["<< >>"],
    )
}

fn open(file: Vec<u8>) -> Show {
    let mut show = Show::new();
    show.go(&serve_paper(file, ""));
    show
}

/// A narrow screen, because the terminal of these tests has no room for larger pictures.
fn narrow() -> Show {
    let mut show = Show::new();
    show.session.viewer.cols = 36;
    show
}

impl Show {
    fn until_read(&mut self) {
        self.session.until("the letters", |viewer| {
            viewer
                .page()
                .is_some_and(|page| !page.borrow().awaits_letters())
        });
    }

    fn status(&self) -> String {
        screen(&self.session.viewer)
            .lines()
            .last()
            .unwrap()
            .to_owned()
    }
}

/// The color in the middle of a place, in points of a page whose top is so many pixels above the screen.
fn color_at(screen: &RgbaImage, (x, y): (f64, f64), above: usize) -> [u8; 3] {
    let scale = f64::from(screen.width()) / 600.0;
    let (x, y) = (x * scale, (800.0 - y) * scale - above as f64);
    let Rgba([r, g, b, _]) = *screen.get_pixel(x as u32, y as u32);
    [r, g, b]
}

#[test]
fn pages_look_as_printed() {
    let mut show = narrow();
    show.go(&serve_paper(paper(), ""));
    let screen = show.see();
    assert_eq!(color_at(&screen, (20.0, 780.0), 0), [255; 3]);
    // There are some dark letters.
    let line = (50..350).map(|x| color_at(&screen, (f64::from(x), 745.0), 0)[0]);
    assert!(line.filter(|red| *red < 100).count() > 20);
    assert!(show.status().ends_with("page 1 of 3 "), "{}", show.status());
    // The blue box is further down.
    show.session.press("d");
    let above = show.session.viewer.top() * CELL.1;
    let screen = show.see();
    assert_eq!(color_at(&screen, (330.0, 520.0), above), [0, 0, 255]);
    show.session.press("G");
    show.see();
    assert!(show.status().ends_with("page 3 of 3 "), "{}", show.status());
}

#[test]
fn pages_are_dark_in_a_dark_terminal() {
    let mut show = narrow();
    show.session.viewer.is_dark = true;
    show.go(&serve_paper(paper(), ""));
    let screen = show.see();
    assert!(color_at(&screen, (20.0, 780.0), 0)[0] < 60);
    let line = (50..350).map(|x| color_at(&screen, (f64::from(x), 745.0), 0)[0]);
    assert!(line.filter(|red| *red > 150).count() > 20);
}

/// A photo keeps its colors, and a drawing on white paper does not.
#[test]
fn photos_stay_as_they_are_in_the_dark() {
    let picture = |color: fn(usize) -> [u8; 3]| {
        let pixels = (0..400).flat_map(color);
        let pixels: String = pixels.map(|part| format!("{part:02x}")).collect();
        format!(
            "<< /Type /XObject /Subtype /Image /Width 20 /Height 20 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{pixels}>\nendstream",
            pixels.len() + 1
        )
    };
    let photo = picture(|at| {
        [
            (at / 2) as u8 + 40,
            90 + (at % 20) as u8 * 5,
            200 - (at / 4) as u8,
        ]
    });
    let drawing = picture(|at| if at % 20 == 3 { [0; 3] } else { [255; 3] });
    for (picture, is_photo) in [(photo, true), (drawing, false)] {
        let page = Made::new("q 300 0 0 300 100 450 cm /X Do Q");
        let file = made(&[page], &[&picture]);
        let mut show = narrow();
        show.go(&serve_paper(file.clone(), ""));
        let light = show.see();
        let mut show = narrow();
        show.session.viewer.is_dark = true;
        show.go(&serve_paper(file, ""));
        let dark = show.see();
        let places = [(150.0, 700.0), (250.0, 600.0), (380.0, 740.0)];
        let is_same = places.map(|place| color_at(&light, place, 0) == color_at(&dark, place, 0));
        assert_eq!(is_same, [is_photo; 3]);
        assert!(color_at(&dark, (50.0, 600.0), 0)[0] < 60);
    }
}

/// The places on screen whose color is not the one of the page alone.
fn marked(show: &mut Show, plain: &RgbaImage) -> (Range<u32>, Range<u32>) {
    let screen = show.see();
    let pairs = screen.enumerate_pixels().zip(plain.pixels());
    let other = pairs.filter(|((_, _, own), before)| own != before);
    let places: Vec<_> = other.map(|((x, y, _), _)| (x, y)).collect();
    assert!(!places.is_empty());
    let range = |side: fn(&(u32, u32)) -> u32| {
        let first = places.iter().map(side).min().unwrap();
        first..places.iter().map(side).max().unwrap() + 1
    };
    (range(|it| it.0), range(|it| it.1))
}

#[test]
fn searches_find_split_words_and_mark_them_exactly() {
    let mut show = open(paper());
    show.until_read();
    let plain = show.see();
    show.session.press("/separated\n");
    let find = show.session.viewer.tab.find.as_ref().unwrap();
    assert_eq!(find.found.len(), 2);
    assert_eq!(find.found[0].marks.len(), 2);
    let (cols, rows) = marked(&mut show, &plain);
    // The word starts at the left edge in the second line, and ends at the right in the first one.
    let scale = 640.0 / 600.0;
    let left = (50.0 * scale) as u32;
    assert!(cols.start.abs_diff(left) < 3, "{cols:?}");
    let top = ((800.0 - 740.0 - 16.0) * scale) as u32;
    let bottom = ((800.0 - 716.0 + 4.4) * scale) as u32;
    assert!(
        rows.start.abs_diff(top) < 3 && rows.end.abs_diff(bottom) < 3,
        "{rows:?}"
    );
    // People can also search for what they see.
    for (text, count) in [
        ("sepa-rated", 1),
        ("is sepa", 2),
        ("rated, and", 1),
        ("nothing", 0),
    ] {
        let page = show.session.viewer.page().unwrap();
        let letters = show.session.viewer.letters(&page.borrow());
        let found = PageText::new(&page.borrow().painting, letters).find(text);
        assert_eq!(found.len(), count, "{text}");
    }
    show.session.press("n");
    show.see();
    assert!(show.status().contains("2 of 2"), "{}", show.status());
    assert!(show.status().ends_with("page 2 of 3 "), "{}", show.status());
}

#[test]
fn texts_can_be_copied_without_their_line_ends() {
    let mut show = open(paper());
    show.until_read();
    let plain = show.see();
    show.session.press("V");
    // Only the letter at the cursor is marked.
    let (cols, _) = marked(&mut show, &plain);
    assert!(cols.len() < 16, "{cols:?}");
    show.session.press("vVy");
    let copied = show.session.viewer.copied.take().unwrap().1;
    assert_eq!(
        copied,
        "This text has one word that is separated, and a link to the last page."
    );
}

#[test]
fn links_lead_to_pages_and_sites() {
    let mut show = open(paper());
    show.see();
    show.session.press("f");
    let Mode::Hints(hints) = &show.session.viewer.mode else {
        panic!("no links");
    };
    let label = hints.labels[0].text.clone();
    show.session.press(&label);
    // The place is in the middle of the last page, with a bit of what is above it.
    let page = show.session.viewer.page().unwrap();
    let start = page.borrow().painting.anchors["page=3"];
    let down = 400.0 * 640.0 / 600.0 / CELL.1 as f64;
    let top = show.session.viewer.top().min(start + down as usize);
    assert!(top.abs_diff(start + down as usize) <= 2, "{top} {start}");
    show.session.press("H");
    assert_eq!(show.session.viewer.top(), 0);
    // The one to the site is on the next screen.
    show.session.press(" f");
    show.session.press("\t");
    show.see();
    assert!(show.status().contains("example.org"), "{}", show.status());
}

#[test]
fn addresses_can_name_a_page() {
    let mut url = serve_paper(paper(), "");
    url.set_fragment(Some("page=2&zoom=100"));
    let mut show = Show::new();
    show.go(&url);
    assert!(show.status().ends_with("page 2 of 3 "), "{}", show.status());
    url.set_fragment(Some("page=3"));
    show.session.viewer.open(url);
    // It is still here.
    assert!(show.session.viewer.tab.loading.is_none());
    assert!(show.status().ends_with("page 3 of 3 "), "{}", show.status());
}

#[test]
fn people_can_read_only_the_text() {
    let mut show = open(paper());
    show.session.press("a");
    show.session
        .until("the text", |viewer| viewer.shows_article());
    let text = show.text();
    assert!(
        text.contains("one word that is separated, and a link"),
        "{text}"
    );
    assert!(show.status().contains(" Text "), "{}", show.status());
    show.session.press("/separated\n");
    show.see();
    assert!(show.status().contains("1 of 2"), "{}", show.status());
    show.session.press("\x1ba");
    show.session
        .until("the pages", |viewer| !viewer.shows_article());
    assert!(show.status().ends_with("page 1 of 3 "), "{}", show.status());
}

#[test]
fn pages_without_text_stay_as_they_are() {
    let mut show = open(made(&[Made::new("0 0 300 300 re f")], &["<< >>"]));
    show.until_read();
    show.session.press("a");
    show.session
        .until("a message", |viewer| viewer.message.is_some());
    assert!(show.status().contains("only pictures"), "{}", show.status());
    assert!(!show.session.viewer.shows_article());
    let message = |show: &Show| show.session.viewer.message.clone().unwrap();
    show.session.press("V");
    assert!(message(&show).contains("no text"), "{}", message(&show));
}

#[test]
fn terminals_without_pictures_show_the_text() {
    let mut session = Session::empty();
    session.viewer.open(serve_paper(paper(), ""));
    session.until_shown("one word that is separated");
    assert!(!session.viewer.shows_article());
}

#[test]
fn files_that_servers_want_to_be_saved_can_be_shown() {
    let head = "Content-Disposition: attachment; filename=\"a b.pdf\"\r\n";
    let mut show = Show::new();
    show.session.viewer.folder = Some("/home/me/Files".into());
    show.session.viewer.open(serve_paper(paper(), head));
    show.session.until("a question", |viewer| {
        matches!(viewer.mode, Mode::Confirm(_))
    });
    assert!(show.status().contains("v: look at it"), "{}", show.status());
    show.session.press("v");
    show.session
        .until("the page", |viewer| viewer.page().is_some());
    show.see();
    assert!(show.status().ends_with("page 1 of 3 "), "{}", show.status());
    // The same after loading it again.
    show.session.press("r");
    show.session
        .until("the page", |viewer| viewer.tab.loading.is_none());
    assert!(matches!(show.session.viewer.mode, Mode::Normal));
}

#[test]
fn broken_files_can_still_be_saved() {
    let mut show = Show::new();
    show.session.viewer.folder = Some("/home/me/Files".into());
    show.session
        .viewer
        .open(serve_paper(b"%PDF-1.7\nnothing".to_vec(), ""));
    show.session.until("a question", |viewer| {
        matches!(viewer.mode, Mode::Confirm(_))
    });
    let status = show.status();
    assert!(
        status.contains("broken") || status.contains("no pages"),
        "{status}"
    );
    assert!(
        status.contains("Save ") && !status.contains("look at it"),
        "{status}"
    );
}

#[test]
fn files_that_take_forever_only_lose_themselves() {
    let mut show = Show::new();
    show.session.viewer.open(serve_paper(endless(), ""));
    show.session
        .until("the page", |viewer| viewer.page().is_some());
    show.session.viewer.hang_pictures();
    show.session.until("the end", |viewer| {
        let message = viewer.message.as_ref();
        message.is_some_and(|message| message.starts_with(STOPPED))
    });
}
