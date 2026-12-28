//! Boxes that stay at one place of the window open where the user is.

use super::*;
use crate::wire::{Extent, FrameRows};

/// Where the user is in these tests.
const TOP: usize = 35;
/// How tall the window is.
const ROWS: usize = 20;

/// Runs a page with 40 lines, something else and 60 more lines. All lines are one row high.
fn long(css: &str, middle: &str, script: &str) -> Running {
    let lines = |from: usize, to: usize| -> String {
        let lines = (from..to).map(|line| format!("<p id=l{line}>line {line}</p>"));
        lines.collect()
    };
    let (above, below) = (lines(0, 40), lines(40, 100));
    let mut page = Running::start(&format!(
        "<style>body {{ margin: 0 }} p, button {{ margin: 0; height: 16px; display: block }}
        .shade {{ position: fixed; inset: 0 }} .box {{ position: fixed; top: 80px; left: 80px }}
        [hidden] {{ display: none !important }} {css}</style>{above}{middle}{below}<script>{script}</script>"
    ));
    page.tell(ToPage::Scroll(TOP));
    page
}

/// The rows that have a text.
fn rows(page: &Running, text: &str) -> Vec<usize> {
    let all = page.text();
    let rows = all.lines().enumerate();
    let rows = rows.filter(|(_, line)| line.contains(text));
    rows.map(|(row, _)| row).collect()
}

fn scroll_to(page: &mut Running, row: usize) {
    page.tell(ToPage::Scroll(row));
    page.catch_up();
}

#[test]
fn boxes_open_where_the_user_is() {
    let kinds = [
        (
            "<div class=box id=it hidden>the box</div>",
            "it.hidden = !it.hidden",
        ),
        (
            "<div class=shade id=it hidden><div style='margin: 80px'>the box</div></div>",
            "it.hidden = !it.hidden",
        ),
        (
            "<div id=it style='position: fixed; left: 0; top: 80px'></div>",
            "it.textContent = it.textContent ? '' : 'the box'",
        ),
        (
            "<div class=box id=it style='opacity: 0'>the box</div>",
            "it.style.opacity = 1 - it.style.opacity",
        ),
        (
            "<div hidden id=it><div class=box>the box</div></div>",
            "it.hidden = !it.hidden",
        ),
        (
            "<div style='opacity: 0' id=it><div class=box>the box</div></div>",
            "it.style.opacity = 1 - it.style.opacity",
        ),
        (
            "<div class=box id=it style='transform: translateX(600px)'>the box</div>",
            "it.style.transform = it.style.transform ? '' : 'translateX(600px)'",
        ),
        (
            "<div class=box id=it style='height: 0; overflow: hidden'><p style='background: #ddd'>the box</p></div>",
            "it.style.height = it.style.height === '0px' ? 'auto' : '0px'",
        ),
        // Only its edge can be seen until then.
        (
            "<div class=box id=it style='left: 638px; background: #ddd'>the box</div>",
            "it.style.left = it.style.left === '638px' ? '80px' : '638px'",
        ),
        (
            "<div class=box id=it style='top: 80px; height: 2px; overflow: hidden; background: #ddd'><p>the box</p></div>",
            "it.style.height = it.style.height === '2px' ? 'auto' : '2px'",
        ),
        (
            "<dialog id=it style='border: 0; padding: 0; margin: 80px'>the box</dialog>",
            "it.open ? it.close() : it.showModal()",
        ),
        (
            "<div popover id=it style='border: 0; padding: 0; margin: 80px'>the box</div>",
            "it.togglePopover()",
        ),
        (
            "<div id=it></div>",
            "if (!it.firstChild) it.innerHTML = '<div class=box>the box</div>'; else it.firstChild.remove()",
        ),
    ];
    for (html, script) in kinds {
        let button = format!("<button onclick=\"{script}\">open</button>{html}");
        let mut page = long("", &button, "");
        page.catch_up();
        let before = page.text();
        assert_eq!(rows(&page, "the box"), [0; 0], "{html}");
        page.click("open");
        assert_eq!(rows(&page, "the box"), [TOP + 5], "{html} {}", page.text());
        assert_eq!(page.view().scroll, None);
        // It stays there, also when the user goes on.
        scroll_to(&mut page, TOP + 3);
        assert_eq!(rows(&page, "the box"), [TOP + 5], "{html}");
        page.click("open");
        assert_eq!(page.text(), before, "{html}");
        assert_eq!(page.view().scroll, None);
        page.click("open");
        assert_eq!(rows(&page, "the box"), [TOP + 8], "{html}");
    }
}

#[test]
fn other_boxes_are_on_the_first_screen() {
    let mut page = long(
        "header { position: fixed; top: 0; right: 0 }",
        "<header>head</header><button onclick='head.hidden = true'>less</button><div id=head></div>
        <button onclick='setTimeout(() => add(\"late\"), 100)'>wait</button><div class=box id=up hidden>up</div>
        <button onclick='free.hidden = false'>free</button><div id=free style='position: absolute; top: 96px; left: 80px' hidden>placed</div>",
        "const add = (text) => { const box = document.createElement('div'); box.className = 'box'; box.textContent = text; document.body.append(box); };
        onscroll = () => { up.hidden = scrollY < 600; };",
    );
    page.catch_up();
    assert_eq!((rows(&page, "head"), rows(&page, "up")), (vec![0], vec![]));
    // This one comes because the user has scrolled.
    scroll_to(&mut page, TOP + 5);
    assert_eq!((rows(&page, "head"), rows(&page, "up")), (vec![0], vec![5]));
    page.click("less");
    assert_eq!((rows(&page, "head"), rows(&page, "up")), (vec![0], vec![5]));
    // This one belongs to the page.
    page.click("free");
    assert_eq!(rows(&page, "placed"), [6]);
    // The user has gone on when this one comes.
    let node = page.find("wait");
    page.tell(ToPage::Click(node));
    page.tell(ToPage::Scroll(TOP));
    page.settle();
    assert_eq!(rows(&page, "late"), [5]);
}

#[test]
fn boxes_can_come_a_bit_later() {
    let script = "setTimeout(() => { it.hidden = false; setTimeout(() => { other.hidden = false; }, 150); }, 150)";
    let html = format!(
        "<button onclick=\"{script}\">open</button><div class=box id=it hidden>one</div><div class=box id=other style='top: 112px' hidden>two</div>"
    );
    let mut page = long("", &html, "");
    page.click("open");
    assert_eq!(
        (rows(&page, "one"), rows(&page, "two")),
        (vec![TOP + 5], vec![TOP + 7])
    );
}

#[test]
fn messages_come_up_where_the_user_is() {
    // Pages keep an empty box ready for them, which has a place on the first screen.
    let html =
        "<button onclick='it.textContent = \"saved\"'>save</button><div class=shade id=it></div>";
    let mut page = long("button { position: absolute; top: 160px }", html, "");
    scroll_to(&mut page, 8);
    page.click("save");
    assert_eq!(rows(&page, "saved"), [8]);
}

#[test]
fn boxes_keep_their_place_whatever_is_above() {
    // The last one of these lines is what the place of the user is measured from. It has to be something else
    // when nobody can see where this is anymore.
    for (html, script) in [
        ("<p id=last>last</p>", "last.hidden = true"),
        ("<p id=last>last</p>", "last.style.visibility = 'hidden'"),
        (
            "<p id=last>last</p>",
            "last.style.cssText = 'position: absolute; top: 900px'",
        ),
        // This one moves within an area, and is cut off completely or at its start.
        (
            "<div style='height: 16px; overflow: hidden'><p style='height: 4px'>1</p><p id=last>last</p></div>",
            "last.style.cssText = 'position: relative; top: 900px'",
        ),
        (
            "<div style='height: 16px; overflow: hidden'><p id=last style='height: 1600px'>last<br>last</p></div>",
            "last.style.cssText = 'position: relative; top: -160px; height: 1600px'",
        ),
        // Lists that only have what is on screen use the same elements again for something else.
        (
            "<p style='position: relative'><b style='position: absolute' id=last>last</b></p>",
            "last.style.top = '900px'",
        ),
    ] {
        let html =
            format!("{html}<button id=b>open</button><div class=box id=it hidden>the box</div>");
        let script = format!(
            "b.onclick = () => {{ it.hidden = false; setTimeout(() => {{ {script}; l99.textContent = 5; }}, 50); }}"
        );
        let mut page = long("", &html, &script);
        scroll_to(&mut page, 40);
        page.click("open");
        assert_eq!(rows(&page, "the box"), [45], "{html} {script}");
        assert_eq!(rows(&page, "line 99"), [0; 0]);
    }
}

#[test]
fn boxes_open_in_whole_rows() {
    // Buttons can be between two rows, and boxes as well.
    for above in [0, 4, 8, 12] {
        for (place, expected) in [(80, 5), (84, 5), (88, 6), (92, 6)] {
            let html = format!(
                "<button style='position: relative; top: {above}px' onclick='it.hidden = false'>open</button><div class=box id=it style='top: {place}px' hidden>the box</div>"
            );
            let mut page = long("", &html, "");
            page.click("open");
            assert_eq!(rows(&page, "the box"), [TOP + expected], "{above} {place}");
        }
    }
}

#[test]
fn boxes_that_are_made_again_stay_on_the_first_screen() {
    let mut page = long(
        "header { position: fixed; top: 0; right: 0; width: 100px }",
        "<div id=around><header>head</header></div><button onclick='around.innerHTML = around.innerHTML.replace(\">head\", \">new\")'>again</button>",
        "",
    );
    page.click("again");
    assert_eq!((rows(&page, "head"), rows(&page, "new")), (vec![], vec![0]));
}

#[test]
fn boxes_that_take_the_place_of_others_open_where_the_user_is() {
    // What was on the first screen can close at the same time, and the next step of a dialog is often a new one.
    let mut page = long(
        "",
        "<header style='position: fixed; top: 0; right: 0'>head</header><button id=b>next</button>",
        "let step = 0;
        b.onclick = () => { document.querySelector('header, .box').remove(); const box = document.createElement('div'); box.className = 'box'; box.textContent = `step ${++step}`; document.body.append(box); };",
    );
    page.catch_up();
    assert_eq!(rows(&page, "head"), [0]);
    page.click("next");
    assert_eq!(
        (rows(&page, "head"), rows(&page, "step 1")),
        (vec![], vec![TOP + 5])
    );
    page.click("next");
    assert_eq!(rows(&page, "step"), [TOP + 5]);
}

#[test]
fn parts_of_the_page_can_become_boxes() {
    // What fills the screen stays as it is, and the rest goes to its place in the window.
    let lock = "document.body.style.position = 'fixed'";
    let pin = "const line = document.getElementById(this.textContent); line.style.cssText = 'position: fixed; top: 0; left: 80px'";
    for (label, script, text, expected) in [
        ("lock", lock, "line 45", 46),
        ("l37", pin, "line 37", TOP),
        ("l10", pin, "line 10", TOP - 1),
    ] {
        let mut page = long(
            "",
            &format!("<button onclick=\"{script}\">{label}</button>"),
            "",
        );
        page.click(label);
        assert_eq!(rows(&page, text), [expected], "{label} {}", page.text());
    }
}

#[test]
fn boxes_from_below_the_window_come_up_where_the_user_is() {
    let button = "<button onclick='it.style.transform = it.style.transform ? \"\" : \"translateY(400px)\"'>open</button>";
    for html in [
        "<div class=box id=it style='transform: translateY(400px)'>the box</div>",
        "<div class=shade><div id=it style='margin: 80px; transform: translateY(400px)'>the box</div></div>",
    ] {
        let mut page = long("", &format!("{button}{html}"), "");
        page.catch_up();
        assert_eq!(rows(&page, "the box"), [0; 0], "{html}");
        page.click("open");
        assert_eq!(rows(&page, "the box"), [TOP + 5], "{html}");
        page.click("open");
        assert_eq!(rows(&page, "the box"), [0; 0], "{html}");
    }
}

#[test]
fn boxes_outside_of_the_window_do_not_make_the_page_larger() {
    // The window has 20 rows and 60 columns.
    for (page, expected) in [
        ("<p>short</p>", "480 320"),
        ("<div style='height: 960px'>long</div>", "480 960"),
    ] {
        for place in [
            "top: 100%",
            "top: 400px; left: 100%",
            "bottom: -200px; height: 100px",
            "left: 500px; top: 0",
        ] {
            let html = format!("<style>body {{ margin: 0 }}</style>{page}<div style='position: fixed; {place}'><p>one<p>two</div>
                <script>const {{ scrollWidth, scrollHeight }} = document.documentElement; console.log(scrollWidth, scrollHeight)</script>");
            assert_eq!(logged(&html), [expected], "{html}");
        }
    }
    // This box has its place in the other one.
    let html = "<div id=box style='transform: translateX(0); height: 64px; overflow: hidden'><div style='position: fixed; top: 960px; height: 16px'>far</div></div>
        <script>console.log(box.scrollHeight)</script>";
    assert_eq!(logged(html), ["976"]);
}

#[test]
fn boxes_without_text_can_get_some_later() {
    let html = "<button id=b>open</button><div class=box id=it style='background: #ddd; width: 80px; height: 32px' hidden></div>";
    let script = "b.onclick = () => { it.hidden = false; onscroll = () => setTimeout(() => { it.textContent = 'the box'; }, 50); };";
    let mut page = long("", html, script);
    page.click("open");
    scroll_to(&mut page, TOP + 2);
    assert_eq!(rows(&page, "the box"), [TOP + 5]);
}

#[test]
fn everything_that_the_user_does_can_open_boxes() {
    let html = "<div style='height: 16px'><input id=text><select id=menu><option>one<option>two</select><input id=file type=file></div><div class=box id=it hidden>the box</div>";
    let ways: [fn(&mut Running); 3] = [
        |page| page.type_text(0, "a"),
        |page| {
            let mut fields = page.view().painting.fields.iter();
            let menu = fields.find(|field| !field.choices.is_empty()).unwrap();
            let (select, option) = (menu.id, menu.choices[1].id);
            page.tell(ToPage::Choose { select, option });
            page.settle();
        },
        |page| {
            let field = page.find("No file chosen");
            let files = vec![upload("a.txt", b"x")];
            page.tell(ToPage::Attach { field, files });
            page.settle();
        },
    ];
    for (field, use_it) in ["text", "menu", "file"].into_iter().zip(ways) {
        let script = format!("{field}.oninput = () => {{ it.hidden = false; }}");
        let mut page = long("input { width: 160px }", html, &script);
        page.catch_up();
        use_it(&mut page);
        assert_eq!(rows(&page, "the box"), [TOP + 5], "{field}");
    }
}

#[test]
fn dialogs_and_popovers_are_in_front_of_everything() {
    let html = "<header style='position: fixed; inset: 0; z-index: 2147483647; background: #fff'>head</header>
        <section style='position: relative; z-index: 1'><dialog id=it style='z-index: 1'>the dialog</dialog></section>
        <section style='position: relative; z-index: 1'><div popover id=pop style='z-index: 1'>the popover</div>
        <dialog popover id=both style='background: #fff'>another one</dialog></section>
        <footer style='position: relative; z-index: 2147483647; height: 640px; background: #fff'>foot</footer>";
    let ways = [
        ("it.showModal()", "the dialog"),
        ("pop.showPopover()", "the popover"),
        ("both.showPopover()", "another one"),
    ];
    for (script, text) in ways {
        let mut page = Running::start(&format!("{html}<script>{script}</script>"));
        page.catch_up();
        let all = page.text();
        let line = all.lines().find(|line| line.contains(text));
        let line = line.unwrap_or_else(|| panic!("{script} {all}"));
        // In the middle, as long as the page does not want something else.
        let (before, _) = line.split_once(text).unwrap();
        let middle = before.chars().count() + text.len() / 2;
        let cols = page.view().painting.grid.cols;
        assert!(middle.abs_diff(cols / 2) <= 1, "{script} {all}");
    }
}

/// Puts a menu below its button in the window.
const MENU: &str = "const put = () => { const { left, bottom } = b.getBoundingClientRect(); menu.style.transform = `translate(${left}px, ${bottom}px)`; };
    b.onclick = () => { menu.hidden = !menu.hidden; put(); };";
const MENU_HTML: &str = "<button id=b>open</button><div id=menu style='position: fixed; left: 0; top: 0; background: #ddd' hidden>first<br>second</div>";

#[test]
fn menus_open_next_to_their_button() {
    for follows in [
        "",
        "onscroll = put;",
        "onscroll = () => setTimeout(put, 100);",
    ] {
        let mut page = long("", MENU_HTML, &format!("{MENU} {follows}"));
        page.click("open");
        assert_eq!(rows(&page, "open"), [40]);
        assert_eq!(
            (rows(&page, "first"), rows(&page, "second")),
            (vec![41], vec![42])
        );
        // They stay there in the drawing, whether scripts move them in the window or not.
        for row in [38, 40, 30, 36, 10, 35, 60, 0, 36] {
            scroll_to(&mut page, row);
            assert_eq!(rows(&page, "first"), [41], "{follows} {row}");
        }
        page.click("open");
        assert_eq!(rows(&page, "first"), [0; 0]);
        assert_eq!(rows(&page, "line 40"), [41]);
    }
}

/// The lines of something that is in the page.
fn inner(count: usize) -> String {
    let lines = (0..count).map(|line| format!("<p>inner {line}</p>"));
    lines.collect()
}

#[test]
fn menus_open_next_to_their_button_in_areas() {
    let html = format!(
        "<div style='height: 64px; overflow: auto'>{}{MENU_HTML}<p>end</p></div>",
        inner(50)
    );
    let mut page = long("", &html, MENU);
    for top in [72, 78] {
        scroll_to(&mut page, top);
        page.click("open");
        assert_eq!(rows(&page, "first"), [91], "{}", page.text());
        page.click("open");
    }
}

#[test]
fn boxes_open_next_to_buttons_after_areas() {
    // The area is open in the drawing. Until all of it was on screen, the window has what comes next further up.
    let html = format!(
        "<div style='height: 64px; overflow: auto'>{}</div>{MENU_HTML}
        <button onclick='it.hidden = !it.hidden'>box</button><div class=box id=it style='bottom: 0' hidden>the box<div style='position: absolute; bottom: 0'>its end</div></div>
        <button onclick='low.hidden = !low.hidden'>low</button><div style='position: fixed; bottom: 0' id=low hidden>message</div>
        <button onclick='l80.scrollIntoView(); it.hidden = false'>both</button>
        <button onclick='l80.scrollIntoView(); setTimeout(() => {{ it.hidden = false; }}, 100)'>later</button>",
        inner(50)
    );
    for top in [74, 75, 88] {
        let mut page = long("", &html, MENU);
        scroll_to(&mut page, top);
        assert_eq!(rows(&page, "open"), [90]);
        page.click("open");
        assert_eq!(rows(&page, "first"), [91], "{top} {}", page.text());
        // It says nothing about the place where the user is if the box would not be on screen then.
        page.click("low");
        assert_eq!(rows(&page, "message"), [top + ROWS - 1], "{top}");
        page.click("low");
        page.click("box");
        let expected = if top < 86 { 91 } else { top + 5 };
        assert_eq!(rows(&page, "the box"), [expected], "{top}");
        assert_eq!(rows(&page, "its end"), [expected + ROWS - 6], "{top}");
    }
    // It also says nothing if the page goes somewhere else.
    for button in ["both", "later"] {
        let mut page = long("", &html, MENU);
        scroll_to(&mut page, 75);
        page.click(button);
        let line = rows(&page, "line 80")[0];
        assert_eq!(rows(&page, "the box"), [line + 5], "{button}");
    }
}

#[test]
fn boxes_open_on_screen_after_frames() {
    // This one is shorter in the drawing.
    let html = "<iframe id=frame style='display: block; border: 0; height: 240px' srcdoc='text'></iframe><button onclick='it.hidden = false'>open</button><div class=box id=it style='top: 0' hidden>the box</div>";
    let mut page = long("", html, "");
    page.catch_up();
    let frame = page.view().painting.openings[0].node;
    page.tell(ToPage::Frames(vec![FrameRows {
        node: frame,
        rows: 2,
    }]));
    page.settle();
    assert_eq!(rows(&page, "open"), [42]);
    page.click("open");
    assert_eq!(rows(&page, "the box"), [TOP]);
}

#[test]
fn boxes_go_where_scripts_put_them() {
    // They do not go along with the page here.
    let html = "<button onclick='it.hidden = false'>open</button><div class=box id=it style='top: 160px' hidden>the box</div>";
    for (rule, scrolled, expected) in [
        ("scrollY > 560 ? '0px' : '160px'", 1, TOP),
        ("scrollY > 560 ? '192px' : '160px'", 3, TOP + 12),
    ] {
        let mut page = long(
            "",
            html,
            &format!("onscroll = () => {{ it.style.top = {rule}; }}"),
        );
        page.catch_up();
        page.click("open");
        assert_eq!(rows(&page, "the box"), [TOP + 10]);
        scroll_to(&mut page, TOP + scrolled);
        assert_eq!(rows(&page, "the box"), [expected], "{rule}");
    }
    let html = "<button onclick='it.hidden = false'>open</button><button onclick='l80.scrollIntoView()'>go</button>
        <button onclick='it.style.top = \"16px\"'>up</button><div class=box id=it hidden>the box</div>";
    let mut page = long("", html, "");
    page.click("open");
    page.click("go");
    let line = rows(&page, "line 80")[0];
    assert_eq!(
        (page.view().scroll, rows(&page, "the box")),
        (Some(line), vec![line + 5])
    );
    page.click("up");
    assert_eq!(rows(&page, "the box"), [line + 1]);
}

#[test]
fn menus_stay_next_to_their_button_when_scripts_scroll() {
    // Also those that were opened at the start of the page.
    let html = format!(
        "{MENU_HTML}<button onclick='window.scrollTo(0, 32)' style='left: 160px'>go</button>"
    );
    let mut page = long(
        "button { position: absolute; top: 48px }",
        &html,
        &format!("{MENU} onscroll = () => {{ put(); console.log(scrollY); }};"),
    );
    scroll_to(&mut page, 0);
    page.log.clear();
    page.click("open");
    assert_eq!(rows(&page, "first"), [4]);
    page.click("go");
    assert_eq!(
        (&page.log[..], rows(&page, "first")),
        (&["log: 32".to_owned()][..], vec![4])
    );
}

#[test]
fn areas_in_boxes_are_open() {
    // They cover the page for as long as the box is there.
    for html in [
        format!(
            "<div class=box id=it style='left: 0; height: 64px; overflow: auto; background: #ddd' hidden>{}</div>",
            inner(20)
        ),
        format!(
            "<div class=box id=it style='left: 0; background: #ddd' hidden><div style='height: 64px; overflow: auto'>{}</div></div>",
            inner(20)
        ),
        format!(
            "<div class=shade id=it hidden><div style='position: absolute; top: 80px; height: 64px; overflow: auto; background: #ddd'>{}</div></div>",
            inner(20)
        ),
    ] {
        let mut page = long(
            "",
            &format!("<button onclick='it.hidden = false'>open</button>{html}"),
            "",
        );
        page.click("open");
        assert_eq!(rows(&page, "inner 19"), [TOP + 5 + 19], "{html}");
    }
    // The others stay as they are.
    let area = format!(
        "<div style='position: absolute; top: 16px; left: 80px; height: 32px; overflow: auto'>{}</div>",
        inner(8)
    );
    let html = format!(
        "{area}<button onclick='it.hidden = false'>open</button><div class=box id=it hidden>the box</div>"
    );
    let mut page = long("", &html, "");
    page.catch_up();
    assert_eq!(rows(&page, "inner 7"), [8]);
    page.click("open");
    assert_eq!(
        (rows(&page, "inner 7"), rows(&page, "the box")),
        (vec![8], vec![TOP + 5])
    );
}

#[test]
fn scripts_measure_boxes_in_the_window() {
    let mut page = long(
        "",
        "<button onclick='it.hidden = false; say()'>open</button><div class=box id=it hidden><b id=inner>the box</b> <u>more</u></div>",
        "const say = () => { const rect = (el) => { const { top, bottom } = el.getBoundingClientRect(); return `${top}-${bottom}`; };
            console.log(scrollY, rect(it), rect(inner), rect(l40), it.querySelector('u').getClientRects()[0].top, document.elementFromPoint(84, 84).id, document.elementFromPoint(4, 100).id, document.documentElement.scrollHeight); };
        onscroll = say;",
    );
    page.catch_up();
    page.log.clear();
    page.click("open");
    let first = "log: 560 80-96 80-96 96-112 80 inner l40 1616";
    assert_eq!(page.log, [first]);
    scroll_to(&mut page, TOP + 1);
    assert_eq!(
        page.log[1..],
        ["log: 576 80-96 80-96 80-96 80 inner l41 1616"]
    );
}

#[test]
fn scripts_do_not_leave_the_place_for_a_box() {
    let mut page = long(
        "",
        "<button onclick='it.hidden = false; inner.scrollIntoView(); console.log(scrollY)'>open</button><div class=box id=it hidden><b id=inner>the box</b></div>
        <button onclick='l80.scrollIntoView(); console.log(scrollY)'>go</button>",
        "",
    );
    page.catch_up();
    page.click("open");
    assert_eq!(
        (&*page.log, page.view().scroll),
        (&["log: 560".to_owned()][..], None)
    );
    // Boxes go along when a script moves the page, as they do in the window.
    page.click("go");
    assert_eq!(
        (page.log[1].as_str(), page.view().scroll),
        ("log: 1312", Some(82))
    );
    assert_eq!(rows(&page, "the box"), [87]);
}

#[test]
fn pages_can_keep_still_behind_a_box() {
    let mut page = long(
        "",
        "<button id=b>open</button><div class=shade id=it hidden><div style='margin: 80px'>the box <button id=c>close</button></div></div>",
        "let place = 0;
        b.onclick = () => { place = scrollY; document.body.style.cssText = `position: fixed; top: -${place}px; width: 100%`; it.hidden = false; };
        c.onclick = () => { document.body.style.cssText = ''; it.hidden = true; scrollTo(0, place); };",
    );
    page.catch_up();
    let before = page.text();
    page.click("open");
    assert_eq!(
        (rows(&page, "the box"), page.view().scroll),
        (vec![TOP + 5], None)
    );
    let is_same = |(one, other): (&str, &str)| one == other;
    let same = before
        .lines()
        .zip(page.text().lines())
        .filter(|both| is_same(*both))
        .count();
    assert!(same >= before.lines().count() - 2, "{}", page.text());
    scroll_to(&mut page, TOP + 2);
    page.click("close");
    assert_eq!((page.text(), page.view().scroll), (before, Some(TOP)));
}

/// A dialog with 50 lines in an area that scrolls, and a page that is shorter than that from there on.
fn long_dialog(more: &str) -> Running {
    let inner = inner(50);
    let html = format!(
        "<button onclick='it.hidden = false'>open</button><div class=shade id=it hidden><div id=area style='height: 160px; overflow: auto'>{inner}
        <button onclick='it.hidden = sure.hidden = true'>close</button><button id=ask>ask</button><button onclick='it.hidden = true; sure.hidden = false'>swap</button>
        <button onclick='it.hidden = true; setTimeout(() => {{ sure.hidden = false; }}, 100)'>done</button><button onclick='window.scrollTo(0, 1e6)'>end</button></div>
        <button onclick='it.hidden = true; setTimeout(() => {{ sure.hidden = false; }}, 100)'>later</button></div>{more}"
    );
    long(
        "p:nth-of-type(n + 60):not(#area p) { display: none }",
        &html,
        "area.onscroll = () => console.log(area.scrollTop, scrollY); ask.onclick = () => { sure.hidden = false; }",
    )
}

#[test]
fn all_of_a_long_box_can_be_read() {
    let mut page = long_dialog("<div class=box id=sure hidden>sure?</div>");
    page.catch_up();
    let before = page.text();
    page.click("open");
    assert_eq!(
        (rows(&page, "inner 0"), rows(&page, "inner 49")),
        (vec![TOP], vec![TOP + 49])
    );
    assert_eq!((page.log.len(), page.view().scroll), (0, None));
    // For scripts, only the area scrolls.
    scroll_to(&mut page, TOP + 30);
    assert_eq!(page.log[0], "log: 480 ".to_owned() + &page.log[0][9..]);
    // Another box opens where the user is now.
    page.click("ask");
    assert_eq!(rows(&page, "sure?"), [TOP + 35], "{}", page.text());
    page.click("close");
    assert_eq!(rows(&page, "inner 0"), [0; 0]);
    assert_eq!(page.view().scroll, Some(TOP));
    assert_eq!(rows(&page, "line 40"), [41]);
    page.tell(ToPage::Scroll(TOP));
    page.click("open");
    page.click("close");
    assert_eq!((page.text(), page.view().scroll), (before, None));
}

#[test]
fn long_boxes_leave_the_user_on_the_page() {
    let open = || {
        let mut page = long_dialog("<div class=box id=sure hidden>sure?</div>");
        page.click("open");
        scroll_to(&mut page, TOP + 30);
        page
    };
    // What comes next is where the user is, or where they get back to.
    let mut page = open();
    page.click("swap");
    assert_eq!(
        (rows(&page, "sure?"), page.view().scroll),
        (vec![TOP + 35], None)
    );
    for button in ["done", "later"] {
        let mut page = open();
        scroll_to(&mut page, TOP + 40);
        page.click(button);
        assert_eq!(rows(&page, "sure?"), [TOP + 5], "{button}");
    }
    // The page does not get longer because of the box.
    let last = rows(&long_dialog(""), "line 58")[0] + 1;
    let mut page = open();
    scroll_to(&mut page, TOP);
    page.click("end");
    assert_eq!(page.view().scroll, Some(last - ROWS), "{}", page.text());
}

#[test]
fn boxes_stay_with_what_is_behind_them() {
    let html = "<button onclick='it.hidden = false'>open</button><div class=box id=it hidden>the box <button id=first>first</button> <button id=more>more</button></div>
        <div class=box id=later style='top: 96px; left: 400px' hidden>later</div><p id=free style='position: absolute; top: 560px; left: 320px'>placed</p>";
    let add = "const add = (after) => { for (let i = 0; i < 10; i++) after.after(document.createElement('hr')); };
        more.onclick = () => { add(l0); setTimeout(() => { later.hidden = false; }, 100); };";
    for (css, script) in [
        ("", ""),
        // What was at the top of the screen goes away before the rest moves.
        (
            "",
            "first.onclick = () => { for (const line of [l33, l34, l35, l36]) line.replaceWith(document.createElement('p')); };",
        ),
        // This is drawn after the rest of the page.
        (
            "#l5 { position: relative }",
            "more.onclick = () => add(l20);",
        ),
    ] {
        let mut page = long(css, html, &format!("{add} {script}"));
        page.click("open");
        assert_eq!(
            (rows(&page, "the box"), rows(&page, "line 40")),
            (vec![40], vec![41])
        );
        page.click("first");
        page.click("more");
        let behind = rows(&page, "line 40")[0];
        assert!(behind > 45, "{}", page.text());
        assert_eq!(
            rows(&page, "the box"),
            [behind - 1],
            "{css} {script} {}",
            page.text()
        );
        if css.is_empty() {
            assert_eq!(rows(&page, "later"), [behind], "{script}");
        }
    }
}

#[test]
fn boxes_stay_with_what_is_behind_them_in_other_terminals() {
    let words = "word ".repeat(400);
    let html = format!(
        "<button onclick='it.hidden = false'>open</button><div class=box id=it hidden>the box</div>{}",
        ""
    );
    let mut page = long(
        "",
        &html,
        &format!("l0.textContent = '{words}'; l0.style.height = 'auto'"),
    );
    page.catch_up();
    let button = rows(&page, "open")[0];
    page.tell(ToPage::Scroll(button - 5));
    page.click("open");
    assert_eq!(rows(&page, "the box"), [button]);
    page.tell(ToPage::Resize {
        cols: 100,
        rows: 20,
    });
    page.settle();
    let now = rows(&page, "line 40")[0] - 1;
    assert!(now < button);
    assert_eq!(rows(&page, "the box"), [now]);
}

#[test]
fn pages_can_go_to_another_place_after_a_click() {
    // Apps show another page without loading one.
    let mut page = long(
        "header { position: fixed; top: 0; right: 0 }",
        "<header>head</header><button id=b>next</button>",
        "b.onclick = () => { document.body.innerHTML = '<header style=\"width: 90px\">other</header><main>' + '<p>new</p>'.repeat(90) + '</main>'; scrollTo(0, 0); };",
    );
    page.click("next");
    assert_eq!(
        (rows(&page, "other"), page.view().scroll),
        (vec![0], Some(0))
    );
    let mut page = long(
        "header { position: fixed; top: 0; right: 0 }",
        "<header>head</header><button id=b>next</button>",
        "b.onclick = () => { document.body.innerHTML = '<header style=\"width: 90px\">other</header><main>' + '<p>new</p>'.repeat(90) + '</main>'; setTimeout(() => scrollTo(0, 0), 200); };",
    );
    page.click("next");
    assert_eq!(
        (rows(&page, "other"), page.view().scroll),
        (vec![0], Some(0))
    );
}

#[test]
fn headers_of_new_pages_stay_at_the_top() {
    let mut page = long(
        "header { position: fixed; top: 0; left: 0; width: 100px }",
        "<button id=b>next</button>",
        "b.onclick = () => { scrollTo(0, 0); const header = document.createElement('header'); header.innerHTML = '<button id=down>head</button>'; document.body.prepend(header); down.onclick = () => { l60.scrollIntoView(); }; };",
    );
    page.click("next");
    assert_eq!(
        (rows(&page, "head"), page.view().scroll),
        (vec![0], Some(0))
    );
    page.tell(ToPage::Scroll(0));
    page.click("head");
    assert_eq!(
        (rows(&page, "head"), page.view().scroll),
        (vec![0], Some(61))
    );
}

#[test]
fn boxes_wait_until_the_whole_page_is_shown() {
    let words = "This is a sentence with a few words in it. ".repeat(12);
    let html = format!("<article><h1>Title</h1><p style='height: auto'>{words}</p><p style='height: auto'>{words}</p></article>
        <button onclick='it.hidden = false'>open</button><div class=box id=it hidden>the box</div>");
    let mut page = long("", &html, "");
    page.catch_up();
    let top = rows(&page, "open")[0] - 3;
    page.tell(ToPage::Scroll(top));
    page.click("open");
    assert_eq!(rows(&page, "the box"), [top + 5]);
    let whole = page.text();
    page.tell(ToPage::Read(true));
    page.settle();
    assert_eq!(page.view().extent, Extent::Article);
    assert_eq!(rows(&page, "the box"), [0; 0]);
    page.tell(ToPage::Read(false));
    page.settle();
    assert_eq!(page.text(), whole);
}

#[test]
fn boxes_do_not_open_in_the_rows_of_an_article() {
    let words = "This is a sentence with a few words in it. ".repeat(12);
    let html = format!("<article><h1>Title</h1><p style='height: auto'>{words}</p><p style='height: auto'>{words} <button onclick='it.hidden = false'>box</button></p>{}</article>
        {MENU_HTML}<div class=box id=it hidden>the box</div>", inner(30));
    let mut page = long("", &html, &format!("{MENU} onscroll = put;"));
    page.catch_up();
    let button = rows(&page, "open")[0];
    scroll_to(&mut page, button - 5);
    page.click("open");
    assert_eq!(rows(&page, "first"), [button + 1]);
    page.tell(ToPage::Read(true));
    page.settle();
    assert_eq!(page.view().extent, Extent::Article);
    scroll_to(&mut page, 9);
    page.click("box");
    page.tell(ToPage::Read(false));
    page.settle();
    // One has stayed next to its button while the user has scrolled, and the other one has opened in the meantime.
    assert_eq!(
        (rows(&page, "first"), rows(&page, "the box")),
        (vec![button + 1], vec![5]),
        "{}",
        page.text()
    );
}

#[test]
fn boxes_come_along_from_the_article() {
    let html = format!(
        "<article><h1>Title</h1>{MENU_HTML}{}</article><div class=box id=it style='background: #ddd' hidden>the box</div>",
        (0..40)
            .map(|n| format!(
                "<p style='height: auto'>{n} {}</p>",
                "This is a sentence with a few words in it. ".repeat(4)
            ))
            .collect::<String>()
    );
    let script = format!(
        "{MENU} onscroll = put; b.addEventListener('click', () => {{ it.hidden = false; }}); onresize = () => scrollTo(0, scrollY + 32);"
    );
    let mut page = long("", &html, &script);
    page.catch_up();
    let button = rows(&page, "open")[0];
    scroll_to(&mut page, button - 5);
    page.click("open");
    let expected = (vec![button + 1], vec![button]);
    assert_eq!((rows(&page, "first"), rows(&page, "the box")), expected);
    page.tell(ToPage::Read(true));
    page.settle();
    assert_eq!(page.view().extent, Extent::Article);
    // This is further down, but the row has a lower number than before.
    let top = button - 15;
    assert!(top > 20);
    scroll_to(&mut page, top);
    page.tell(ToPage::Read(false));
    page.settle();
    assert_eq!((rows(&page, "first"), rows(&page, "the box")), expected);
    // Scripts can scroll before the user does.
    page.tell(ToPage::Resize { cols: 60, rows: 21 });
    page.settle();
    assert_eq!(
        (rows(&page, "first"), rows(&page, "the box")),
        (expected.0, vec![button + 2])
    );
}

#[test]
fn boxes_go_with_the_page_when_it_is_longer_in_the_drawing() {
    let html = format!(
        "<div style='height: 64px; overflow: auto'>{}</div><button onclick='it.hidden = false'>open</button>
        <div class=box id=it style='top: 0' hidden><button onclick='l70.scrollIntoView()'>go</button>{}</div>",
        inner(50),
        "<p>box</p>".repeat(90)
    );
    let mut page = long("", &html, "");
    scroll_to(&mut page, 88);
    page.click("open");
    assert_eq!(rows(&page, "go"), [88]);
    let line = 40 + 50 + 1 + 30;
    page.click("go");
    assert_eq!(
        (page.view().scroll, rows(&page, "go")),
        (Some(line), vec![line])
    );
}

#[test]
fn boxes_can_open_on_a_shorter_page() {
    let html = "<button id=b>open</button><div class=box id=it hidden>the box</div>";
    let script = "b.onclick = () => { document.querySelectorAll('p:nth-of-type(-n + 20)').forEach((line) => line.remove()); scrollTo(0, 0); it.hidden = false; };";
    let mut page = long("", html, script);
    page.click("open");
    assert_eq!(
        (page.view().scroll, rows(&page, "the box")),
        (Some(0), vec![5])
    );
}
