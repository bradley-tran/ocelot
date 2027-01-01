//! Uses pages with scripts as a person would, each in its own process.

use tokio::runtime::Runtime;
use tokio::time::timeout;

use super::*;
use crate::blocker::Blocker;
use crate::databases::Databases;
use crate::sockets;
use crate::storage::Sites;
use crate::tests::{Dripping, read_request, serve, serve_with, stored};

pub struct Session {
    pub runtime: Runtime,
    pub viewer: Viewer,
}

impl Session {
    /// Opens a page of a server where scripts are on.
    pub fn open(url: &Url) -> Self {
        Self::with(Loader::forgetful(), url)
    }

    pub fn with(loader: Loader, url: &Url) -> Self {
        let viewer = Viewer::new(80, 12, loader);
        let runtime = Runtime::new().unwrap();
        let mut session = Self { runtime, viewer };
        session.go(url);
        session
    }

    /// A browser that shows nothing yet.
    pub fn empty() -> Self {
        let viewer = Viewer::new(80, 12, Loader::forgetful());
        let runtime = Runtime::new().unwrap();
        Self { runtime, viewer }
    }

    /// Goes to a page of a server where scripts are on.
    pub fn go(&mut self, url: &Url) {
        let sites = &self.viewer.loader.scripts.sites;
        lock(sites).set(url, true).unwrap();
        self.viewer.open(url.clone());
    }

    /// Runs the browser until something is true.
    pub fn until(&mut self, what: &str, is_true: impl Fn(&Viewer) -> bool) {
        let viewer = &mut self.viewer;
        let run = async {
            loop {
                viewer.tend_ties();
                viewer.tend_clip();
                viewer.tend_show();
                viewer.give_news();
                if is_true(viewer) {
                    break;
                }
                viewer.tell_scroll();
                viewer.go_on_finding();
                viewer.go_on_selecting();
                let page = viewer.changing_page();
                let shown = viewer.page();
                let can_listen = page.is_some() && viewer.can_listen();
                let is_idle = viewer.is_idle();
                let awake = viewer.awake_pages();
                let (rest_pause, show_pause) = (viewer.rest_pause(), viewer.show_pause());
                let loading = viewer.tab.loading.as_mut().map(|loading| &mut loading.page);
                tokio::select! {
                    result = finished(loading) => viewer.loaded(result),
                    (index, result) = unseen_loaded(&mut viewer.others, viewer.last_key) => {
                        viewer.loaded_unseen(index, result);
                    }
                    result = downloads::finished(&mut viewer.downloads) => viewer.saved(result),
                    problem = viewer.player.problem() => viewer.message = Some(problem),
                    end = playing::show_news(viewer.show.as_mut()) => viewer.follow_show(end),
                    result = finished(viewer.export.as_mut()) => {
                        viewer.export = None;
                        viewer.message = result.err();
                    }
                    () = sleep(rest_pause.unwrap_or_default()), if rest_pause.is_some() => {
                        viewer.rest_pointer();
                    }
                    () = sleep(show_pause.unwrap_or_default()), if show_pause.is_some() => {}
                    () = sleep(PROGRESS) => viewer.check_article(),
                    (frame, news) = page_news(shown.clone(), can_listen) => viewer.take_news(frame, news),
                    (tab, frame, news) = awake_news(awake) => {
                        viewer.take_awake_news(tab, frame, news);
                    }
                    request = page_leaves(shown, is_idle) => viewer.go_on(request),
                    () = late_images(page, Instant::now()) => viewer.refresh(),
                }
            }
        };
        let limit = Duration::from_secs(8);
        let result = self.runtime.block_on(async { timeout(limit, run).await });
        assert!(
            result.is_ok(),
            "{what} did not happen:\n{}\n\n{}",
            screen(&self.viewer),
            (self.viewer.page()).map_or(String::new(), |page| page
                .borrow()
                .painting
                .grid
                .to_text())
        );
    }

    pub fn until_shown(&mut self, text: &str) {
        self.until(text, |viewer| screen(viewer).contains(text));
    }

    pub fn press(&mut self, keys: &str) {
        let _guard = self.runtime.enter();
        for c in keys.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                '\t' => KeyCode::Tab,
                '\x1b' => KeyCode::Esc,
                '\x08' => KeyCode::Backspace,
                _ => KeyCode::Char(c),
            };
            assert_eq!(self.viewer.event(Event::Key(code.into())), Flow::Continue);
        }
    }

    /// Picks the link or control that a text belongs to.
    pub fn pick(&mut self, text: &str) {
        self.pick_with("f", text);
    }

    /// The same with another key that labels them.
    pub fn pick_with(&mut self, key: &str, text: &str) {
        self.press(key);
        let Mode::Hints(Hints { labels: hints, .. }) = &self.viewer.mode else {
            panic!("nothing can be picked:\n{}", screen(&self.viewer))
        };
        let page = self.viewer.page().unwrap();
        let lines = page.borrow().painting.grid.to_text();
        let (row, line) = lines
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(text))
            .unwrap_or_else(|| panic!("no {text} in:\n{lines}"));
        let col = width(&line[..line.find(text).unwrap()]);
        let label = hints
            .iter()
            .filter(|label| label.spot.row == row && label.spot.col <= col)
            .max_by_key(|label| label.spot.col)
            .map(|label| label.text.clone());
        self.press(&label.unwrap());
    }

    pub fn address(&self) -> &str {
        self.viewer.tab.history[self.viewer.tab.current].url.path()
    }
}

/// What is on screen, without colors.
pub fn screen(viewer: &Viewer) -> String {
    let frame = viewer.frame();
    let mut text = String::new();
    let mut parts = frame.split("\x1b[");
    text.push_str(parts.next().unwrap());
    for part in parts {
        let end = part.find(|c: char| c.is_ascii_alphabetic()).unwrap();
        // Other commands than going somewhere else only change how it looks.
        if part.as_bytes()[end] == b'H' {
            text.push('\n');
        }
        text.push_str(&part[end + 1..]);
    }
    text
}

#[test]
fn scripts_only_run_where_the_user_wants_them() {
    let server = serve(&[
        (
            "/",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<title>App</title><p id=p>empty<script src=/app.js></script>",
        ),
        (
            "/app.js",
            "200 OK\r\nContent-Type: text/javascript\r\n\r\np.textContent = 'made by a script'",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("made by a script");
    assert!(screen(&session.viewer).contains(" JS "));
    session.press("s");
    session.until_shown("empty");
    let message = "This page needs scripts. Press s to turn them on for 127.0.0.1";
    assert!(screen(&session.viewer).contains(message));
    assert!(!screen(&session.viewer).contains(" JS "));
    session.press("s");
    session.until_shown("made by a script");
    assert_eq!(session.viewer.tab.history.len(), 1);
}

#[test]
fn only_pages_without_much_to_read_need_scripts() {
    let script = "<script src=/app.js></script>";
    let story = "The margay is a small wild cat. ".repeat(12);
    for (text, is_empty) in [("A few words", true), (story.as_str(), false)] {
        for (script, has_script) in [(script, true), ("", false)] {
            let page = crate::viewer::tests::page(
                "https://a.test/",
                &format!("<p>{text}</p>{script}"),
                80,
            );
            assert_eq!(page.needs_scripts(), is_empty && has_script);
        }
    }
}

#[test]
fn people_can_use_what_scripts_have_made() {
    let server = serve(&[(
        "/",
        "200 OK\r\nContent-Type: text/html\r\n\r\n<input id=i><button id=b>Count</button><select id=s><option>Red<option>Blue</select>\
         <p id=p><p id=q>0<ul id=l></ul><script>\
         i.onkeydown = (e) => { if (e.key === 'Enter') { l.append(Object.assign(document.createElement('li'), { textContent: i.value })); i.value = ''; } };\
         i.oninput = () => { p.textContent = `typed ${i.value}`; };\
         b.onclick = () => { q.textContent = `${++q.dataset.n || (q.dataset.n = 1)} clicks`; i.focus(); };\
         s.onchange = () => { q.textContent = `chose ${s.value}`; };\
         i.onblur = () => { p.textContent = 'left'; }; p.textContent = 'ready';</script>",
    )]);
    let mut session = Session::open(&server);
    session.until_shown("ready");
    // None of these wait for the page.
    session.press("\tmilk\ntea\nx");
    session.until_shown("typed x");
    let screen = screen(&session.viewer);
    assert!(
        screen.contains("milk") && screen.contains("tea"),
        "{screen}"
    );
    let is_editing = |viewer: &Viewer| viewer.active().is_some();
    assert!(is_editing(&session.viewer));
    assert_eq!(session.viewer.typed_text(), "x");
    session.press("\x1b");
    session.until_shown("left");
    assert!(!is_editing(&session.viewer));
    // The page moves the user to the field.
    session.pick("Count");
    session.until("typing", is_editing);
    session.until_shown("1 clicks");
    session.press("\x1b");
    session.pick("Red");
    session.press("bl\n");
    session.until_shown("chose Blue");
}

#[test]
fn pages_can_ask_and_say_things() {
    let server = serve(&[(
        "/",
        "200 OK\r\nContent-Type: text/html\r\n\r\n<button id=a>Ask</button><button id=b>Name</button><button id=c>Many</button>\
         <button id=d>Say</button><p id=p><script>\
         a.onclick = () => { p.textContent = `sure: ${confirm('Are you\\nsure?')}`; };\
         b.onclick = () => { p.textContent = `name: ${prompt('Your name?', 'Bob')}`; };\
         c.onclick = () => { let n = 0; while (confirm('More?')) n++; p.textContent = `stopped after ${n}`; };\
         d.onclick = () => { alert('Hello\\x1b[31m there'); p.textContent = 'said'; }; p.textContent = 'ready';</script>",
    )]);
    let mut session = Session::open(&server);
    session.until_shown("ready");
    for (key, answer) in [
        ("y", "true"),
        ("n", "false"),
        ("\n", "true"),
        ("\x1b", "false"),
    ] {
        session.pick("Ask");
        session.until_shown("Are you sure?  (y: yes, n: no)");
        // Other keys do nothing.
        session.press("q");
        session.press(key);
        session.until_shown(&format!("sure: {answer}"));
    }
    session.pick("Name");
    session.until_shown("Your name? Bob");
    session.press("by\n");
    session.until_shown("name: Bobby");
    session.pick("Name");
    session.until_shown("Your name? Bob");
    session.press("\x1b");
    session.until_shown("name: null");
    session.pick("Many");
    for _ in 0..MAX_QUESTIONS {
        session.until_shown("More?");
        session.press("y");
    }
    session.until_shown("stopped after 5");
    session.pick("Say");
    session.until_shown("said");
    let frame = session.viewer.frame();
    assert!(frame.contains("Hello") && !frame.contains("\x1b[31m there"));
}

#[test]
fn scripts_and_people_share_the_history() {
    let server = serve(&[
        (
            "/",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<button id=a>Next</button><button id=b>Leave</button><button id=c>Home</button><p id=p><script>\
             let n = 0;\
             a.onclick = () => { n += 1; history.pushState(n, '', `/page/${n}`); p.textContent = `page ${n}`; };\
             b.onclick = () => { location.href = '/other'; };\
             c.onclick = () => { history.go(-n); };\
             onpopstate = (e) => { p.textContent = `page ${e.state ?? 0} again`; }; p.textContent = 'page 0';</script>",
        ),
        (
            "/other",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<p id=p>elsewhere<script>p.append('!')</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("page 0");
    session.pick("Next");
    session.until_shown("page 1");
    session.pick("Next");
    session.until_shown("page 2");
    assert_eq!(
        (session.address(), session.viewer.tab.history.len()),
        ("/page/2", 3)
    );
    session.press("H");
    session.until_shown("page 1 again");
    assert_eq!(session.address(), "/page/1");
    session.press("L");
    session.until_shown("page 2 again");
    session.pick("Leave");
    session.until_shown("elsewhere!");
    assert_eq!(
        (session.address(), session.viewer.tab.history.len()),
        ("/other", 4)
    );
    // The page is still as it was, and goes on from there.
    session.press("H");
    assert!(screen(&session.viewer).contains("page 2 again"));
    session.pick("Home");
    session.until_shown("page 0 again");
    assert_eq!((session.address(), session.viewer.tab.current), ("/", 0));
}

#[test]
fn scripts_and_styles_know_the_part_that_an_address_names() {
    let mut server = serve(&[(
        "/",
        "200 OK\r\nContent-Type: text/html\r\n\r\n<style>p { display: none } :target { display: block }</style><p>One</p><p id=two>Two \
         <script>onload = () => two.append(document.querySelector('p:target') === two ? 'found' : 'missed')</script>",
    )]);
    server.set_fragment(Some("two"));
    let mut session = Session::open(&server);
    session.until_shown("Two found");
}

#[test]
fn copying_an_address_does_not_click() {
    let (server, _) = serve_with(|_| {
        "200 OK\r\nContent-Type: text/html\r\n\r\n<a id=a href=/there>Link</a><p id=p>unused</p>\
         <script>a.onclick = () => { p.textContent = 'clicked'; return false };\
         history.replaceState(null, '', '/now');</script>"
    });
    let mut session = Session::open(&server);
    session.until("the new address", |viewer| {
        let entry = viewer.tab.history.first();
        entry.is_some_and(|entry| entry.url.path() == "/now")
    });
    session.until_shown("unused");
    session.press("c");
    let copied = |viewer: &mut Viewer| viewer.copied.take().unwrap().1;
    assert_eq!(copied(&mut session.viewer), format!("{server}now"));
    session.pick_with("C", "Link");
    assert_eq!(copied(&mut session.viewer), format!("{server}there"));
    session.pick("Link");
    session.until_shown("clicked");
    assert_eq!(session.address(), "/now");
}

#[test]
fn pages_that_only_lead_to_another_one_are_skipped() {
    let server = serve(&[
        (
            "/",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<script>location.replace('/two')</script>wait",
        ),
        (
            "/two",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<script>document.write('arrived')</script>",
        ),
        (
            "/loop",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<script>location.href = '/loop?'</script>",
        ),
        (
            "/loop?",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<script>location.href = '/loop'</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("arrived");
    assert_eq!(
        (session.address(), session.viewer.tab.history.len()),
        ("/two", 1)
    );
    session.viewer.open(server.join("/loop").unwrap());
    session.until_shown("The pages keep sending each other on");
    assert_eq!(session.address(), "/two");
}

#[test]
fn scripts_know_what_is_on_screen() {
    let server = serve(&[(
        "/",
        "200 OK\r\nContent-Type: text/html\r\n\r\n<style>*{margin:0} #p{position:fixed;top:0}</style><p id=p>start<div style='height:1600px'></div><p>end<script>\
         const say = () => { document.title = `${innerWidth} ${innerHeight} ${scrollY}`; };\
         onscroll = say; onresize = say; say();</script>",
    )]);
    let mut session = Session::open(&server);
    let shows = |title: &'static str| {
        move |viewer: &Viewer| {
            let page = viewer.page();
            page.is_some_and(|page| page.borrow().title == title)
        }
    };
    session.until("the start", shows("640 176 0"));
    session.press("jj");
    session.until("scrolling", shows("640 176 32"));
    session.viewer.event(Event::Resize(60, 21));
    session.viewer.fit_page();
    session.until("resizing", shows("480 320 32"));
}

#[test]
fn a_page_that_crashes_takes_nothing_else_with_it() {
    let server = serve(&[(
        "/",
        "200 OK\r\nContent-Type: text/html\r\n\r\n<p id=p><script>p.append('alive')</script>",
    )]);
    let mut session = Session::open(&server);
    session.until_shown("alive");
    let page = session.viewer.page().unwrap();
    page.borrow_mut().as_live().unwrap().crash();
    session.until_shown("This page has stopped working. Press r to load it again");
    // What it showed last is still there, and nothing else happens.
    assert!(screen(&session.viewer).contains("alive"));
    session.press("jfH");
    session.press("r");
    session.until("loading", |viewer| viewer.tab.loading.is_none());
    assert!(!Rc::ptr_eq(&page, &session.viewer.page().unwrap()));
}

#[test]
fn the_user_can_have_everything_new() {
    let (server, requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let kind = "Content-Type: text/html";
        let html = "<script src=/a.js></script><script>\
             const say = (text) => { document.getElementById('p').textContent = text };\
             const load = (path, cache) => fetch(path, { cache });\
             addEventListener('load', async () => { await load('/default'); say('done') });\
             const more = async () => {\
                 await load('/late'); await load('/checked', 'no-cache'); await load('/new', 'reload');\
                 await load('/none', 'no-store'); say('all of it');\
             };</script><p id=p>empty</p><button onclick=more()>more</button>";
        let body = if path == "/" { html } else { "" };
        format!("200 OK\r\n{kind}\r\n\r\n{body}")
    });
    let mut session = Session::open(&server);
    session.until_shown("done");
    let asked = || {
        let mut asked: Vec<_> = requests
            .try_iter()
            .map(|request| {
                let request = request.to_lowercase();
                let path = request.split(' ').nth(1).unwrap().to_owned();
                let mut lines = request.lines();
                let rule = lines.find_map(|line| line.strip_prefix("cache-control: "));
                format!("{path} {}", rule.unwrap_or_default())
            })
            .collect();
        asked.sort();
        asked
    };
    assert_eq!(asked(), ["/ ", "/a.js ", "/default "]);
    session.press("R");
    session.until("a new page", |viewer| viewer.tab.loading.is_none());
    session.until_shown("done");
    assert_eq!(
        asked(),
        ["/ no-cache", "/a.js no-cache", "/default no-cache"]
    );
    // Once that is done, the page can do as it likes.
    session.until("the end of loading", |viewer| {
        let page = viewer.page().unwrap();
        !page.borrow_mut().as_live().unwrap().renews()
    });
    session.pick("more");
    session.until_shown("all of it");
    let expected = [
        "/checked max-age=0",
        "/late ",
        "/new no-cache",
        "/none no-cache",
    ];
    assert_eq!(asked(), expected);
}

#[test]
fn the_user_decides_about_trackers() {
    let server = serve(&[("/", "200 OK\r\nContent-Type: text/html\r\n\r\n<p>page")]);
    let mut session = Session::open(&server);
    session.until_shown("page");
    let label = |session: &Session| session.viewer.tab.loading.as_ref().unwrap().label;
    let is_allowed =
        |session: &Session| lock(session.viewer.loader.tracker_sites()).contains(&server);
    for (allowed, text) in [
        (true, "Loading with ads and trackers:"),
        (false, "Loading without ads and trackers:"),
    ] {
        session.press("t");
        assert_eq!((is_allowed(&session), label(&session)), (allowed, text));
        session.until("a new page", |viewer| viewer.tab.loading.is_none());
    }
}

#[test]
fn a_search_follows_what_scripts_change() {
    let server = serve(&[(
        "/",
        "200 OK\r\nContent-Type: text/html\r\n\r\n<style>*{margin:0}</style><div id=top></div>\
         <p>First word</p><div style='height:400px'></div><p id=end>Second word</p>\
         <div style='height:800px'></div><button>Go</button><script>\
         const add = () => { document.getElementById('top').innerHTML = '<p>New word</p>'.repeat(30);\
         document.title = 'Changed' };\
         document.querySelector('button').onclick = () => setTimeout(add, 50)</script>",
    )]);
    let mut session = Session::open(&server);
    session.until_shown("First word");
    session.press("/word\nn");
    assert!(screen(&session.viewer).contains("Second word"));
    let find = |viewer: &Viewer| {
        let find = viewer.tab.find.as_ref().unwrap();
        (find.found.len(), find.current)
    };
    assert_eq!(find(&session.viewer), (2, Some(1)));
    let page = session.viewer.page().unwrap();
    let button = page.borrow().painting.actions.len() as u32 - 1;
    let spot = Spot {
        id: button,
        col: 0,
        row: 0,
    };
    session.viewer.pick(spot);
    session.until("a change", |viewer| {
        viewer.page().unwrap().borrow().title == "Changed"
    });
    // It is still at the same place, which is further down now.
    assert!(screen(&session.viewer).contains("Second word"));
    assert_eq!(find(&session.viewer), (32, Some(31)));
}

#[test]
fn scripts_have_the_letters_of_their_page() {
    let (server, requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let (kind, charset, content) = match path {
            "/" => (
                "text/html",
                "koi8-r",
                "<meta charset=koi8-r><link rel=stylesheet href=a.css><p id=p>мир \
                 <script src=page.js></script><script src=own.js charset=windows-1251></script>\
                 <script src=server.js charset=koi8-r></script>\
                 <form action=/sent method=post enctype=multipart/form-data><input name=q value=да></form>\
                 <script>p.append(document.characterSet); const link = document.createElement('a');\
                 link.href = '/д?д'; p.append(' ' + link.search + ' ' + new URL(link.href + 'д').search);\
                 const ask = new XMLHttpRequest(); ask.open('GET', '/data?д');\
                 ask.onload = () => { p.append(' ' + ask.responseText); document.forms[0].submit(); };\
                 setTimeout(() => ask.send(), 300);</script>",
            ),
            "/page.js" => ("text/javascript", "koi8-r", "p.append('страница ')"),
            "/own.js" => ("text/javascript", "windows-1251", "p.append('свой ')"),
            "/server.js" => (
                "text/javascript; charset=utf-8",
                "utf-8",
                "p.append('сервер ')",
            ),
            "/a.css" => ("text/css", "koi8-r", "p::before{content:'стиль '}"),
            "/data?%C4" => ("text/plain; charset=windows-1251", "windows-1251", "данные"),
            _ => ("text/html; charset=big5", "big5", "<p>寄出"),
        };
        let head = format!("200 OK\r\nContent-Type: {kind}\r\n\r\n");
        [head.into_bytes(), stored(content, charset)].concat()
    });
    let mut session = Session::open(&server);
    session.until_shown("стиль мир страница свой сервер KOI8-R ?%C4 ?%C4%D0%B4");
    session.until_shown("寄出");
    let sent = requests
        .try_iter()
        .find(|request| request.starts_with("POST"));
    // The letters are not UTF-8, so the test server cannot read them.
    assert!(
        sent.unwrap()
            .contains("name=\"q\"\r\n\r\n\u{fffd}\u{fffd}\r\n")
    );
}

#[test]
fn files_can_be_saved() {
    let server = serve(&[
        (
            "/",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<p><a href=/get>one</a><p><a href=/a.pdf>two</a>",
        ),
        (
            "/get",
            "200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\n\
             Content-Disposition: attachment; filename=\"a note.txt\"\r\n\r\ntext",
        ),
        (
            "/a.pdf",
            "200 OK\r\nContent-Type: application/pdf\r\n\r\n%PDF-1.7",
        ),
    ]);
    let folder = files::Temp::new("saved");
    let mut session = Session::open(&server);
    session.viewer.folder = Some(folder.0.clone());
    session.until_shown("one");
    session.pick("one");
    session.until_shown("Save a note.txt (4 bytes) in ");
    // Only an answer ends the question.
    session.press("jx");
    session.press("n");
    session.until("no", |viewer| matches!(viewer.mode, Mode::Normal));
    assert!(!folder.0.exists());
    session.pick("one");
    session.until_shown("Save a note.txt");
    session.press("y");
    session.until_shown("Saved ");
    let saved = std::fs::read_to_string(folder.0.join("a note.txt"));
    assert_eq!(saved.unwrap(), "text");
    session.pick("two");
    // This is only the start of one, so there is nothing to see.
    session.until_shown("It is broken. Save a.pdf (8 bytes)");
    assert!(screen(&session.viewer).contains("(y: yes, n: no)"));
    session.press("\n");
    session.until_shown("Saved ");
    assert_eq!(std::fs::read(folder.0.join("a.pdf")).unwrap(), b"%PDF-1.7");
    // The page has stayed.
    assert_eq!(
        (session.address(), session.viewer.tab.history.len()),
        ("/", 1)
    );
}

#[test]
fn saving_can_be_stopped() {
    // This server never sends the end of a file.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Url::parse(&format!("http://{}/a.zip", listener.local_addr().unwrap()));
    std::thread::spawn(move || {
        let mut open = Vec::new();
        for mut stream in listener.incoming().flatten() {
            read_request(&mut stream);
            let answer = [
                &b"HTTP/1.1 200 OK\r\nContent-Length: 10000\r\n\r\n"[..],
                &[1; 5000],
            ];
            let _ = std::io::Write::write_all(&mut stream, &answer.concat());
            open.push(stream);
        }
    });
    let server = server.unwrap();
    let folder = files::Temp::new("stopped");
    let part = folder.0.join("a.zip.part");
    let mut session = Session::open(&server);
    session.viewer.folder = Some(folder.0.clone());
    session.until_shown("Save a.zip (10 kB) in ");
    session.press("y");
    session.until_shown("↓ 50%");
    assert!(part.exists());

    session.press("q");
    session.until_shown("a.zip is not saved yet. Quit anyway?");
    session.press("n");
    session.press("\x1b");
    session.until_shown("Stop saving a.zip?");
    session.press("n");
    assert_eq!(session.viewer.downloads.len(), 1);
    session.press("\x1b");
    session.press("y");
    session.until_shown("Stopped saving a.zip");
    assert!(session.viewer.downloads.is_empty() && !part.exists());

    // Quitting has the same effect.
    session.viewer.open(server.clone());
    session.until_shown("Save a.zip");
    session.press("y");
    session.until_shown("↓ 50%");
    session.press("q");
    let yes = Event::Key(KeyCode::Char('y').into());
    assert_eq!(session.viewer.event(yes), Flow::Quit);
    drop(session);
    assert!(!part.exists());
}

#[test]
fn pictures_can_be_saved() {
    const SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>";
    let server = serve(&[
        (
            "/",
            "200 OK\r\nContent-Type: text/html\r\n\r\n<a href=/a.svg>one</a>",
        ),
        (
            "/a.svg",
            "200 OK\r\nContent-Type: image/svg+xml\r\n\r\n\
             <svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>",
        ),
    ]);
    let folder = files::Temp::new("picture");
    let mut session = Session::open(&server);
    session.viewer.folder = Some(folder.0.clone());
    session.until_shown("one");
    // There is no picture yet.
    session.press("y");
    assert!(session.viewer.downloads.is_empty());
    session.pick("one");
    session.until_shown("a.svg (62 bytes)");
    assert!(screen(&session.viewer).contains("y:save"));
    session.press("y");
    session.until_shown("Saved a.svg in ");
    assert_eq!(
        std::fs::read_to_string(folder.0.join("a.svg")).unwrap(),
        SVG
    );
    // It is a page like any other.
    session.press("H");
    assert!(screen(&session.viewer).contains("one"));
    session.press("L");
    assert!(screen(&session.viewer).contains("y:save"));
}

#[test]
fn files_can_be_given_to_scripts() {
    const PAGE: &str = "200 OK\r\nContent-Type: text/html\r\n\r\n\
        <input type=file id=i hidden multiple><button id=b>Send files</button><button id=l>Later</button><p id=p><script>\
        b.onclick = () => i.click();\
        l.onclick = () => { p.textContent = 'later'; i.click(); i.click(); };\
        i.onchange = async () => {\
            const body = new FormData();\
            for (const file of i.files) body.append('f', file);\
            i.click();\
            p.textContent = await (await fetch('/up', { method: 'POST', body })).text();\
        };\
        i.click(); setTimeout(() => { i.click(); p.textContent = 'ready'; }, 50);</script>";
    let (server, _requests) = serve_with(|request| {
        if !request.starts_with("POST") {
            return PAGE.to_owned();
        }
        let names = request.matches("filename=\"").count();
        let content = request.matches("some text").count();
        format!("200 OK\r\n\r\ngot {names} files and {content} texts")
    });
    let temp = files::Temp::new("give");
    std::fs::create_dir_all(&temp.0).unwrap();
    for name in ["a.txt", "b.txt"] {
        std::fs::write(temp.0.join(name), "some text").unwrap();
    }
    let mut session = Session::open(&server);
    session.viewer.source = format!("{}/", temp.0.display());
    session.until_shown("ready");
    // Pages cannot ask for files by themselves.
    assert!(matches!(session.viewer.mode, Mode::Normal));
    session.pick("Send files");
    session.until_shown(" File: ");
    session.press("a\nb\n");
    assert!(screen(&session.viewer).contains(" • b.txt"));
    session.press("\x1b");
    session.until_shown("got 2 files and 2 texts");
    // It wanted more, but the user has not asked for that.
    assert!(matches!(session.viewer.mode, Mode::Normal));
    session.pick("Later");
    session.until_shown(" File: ");
    session.press("\x1b");
    session.until_shown("later");
    assert!(matches!(session.viewer.mode, Mode::Normal));
}

/// Starts a server that shows a page, and that only takes the whole of what is sent to it when it
/// is told to.
fn serve_slowly(page: &'static str) -> (Url, std::sync::mpsc::Sender<()>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let (go_on, may_go_on) = std::sync::mpsc::channel();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let head = reader.by_ref().lines().map_while(Result::ok);
            let head: Vec<_> = head.take_while(|line| !line.is_empty()).collect();
            let length = head.iter().find_map(|line| {
                let line = line.to_ascii_lowercase();
                line.strip_prefix("content-length: ")?.parse::<u64>().ok()
            });
            let answer = match length {
                None => page.to_owned(),
                Some(length) => {
                    may_go_on.recv().unwrap();
                    let got = std::io::copy(&mut reader.take(length), &mut std::io::sink());
                    format!("<p>got {} of {length}", got.unwrap() == length)
                }
            };
            let answer = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html\r\n\r\n{answer}"
            );
            let _ = (&stream).write_all(answer.as_bytes());
        }
    });
    (Url::parse(&address).unwrap(), go_on)
}

#[test]
fn the_user_sees_how_much_was_sent() {
    // Connections take some of it at once, so there has to be more.
    let (server, go_on) = serve_slowly(
        "<form id=f method=post enctype=multipart/form-data><input type=file name=a id=i></form>\
         <button id=b>Fetch</button><button id=c>Form</button><p id=p>ready<script>\
         const bytes = new Uint8Array(15e6);\
         b.onclick = async () => { p.innerHTML = await (await fetch('/', { method: 'POST', body: bytes })).text(); };\
         c.onclick = () => { const all = new DataTransfer(); all.items.add(new File([bytes], 'a')); i.files = all.files; f.submit(); };\
         </script>",
    );
    let mut session = Session::open(&server);
    session.until_shown("ready");
    for (button, length) in [("Fetch", "15000000"), ("Form", "150002")] {
        assert!(!screen(&session.viewer).contains('↑'));
        session.pick(button);
        session.until("sending", |viewer| {
            let progress = viewer.loader.uploads().progress();
            progress.is_some_and(|(sent, _)| sent > 0)
        });
        let screen = screen(&session.viewer);
        let (_, percent) = screen.split_once(" ↑ ").unwrap();
        let percent: u64 = percent.split_once('%').unwrap().0.parse().unwrap();
        assert!(percent < 100, "{screen}");
        assert_eq!(screen.contains("Sending the form to"), button == "Form");
        go_on.send(()).unwrap();
        session.until_shown(&format!("got true of {length}"));
        assert_eq!(session.viewer.loader.uploads().progress(), None);
    }
}

#[test]
fn stopping_a_form_stops_its_progress() {
    let (server, _go_on) = serve_slowly(
        "<form method=post><textarea name=t id=t></textarea></form><button id=b>Fill</button><p id=p><script>\
         b.onclick = () => { t.value = 'x'.repeat(1e7); document.forms[0].submit(); }; p.textContent = 'ready'</script>",
    );
    let mut session = Session::open(&server);
    session.until_shown("ready");
    session.pick("Fill");
    session.until_shown(" ↑ ");
    session.press("\x1b");
    assert!(!screen(&session.viewer).contains('↑'));
}

#[test]
fn quitting_does_not_cut_off_an_upload_unasked() {
    let (server, go_on) = serve_slowly(
        "<button id=b>Send it</button><p id=p>ready<p id=q><script>b.onclick = () => {\
         const xhr = new XMLHttpRequest();\
         xhr.upload.onprogress = (e) => { q.textContent = e.loaded < e.total && e.total === 15e6 ? 'on its way' : 'sent'; };\
         xhr.onload = () => { p.innerHTML = xhr.responseText; };\
         xhr.open('POST', '/'); xhr.send(new Uint8Array(15e6)); };</script>",
    );
    let quit = |session: &mut Session, key| session.viewer.event(Event::Key(key));
    let mut session = Session::open(&server);
    session.until_shown("ready");
    session.pick("Send it");
    session.until_shown("on its way");
    session.press("q");
    let shown = screen(&session.viewer);
    let (_, question) = shown.split_once("The upload is at ").unwrap();
    assert!(
        question.contains("%. Quit anyway?  (y: yes, n: no)"),
        "{question}"
    );
    session.press("n");
    assert!(matches!(session.viewer.mode, Mode::Normal));
    session.press("q");
    go_on.send(()).unwrap();
    // The question stays, but not what is no longer true.
    session.until_shown("Everything is done now. Quit?");
    session.press("n");
    session.until_shown("got true of 15000000");
    session.until_shown("sent");
    assert_eq!(quit(&mut session, KeyCode::Char('q').into()), Flow::Quit);
}

#[test]
fn servers_can_tell_pages_something() {
    let (server, asked) = sockets::tests::serve(
        "<p><a href=/other>Away</a><p id=p><script>let n = 0;
        const connect = () => { const ws = new WebSocket('/hello'); n++;
            ws.onmessage = (e) => { if (e.data === 'hello') ws.send('thanks'); else p.textContent = `${e.data} ${n}` };
            ws.onclose = () => { p.textContent = 'lost'; setTimeout(connect, 50) } };
        connect()</script>",
    );
    let mut session = Session::open(&server);
    session.until_shown("thanks 1");
    let asked = || asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(asked().starts_with("GET /hello "));
    // The server does not have to talk to a page that nobody looks at.
    session.pick("Away");
    session.until_shown("another page");
    assert_eq!(asked(), "closed 1001");
    session.press("H");
    session.until_shown("thanks 2");
    assert!(asked().starts_with("GET /hello "));
    // It does not have to talk to one that has crashed either.
    let page = session.viewer.page().unwrap();
    page.borrow_mut().as_live().unwrap().crash();
    assert_eq!(asked(), "closed 1001");
}

#[test]
fn pages_can_listen_to_servers() {
    let (server, asked) = sockets::tests::serve(
        "<p><a href=/other>Away</a><p id=p><script>
        const es = new EventSource('/events'); let n = 0;
        es.onmessage = (e) => { p.textContent = `${e.data} ${++n}` }</script>",
    );
    let mut session = Session::open(&server);
    session.until_shown("hello 1");
    let asked = || asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!asked().contains("last-event-id"));
    session.pick("Away");
    session.until_shown("another page");
    assert_eq!(asked(), "gone");
    session.press("H");
    session.until_shown("hello 2");
    assert!(asked().contains("last-event-id: 5"));
}

#[test]
fn databases_are_there_the_next_time() {
    const PAGE: &str = "200 OK\r\nContent-Type: text/html\r\n\r\n<button id=b>Count</button><a href=/next>Next</a><p id=p><script>\
         let db; const opening = indexedDB.open('counts', 1);\
         opening.onupgradeneeded = () => opening.result.createObjectStore('s');\
         opening.onsuccess = () => { db = opening.result; count(); };\
         const count = () => { const tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s'); let n;\
             s.get('n').onsuccess = (e) => { n = (e.target.result ?? 0) + 1; s.put(n, 'n'); };\
             tx.oncomplete = () => { p.textContent = `counted to ${n}`; }; };\
         b.onclick = count;</script>";
    let server = serve(&[("/", PAGE), ("/next", PAGE)]);
    let temp = files::Temp::new("lasting");
    let loader = || {
        let databases = Databases::open(temp.0.clone());
        Loader::with_databases(Blocker::open(None, Sites::open(None)), databases)
    };
    let mut session = Session::with(loader(), &server);
    session.until_shown("counted to 1");
    session.press("r");
    session.until_shown("counted to 2");
    session.pick("Next");
    session.until_shown("counted to 3");
    // This page was still open and has not seen what the other one did.
    session.press("H");
    session.until_shown("counted to 2");
    session.pick("Count");
    session.until_shown("counted to 4");
    drop(session);
    let mut session = Session::with(loader(), &server);
    session.until_shown("counted to 5");
}

#[test]
fn workers_run_next_to_the_page() {
    const PAGE: &str = "200 OK\r\nContent-Type: text/html\r\n\r\n<button id=b>Count</button><a href=/next>Next</a><p id=p>ready<script>\
         const wait = (request) => new Promise((resolve, reject) => { request.onsuccess = () => resolve(request.result); request.onerror = () => reject(request.error); });\
         const count = async () => { const db = await opened, tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');\
             for (let i = 0; i < 100; i++) await wait(s.put(((await wait(s.get('n'))) ?? 0) + 1, 'n')); return new Promise((resolve) => { tx.oncomplete = () => resolve('done'); tx.onabort = () => resolve(`${tx.error}`); }); };\
         const opened = (() => { const opening = indexedDB.open('counts', 1); opening.onupgradeneeded = () => opening.result.createObjectStore('s'); return wait(opening); })();\
         const stuck = new Worker('stuck.js');\
         b.onclick = async () => {\
             await opened; const workers = [1, 2, 3].map((n) => new Worker('count.js', { name: `${n}` }));\
             const ends = workers.map((w) => new Promise((resolve) => { w.onmessage = (e) => resolve(e.data); w.onerror = (e) => resolve(e.message); w.postMessage(String(count)); }));\
             const all = await Promise.all([count(), ...ends]), n = await wait((await opened).transaction('s').objectStore('s').get('n'));\
             p.textContent = `${all.join(' ')} counted to ${n}`; for (const w of workers) w.terminate(); };</script>";
    const COUNT: &str = "200 OK\r\nContent-Type: text/javascript\r\n\r\nimportScripts('/lib.js'); \
         const opened = wait(indexedDB.open('counts', 1)); \
         onmessage = async (e) => { const answer = await eval(e.data)(); postMessage(`${name}:${answer}`); };";
    const LIB: &str = "200 OK\r\nContent-Type: text/javascript\r\n\r\nconst wait = (request) => new Promise((resolve, reject) => { request.onsuccess = () => resolve(request.result); request.onerror = () => reject(request.error); });";
    const STUCK: &str = "200 OK\r\nContent-Type: text/javascript\r\n\r\nfor (;;);";
    let server = serve(&[
        ("/", PAGE),
        ("/next", PAGE),
        ("/count.js", COUNT),
        ("/lib.js", LIB),
        ("/stuck.js", STUCK),
    ]);
    let temp = files::Temp::new("workers");
    let databases = Databases::open(temp.0.clone());
    let loader = Loader::with_databases(Blocker::open(None, Sites::open(None)), databases);
    let mut session = Session::with(loader, &server);
    session.until_shown("ready");
    session.pick("Count");
    session.until_shown("done 1:done 2:done 3:done counted to 400");
    // The page before this one stands still now, with its workers.
    session.pick("Next");
    session.until_shown("ready");
    session.pick("Count");
    session.until_shown("counted to 800");
    session.press("H");
    session.until_shown("counted to 400");
    session.pick("Count");
    session.until_shown("counted to 1200");
}

#[test]
fn text_shows_up_while_it_arrives() {
    let server = Dripping::start(
        "<p id=p>ready<script>(async () => { const r = await fetch('/parts'); p.textContent = 'start ';
        for await (const part of r.body.pipeThrough(new TextDecoderStream())) p.append(part); p.append(' over') })()</script>",
    );
    let mut session = Session::open(&server.url);
    session.until_shown("ready");
    server.say("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
    session.until_shown("start");
    server.say("one ");
    session.until_shown("start one");
    server.say("two");
    session.until_shown("start one two");
    server.stop();
    session.until_shown("start one two over");
    assert_eq!(server.told(), "GET /parts HTTP/1.1");

    // Nobody is left to read it after the page has crashed.
    session.press("r");
    session.until_shown("ready");
    server.say("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\none");
    session.until_shown("start one");
    assert_eq!(server.told(), "GET /parts HTTP/1.1");
    let page = session.viewer.page().unwrap();
    page.borrow_mut().as_live().unwrap().crash();
    assert_eq!(server.told(), "gone");
}

#[test]
fn a_site_can_stay_light_in_the_dark() {
    let (server, _) = serve_with(|_| {
        "200 OK\r\nContent-Type: text/html\r\n\r\n<!doctype html><p>text</p>\
         <script>document.write(matchMedia('(prefers-color-scheme: dark)').matches)</script>"
    });
    let mut session = Session::open(&server);
    session.press("w");
    let message = session.viewer.message.clone().unwrap();
    assert!(message.starts_with("Pages are light"), "{message}");
    session.viewer.is_dark = true;
    let ground = |session: &Session| {
        let page = session.viewer.page().unwrap();
        page.borrow().painting.grid.background(0, 0)
    };
    session.viewer.open(server.clone());
    session.until_shown("true");
    assert_eq!(ground(&session), [30; 3]);
    session.press("w");
    session.until_shown("false");
    assert_eq!(ground(&session), [255; 3]);
    session.press("w");
    session.until_shown("true");
    assert_eq!(ground(&session), [30; 3]);
}
