//! After a change, only what is on screen is drawn at once, see `paint/parts.rs`. Each of these drawings is compared
//! with one of the whole page on the way.

use super::*;

/// Runs a page with many rows, and a button that changes something in the first and the last ones.
fn long(more: &str) -> Running {
    Running::start(&format!(
        "<style>* {{ margin: 0 }}</style><p><i id=tick>0</i> <button id=b>Go</button> <b id=first>old top</b></p>
        <p style='border: 1px solid'>Some <a href=/a>link</a></p>{}<p id=last>old end</p>{more}
        <script>b.onclick = () => {{ first.textContent = 'new top'; last.textContent = 'new end'; }}</script>",
        "<p>one of many</p>".repeat(200)
    ))
}

#[test]
fn what_is_on_screen_comes_first() {
    let mut page = long("");
    let rows = page.text().lines().count();
    page.tell(ToPage::Click(page.find("Go")));
    while !page.text().contains("new top") {
        page.next();
    }
    assert!(page.is_part && page.text().contains("old end"));
    assert_eq!(page.text().lines().count(), rows);
    page.settle();
    assert!(!page.is_part && page.text().contains("new end"));
}

#[test]
fn people_can_scroll_to_what_is_not_there_yet() {
    let mut page =
        long("<script>setInterval(() => tick.textContent = Date.now() % 10, 20)</script>");
    page.tell(ToPage::Click(page.find("Go")));
    while !page.text().contains("new top") {
        page.next();
    }
    assert!(page.is_part);
    page.tell(ToPage::Scroll(190));
    page.next();
    while !page.text().contains("new end") {
        page.next();
    }
    // That did not need the whole page.
    assert!(page.is_part);
}

#[test]
fn pages_that_never_rest_are_drawn_as_a_whole_from_time_to_time() {
    let mut page =
        long("<script>setInterval(() => tick.textContent = Date.now() % 10, 20)</script>");
    page.tell(ToPage::Click(page.find("Go")));
    while !page.text().contains("new end") {
        page.next();
    }
    assert!(!page.is_part);
}

#[test]
fn a_longer_page_is_drawn_as_a_whole() {
    let mut page = long("<script>b.addEventListener('click', () => last.after('more'))</script>");
    page.tell(ToPage::Click(page.find("Go")));
    while !page.text().contains("new top") {
        page.next();
    }
    assert!(!page.is_part && page.text().contains("more"));
}

#[test]
fn clicks_without_an_effect_need_no_drawing() {
    let mut page = long("<button onclick='console.log(1)'>Nothing</button>");
    let button = page.find("Nothing");
    // It has the focus afterwards, for which the styles of a page can have a rule.
    page.click("Nothing");
    page.log.clear();
    page.view.as_mut().unwrap().title = "kept".into();
    page.tell(ToPage::Click(button));
    page.settle();
    assert_eq!(page.log, ["log: 1"]);
    assert_eq!(page.view().title, "kept");
}
