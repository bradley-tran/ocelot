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

/// The page with all that is in its areas.
fn all(page: &Running) -> String {
    page.view().painting.whole().to_text()
}

/// Clicks on the button, and gives the page after the first drawing and after the last one.
fn lengths(page: &mut Running) -> (String, String) {
    page.tell(ToPage::Click(page.find("Go")));
    while !page.text().contains("new top") {
        page.next();
    }
    assert!(page.is_part);
    let first = all(page);
    page.settle();
    assert!(!page.is_part);
    (first, all(page))
}

#[test]
fn the_rest_moves_if_a_page_gets_longer_or_shorter() {
    let inside = "<p>inside</p>".repeat(40);
    let inside =
        format!("{PANES}<div id=area style='height: 200px; overflow: auto'>{inside}</div>");
    for around in ["", &inside] {
        for (change, rows) in [
            ("first.parentNode.after(...'1234')", 1),
            (
                "first.parentNode.append(document.createElement('hr'), 'x')",
                1,
            ),
            ("document.querySelector('p + p').remove()", -1),
        ] {
            let change = format!(
                "{around}<input value=field><p id=end>the end</p>
                <script>b.addEventListener('click', () => {{ {change} }})</script>"
            );
            let mut page = long(&change);
            assert_eq!(
                page.view().painting.panes.len(),
                usize::from(!around.is_empty())
            );
            let old = all(&page).lines().count() as i64;
            let (first, last) = lengths(&mut page);
            assert_eq!(last.lines().count() as i64, old + rows, "{change}");
            assert!(
                last.contains("the end") && last.contains("\nfield"),
                "{last}"
            );
            // Only the words that the button has changed out of sight are old.
            assert_eq!(first.replace("old end", "new end"), last, "{change}");
        }
    }
}

#[test]
fn an_area_can_get_longer_while_nobody_sees_it() {
    let mut page = long(&format!(
        "{PANES}<div id=area style='height: 200px; overflow: auto'>{}</div><p id=end>the end</p>
        <script>b.addEventListener('click', () => {{ area.append('more'); area.before('above'); }})</script>",
        "<p>inside</p>".repeat(40)
    ));
    assert_eq!(page.view().painting.panes.len(), 1);
    let (first, last) = lengths(&mut page);
    assert_eq!(first.lines().count(), last.lines().count());
    assert!(!first.contains("more") && last.contains("more") && last.contains("the end"));
}

#[test]
fn what_gets_new_rows_above_the_screen_is_drawn_as_a_whole() {
    let mut page = long(
        "<script>b.addEventListener('click', () => {
            for (let i = 0; i < 100; i++) first.after(document.createElement('p'), i);
        })</script>",
    );
    let button = page.find("Go");
    page.tell(ToPage::Scroll(150));
    page.tell(ToPage::Click(button));
    while !page.text().contains("new top") {
        page.next();
    }
    assert!(!page.is_part && page.text().contains("new end"));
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
