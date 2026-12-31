use super::*;
use crate::cell_font::char_width;

pub fn page(url: &str, html: &str, cols: usize) -> Page {
    Page::new(Url::parse(url).unwrap(), html.to_owned(), cols, 9).unwrap()
}

/// A browser of 80x10 cells that shows a 50-row page with two links.
pub fn viewer() -> Viewer {
    let mut viewer = Viewer::new(80, 10, Loader::forgetful());
    show(&mut viewer, "https://a.test/one", &long_page());
    viewer
}

fn long_page() -> String {
    let rows: String = (0..46).map(|row| format!("<br>row {row}")).collect();
    format!(
        "<style>*{{margin:0}}</style><title>One</title><a href=/two>two</a> <a href=#end>end</a>\
         <a href=mailto:x>mail</a>{rows}<p id=end>end</p><p>1</p><p>2</p>"
    )
}

pub fn show(viewer: &mut Viewer, url: &str, html: &str) {
    viewer.load(
        Request::get(Url::parse(url).unwrap()),
        Target::New,
        Reuse::Allowed,
    );
    let page = page(url, html, viewer.cols);
    arrive(viewer, page);
}

/// What happens when a page has loaded.
pub fn arrive(viewer: &mut Viewer, page: Page) {
    viewer.loaded(Ok(Visit::Page(Box::new(page))));
}

pub fn press(viewer: &mut Viewer, keys: &str) {
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\x1b' => KeyCode::Esc,
            '\x08' => KeyCode::Backspace,
            _ => KeyCode::Char(c),
        };
        assert_eq!(viewer.event(Event::Key(code.into())), Flow::Continue);
    }
}

/// What the cells of the screen show, as a terminal would draw it.
pub fn cells(viewer: &Viewer) -> Vec<Vec<char>> {
    let mut cells = vec![vec![' '; viewer.cols]; viewer.height];
    let (mut row, mut col) = (0, 0);
    let frame = viewer.frame();
    let mut chars = frame.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            assert_eq!(chars.next(), Some('['));
            let mut text = String::new();
            while !text.ends_with(|c: char| c.is_ascii_alphabetic()) {
                text.push(chars.next().unwrap());
            }
            if let Some(place) = text.strip_suffix('H') {
                let (y, x) = place.split_once(';').unwrap();
                (row, col) = (y.parse().unwrap(), x.parse().unwrap());
                (row, col) = (row - 1, col - 1);
            }
        } else {
            cells[row][col] = c;
            col += char_width(c);
        }
    }
    cells
}

pub fn scroll(viewer: &Viewer) -> usize {
    viewer.tab.history[viewer.tab.current].scroll
}

pub fn loading(viewer: &Viewer) -> Option<(&str, Target)> {
    viewer
        .tab
        .loading
        .as_ref()
        .map(|loading| (loading.url.as_str(), loading.target))
}

#[test]
fn scrolling_stops_at_both_ends() {
    let mut viewer = viewer();
    press(&mut viewer, "k");
    assert_eq!(scroll(&viewer), 0);
    press(&mut viewer, "jjd");
    assert_eq!(scroll(&viewer), 6);
    press(&mut viewer, "G");
    assert_eq!(scroll(&viewer), 50 - 9);
    press(&mut viewer, "j ");
    assert_eq!(scroll(&viewer), 50 - 9);
    press(&mut viewer, "g");
    assert_eq!(scroll(&viewer), 0);
}

#[test]
fn hints_follow_links() {
    let mut viewer = viewer();
    press(&mut viewer, "fs");
    assert_eq!(loading(&viewer), Some(("https://a.test/two", Target::New)));
}

#[test]
fn hints_ignore_letters_that_match_nothing() {
    let mut viewer = viewer();
    press(&mut viewer, "fz");
    assert!(matches!(&viewer.mode, Mode::Hints(Hints { typed, .. }) if typed.is_empty()));
    press(&mut viewer, "\x1b");
    assert!(matches!(viewer.mode, Mode::Normal));
    assert_eq!(loading(&viewer), None);
}

#[test]
fn all_hints_can_be_read() {
    let mut viewer = viewer();
    let story = |row: usize| {
        format!(
            "<div>{row}.<a href=/v{row}>^</a><a href=/s{row}>Story</a> <a href=/a{row}>A</a></div>"
        )
    };
    let stories: String = (1..=9).map(story).collect();
    let html = format!("<style>* {{ margin: 0 }}</style>{stories}");
    show(&mut viewer, "https://a.test/", &html);
    press(&mut viewer, "jf");
    let frame = viewer.frame();
    let mut screen = vec![vec!['.'; 80]; 10];
    for part in frame.split("\x1b[0;1;30;4").skip(1) {
        let before = &frame[..part.as_ptr() as usize - frame.as_ptr() as usize];
        let place = before.rsplit("\x1b[").nth(1).unwrap();
        let (row, col) = place.trim_end_matches('H').split_once(';').unwrap();
        let (row, col): (usize, usize) = (row.parse().unwrap(), col.parse().unwrap());
        let text = part.split("\x1b[22;1m").nth(1).unwrap();
        for (place, c) in text.split('\x1b').next().unwrap().chars().enumerate() {
            screen[row - 1][col - 1 + place] = c;
        }
    }
    let rows: Vec<String> = screen.iter().map(|row| row.iter().collect()).collect();
    assert!(rows[0].starts_with("SS.SA....SD."), "{rows:#?}");
    let Mode::Hints(Hints { labels: hints, .. }) = &viewer.mode else {
        panic!("no labels");
    };
    assert_eq!(hints.len(), 27);
    for label in hints {
        let text = label.text.to_ascii_uppercase();
        assert!(rows[label.spot.row].contains(&text), "{text} {rows:#?}");
    }
}

#[test]
fn links_within_the_page_scroll_and_can_be_undone() {
    let mut viewer = viewer();
    press(&mut viewer, "jf");
    assert!(
        viewer.message.is_some(),
        "the links have scrolled out of view"
    );
    press(&mut viewer, "gfa");
    assert_eq!(loading(&viewer), None);
    // Row 47 has the target, but the page can only scroll to 41.
    assert_eq!((scroll(&viewer), viewer.tab.history.len()), (41, 2));
    press(&mut viewer, "H");
    assert_eq!(scroll(&viewer), 0);
    press(&mut viewer, "L");
    assert_eq!(scroll(&viewer), 41);
}

#[test]
fn links_can_open_boxes_on_screen() {
    let lines = "<p>line</p>".repeat(20);
    let html = format!(
        "<style>* {{ margin: 0 }} #it {{ display: none; position: fixed; top: 32px; left: 80px }} #it:target {{ display: block }}</style>
        {lines}<a href=#it>open</a><div id=it>the box <a href=#none>close</a></div>{lines}"
    );
    let mut viewer = viewer();
    show(&mut viewer, "https://a.test/box", &html);
    press(&mut viewer, &"j".repeat(15));
    let row = |viewer: &Viewer| {
        let rows = cells(viewer)
            .into_iter()
            .map(|row| row.into_iter().collect::<String>());
        rows.into_iter().position(|row| row.contains("the box"))
    };
    let go = |viewer: &mut Viewer, part: &str| {
        viewer.open(Url::parse(&format!("https://a.test/box{part}")).unwrap());
        (scroll(viewer), row(viewer))
    };
    assert_eq!((scroll(&viewer), row(&viewer)), (15, None));
    assert_eq!(go(&mut viewer, "#it"), (15, Some(2)));
    press(&mut viewer, "j");
    assert_eq!((scroll(&viewer), row(&viewer)), (16, Some(1)));
    assert_eq!(go(&mut viewer, "#none"), (16, None));
    viewer.go(-1);
    assert_eq!((scroll(&viewer), row(&viewer)), (16, Some(2)));
    viewer.go(-1);
    assert_eq!((scroll(&viewer), row(&viewer)), (15, None));
}

#[test]
fn links_within_the_page_can_open_parts_of_it() {
    let html = "<style>*{margin:0} #menu, #end { display: none } :target { display: block !important }</style>
        <a href=#menu>open</a><p id=menu>Menu <a href=#none>close</a></p><p>Text</p><p id=end>End</p><a href=#other>nothing</a>";
    let mut viewer = viewer();
    show(&mut viewer, "https://a.test/menu", html);
    let shown = |viewer: &Viewer| {
        let text: String = cells(viewer).into_iter().flatten().collect();
        let words = ["Menu", "Text", "End"].into_iter();
        words
            .filter(|word| text.contains(word))
            .collect::<Vec<_>>()
            .join(",")
    };
    let go = |viewer: &mut Viewer, part: &str| {
        viewer.open(Url::parse(&format!("https://a.test/menu{part}")).unwrap());
        shown(viewer)
    };
    assert_eq!(shown(&viewer), "Text");
    assert_eq!(go(&mut viewer, "#menu"), "Menu,Text");
    // There is no such part, but the menu is not the one any more.
    assert_eq!(go(&mut viewer, "#none"), "Text");
    assert_eq!(viewer.message, None);
    let before = viewer.tab.history.len();
    assert_eq!(go(&mut viewer, "#other"), "Text");
    assert!(viewer.message.is_some() && viewer.tab.history.len() == before);
    assert_eq!(go(&mut viewer, "#end"), "Text,End");
    for expected in ["Text", "Menu,Text", "Text"] {
        viewer.go(-1);
        assert_eq!(shown(&viewer), expected);
    }
    viewer.go(1);
    assert_eq!(shown(&viewer), "Menu,Text");
}

#[test]
fn styles_follow_what_the_user_enters() {
    let html = "<style>p { display: none } input:invalid + p, input:checked ~ p { display: block }</style>
        <form><input required value=x><p>Please fill this in</p></form><select><option>1<option>2</select><i>-</i>
        <style>select:has(:checked:last-child) + i { display: none }</style>";
    let mut viewer = viewer();
    show(&mut viewer, "https://a.test/form", html);
    let has = |viewer: &Viewer, text: &str| {
        cells(viewer)
            .into_iter()
            .flatten()
            .collect::<String>()
            .contains(text)
    };
    assert!(!has(&viewer, "fill this in"));
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "\x08\x1b");
    assert!(has(&viewer, "fill this in"));
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "y\x1b");
    assert!(!has(&viewer, "fill this in"));

    let mut viewer = form(
        "<style>select:has(:checked:last-child) + p { display: none }</style><select><option>One<option>Two</select><p>Note</p>",
    );
    assert!(has(&viewer, "Note"));
    press(&mut viewer, "fstwo\n");
    assert!(has(&viewer, "Two") && !has(&viewer, "Note"));

    let temp = files::Temp::new("states");
    std::fs::create_dir_all(&temp.0).unwrap();
    std::fs::write(temp.0.join("a.txt"), "x").unwrap();
    let mut viewer =
        form("<style>:valid + p { display: none }</style><input type=file required><p>Note</p>");
    viewer.source = format!("{}/", temp.0.display());
    assert!(has(&viewer, "Note"));
    press(&mut viewer, "fsa.txt\n");
    assert!(has(&viewer, "a.txt") && !has(&viewer, "Note"));
}

#[test]
fn links_the_browser_cannot_open_say_so() {
    let mut viewer = viewer();
    press(&mut viewer, "fd");
    assert_eq!(viewer.message.as_deref(), Some("Cannot open mailto: links"));
    assert_eq!(loading(&viewer), None);
}

#[test]
fn addresses_can_be_copied() {
    let mut viewer = Viewer::new(80, 10, Loader::forgetful());
    press(&mut viewer, "c");
    let message = Some("There is no page to copy the address of");
    assert_eq!(
        (viewer.message.as_deref(), &viewer.copied),
        (message, &None)
    );
    show(
        &mut viewer,
        "https://a.test/H%C3%A0?a=b%20c#d",
        "<input><a href='javascript:x()'>script</a> <a href='mèo?q=1&amp;r=2'>cat</a> \
         <a href='mailto:me@a.test?subject=Hi'>mail</a> <a href='ftp://a.test/file'>file</a> \
         <button>use</button>",
    );
    press(&mut viewer, "C");
    let Mode::Hints(Hints { labels: hints, .. }) = &viewer.mode else {
        panic!("no labels");
    };
    assert_eq!(hints.len(), 3);
    assert!(viewer.status().left.contains("copy its address"));
    assert_eq!(viewer.copied, None);
    press(&mut viewer, "\x1b");
    for (keys, copied, message) in [
        (
            "c",
            "https://a.test/H%C3%A0?a=b%20c#d",
            "Copied https://a.test/Hà?a=b%20c#d",
        ),
        (
            "Cs",
            "https://a.test/m%C3%A8o?q=1&r=2",
            "Copied https://a.test/mèo?q=1&r=2",
        ),
        ("Ca", "me@a.test", "Copied me@a.test"),
        ("Cd", "ftp://a.test/file", "Copied ftp://a.test/file"),
    ] {
        press(&mut viewer, keys);
        assert_eq!(viewer.copied.take(), Some((Clip::Board, copied.into())));
        assert_eq!(viewer.message.as_deref(), Some(message));
        assert!(matches!(viewer.mode, Mode::Normal));
        assert_eq!((loading(&viewer), viewer.others.len()), (None, 0));
    }
    show(&mut viewer, "https://a.test/", "<button>use</button>");
    press(&mut viewer, "C");
    assert_eq!(viewer.message.as_deref(), Some("No links on this screen"));
}

#[test]
fn very_long_addresses_are_not_copied() {
    let mut viewer = viewer();
    let start = "https://a.test/";
    let mut copy = |len: usize| {
        let address = format!("{start}{}", "x".repeat(len - start.len()));
        show(&mut viewer, &address, "text");
        press(&mut viewer, "c");
        (viewer.copied.take(), viewer.message.take().unwrap())
    };
    assert_eq!(
        copy(LONGEST_COPY).0.map(|(_, text)| text.len()),
        Some(LONGEST_COPY)
    );
    let message = "This address is too long to copy".to_owned();
    assert_eq!(copy(LONGEST_COPY + 1), (None, message));
}

#[test]
fn going_back_restores_the_page_and_place() {
    let mut viewer = viewer();
    press(&mut viewer, "jjj");
    show(&mut viewer, "https://a.test/two", "short");
    assert_eq!(scroll(&viewer), 0);
    press(&mut viewer, "\x08");
    assert_eq!((viewer.tab.current, scroll(&viewer)), (0, 3));
    press(&mut viewer, "H");
    assert_eq!(viewer.message.as_deref(), Some("No page to go back to"));
    // A new page replaces the ones ahead.
    show(&mut viewer, "https://a.test/three", "short");
    let urls: Vec<_> = viewer
        .tab
        .history
        .iter()
        .map(|entry| entry.url.path())
        .collect();
    assert_eq!(urls, ["/one", "/three"]);
}

#[test]
fn distant_pages_are_loaded_again() {
    let mut viewer = viewer();
    press(&mut viewer, "jj");
    for number in 0..=KEPT_PAGES {
        show(&mut viewer, &format!("https://a.test/{number}"), "short");
    }
    for _ in 0..KEPT_PAGES {
        press(&mut viewer, "H");
        assert_eq!(loading(&viewer), None);
    }
    press(&mut viewer, "H");
    assert_eq!(
        loading(&viewer),
        Some(("https://a.test/one", Target::Existing(0)))
    );
    arrive(&mut viewer, page("https://a.test/one", &long_page(), 80));
    assert_eq!((viewer.tab.current, scroll(&viewer)), (0, 2));
}

#[test]
fn a_failed_load_keeps_the_current_page() {
    let mut viewer = viewer();
    press(&mut viewer, "jfs");
    press(&mut viewer, "gfs");
    viewer.loaded(Err("it broke".into()));
    assert_eq!(
        (viewer.tab.history.len(), viewer.message.as_deref()),
        (1, Some("it broke"))
    );
    assert!(viewer.frame().contains("it broke"));
}

#[test]
fn escape_stops_loading() {
    let mut viewer = viewer();
    press(&mut viewer, "r");
    assert_eq!(
        loading(&viewer),
        Some(("https://a.test/one", Target::Existing(0)))
    );
    press(&mut viewer, "\x1b");
    assert_eq!(loading(&viewer), None);
}

#[test]
fn addresses_can_be_typed_and_pasted() {
    let mut viewer = viewer();
    press(&mut viewer, "oexample.org/x");
    viewer.event(Event::Paste("y\n".into()));
    press(&mut viewer, "\x08z\n");
    assert_eq!(
        loading(&viewer),
        Some(("https://example.org/xz", Target::New))
    );
    press(&mut viewer, "oftp://x\n");
    assert!(viewer.message.is_some());
    assert!(
        matches!(viewer.mode, Mode::Address { .. }),
        "the text stays for correction"
    );
}

#[test]
fn resizing_lays_the_page_out_again() {
    let mut viewer = viewer();
    let text = "<title>Two</title>".to_string() + &"word ".repeat(400);
    show(&mut viewer, "https://a.test/two", &text);
    press(&mut viewer, "G");
    viewer.event(Event::Resize(40, 10));
    viewer.fit_page();
    let page = viewer.page().unwrap();
    assert_eq!(page.borrow().painting.grid.cols, 40);
    assert!(scroll(&viewer) > viewer.last_scroll() / 2);
    // Another page in the history is only laid out again once it is visited.
    press(&mut viewer, "H");
    assert_eq!(viewer.page().unwrap().borrow().painting.grid.cols, 40);
}

#[test]
fn frames_fill_the_terminal_and_nothing_more() {
    let mut viewer = viewer();
    for keys in ["", "f", "\x1bo", "\x1bG"] {
        press(&mut viewer, keys);
        let frame = viewer.frame();
        assert!(!frame.contains('\n'));
        assert!(frame.contains("\x1b[10;1H") && !frame.contains("\x1b[11;"));
    }
    // It must not break on a terminal too small to be useful either.
    viewer.event(Event::Resize(1, 1));
    viewer.fit_page();
    viewer.frame();
}

#[test]
fn page_titles_cannot_send_terminal_commands() {
    let mut viewer = viewer();
    show(
        &mut viewer,
        "https://a.test/evil",
        "<title>x\x1b]0;pwned\x07y\u{9b}2J</title>\x1b[31mhi",
    );
    let frame = viewer.frame();
    assert!(!frame.contains("\x1b]") && !frame.contains('\u{9b}') && !frame.contains("\x1b[31m"));
}

pub const FORM: &str = "<title>Form</title><style>*{margin:0}</style><form action=/s>\
    <input name=q value=a><br><input type=password name=p><br><textarea name=t></textarea><br>\
    <select name=s><option>Red<option>Green<option>Blue</select><br><button>Go</button></form>";

pub fn form(html: &str) -> Viewer {
    let mut viewer = Viewer::new(80, 10, Loader::forgetful());
    show(&mut viewer, "https://a.test/form", html);
    viewer
}

pub fn press_key(viewer: &mut Viewer, code: KeyCode) {
    assert_eq!(viewer.event(Event::Key(code.into())), Flow::Continue);
}

#[test]
fn fields_can_be_filled_in_and_sent() {
    let mut viewer = form(FORM);
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "bqj");
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "secret");
    let frame = viewer.frame();
    assert!(frame.contains("abqj") && frame.contains("••••••") && !frame.contains("secret"));
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "x\ny\x1b");
    assert_eq!(loading(&viewer), None);
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "\n");
    let url = "https://a.test/s?q=abqj&p=secret&t=x%0D%0Ay&s=Red";
    assert_eq!(loading(&viewer), Some((url, Target::New)));
}

#[test]
fn tab_goes_around_the_text_fields() {
    let mut viewer = form(FORM);
    let field = |viewer: &Viewer| viewer.active().unwrap();
    press_key(&mut viewer, KeyCode::Tab);
    let first = field(&viewer);
    press_key(&mut viewer, KeyCode::BackTab);
    let last = field(&viewer);
    assert_ne!(first, last);
    press_key(&mut viewer, KeyCode::Tab);
    assert_eq!(field(&viewer), first);
    show(&mut viewer, "https://a.test/none", "nothing here");
    press_key(&mut viewer, KeyCode::Tab);
    assert_eq!(
        viewer.message.as_deref(),
        Some("No text fields on this page")
    );
}

#[test]
fn menus_can_be_searched() {
    let mut viewer = form(FORM);
    press(&mut viewer, "ff");
    let Mode::Choose(menu) = &viewer.mode else {
        panic!("the menu did not open")
    };
    let select = menu.select;
    assert!(viewer.frame().contains("Green"));
    press(&mut viewer, "bl");
    assert!(!viewer.frame().contains("Green"));
    press(&mut viewer, "\n");
    assert!(matches!(viewer.mode, Mode::Normal));
    let page = viewer.page().unwrap();
    let page = page.borrow();
    assert_eq!(page.chosen(select.node), [page.choices(select.node)[2].id]);
}

#[test]
fn fields_scroll_into_view_and_follow_the_page() {
    let mut viewer = form(&format!("{}{FORM}", "<p>text</p>".repeat(30)));
    press_key(&mut viewer, KeyCode::Tab);
    assert!((22..=30).contains(&scroll(&viewer)));
    for (cols, rows) in [(40, 5), (1, 1), (80, 10)] {
        viewer.event(Event::Resize(cols, rows));
        viewer.fit_page();
        viewer.frame();
    }
    press(&mut viewer, "b");
    assert!(viewer.frame().contains("ab"));
}

#[test]
fn text_is_kept_when_another_page_replaces_the_one_being_edited() {
    let mut viewer = form(FORM);
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "bc");
    show(&mut viewer, "https://a.test/two", "short");
    assert!(matches!(viewer.mode, Mode::Normal));
    press(&mut viewer, "H");
    assert!(viewer.frame().contains("abc"));
}

#[test]
fn posted_forms_are_not_sent_again_unasked() {
    let mut viewer = form("<form method=post action=/s><input name=q></form>");
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "\n");
    let mut answer = page("https://a.test/s", "<p id=x>done", 80);
    answer.is_answer = true;
    arrive(&mut viewer, answer);
    press(&mut viewer, "r");
    assert_eq!(loading(&viewer), None);
    // The page also stays in memory, however far back it is, and so do links into it.
    viewer.open(Url::parse("https://a.test/s#x").unwrap());
    for number in 0..KEPT_PAGES + 2 {
        show(&mut viewer, &format!("https://a.test/{number}"), "short");
    }
    let kept: Vec<_> = viewer
        .tab
        .history
        .iter()
        .map(|e| e.page.is_some())
        .collect();
    assert_eq!(kept[..4], [false, true, true, false]);
}

#[test]
fn a_page_that_a_form_redirects_to_can_be_loaded_again() {
    let mut viewer = form("<form method=post action=/s><input name=q></form>");
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "\n");
    arrive(&mut viewer, page("https://a.test/done", "done", 80));
    press(&mut viewer, "r");
    let target = Target::Existing(1);
    assert_eq!(loading(&viewer), Some(("https://a.test/done", target)));
}

#[test]
fn problems_are_reported_beside_the_page() {
    let mut viewer = viewer();
    let mut answer = page("https://a.test/gone", "Try the search instead", 80);
    answer.problem = Some("The server answered 404 Not Found".into());
    press(&mut viewer, "fs");
    arrive(&mut viewer, answer);
    let frame = viewer.frame();
    assert!(frame.contains("404 Not Found") && frame.contains("Try the search instead"));
    press(&mut viewer, "j");
    assert_eq!(viewer.message, None);
}

/// What is marked on screen, with a star at the one that the user has got to.
fn marked(viewer: &Viewer) -> Vec<String> {
    let frame = viewer.frame();
    let mut all = Vec::new();
    let palette = &viewer.palette;
    for (style, star) in [(&palette.found, ""), (&palette.current, "*")] {
        for part in frame.split(style).skip(1) {
            all.push(star.to_owned() + part.split('\x1b').next().unwrap());
        }
    }
    all
}

fn current(viewer: &Viewer) -> Option<usize> {
    viewer.tab.find.as_ref()?.current
}

#[test]
fn text_is_searched_while_the_user_types() {
    let mut viewer = viewer();
    press(&mut viewer, "jj/row 2");
    // Rows 2 and 20 to 29. The first is on the third row, below the links.
    assert_eq!((scroll(&viewer), current(&viewer)), (2, Some(0)));
    assert_eq!(marked(&viewer), ["*row 2"]);
    assert!(viewer.frame().contains("1 of 11"), "{}", viewer.frame());
    press(&mut viewer, "5");
    assert_eq!(viewer.tab.find.as_ref().unwrap().found.len(), 1);
    assert!((scroll(&viewer)..scroll(&viewer) + 9).contains(&26));
    press(&mut viewer, "\x08");
    assert_eq!((scroll(&viewer), current(&viewer)), (2, Some(0)));
    viewer.event(Event::Paste("9".into()));
    assert_eq!(marked(&viewer), ["*row 29"]);
    // Esc goes back to where the page was.
    press(&mut viewer, "\x1b");
    assert_eq!((scroll(&viewer), marked(&viewer).len()), (2, 0));
    assert!(matches!(viewer.mode, Mode::Normal));
}

#[test]
fn found_places_can_be_visited_in_a_circle() {
    let mut viewer = viewer();
    press(&mut viewer, "n");
    assert!(viewer.message.as_ref().unwrap().contains("Press /"));
    press(&mut viewer, "/row 4\n");
    // Rows 4 and 40 to 45.
    assert_eq!(current(&viewer), Some(0));
    press(&mut viewer, "nn");
    assert_eq!(current(&viewer), Some(2));
    assert_eq!(marked(&viewer).len(), 6);
    press(&mut viewer, "nnnn");
    assert_eq!((current(&viewer), scroll(&viewer)), (Some(6), 39));
    press(&mut viewer, "n");
    assert_eq!(current(&viewer), Some(0));
    assert!((scroll(&viewer)..scroll(&viewer) + 9).contains(&5));
    press(&mut viewer, "N");
    assert_eq!(current(&viewer), Some(6));
    // After scrolling, it goes on from what is on screen.
    press(&mut viewer, "gddd");
    assert_eq!(scroll(&viewer), 12);
    press(&mut viewer, "N");
    assert_eq!(current(&viewer), Some(0));
    press(&mut viewer, "ddn");
    assert_eq!(current(&viewer), Some(1));
    press(&mut viewer, "\x1b");
    assert_eq!(marked(&viewer), Vec::<String>::new());
}

#[test]
fn a_search_can_go_on_at_another_page() {
    let mut viewer = viewer();
    press(&mut viewer, "/ROW 7\n");
    assert_eq!(marked(&viewer), ["*row 7"]);
    show(&mut viewer, "https://a.test/two", "<p>A row 7<p>Row 77");
    assert_eq!(marked(&viewer), Vec::<String>::new());
    press(&mut viewer, "n");
    assert_eq!(marked(&viewer), ["Row 7", "*row 7"]);
    show(&mut viewer, "https://a.test/three", "<p>Nothing");
    press(&mut viewer, "n");
    let message = viewer.message.as_ref().unwrap();
    assert_eq!(message, "This page does not have “ROW 7”");
    press(&mut viewer, "/zzz");
    assert!(viewer.frame().contains("Not found"));
    press(&mut viewer, "\n");
    assert!(viewer.message.as_ref().unwrap().contains("“zzz”"));
}

#[test]
fn found_places_move_with_the_page() {
    let mut viewer = viewer();
    let text = "<style>*{margin:0}</style><p>".to_owned() + &"Some words and more. ".repeat(40);
    show(&mut viewer, "https://a.test/two", &text);
    press(&mut viewer, "/words\nnnnn");
    assert_eq!(current(&viewer), Some(4));
    viewer.event(Event::Resize(30, 10));
    viewer.fit_page();
    // The page is much longer now, but still shows the same place.
    assert_eq!(current(&viewer), Some(4));
    assert!(
        marked(&viewer)
            .iter()
            .all(|text| text.trim_start_matches('*') == "words")
    );
    assert!(marked(&viewer).contains(&"*words".to_owned()));
}

#[test]
fn the_page_can_change_while_the_user_types_what_to_find() {
    let mut viewer = viewer();
    press(&mut viewer, "/row 4");
    assert_eq!(viewer.tab.find.as_ref().unwrap().found.len(), 7);
    let before = viewer.tab.find.as_ref().unwrap().found[3].row();
    // The links at the top take more rows now.
    viewer.event(Event::Resize(8, 10));
    viewer.fit_page();
    press(&mut viewer, "2");
    let found = &viewer.tab.find.as_ref().unwrap().found;
    assert!(found.len() == 1 && found[0].row() > before);
    assert_eq!(marked(&viewer), ["*row 42"]);
}

/// The first rows on screen, without colors and spaces at the end.
pub fn rows(viewer: &Viewer, count: usize) -> Vec<String> {
    let frame = viewer.frame();
    let rows = frame.split(";1H").skip(1).take(count);
    let plain = rows.map(|row| {
        // The last command goes to the next row.
        let row = row.rsplit_once("\x1b[").map_or(row, |(row, _)| row);
        let mut text = String::new();
        for part in row.split("\x1b[") {
            let end = part.find(|c: char| c.is_ascii_alphabetic());
            text.push_str(end.map_or(part, |end| &part[end + 1..]));
        }
        text.trim_end().to_owned()
    });
    plain.collect()
}

fn delete(viewer: &mut Viewer) {
    viewer.event(Event::Key(KeyCode::Delete.into()));
}

#[test]
fn bookmarks_lead_back_to_a_page() {
    let mut viewer = viewer();
    press(&mut viewer, "M");
    assert!(viewer.message.as_ref().unwrap().contains("No bookmarks"));
    press(&mut viewer, "m");
    assert!(viewer.message.as_ref().unwrap().contains("Saved"));
    show(&mut viewer, "http://b.test/", "<title>Hà Nội</title>Two");
    press(&mut viewer, "mM");
    // The newest is first.
    let all = [" Hà Nội  http://b.test/", " One     a.test/one"];
    assert_eq!(rows(&viewer, 2), all);
    assert_eq!(rows(&viewer, 9)[2..], [""; 7]);
    assert!(
        viewer
            .frame()
            .contains(&format!("{} Hà Nội", viewer.palette.active))
    );
    press(&mut viewer, "one");
    assert_eq!(rows(&viewer, 2), [" One  a.test/one", ""]);
    press(&mut viewer, "\n");
    assert_eq!(loading(&viewer), Some(("https://a.test/one", Target::New)));
    assert!(matches!(viewer.mode, Mode::Normal));
}

#[test]
fn addresses_are_shown_with_their_letters() {
    let mut viewer = viewer();
    let coded = "https://b.test/H%C3%A0_N%E1%BB%99i%20x";
    show(&mut viewer, coded, "<title>City</title>Two");
    let status = |viewer: &Viewer| rows(viewer, 10).pop().unwrap();
    assert!(status(&viewer).contains("City  https://b.test/Hà_Nội%20x"));
    press(&mut viewer, "mM");
    assert_eq!(rows(&viewer, 1), [" City  b.test/Hà_Nội%20x"]);
    for words in ["hà_nội", "%E1%BB"] {
        press(&mut viewer, words);
        assert_eq!(rows(&viewer, 1), [" City  b.test/Hà_Nội%20x"]);
        press(&mut viewer, "\x1bM");
    }
    // Changing the address starts from the same text, and leads to the same place.
    press(&mut viewer, "\x1bO");
    assert!(status(&viewer).contains("https://b.test/Hà_Nội%20x"));
    press(&mut viewer, "y\n");
    let changed = format!("{coded}y");
    assert_eq!(loading(&viewer), Some((changed.as_str(), Target::New)));
    assert!(status(&viewer).contains("https://b.test/Hà_Nội%20xy"));
}

#[test]
fn bookmarks_can_be_removed_in_two_ways() {
    let mut viewer = viewer();
    press(&mut viewer, "mm");
    assert!(viewer.message.as_ref().unwrap().contains("Removed"));
    assert!(viewer.bookmarks.search("").is_empty());
    for name in ["x", "y", "z"] {
        let html = format!("<title>Page {name}</title>");
        show(&mut viewer, &format!("https://{name}.test/"), &html);
        press(&mut viewer, "m");
    }
    press(&mut viewer, "Mpage nothing\n");
    assert_eq!(rows(&viewer, 1), [""]);
    delete(&mut viewer);
    assert_eq!(viewer.bookmarks.search("").len(), 3);
    press(&mut viewer, "\x1bM");
    for _ in 0..5 {
        viewer.event(Event::Key(KeyCode::Down.into()));
    }
    delete(&mut viewer);
    assert_eq!(
        rows(&viewer, 3),
        [" Page z  z.test/", " Page y  y.test/", ""]
    );
    // The one before it is next.
    assert!(
        viewer
            .frame()
            .contains(&format!("{} Page y", viewer.palette.active))
    );
    delete(&mut viewer);
    delete(&mut viewer);
    assert!(viewer.bookmarks.search("").is_empty() && matches!(viewer.mode, Mode::Normal));
    assert_eq!(loading(&viewer), None);
}

#[test]
fn long_lists_of_bookmarks_scroll() {
    let mut viewer = viewer();
    for number in 0..30 {
        let url = Url::parse(&format!("https://a.test/{number}")).unwrap();
        let title = "A long title ".repeat(number);
        viewer.bookmarks.toggle(&url, &title).unwrap();
    }
    press(&mut viewer, "M");
    let first = &rows(&viewer, 9)[0];
    assert!(first.ends_with(" a.test/29"), "{first}");
    for _ in 0..3 {
        viewer.event(Event::Key(KeyCode::PageDown.into()));
    }
    // Twelve down, with nine on screen.
    let rows = rows(&viewer, 9);
    assert!(
        rows[0].ends_with(" a.test/25") && rows[8].ends_with(" a.test/17"),
        "{rows:#?}"
    );
    assert!(rows.iter().all(|row| width(row) <= 80));
    // A page that arrives in the meantime does not get in the way.
    show(&mut viewer, "https://b.test/", "New");
    assert!(matches!(
        viewer.mode,
        Mode::List(Listing { picked: 12, .. })
    ));
    press(&mut viewer, "\x1b");
    assert_eq!(
        viewer.page().unwrap().borrow().url.as_str(),
        "https://b.test/"
    );
}

/// Lets the user come to a file.
fn offer(viewer: &mut Viewer, name: &str) {
    let url = Url::parse(&format!("https://a.test/{name}")).unwrap();
    viewer.load(Request::get(url.clone()), Target::New, Reuse::Allowed);
    let response = crate::net::Response {
        url,
        body: vec![1; 2_300_000].into(),
        kind: "application/pdf".into(),
        charset: None,
        problem: None,
        demand: None,
        is_local: false,
        disposition: String::new(),
        refresh: None,
        ties: crate::policy::Ties::Any,
        edition: Default::default(),
        part: None,
    };
    viewer.loaded(Ok(Visit::File(Box::new(Offer::new(response, None)))));
    viewer.give_news();
}

#[test]
fn files_wait_until_the_user_has_time_for_them() {
    let mut viewer = viewer();
    viewer.folder = Some("/home/me/Files".into());
    press(&mut viewer, "o");
    offer(&mut viewer, "a.pdf");
    press(&mut viewer, "b.test");
    assert!(rows(&viewer, 10).last().unwrap().contains("Go to: b.test"));
    press(&mut viewer, "\x1b");
    viewer.give_news();
    let question = " Save a.pdf (2.3 MB) in /home/me/Files?  (y: yes, n: no)";
    assert!(rows(&viewer, 10).last().unwrap().starts_with(question));
    // The end of a long name shows what it is.
    press(&mut viewer, "n");
    offer(&mut viewer, "a-report-about-very-many-things-and-more.pdf");
    let question = rows(&viewer, 10).last().unwrap().clone();
    assert!(question.starts_with(" Save a-report-"), "{question}");
    let end = "more.pdf (2.3 MB) in /home/me/Files?  (y: yes, n: no)";
    assert!(
        question.contains('…') && question.contains(end),
        "{question}"
    );
}

#[test]
fn pages_cannot_offer_files_forever() {
    let mut viewer = viewer();
    viewer.folder = Some("/home/me/Files".into());
    for _ in 0..MAX_QUESTIONS {
        offer(&mut viewer, "a.pdf");
        assert!(matches!(viewer.mode, Mode::Confirm(Confirm::Save(_))));
        press(&mut viewer, "n");
    }
    offer(&mut viewer, "a.pdf");
    assert!(matches!(viewer.mode, Mode::Normal));
    let message = viewer.message.as_deref().unwrap();
    assert!(message.contains("keeps offering files"), "{message}");
    // Whatever the user does next is up to them.
    press(&mut viewer, "j");
    offer(&mut viewer, "a.pdf");
    assert!(matches!(viewer.mode, Mode::Confirm(_)));
}

#[test]
fn files_can_be_put_in_forms() {
    let temp = files::Temp::new("form");
    std::fs::create_dir_all(temp.0.join("in")).unwrap();
    for (name, size) in [("a.png", 1500), ("in/notes.txt", 3)] {
        std::fs::write(temp.0.join(name), vec![b'x'; size]).unwrap();
    }
    let html = "<style>*{margin:0}</style><form action=/s method=post enctype=multipart/form-data>\
        <input type=file name=f accept=image/*><br><button>Go";
    let mut viewer = form(html);
    viewer.source = format!("{}/", temp.0.display());
    let status = |viewer: &Viewer| rows(viewer, 10).pop().unwrap();
    let help = "Tab: complete, Enter to choose, Esc: cancel";
    press(&mut viewer, "fs");
    assert_eq!(rows(&viewer, 3), ["   in/", "   a.png       1.5 kB", ""]);
    assert_eq!(status(&viewer), format!(" File: {}", viewer.source));
    viewer.event(Event::Resize(130, 10));
    assert!(status(&viewer).ends_with(help));
    // The page is still there afterwards.
    press(&mut viewer, "\x1b");
    assert_eq!(rows(&viewer, 2), ["No file chosen", " Go"]);
    press(&mut viewer, "fszz\n");
    assert!(status(&viewer).contains("There is no file named /"));
    press_key(&mut viewer, KeyCode::Backspace);
    press_key(&mut viewer, KeyCode::Backspace);
    press_key(&mut viewer, KeyCode::Down);
    assert!(
        viewer
            .frame()
            .contains(&format!("{}   a.png", viewer.palette.active))
    );
    press_key(&mut viewer, KeyCode::Up);
    press_key(&mut viewer, KeyCode::Tab);
    assert_eq!(rows(&viewer, 1), ["   notes.txt      3 bytes"]);
    assert!(
        viewer
            .frame()
            .contains(&format!("{}   notes.txt", viewer.palette.active))
    );
    press(&mut viewer, "no\n");
    assert_eq!(rows(&viewer, 2), ["notes.txt", " Go"]);
    assert!(status(&viewer).contains("Chosen: notes.txt"));
    // The next search starts where this one ended.
    press(&mut viewer, "fs");
    assert!(status(&viewer).contains("/in/"));
    viewer.event(Event::Paste(format!("{} ", temp.0.join("a.png").display())));
    press(&mut viewer, "\n");
    assert_eq!(rows(&viewer, 1), ["a.png"]);
}

#[test]
fn words_can_be_searched_on_the_web() {
    let mut viewer = viewer();
    press(&mut viewer, "omargay cat\n");
    let usual = "https://duckduckgo.com/?q=margay%20cat";
    assert_eq!(loading(&viewer), Some((usual, Target::New)));

    // Changes in the file count at once.
    let temp = files::Temp::new("search");
    std::fs::create_dir_all(&temp.0).unwrap();
    let file = temp.0.join("settings");
    viewer.settings = Some(file.clone());
    std::fs::write(&file, "search = https://b.test/%s").unwrap();
    press(&mut viewer, "\x1bomargay\n");
    let own = Some(("https://b.test/margay", Target::New));
    assert_eq!(loading(&viewer), own);
    // The words stay when something is wrong, and addresses do not need the file.
    std::fs::write(&file, "find = x").unwrap();
    press(&mut viewer, "\x1bomargay\n");
    let message = viewer.message.clone().unwrap();
    assert!(
        message.ends_with("there is no such setting in line 1"),
        "{message}"
    );
    assert!(matches!(&viewer.mode, Mode::Address { prompt, .. } if prompt.text() == "margay"));
    press(&mut viewer, "\x1bob.test\n");
    assert_eq!(loading(&viewer), Some(("https://b.test/", Target::New)));
}
