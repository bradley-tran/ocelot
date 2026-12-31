//! Texts without a size, for scripts.

use super::*;

#[test]
fn scripts_see_the_size_that_a_text_is_shown_with() {
    let page = Running::start(
        "<h1 id=a style='margin: 0; width: 2em'>A</h1><p id=b style='font-size: 0; margin: 0; padding: 1em'>gone</p>
        <p id=c style='font-size: 40px'>C <i id=d style='font-size: .01em'>gone</i></p><script>
            for (const el of [a, b, c, d]) {
                const { fontSize, lineHeight } = getComputedStyle(el);
                console.log(el.id, fontSize, lineHeight, el.offsetWidth, el.offsetHeight);
            }
        </script>",
    );
    assert_eq!(page.log[0], "log: a 16px 16px 32 16");
    assert!(
        page.log[1].starts_with("log: b 0px 0px") && page.log[1].ends_with(" 0"),
        "{}",
        page.log[1]
    );
    assert!(
        page.log[2].starts_with("log: c 16px 16px") && page.log[2].ends_with(" 16"),
        "{}",
        page.log[2]
    );
    assert!(
        page.log[3].starts_with("log: d 0px 0px 0"),
        "{}",
        page.log[3]
    );
}

#[test]
fn texts_can_get_a_size_later() {
    let mut page = Running::start(
        "<style>.small { font-size: 0 } b { transition: font-size .2s }</style>
        <p id=a>one <b>two</b></p><button id=b>Go</button><script>
            b.onclick = () => a.classList.toggle('small');
        </script>",
    );
    assert_eq!(
        page.text().split_whitespace().collect::<Vec<_>>(),
        ["one", "two", "Go"]
    );
    page.click("Go");
    page.catch_up();
    assert_eq!(page.text().split_whitespace().collect::<Vec<_>>(), ["Go"]);
    page.click("Go");
    page.catch_up();
    assert_eq!(
        page.text().split_whitespace().collect::<Vec<_>>(),
        ["one", "two", "Go"]
    );
}

#[test]
fn what_is_around_links_does_not_repeat_their_names() {
    let page = Running::start(
        "<style>a { display: inline-block; width: 80px; height: 16px; font-size: 0 }</style>
        <div id=a><a href=x>First</a> <a href=y>Second</a></div><script>a.onclick = () => {}</script>",
    );
    let text = page.text();
    assert_eq!(
        text.split_whitespace().collect::<Vec<_>>(),
        ["First", "Second"]
    );
}

#[test]
fn sizes_can_depend_on_a_property_with_a_type() {
    // Without the type, each size would be a part of the one around, and the last one too small to be seen.
    let page = |register: &str| {
        let page = Running::start(&format!(
            "<style>
                div {{ font-size: calc(4 * var(--unit)) }}
                body {{ font-size: 16px; --unit: calc(1em / 16) }}
            </style><script>{register}</script><div><div><div>text</div></div></div>"
        ));
        page.text().trim().to_owned()
    };
    assert_eq!(page(""), "");
    let register = "CSS.registerProperty({ name: '--unit', syntax: '<length>', inherits: true, initialValue: '1px' })";
    assert_eq!(page(register), "text");
}

#[test]
fn scripts_notice_that_a_text_is_cut_off() {
    let page = Running::start(
        "<style>p { margin: 0; width: 80px; line-height: 16px } .cut { overflow: hidden; white-space: nowrap }
            .low { overflow: hidden; height: 32px; padding: 8px }</style>
        <p class=cut>one two three four<p class=cut>one<p class=low>one two three four five six<p>onetwothreefour<script>
            for (const { clientWidth, scrollWidth, clientHeight, scrollHeight } of document.querySelectorAll('p'))
                console.log(clientWidth, scrollWidth, clientHeight, scrollHeight);
        </script>",
    );
    let sizes = [
        "log: 80 144 16 16",
        "log: 80 80 16 16",
        "log: 96 96 48 64",
        "log: 80 120 16 16",
    ];
    assert_eq!(page.log, sizes);
}
