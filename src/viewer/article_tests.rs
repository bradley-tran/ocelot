//! Tests of the reading view in the browser.

use super::frame_tests::{open_plain, serve_pages};
use super::live_tests::{Session, screen};
use super::tests::{arrive, page, press, show, viewer};
use super::*;

const TEXT: &str = "The margay is a small wild cat that lives in the forests of Central and South \
    America. It hunts at night, sleeps in trees and climbs down from them with its head first. ";

fn text(count: usize) -> String {
    (0..count)
        .map(|n| format!("<p>Part{n}. {TEXT}</p>"))
        .collect()
}

fn html(before: &str, count: usize, after: &str) -> String {
    let text = text(count);
    format!("<title>Margay</title>{before}<h1>Margay</h1><div>{text}</div>{after}")
}

fn scroll(viewer: &Viewer) -> usize {
    viewer.tab.history[viewer.tab.current].scroll
}

fn status(viewer: &Viewer) -> String {
    screen(viewer).lines().last().unwrap().to_owned()
}

#[test]
fn one_key_shows_the_article_and_brings_the_page_back() {
    let mut viewer = viewer();
    viewer.cols = 130;
    let menu = "<nav><p>Menu</p><p>Menu</p></nav>";
    show(&mut viewer, "https://a.test/cat", &html(menu, 20, menu));
    assert!(screen(&viewer).contains("Menu") && !status(&viewer).contains("Article"));
    press(&mut viewer, "a");
    assert!(!screen(&viewer).contains("Menu"));
    let line = status(&viewer);
    assert!(
        line.contains("a:whole page") && line.contains(" Article "),
        "{line}"
    );
    assert_eq!(viewer.message, None);
    press(&mut viewer, "ddd");
    let top = |viewer: &Viewer| {
        screen(viewer)
            .lines()
            .find(|line| !line.is_empty())
            .unwrap()
            .trim()
            .to_owned()
    };
    let start = top(&viewer);
    assert!(!start.is_empty());
    // Everything below the start stays the same, although the lines of the page are longer.
    press(&mut viewer, "a");
    assert!(!status(&viewer).contains("Article"));
    let part = |viewer: &Viewer| {
        let text = screen(viewer);
        text.split("Part")
            .nth(1)
            .unwrap()
            .split('.')
            .next()
            .unwrap()
            .to_owned()
    };
    let whole = part(&viewer);
    press(&mut viewer, "a");
    assert_eq!(part(&viewer), whole);

    // Every page has its own.
    show(&mut viewer, "https://a.test/dog", &html(menu, 9, ""));
    assert!(screen(&viewer).contains("Menu"));
    press(&mut viewer, "H");
    assert!(viewer.shows_article() && status(&viewer).contains(" Article "));
    press(&mut viewer, "L");
    assert!(!viewer.shows_article());
}

#[test]
fn a_page_without_an_article_says_so() {
    let mut viewer = viewer();
    let before = screen(&viewer);
    press(&mut viewer, "jja");
    let message = "Ocelot finds no article on this page";
    assert_eq!(viewer.message.as_deref(), Some(message));
    assert_eq!(scroll(&viewer), 2);
    assert!(!viewer.tab.history[0].is_article);
    press(&mut viewer, "g");
    assert_eq!(screen(&viewer), before);
    // It is found right away if the page gets one.
    press(&mut viewer, "r");
    arrive(
        &mut viewer,
        page("https://a.test/one", &html("", 9, ""), 80),
    );
    press(&mut viewer, "a");
    assert_eq!(viewer.message, None);
    assert!(viewer.shows_article());

    let mut empty = Viewer::new(80, 10, Loader::forgetful());
    press(&mut empty, "a");
    assert_eq!(empty.message.as_deref(), Some("There is no page here"));
}

#[test]
fn links_within_the_page_reach_what_is_not_in_the_article() {
    let mut viewer = viewer();
    let menu = "<nav><a href=#p5>Five</a> <a href=#end>End</a></nav>";
    let html = html(menu, 9, "<footer><p id=end>The end</p></footer>")
        .replace("<p>Part5", "<p id=p5>Part5");
    show(&mut viewer, "https://a.test/cat", &html);
    let index = viewer.tab.current;
    press(&mut viewer, "a");
    let go = |viewer: &mut Viewer, part: &str| {
        let url = Url::parse(&format!("https://a.test/cat#{part}")).unwrap();
        viewer.go_to(Request::get(url));
    };
    go(&mut viewer, "p5");
    assert!(viewer.shows_article() && screen(&viewer).trim_start().starts_with("Part5"));
    go(&mut viewer, "end");
    assert!(!viewer.shows_article() && screen(&viewer).contains("The end"));
    // The entries are places on the same page, which looks the same everywhere.
    let entries = |viewer: &Viewer| {
        let entries = viewer.tab.history[index..].iter();
        entries.map(|entry| entry.is_article).collect::<Vec<_>>()
    };
    assert_eq!(entries(&viewer), [false; 3]);
    press(&mut viewer, "a");
    assert_eq!(entries(&viewer), [true; 3]);
    go(&mut viewer, "p5");
    assert_eq!(entries(&viewer), [true; 4]);
    // This one does not exist, so there is no reason to show more.
    go(&mut viewer, "nowhere");
    assert_eq!(
        viewer.shows_article(),
        viewer.tab.history[viewer.tab.current].is_article
    );
}

#[test]
fn the_article_fits_the_terminal() {
    let mut viewer = viewer();
    show(
        &mut viewer,
        "https://a.test/cat",
        &html("<nav>Menu</nav>", 30, ""),
    );
    press(&mut viewer, "adddd");
    for cols in [40, 100, 60, 80] {
        let before = screen(&viewer);
        viewer.event(Event::Resize(cols, 11));
        viewer.fit_page();
        assert!(viewer.shows_article());
        let page = viewer.page().unwrap();
        assert_eq!(page.borrow().painting.grid.cols, usize::from(cols));
        let first = |text: &str| text.split("Part").nth(1).unwrap()[..3].to_owned();
        assert_eq!(first(&screen(&viewer)), first(&before));
    }
}

const PAGES: &[(&str, &str)] = &[
    (
        "/late",
        "<title>Late</title><p id=p>nothing yet<div id=d></div><script>\
         setTimeout(() => { d.innerHTML = '<nav>Menu</nav>' + ('<p>' + 'The margay is a small wild cat. '.repeat(9)).repeat(4); p.textContent = 'there'; }, 400);</script>",
    ),
    (
        "/none",
        "<title>None</title><p id=p>loading<script>setTimeout(() => { p.textContent = 'ready'; }, 100);</script>",
    ),
    (
        "/restless",
        "<title>Restless</title><p id=p>0<script>setInterval(() => { p.textContent = `time ${Date.now()}`; }, 50);</script>",
    ),
    (
        "/cat",
        "<title>Margay</title><style>* { margin: 0 }</style><nav id=n><p>Menu</nav><div id=d></div>\
         <p style='height:300em'></p><p>Imprint<script>\
         const text = 'The margay is a small wild cat. '.repeat(9);\
         let html = '';\
         for (let i = 0; i < 40; i++) html += `<p>Part${i}. ${text}</p>` + (i % 10 == 9 ? `<p class=late id=l${i}>later${i}</p>` : '');\
         d.innerHTML = html;\
         const seen = new IntersectionObserver((all) => all.forEach((e) => { if (e.isIntersecting) e.target.textContent = `came ${e.target.id}`; }));\
         document.querySelectorAll('.late').forEach((e) => seen.observe(e));\
         window.go = () => l29.scrollIntoView();d.firstChild.insertAdjacentHTML('beforeend', '<button onclick=go()>Jump</button> <button onclick=history.pushState(1,null,\"/dog\")>Push</button>');\
         const height = document.body.offsetHeight, width = d.offsetWidth;\
         onscroll = () => { document.title = `Margay ${height == document.body.offsetHeight && width == d.offsetWidth && !document.querySelector('[ocelot-read]')}`; };\
         </script><button onclick=go()>Go</button>",
    ),
];

#[test]
fn an_article_can_come_later() {
    let server = serve_pages(PAGES);
    let mut session = Session::open(&server.join("/late").unwrap());
    session.until_shown("nothing yet");
    session.press("a");
    let line = status(&session.viewer);
    assert!(line.contains("Looking for the article"), "{line}");
    session.until("the article", Viewer::shows_article);
    let text = screen(&session.viewer);
    assert!(
        !text.contains("Menu") && text.contains("The margay"),
        "{text}"
    );
    assert_eq!(session.viewer.message, None);

    // Loading the page again does not end it.
    session.press("r");
    session.until("the new page", |viewer| viewer.tab.loading.is_none());
    session.until("the article again", Viewer::shows_article);
    session.press("a");
    session.until_shown("Menu");
    session.press("r");
    session.until("the new page", |viewer| viewer.tab.loading.is_none());
    session.until_shown("Menu");
    assert!(!session.viewer.shows_article());
}

#[test]
fn ocelot_stops_looking_for_an_article() {
    let server = serve_pages(PAGES);
    for (path, sign) in [("/none", "ready"), ("/restless", "time")] {
        let mut session = Session::open(&server.join(path).unwrap());
        session.until("the page", |viewer| {
            viewer.page().is_some_and(|page| page.borrow().has_view())
        });
        session.press("a");
        assert!(session.viewer.awaits_article());
        // The user does not have to wait.
        session.press("a");
        assert!(!session.viewer.awaits_article());
        session.press("a");
        session.until_shown("Ocelot finds no article on this page");
        assert!(!session.viewer.awaits_article());
        session.until_shown(sign);
    }
}

#[test]
fn scripts_see_the_whole_page_and_where_the_user_is() {
    let server = serve_pages(PAGES);
    let mut session = Session::open(&server.join("/cat").unwrap());
    session.until_shown("Part0");
    session.press("a");
    session.until("the article", Viewer::shows_article);
    assert!(!screen(&session.viewer).contains("Menu"));
    let text = |viewer: &Viewer| viewer.page().unwrap().borrow().painting.grid.to_text();
    assert!(text(&session.viewer).contains("later39"));
    // These wait for the user to come near.
    for late in [9, 19, 29, 39] {
        assert!(text(&session.viewer).contains(&format!("later{late}")));
        let row = |text: &str| {
            text.lines()
                .position(|line| line.contains(&format!("Part{late}.")))
        };
        let row = row(&text(&session.viewer)).unwrap();
        session.viewer.scroll_to(row);
        session.until("the late part", |viewer| {
            text(viewer).contains(&format!("came l{late}"))
        });
        let last = session.viewer.last_scroll();
        assert_eq!(scroll(&session.viewer), row.min(last));
    }
    session.until("the title", |viewer| {
        viewer.page().unwrap().borrow().title.starts_with("Margay ")
    });
    let page = session.viewer.page().unwrap();
    assert_eq!(page.borrow().title, "Margay true");

    // The whole page comes back at the same place.
    session.press("a");
    session.until("the whole page", |viewer| !viewer.shows_article());
    assert!(screen(&session.viewer).contains("Part39"));
    session.press("G");
    session.until_shown("Go");
    session.press("a");
    session.until("the article", Viewer::shows_article);
}

#[test]
fn scripts_can_move_the_user_in_the_article() {
    let server = serve_pages(PAGES);
    let mut session = Session::open(&server.join("/cat").unwrap());
    session.until_shown("Part0");
    session.press("a");
    session.until("the article", Viewer::shows_article);
    session.pick("Jump");
    session.until("the place", |viewer| screen(viewer).contains("l29"));
    assert!(session.viewer.shows_article());
}

#[test]
fn places_that_scripts_add_show_the_article_as_well() {
    let server = serve_pages(PAGES);
    let mut session = Session::open(&server.join("/cat").unwrap());
    session.until_shown("Part0");
    session.press("a");
    session.until("the article", Viewer::shows_article);
    session.pick("Push");
    let place = |viewer: &Viewer| {
        let entry = &viewer.tab.history[viewer.tab.current];
        (entry.url.path().to_owned(), entry.is_article)
    };
    session.until("the new address", |viewer| place(viewer).0 == "/dog");
    assert!(place(&session.viewer).1);
}

#[test]
fn scripts_learn_where_the_article_is() {
    let server = serve_pages(&[(
        "/deep",
        "<title>Deep</title><nav style='height:900px'>Menu</nav><div id=d></div><script>\
         d.innerHTML = '<p>The margay is a small wild cat that lives in the forests of Central America.'.repeat(40);\
         onscroll = () => { document.title = `at ${scrollY > 800}`; };</script>",
    )]);
    let mut session = Session::open(&server.join("/deep").unwrap());
    session.until_shown("Menu");
    // The user has not scrolled, but there is something else at the top of the screen now.
    session.press("a");
    session.until("the article", Viewer::shows_article);
    session.until("the place", |viewer| {
        viewer.page().unwrap().borrow().title == "at true"
    });
}

#[test]
fn a_page_loaded_again_keeps_the_place_in_its_article() {
    let server = serve_pages(LONG);
    for is_live in [false, true] {
        let url = server.join("/long").unwrap();
        let mut session = if is_live {
            Session::open(&url)
        } else {
            open_plain(&url)
        };
        session.until_shown("Menu");
        session.press("a");
        session.until("the article", Viewer::shows_article);
        session.press("ddddd");
        let (row, before) = (scroll(&session.viewer), screen(&session.viewer));
        assert_eq!(row, 25);
        session.press("r");
        session.until("the new page", |viewer| {
            viewer.tab.loading.is_none() && viewer.shows_article()
        });
        assert_eq!(
            (scroll(&session.viewer), screen(&session.viewer)),
            (row, before)
        );
    }
}

const LONG: &[(&str, &str)] = &[(
    "/long",
    "<title>Long</title><nav><p>Menu<p>Menu</nav>\
     <p>One. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night. \
     <p>Two. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night. \
     <p>Three. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night. \
     <p>Four. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night. \
     <p>Five. The margay is a small wild cat that lives in the forests of Central and South America. It hunts at night. \
     <p style='height: 60em'><p>Six. The margay is a small wild cat that lives in the forests of Central and South America.",
)];
