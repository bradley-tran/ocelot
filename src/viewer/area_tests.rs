//! Uses pages with areas that scroll by themselves as a person would.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

use super::*;
use crate::viewer::frame_tests::serve_pages;
use crate::viewer::live_tests::{Session, screen};
use crate::viewer::tests::{press, press_key, rows, scroll};

/// Shows a page on a screen that has nine rows for it.
pub fn show(html: &str) -> Viewer {
    let mut viewer = Viewer::new(80, 10, Loader::forgetful());
    add(&mut viewer, "https://a.test/", html);
    viewer
}

pub fn add(viewer: &mut Viewer, url: &str, html: &str) {
    viewer.has_panes = true;
    let url = Url::parse(url).unwrap();
    viewer.load(Request::get(url.clone()), Target::New, Reuse::Allowed);
    let html = format!("<style>* {{ margin: 0 }}</style>{html}");
    let page = Page::with_areas(url, html, viewer.cols, viewer.rows).unwrap();
    viewer.loaded(Ok(Visit::Page(Box::new(page))));
}

pub fn lines(name: &str, count: usize) -> String {
    let lines = (1..=count).map(|line| format!("<p id={name}{line}>{name} {line}</p>"));
    lines.collect()
}

/// A menu beside a text. The page is longer than the screen because of the text.
fn beside() -> String {
    format!(
        "<div style='display: flex'><nav aria-label=Chapters style='width: 160px; height: 144px; overflow: auto'>{}\
         </nav><div>{}</div></div>",
        lines("chapter", 30),
        lines("text", 30)
    )
}

/// An app that never scrolls as a whole.
fn app() -> String {
    format!(
        "<div style='height: 100vh; display: flex; flex-direction: column'><p>Head</p>\
         <main style='flex: 1; min-height: 0; overflow: auto'>{}</main></div>",
        lines("line", 40)
    )
}

pub fn mouse(viewer: &mut Viewer, kind: MouseEventKind, (col, row): (u16, u16)) {
    let event = MouseEvent {
        kind,
        column: col,
        row,
        modifiers: KeyModifiers::NONE,
    };
    viewer.event(Event::Mouse(event));
}

pub fn click(viewer: &mut Viewer, place: (u16, u16)) {
    mouse(viewer, MouseEventKind::Down(MouseButton::Left), place);
    mouse(viewer, MouseEventKind::Up(MouseButton::Left), place);
}

pub fn areas(viewer: &Viewer) -> Vec<usize> {
    let page = viewer.page().unwrap();
    let page = page.borrow();
    page.painting.panes.iter().map(|pane| pane.scroll).collect()
}

fn left(viewer: &Viewer) -> String {
    viewer.status().left.trim().to_owned()
}

/// What is in the first and in the last row of the screen, without the marks.
fn ends(viewer: &Viewer) -> [String; 2] {
    let rows = rows(viewer, 9);
    [&rows[0], &rows[8]].map(|row| row.replace('▐', " ").trim_end().to_owned())
}

#[test]
fn the_keys_scroll_the_area_that_the_user_has_chosen() {
    let mut viewer = show(&beside());
    assert_eq!(ends(&viewer)[0], format!("{:20}text 1", "chapter 1"));
    // The page can scroll itself, so nothing else does for now.
    press(&mut viewer, "j");
    assert_eq!((scroll(&viewer), areas(&viewer)), (1, vec![0]));
    press(&mut viewer, "kejj");
    assert_eq!((scroll(&viewer), areas(&viewer)), (0, vec![2]));
    assert_eq!(ends(&viewer)[0], format!("{:20}text 1", "chapter 3"));
    let help = "The keys scroll this area “Chapters”  (e: next area, Esc: the page)";
    assert_eq!(left(&viewer), help);
    press(&mut viewer, "G");
    assert_eq!((scroll(&viewer), areas(&viewer)), (0, vec![21]));
    assert!(viewer.status().right.contains("100%"));
    assert_eq!(ends(&viewer)[1], format!("{:20}text 9", "chapter 30"));
    // At its end, the page stays where it is.
    press(&mut viewer, "jg\x1bG");
    assert_eq!((scroll(&viewer), areas(&viewer)), (21, vec![0]));
    press(&mut viewer, "e");
    let message = "Nothing on this screen scrolls by itself";
    assert_eq!(viewer.message.as_deref(), Some(message));
}

#[test]
fn the_only_area_scrolls_without_being_chosen() {
    let mut viewer = show(&app());
    assert_eq!(ends(&viewer), ["Head", "line 8"]);
    press(&mut viewer, "jj");
    assert_eq!(ends(&viewer), ["Head", "line 10"]);
    press(&mut viewer, "G");
    assert_eq!(ends(&viewer), ["Head", "line 40"]);
    press(&mut viewer, "g ");
    assert_eq!(areas(&viewer), [7]);
    assert!(!left(&viewer).contains("Esc"));
}

#[test]
fn the_wheel_scrolls_what_is_under_the_mouse() {
    let inner = format!(
        "<div style='height: 64px; overflow: auto'>{}</div>",
        lines("inner", 30)
    );
    let html = format!(
        "<div style='height: 144px; width: 320px; overflow: auto'>{}{inner}{}</div>{}",
        lines("outer", 2),
        lines("rest", 20),
        lines("text", 30),
    );
    let mut viewer = show(&html);
    let down = MouseEventKind::ScrollDown;
    mouse(&mut viewer, down, (60, 3));
    assert_eq!((scroll(&viewer), areas(&viewer)), (3, vec![0, 0]));
    mouse(&mut viewer, MouseEventKind::ScrollUp, (60, 3));
    mouse(&mut viewer, down, (3, 3));
    assert_eq!((scroll(&viewer), areas(&viewer)), (0, vec![0, 3]));
    for _ in 0..8 {
        mouse(&mut viewer, down, (3, 3));
    }
    assert_eq!((scroll(&viewer), areas(&viewer)), (0, vec![0, 26]));
    // Once it is at its end, the one around it goes on, and then the page.
    mouse(&mut viewer, down, (3, 3));
    assert_eq!((scroll(&viewer), areas(&viewer)), (0, vec![3, 26]));
    for _ in 0..10 {
        mouse(&mut viewer, down, (3, 3));
    }
    assert_eq!(areas(&viewer), [17, 26]);
    assert_eq!(scroll(&viewer), 15);
}

#[test]
fn a_click_chooses_an_area() {
    let mut viewer = show(&beside());
    click(&mut viewer, (3, 3));
    press(&mut viewer, "j");
    assert_eq!((scroll(&viewer), areas(&viewer)), (0, vec![1]));
    click(&mut viewer, (40, 3));
    press(&mut viewer, "j");
    assert_eq!((scroll(&viewer), areas(&viewer)), (1, vec![1]));
}

#[test]
fn searches_go_into_areas() {
    let mut viewer = show(&beside());
    press(&mut viewer, "/chapter 2");
    let marked = |viewer: &Viewer| {
        let page = viewer.page().unwrap();
        let rows = viewer.found_rows().unwrap();
        let (row, _) = page.borrow().painting.seen(rows.start, 0..1).unwrap();
        (row, rows.len())
    };
    assert_eq!((scroll(&viewer), marked(&viewer)), (0, (1, 1)));
    press(&mut viewer, "0");
    assert_eq!(areas(&viewer), [12]);
    assert_eq!((scroll(&viewer), marked(&viewer)), (0, (7, 1)));
    let color = &viewer.palette.current;
    assert!(viewer.frame().contains(&format!("{color}chapter 20")));
    // Everything goes back if the user gives up.
    press(&mut viewer, "\x1b");
    assert_eq!(areas(&viewer), [0]);

    press(&mut viewer, "/ 28\nn");
    // The text comes first, and then what is only in the area.
    assert_eq!((scroll(&viewer), areas(&viewer)), (5, vec![20]));
    press(&mut viewer, "n");
    assert_eq!((scroll(&viewer), areas(&viewer)), (21, vec![20]));
    assert!(viewer.shows_found());
}

#[test]
fn links_lead_to_parts_in_areas() {
    let html = app().replace("Head", "<a href=#line20>Go</a>");
    let mut viewer = show(&html);
    press(&mut viewer, "jjjf");
    let Mode::Hints(hints) = &viewer.mode else {
        panic!("{:?}", viewer.message);
    };
    let label = hints.shown().next().unwrap().1.text.clone();
    press(&mut viewer, &label);
    assert_eq!(ends(&viewer), ["Go", "line 27"]);
    // Going back also brings back the place in the area.
    press(&mut viewer, "H");
    assert_eq!(ends(&viewer), ["Go", "line 11"]);
    press(&mut viewer, "L");
    assert_eq!(ends(&viewer), ["Go", "line 27"]);
    let missing = Url::parse("https://a.test/#line99").unwrap();
    viewer.open(missing);
    assert_eq!(ends(&viewer), ["Go", "line 27"]);

    // It can also be in the address of a new page.
    add(&mut viewer, "https://a.test/2#line30", &app());
    assert_eq!(ends(&viewer), ["Head", "line 37"]);
}

#[test]
fn areas_are_where_they_were_when_a_page_comes_back() {
    let mut viewer = show(&app());
    press(&mut viewer, "jjjjj");
    let saved = viewer.tab.to_saved().unwrap();
    assert_eq!(saved.places[0].main, 5);
    let url = Url::parse("https://a.test/").unwrap();
    let page = |html: String| {
        let html = format!("<style>* {{ margin: 0 }}</style>{html}");
        Page::with_areas(url.clone(), html, 80, 9).unwrap()
    };
    let mut tab = Tab::from_saved(saved);
    tab.take_in(page(app()), Target::Existing(0));
    viewer.tab = tab;
    assert_eq!(ends(&viewer), ["Head", "line 13"]);
    // The same if the user loads it again.
    press(&mut viewer, "jr");
    viewer.loaded(Ok(Visit::Page(Box::new(page(app())))));
    assert_eq!(ends(&viewer), ["Head", "line 14"]);
}

#[test]
fn text_in_areas_can_be_selected() {
    let mut viewer = show(&app());
    press(&mut viewer, "Vjjjjjjjjjjvjj");
    // One more row than needed shows what comes next.
    assert_eq!(areas(&viewer), [5]);
    assert_eq!(viewer.cursor_place(), Some((7, 0)));
    press(&mut viewer, "$y");
    let copied = viewer.copied.take().unwrap().1;
    assert_eq!(copied, "line 10\nline 11\nline 12");

    // The mouse scrolls the area while it is at its edge, and stays in it.
    let mut viewer = show(&beside());
    mouse(&mut viewer, MouseEventKind::Down(MouseButton::Left), (0, 7));
    mouse(
        &mut viewer,
        MouseEventKind::Drag(MouseButton::Left),
        (40, 8),
    );
    assert_eq!(viewer.drag_direction(), Some(1));
    viewer.scroll_for_drag();
    viewer.scroll_for_drag();
    assert_eq!((scroll(&viewer), areas(&viewer)), (0, vec![2]));
    mouse(&mut viewer, MouseEventKind::Up(MouseButton::Left), (40, 8));
    let copied = viewer.copied.take().unwrap().1;
    assert_eq!(copied, "chapter 8\nchapter 9\nchapter 10\nchapter 11");
}

#[test]
fn fields_in_areas_can_be_filled_in() {
    let html = app().replace("<p id=line30>", "<input name=q><p id=line30>");
    let mut viewer = show(&html);
    press_key(&mut viewer, KeyCode::Tab);
    press(&mut viewer, "words");
    let (area, rows) = viewer.active_area().unwrap();
    assert!(rows.start < 9 && area.cols.start == 0, "{rows:?}");
    assert!(rows.contains(&viewer.top()) || rows.start > viewer.top());
    assert!(viewer.frame().contains("words"));
    press(&mut viewer, "\x1b");
    viewer.catch_up(None);
    assert!(
        rows_text(&viewer).contains("words"),
        "{}",
        rows_text(&viewer)
    );
    press(&mut viewer, "g");
    assert!(!rows_text(&viewer).contains("words"));
    press_key(&mut viewer, KeyCode::Tab);
    assert!(viewer.sees_active());
}

fn rows_text(viewer: &Viewer) -> String {
    rows(viewer, 9).join("\n")
}

#[test]
fn marks_tell_how_far_an_area_has_scrolled() {
    let mut viewer = show(&beside());
    let marks = |viewer: &Viewer| -> Vec<usize> {
        let cells = crate::viewer::tests::cells(viewer);
        let is_marked = |row: &usize| cells[*row][19] == '▐';
        (0..9).filter(is_marked).collect()
    };
    assert_eq!(marks(&viewer), [0, 1, 2]);
    press(&mut viewer, "eG");
    assert_eq!(marks(&viewer), [6, 7, 8]);
    // A text at the edge counts more.
    let wide = beside().replace(">chapter 1<", ">chapter 1 is as wide <");
    let viewer = show(&wide);
    assert_eq!(marks(&viewer), [1, 2]);
}

#[test]
fn the_article_starts_where_the_user_was_in_an_area() {
    let text = "Some words that make up a sentence, and then some more of them. ".repeat(6);
    let parts: String = (1..=20)
        .map(|part| format!("<h2>Part {part}</h2><p>{text}</p>"))
        .collect();
    let html = format!(
        "<div style='height: 100vh; overflow: auto'><nav>Menu</nav><article><h1>Title</h1>{parts}</article></div>"
    );
    let mut viewer = show(&html);
    press(&mut viewer, "/Part 9\n\x1b");
    press(&mut viewer, "a");
    assert!(viewer.shows_article());
    assert!(areas(&viewer).is_empty() && scroll(&viewer) > 20);
    let row = |viewer: &Viewer| {
        let rows = rows(viewer, 9);
        rows.iter().position(|row| row.contains("Part 9"))
    };
    assert!(row(&viewer).is_some(), "{:?}", rows(&viewer, 9));
    press(&mut viewer, "a");
    assert!(!viewer.shows_article() && scroll(&viewer) == 0);
    assert!(areas(&viewer)[0] > 20 && row(&viewer).is_some());
}

/// Light pages get dark colors after they have loaded.
#[test]
fn dark_pages_stay_dark_while_areas_scroll() {
    let page: &'static [(&str, &str)] = Box::leak(Box::new([(
        "/",
        Box::leak(beside().into_boxed_str()) as &str,
    )]));
    let server = serve_pages(page);
    let mut session = Session::empty();
    (session.viewer.has_panes, session.viewer.is_dark) = (true, true);
    session.viewer.open(server);
    session.until_shown("chapter 9 ");
    let colors = |viewer: &Viewer| {
        let page = viewer.page().unwrap();
        let page = page.borrow();
        let grid = &page.painting.grid;
        (0..9)
            .map(|row| (grid.colors(0, row), grid.colors(25, row)))
            .collect::<Vec<_>>()
    };
    let before = colors(&session.viewer);
    assert!(before[0].0[1][0] < 100, "{:?}", before[0]);
    session.press("ejjj");
    session.until_shown("chapter 12 ");
    assert_eq!(colors(&session.viewer), before);
}

/// A page with scripts that has areas.
pub fn live(html: &'static str) -> Session {
    let page: &'static [(&str, &str)] = Box::leak(Box::new([("/", html)]));
    let server = serve_pages(page);
    let mut session = Session::empty();
    session.viewer.has_panes = true;
    session.go(&server);
    session
}

#[test]
fn lists_that_only_have_what_is_on_screen_go_on_for_ever() {
    let mut session = live(
        "<style>* { margin: 0 }</style><div id=list style='height: 100vh; overflow: auto'>
         <div id=all style='height: 1600000px; position: relative'></div></div><script>
         const show = () => {
             const first = Math.floor(list.scrollTop / 16);
             all.innerHTML = '';
             for (let i = first; i < first + 20; i++) {
                 const row = document.createElement('p');
                 row.textContent = 'entry ' + (i + 1);
                 row.style = `position: absolute; top: ${i * 16}px`;
                 all.append(row);
             }
         };
         list.onscroll = show; show();</script>",
    );
    session.until_shown("entry 11 ");
    session.press("jjj");
    session.until_shown("entry 14 ");
    session.press("G");
    session.until_shown("entry 100000 ");
    session.press("k");
    session.until("one row less", |viewer| {
        !screen(viewer).contains("entry 100000 ")
    });
    session.until_shown("entry 99989 ");
}

#[test]
fn chats_start_at_their_end_and_stay_there() {
    let mut session = live(
        "<style>* { margin: 0 }</style><div id=chat style='height: 100vh; overflow: auto'></div>
         <script>let count = 0;
         const say = () => {
             const isAtEnd = chat.scrollTop + chat.clientHeight >= chat.scrollHeight - 20;
             chat.insertAdjacentHTML('beforeend', `<p>message ${++count}</p>`);
             if (isAtEnd) chat.scrollTop = chat.scrollHeight;
         };
         for (let i = 0; i < 50; i++) say();
         chat.onclick = say;
         addEventListener('message', say);
         setInterval(() => { if (count < 70) say(); }, 60);</script>",
    );
    session.until_shown("message 55 ");
    // Someone who reads something further up stays there.
    session.press("kkkkkkkkkk");
    session.until("more messages", |viewer| {
        let page = viewer.page().unwrap();
        let text = page.borrow().painting.whole().to_text();
        text.contains("message 70")
    });
    assert!(!screen(&session.viewer).contains("message 70"));
    session.press("G");
    session.until_shown("message 70 ");
}

#[test]
fn scripts_can_scroll_areas() {
    let mut session = live(
        "<style>* { margin: 0 }</style><button id=go>Go</button>
         <div id=list style='height: 128px; overflow: auto'></div>
         <script>for (let i = 1; i < 100; i++) list.insertAdjacentHTML('beforeend', `<p>row ${i}</p>`);
         go.onclick = () => list.children[49].scrollIntoView();
         list.addEventListener('scrollend', () => { go.textContent = 'At ' + list.scrollTop; });</script>",
    );
    session.until_shown("row 8 ");
    session.press("ejj");
    session.until_shown("At 32");
    session.pick("At 32");
    session.until_shown("At 784");
    session.until_shown("row 50 ");
    session.press("k");
    session.until_shown("At 768");
    assert!(screen(&session.viewer).contains("row 49 "));
}

#[test]
fn frames_work_in_areas() {
    let server = serve_pages(&[
        (
            "/",
            "<style>* { margin: 0 }</style><p>Head</p><div id=area style='height: 128px; overflow: auto'></div>
             <script>for (let i = 1; i <= 40; i++) area.insertAdjacentHTML('beforeend', `<p>line ${i}</p>`);
             area.insertAdjacentHTML('beforeend', '<iframe height=112 src=/one></iframe><p>last</p>');</script>",
        ),
        (
            "/one",
            "<style>* { margin: 0 }</style><p>In the frame</p><input name=q><p id=out></p><a href='#low'>Down</a>
             <script>const q = document.querySelector('input'); q.oninput = () => { out.textContent = q.value + '!'; };
             </script><div style='height: 320px'></div><p id=low>low</p>",
        ),
    ]);
    let mut session = Session::empty();
    session.viewer.has_panes = true;
    session.go(&server);
    session.until_shown("line 8 ");
    session.press("e/In the frame\n");
    session.until_shown("In the frame ");
    assert_eq!(scroll(&session.viewer), 0);
    session.press("\tword");
    session.until_shown("word!");
    session.press("\x1b\x1bejj");
    session.until_shown("Down");
    session.pick("Down");
    session.until_shown("low ");
    assert_eq!(scroll(&session.viewer), 0);
}

#[test]
fn areas_fit_after_the_window_has_changed() {
    let mut viewer = show(&app());
    press(&mut viewer, "jjjjj");
    viewer.event(Event::Resize(80, 15));
    viewer.fit_page();
    viewer.catch_up(None);
    let now = rows(&viewer, 14);
    assert_eq!(now[13].replace('▐', "").trim(), "line 18", "{now:?}");
    // Texts that wrap differently do not take the user somewhere else.
    let text = "Some words that make up a sentence, and then some more of them. ".repeat(6);
    let parts: String = (1..=20)
        .map(|part| format!("<h2 id=p{part}>Part {part}</h2><p>{text}</p>"))
        .collect();
    let mut viewer = show(&format!(
        "<div style='height: 100vh; overflow: auto'>{parts}</div>"
    ));
    viewer.open(Url::parse("https://a.test/#p9").unwrap());
    let place = |viewer: &Viewer| {
        let rows = rows(viewer, 9);
        rows.iter().position(|row| row.contains("Part 9"))
    };
    assert!(place(&viewer).is_some());
    for cols in [50, 120, 80] {
        viewer.event(Event::Resize(cols, 10));
        viewer.fit_page();
        viewer.catch_up(None);
        assert!(place(&viewer).is_some(), "{cols}: {:?}", rows(&viewer, 9));
    }
}

#[test]
fn canvases_in_areas_are_only_drawn_where_the_user_is() {
    let mut session = live(
        "<style>* { margin: 0 }</style><div id=list style='height: 100vh; overflow: auto'>
         <canvas id=c width=80 height=16 style='display: block'></canvas><div id=rest></div></div><script>
         for (let i = 1; i < 100; i++) rest.insertAdjacentHTML('beforeend', `<p>row ${i}</p>`);
         const pen = c.getContext('2d');
         let step = 0;
         setInterval(() => { pen.fillStyle = `rgb(${++step % 250}, 0, 0)`; pen.fillRect(0, 0, 80, 16); }, 20);</script>",
    );
    let drawings = |viewer: &Viewer| viewer.page().map_or(0, |page| page.borrow().drawings);
    session.until_shown("row 5 ");
    let first = drawings(&session.viewer);
    session.until("a drawing", |viewer| drawings(viewer) > first + 2);
    session.press("G");
    session.until_shown("row 99 ");
    let since = std::cell::Cell::new(Instant::now());
    let last = std::cell::Cell::new(0);
    session.until("no more drawings", |viewer| {
        if last.replace(drawings(viewer)) != drawings(viewer) {
            since.set(Instant::now());
        }
        since.get().elapsed() > Duration::from_millis(600)
    });
}
