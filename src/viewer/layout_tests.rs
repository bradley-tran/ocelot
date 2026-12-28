//! Tests of pages that take long to lay out.

use super::live_tests::screen;
use super::tests::{FORM, arrive, form, page, press, press_key, show, viewer};
use super::*;

fn scroll(viewer: &Viewer) -> usize {
    viewer.tab.history[viewer.tab.current].scroll
}

/// How wide the page is, and how often it has been drawn.
fn drawn(viewer: &Viewer) -> (usize, usize) {
    let page = viewer.page().unwrap();
    let page = page.borrow();
    (page.painting.grid.cols, page.drawings)
}

fn resize(viewer: &mut Viewer, cols: u16) {
    viewer.event(Event::Resize(cols, 10));
    viewer.fit_page();
}

/// Lets the page finish what it is doing.
fn finish(viewer: &mut Viewer, guard: std::sync::mpsc::Sender<()>) {
    drop(guard);
    viewer.show_refit(None);
}

/// Makes everything that the page does from now on wait.
fn hold_up(viewer: &Viewer) -> std::sync::mpsc::Sender<()> {
    viewer.page().unwrap().borrow().hold_up()
}

#[test]
fn the_user_goes_on_reading_during_a_long_layout() {
    let mut viewer = viewer();
    viewer.patience = Some(Duration::ZERO);
    let (_, count) = drawn(&viewer);
    let guard = hold_up(&viewer);
    resize(&mut viewer, 60);
    press(&mut viewer, "jjj");
    viewer.fit_page();
    assert_eq!((drawn(&viewer), scroll(&viewer)), ((80, count), 3));
    let screen = screen(&viewer);
    assert!(
        screen.contains("row 3") && screen.contains("row 10"),
        "{screen}"
    );
    // Only the last size counts.
    for cols in [50, 40, 70] {
        resize(&mut viewer, cols);
    }
    finish(&mut viewer, guard);
    assert_eq!((drawn(&viewer), scroll(&viewer)), ((70, count + 1), 3));
    // That can also be the one that the page has already.
    let guard = hold_up(&viewer);
    resize(&mut viewer, 50);
    resize(&mut viewer, 70);
    finish(&mut viewer, guard);
    assert_eq!(drawn(&viewer).0, 70);
    viewer.fit_page();
    assert!(!viewer.page().unwrap().borrow().awaits_refit());
}

#[test]
fn the_status_bar_says_what_a_long_layout_is_for() {
    let mut viewer = viewer();
    let text = "<p>The margay is a small wild cat that lives in the forests of South America.";
    let html = format!("<nav>Menu</nav><div>{}</div>", text.repeat(20));
    show(&mut viewer, "https://a.test/cat", &html);
    viewer.patience = Some(Duration::ZERO);
    let says = |viewer: &Viewer, text: &str| screen(viewer).contains(text);
    let guard = hold_up(&viewer);
    press(&mut viewer, "a");
    assert!(says(&viewer, "Looking for the article") && says(&viewer, "Menu"));
    press(&mut viewer, "a");
    assert!(!says(&viewer, "Looking for the article"));
    finish(&mut viewer, guard);
    assert!(says(&viewer, "Menu") && viewer.message.is_none());

    press(&mut viewer, "a");
    viewer.show_refit(None);
    assert!(viewer.shows_article() && !says(&viewer, "Menu"));
    let guard = hold_up(&viewer);
    press(&mut viewer, "a");
    assert!(says(&viewer, "Going back to the whole page") && !says(&viewer, "Menu"));
    finish(&mut viewer, guard);
    assert!(!viewer.shows_article() && !says(&viewer, "Going back"));
}

#[test]
fn an_article_that_comes_later_starts_where_the_user_was() {
    let mut viewer = viewer();
    let text = "<p>The margay is a small wild cat that lives in the forests of South America.";
    let html = format!(
        "<nav>{}</nav><div>{}</div><p id=end>The end</p>",
        "<p>Menu</p>".repeat(20),
        text.repeat(30)
    );
    let url = "https://a.test/cat";
    show(&mut viewer, url, &html);
    press(&mut viewer, "adj");
    let (row, before) = (scroll(&viewer), screen(&viewer));
    viewer.patience = Some(Duration::ZERO);
    press(&mut viewer, "r");
    let page = page(url, &html, 80);
    let guard = page.hold_up();
    arrive(&mut viewer, page);
    assert!(!viewer.shows_article());
    finish(&mut viewer, guard);
    assert_eq!((scroll(&viewer), screen(&viewer)), (row, before));
    // What is not in the article has a place only when the whole page is there.
    let end = Url::parse("https://a.test/cat#end").unwrap();
    viewer.go_to(Request::get(end));
    assert!(screen(&viewer).contains("The end"));
}

#[test]
fn what_the_user_enters_during_a_long_layout_stays() {
    let text = "<p>The margay is a small wild cat that lives in the forests of South America.";
    let mut viewer = form(&format!("{}{FORM}", text.repeat(30)));
    viewer.patience = Some(Duration::ZERO);
    press_key(&mut viewer, KeyCode::Tab);
    let guard = hold_up(&viewer);
    resize(&mut viewer, 40);
    press(&mut viewer, "bc");
    drop(guard);
    press_key(&mut viewer, KeyCode::Esc);
    // The text has been drawn after the page got narrower, and the field is still in sight.
    assert_eq!(drawn(&viewer).0, 40);
    assert!(screen(&viewer).contains("abc"));

    // Menus open at once, because the page as it looks now has all that they need.
    let mut viewer = form(FORM);
    viewer.patience = Some(Duration::ZERO);
    let guard = hold_up(&viewer);
    resize(&mut viewer, 40);
    press(&mut viewer, "ffgr");
    assert!(matches!(viewer.mode, Mode::Choose(_)));
    drop(guard);
    press(&mut viewer, "\n");
    assert_eq!(drawn(&viewer).0, 40);
    assert!(screen(&viewer).contains("Green"));
}

#[test]
fn pictures_that_arrive_during_a_long_layout_wait_for_the_next_one() {
    let viewer = viewer();
    let page = viewer.page().unwrap();
    let mut page = page.borrow_mut();
    let guard = page.hold_up();
    page.get_picture();
    assert!(page.is_stale());
    page.begin_refit(80, 9, 0);
    // Starting again each time would never come to an end.
    page.get_picture();
    assert!(!page.is_stale());
    drop(guard);
    assert_eq!(page.show_refit(0, None), Some(Ok(0)));
    assert!(!page.is_stale());
    page.get_picture();
    assert!(page.is_stale() && page.show_refit(0, None).is_none());
}

#[test]
fn a_layout_can_become_ready_while_the_user_is_in_another_tab() {
    let mut viewer = viewer();
    let mut other = tabs::Tab::new();
    other.take_in(page("https://a.test/other", "<p>other", 60), Target::New);
    viewer.others.push(other);
    viewer.patience = Some(Duration::ZERO);
    let guard = hold_up(&viewer);
    resize(&mut viewer, 60);
    viewer.switch_tab(1);
    assert!(screen(&viewer).contains("other"));
    drop(guard);
    viewer.patience = None;
    // It is there at once when the user comes back.
    viewer.switch_tab(0);
    assert_eq!(drawn(&viewer).0, 60);
}

#[test]
fn a_page_shows_what_was_entered_after_its_last_layout() {
    let viewer = form(FORM);
    let page = viewer.page().unwrap();
    let mut page = page.borrow_mut();
    let field = page.painting.fields[0].id;
    page.begin_refit(40, 9, 0);
    page.set_text(field, "new".into()).unwrap();
    assert!(!page.awaits_refit());
    assert_eq!(page.painting.grid.cols, 40);
    assert!(page.painting.grid.to_text().contains("new"));
}
