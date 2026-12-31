//! Uses pages with headers and other boxes that stay in sight while the user scrolls.

use crossterm::event::MouseEventKind;

use super::*;
use crate::viewer::area_tests::{click, lines, live, mouse, show};
use crate::viewer::frame_tests::serve_pages;
use crate::viewer::live_tests::{Session, screen};
use crate::viewer::tests::{cells, loading, press, press_key, rows, scroll};

const HEADER: &str = "<header style='position: sticky; top: 0; background: white'>\
                      <a href=/home>Home</a></header>";

/// The first rows of the screen. It has nine.
fn first<const N: usize>(viewer: &Viewer) -> [String; N] {
    let rows = rows(viewer, N);
    std::array::from_fn(|row| rows[row].replace('▐', " ").trim_end().to_owned())
}

fn long_page() -> Viewer {
    show(&format!("{HEADER}{}", lines("text", 60)))
}

#[test]
fn headers_come_back_when_the_user_scrolls_up() {
    let mut viewer = long_page();
    assert_eq!(first(&viewer), ["Home", "text 1"]);
    press(&mut viewer, "jjjjj");
    assert_eq!(first(&viewer), ["text 5", "text 6"]);
    press(&mut viewer, "k");
    assert_eq!(first(&viewer), ["Home", "text 5"]);
    press(&mut viewer, "k");
    assert_eq!(first(&viewer), ["Home", "text 4"]);
    press(&mut viewer, "j");
    assert_eq!(first(&viewer), ["text 4", "text 5"]);
    mouse(&mut viewer, MouseEventKind::ScrollDown, (3, 3));
    mouse(&mut viewer, MouseEventKind::ScrollUp, (3, 3));
    assert_eq!(first(&viewer), ["Home", "text 5"]);
    // Links in there can be used, and nothing behind it.
    click(&mut viewer, (1, 0));
    assert_eq!(
        loading(&viewer).map(|(url, _)| url),
        Some("https://a.test/home")
    );
    // It is at its place again at the start.
    let mut viewer = long_page();
    press(&mut viewer, "Gg");
    assert_eq!(first(&viewer), ["Home", "text 1", "text 2"]);
}

#[test]
fn whole_screens_leave_nothing_out() {
    let mut viewer = long_page();
    press(&mut viewer, "G");
    let mut seen = Vec::new();
    while scroll(&viewer) > 0 {
        seen.extend(rows(&viewer, 9));
        press(&mut viewer, "b");
    }
    seen.extend(rows(&viewer, 9));
    for line in 1..=60 {
        let line = format!("text {line}");
        let is_there = seen
            .iter()
            .any(|row| row.replace('▐', " ").trim_end() == line);
        assert!(is_there, "{line}");
    }
}

#[test]
fn what_is_beside_the_text_stays() {
    for style in [
        "position: sticky; top: 16px; align-self: flex-start",
        "position: fixed; top: 16px; left: 0; bottom: 0",
    ] {
        let mut viewer = show(&format!(
            "<p>Head</p><div style='display: flex'><nav style='width: 160px; {style}'>{}</nav>\
             <main style='margin-left: auto; width: 480px'>{}</main></div><p>Foot</p><p>End</p>",
            lines("part", 3),
            lines("text", 40)
        ));
        let row = |left: &str, text: &str| format!("{left:20}{text}").trim_end().to_owned();
        assert_eq!(first::<2>(&viewer)[1], row("part 1", "text 1"), "{style}");
        press(&mut viewer, "jjjj");
        let seen = [
            row("", "text 4"),
            row("part 1", "text 5"),
            row("part 2", "text 6"),
        ];
        assert_eq!(first(&viewer), seen, "{style}");
        press(&mut viewer, "k");
        assert_eq!(first::<2>(&viewer)[1], row("part 1", "text 4"), "{style}");
    }
}

/// A box does not leave what it is in.
#[test]
fn names_of_sections_stay_until_the_next_one() {
    let sections = (1..=4).map(|index| {
        let name = format!("part{index}");
        format!(
            "<section><h4 id=s{index} style='position: sticky; top: 0; font: 16px serif'>Section {index}</h4>{}</section>",
            lines(&name, 12)
        )
    });
    let mut viewer = show(&sections.collect::<String>());
    press(&mut viewer, "jjj");
    assert_eq!(first(&viewer), ["Section 1", "part1 4", "part1 5"]);
    press(&mut viewer, "jjjjjjjjj");
    assert_eq!(first(&viewer), ["Section 1", "Section 2", "part2 1"]);
    press(&mut viewer, "j");
    assert_eq!(first(&viewer), ["Section 2", "part2 1", "part2 2"]);
    // What the user searches for is never behind them.
    press(&mut viewer, "/part3 7");
    press_key(&mut viewer, KeyCode::Enter);
    assert!(screen(&viewer).contains("part3 7"));
    press(&mut viewer, "/part2 1");
    press_key(&mut viewer, KeyCode::Enter);
    assert!(screen(&viewer).contains("part2 1"));
}

#[test]
fn links_do_not_lead_behind_a_name() {
    let mut viewer = show(&format!(
        "<a href='#text30'>Go</a><div><div style='position: sticky; top: 0; background: white'>Names</div>{}</div>\
         <div style='height: 9000px'></div>",
        lines("text", 60)
    ));
    // This one is not there for all of the page.
    press(&mut viewer, "f");
    let label = cells(&viewer)[0][0];
    press(&mut viewer, &label.to_string());
    assert_eq!(first(&viewer), ["Names", "text 30", "text 31"]);
}

#[test]
fn tables_keep_the_names_of_their_columns() {
    let table = |style: &str, head: &str| {
        let rows = (1..=30).map(|row| format!("<tr><td>one {row}<td>two {row}"));
        let rows: String = rows.collect();
        format!(
            "<style>th, td {{ padding: 0; text-align: left }} table {{ border-spacing: 0 }} {style}</style>\
             <p>Before</p><table><thead><tr>{head}<tbody>{rows}</table>{}",
            lines("after", 20)
        )
    };
    let head = "<th>First<th>Second";
    for style in [
        "th { position: sticky; top: 0; background: white }",
        "thead { position: sticky; top: 0; background: white }",
        "thead tr { position: sticky; top: 0 }",
    ] {
        let mut viewer = show(&table(style, head));
        press(&mut viewer, "jjjjj");
        let [names, row] = first(&viewer);
        let words = |row: &str| row.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(
            [names, row].map(|it| words(&it)),
            ["First Second", "one 5 two 5"]
        );
        press(&mut viewer, "k");
        assert_eq!(words(&first::<1>(&viewer)[0]), "First Second", "{style}");
        // A line below them has room beside the words.
        let mut viewer = show(&table(style, head).replace(
            "}</style>",
            "} th { border-bottom: 1px solid; width: 120px; padding: 0 16px }</style>",
        ));
        press(&mut viewer, "jjjjj");
        let names = first::<1>(&viewer)[0].clone();
        assert!(names.contains("▁▁"), "{style} {names}");
        // They leave together with the table.
        press(&mut viewer, "/after 10");
        press_key(&mut viewer, KeyCode::Enter);
        assert!(!screen(&viewer).contains("First"), "{style}");
    }
}

#[test]
fn tall_headers_leave_room_for_the_page() {
    let bar = |name: &str, top: usize, rows: usize| {
        let height = rows * 16;
        format!(
            "<div style='position: sticky; top: {top}px; height: {height}px; background: white'>{name}</div>"
        )
    };
    // A quarter of nine rows is two.
    let mut viewer = show(&(bar("Tall", 0, 3) + &lines("text", 60)));
    press(&mut viewer, "jjjjjjk");
    assert_eq!(first(&viewer), ["text 3", "text 4"]);
    let both = bar("One", 0, 1) + &bar("Two", 16, 1) + &bar("Three", 32, 1);
    let mut viewer = show(&(both + &lines("text", 60)));
    press(&mut viewer, "jjjjjjk");
    assert_eq!(first(&viewer), ["One", "Two", "text 5"]);
}

#[test]
fn what_opens_in_a_header_is_in_front_of_the_page() {
    let menu = "<div style='position: absolute; left: 32px; top: 16px; background: yellow; width: 80px'>\
                <p>menu 1</p><p>menu 2</p></div>";
    let header = "<header style='position: sticky; top: 0; background: white'>Head";
    let mut viewer = show(&format!("{header}{menu}</header>{}", lines("text", 60)));
    assert_eq!(
        first(&viewer),
        ["Head", "textmenu 1", "textmenu 2", "text 3"]
    );
    press(&mut viewer, "jjjjk");
    assert_eq!(
        first(&viewer),
        ["Head", "textmenu 1", "textmenu 2", "text 6"]
    );
    press(&mut viewer, "j");
    assert_eq!(first(&viewer), ["text 4", "text 5"]);
}

/// Dialogs and other things that the page has put in front of its header stay there.
#[test]
fn headers_do_not_hide_what_is_in_front_of_them() {
    let over = "<div style='position: absolute; top: 80px; left: 0; z-index: 9; background: yellow'>Over</div>";
    let mut viewer = show(&format!("{HEADER}{over}{}", lines("text", 60)));
    press(&mut viewer, "jjjjjjk");
    assert_eq!(first(&viewer), ["Over", "text 6"]);
    // The question is only on the first screen, as before.
    let question = "<div style='position: fixed; bottom: 0; background: yellow'>Cookies?</div>";
    let mut viewer = show(&format!("{HEADER}{question}{}", lines("text", 60)));
    assert!(rows(&viewer, 9)[8].starts_with("Cookies?"));
    press(&mut viewer, "jjjjjj");
    assert!(rows(&viewer, 9)[2].starts_with("Cookies?"));
    let question = "<div style='position: fixed; top: 32px; background: yellow'>Cookies?</div>";
    let mut viewer = show(&(question.to_owned() + &lines("text", 60)));
    press(&mut viewer, "jjjjk");
    assert!(!screen(&viewer).contains("Cookies?"));
}

#[test]
fn areas_have_headers_too() {
    let mut viewer = show(&format!(
        "<div style='height: 100vh; overflow: auto'>{HEADER}\
         <p style='position: sticky; top: 16px; background: white'>Names</p>{}</div>",
        lines("text", 40)
    ));
    press(&mut viewer, "jjjj");
    assert_eq!(scroll(&viewer), 0);
    assert_eq!(first(&viewer), ["text 3", "text 4"]);
    press(&mut viewer, "k");
    assert_eq!(first(&viewer), ["Home", "Names", "text 4"]);
    press(&mut viewer, "/text 30");
    press_key(&mut viewer, KeyCode::Enter);
    assert!(screen(&viewer).contains("text 30"));
}

#[test]
fn fields_in_headers_can_be_used_anywhere() {
    let header =
        "<header style='position: sticky; top: 0; background: white'><input size=10></header>";
    let mut viewer = show(&format!("{header}{}", lines("text", 60)));
    press(&mut viewer, "jjjjjjk");
    click(&mut viewer, (2, 0));
    press(&mut viewer, "word");
    assert_eq!(scroll(&viewer), 5);
    assert_eq!(cells(&viewer)[0][..4], ['w', 'o', 'r', 'd']);
}

#[test]
fn boxes_only_stay_where_other_browsers_keep_them() {
    let sticky = "<p style='position: sticky; top: 0'>Stays?</p>";
    let text = lines("text", 60);
    for html in [
        // It ends with what it is in.
        format!("<div>{sticky}</div>{text}"),
        // Only what is in there could scroll below it.
        format!("<div style='overflow: hidden'>{sticky}{text}</div>"),
        format!("<p style='position: sticky'>Stays?</p>{text}"),
        format!("<p style='position: sticky; bottom: 0'>Stays?</p>{text}"),
    ] {
        let mut viewer = show(&html);
        press(&mut viewer, "jjjjk");
        assert!(!screen(&viewer).contains("Stays?"), "{html:.80}");
    }
    // "areas = open" is for this too.
    let mut viewer = crate::viewer::tests::viewer();
    crate::viewer::tests::show(&mut viewer, "https://a.test/", &(sticky.to_owned() + &text));
    press(&mut viewer, "jjjjk");
    assert!(!screen(&viewer).contains("Stays?"));
}

#[test]
fn scripts_know_where_sticky_boxes_are() {
    let mut session = live(
        "<style>* { margin: 0 }</style><p>Before</p><div><h4 id=title style='position: sticky; top: 16px; height: 16px'>\
         <b id=inner>Name</b></h4><div style='height: 800px' id=said></div></div><div style='height: 800px'></div>\
         <script>const top = it => it.getBoundingClientRect().top;
         const say = () => { said.textContent = [scrollY, top(title), top(inner) - top(title)].map(Math.round); };
         addEventListener('scroll', say); say();</script>",
    );
    session.until_shown("0,16,0");
    session.press("jjjj");
    session.until("the name", |viewer| rows(viewer, 2)[1].starts_with("Name"));
    let page = session.viewer.page().unwrap();
    session.until("the place", |_| {
        let page = page.borrow();
        page.painting.whole().to_text().contains("64,16,0")
    });
}

#[test]
fn dark_pages_have_dark_headers() {
    let html = format!("{HEADER}{}", lines("text", 60));
    let mut session = Session::empty();
    (session.viewer.has_panes, session.viewer.is_dark) = (true, true);
    session.viewer.open(serve_pages(Box::leak(Box::new([(
        "/",
        &*Box::leak(html.into_boxed_str()),
    )]))));
    session.until_shown("text 8");
    session.press("jjjjjjk");
    session.until_shown("Home");
    let page = session.viewer.page().unwrap();
    let [_, behind] = page.borrow().painting.grid.colors(20, 5);
    assert!(behind[0] < 100, "{behind:?}");
}

/// What opens because of the user is where they are, and headers stay behind it.
#[test]
fn dialogs_are_in_front_of_headers() {
    let mut session = live(
        "<style>* { margin: 0 }</style>
         <header style='position: sticky; top: 0; background: white; z-index: 5'>
         <button onclick='box.hidden = false'>Open</button></header>
         <div id=box hidden style='position: fixed; inset: 0; background: yellow; z-index: 9'>Question</div>
         <div id=all></div><script>
         for (let i = 1; i < 60; i++) all.insertAdjacentHTML('beforeend', `<p>text ${i}</p>`);</script>",
    );
    session.until_shown("text 5");
    session.press("jjjjjjjjk");
    session.until_shown("Open");
    session.viewer.tell_scroll();
    session.pick("Open");
    session.until("the question", |viewer| {
        rows(viewer, 1)[0].starts_with("Question")
    });
    assert!(!screen(&session.viewer).contains("Open"));
}

#[test]
fn headers_stay_when_the_window_changes() {
    let mut viewer = long_page();
    press(&mut viewer, "jjjjjjjk");
    assert_eq!(first(&viewer), ["Home", "text 7"]);
    viewer.event(Event::Resize(60, 14));
    assert_eq!(first(&viewer), ["Home", "text 7"]);
}
