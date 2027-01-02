//! Uses PDFs as a person would, in a terminal that draws pictures and in one that does not.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use image::{Rgba, RgbaImage};

use super::frame_tests::open_plain;
use super::live_tests::{Session, screen};
use super::picture_tests::{CELL, Show};
use super::*;
use crate::pdf::tests::{Made, endless, made, made_with, write, write_lines};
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

/// The files in `src/pdf/locked` all say the same, and each is encrypted in another way.
const LOCKED: &[(&[u8], &str)] = &[
    (include_bytes!("../pdf/locked/rc4-40.pdf"), "sesame"),
    (include_bytes!("../pdf/locked/rc4-128.pdf"), "sesame"),
    (include_bytes!("../pdf/locked/aes-128.pdf"), "sesame"),
    (include_bytes!("../pdf/locked/aes-256-r5.pdf"), "sesame"),
    (include_bytes!("../pdf/locked/aes-256.pdf"), "mật khẩu"),
];

fn is_locked(viewer: &Viewer) -> bool {
    matches!(viewer.mode, Mode::Unlock(_))
}

fn shows_treasure(viewer: &Viewer) -> bool {
    viewer.tab.loading.is_none() && screen(viewer).contains("The treasure is under the tree")
}

#[test]
fn some_need_a_password() {
    for (file, password) in LOCKED {
        // Without pictures, the text says what is there.
        let mut session = open_plain(&serve_paper(file.to_vec(), ""));
        session.until("it asks", is_locked);
        session.press("wrong");
        let asks = screen(&session.viewer);
        assert!(
            asks.contains("•••••") && asks.contains("Enter to open it"),
            "{asks}"
        );
        session.press("\n");
        assert!(!is_locked(&session.viewer));
        session.until("it asks again", is_locked);
        let again = screen(&session.viewer);
        assert!(again.contains("That is not the password"), "{again}");
        session.press(password);
        session.press("\n");
        session.until("the text", shows_treasure);
        assert_eq!(session.viewer.tab.history.len(), 1);
        // It is only asked for once.
        session.press("r");
        session.until("it is there again", shows_treasure);
        // The one of the author opens it as well.
        let mut session = open_plain(&serve_paper(file.to_vec(), ""));
        session.until("it asks", is_locked);
        session.press("owner\n");
        session.until("the text", shows_treasure);
    }
    let free = include_bytes!("../pdf/locked/no-password.pdf");
    let mut session = open_plain(&serve_paper(free.to_vec(), ""));
    session.until("the text", shows_treasure);
}

#[test]
fn locked_files_can_be_saved_or_wait_in_their_tab() {
    let url = serve_paper(LOCKED[0].0.to_vec(), "");
    let mut session = open_plain(&url);
    session.viewer.folder = Some(PathBuf::from("/nowhere"));
    session.until("it asks", is_locked);
    session.press("\x1b");
    session.viewer.give_news();
    let text = screen(&session.viewer);
    assert!(text.contains("It has a password. Save "), "{text}");
    session.press("n");
    assert!(matches!(session.viewer.mode, Mode::Normal));

    // One in another tab does not disturb the user before they go there.
    let here = serve_with(|_| b"200 OK\r\nContent-Type: text/html\r\n\r\n<p>Something".to_vec()).0;
    let mut session = open_plain(&here);
    let guard = session.runtime.enter();
    session.viewer.open_tab(Request::get(url), false, None);
    drop(guard);
    session.until("the file", |viewer| viewer.others[0].locked.is_some());
    assert!(!is_locked(&session.viewer));
    session.press("J");
    session.until("it asks", is_locked);
    session.press("sesame\n");
    session.until("the text", shows_treasure);
    assert_eq!(session.viewer.tab.history.len(), 1);
}

/// Three pages with chapters, where the last one leads back to the first.
fn book() -> Vec<u8> {
    let pages = ["One", "Two", "Three"].map(|text| Made::new(write(50.0, 380.0, 20.0, text)));
    made_with(
        "/Outlines 11 0 R /Dests << /end [105 0 R /XYZ 0 400 0] >>",
        &pages,
        &[
            "<< >>",
            "<< /First 12 0 R >>",
            "<< /Title (Part I) /First 13 0 R /Next 15 0 R >>",
            "<< /Title (The  beginning\n) /Dest [101 0 R /XYZ 0 800 0] /Next 14 0 R >>",
            "<< /Title <FEFF01100069002000740069 1EBF0070> /A << /S /GoTo /D [103 0 R /XYZ 0 400 0] >> >>",
            "<< /Title (The end) /Dest (end) /Next 16 0 R >>",
            "<< /Title (A site) /A << /S /URI /URI (https://example.org/) >> /First 12 0 R /Next 12 0 R >>",
        ],
    )
}

#[test]
fn the_table_of_contents_leads_to_the_chapters() {
    let mut show = open(book());
    show.session.until("the chapters", |viewer| {
        let page = viewer.page().unwrap();
        let page = page.borrow();
        page.paper.as_ref().unwrap().chapters.is_some()
    });
    show.session.press("p");
    let rows = |show: &Show| -> Vec<String> {
        let screen = screen(&show.session.viewer);
        let rows = screen.lines().map(|row| row.trim_end().to_owned());
        rows.filter(|row| !row.is_empty() && !row.starts_with('\x1b'))
            .collect()
    };
    let seen = rows(&show);
    assert!(
        seen[0].starts_with(" Part I ") && seen[0].ends_with(" 1"),
        "{seen:?}"
    );
    assert!(
        seen[1].starts_with("   The beginning ") && seen[1].ends_with(" 1"),
        "{seen:?}"
    );
    assert!(
        seen[2].starts_with("   Đi tiếp ") && seen[2].ends_with(" 2"),
        "{seen:?}"
    );
    assert!(
        seen[3].starts_with(" The end ") && seen[3].ends_with(" 3"),
        "{seen:?}"
    );
    // The last one only leads to a site, and then around in a circle.
    assert!(
        seen.len() == 5 && seen[4].starts_with(" Contents: "),
        "{seen:?}"
    );
    let picked = |show: &Show| match &show.session.viewer.mode {
        Mode::List(listing) => listing.picked,
        _ => panic!("no list"),
    };
    // Both are at the top of the page.
    assert_eq!(picked(&show), 1);

    show.session.press("di tiep");
    assert_eq!(rows(&show).len(), 2);
    show.session.press("\n");
    let viewer = &show.session.viewer;
    let page = viewer.page().unwrap();
    let start = page.borrow().painting.anchors["page=2"];
    // It is in the middle of that page, which has 53 rows.
    assert_eq!(viewer.top(), start + 26);
    assert!(
        viewer.tab.history[1]
            .url
            .as_str()
            .ends_with("#page=2&part=0.500")
    );
    show.session.press("p");
    assert_eq!(picked(&show), 2);
    // This is not a list where something can be removed.
    show.session
        .viewer
        .event(Event::Key(KeyCode::Delete.into()));
    assert_eq!(rows(&show).len(), 5);
    show.session.press("\x1bH");
    assert_eq!(show.session.viewer.top(), 0);
    // The address leads there again, also after a restart.
    let url = show.session.viewer.tab.history[1].url.clone();
    show.session.press("x");
    show.go(&url);
    assert_eq!(show.session.viewer.top(), start + 26);

    let mut show = open(paper());
    show.until_read();
    show.session.press("p");
    assert!(show.status().contains("This PDF has no table of contents"));
    let mut show = Show::of("<p>Hi", &RgbaImage::new(1, 1));
    show.session.press("p");
    assert!(show.status().contains("Only a PDF can have"));
}

/// How many columns the first page has, and how many of them are out of sight at each side.
fn sides(viewer: &Viewer) -> (u32, (usize, usize)) {
    let page = viewer.page().unwrap();
    let page = page.borrow();
    let width = page.painting.prints[0].size.0;
    (width, crate::paper::out_of_sight(&page.painting))
}

#[test]
fn pages_can_be_larger_and_smaller() {
    // A red square in the middle of the first page, and a blue one in its corner.
    let file = made(
        &[
            Made::new("1 0 0 rg 270 370 60 60 re f 0 0 1 rg 0 740 60 60 re f"),
            Made::new(
                &("0 1 0 rg 0 0 600 800 re f ".to_owned() + &write(90.0, 300.0, 20.0, "word")),
            ),
        ],
        &["<< >>"],
    );
    let mut show = narrow();
    show.set_room(8 << 20);
    show.go(&serve_paper(file, ""));
    show.until_read();
    assert_eq!(sides(&show.session.viewer), (36, (0, 0)));
    // The red square is in the middle of the screen.
    show.session.viewer.scroll_to(7);
    let middle = (36 * 8 / 2, 11 * 16 / 2);
    let at = |show: &mut Show, (x, y): (u32, u32)| -> [u8; 3] {
        let Rgba([r, g, b, _]) = *show.see().get_pixel(x, y);
        [r, g, b]
    };
    assert_eq!(at(&mut show, middle), [255, 0, 0]);
    let mut expected = 36;
    for (zoom, left) in [
        (125, 5),
        (150, 9),
        (200, 18),
        (250, 27),
        (300, 36),
        (350, 45),
        (400, 54),
    ] {
        show.session.press("+");
        expected = expected.max(36 * zoom / 100);
        let width = expected;
        show.session
            .until("the next size", |viewer| sides(viewer).0 == width);
        let (_, (before, after)) = sides(&show.session.viewer);
        assert!(
            before.abs_diff(left) <= 1 && after.abs_diff(left) <= 1,
            "{zoom}: {before}, {after}"
        );
        assert_eq!(at(&mut show, middle), [255, 0, 0], "{zoom}");
        assert!(
            show.status().contains(&format!("page 1 of 2, {zoom}%")),
            "{}",
            show.status()
        );
    }
    show.session.press("+");
    let said = |show: &Show| show.session.viewer.message.clone().unwrap_or_default();
    assert_eq!(said(&show), "It cannot get larger");

    // To the corner. Nothing has to be drawn again for that if it is on the same tiles.
    show.session.press("gg");
    for _ in 0..4 {
        show.session.press("<");
    }
    show.session
        .until("the left side", |viewer| sides(viewer).1.0 == 0);
    assert_eq!(at(&mut show, (100, 100)), [0, 0, 255]);
    show.session.press("<");
    assert!(said(&show).contains("nothing more on that side"));
    let count = show.session.viewer.gallery.arrived();
    show.session.press(">");
    show.session
        .until("half a screen", |viewer| sides(viewer).1.0 == 18);
    assert_eq!(at(&mut show, (100, 100)), [255; 3]);
    assert_eq!(show.session.viewer.gallery.arrived(), count);

    show.session.press("=");
    show.session
        .until("the usual size", |viewer| sides(viewer) == (36, (0, 0)));
    show.session.press("-");
    show.session.press("-");
    show.session
        .until("a small size", |viewer| sides(viewer) == (24, (0, 0)));
    assert!(show.status().contains(", 67%"));
    show.session.press("gg");
    // It is in the middle, with something else beside it.
    let desk = at(&mut show, (10, 60));
    assert!(desk != [255; 3] && at(&mut show, (100, 60)) == [255; 3]);
    show.session.press("-");
    show.session.press("-");
    assert_eq!(said(&show), "It cannot get smaller");

    // The text has no size, but the pages keep theirs.
    show.session.press("=++");
    show.session
        .until("large pages", |viewer| sides(viewer).0 == 54);
    show.session.press("a");
    show.session
        .until("the text", |viewer| viewer.shows_article());
    show.session.press("+");
    assert_eq!(said(&show), "Text always has the size of the terminal");
    show.session.press("a");
    show.session
        .until("the pages", |viewer| !viewer.shows_article());
    assert_eq!(sides(&show.session.viewer).0, 54);
}

#[test]
fn what_is_found_or_picked_comes_on_screen_in_large_pages() {
    let content = write(20.0, 740.0, 20.0, "start") + &write(500.0, 740.0, 20.0, "finish");
    let links = "/Annots [ << /Type /Annot /Subtype /Link /Rect [500 735 560 760] \
        /A << /S /URI /URI (https://example.org/) >> >> ]";
    let mut show = narrow();
    show.go(&serve_paper(
        made(&[Made::new(content).with(links)], &["<< >>"]),
        "",
    ));
    show.until_read();
    for _ in 0..6 {
        show.session.press("+");
    }
    show.session
        .until("the largest size", |viewer| sides(viewer).0 == 126);
    show.session.press("gg");
    for (word, is_right) in [("finish", true), ("start", false)] {
        show.session.press(&format!("/{word}\n"));
        show.session.until(word, |viewer| {
            let (left, right) = sides(viewer).1;
            if is_right { right < 20 } else { left < 10 }
        });
        let plain = {
            let find = show.session.viewer.tab.find.take();
            let plain = show.see();
            show.session.viewer.tab.find = find;
            plain
        };
        let (cols, _) = marked(&mut show, &plain);
        assert!(!cols.is_empty() && cols.end <= 36 * 8, "{word}: {cols:?}");
        show.session.press("\x1b");
    }
    // The link is out of sight at the right.
    show.session.press("f");
    assert!(show.status().contains("No links"), "{}", show.status());
    // The cursor takes the page along.
    show.session.press("VG$");
    show.session
        .until("the end", |viewer| sides(viewer).1.1 < 20);
    show.session.press("\x1bf");
    let Mode::Hints(hints) = &show.session.viewer.mode else {
        panic!("no links");
    };
    assert_eq!(hints.labels.len(), 1);
}

/// Two pages with notes: one with answers, a marked text, one that nobody can see, and a long one.
fn discussed() -> Vec<u8> {
    let note = |more: &str| format!("<< /Type /Annot /Rect [300 700 320 720] {more} >>");
    let long = "All of this is long. ".repeat(40);
    made(
        &[
            Made::new(write(50.0, 740.0, 20.0, "The first page"))
                .with("/Annots [11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R]"),
            Made::new(write(50.0, 740.0, 20.0, "The second page")).with("/Annots [18 0 R]"),
        ],
        &[
            "<< >>",
            &note(
                "/Subtype /Text /T (Anna) /CreationDate (D:20240315103000+07'00') \
                 /Contents (Is this right?\\rI am not sure.)",
            ),
            // It comes before the one that it answers.
            &note("/Subtype /Text /T (Cem) /IRT 13 0 R /Contents (Thanks)"),
            &note("/Subtype /Text /T <FEFF004201A10069> /IRT 11 0 R /Contents <FEFF0043 00F3>"),
            &note(
                "/Subtype /Text /T (Dan) /IRT 11 0 R /State (Accepted) /StateModel (Review) /Contents (Accepted set by Dan)",
            ),
            &note("/Subtype /Text /F 2 /T (Eve) /Contents (Nobody can see this)"),
            "<< /Type /Annot /Subtype /Highlight /Rect [48 735 200 760] /C [1 0 0] \
             /QuadPoints [48 760 200 760 48 735 200 735] >>",
            "<< /Type /Annot /Subtype /Link /Rect [50 300 200 340] /Contents (Only a link) /Dest [103 0 R /Fit] >>",
            &format!(
                "<< /Type /Annot /Subtype /Square /Rect [50 400 200 440] /Contents ({long}) >>"
            ),
        ],
    )
}

#[test]
fn notes_can_be_read_with_their_answers() {
    let mut show = Show::new();
    show.set_room(8 << 20);
    show.go(&serve_paper(discussed(), ""));
    show.until_read();
    // It has no look of its own, so there is a sign.
    let seen = show.see();
    let [r, g, b] = color_at(&seen, (301.0 + 1.0, 718.0), 0);
    assert!(r > 200 && g > 150 && b < 150, "{r} {g} {b}");
    let [r, g, b] = color_at(&seen, (195.0, 758.0), 0);
    assert!(r == 255 && (130..150).contains(&g) && b == g, "{r} {g} {b}");

    show.session.viewer.rows = 20;
    let rows = |show: &Show| -> Vec<String> {
        let screen = screen(&show.session.viewer);
        let rows = screen.lines().map(|row| row.trim_end().to_owned());
        // The first line only takes markers away.
        rows.filter(|row| !row.starts_with('\x1b')).collect()
    };
    // Each note has one label, and what only marks a text has none.
    show.session.press("f");
    let Mode::Hints(hints) = &show.session.viewer.mode else {
        panic!("no labels");
    };
    assert_eq!(hints.shown().count(), 1);
    show.session.press("s");
    let note = [
        " Anna, 15 Mar 2024, 10:30",
        " Is this right?",
        " I am not sure.",
        "",
        "   Bơi",
        "   Có",
        "",
        "     Cem",
        "     Thanks",
    ];
    let ends_with = |show: &Show, note: &[&str]| {
        let seen = rows(show);
        let status = seen.len() - 1;
        assert_eq!(seen[status - note.len()..status], *note);
        seen[status].clone()
    };
    assert!(ends_with(&show, &note).contains("A note  (Esc: close)"));
    show.session.press("\x1b");
    assert!(!rows(&show).contains(&note[1].to_owned()));

    // In a list, they are in the order of the file.
    show.session.press("P");
    let seen = rows(&show);
    assert!(
        seen[0].starts_with(" Anna  Is this right? I am not sure. ")
            && seen[0].ends_with("2 answers  1"),
        "{seen:?}"
    );
    assert!(
        seen[1].contains("All of this is long. All")
            && seen[1].ends_with(" 2")
            && seen[2].is_empty(),
        "{seen:?}"
    );
    show.session.press("long\n");
    let viewer = &show.session.viewer;
    let (top, page) = (viewer.top(), viewer.page().unwrap());
    let start = page.borrow().painting.anchors["page=2"];
    assert!(top > start && viewer.tab.history.len() == 2);
    // It is longer than half of the screen.
    let more = |show: &Show| rows(show).last().unwrap().clone();
    assert!(
        more(&show).contains("A note, and 2 more lines"),
        "{}",
        more(&show)
    );
    show.session.press("j");
    assert!(more(&show).contains("one more line"), "{}", more(&show));
    show.session.press("jj");
    assert!(more(&show).contains("The end of the note  (k: up, Esc: close)"));
    assert_eq!(show.session.viewer.top(), top);
    // Other keys are for the page again.
    show.session.press("g");
    assert!(matches!(show.session.viewer.mode, Mode::Normal) && show.session.viewer.top() == 0);

    // The text of each page has its notes at the end.
    show.session.press("a");
    show.session
        .until("the text", |viewer| viewer.shows_article());
    let text = rows(&show).join("\n");
    let places = [
        "The first page",
        "Anna, 15 Mar 2024, 10:30:",
        "I am not sure.",
        "Bơi:",
        "Thanks",
        "The second page",
        "Note:",
    ]
    .map(|part| {
        text.find(part)
            .unwrap_or_else(|| panic!("{part} is not in {text}"))
    });
    assert!(places.is_sorted() && !text.contains("Accepted") && !text.contains("Nobody"));

    let mut show = open(paper());
    show.until_read();
    show.session.press("P");
    assert!(
        show.status()
            .contains("Nobody has written a note in this PDF")
    );
}

#[test]
fn notes_can_be_clicked() {
    let mut show = Show::new();
    show.set_room(8 << 20);
    show.go(&serve_paper(discussed(), ""));
    show.until_read();
    show.see();
    // The sign is at 300 of 600 points across, and 80 of 800 down.
    let at = |show: &Show| {
        (
            show.session.viewer.cols / 2 + 1,
            80 * show.session.viewer.cols * CELL.0 / 600 / CELL.1,
        )
    };
    let (col, row) = at(&show);
    let click = |show: &mut Show, col: usize, row: usize| {
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            show.session.viewer.event(Event::Mouse(MouseEvent {
                kind,
                column: col as u16,
                row: row as u16,
                modifiers: KeyModifiers::NONE,
            }));
        }
    };
    let is_open = |show: &Show| matches!(show.session.viewer.mode, Mode::Note(_));
    click(&mut show, col, row);
    assert!(is_open(&show));
    // Somebody who selects or reads it does not want to lose it.
    let inside = show.session.viewer.rows - 1;
    click(&mut show, 3, inside);
    assert!(is_open(&show));
    click(&mut show, 3, 1);
    assert!(!is_open(&show));
}

/// A form with a text field, a longer one, a box to tick and a menu. Further down, there is a second page.
fn form(more: &str) -> Vec<u8> {
    let field = |lower: u32, about: &str| {
        let upper = lower + 30;
        format!("<< /Type /Annot /Subtype /Widget /Rect [100 {lower} 400 {upper}] {about} >>")
    };
    let fields = [
        field(700, "/FT /Tx /T (name)"),
        field(650, "/FT /Tx /T (code) /MaxLen 4"),
        "<< /Type /Annot /Subtype /Widget /Rect [100 600 130 630] /FT /Btn /T (box) /MK << /BC [0] >> >>"
            .to_owned(),
        field(
            550,
            "/FT /Ch /Ff 131072 /T (land) /Opt [(Germany) [(vn) (Vietnam)]]",
        ),
    ];
    let root = format!(
        "/AcroForm << /Fields [11 0 R 12 0 R 13 0 R 14 0 R] /DA (/F 20 Tf 1 0 0 rg) {more} >>"
    );
    let first = Made::new(write(50.0, 750.0, 20.0, "A form"));
    let fields = ["<< >>".to_owned()].into_iter().chain(fields);
    let fields: Vec<String> = fields.collect();
    let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
    made_with(
        &root,
        &[
            first.with("/Annots [11 0 R 12 0 R 13 0 R 14 0 R]"),
            Made::new(write(50.0, 750.0, 20.0, "The end")),
        ],
        &fields,
    )
}

impl Show {
    /// Waits until everything that was filled in is in the file.
    fn until_filled(&mut self) {
        self.session.until("the file", |viewer| {
            viewer
                .page()
                .is_some_and(|page| !page.borrow().is_filling())
        });
        self.until_read();
    }

    fn message(&self) -> &str {
        self.session.viewer.message.as_deref().unwrap_or("")
    }
}

/// How many pixels in a place are of this kind.
fn count(
    screen: &RgbaImage,
    (x, y): ((f64, f64), (f64, f64)),
    above: usize,
    is_it: impl Fn([u8; 3]) -> bool,
) -> usize {
    let steps = |(start, end): (f64, f64)| {
        (0..)
            .map(move |step| start + 2.0 * f64::from(step))
            .take_while(move |at| *at < end)
    };
    let points = steps(x).flat_map(|x| steps(y).map(move |y| (x, y)));
    points
        .filter(|point| is_it(color_at(screen, *point, above)))
        .count()
}

#[test]
fn forms_can_be_filled_in_and_saved() {
    let folder = files::Temp::new("forms");
    let mut show = Show::new();
    show.set_room(8 << 20);
    show.session.viewer.folder = Some(folder.0.clone());
    show.go(&serve_paper(
        form(""),
        "Content-Disposition: inline; filename=\"a.pdf\"\r\n",
    ));
    show.until_read();
    let is_red = |[r, g, b]: [u8; 3]| r > 150 && g < 120 && b < 120;
    let name = ((100.0, 400.0), (700.0, 730.0));
    assert_eq!(count(&show.see(), name, 0, is_red), 0);

    // The first field that is on screen, and the next one.
    show.session.press("i");
    assert!(
        matches!(show.session.viewer.mode, Mode::Normal) || show.session.viewer.export.is_some()
    );
    show.session.viewer.export = None;
    show.session.press("\t");
    assert!(matches!(show.session.viewer.mode, Mode::Edit { .. }));
    assert!(show.status().contains("Enter: done"), "{}", show.status());
    show.session.press("Ngọc\tabcdef");
    assert!(
        show.message().contains("Only 4 letters"),
        "{}",
        show.message()
    );
    assert_eq!(show.session.viewer.typed_text(), "abcd");
    show.session.press("\n");
    assert!(matches!(show.session.viewer.mode, Mode::Normal));
    show.until_filled();
    let above = show.session.viewer.top() * CELL.1;
    assert!(count(&show.see(), name, above, is_red) > 20);
    assert!(show.status().ends_with(", not saved "), "{}", show.status());

    // It is a part of the text now.
    show.session.until("the new letters", |viewer| {
        let page = viewer.page().unwrap();
        let page = page.borrow();
        let paper = page.paper.as_ref().unwrap();
        let letters = paper.letters(&page.painting, (CELL.0 as u16, CELL.1 as u16));
        letters.is_some_and(|it| it.lines().any(|(_, _, line)| line.text.contains("Ngọc")))
    });
    show.session.press("/Ngọc\n");
    assert!(!show.message().contains("not"), "{}", show.message());
    show.session.press("\x1b");

    // Nothing is lost without a question.
    show.session.press("q");
    let status = show.status();
    assert!(
        status.contains("a.pdf is filled in but not saved. Quit?"),
        "{status}"
    );
    show.session.press("nr");
    assert!(show.status().contains("Reload it?"), "{}", show.status());
    show.session.press("n");

    // The last field is in the file, even if the user is quick.
    show.session.press("\t\x1b");
    show.session.press("\x1b");
    show.session.press("y");
    show.session.until_shown("Saved a-filled.pdf");
    let saved = std::fs::read(folder.0.join("a-filled.pdf")).unwrap();
    assert!(saved.starts_with(&form("")) && saved.len() > form("").len());
    assert!(!show.status().contains("not saved"));
    let quit = show
        .session
        .viewer
        .event(Event::Key(KeyCode::Char('q').into()));
    assert_eq!(quit, Flow::Quit);

    // The copy has everything in it, and one can go on with it.
    show.go(&serve_paper(saved, ""));
    show.until_read();
    show.session.press("\t");
    assert_eq!(show.session.viewer.typed_text(), "Ngọc");
}

#[test]
fn boxes_and_menus_of_forms_work() {
    let mut show = Show::new();
    show.set_room(8 << 20);
    show.go(&serve_paper(form(""), ""));
    show.until_read();
    let is_dark = |[r, _, _]: [u8; 3]| r < 100;
    let inside = ((105.0, 125.0), (605.0, 625.0));
    // The file does not say how the box looks, so Ocelot does.
    show.session.until("the box", |viewer| {
        let page = viewer.page().unwrap();
        let prints = &page.borrow().painting.prints;
        prints[0].before.is_some()
    });
    show.session.press("d");
    let above = show.session.viewer.top() * CELL.1;
    assert_eq!(count(&show.see(), inside, above, is_dark), 0);
    assert!(!show.session.viewer.page().unwrap().borrow().is_used());
    show.session.press("f");
    let Mode::Hints(hints) = &show.session.viewer.mode else {
        panic!("no labels");
    };
    let labels: Vec<String> = hints.shown().map(|(_, label)| label.text.clone()).collect();
    assert_eq!(labels.len(), 4);
    show.session.press(&labels[2]);
    show.until_filled();
    assert!(count(&show.see(), inside, above, is_dark) > 5);
    assert!(show.session.viewer.page().unwrap().borrow().is_unsaved());

    show.session.press("f");
    show.session.press(&labels[3]);
    assert!(matches!(show.session.viewer.mode, Mode::Choose(_)));
    show.session.press("viet\n");
    show.until_filled();
    let is_red = |[r, g, b]: [u8; 3]| r > 150 && g < 120 && b < 120;
    let menu = ((100.0, 400.0), (550.0, 580.0));
    // The menu may have scrolled the page.
    let above = show.session.viewer.top() * CELL.1;
    assert!(count(&show.see(), menu, above, is_red) > 20);
}

#[test]
fn closing_a_tab_with_a_form_asks_first() {
    let here = serve_with(|_| b"200 OK\r\nContent-Type: text/html\r\n\r\n<p>Something".to_vec()).0;
    let mut show = Show::new();
    show.go(&here);
    let guard = show.session.runtime.enter();
    show.session.viewer.open_tab(Request::get(here), true, None);
    drop(guard);
    show.go(&serve_paper(form(""), ""));
    show.until_read();
    show.session.press("\tName\n");
    show.until_filled();
    show.session.press("x");
    assert!(show.status().contains("Close it?"), "{}", show.status());
    show.session.press("n");
    assert_eq!(show.session.viewer.others.len(), 1);
    show.session.press("x");
    show.session.press("y");
    assert!(show.session.viewer.others.is_empty());
}

#[test]
fn switches_that_load_a_form_again_ask_first() {
    let mut show = Show::new();
    show.session.viewer.is_dark = true;
    show.go(&serve_paper(form(""), ""));
    show.until_read();
    show.session.press("\tName\n");
    show.until_filled();
    show.session.press("w");
    assert!(show.status().contains("Reload it?"), "{}", show.status());
    show.session.press("n");
    assert!(show.session.viewer.tab.loading.is_none());
    assert!(show.session.viewer.page().unwrap().borrow().is_unsaved());
    show.session.press("w");
    show.session.press("y");
    assert!(show.session.viewer.tab.loading.is_some());
}

/// Who goes back and follows another link could not go forward to the form anymore.
#[test]
fn forms_that_nobody_could_go_back_to_get_a_tab() {
    let here = serve_with(|_| b"200 OK\r\nContent-Type: text/html\r\n\r\n<p>Something".to_vec()).0;
    let mut show = Show::new();
    show.go(&here);
    show.go(&serve_paper(form(""), ""));
    show.until_read();
    show.session.press("\tName\n");
    show.until_filled();
    show.session.press("H");
    show.go(&here.join("other").unwrap());
    assert!(show.message().contains("its own tab"), "{}", show.message());
    let viewer = &mut show.session.viewer;
    assert_eq!((viewer.others.len(), viewer.place), (1, 0));
    assert_eq!(viewer.tab.history.len(), 2);
    viewer.switch_tab(1);
    assert!(viewer.page().unwrap().borrow().is_unsaved());
}

#[test]
fn people_learn_why_a_form_cannot_be_filled_in() {
    // The author allows nothing. The password is empty.
    let mut show = Show::new();
    show.set_room(8 << 20);
    show.go(&serve_paper(
        include_bytes!("../pdf/locked/form-forbidden.pdf").to_vec(),
        "",
    ));
    show.until_read();
    show.session.press("fs");
    show.session
        .until("a reason", |viewer| viewer.message.is_some());
    assert!(
        show.message().contains("does not allow"),
        "{}",
        show.message()
    );
    assert!(matches!(show.session.viewer.mode, Mode::Normal));
    show.session.press("\t");
    assert!(
        show.message().contains("No text fields"),
        "{}",
        show.message()
    );
}
