//! Runs small pages, with a stand-in for Ocelot at the other end.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant};

use blitz_dom::NodeId;
use url::Url;

use super::{STACK, run};
use crate::databases::{Databases, Reader};
use crate::files::Temp;
use crate::paint::{Action, Form, WHITE};
use crate::policy::BLOCKED;
use crate::wire::{
    self, Answer, Connect, Fetch, FileWish, Focus, FromPage, Goodbye, Listen, MOST_UNHEARD,
    MOST_UNREAD, More, SocketMessage, SocketNews, Start, Store, Stored, ToPage, Typed, Upload,
    View,
};

mod canvas;
mod components;
mod containers;
mod crypto;
mod fields;
mod languages;
mod order;
mod overlays;
mod packing;
mod parts;
mod paths;
mod pictures;
mod pointing;
mod ports;
mod programs;
mod rules;
mod scroll;
mod selectors;
mod shapes;
mod sizes;
mod states;
mod subgrids;
mod toggles;
mod workers;

const URL: &str = "https://a.test/dir/page?q=1";

/// A page that is running.
struct Running {
    page: UnixStream,
    files: HashMap<String, (String, String)>,
    view: Option<View>,
    is_settled: bool,
    /// Whether the last drawing was only a part of the page.
    is_part: bool,
    /// How many things that the user did the page has been told of.
    told: u32,
    /// What scripts have logged, and what went wrong.
    log: Vec<String>,
    /// All other messages.
    said: Vec<FromPage>,
    cookies: String,
    databases: Databases,
    /// What the page and each of its workers know about the databases.
    readers: HashMap<u32, Reader>,
}

/// What a page has in it if its areas should scroll by themselves.
const PANES: &str = "<!-- panes -->";

impl Running {
    fn start(html: &str) -> Self {
        Self::with_files(html, &[])
    }

    /// The files are given by their addresses, with their type and content.
    fn with_files(html: &str, files: &[(&str, &str, &str)]) -> Self {
        Self::with(html, files, Databases::default())
    }

    /// Runs only a script, and keeps its databases in a folder.
    fn with_databases(script: &str, dir: &Temp) -> Self {
        let databases = Databases::open(dir.0.clone());
        let html = format!(
            "<script>
                const wait = (request) => new Promise((resolve, reject) => {{ request.onsuccess = () => resolve(request.result); request.onerror = () => reject(request.error); }});
                const over = (tx) => new Promise((resolve) => {{ tx.oncomplete = () => resolve('complete'); tx.onabort = () => resolve(`abort ${{tx.error?.name}}`); }});
                const start = (work) => work().catch((e) => console.log('failed', e.name, e.message, e.stack));
                const open = (version, change, name = 'd') => {{ const opening = indexedDB.open(name, version); opening.onupgradeneeded = (e) => change(opening.result, opening.transaction, e.oldVersion); return wait(opening); }};
                {script}
            </script>"
        );
        Self::with(&html, &[], databases)
    }

    fn with(html: &str, files: &[(&str, &str, &str)], databases: Databases) -> Self {
        Self::open(html, files, databases, false)
    }

    /// A page for people who prefer dark ones.
    fn dark(html: &str) -> Self {
        Self::open(html, &[], Databases::default(), true)
    }

    fn open(html: &str, files: &[(&str, &str, &str)], databases: Databases, is_dark: bool) -> Self {
        let mut running = Self::begin(html, files, databases, is_dark);
        running.settle();
        running
    }

    /// A page that has only started to load.
    fn begin(
        html: &str,
        files: &[(&str, &str, &str)],
        databases: Databases,
        is_dark: bool,
    ) -> Self {
        Self::begin_at(URL, html, files, databases, is_dark)
    }

    fn begin_at(
        url: &str,
        html: &str,
        files: &[(&str, &str, &str)],
        databases: Databases,
        is_dark: bool,
    ) -> Self {
        let (page, there) = UnixStream::pair().unwrap();
        page.set_read_timeout(Some(Duration::from_secs(12)))
            .unwrap();
        let input = there.try_clone().unwrap();
        thread::Builder::new()
            .stack_size(STACK)
            .spawn(move || run(input, Box::new(there)).unwrap())
            .unwrap();
        let files = files.iter().map(|(url, kind, content)| {
            let file = ((*kind).to_owned(), (*content).to_owned());
            ((*url).to_owned(), file)
        });
        let mut running = Self {
            page,
            files: files.collect(),
            view: None,
            is_settled: false,
            is_part: false,
            told: 0,
            log: Vec::new(),
            said: Vec::new(),
            cookies: String::new(),
            databases,
            readers: HashMap::new(),
        };
        running.tell(ToPage::Start(Box::new(Start {
            paper: None,
            url: url.into(),
            markup: html.to_owned().into(),
            hiding: ".an-ad{display:none!important}".into(),
            has_pictures: true,
            referrer: String::new(),
            cols: 60,
            rows: 20,
            local: vec![("kept".into(), "yes".into())],
            session: Vec::new(),
            user_agent: "Test".into(),
            time_zone: "Europe/Berlin".into(),
            shows_log: true,
            secret: running.databases.secret(),
            background: WHITE,
            has_backdrops: true,
            density: None,
            has_large_titles: false,
            has_panes: html.contains(PANES),
            is_dark,
            is_ground_dark: false,
            framing: None,
            opener: None,
        })));
        running
    }

    fn tell(&mut self, message: ToPage) {
        self.told += u32::from(message.is_input());
        wire::write(&mut self.page, &message).unwrap();
    }

    fn fetch(&mut self, fetch: &Fetch) {
        if fetch.url.contains("/held") {
            // The test itself answers this.
            return;
        }
        if fetch.is_watched {
            let bytes = fetch.body.len() as u64 / 2;
            self.tell(ToPage::Sent {
                id: fetch.id,
                bytes,
            });
        }
        let result = match self.files.get(&fetch.url) {
            None if fetch.url.contains("/blocked") => Err(BLOCKED.into()),
            // The test itself sends the rest.
            None if fetch.url.contains("/parts") => Ok(Answer {
                status: 200,
                url: fetch.url.clone(),
                headers: vec![
                    ("content-type".into(), "text/plain; charset=utf-8".into()),
                    ("content-length".into(), "6".into()),
                ],
                body: Vec::new(),
                is_whole: false,
            }),
            Some((kind, content)) => Ok(Answer {
                status: 200,
                url: fetch.url.clone(),
                headers: vec![("content-type".into(), kind.clone())],
                body: content.clone().into(),
                is_whole: true,
            }),
            None if fetch.url.ends_with("/echo") => Ok(Answer {
                status: 201,
                url: fetch.url.clone(),
                headers: vec![("x-test".into(), "1".into())],
                body: format!("{} {:?} ", fetch.method, fetch.headers)
                    .into_bytes()
                    .into_iter()
                    .chain(fetch.body.iter().copied())
                    .collect(),
                is_whole: true,
            }),
            None => Err("not found".into()),
        };
        self.tell(ToPage::Answer {
            id: fetch.id,
            result,
        });
    }

    fn next(&mut self) {
        match wire::read(&mut self.page).unwrap() {
            FromPage::View(view) => {
                assert!(view.painting.is_valid());
                let mut view = *view;
                let is_part = view.painting.part.is_some();
                if std::mem::replace(&mut self.is_part, is_part) {
                    // This only adds what the last one did not have.
                    let before = self.view.as_ref().and_then(|view| view.scroll);
                    view.scroll = view.scroll.or(before);
                }
                if is_part {
                    let mut painting = self.view.take().unwrap().painting;
                    assert!(Form::of(&painting).fits(&Form::of(&view.painting)));
                    painting.put_in(view.painting);
                    view.painting = painting;
                }
                self.view = Some(view);
                self.tell(ToPage::Seen);
            }
            FromPage::Handled { focus, handled } => {
                let view = self.view.as_mut().unwrap();
                (view.focus, view.handled, view.scroll) = (focus, handled, None);
            }
            FromPage::Fetch(fetch) => {
                self.fetch(&fetch);
                self.said.push(FromPage::Fetch(fetch));
            }
            FromPage::Cookies => {
                let cookies = self.cookies.clone();
                self.tell(ToPage::Cookies(cookies));
            }
            FromPage::SetCookie(cookie) => self.cookies = cookie,
            FromPage::Database { asker, wish } => {
                let page = Url::parse(URL).unwrap();
                let reader = self.readers.entry(asker).or_default();
                let reply = self.databases.answer(&page, reader, wish);
                self.tell(ToPage::Database { asker, reply });
            }
            FromPage::LeaveDatabases(asker) => {
                if let Some(reader) = self.readers.get_mut(&asker) {
                    reader.leave();
                }
                self.said.push(FromPage::LeaveDatabases(asker));
            }
            FromPage::Gone(asker) => {
                self.readers.remove(&asker);
                self.said.push(FromPage::Gone(asker));
            }
            FromPage::Ask {
                question,
                suggestion,
            } => {
                let reply = suggestion.map(|text| format!("{question}{text}"));
                self.tell(ToPage::Reply(reply));
            }
            // It may not have known everything when it sent this.
            FromPage::Settled(_) => {
                let handled = self.view.as_ref().map(|view| view.handled);
                self.is_settled = handled == Some(self.told);
            }
            FromPage::Report(message) => self.log.push(message),
            other => self.said.push(other),
        }
    }

    /// Waits until the page has stopped changing.
    fn settle(&mut self) {
        self.is_settled = false;
        let start = Instant::now();
        while !self.is_settled {
            assert!(start.elapsed() < Duration::from_secs(60), "never settles");
            self.next();
        }
    }

    /// Waits until the page has done everything that it was told, by telling it to do something
    /// to an element that does not exist.
    fn catch_up(&mut self) {
        self.tell(ToPage::Leave(NodeId::from_u64(u64::MAX)));
        self.settle();
    }

    fn view(&self) -> &View {
        self.view.as_ref().unwrap()
    }

    fn text(&self) -> String {
        self.view().painting.grid.to_text()
    }

    /// The element that a click on the given text goes to.
    fn find(&self, text: &str) -> NodeId {
        let painting = &self.view().painting;
        let grid = &painting.grid;
        let all = self.text();
        let row = all.lines().position(|line| line.contains(text));
        let row = row.unwrap_or_else(|| panic!("no {text:?} in {all}"));
        let line = all.lines().nth(row).unwrap();
        let col = line[..line.find(text).unwrap()].chars().count();
        let mut spots = grid.actions_in(row..row + 1);
        spots.retain(|spot| spot.col <= col);
        let action = spots.pop().map(|spot| &painting.actions[spot.id as usize]);
        match action {
            Some(Action::Click { node, .. } | Action::Use(node)) => *node,
            other => panic!("{text:?} does {other:?} in {all}"),
        }
    }

    fn click(&mut self, text: &str) {
        let node = self.find(text);
        self.tell(ToPage::Click(node));
        self.settle();
    }

    fn type_text(&mut self, field: usize, text: &str) {
        let field = &self.view().painting.fields[field];
        let (id, mut value) = (field.id, field.text.clone());
        for key in text.chars() {
            let before = value.clone();
            let key = if key == '\n' {
                "Enter".to_owned()
            } else {
                value.push(key);
                key.to_string()
            };
            self.tell(ToPage::Type(Typed {
                field: id,
                key,
                before,
                text: value.clone(),
            }));
        }
        self.settle();
    }
}

/// A page when it is first shown.
fn first_view(html: &str) -> Running {
    let mut page = Running::begin(html, &[], Databases::default(), false);
    while page.view.is_none() {
        page.next();
    }
    page
}

#[test]
fn people_can_read_before_scripts_run() {
    let text = "The margay is a small wild cat that lives in the forests of Central America. ";
    let text = format!("<p>{}</p>", text.repeat(4));
    let script =
        "<script>console.log('runs'); document.querySelector('p').append('It climbs.')</script>";
    let mut page = first_view(&format!("{text}{script}"));
    assert!(page.log.is_empty() && !page.text().contains("climbs"));
    page.settle();
    assert!(page.text().contains("climbs"));
    // There is nothing to read yet.
    for html in [
        format!("<style>p {{ opacity: 0 }}</style>{text}{script}"),
        format!("<p hidden>Loading</p><template>{text}</template>{script}"),
        format!("<p>Loading</p><noscript>{text}</noscript>{script}"),
    ] {
        let page = first_view(&html);
        assert_eq!(page.log, ["log: runs"], "{html}");
    }
}

#[test]
fn pictures_come_after_the_text() {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='160' height='64'>\
               <rect width='160' height='64' fill='#f00'/></svg>";
    let files = [("https://a.test/red.svg", "image/svg+xml", svg)];
    let text = "The margay is a small wild cat that lives in the forests of Central America. ";
    let html = |text: &str| {
        format!(
            "<img src=/red.svg onload=\"console.log('loaded', this.naturalWidth)\"><p>{text}</p>\
             <script>console.log('runs')</script>"
        )
    };
    let has_red = |page: &Running| {
        let grid = &page.view().painting.grid;
        (0..grid.height()).any(|row| (0..60).any(|col| grid.colors(col, row)[1] == [255, 0, 0]))
    };
    // There is no reason to wait if there is nothing to read.
    for text in [text.repeat(4), "Short".into()] {
        let mut page = Running::begin(&html(&text), &files, Databases::default(), false);
        while page.view.is_none() {
            page.next();
        }
        let is_early = page.log.is_empty();
        assert_eq!(is_early, text != "Short");
        assert!(!is_early || !has_red(&page));
        page.settle();
        assert!(has_red(&page));
        assert_eq!(page.log, ["log: runs", "log: loaded 160"]);
    }
}

#[test]
fn pages_say_what_they_wait_for() {
    let mut page = Running::with_files(
        "<p id=clock class=same>0</p><button onclick='go()'>go</button><script>
            const go = () => {
                fetch('/held.json');
                setInterval(() => { clock.className = 'same'; clock.textContent++ }, 50);
            };
        </script>",
        &[],
    );
    let button = page.find("go");
    page.tell(ToPage::Click(button));
    while !page.text().contains('9') {
        page.next();
    }
    page.tell(ToPage::Explain);
    let waits = loop {
        let waits = page.said.iter().find_map(|said| match said {
            FromPage::Waits(waits) => Some(waits.clone()),
            _ => None,
        });
        match waits {
            Some(waits) => break waits,
            None => page.next(),
        }
    };
    assert_eq!(waits[0], "https://a.test/held.json");
    let change = "the text of <p>#clock changed, ";
    assert!(waits[1].starts_with(change), "{waits:?}");
    // The class is what it was before.
    assert!(
        waits[2].starts_with("a timer that goes off in "),
        "{waits:?}"
    );
}

#[test]
fn changes_that_never_stop_do_not_keep_a_page_busy() {
    let mut page = Running::start(
        "<p id=bar>|</p><p id=out>start</p><button onclick='go()'>go</button><script>
            const step = () => bar.textContent = bar.textContent.length < 40 ? bar.textContent + '|' : '|';
            setInterval(step, 30);
            const go = () => setTimeout(() => out.textContent = 'clicked', 900);
        </script>",
    );
    assert!(page.text().contains("start"));
    // What the user does still has an effect, and there is time for that.
    page.click("go");
    assert!(page.text().contains("clicked"));
}

/// Runs scripts that log something, and gives what they logged.
fn logged(html: &str) -> Vec<String> {
    let running = Running::start(html);
    let log = running.log.iter();
    log.map(|line| line.strip_prefix("log: ").unwrap_or(line).to_owned())
        .collect()
}

/// Runs a script, and gives what it logged.
fn js(code: &str) -> String {
    logged(&format!(
        "<body><p id=p class='a b'>Hi <b>you</b></p><script>{code}</script>"
    ))
    .join("\n")
}

#[test]
fn a_script_changes_the_page() {
    let page = Running::start(
        "<p id=p>Before</p><noscript>No scripts</noscript>
        <script>document.getElementById('p').textContent = 'After'; document.title = 'New'</script>",
    );
    assert_eq!(page.log, [""; 0]);
    assert_eq!(page.text().trim(), "After");
    assert_eq!(page.view().title, "New");
}

#[test]
fn old_lists_claim_that_they_are_not_there() {
    let out = js(r#"
        const { all } = document;
        console.log(typeof all, all ? 'yes' : 'no', all == null, all === undefined, undefined !== document.all, 'all' in document);
        console.log(all === document.all, all.length > 3, all[0].tagName, all.p === p, all.namedItem('p') === p, all.nobody);
        const before = all.length; document.body.append(document.createElement('i'));
        console.log(all.length - before, all ?? 'nothing', all instanceof HTMLAllCollection);
        // What YouTube does with everything that it puts into its page.
        const clean = (value) => (!value && value !== document.all ? value : 'not safe');
        console.log(clean(undefined), clean(null), clean(false), clean(''), clean(all));
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "undefined no true false true true",
            "true true HTML true true undefined",
            "1 [object HTMLAllCollection] true",
            "undefined null false  not safe",
        ]
    );
}

#[test]
fn elements_can_be_found_and_changed() {
    let out = js(r#"
        const p = document.querySelector('#p');
        console.log(p === document.getElementById('p'), p instanceof HTMLParagraphElement, p.tagName, p.className);
        console.log(p.classList.contains('b'), p.classList.toggle('c'), p.className, [...p.classList].join());
        const el = document.createElement('div');
        el.innerHTML = '<i>1</i><i>2</i>';
        const live = el.getElementsByTagName('i'), fixed = el.querySelectorAll('i');
        el.append('text', document.createElement('i'));
        console.log(live.length, fixed.length, el.childNodes.length, el.children[2] === live[2], el.outerHTML);
        el.firstChild.before(p);
        console.log(p.parentNode === el, document.getElementById('p'), p.closest('div') === el, p.matches('.a > b, .a'));
        document.body.append(el);
        console.log(p.isConnected, p.innerText, p.nextSibling.textContent, el.contains(p), p.compareDocumentPosition(el));
        p.dataset.fooBar = 1; p.hidden = true; p.title = 'T';
        console.log(p.getAttribute('data-foo-bar'), p.dataset.fooBar, Object.keys(p.dataset), p.attributes.length, p.hasAttribute('hidden'));
        const copy = p.cloneNode(true); copy.removeAttribute('hidden');
        console.log(copy.isEqualNode(p), copy.textContent, 'fooBar' in copy.dataset, copy.id);
        try { p.appendChild(el) } catch (e) { console.log(e.name) }
        try { p.querySelector('::') } catch (e) { console.log(e.name) }
        const t = document.createElement('template'); t.innerHTML = '<tr><td>x</td></tr>';
        console.log(t.innerHTML, t.childNodes.length, t.content.firstChild.tagName, t.content.nodeType);
        const f = document.createDocumentFragment(); f.append('a', 'b'); el.replaceChildren(f);
        console.log(el.innerHTML, f.childNodes.length, el.firstChild.nodeName);
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "true true P a b",
            "true true a b c a,b,c",
            "3 2 4 true <div><i>1</i><i>2</i>text<i></i></div>",
            "true null true true",
            "true Hi you 1 true 10",
            r#"1 1 ["fooBar"] 5 true"#,
            "false Hi you true p",
            "HierarchyRequestError",
            "SyntaxError",
            "<tr><td>x</td></tr> 0 TR 11",
            "ab 0 #text",
        ]
    );
}

#[test]
fn events_go_down_and_up_the_page() {
    let out = js(r#"
        const [body, p, b] = [document.body, document.getElementById('p'), document.querySelector('b')];
        const say = (name) => (e) => console.log(name, e.eventPhase, e.target === b, e.currentTarget !== e.target);
        window.addEventListener('x', say('window'));
        body.addEventListener('x', say('body down'), true);
        p.addEventListener('x', say('p'), { once: true });
        b.onx = 1;
        b.addEventListener('x', (e) => { e.preventDefault(); console.log('b', e.cancelable, e.detail) });
        console.log(b.dispatchEvent(new CustomEvent('x', { bubbles: true, cancelable: true, detail: 5 })));
        p.addEventListener('x', (e) => e.stopPropagation());
        b.dispatchEvent(new CustomEvent("x", { bubbles: true }));
        p.setAttribute('onclick', 'console.log(this.id, event.type); return false');
        p.addEventListener('click', { handleEvent(e) { console.log(this !== p, e instanceof PointerEvent, e.isTrusted) } });
        b.click();
        p.onclick = () => console.log('replaced');
        b.click();
        window.onerror = (message, a, b, c, error) => { console.log(message, error.name); return true };
        b.addEventListener('y', () => { throw new RangeError('oh') });
        b.addEventListener('y', () => console.log('still here'));
        b.dispatchEvent(new Event('y'));
        const stop = new AbortController();
        b.addEventListener('z', () => console.log('no'), { signal: stop.signal }); stop.abort();
        b.dispatchEvent(new Event('z'));
    "#);
    assert_eq!(
        out.lines()
            .filter(|line| !line.starts_with("y listener"))
            .collect::<Vec<_>>(),
        [
            "body down 1 true true",
            "b true 5",
            "p 3 true true",
            "window 3 true true",
            "false",
            "body down 1 true true",
            "b false null",
            "true true false",
            "p click",
            "true true false",
            "replaced",
            "Uncaught RangeError: oh RangeError",
            "still here",
        ]
    );
}

#[test]
fn things_happen_in_the_order_that_browsers_have() {
    let out = logged(
        "<script>
            console.log('first', document.readyState);
            setTimeout(() => console.log('timer'));
            Promise.resolve().then(() => console.log('promise'));
            new MutationObserver((all) => console.log('changes', all.length, all[0].type, all[0].addedNodes.length))
                .observe(document.documentElement, { childList: true, subtree: true });
            document.body.append('x'); document.body.append('y');
            document.addEventListener('DOMContentLoaded', () => console.log('read', document.readyState));
            window.onload = () => console.log('loaded', document.readyState);
            console.log('end');
        </script>
        <script defer>console.log('second')</script>
        <script type=module>console.log('module', this, import.meta.url)</script>
        <script>console.log('third', document.currentScript.nodeName)</script>",
    );
    let place = |line: &str| {
        let found = out.iter().position(|other| other.starts_with(line));
        found.unwrap_or_else(|| panic!("no {line:?} in {out:#?}"))
    };
    let order = [
        "first loading",
        "end",
        "promise",
        "changes 2 childList 1",
        "second",
        "third SCRIPT",
        "module undefined https://a.test/dir/page?q=1",
        "read interactive",
        "loaded complete",
    ];
    let places = order.map(place);
    assert!(places.is_sorted(), "{out:#?}");
    assert!(place("timer") < place("loaded"));
}

#[test]
fn files_and_modules_are_loaded() {
    let page = Running::with_files(
        r#"<script type=importmap>{"imports": {"lib": "/lib.js", "pkg/": "/pkg/"}}</script>
        <script src=late.js async></script>
        <script src=missing.js onerror="console.log('failed')"></script>
        <script src=one.js onload="console.log('one is here')"></script>
        <script type=module src=main.mjs></script>
        <link rel=stylesheet href=style.css><p id=p>Hello"#,
        &[
            ("https://a.test/dir/one.js", "text/javascript", "var one = 1; let two = 2; console.log('one')"),
            ("https://a.test/dir/late.js", "text/javascript", "console.log('late')"),
            (
                "https://a.test/dir/main.mjs",
                "text/javascript",
                "import lib, { name } from 'lib'; import * as deep from 'pkg/deep.js';
                console.log(lib(), name, deep.default, one + two);
                import('./more.mjs').then((more) => console.log(more.url, getComputedStyle(document.getElementById('p')).display));
                import('./none.mjs').catch((error) => console.log('none', error instanceof Error));",
            ),
            ("https://a.test/lib.js", "text/javascript", "export default () => 'lib'; export const name = 'N';"),
            ("https://a.test/pkg/deep.js", "text/javascript", "import { name } from 'lib'; export default name + '!';"),
            ("https://a.test/dir/more.mjs", "text/javascript", "export const { url } = import.meta;"),
            ("https://a.test/dir/style.css", "text/css", "p { display: flex }"),
        ],
    );
    let mut log = page.log.clone();
    log.retain(|line| line.starts_with("log: "));
    log.sort();
    assert_eq!(
        log,
        [
            "log: failed",
            "log: late",
            "log: lib N N! 3",
            "log: none true",
            "log: one",
            "log: one is here",
            "log: https://a.test/dir/more.mjs flex",
        ]
        .map(String::from)
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
    );
}

#[test]
fn modules_can_ask_where_others_are() {
    let page = Running::with_files(
        r#"<script type=importmap>{"imports": {"lib": "/lib.js", "pkg/": "/pkg/"}}</script>
        <script type=module>
            const { resolve } = import.meta;
            console.log(resolve('lib'), resolve('./a.js'), resolve(new URL('b.js', 'https://b.test')));
            try { resolve('unknown'); } catch (error) { console.log(error instanceof TypeError); }
        </script>
        <script type=module src=deep/main.mjs></script>"#,
        &[(
            "https://a.test/dir/deep/main.mjs",
            "text/javascript",
            "console.log(import.meta.resolve('../c.js'), import.meta.resolve('pkg/d.js'))",
        )],
    );
    assert_eq!(
        page.log,
        [
            "log: https://a.test/lib.js https://a.test/dir/a.js https://b.test/b.js",
            "log: true",
            "log: https://a.test/dir/c.js https://a.test/pkg/d.js",
        ]
    );
}

#[test]
fn modules_run_whatever_arrives_first() {
    let mut page = Running::start(
        "<button id=b>Go</button><script>b.onclick = () => {
            const script = Object.assign(document.createElement('script'), { type: 'module', src: '/held/a.js' });
            script.onload = () => console.log('loaded');
            document.body.append(script);
            // Nothing else runs until this has arrived.
            setTimeout(() => import('/held/b.js').then(() => console.log('imported')), 20);
        };</script>",
    );
    let button = page.find("Go");
    page.tell(ToPage::Click(button));
    let mut held = Vec::new();
    while held.len() < 2 {
        page.next();
        held = page.said.iter().filter_map(id_of).collect();
    }
    for (id, name) in held {
        page.tell(ToPage::Answer {
            id,
            result: Ok(Answer {
                status: 200,
                url: format!("https://a.test/held/{name}.js"),
                headers: vec![("content-type".into(), "text/javascript".into())],
                body: format!("console.log('{name}')").into(),
                is_whole: true,
            }),
        });
    }
    page.settle();
    page.log.sort();
    assert_eq!(
        page.log,
        ["log: a", "log: b", "log: imported", "log: loaded"]
    );
}

#[test]
fn modules_can_be_elsewhere() {
    let mut page = Running::start(
        "<button id=b>Go</button><script>b.onclick = () => {
            const code = `import { name, place } from '/held/start.js'; console.log(name, place)`;
            document.body.append(Object.assign(document.createElement('script'), { type: 'module', textContent: code }));
        };</script>",
    );
    let button = page.find("Go");
    page.tell(ToPage::Click(button));
    // The modules beside this one are where it really is.
    let start =
        "import { name } from './next.js'; const place = import.meta.url; export { name, place };";
    for (wanted, place, code) in [
        ("start", "new/place", start),
        ("new/next", "new/next", "export const name = 'found';"),
    ] {
        let held = loop {
            let held = page.said.iter().filter_map(id_of);
            if let Some((id, _)) = held.into_iter().find(|(_, name)| name == wanted) {
                break id;
            }
            page.next();
        };
        page.tell(ToPage::Answer {
            id: held,
            result: Ok(Answer {
                status: 200,
                url: format!("https://a.test/held/{place}.js"),
                headers: vec![("content-type".into(), "text/javascript".into())],
                body: code.into(),
                is_whole: true,
            }),
        });
    }
    page.settle();
    assert_eq!(page.log, ["log: found https://a.test/held/new/place.js"]);
}

#[test]
fn modules_inside_addresses_can_import_others() {
    let html = "<script type=module>
        import { name } from 'data:text/javascript,export%20{%20name%20}%20from%20%22https://a.test/b.js%22';
        console.log(name);
    </script>";
    let page = Running::with_files(
        html,
        &[(
            "https://a.test/b.js",
            "text/javascript",
            "export const name = 'b'",
        )],
    );
    assert_eq!(page.log, ["log: b"]);
}

/// The number of a request for a module that the test answers itself, and its name.
fn id_of(said: &FromPage) -> Option<(u32, String)> {
    let FromPage::Fetch(fetch) = said else {
        return None;
    };
    let name = fetch.url.strip_prefix("https://a.test/held/")?;
    Some((fetch.id, name.trim_end_matches(".js").to_owned()))
}

#[test]
fn components_live_and_change() {
    let out = js(r#"
        class My extends HTMLElement {
            static observedAttributes = ['color'];
            #n = 1;
            constructor() { super(); this.made = true; }
            connectedCallback() { console.log('in', this.id, this.#n, this.innerHTML); }
            disconnectedCallback() { console.log('out', this.id); }
            attributeChangedCallback(name, before, now) { console.log(name, before, now); }
        }
        document.body.insertAdjacentHTML('beforeend', '<my-el id=one color=red>x</my-el>');
        const one = document.getElementById('one');
        console.log(one.made, one instanceof My);
        customElements.whenDefined('my-el').then((made) => console.log(made === My));
        customElements.define('my-el', My);
        console.log(one.made, one instanceof My, one === document.querySelector('my-el'));
        const two = document.createElement('my-el'); two.id = 'two'; two.setAttribute('color', 'blue');
        document.body.append(two); one.remove(); new My().id;
        class Shady extends HTMLElement {
            constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = '<style>:host { color: red } b { display: none }</style><p>Shade <b>hidden</b></p>'; }
        }
        customElements.define('shady-el', Shady);
        const shady = document.createElement('shady-el'); document.body.append(shady);
        const inner = shady.shadowRoot.querySelector('p');
        console.log(shady.innerHTML === '', shady.childNodes.length, inner.parentNode === shady.shadowRoot, shady.shadowRoot.host === shady, inner.getRootNode() === shady.shadowRoot);
        console.log(getComputedStyle(inner.firstElementChild).display, getComputedStyle(document.querySelector('b')).display, getComputedStyle(shady).color);
        shady.addEventListener('q', (e) => console.log('host heard', e.composedPath().length)); inner.dispatchEvent(new Event('q', { bubbles: true, composed: true }));
        shady.textContent = 'light'; console.log(shady.shadowRoot.contains(inner), shady.outerHTML);
        document.body.append(document.querySelector('ocelot-shadow') ?? 'none');
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "undefined false",
            "color null red",
            "in one 1 x",
            "true true true",
            "color null blue",
            "in two 1 ",
            "out one",
            "true 0 true true true",
            "none inline rgb(255, 0, 0)",
            "host heard 7",
            "true <shady-el>light</shady-el>",
            "true",
        ]
    );
}

#[test]
fn forms_can_be_used_by_scripts_and_people() {
    let html = r#"
        <form id=f action=/send><input name=a value=1><input type=checkbox name=c><label>Pick <input type=radio name=r value=x></label>
        <select name=s><option>One<option value=2>Two</select><textarea name=t>long</textarea>
        <button name=go value=yes>Send</button></form>
        <script>
            const f = document.getElementById('f'), a = f.elements.a;
            console.log(f.elements.length, a.value, f.a === a, a.form === f, f.s.value, f.t.value, f.c.checked);
            f.s.value = '2'; f.c.checked = true; a.value = 'new';
            console.log(new URLSearchParams(new FormData(f)).toString(), a.getAttribute('value'), f.s.selectedIndex, f.s.selectedOptions[0].text);
            for (const type of ['keydown', 'input', 'change', 'focus', 'blur']) a.addEventListener(type, (e) => console.log(type, e.key ?? '', a.value, e.isTrusted));
            f.addEventListener('change', (e) => console.log('form change', e.target.name));
            f.addEventListener('submit', (e) => { console.log('submit', e.submitter?.name, a.value); if (a.value !== 'go!') e.preventDefault(); });
        </script>"#;
    let mut page = Running::start(html);
    page.type_text(0, "x");
    page.click("Pick");
    page.click("Send");
    assert_eq!(
        page.log,
        [
            "log: 6 1 true true One long false",
            "log: a=new&c=on&s=2&t=long 1 1 Two",
            "log: focus  new true",
            "log: keydown x new true",
            "log: input  newx true",
            "log: change  newx true",
            "log: form change a",
            "log: blur  newx true",
            "log: form change r",
            "log: submit go newx",
        ]
    );
    page.log.clear();
    page.said.clear();
    page.type_text(0, "\n");
    assert_eq!(
        page.log[1..],
        ["log: keydown Enter newx true", "log: submit go newx"]
    );
    assert!(page.said.is_empty());
    let mut page = Running::start(&html.replace("'go!'", "'1y'").replace("'new'", "'1'"));
    page.type_text(0, "y\n");
    let Some(FromPage::Open(open)) = page.said.last() else {
        panic!("{:?}", page.log);
    };
    assert_eq!(open.url, "https://a.test/send?a=1y&c=on&s=2&t=long&go=yes");
    assert_eq!((open.form.is_none(), open.is_replacement), (true, false));
}

/// What the page wants the user to choose.
fn wishes(page: &mut Running) -> Vec<FileWish> {
    let said = std::mem::take(&mut page.said).into_iter();
    let wishes = said.filter_map(|message| match message {
        FromPage::Pick(wish) => Some(wish),
        _ => None,
    });
    wishes.collect()
}

fn upload(name: &str, content: &[u8]) -> Upload {
    Upload {
        name: name.into(),
        kind: crate::files::kind_of(name).into(),
        modified: 1_700_000_000_000,
        content: content.into(),
    }
}

#[test]
fn scripts_get_the_files_that_people_choose() {
    let html = r#"
        <form id=f action=/send method=post enctype=multipart/form-data><input type=file id=i name=up multiple accept="image/*">|</form>
        <button id=b>Open</button> <button id=c>Copy</button> <button id=r>Reset</button> <button id=e>Empty</button> <button id=s>Send</button>
        <script>
            const show = (what) => console.log(what, i.files.length, i.value, [...i.files].map((file) => file.name).join());
            show('none');
            for (const type of ['input', 'change', 'click']) i.addEventListener(type, (e) => console.log(type, i.files.length, e.isTrusted));
            i.onchange = async () => {
                const [file] = i.files;
                console.log(file instanceof File, file === i.files[0], i.files.item(1), file.type, file.size, file.lastModified, new Uint8Array(await file.arrayBuffer()).join());
                const reader = new FileReader();
                reader.onload = () => console.log(reader.result);
                reader.readAsDataURL(file);
                console.log(await (await fetch('/echo', { method: 'POST', body: new FormData(f) })).text());
            };
            b.onclick = () => {
                const own = document.createElement('input');
                own.type = 'file';
                own.onchange = async () => console.log('own', await own.files[0].text(), own.isConnected);
                own.click();
            };
            c.onclick = () => {
                const data = new DataTransfer();
                data.items.add(new File(['made'], 'made.txt'));
                i.files = data.files;
                show('copied');
            };
            r.onclick = () => { f.reset(); show('reset'); };
            e.onclick = () => { try { i.value = 'x'; } catch {} show('kept'); i.value = ''; show('empty'); };
            s.onclick = () => f.submit();
        </script>"#;
    let mut page = Running::start(html);
    assert_eq!(page.log, ["log: none 0  "]);
    page.log.clear();
    page.click("No file chosen");
    let [wish] = &wishes(&mut page)[..] else {
        panic!("the page did not ask")
    };
    assert_eq!((wish.several, &*wish.accept), (true, "image/*"));
    page.tell(ToPage::Attach {
        field: wish.field,
        files: vec![upload("a.png", b"\x89\xff\0")],
    });
    page.settle();
    assert!(page.text().contains("a.png "), "{}", page.text());
    // The reader can be done before or after the server.
    let sent = page.log.iter().position(|line| line.contains("filename="));
    let sent = page.log.remove(sent.unwrap());
    assert!(sent.contains("name=\"up\"; filename=\"a.png\"\r\nContent-Type: image/png\r\n\r\n\u{fffd}\u{fffd}\0\r\n"), "{sent}");
    page.log.sort();
    assert_eq!(
        page.log,
        [
            "log: change 1 true",
            "log: click 0 true",
            "log: data:image/png;base64,if8A",
            "log: input 1 true",
            "log: true true null image/png 3 1700000000000 137,255,0",
        ]
    );
    page.log.clear();
    page.click("Send");
    let Some(FromPage::Open(open)) = page.said.last() else {
        panic!("{:?}", page.log)
    };
    let form = open.form.as_ref().unwrap();
    assert!(form.1.windows(3).any(|part| part == b"\x89\xff\0"));
    wishes(&mut page);

    // The field does not have to be on the page, or to be kept by the script.
    page.click("Open");
    let [wish] = &wishes(&mut page)[..] else {
        panic!("the page did not ask")
    };
    assert!(!wish.several);
    let files = vec![upload("b.txt", b"hello")];
    page.tell(ToPage::Attach {
        field: wish.field,
        files,
    });
    page.settle();
    for button in ["Empty", "Copy", "Reset"] {
        page.click(button);
    }
    assert_eq!(
        page.log,
        [
            "log: own hello false",
            r"log: kept 1 C:\fakepath\a.png a.png",
            "log: empty 0  ",
            r"log: copied 1 C:\fakepath\made.txt made.txt",
            "log: reset 0  ",
        ]
    );
    assert!(page.text().contains("No file chosen"));
}

#[test]
fn pages_can_change_what_is_typed() {
    let html = r#"<input id=a value=milk><input id=b><input id=c><script>
        const a = document.getElementById('a'), b = document.getElementById('b');
        a.addEventListener('keydown', (e) => { if (e.key === 'Enter') { console.log(a.value); a.value = ''; } });
        document.getElementById('c').addEventListener('blur', (e) => e.target.focus());
        b.addEventListener('input', () => { b.value = b.value.toUpperCase(); });
        b.addEventListener('keydown', (e) => { if (e.key === '-') e.preventDefault(); });
    </script>"#;
    let mut page = Running::start(html);
    let field = |page: &Running, index: usize| page.view().painting.fields[index].text.clone();
    page.type_text(0, "\n");
    assert_eq!(
        (field(&page, 0).as_str(), &page.log[..]),
        ("", &["log: milk".to_owned()][..])
    );
    // The user typed all of this before seeing that the field was emptied.
    page.type_text(0, "tea\ncake\npie");
    assert_eq!(field(&page, 0), "pie");
    assert_eq!(page.log[1..], ["log: tea", "log: cake"]);
    page.type_text(1, "a-b");
    assert_eq!(field(&page, 1), "AB");
    let id = page.view().painting.fields[1].id;
    for (before, text) in [("AB", "A"), ("A", ""), ("", "x")] {
        page.tell(ToPage::Type(Typed {
            field: id,
            key: String::new(),
            before: before.into(),
            text: text.into(),
        }));
    }
    page.settle();
    assert_eq!(field(&page, 1), "X");
    // A page cannot keep the user from leaving a field.
    let id = page.view().painting.fields[2].id;
    page.type_text(2, "s");
    assert_eq!(page.view().focus, Focus::Field(id));
    page.tell(ToPage::Leave(id));
    page.settle();
    assert_eq!(page.view().focus, Focus::Nothing);
}

#[test]
fn servers_can_be_asked_for_data() {
    let page = Running::with_files(
        r#"<script>
        (async () => {
            const answer = await fetch('data.json');
            console.log(answer.ok, answer.status, answer.url, answer.headers.get('Content-Type'), (await answer.json()).n);
            const echo = await fetch('/echo', { method: 'post', body: new URLSearchParams({ q: 'a b' }), headers: { 'X-One': 1 } });
            console.log(echo.status, echo.headers.get('x-test'), await echo.text());
            const form = new FormData(); form.append('f', new File(['data'], 'n.txt', { type: 'text/plain' }));
            const sent = await (await fetch('/echo', { method: 'POST', body: form })).text();
            console.log(/multipart\/form-data; boundary=/.test(sent), sent.includes('filename="n.txt"\r\nContent-Type: text/plain\r\n\r\ndata\r\n'));
            await fetch('/none').catch((error) => console.log(error.name));
            const stop = new AbortController(); setTimeout(() => stop.abort());
            await fetch('/echo', { signal: AbortSignal.abort() }).catch((error) => console.log(error.name));
            const xhr = new XMLHttpRequest(); const states = [];
            xhr.onreadystatechange = () => states.push(xhr.readyState);
            xhr.onload = () => console.log(states.join(), xhr.status, xhr.response.n, xhr.getResponseHeader('content-type'));
            xhr.open('GET', 'data.json'); xhr.responseType = 'json'; xhr.send();
            const now = new XMLHttpRequest(); now.open('GET', 'data.json', false); now.send(); console.log(now.responseText);
            const reader = (await fetch('data.json')).body.getReader();
            console.log(new TextDecoder().decode((await reader.read()).value), (await reader.read()).done);
            console.log(await (await fetch('data:text/plain;base64,aGk=')).text(), await (await fetch(URL.createObjectURL(new Blob(['blob'])))).text());
            const piped = new Blob(['ab']).stream().pipeThrough(new TextDecoderStream()).pipeThrough(new TransformStream({ transform(text, out) { out.enqueue(text.toUpperCase()) } }));
            for await (const part of piped) console.log(part);
            navigator.sendBeacon('/beacon', 'bye');
        })();
        </script>"#,
        &[(
            "https://a.test/dir/data.json",
            "application/json",
            r#"{"n": 7}"#,
        )],
    );
    assert_eq!(
        page.log,
        [
            "log: true 200 https://a.test/dir/data.json application/json 7",
            r#"log: 201 1 POST [("content-type", "application/x-www-form-urlencoded;charset=UTF-8"), ("x-one", "1")] q=a+b"#,
            "log: true true",
            "log: TypeError",
            "log: AbortError",
            r#"log: {"n": 7}"#,
            "log: 1,2,3,4 200 7 application/json",
            r#"log: {"n": 7} true"#,
            "log: hi blob",
            "log: AB",
        ]
    );
    let last = page
        .said
        .iter()
        .rfind(|said| matches!(said, FromPage::Fetch(_)));
    let Some(FromPage::Fetch(beacon)) = last else {
        panic!()
    };
    assert_eq!(
        (beacon.url.as_str(), &beacon.body[..]),
        ("https://a.test/beacon", &b"bye"[..])
    );
}

#[test]
fn scripts_can_watch_what_they_send() {
    let send = |listen: &str, url: &str, body: &str| {
        js(&format!(
            "const xhr = new XMLHttpRequest(), seen = [];
            const watch = (target, name) => {{ for (const type of ['loadstart', 'progress', 'load', 'error', 'abort', 'loadend'])
                target.addEventListener(type, (e) => {{ seen.push(`${{name}} ${{type}} ${{e.loaded}}/${{e.total}}`); if (name === 'page' && type === 'loadend') console.log(seen.join(', ')); }}); }};
            watch(xhr, 'page'); {listen}
            xhr.open('POST', '{url}'); xhr.send({body});"
        ))
    };
    let both = "watch(xhr.upload, 'sent');";
    // What comes after this is about the answer.
    let first = |all: String| all.split(", page progress").next().unwrap().to_owned();
    let start = "page loadstart 0/0, sent loadstart 0/8, sent progress 4/8";
    assert_eq!(
        first(send(both, "/echo", "'12345678'")),
        format!("{start}, sent progress 8/8, sent load 8/8, sent loadend 8/8")
    );
    assert_eq!(
        send(both, "/none", "'12345678'"),
        format!("{start}, sent error 0/0, sent loadend 0/0, page error 0/0, page loadend 0/0")
    );
    let stop = format!("{both} xhr.upload.onprogress = () => xhr.abort();");
    assert_eq!(
        send(&stop, "/echo", "'12345678'"),
        format!("{start}, sent abort 0/0, sent loadend 0/0, page abort 0/0, page loadend 0/0")
    );
    assert_eq!(first(send(both, "/echo", "")), "page loadstart 0/0");
    // Without listeners, other sites do not have to agree to anything.
    assert_eq!(first(send("", "/echo", "'12345678'")), "page loadstart 0/0");
    let page = Running::start(
        "<script>for (const listen of [true, false]) { const xhr = new XMLHttpRequest();
        if (listen) xhr.upload.onload = () => {}; xhr.open('POST', '/echo'); xhr.send('x'); }</script>",
    );
    let watched = page.said.iter().filter_map(|message| match message {
        FromPage::Fetch(fetch) => Some(fetch.is_watched),
        _ => None,
    });
    assert_eq!(watched.collect::<Vec<_>>(), [true, false]);
}

#[test]
fn the_address_can_change_without_loading() {
    let mut page = Running::start(
        "<a href='#part'>Jump</a> <a href=/other>Away</a><p id=part>
        <script>
            console.log(location.href, location.pathname, location.search, history.length, document.URL === location + '');
            history.pushState({ n: 1 }, '', '?two'); console.log(location.search, history.state.n);
            history.replaceState({ n: 2 }, '', 'three');
            onpopstate = (e) => console.log('pop', location.pathname, JSON.stringify(e.state));
            onhashchange = (e) => console.log('hash', e.oldURL, e.newURL);
            try { history.pushState(null, '', 'https://b.test/') } catch (e) { console.log(e.name) }
        </script>",
    );
    let entries = |page: &Running| {
        let said = page.said.iter().filter_map(|said| match said {
            FromPage::Entry {
                entry,
                url,
                is_replacement,
            } => Some((*entry, url.clone(), *is_replacement)),
            FromPage::Open(open) => Some((99, open.url.clone(), open.is_replacement)),
            _ => None,
        });
        said.collect::<Vec<_>>()
    };
    let entry = |entry, url: &str, is_replacement| (entry, url.to_owned(), is_replacement);
    assert_eq!(
        entries(&page),
        [
            entry(1, "https://a.test/dir/page?two", false),
            entry(1, "https://a.test/dir/three", true)
        ]
    );
    page.said.clear();
    page.click("Jump");
    page.click("Away");
    assert_eq!(
        entries(&page),
        [
            entry(2, "https://a.test/dir/three#part", false),
            entry(99, "https://a.test/other", false)
        ]
    );
    page.tell(ToPage::Visit {
        entry: 1,
        url: "https://a.test/dir/three".into(),
    });
    page.tell(ToPage::Visit {
        entry: 0,
        url: URL.into(),
    });
    page.catch_up();
    assert_eq!(
        page.log,
        [
            "log: https://a.test/dir/page?q=1 /dir/page ?q=1 1 true",
            "log: ?two 1",
            "log: SecurityError",
            "log: pop /dir/three null",
            "log: hash https://a.test/dir/three https://a.test/dir/three#part",
            r#"log: pop /dir/three {"n":2}"#,
            "log: hash https://a.test/dir/three#part https://a.test/dir/three",
            "log: pop /dir/page null",
        ]
    );
}

#[test]
fn scripts_follow_the_base_of_the_page() {
    let files = [
        (
            "https://a.test/app/lib.js",
            "text/javascript",
            "export const name = 'lib'; console.log(import.meta.url);",
        ),
        (
            "https://a.test/app/red.svg",
            "image/svg+xml",
            "<svg xmlns='http://www.w3.org/2000/svg' width='32' height='16'/>",
        ),
        (
            "https://a.test/app/style.css",
            "text/css",
            "p { color: red }",
        ),
    ];
    let mut page = Running::with_files(
        "<base href=/app/><link rel=stylesheet href=style.css>
        <p id=p>Text<img id=i src=red.svg onload='console.log(i.src, i.naturalWidth)'></p><a href=next>Next</a>
        <script type=module>
            import { name } from './lib.js';
            console.log(name, import.meta.url, getComputedStyle(p).color, document.baseURI);
        </script>
        <script>
            addEventListener('load', async () => {
                const base = document.querySelector('base'), link = document.querySelector('a');
                console.log((await import('./lib.js')).name, new Request('x').url);
                history.pushState(null, '', '/deep/page');
                console.log(document.baseURI);
                base.href = 'here/';
                console.log(link.href);
                base.remove();
                console.log(document.baseURI, link.href, document.createElement('form').action);
                const other = document.createElement('base'); other.href = 'https://b.test/x/';
                console.log(link.href);
                document.head.append(other);
                console.log(link.href);
            });
        </script>",
        &files,
    );
    let mut log: Vec<_> = page.log.iter().map(|line| &line[5..]).collect();
    // The picture may come before or after the module.
    let picture = "https://a.test/app/red.svg 32";
    let at = log.iter().position(|line| *line == picture);
    log.remove(at.unwrap_or_else(|| panic!("{log:?}")));
    assert_eq!(
        log,
        [
            "https://a.test/app/lib.js",
            "lib https://a.test/app/ rgb(255, 0, 0) https://a.test/app/",
            "lib https://a.test/app/x",
            "https://a.test/app/",
            "https://a.test/deep/here/next",
            "https://a.test/deep/page https://a.test/deep/next https://a.test/deep/page",
            "https://a.test/deep/next",
            "https://b.test/x/next",
        ]
    );
    let base = page.view().painting.base.as_deref();
    assert_eq!(base, Some("https://b.test/x/"));
    page.click("Next");
    let opened = page.said.iter().find_map(|said| match said {
        FromPage::Open(open) => Some(open.url.as_str()),
        _ => None,
    });
    assert_eq!(opened, Some("https://b.test/x/next"));
}

#[test]
fn pages_keep_up_with_what_others_store() {
    let mut page = Running::start(
        "<script>
            addEventListener('storage', (e) => {
                const area = e.storageArea === localStorage ? 'local' : e.storageArea === sessionStorage ? 'session' : '?';
                console.log(area, e.key, e.oldValue, e.newValue, e.url, JSON.stringify(localStorage));
            });
            onstorage = () => { document.title = 'heard'; };
            localStorage.mine = '1'; localStorage.mine = '2'; sessionStorage.mine = '3';
        </script><button onclick=\"localStorage.clear(); localStorage.late = '4'\">Clear</button>",
    );
    let store = |is_lasting, key: Option<&str>, value: Option<&str>, after| {
        let store = Store {
            is_lasting,
            key: key.map(str::to_owned),
            value: value.map(str::to_owned),
        };
        let url = "https://a.test/other".into();
        ToPage::Stored(Stored { store, url, after })
    };
    // These are older than what the page has done, except for one.
    page.tell(store(true, Some("mine"), Some("old"), 1));
    page.tell(store(false, Some("mine"), Some("old"), 2));
    page.tell(store(true, Some("kept"), Some("no"), 1));
    // This key is in both areas, and only one of its changes is newer.
    page.tell(store(true, Some("mine"), Some("new"), 2));
    page.tell(store(true, None, None, 1));
    // Nothing has changed here.
    page.tell(store(true, Some("mine"), Some("new"), 3));
    page.tell(store(true, Some("none"), None, 3));
    page.tell(store(false, Some("mine"), None, 3));
    page.catch_up();
    assert_eq!(page.view().title, "heard");
    let log = std::mem::take(&mut page.log);
    let there = "https://a.test/other";
    assert_eq!(
        log,
        [
            format!(r#"log: local kept yes no {there} {{"kept":"no","mine":"2"}}"#),
            format!(r#"log: local mine 2 new {there} {{"kept":"no","mine":"new"}}"#),
            format!("log: local null null null {there} {{}}"),
            format!(r#"log: local mine null new {there} {{"mine":"new"}}"#),
            format!(r#"log: session mine 3 null {there} {{"mine":"new"}}"#),
        ]
    );
    page.click("Clear");
    // The page has removed these since then, and stored something after that.
    page.tell(store(true, Some("mine"), Some("again"), 3));
    page.tell(store(true, None, None, 4));
    page.tell(store(true, Some("big"), Some(&"x".repeat(5 << 20)), 5));
    page.tell(store(true, None, None, 5));
    page.catch_up();
    let log: Vec<_> = page.log.iter().map(|line| line.len() > 1000).collect();
    assert_eq!(log, [true, false], "{:.200}", page.log.join(";"));
    assert!(page.log[1].ends_with("null null null https://a.test/other {}"));
}

#[test]
fn sites_only_have_so_much_room() {
    let page = Running::start(
        "<script>
            const large = 'x'.repeat(3 << 20);
            const put = (name, value) => { try { localStorage[name] = value; } catch (e) { console.log(name, e.name, localStorage[name]?.length); } };
            for (const [name, value] of [['b', 'short'], ['one', large], ['two', large], ['b', large], ['b', 'longer']]) put(name, value);
            console.log(localStorage.b, localStorage.length);
            localStorage.clear();
            put('one', large); put('one', `${large}x`); put('one', 'end'); put('two', large);
            console.log(localStorage.one, localStorage.length);
        </script>",
    );
    assert_eq!(
        page.log,
        [
            "log: two QuotaExceededError undefined",
            "log: b QuotaExceededError 5",
            "log: longer 3",
            "log: end 2",
        ]
    );
}

#[test]
fn things_can_be_stored() {
    let page = Running::start(
        "<script>
            console.log(localStorage.getItem('kept'), localStorage.kept, localStorage.length, sessionStorage.getItem('kept'));
            localStorage.setItem('a', 1); localStorage.b = 'x'; delete localStorage.kept;
            console.log(Object.keys(localStorage), 'a' in localStorage, localStorage.key(0));
            try { localStorage.big = 'x'.repeat(6 << 20) } catch (e) { console.log(e.name) }
            sessionStorage.clear(); sessionStorage.s = 'y';
            document.cookie = 'one=1'; console.log(document.cookie);
            console.log(confirm('Sure?'), prompt('Name?', 'Bo')); alert('Hi');
        </script>",
    );
    assert_eq!(
        page.log,
        [
            "log: yes yes 1 null",
            r#"log: ["a","b"] true a"#,
            "log: QuotaExceededError",
            "log: one=1",
            "log: false Name?Bo",
        ]
    );
    let stored = page.said.iter().filter_map(|said| match said {
        FromPage::Store(store) => Some((
            store.is_lasting,
            store.key.as_deref(),
            store.value.as_deref(),
        )),
        FromPage::Say(text) => Some((false, Some("say"), Some(text))),
        _ => None,
    });
    assert_eq!(
        stored.collect::<Vec<_>>(),
        [
            (true, Some("a"), Some("1")),
            (true, Some("b"), Some("x")),
            (true, Some("kept"), None),
            (false, Some("s"), Some("y")),
            (false, Some("say"), Some("Hi")),
        ]
    );
}

#[test]
fn styles_and_places_can_be_read_and_changed() {
    let out = js(r#"
        const p = document.getElementById('p');
        p.style.marginTop = '32px'; p.style.setProperty('--x', 'y'); p.style.color = 'nonsense';
        console.log(p.getAttribute('style'), p.style.marginTop, p.style.getPropertyValue('--x'), p.style.length, p.style.color === '');
        const seen = getComputedStyle(p);
        console.log(seen.marginTop, seen.getPropertyValue('margin-top'), seen.display, seen.color, 'grid' in p.style);
        p.style.cssText = 'display: none'; console.log(seen.display, p.offsetHeight, p.offsetParent, p.getClientRects().length);
        p.style.display = '';
        const { width, height } = p.getBoundingClientRect(); console.log(width > 300, height, p.offsetHeight, p.clientHeight, p.scrollHeight);
        const style = document.createElement('style'); document.head.append(style);
        style.sheet.insertRule('#p { height: 48px }', style.sheet.cssRules.length);
        console.log(p.offsetHeight, style.sheet.cssRules.length, style.sheet.cssRules[0].selectorText, document.styleSheets.length);
        style.sheet.deleteRule(0); console.log(p.offsetHeight);
        const made = new CSSStyleSheet(); made.replaceSync('#p { height: 64px }'); document.adoptedStyleSheets = [made]; console.log(p.offsetHeight);
        document.adoptedStyleSheets = []; console.log(p.offsetHeight);
        console.log(innerWidth, innerHeight, matchMedia('(min-width: 400px)').matches, matchMedia('(min-width: 4000px)').matches, matchMedia('print').matches);
        console.log(CSS.supports('display', 'grid'), CSS.supports('display: nope'), CSS.escape('1a b'));
        console.log(document.elementFromPoint(20, p.getBoundingClientRect().top + 8) === p.closest('p'));
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "margin-top: 32px; --x: y; 32px y 2 true",
            "32px 32px block rgb(0, 0, 0) true",
            "none 0 null 0",
            "true 16 16 16 16",
            "48 1 #p 1",
            "16",
            "64",
            "16",
            "480 320 true false false",
            r"true false \31 a\ b",
            "true",
        ]
    );
}

#[test]
fn scripts_know_which_colors_the_user_prefers() {
    let html = "<meta name=color-scheme content='light dark'><p id=p>Hi</p><script>
        console.log(matchMedia('(prefers-color-scheme: dark)').matches, getComputedStyle(p).color);
    </script>";
    let light = Running::start(html);
    let dark = Running::dark(html);
    assert_eq!(light.log, ["log: false rgb(0, 0, 0)"]);
    assert_eq!(dark.log, ["log: true rgb(232, 232, 232)"]);
    let ground = |page: &Running| page.view().painting.grid.background(0, 0);
    assert_eq!([ground(&light), ground(&dark)], [WHITE, [30; 3]]);
}

#[test]
fn rules_inside_of_others_can_be_read() {
    let out = js(r#"
        const style = document.createElement('style'); document.head.append(style);
        style.textContent = `@media (min-width: 1px) { #p::before { content: "}" } @supports (display: grid) { b { color: red } i { top: 1px } } a { color: blue } }`;
        const [media] = style.sheet.cssRules, [text, supports, link] = media.cssRules;
        console.log(media.cssRules.length, text.selectorText, text.style.content, link.selectorText, link.style.color, link.constructor.name);
        console.log(supports.constructor.name, supports.cssRules.length, supports.cssRules[1].style.top, link.parentStyleSheet === style.sheet);
        link.style.setProperty('color', 'red');
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            r##"3 #p::before "}" a blue CSSStyleRule"##,
            "CSSSupportsRule 2 1px true",
        ]
    );
}

#[test]
fn scripts_do_not_see_the_marks_of_raised_text() {
    let mut page = Running::start(
        r#"<p id=p>So 10<sup>2</sup> and CO<sub>2</sub>.</p>
        <button onclick="change()">Go</button>
        <script>
            const p = document.getElementById('p'), [raised, lowered] = p.children;
            const steps = [
                () => { raised.previousSibling.data = 'So m'; lowered.textContent = 'n+1'; },
                () => { raised.textContent = '[1]'; lowered.textContent = '2'; lowered.after('', '5'); },
                () => { raised.textContent = '3'; raised.style.display = 'block'; lowered.remove(); },
            ];
            const change = () => { steps.shift()(); console.log(p.textContent, '|', p.childNodes.length); };
        </script>"#,
    );
    let words = |page: &Running| {
        let text = page.text();
        let words: Vec<_> = text
            .split_whitespace()
            .take_while(|word| *word != "Go")
            .collect();
        words.join(" ")
    };
    assert_eq!(words(&page), "So 10^2 and CO2.");
    for (text, log) in [
        ("So m^2 and CO_(n+1).", "So m2 and COn+1. | 5"),
        ("So m[1] and CO2 5.", "So m[1] and CO25. | 7"),
        ("So m 3 and CO5.", "So m3 and CO5. | 6"),
    ] {
        page.click("Go");
        assert_eq!(words(&page), text);
        assert_eq!(page.log.last().unwrap(), &format!("log: {log}"));
    }
}

#[test]
fn formulas_in_text_are_left_to_the_libraries_that_draw_them() {
    let log = |scripts: &str| {
        let page = Running::start(&format!(
            r"<p id=p>So $$a^2 \\ b$$ and \(\frac12\).</p>{scripts}
            <math id=own><mi>x</mi></math>
            <script>
                const all = [document.getElementsByTagName('math'), document.querySelectorAll('p > *, math')];
                console.log(p.childElementCount, ...all.map((list) => list.length), document.querySelector('math').id);
                console.log(p.textContent);
                const box = p.getBoundingClientRect();
                console.log(document.elementFromPoint(innerWidth / 2, (box.top + box.bottom) / 2).id);
            </script>"
        ));
        let text = page.text();
        let words: Vec<_> = text.split_whitespace().collect();
        let text = words.join(" ");
        assert!(text.contains("So a^2 b and 1/2."), "{scripts}: {text}");
        let log = page.log.iter().filter(|line| line.starts_with("log: "));
        log.map(|line| &line[5..]).collect::<Vec<_>>().join(", ")
    };
    for scripts in [
        "<script src='https://a.example/mathjax@3/es5/tex-chtml.js'></script>",
        "<script src='/MathJax/es5/tex-mml-svg.js'></script>",
        "<link rel=stylesheet href='/katex@0.16/dist/katex.min.css'>",
        "<script>if (0) load('mathjax@4/startup.js');</script>",
    ] {
        let expected = r"0 1 1 own, So $$a^2 \\ b$$ and \(\frac12\)., p";
        assert_eq!(log(scripts), expected, "{scripts}");
    }
    // This one takes too long, and must not find those that are written already.
    for scripts in [
        "",
        "<script src='/MathJax/2.7.5/MathJax.js?config=TeX-MML-AM_CHTML'></script>",
    ] {
        // The formula is a part of the page.
        let expected = "1 1 1 own, So a^2b and 1/2., ";
        assert_eq!(log(scripts), expected, "{scripts}");
    }
}

#[test]
fn formulas_are_readable_until_scripts_draw_them() {
    // Each step starts with a new text.
    let after = |step: &str| {
        let mut page = Running::start(&format!(
            r#"<link rel=stylesheet href="/katex.css"><style>p {{ margin: 0 }}</style><button>Go</button>
            <div id=all><p id=p>a \(x^2<br>+ y\) b $$\frac12$$ c</p><p id=q>\[\sqrt2\]</p></div>
            <script>
                const [text, line, rest] = p.childNodes;
                document.querySelector('button').onclick = () => {{ {step}; console.log(all.innerHTML); }};
            </script>"#
        ));
        let read = |page: &Running| {
            let text = page.text();
            let words = text.split_whitespace().filter(|word| *word != "Go");
            words.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(read(&page), "a x^2 + y b 1/2 c √2", "{step}");
        page.click("Go");
        let log = page.log.last().unwrap().trim_start_matches("log: ");
        (read(&page), log.to_owned())
    };
    let first = r"a \(x^2<br>+ y\) b $$\frac12$$ c";
    let page =
        |first: &str, second: &str| format!("<p id=\"p\">{first}</p><p id=\"q\">{second}</p>");
    let root = r"\[\sqrt2\]";
    for (step, text, html) in [
        ("", "a x^2 + y b 1/2 c √2", page(first, root)),
        // A script draws one or takes it away.
        (
            "q.textContent = 'drawn'",
            "a x^2 + y b 1/2 c drawn",
            page(first, "drawn"),
        ),
        (
            "q.firstChild.replaceWith(document.createElement('b'))",
            "a x^2 + y b 1/2 c",
            page(first, "<b></b>"),
        ),
        (
            "text.data = 'new'; line.remove(); rest.remove()",
            "new √2",
            page("new", root),
        ),
        // This one is not right anymore.
        (
            "rest.splitText(5).data = '!'",
            r"a \(x^2 + y\)! √2",
            page(r"a \(x^2<br>+ y\)!", root),
        ),
        // They stay where their text is.
        (
            "all.prepend(q); all.insertBefore(new Text('-'), p); p.firstChild.before('+')",
            "√2 - +a x^2 + y b 1/2 c",
            format!("<p id=\"q\">{root}</p>-<p id=\"p\">+{first}</p>"),
        ),
        (
            "p.append(q.firstChild)",
            r"a x^2 + y b 1/2 c\[\sqrt2\]",
            page(&format!("{first}{root}"), ""),
        ),
        (
            "const it = p; it.remove(); all.append(it)",
            "√2 a x^2 + y b 1/2 c",
            format!("<p id=\"q\">{root}</p><p id=\"p\">{first}</p>"),
        ),
        (
            "p.normalize(); q.innerHTML += ''",
            r"a x^2 + y b 1/2 c \[\sqrt2\]",
            page(first, root),
        ),
    ] {
        assert_eq!(after(step), (text.to_owned(), html), "{step}");
    }
}

#[test]
fn formulas_look_the_same_before_scripts_draw_them() {
    let head =
        "<!doctype html><style>body { margin: 0 }</style><link rel=stylesheet href='/katex.css'>";
    for html in [
        r"<p>\(x\)<b style='margin-left: 2px'>y</b>, x<b style='margin-right: 2px'>y</b>\(z\)</p>",
        r"<p>\(x\)<sup>2</sup>, \(+\)<sup>2</sup>, 2<sup>\(n + 1\)</sup></p>",
        r"<p>One</p><p style='white-space: pre-wrap'>\[\sqrt x\]</p><p>Two</p>",
        r"<style>math { margin: 0 32px }</style><p>so \(\begin{aligned} a &= b \\ c &= d \end{aligned}\) and</p>",
        r"<p>so \(\begin{aligned} a &= b \\ c &= d \end{aligned}\)</p><p>\begin{align} a &= b \\ &= c \end{align}</p>",
        r"<p>$$\frac12$$<br>and</p><div class='math display'>x^2</div><p>So <var>x_{10}</var></p>",
        r"<ul><li>\(x\)<li>\[x\]<li>a \$5 \(b\)</ul><table><tr><td>\(x\)<td>\[\sqrt x\]</table>",
        r"<p>so <span class=MathJax_Preview>x</span><script type='math/tex'>\frac12</script>, <script type='math/tex; mode=display'>\foo</script></p>",
    ] {
        // They stay when something else changes.
        let change = "<p id=more></p><script>setTimeout(() => more.title = 'x', 50)</script>";
        let html = format!("{head}{html}{change}");
        let page = Running::start(&html);
        assert_eq!(
            page.text(),
            crate::tests::render(&html, 60).to_text(),
            "{html}"
        );
    }
}

#[test]
fn titles_with_formulas_are_readable() {
    for library in ["", "<script src='/mathjax@4/tex-chtml.js'></script>"] {
        let mut page = Running::start(&format!(
            r"<title>On $$x^{{10}}$$ and
            $\mathcal{{H}}$-spaces</title>{library}<button>Go</button>
            <script>
                console.log(document.title);
                document.querySelector('button').onclick = () => document.title = '(1) \\(\\frac12\\) or $5';
            </script>"
        ));
        assert_eq!(page.view().title, "On x^10 and ℋ-spaces");
        let title = match library {
            "" => "log: On x^10 and ℋ-spaces",
            _ => r"log: On $$x^{10}$$ and $\mathcal{H}$-spaces",
        };
        assert_eq!(page.log.last().unwrap(), title);
        page.click("Go");
        assert_eq!(page.view().title, "(1) 1/2 or $5");
    }
}

#[test]
fn formulas_in_scripts_are_there_once() {
    // This is how the second version of MathJax works.
    let draw = |class: &str, preview: &str| {
        format!(
            "for (const script of document.querySelectorAll('script[type^=math]')) {{
                script.id = 'MathJax-Element-1';
                document.getElementById('MathJax-Element-1-Frame')?.parentNode.remove();
                if (!script.previousElementSibling) script.insertAdjacentHTML('beforebegin', '<span class=MathJax_Preview></span>');
                script.previousElementSibling.textContent = '{preview}';
                script.insertAdjacentHTML('beforebegin', '<b class={class}><span id=MathJax-Element-1-Frame>drawn</span></b>');
                console.log(script.text);
            }}"
        )
    };
    let mut page = Running::start(&format!(
        r"<style>.MathJax_Processing {{ display: none }}</style><button>Start</button> <button>End</button>
        <p>One <span class=MathJax_Preview>[one]</span><script type='math/tex'>\frac12</script>
        and <i><script type='math/tex'>\foo x</script></i>, or</p>
        <script>
            const [start, end] = document.querySelectorAll('button');
            start.onclick = () => {{ {} }};
            end.onclick = () => {{ {} }};
        </script>",
        draw("MathJax_Processing", "Wait"),
        draw("MathJax", ""),
    ));
    let line = |page: &Running| {
        let text = page.text();
        let line = text.lines().find(|line| line.contains("One")).unwrap();
        line.trim().to_owned()
    };
    assert_eq!(line(&page), r"One 1/2 and \foo x, or");
    page.click("Start");
    assert_eq!(line(&page), r"One 1/2 and \foo x, or");
    page.click("End");
    assert_eq!(line(&page), "One 1/2 and drawn, or");
    // It does not find the one that is known.
    assert_eq!(page.log, [r"log: \foo x"; 2]);
}

#[test]
fn previews_of_formulas_are_readable() {
    let mut page = Running::start(
        r#"<p id=p></p><button>Go</button><script>
            const add = (inner, tex) => {
                p.innerHTML = `so <span class="MathJax_Preview">${inner}</span><span class="MathJax"></span><script type="math/tex">${tex}<\/script>, and`;
                console.log(p.firstElementChild.textContent);
            };
            const drawn = '<span class="MJXp-math">x2</span>';
            const steps = [[drawn, 'x^2'], [drawn, '\\foo{x}'], ['', 'x^2'], ['TeX', 'x^2']];
            document.querySelector('button').onclick = () => add(...steps.shift());
        </script>"#,
    );
    for (text, inner) in [
        ("so x^2, and", "x2"),
        (r"so \foo{x}, and", "x2"),
        // It is done.
        ("so , and", ""),
        // This one is not drawn.
        ("so TeX, and", "TeX"),
    ] {
        page.click("Go");
        assert!(page.text().contains(text), "{text}: {}", page.text());
        assert_eq!(page.log.last().unwrap(), &format!("log: {inner}"));
    }
}

#[test]
fn async_scripts_let_the_next_ones_run_first() {
    let script = |name: &'static str| {
        let code: &'static str = format!("console.log('{name}')").leak();
        (name, code)
    };
    let files = ["early", "next", "late"].map(script).map(|(name, code)| {
        let url: &'static str = format!("https://a.test/dir/{name}.js").leak();
        (url, "text/javascript", code)
    });
    let page = Running::with_files(
        "<script async src=early.js></script><script>console.log('first')</script>
        <script>console.log('second')</script><script src=next.js></script>
        <script async src=late.js></script><script>console.log('last')</script>",
        &files,
    );
    let place = |name: &str| {
        let line = format!("log: {name}");
        page.log.iter().position(|it| *it == line).unwrap()
    };
    assert!(place("first") < place("second"));
    assert!(place("second") < place("early").min(place("next")));
    assert!(place("early").max(place("next")) < place("last"));
    assert!(place("last") < place("late"));
}

#[test]
fn scripts_do_not_see_the_text_for_formulas() {
    let mut page = Running::start(
        r#"<p id=p>So <img class=latex alt="x^2" width=32> and <math><mfrac><mn>1</mn><mn>2</mn></mfrac></math>.</p>
        <button onclick="change()">Go</button>
        <script>
            const p = document.getElementById('p'), [image, formula] = [p.children[0], p.children[1]];
            const steps = [
                () => { image.alt = 'y^2'; formula.querySelector('mn').textContent = '3'; },
                () => { image.className = ''; formula.replaceChildren(); },
                () => { image.className = 'latex'; },
                () => { image.remove(); },
            ];
            const change = () => { steps.shift()(); console.log(p.innerHTML, '|', p.textContent, '|', p.childNodes.length, image.offsetWidth); };
        </script>"#,
    );
    let line = |page: &Running| {
        let text = page.text();
        let line = text.lines().find(|line| line.contains("So")).unwrap();
        line.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    assert_eq!(line(&page), "So x^2 and 1/2.");
    for (text, log) in [
        (
            "So y^2 and 3/2.",
            r#"So <img class="latex" alt="y^2" width="32"> and <math><mfrac><mn>3</mn><mn>2</mn></mfrac></math>. | So  and 32. | 5 0"#,
        ),
        (
            "So and .",
            r#"So <img class="" alt="y^2" width="32"> and <math></math>. | So  and . | 5 0"#,
        ),
        (
            "So y^2 and .",
            r#"So <img class="latex" alt="y^2" width="32"> and <math></math>. | So  and . | 5 32"#,
        ),
        ("So and .", "So  and <math></math>. | So  and . | 4 0"),
    ] {
        page.click("Go");
        assert_eq!(line(&page), text);
        assert_eq!(page.log.last().unwrap(), &format!("log: {log}"));
    }
}

#[test]
fn lists_made_by_scripts_have_even_gaps() {
    let running = Running::start(
        "<style>li { margin-bottom: 1.6px } .far { margin-bottom: 14px }</style>
        <ul id=list></ul><script>
        for (let i = 0; i < 30; i++) list.append(document.createElement('li'));
        for (const item of list.children) item.textContent = 'item';
        const [first, second, third] = list.children;
        const top = item => item.getBoundingClientRect().top;
        const margin = () => getComputedStyle(first).marginBottom;
        console.log(margin(), top(second) - top(first));
        second.className = 'far';
        first.className = 'far';
        console.log(margin(), top(second) - top(first), top(third) - top(second));
        </script>",
    );
    // What scripts read fits to what they measure.
    assert_eq!(running.log, ["log: 0px 16", "log: 16px 32 32"]);
    let text = running.text();
    let rows: Vec<_> = text.trim().lines().map(|line| !line.is_empty()).collect();
    let expected = [&[true, false, true, false][..], &[true; 28]].concat();
    assert_eq!(rows, expected, "{text}");
}

#[test]
fn text_makes_room_for_what_grows_beside_it() {
    // Text only looks at what is beside it in its own part of the page, such as a scrolling box.
    for part in ["", "overflow: auto"] {
        let words = "word ".repeat(24);
        let mut page = Running::start(&format!(
            "<style>body, p {{ margin: 0 }} b {{ float: right; width: 80px; height: 16px }}</style>
            <button>Widen</button> <button>Lengthen</button>
            <div style='{part}'><b id=box>box</b><p>{words}</p></div>
            <script>
            const [widen, lengthen] = document.querySelectorAll('button');
            widen.onclick = () => box.style.width = '160px';
            lengthen.onclick = () => box.style.height = '32px';
            </script>"
        ));
        let words_in_rows = |page: &Running| {
            assert_eq!(page.view().painting.grid.collisions, 0);
            let text = page.text();
            let rows = text.lines().map(|row| row.matches("word").count());
            rows.filter(|count| *count > 0).collect::<Vec<_>>()
        };
        assert_eq!(words_in_rows(&page), [10, 12, 2]);
        page.click("Widen");
        assert_eq!(words_in_rows(&page), [8, 12, 4]);
        page.click("Lengthen");
        assert_eq!(words_in_rows(&page), [8, 8, 8]);
    }
}

#[test]
fn scripts_can_change_tables() {
    let table = "<table id=table cellspacing=0><caption id=title>title</caption><tbody id=body>
        <tr id=row><td>one<td>two</table>";
    for (change, expected) in [
        ("title.textContent = 'new'", ["new", "onetwo", ""]),
        (
            "title.style.captionSide = 'bottom'",
            ["onetwo", "title", ""],
        ),
        ("title.remove()", ["onetwo", "", ""]),
        ("table.prepend('loose')", ["title", "loose", "one  two"]),
        (
            "table.append(title.cloneNode(true))",
            ["title", "title", "onetwo"],
        ),
        ("body.append(title)", ["title", "onetwo", ""]),
        ("table.style.display = 'none'", ["", "", ""]),
        // These are not a table, or not a part of one, anymore.
        ("table.style.display = 'block'", ["title", "onetwo", ""]),
        ("body.style.display = 'block'", ["title", "onetwo", ""]),
        ("row.style.display = 'block'", ["title", "one", "two"]),
    ] {
        let mut page = Running::start(&format!(
            "<style>td, caption {{ padding: 0; text-align: left }} button {{ display: block }}</style>
            <button>Change</button> <button>Back</button><div id=box>{table}</div>
            <script>
            const [change, back] = document.querySelectorAll('button'), before = box.innerHTML;
            change.onclick = () => {{ {change} }};
            back.onclick = () => box.innerHTML = before;
            </script>"
        ));
        let shown = |page: &Running| {
            let text = page.text();
            let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
            let lines = lines
                .skip(2)
                .map(String::from)
                .chain(std::iter::repeat(String::new()));
            lines.take(3).collect::<Vec<_>>()
        };
        assert_eq!(shown(&page), ["title", "onetwo", ""]);
        page.click("Change");
        assert_eq!(shown(&page), expected, "{change}");
        page.click("Back");
        assert_eq!(shown(&page), ["title", "onetwo", ""], "{change}");
    }
}

#[test]
fn scripts_can_change_rows_without_a_table() {
    let mut page = Running::start(
        "<style>table { display: block } td { padding: 0 8px 0 0 }</style>
        <button>Add</button> <button>Color</button> <button>Write</button> <button>Remove</button>
        <table id=table cellspacing=0><tbody id=body><tr><td>one<td>two<tr><td>three<td>four</table>
        <script>
        const [add, color, write, remove] = document.querySelectorAll('button');
        add.onclick = () => body.insertRow().innerHTML = '<td>5<td>6';
        write.onclick = () => body.rows[0].cells[0].textContent = 'longer';
        color.onclick = () => table.style.color = 'red';
        remove.onclick = () => body.rows[0].remove();
        </script>",
    );
    let shown = |page: &Running| {
        let text = page.text();
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        lines.skip(1).map(String::from).collect::<Vec<_>>()
    };
    assert_eq!(shown(&page), ["one   two", "three four"]);
    page.click("Add");
    assert_eq!(shown(&page), ["one   two", "three four", "5     6"]);
    page.click("Color");
    assert_eq!(shown(&page), ["one   two", "three four", "5     6"]);
    page.click("Write");
    assert_eq!(shown(&page), ["longer two", "three  four", "5      6"]);
    page.click("Remove");
    assert_eq!(shown(&page), ["three four", "5     6"]);
}

#[test]
fn scripts_can_change_tables_that_are_too_wide() {
    let mut page = Running::start(
        "<style>td { padding: 0 }</style><button>Write</button>
        <table id=table cellspacing=0><tr><td>a<td>x</table>
        <script>
        const word = (letter) => letter.repeat(15);
        for (const letter of 'bcdefg') table.rows[0].insertCell().textContent = word(letter);
        document.querySelector('button').onclick = () => {
            console.log(table.rows[0].cells.length, table.offsetHeight, table.getAttributeNames().join());
            table.rows[0].cells[2].textContent = word('h');
        };
        </script>",
    );
    let shown = |page: &Running| {
        let text = page.text();
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        lines.skip(1).map(String::from).collect::<Vec<_>>()
    };
    let parts = |third: &str| {
        let line = |letters: [&str; 3]| letters.map(|letter| letter.repeat(15)).join(" ");
        let first = format!("a               x               {}", third.repeat(15));
        [
            first,
            line(["c", "d", "e"]),
            format!("{} {}", "f".repeat(15), "g".repeat(15)),
        ]
    };
    assert_eq!(shown(&page), parts("b"));
    page.click("Write");
    // For scripts, there is only one row.
    assert_eq!(page.log, ["log: 8 16 id,cellspacing"]);
    assert_eq!(shown(&page), parts("h"));
}

#[test]
fn tables_do_not_grow_with_every_drawing() {
    // What is in these is wider than its cell, however wide that is.
    for item in ["width: 110%", "position: relative; left: 20px"] {
        for cell in ["", "width: 160px"] {
            let mut page = Running::start(&format!(
                "<button>Draw</button><p id=p></p>
                <table id=table><tr><td style='{cell}'><div style='{item}'>one two</div></table>
                <script>
                const widths = [];
                document.querySelector('button').onclick = () => {{
                    widths.push(table.offsetWidth);
                    p.textContent = widths.length;
                    if (widths.length == 4) console.log(new Set(widths).size, widths[0] < 200);
                }};
                </script>"
            ));
            for _ in 0..4 {
                page.click("Draw");
            }
            assert_eq!(page.log, ["log: 1 true"], "{item} in {cell}");
        }
    }
}

#[test]
fn rows_of_tables_have_places() {
    let page = Running::start(
        "<style>* { margin: 0; padding: 0 } table { border-spacing: 8px } td { height: 16px; width: 80px }</style>
        <div id=box style='position: relative; padding-top: 32px; height: 160px; overflow: auto'>
            <table id=t><caption>Cats</caption><colgroup><col id=c1><col id=c2></colgroup>
                <thead id=h><tr id=r0><td>Name<td>Size</thead>
                <tbody id=b><tr id=r1><td rowspan=2>Margay<td>4 kg<tr id=r2><td>9 lb<tr id=r3 style='display: none'><td>Gone</tbody>
            </table><div style='height: 800px'></div>
            <table><tbody><tr id=far><td>Ocelot</table>
        </div>
        <script>
            const say = () => {
                for (const el of [t, h, r0, b, r1, r2, r3, c1, c2]) {
                    const { x, y, width, height } = el.getBoundingClientRect();
                    console.log(el.id, x, y, width, height);
                }
                console.log(r2.offsetTop, r2.offsetHeight, r2.offsetParent === t, t.offsetTop, r2.cells[0].offsetParent === t);
            };
            say();
            r1.cells[1].style.height = '48px'; console.log(r2.getBoundingClientRect().y);
            for (const scrollMargin of ['0px', '900px']) {
                const seen = new IntersectionObserver((all) => all.forEach((e) => console.log(e.target.id, e.isIntersecting)), { root: box, scrollMargin, rootMargin: '0px 0px -1px' });
                console.log(seen.scrollMargin); seen.observe(r2); seen.observe(far);
            }
        </script>",
    );
    // The caption has 16 pixels, and there are 8 around every cell.
    let expected = [
        "t 0 32 184 96",
        "h 8 56 168 16",
        "r0 8 56 168 16",
        "b 8 80 168 40",
        "r1 8 80 168 16",
        "r2 8 104 168 16",
        "r3 0 0 0 0",
        "c1 8 56 80 64",
        "c2 96 56 80 64",
        "72 16 true 32 true",
        "136",
        "0px 0px 0px 0px",
        "900px 900px 900px 900px",
        "r2 true",
        "far false",
        "r2 true",
        "far true",
    ];
    assert_eq!(page.log, expected.map(|line| format!("log: {line}")));
}

#[test]
fn scripts_learn_what_is_on_screen() {
    let mut page = Running::start(
        "<p id=a>Top</p><div style='height: 3000px'></div><p id=b>Bottom</p>
        <script>
            const seen = new IntersectionObserver((all) => all.forEach((e) => console.log(e.target.id, e.isIntersecting, scrollY)));
            seen.observe(a); seen.observe(b);
            new ResizeObserver(([e]) => console.log('size', e.contentRect.height)).observe(a);
            requestAnimationFrame((time) => { console.log(typeof time); a.style.height = '48px'; });
            addEventListener('scroll', () => console.log('scroll', scrollY));
        </script>",
    );
    page.log.sort();
    assert_eq!(
        page.log,
        [
            "log: a true 0",
            "log: b false 0",
            "log: number",
            "log: size 48"
        ]
    );
    page.log.clear();
    page.tell(ToPage::Scroll(170));
    page.tell(ToPage::Resize { cols: 50, rows: 20 });
    page.catch_up();
    page.log.sort();
    assert_eq!(
        page.log,
        [
            "log: a false 2720",
            "log: b true 2720",
            "log: scroll 2720",
            "log: size 48"
        ]
    );
}

#[test]
fn pages_can_add_to_what_observers_tell() {
    let mut page = Running::start(
        "<p id=a style='height: 48px'>Top</p><script>
            const kinds = [IntersectionObserverEntry, ResizeObserverEntry].map((kind) => kind.prototype);
            console.log(['isIntersecting', 'intersectionRatio', 'contentRect', 'isNear'].map((name) => kinds.findIndex((kind) => name in kind)).join(' '));
            for (const kind of kinds) for (const name of ['isIntersecting', 'contentRect', 'isNear']) {
                if (!(name in kind)) Object.defineProperty(kind, name, { get() { return `${name} of ${this.target.id}`; } });
            }
            new IntersectionObserver(([e]) => console.log(e.isIntersecting, e.intersectionRatio, e.contentRect, e.isNear)).observe(a);
            new ResizeObserver(([e]) => console.log(e.contentRect.height, e.isIntersecting, String(e))).observe(a);
        </script>",
    );
    page.log.sort();
    assert_eq!(
        page.log,
        [
            "log: 0 0 1 -1",
            "log: 48 isIntersecting of a [object ResizeObserverEntry]",
            "log: true 1 contentRect of a isNear of a"
        ]
    );
}

/// What these are in other browsers. `languages.mjs` takes the patterns from Node, so that is where these are from.
#[test]
fn dates_look_like_in_the_language() {
    let out = js(r#"
        const day = new Date(Date.UTC(2026, 11, 5, 3, 4, 9)), show = (options, ...languages) => console.log(languages.map((name) => new Intl.DateTimeFormat(name, { timeZone: 'UTC', ...options }).format(day)).join(' | '));
        show({}, 'en-US', 'en-GB', 'en-CA', 'en-AU', 'en-ZA', 'sv-SE', 'en-SG', 'xx');
        show({ year: 'numeric', month: '2-digit', day: '2-digit' }, 'en-US', 'en-CA', 'sv');
        show({ weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }, 'en-US', 'en-GB', 'en-CA', 'sv');
        show({ dateStyle: 'full', timeStyle: 'short' }, 'en-US', 'en-GB', 'en-IE', 'sv');
        show({ timeStyle: 'medium', hour12: true }, 'en-US', 'en-GB', 'en-AU', 'sv');
        show({ hour: 'numeric', minute: '2-digit', second: '2-digit', fractionalSecondDigits: 2 }, 'en-US', 'en-GB', 'sv');
        show({ hour: '2-digit', hourCycle: 'h11' }, 'en-US'); show({ hour: '2-digit', hour12: false }, 'en-US'); show({ weekday: 'narrow', month: 'long', year: '2-digit' }, 'en-US');
        show({ minute: 'numeric', fractionalSecondDigits: 1 }, 'en-US', 'en-GB'); show({ weekday: 'narrow', hour: 'numeric' }, 'en-US', 'en-AU');
        const noon = new Date(Date.UTC(2026, 11, 5, 12)), midnight = new Date(Date.UTC(2026, 11, 5));
        for (const options of [{}, { hour12: false }, { hourCycle: 'h11' }, { hourCycle: 'h23' }, { hourCycle: 'h24' }]) console.log([midnight, noon].map((time) => time.toLocaleTimeString('en-US', { timeZone: 'UTC', hour: 'numeric', minute: '2-digit', ...options })).join(' | '));
        console.log(day.toLocaleString('en-US', { dateStyle: 'short', timeZone: 'UTC' }), '|', day.toLocaleString('en-US', { timeStyle: 'short', timeZone: 'UTC' }));
        console.log(day.toLocaleString('sv-SE', { timeZone: 'UTC' }), day.toLocaleDateString(['fr', 'en-GB'], { timeZone: 'UTC' }), day.toLocaleTimeString('en-GB', { timeZone: 'UTC', timeStyle: 'short' }));
        console.log(day.toLocaleDateString('en-US', { hour: 'numeric', timeZone: 'UTC' }), day.toLocaleTimeString('en-US', { fractionalSecondDigits: 1, timeZone: 'UTC' }));
        const { locale, hourCycle, month, day: days, minute, hour12 } = new Intl.DateTimeFormat('en-GB', { month: 'long', day: 'numeric', hour: 'numeric', minute: 'numeric' }).resolvedOptions();
        console.log(locale, hourCycle, month, days, minute, hour12, new Intl.DateTimeFormat('en', { dateStyle: 'short' }).resolvedOptions().month);
        console.log(new Intl.DateTimeFormat('en-GB', { hour: 'numeric', day: 'numeric', timeZone: 'UTC' }).formatToParts(day).map(({ type, value }) => `${type}=${value}`).join(';'), Intl.DateTimeFormat.supportedLocalesOf(['en-CA', 'de', 'sv']).join());
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "12/5/2026 | 05/12/2026 | 2026-12-05 | 05/12/2026 | 2026/12/05 | 2026-12-05 | 05/12/2026 | 12/5/2026",
            "12/05/2026 | 2026-12-05 | 2026-12-05",
            "Sat, Dec 5, 3:04 AM | Sat 5 Dec, 3:04 | Sat, Dec 5, 3:04 a.m. | lör 5 dec. 3:04",
            "Saturday, December 5, 2026 at 3:04 AM | Saturday, 5 December 2026 at 03:04 | Saturday 5 December 2026 at 03:04 | lördag 5 december 2026 kl. 03:04",
            "3:04:09 AM | 03:04:09 am | 3:04:09 am | 03:04:09 fm",
            "3:04:09.00 AM | 3:04:09.00 | 3:04:09,00",
            "03 AM",
            "03",
            "December 26 S",
            "04:09.0 | 04:09.0",
            "S 3 AM | Sa. 3 am",
            "12:00 AM | 12:00 PM",
            "00:00 | 12:00",
            "0:00 AM | 0:00 PM",
            "00:00 | 12:00",
            "24:00 | 12:00",
            "12/5/26 | 3:04 AM",
            "2026-12-05 03:04:09 05/12/2026 03:04",
            "12/5/2026, 3 AM 0",
            "en-GB h23 long numeric 2-digit false undefined",
            "day=5;literal=, ;hour=03 en-CA,de,sv",
        ]
    );
}

#[test]
fn dates_can_be_from_other_time_zones() {
    let out = js(r#"
        const winter = Date.UTC(2026, 11, 27, 3, 4), summer = Date.UTC(2026, 6, 5, 23, 59);
        const show = (language, options) => { const made = new Intl.DateTimeFormat(language, { month: 'numeric', day: 'numeric', hour: 'numeric', minute: '2-digit', ...options }); console.log(made.format(winter), '|', made.format(summer)); };
        for (const timeZone of ['America/New_York', 'asia/ho_chi_minh', 'Asia/Kolkata', 'Australia/Sydney', '+05:30', '-0330', 'UTC']) show('en-US', { timeZone, timeZoneName: 'short' });
        show('en-GB', { timeZone: 'Europe/Paris', timeZoneName: 'short' }); show('en-GB', { timeZone: 'America/New_York', timeZoneName: 'long' }); show('en-US', { timeZone: 'Europe/London', timeZoneName: 'longOffset' });
        show('en-US', { timeZone: 'America/Los_Angeles', timeZoneName: 'shortGeneric' }); show('en-US', { timeZone: 'America/Los_Angeles', timeZoneName: 'longGeneric' }); show('sv', { timeZone: 'America/New_York', timeZoneName: 'shortOffset' });
        const hour = new Intl.DateTimeFormat('en-GB', { hour: 'numeric' }).format(winter); console.log(Number(hour) === new Date(winter).getHours(), new Intl.DateTimeFormat('en', { year: 'numeric', timeZone: undefined, timeZoneName: 'long' }).format(winter));
        for (const timeZone of ['Etc/UTC', 'GMT', 'europe/berlin', '+0530', 'Nowhere/Land', '+25:00', '']) { try { console.log(new Intl.DateTimeFormat('en', { timeZone }).resolvedOptions().timeZone); } catch (error) { console.log(error.name); } }
        const zones = Intl.supportedValuesOf('timeZone'); console.log(zones.length > 400, zones.includes('Asia/Tokyo'), zones.includes('UTC'), zones.includes('Etc/GMT+3'));
        for (const timeZoneName of ['short', 'long']) console.log(new Intl.DateTimeFormat('en-US', { timeZone: 'Europe/London', hour: 'numeric', timeZoneName }).format(Date.UTC(1970, 0, 5)));
        const far = new Intl.DateTimeFormat('en', { timeZone: 'America/New_York' }); console.log(far.format(8.64e15), far.format(-8.64e15).length > 0);
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "12/26, 10:04 PM EST | 7/5, 7:59 PM EDT",
            "12/27, 10:04 AM GMT+7 | 7/6, 6:59 AM GMT+7",
            "12/27, 8:34 AM GMT+5:30 | 7/6, 5:29 AM GMT+5:30",
            "12/27, 2:04 PM GMT+11 | 7/6, 9:59 AM GMT+10",
            "12/27, 8:34 AM GMT+5:30 | 7/6, 5:29 AM GMT+5:30",
            "12/26, 11:34 PM GMT-3:30 | 7/5, 8:29 PM GMT-3:30",
            "12/27, 3:04 AM UTC | 7/5, 11:59 PM UTC",
            "27/12, 04:04 CET | 06/07, 01:59 CEST",
            "26/12, 22:04 Eastern Standard Time | 05/07, 19:59 Eastern Daylight Time",
            "12/27, 3:04 AM GMT+00:00 | 7/6, 12:59 AM GMT+01:00",
            "12/26, 7:04 PM PT | 7/5, 4:59 PM PT",
            "12/26, 7:04 PM Pacific Time | 7/5, 4:59 PM Pacific Time",
            "26/12 22:04 GMT−5 | 5/7 19:59 GMT−4",
            "true 2026, Central European Standard Time",
            "UTC",
            "UTC",
            "Europe/Berlin",
            "+05:30",
            "RangeError",
            "RangeError",
            "RangeError",
            "true true true false",
            "1 AM GMT+1",
            "1 AM GMT+01:00",
            "9/12/275760 true",
        ]
    );
}

#[test]
fn many_timers_come_in_order() {
    let html = "<body><script>
        let random = 7, last = 0, expected = 0, ticks = 0;
        const below = (limit) => (random = (random * 48271) % 2147483647) % limit, seen = [];
        for (let i = 0; i < 4000; i++) {
            const delay = 20 * below(4), id = setTimeout(() => seen.push({ i, delay }), delay);
            if (below(3) === 0) clearTimeout(id); else expected++;
            if (below(5) === 0) { clearTimeout(last); last = setTimeout(() => {}, 1e6); }
        }
        const every = setInterval(() => {
            if (++ticks < 3) return;
            clearInterval(every);
            // However slow the computer is: none comes after a later one that has to wait as long or longer.
            const isLate = ({ i, delay }, at) => seen.slice(0, at).some((one) => one.i > i && one.delay >= delay);
            setTimeout(() => console.log(seen.filter(isLate).length, seen.length === expected, ticks), 60);
        }, 10);
    </script>";
    assert_eq!(logged(html), ["0 true 3"]);
}

#[test]
fn text_keeps_the_mark_at_its_start() {
    let out = js(r#"
        const p = document.createElement('p'); p.innerHTML = '\ufeffone<b>\ufefftwo</b>\ufeff';
        console.log(p.textContent.length, p.firstChild.data.length, p.innerHTML.length);
        p.insertAdjacentHTML('beforeend', '\ufeffmore'); console.log(p.textContent.length, new DOMParser().parseFromString('<p>\ufeffa', 'text/html').body.textContent.length);
    "#);
    assert_eq!(out, "9 4 16\n14 2");
}

#[test]
fn numbers_and_dates_look_american() {
    let out = js(r#"
        const day = new Date(Date.UTC(2026, 11, 5, 15, 4, 9)), utc = { timeZone: 'UTC' };
        console.log((1234567.891).toLocaleString(), (0.256).toLocaleString('en', { style: 'percent' }), (5).toLocaleString('en', { style: 'currency', currency: 'USD' }));
        const small = new Intl.NumberFormat('en', { notation: 'compact' }); console.log([999, 1234, 15600, 2.5e6].map(small.format).join(' '));
        console.log(day.toLocaleDateString('en', utc), day.toLocaleTimeString('en', utc), day.toLocaleString('en', utc));
        console.log(new Intl.DateTimeFormat('en', { ...utc, dateStyle: 'medium', timeStyle: 'short' }).format(day), day.toLocaleDateString('en', { ...utc, weekday: 'long', month: 'long', day: 'numeric' }));
        const ago = new Intl.RelativeTimeFormat('en', { numeric: 'auto' }); console.log(ago.format(-1, 'day'), ago.format(3, 'hours'), ago.format(-2, 'week'));
        console.log(new Intl.PluralRules('en', { type: 'ordinal' }).select(22), new Intl.ListFormat('en').format(['a', 'b', 'c']), Intl.DateTimeFormat().resolvedOptions().timeZone);
        console.log(['b', 'a10', 'é', 'a9', 'B', 'e'].sort(new Intl.Collator('en', { numeric: true }).compare).join(' '));
        console.log(Date.parse('2026-12-05 15:04:09Z') === day.getTime(), new Date('Dec 5, 2026 15:04:09 UTC').getTime() === day.getTime(), new Date('nonsense').getTime(), new Date(2020, 1).getMonth(), day instanceof Date);
        console.log(new Date('Sat, 05 Dec 2026 15:04:09 GMT').toISOString(), [...new Intl.Segmenter().segment('né👍🏽')].length);
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "1,234,567.891 26% $5.00",
            "999 1.2K 16K 2.5M",
            "12/5/2026 3:04:09 PM 12/5/2026, 3:04:09 PM",
            "Dec 5, 2026, 3:04 PM Saturday, December 5",
            "yesterday in 3 hours 2 weeks ago",
            "two a, b, and c Europe/Berlin",
            "a9 a10 b B e é",
            "true true NaN 1 true",
            "2026-12-05T15:04:09.000Z 3",
        ]
    );
}

#[test]
fn numbers_count_as_they_are_shown() {
    let out = js(r#"
        const kinds = (options, ...numbers) => { const rules = new Intl.PluralRules('en', options); console.log(numbers.map((number) => rules.select(number)).join(' ')); };
        kinds({}, 1, 1.0001, -1, 0, 1.5, '1', NaN); kinds({ type: undefined }, 1, 2);
        kinds({ minimumFractionDigits: 2 }, 1); kinds({ maximumFractionDigits: 0 }, 1.2, 1.5, 0.9);
        kinds({ minimumSignificantDigits: 2 }, 1); kinds({ maximumSignificantDigits: 1 }, 1.4);
        kinds({ type: 'ordinal' }, 1, 2, 3, 11, 21, 1.5, 1.0001); kinds({ type: 'ordinal', minimumFractionDigits: 1 }, 1, 2);
        console.log(new Intl.PluralRules('en').selectRange(0, 1), new Intl.PluralRules('en', { type: 'ordinal' }).selectRange(1, 3), new Intl.PluralRules('en', { type: undefined }).resolvedOptions().type);
        const powers = (options, ...numbers) => console.log(numbers.map(new Intl.NumberFormat('en', options).format).join(' '));
        powers({ notation: 'scientific' }, 1e4, 12345, 0, 0.00012, -2.5e7, 999.9996, 1e21, NaN, Infinity); powers({ notation: 'engineering' }, 1e4, 12345, 0.00012, 999.9996, 123456);
        powers({ notation: 'scientific', style: 'unit', unit: 'bit', unitDisplay: 'long' }, 1e4, 1); powers({ notation: 'scientific', minimumFractionDigits: 2 }, 1e4, 9999.99);
        console.log(new Intl.NumberFormat('en', { notation: 'scientific' }).formatToParts(-0.00012).map(({ type }) => type).join());
        const shape = new Intl.NumberFormat('en', { minimumSignificantDigits: 3, maximumSignificantDigits: 4 }); console.log([1, 0, 1.2, 0.05, 1234, 12345.6].map(shape.format).join(' '));
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "one one one other other one other",
            "one other",
            "other",
            "one other one",
            "other",
            "one",
            "one two few other one other one",
            "one two",
            "other other cardinal",
            "1E4 1.235E4 0E0 1.2E-4 -2.5E7 1E3 1E21 NaN ∞",
            "10E3 12.345E3 120E-6 1E3 123.456E3",
            "1E4 bits 1E0 bit",
            "1.00E4 1.00E4",
            "minusSign,integer,decimal,fraction,exponentSeparator,exponentMinusSign,exponentInteger",
            "1.00 0.00 1.20 0.0500 1,234 12,350",
        ]
    );
}

#[test]
fn elements_have_their_attributes_as_properties() {
    let out = logged(
        r#"
        <ol id=list reversed type=a><li type=i>One</li></ol><ul id=plain></ul>
        <map id=map><area alt=Here coords=1,2,3,4 shape=rect href=/x><area alt=There></map>
        <label for=bar>How far</label><progress id=bar value=1 max=4></progress><label>How much <meter value=1></meter></label>
        <video><source width=10 height=20 src=a.webm><track src=a.vtt default kind=captions></video>
        <script>
          const get = (query) => document.querySelector(query), lines = [];
          const list = get('ol'); lines.push([list.reversed, list.type, list.start, get('li').type, 'reversed' in document.createElement('ol'), document.createElement('ol').reversed].join());
          list.reversed = false; get('ul').type = 'square'; lines.push([list.hasAttribute('reversed'), get('ul').getAttribute('type')].join());
          const [here, there] = get('map').areas; lines.push([here.alt, here.coords, here.shape, there.alt, get('map').areas.length].join());
          lines.push([get('progress').labels[0].textContent, get('meter').labels[0].textContent.trim()].join());
          const track = get('track'); lines.push([get('source').width, get('source').height, new URL(track.src).pathname.split('/').pop(), track.default, track.readyState, track.track === track.track, track.track.mode].join());
          lines.forEach((line) => console.log(line));
        </script>
    "#,
    );
    assert_eq!(
        out,
        [
            "true,a,1,i,true,false",
            "false,square",
            "Here,1,2,3,4,rect,There,2",
            "How far,How much",
            "10,20,a.vtt,true,0,true,disabled",
        ]
    );
}

#[test]
fn common_tools_are_there() {
    let out = js(r#"
        const url = new URL('../x?a=1&b=2#h', 'https://user@b.test:81/dir/sub/'); url.searchParams.append('c', 'é &'); url.port = '';
        console.log(url.href, url.origin, url.hash, [...url.searchParams.keys()].join());
        const copy = structuredClone({ a: [1, new Date(5)], m: new Map([[1, { x: 1 }]]) }); console.log(copy.a[1].getTime(), copy.m.get(1).x);
        try { structuredClone(() => 1) } catch (e) { console.log(e.name) }
        console.log(new TextDecoder().decode(new TextEncoder().encode('aé👍')), btoa('hi'), atob('aGk='));
        const channel = new MessageChannel(); channel.port1.onmessage = (e) => console.log('port', e.data.n); channel.port2.postMessage({ n: 3 });
        addEventListener('message', (e) => console.log('message', e.data, e.origin)); postMessage('self', '*');
        crypto.subtle.digest('SHA-256', new TextEncoder().encode('abc')).then((hash) => console.log([...new Uint8Array(hash)].slice(0, 4).join()));
        console.log(/^[\da-f-]{36}$/.test(crypto.randomUUID()), crypto.getRandomValues(new Uint32Array(4)).length, navigator.userAgent, window === globalThis, self === top);
        const range = document.createRange(); range.selectNodeContents(document.getElementById('p')); console.log(range.toString());
        const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT); let texts = []; while (walker.nextNode()) texts.push(walker.currentNode.data.trim()); console.log(texts.slice(0, 2).join('|'));
        const other = new DOMParser().parseFromString('<title>T</title><p>Other</p>', 'text/html'); console.log(other.title, other.body.innerHTML, other.querySelector('p').isConnected, other.head.children.length);
        console.log(new DOMParser().parseFromString('<svg viewBox="0 0 1 1"><path d="M0"/></svg>', 'image/svg+xml').documentElement.getAttribute('viewBox'));
        Promise.reject(new Error('lost')); addEventListener('unhandledrejection', (e) => { console.log('lost', e.reason.message); });
        console.log(typeof window.onload, document.defaultView === window, document instanceof HTMLDocument, window instanceof Window, document.body.ownerDocument === document);
    "#);
    let mut lines: Vec<_> = out.lines().collect();
    lines.retain(|line| !line.starts_with("promise: "));
    assert_eq!(
        lines,
        [
            "https://user@b.test/dir/x?a=1&b=2&c=%C3%A9+%26#h https://b.test #h a,b,c",
            "5 1",
            "DataCloneError",
            "aé👍 aGk= hi",
            "true 4 Test true true",
            "Hi you",
            "Hi|you",
            "T <p>Other</p> true 1",
            "0 0 1 1",
            "object true true true true",
            "186,120,22,191",
            "port 3",
            "message self https://a.test",
            "lost lost",
        ]
    );
}

#[test]
fn long_texts_are_taken_apart_from_the_front_quickly() {
    let out = js(r#"
        const long = 'word '.repeat(200000);
        const start = /^(\w+) /, other = /^x/, either = /^x|d w/, set = /^[(](x|y)|d (w)/, lines = /^d/m;
        // The same pattern works again and again.
        let count = 0;
        for (let rest = long.slice(0, 5000); rest; rest = rest.slice(5)) count += start.exec(rest)[1].length;
        console.log(count, start.lastIndex);
        // These also match further back.
        console.log(either.exec(long).index, set.exec(long)[2], lines.exec(long.replace('d', '\nd')).index);
        const begin = performance.now();
        for (let i = 0; i < 1000; i++) other.test(long);
        console.log(performance.now() - begin < 1000);
    "#);
    assert_eq!(out, "4000 0\n3 w 4\ntrue");
}

#[test]
fn old_scripts_can_read_the_last_match() {
    let page = Running::start(
        r#"<p id=p class="a b" style="color: red">Text</p>
        <script>
            const say = (...parts) => console.log(parts.join('|'));
            const last = () => [RegExp.lastMatch, RegExp.$1, RegExp.$2, RegExp.$9, RegExp.lastParen, RegExp.leftContext, RegExp.rightContext, RegExp.input];
            say('none', ...last());
            // Everything that looks for a pattern counts.
            /(\d+)\.(\d+)/.test('Browser 12.34 (old)'); say(...last());
            say(RegExp['$&'], RegExp['$+'], RegExp['$`'], RegExp["$'"], RegExp.$_);
            /b(x)?/.exec('abc'); say(...last());
            'one two'.match(/t(w)/); say(...last());
            'one two'.replace(/(\w)(\w)/g, ''); say(...last());
            'one two'.search(/(e)/); say(...last());
            'one,two'.split(/(,)/); say(...last());
            // What is not there is an empty text.
            /t(x)?/.test('two'); say(RegExp.$1 === '', RegExp.$2 === '', RegExp.lastParen === '');
            /w/.test('two'); say(RegExp.lastMatch, RegExp.lastParen === '');
            'one,two'.split(/(,)/);
            // One that finds nothing does not.
            /(z)/.test('one'); say(...last());
            // Neither does what the page's functions look for themselves, nor what is done with the result.
            const found = /(?<=o)(n)(e)/.exec('one');
            found.length = 0;
            p.innerHTML = '<b style="color: blue">Bold</b>'; p.style.background = 'red'; p.classList.add('c');
            p.firstChild.style.color; p.querySelector('b'); new Date('Dec 5, 2026 15:04'); getComputedStyle(p).color;
            new Intl.DateTimeFormat('en', { dateStyle: 'full' }).format(new Date()); new URL('/x?y=1', location.href).href;
            say(...last());
            // A function of the page that ours calls counts, and so does a long text.
            p.addEventListener('click', () => /(cl)(ick)/.test('a click')); p.click(); say(...last());
            /^(x)x*(y)/.exec('x'.repeat(600) + 'yz'); say(RegExp.$1, RegExp.$2, RegExp.lastMatch.length, RegExp.rightContext);
            RegExp.$1 = 'other'; RegExp.input = 7; say(RegExp.$1, RegExp.input, typeof RegExp.input);
            /(o)/y.test('ok'); say(RegExp.$1, RegExp.input, Object.keys(RegExp).length);
        </script>"#,
    );
    let log: Vec<_> = page.log.iter().map(|line| &line[5..]).collect();
    assert_eq!(
        log,
        [
            "none||||||||",
            "12.34|12|34||34|Browser | (old)|Browser 12.34 (old)",
            "12.34|34|Browser | (old)|Browser 12.34 (old)",
            "b|||||a|c|abc",
            "tw|w|||w|one |o|one two",
            "tw|t|w||w|one |o|one two",
            "e|e|||e|on| two|one two",
            ",|,|||,|one|two|one,two",
            "true|true|true",
            "w|true",
            ",|,|||,|one|two|one,two",
            "ne|n|e||e|o||one",
            "click|cl|ick||ick|a ||a click",
            "x|y|601|z",
            "x|7|string",
            "o|ok|0",
        ]
    );
}

#[test]
fn scripts_can_read_every_character_set() {
    let out = js(r#"
        const read = (label, bytes, options) => new TextDecoder(label, options).decode(new Uint8Array(bytes));
        console.log(read('Shift_JIS', [0x93, 0xfa, 0x96, 0x7b]), read(' koi8-r ', [0xc4, 0xc1]), read('latin1', [0xe9, 0x80]), read('utf-16be', [0x65, 0xe5]));
        const parts = new TextDecoder('euc-jp'); let text = '';
        for (const byte of [0xc6, 0xfc, 0xcb, 0xdc]) text += parts.decode(new Uint8Array([byte]), { stream: true }) + '.';
        console.log(text + parts.decode(), parts.encoding);
        const cut = new TextDecoder(); console.log(cut.decode(new Uint8Array([0xe2, 0x82]), { stream: true }) + cut.decode(), cut.decode(new Uint8Array([97])));
        const strict = new TextDecoder('utf-8', { fatal: true });
        try { strict.decode(new Uint8Array([0xff])) } catch (e) { console.log(e.name, strict.decode(new Uint8Array([98]))) }
        const marked = [0xef, 0xbb, 0xbf, 97]; console.log(read('utf-8', marked).length, read('utf-8', marked, { ignoreBOM: true }).length);
        try { new TextDecoder('nonsense') } catch (e) { console.log(e.name) }
        const reader = new FileReader(); reader.onload = () => console.log(reader.result); reader.readAsText(new Blob([new Uint8Array([0xc4, 0xc1])]), 'koi8-r');
    "#);
    let expected = [
        "日本 да é€ 日",
        ".日..本. euc-jp",
        "\u{fffd} a",
        "TypeError b",
        "1 2",
        "RangeError",
        "да",
    ];
    assert_eq!(out.lines().collect::<Vec<_>>(), expected);
}

#[test]
fn scripts_can_move_parts_of_drawings() {
    let log = js("
        const g = document.createElementNS('http://www.w3.org/2000/svg', 'g'), list = g.transform.baseVal;
        g.setAttribute('transform', 'translate(10 -2.5),rotate(90, 1, 1) scale(2)');
        console.log(list.numberOfItems, [...list].map((step) => step.type).join(), list.getItem(1).angle);
        const { a, b, e, f } = list.consolidate().matrix;
        console.log([a, b, e, f].map(Math.round).join(), g.getAttribute('transform').slice(0, 7));
        list.clear();
        const step = list.createSVGTransformFromMatrix(new DOMMatrix());
        list.appendItem(step); step.setTranslate(3, 4);
        console.log(g.getAttribute('transform'), list.numberOfItems, step.type === SVGTransform.SVG_TRANSFORM_TRANSLATE);
        try { list.removeItem(5); } catch (e) { console.log(e.name); }
    ");
    assert_eq!(
        log,
        "3 2,4,3 90\n0,2,12,-2 matrix(\ntranslate(3 4) 1 true\nIndexSizeError"
    );
}

#[test]
fn a_click_does_what_the_script_says() {
    let mut page = Running::start(
        "<div id=d style='cursor: pointer'><span>Card</span></div><button id=b>Count 0</button>
        <ul id=l><li>One<li>Two</ul><details><summary>More</summary>Inside</details><button id=t popovertarget=pop>Menu</button><div id=pop popover>Popped</div>
        <script>
            let n = 0;
            b.addEventListener('click', async () => { await null; b.textContent = `Count ${++n}`; });
            document.body.addEventListener('click', (e) => console.log(e.target.id || e.target.tagName, e.isTrusted));
        </script>",
    );
    page.click("Count 0");
    page.click("Count 1");
    assert!(page.text().contains("Count 2"), "{}", page.text());
    page.click("Card");
    page.click("More");
    assert!(page.text().contains("Inside"));
    assert!(!page.text().contains("Popped"));
    page.click("Menu");
    assert!(page.text().contains("Popped"));
    assert_eq!(
        page.log,
        [
            "log: b true",
            "log: b true",
            "log: d true",
            "log: SUMMARY true",
            "log: t true"
        ]
    );
}

#[test]
fn a_script_that_never_ends_is_stopped() {
    let page =
        Running::start("<p>Text<script>for (;;);</script><script>console.log('next')</script>");
    assert!(
        page.log
            .iter()
            .any(|line| line.contains("ran for too long")),
        "{:?}",
        page.log
    );
    assert!(page.log.contains(&"log: next".into()));
    assert!(page.text().contains("Text"));
}

#[test]
fn the_height_of_a_page_follows_what_boxes_cut_off() {
    let log = logged(
        "<div id=around><div id=box style='height:32px'><div style='height:3200px'>text</div></div></div><script>
        const heights = () => [document.documentElement.scrollHeight > 3000, around.scrollHeight > 3000, box.scrollHeight].join();
        console.log(heights());
        for (const value of ['hidden', 'visible', 'auto', '']) { box.style.overflow = value; console.log(heights()); }
        box.style.overflow = 'hidden'; heights(); box.firstChild.style.height = '6400px'; console.log(heights());
        </script>",
    );
    let (cut_off, shown) = ("false,false,3200", "true,true,3200");
    let last = "false,false,6400";
    assert_eq!(log, [shown, cut_off, shown, cut_off, shown, last]);
    // What is drawn anyway counts for the page, which has to be able to get there.
    let log = logged(
        "<div style='height:32px;overflow:auto'><div id=front style='position:relative;height:3200px'><br>text<p style='margin-top:3000px'>last</div></div><script>
        const height = () => document.documentElement.scrollHeight > 3000;
        console.log(height()); front.style.zIndex = 1; console.log(height()); front.style.position = 'absolute'; console.log(height());
        scrollTo(0, 2000); console.log(scrollY);
        front.style.position = 'relative'; console.log(height()); scrollTo(0, 2000); console.log(scrollY);
        </script>",
    );
    assert_eq!(log, ["false", "false", "true", "2000", "false", "0"]);
}

#[test]
fn nodes_that_nobody_needs_are_dropped() {
    let page = Running::start(
        "<div id=d></div><script>
            const kept = document.createElement('p'); kept.mark = 1; const inner = document.createElement('i'); inner.mark = 2; kept.append(inner);
            const holder = { inner }; let n = 0;
            const template = document.createElement('template'); template.innerHTML = '<b>t</b>'; const { content } = template;
            const fill = () => {
                for (let i = 0; i < 3000; i++) { const el = document.createElement('p'); el.innerHTML = '<b>x</b>'; d.append(el); el.onclick = () => el; }
                d.innerHTML = '';
                if (++n < 6) setTimeout(fill, 10); else setTimeout(() => {
                    console.log(holder.inner.parentNode.mark, holder.inner.mark, content.firstChild.textContent);
                    d.append(kept, content); console.log(d.innerHTML);
                });
            };
            fill();
        </script>",
    );
    assert_eq!(page.log, ["log: 1 2 t", "log: <p><i></i></p><b>t</b>"]);
}

#[test]
fn databases_work_until_the_page_is_closed() {
    let out = js(r#"
        const wait = (request) => new Promise((resolve, reject) => { request.onsuccess = () => resolve(request.result); request.onerror = () => reject(request.error); });
        const over = (tx) => new Promise((resolve) => { tx.oncomplete = () => resolve('complete'); tx.onabort = () => resolve('abort'); });
        (async () => {
            const opening = indexedDB.open('d', 2);
            opening.onupgradeneeded = (e) => {
                console.log('upgrade', e.oldVersion, e.newVersion, opening instanceof IDBOpenDBRequest);
                const store = opening.result.createObjectStore('people', { keyPath: 'id', autoIncrement: true });
                store.createIndex('name', 'name', { unique: true }); store.createIndex('tags', 'tags', { multiEntry: true });
                opening.result.createObjectStore('plain');
            };
            const db = await wait(opening);
            console.log(db.version, [...db.objectStoreNames].join(), db instanceof IDBDatabase);
            let tx = db.transaction(['people', 'plain'], 'readwrite'), people = tx.objectStore('people');
            const ids = await Promise.all([{ name: 'Bo', tags: ['x', 'y'] }, { name: 'Al', tags: ['y'] }, { name: 'Cy', id: 9 }].map((p) => wait(people.add(p))));
            tx.objectStore('plain').put({ n: 1 }, [1, 'a']); tx.objectStore('plain').put('two', new Date(5));
            console.log(ids.join(), await over(tx));
            tx = db.transaction('people'); people = tx.objectStore('people');
            console.log((await wait(people.get(1))).name, (await wait(people.index('name').getAll())).map((p) => p.name).join(), (await wait(people.index('tags').getAllKeys('y'))).join(), await wait(people.count(IDBKeyRange.lowerBound(1, true))));
            const seen = []; const cursor = people.index('name').openCursor(null, 'prev');
            await new Promise((resolve) => { cursor.onsuccess = () => { const c = cursor.result; if (!c) return resolve(); seen.push(c.key + c.primaryKey); c.continue(); }; }); console.log(seen.join());
            console.log((await wait(db.transaction('plain').objectStore('plain').getAllKeys())).map((k) => k.constructor.name).join());
            tx = db.transaction('people', 'readwrite'); const again = tx.objectStore('people').add({ name: 'Al' });
            tx.onerror = (e) => console.log('heard', e.target === again); console.log(await over(tx), tx.error.name);
            tx = db.transaction('people', 'readwrite'); tx.objectStore('people').delete(1); tx.objectStore('people').put({ id: 2, name: 'Al2' }); const end = over(tx); await wait(tx.objectStore('people').count()); tx.abort();
            console.log(await end, await wait(db.transaction('people').objectStore('people').count()));
            try { db.transaction('people').objectStore('people').put({}) } catch (e) { console.log(e.name) }
            try { db.transaction('none') } catch (e) { console.log(e.name) }
            db.onversionchange = () => { console.log('close'); db.close(); };
            const next = indexedDB.open('d', 3); next.onupgradeneeded = () => next.transaction.objectStore('people').deleteIndex('tags');
            console.log((await wait(next)).version, await wait(indexedDB.open('d', 1)).catch((e) => e.name), indexedDB.cmp([1], [1, 2]));
            next.result.close(); await wait(indexedDB.deleteDatabase('d')); console.log((await indexedDB.databases()).length);
        })().catch((e) => console.log('failed', e.message, e.stack));
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "upgrade 0 2 true",
            "2 people,plain true",
            "1,2,9 complete",
            "Bo Al,Bo,Cy 1,2 2",
            "Cy9,Bo1,Al2",
            "Date,Array",
            "heard true",
            "abort ConstraintError",
            "abort 3",
            "ReadOnlyError",
            "NotFoundError",
            "close",
            "3 VersionError -1",
            "0",
        ]
    );
}

#[test]
fn databases_outlast_the_page() {
    let temp = Temp::new("js-db");
    // All kinds of values and keys, each with a name that says what it should be.
    let values = r#"
        const loop = { name: 'loop', list: [1, , 3] }; loop.self = loop; loop.list.push(loop.list); loop.list.extra = 'more';
        const buffer = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]).buffer;
        const values = {
            text: 'ä "\ud83d\ude00" \ud800 </p>', numbers: [0, -0, 1.5, -1e300, NaN, -Infinity], simple: [true, false, null, undefined, 12345678901234567890n],
            tagged: ['a', ['u'], ['n', 'NaN'], []], object: { __proto__x: 1, '': { a: { b: [] } }, 5: 'five', undefined }, loop,
            date: [new Date(1e12), new Date(NaN)], pattern: /a"\/b/gi, map: new Map([[{ a: 1 }, new Set([1, 'b'])], ['k', new Map()]]),
            views: [buffer, new Uint16Array(buffer, 2, 2), new DataView(buffer, 1, 3), new Float64Array([0.5])], boxed: [Object('s'), Object(1), Object(false)],
            error: new RangeError('far', { cause: new Date(3) }), files: [new Blob(['one'], { type: 'text/x' }), new File(['two', new Uint8Array([0, 255])], 'n.txt', { type: 'a/b', lastModified: 7 })],
        };
        const keys = [-Infinity, -5, 0, 1.5, 12, new Date(-1), new Date(20), '', 'a', 'a b', 'b"', '\ud800', new Uint8Array([]).buffer, new Uint8Array([1, 2]).buffer, [], ['a', [1, new Date(5)]], ['b']];
        const shown = (v, seen = []) => {
            if (typeof v === 'string') return JSON.stringify(v);
            if (typeof v === 'bigint') return `${v}n`; if (Object.is(v, -0)) return '-0'; if (typeof v !== 'object' || v === null) return String(v);
            if (seen.includes(v)) return `^${seen.indexOf(v)}`; seen.push(v);
            const kind = v.constructor.name, inner = (all) => `${kind}(${all.map((x) => shown(x, seen)).join()})`;
            if (v instanceof Date || v instanceof RegExp || Object(v.valueOf()) !== v.valueOf()) return `${kind}:${v}`;
            if (v instanceof ArrayBuffer) return `${kind}:${new Uint8Array(v)}`; if (ArrayBuffer.isView(v)) return `${kind}:${v.byteOffset},${v.byteLength},${new Uint8Array(v.buffer)}`;
            if (v instanceof Map) return inner([...v].flat()); if (v instanceof Set) return inner([...v]); if (v instanceof Error) return `${kind}:${v.message},${shown(v.cause, seen)}`;
            if (v instanceof Blob) return `${kind}:${v.size},${v.type},${v.name},${v.lastModified}`;
            return `${kind}{${v.length},${Object.keys(v).map((k) => `${k}:${shown(v[k], seen)}`)}}`;
        };
    "#;
    let first = Running::with_databases(
        &format!(
            "{values}start(async () => {{
                Array.prototype.toJSON = () => 'never do this';
                const db = await open(3, (db) => {{ db.createObjectStore('values').createIndex('name', 'name'); db.createObjectStore('keys'); db.createObjectStore('counted', {{ keyPath: 'a.id', autoIncrement: true }}); }});
                const tx = db.transaction(['values', 'keys', 'counted'], 'readwrite');
                for (const name in values) tx.objectStore('values').put(values[name], name);
                for (const key of [...keys].reverse()) tx.objectStore('keys').put(shown(key), key);
                for (let i = 0; i < 12; i++) tx.objectStore('counted').put({{ n: i }});
                console.log(await over(tx));
            }});"
        ),
        &temp,
    );
    assert_eq!(first.log, ["log: complete"]);
    let second = Running::with_databases(
        &format!(
            "{values}start(async () => {{
                console.log(JSON.stringify(await indexedDB.databases()));
                const db = await wait(indexedDB.open('d')), tx = db.transaction([...db.objectStoreNames], 'readwrite');
                const store = tx.objectStore('values');
                for (const name in values) {{ const got = shown(await wait(store.get(name))), wanted = shown(values[name]); if (got !== wanted) console.log(name, got, wanted); }}
                const all = await wait(tx.objectStore('keys').getAllKeys()), names = await wait(tx.objectStore('keys').getAll());
                console.log(await wait(store.count()), all.map((k) => shown(k)).join() === names.join(), all.length, names.indexOf('Date:' + new Date(20)), names.at(-1));
                const loop = await wait(store.index('name').get('loop')); console.log(loop.self === loop, loop.list[3] === loop.list, 1 in loop.list, await (await wait(store.get('files')))[1].text());
                const counted = tx.objectStore('counted');
                console.log(await wait(counted.put({{}})), (await wait(counted.getAllKeys())).join(), counted.keyPath, counted.autoIncrement, [...store.indexNames].join());
                counted.delete(IDBKeyRange.bound(2, 12)); tx.objectStore('keys').clear(); console.log(await over(tx));
            }});"
        ),
        &temp,
    );
    assert_eq!(
        second.log,
        [
            r#"log: [{"name":"d","version":3}]"#,
            r#"log: 13 true 17 6 Array{1,0:"b"}"#,
            "log: true true false two\0\u{fffd}",
            "log: 13 1,2,3,4,5,6,7,8,9,10,11,12,13 a.id true name",
            "log: complete",
        ]
    );
    let third = Running::with_databases(
        "start(async () => {
            const db = await wait(indexedDB.open('d')), tx = db.transaction([...db.objectStoreNames]);
            console.log((await wait(tx.objectStore('counted').getAllKeys())).join(), await wait(tx.objectStore('keys').count()), await wait(tx.objectStore('values').count()));
            db.close(); await wait(indexedDB.deleteDatabase('d')); console.log((await indexedDB.databases()).length, await navigator.storage.persisted(), (await navigator.storage.estimate()).usage);
        });",
        &temp,
    );
    assert_eq!(third.log, ["log: 1,13 0 13", "log: 0 true 0"]);
}

#[test]
fn databases_only_keep_what_was_completed() {
    let temp = Temp::new("js-db-abort");
    let page = Running::with_databases(
        "start(async () => {
            const db = await open(1, (db) => db.createObjectStore('s', { autoIncrement: true }));
            const put = (value, key) => { const tx = db.transaction('s', 'readwrite'); tx.objectStore('s').put(value, key); return tx; };
            console.log(await over(put('good', 'a')));
            const stopped = put('bad', 'a'), end = over(stopped); stopped.objectStore('s').add('bad').onsuccess = () => stopped.abort(); console.log(await end);
            const large = new Uint8Array(400_000), one = over(put(large, 'l1')), two = over(put(large, 'l2')), three = over(put(large, 'l3'));
            console.log(await one, '|', await two, '|', await three, '|', await over(put(new Uint8Array(2_000_000), 'l4')));
            console.log((await wait(db.transaction('s').objectStore('s').getAllKeys())).join());
            db.close(); const failed = open(2, (db, tx) => { db.deleteObjectStore('s'); db.createObjectStore('new'); tx.abort(); }); console.log(await failed.catch((e) => e.name));
            const next = await open(3, (db, tx, old) => { console.log(old, [...db.objectStoreNames].join()); db.createObjectStore('t').put(1, 1); db.deleteObjectStore('t'); db.createObjectStore('t').put(2, 2); tx.objectStore('s').delete('l1'); });
            console.log(await over(next.transaction('s', 'readwrite')));
            const later = next.transaction('t', 'readwrite'); later.objectStore('t').put('not yet', 3);
            await new Promise(() => {});
        });",
        &temp,
    );
    assert_eq!(
        page.log,
        [
            "log: complete",
            "log: abort undefined",
            "log: complete | complete | abort QuotaExceededError | abort QuotaExceededError",
            "log: a,l1,l2",
            "log: AbortError",
            "log: 1 s",
            "log: complete",
        ]
    );
    let page = Running::with_databases(
        "start(async () => {
            const db = await wait(indexedDB.open('d')), tx = db.transaction(['s', 't'], 'readwrite');
            console.log(db.version, await wait(tx.objectStore('s').get('a')), (await wait(tx.objectStore('s').getAllKeys())).join(), (await wait(tx.objectStore('t').getAllKeys())).join(), await wait(tx.objectStore('s').add('b')));
        });",
        &temp,
    );
    assert_eq!(page.log, ["log: 3 good a,l2 2,3 1"]);
}

#[test]
fn pages_share_their_databases() {
    let temp = Temp::new("js-db-share");
    let mut one = Running::with_databases(
        "let db; const show = async () => { try { const tx = db.transaction('s'); console.log((await wait(tx.objectStore('s').getAll())).join()); } catch (e) { console.log(e.name); } };
        const add = async () => { try { const tx = db.transaction('s', 'readwrite'); tx.objectStore('s').add('one'); console.log(await over(tx)); } catch (e) { console.log(e.name); } };
        document.write('<button onclick=show()>Show</button><button onclick=add()>Add</button>');
        start(async () => { db = await open(1, (db) => db.createObjectStore('s', { autoIncrement: true }).add('first')); db.onclose = () => console.log('closed'); show(); });",
        &temp,
    );
    let other = |script: &str| {
        let script = format!("start(async () => {{ {script}; console.log('done'); }});");
        assert_eq!(
            Running::with_databases(&script, &temp).log,
            ["log: done"],
            "{script}"
        );
    };
    other(
        "const db = await wait(indexedDB.open('d')), tx = db.transaction('s', 'readwrite'); tx.objectStore('s').add('two'); tx.objectStore('s').delete(1); await over(tx)",
    );
    one.click("Add");
    one.click("Show");
    // A new version does not wait for pages that are not on screen.
    other("(await open(2, (db, tx) => tx.objectStore('s').createIndex('i', 'i'))).close()");
    one.click("Show");
    one.click("Add");
    assert_eq!(
        one.log,
        [
            "log: first",
            "log: complete",
            "log: two,one",
            "log: closed",
            "log: AbortError",
            "log: InvalidStateError",
        ]
    );
}

#[test]
fn hidden_pages_do_not_hold_up_others() {
    let temp = Temp::new("js-db-hidden");
    let mut one = Running::with_databases(
        "let db, isBack = false;
        document.onvisibilitychange = () => { console.log(document.visibilityState); isBack = !document.hidden; };
        const hold = () => {
            const tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s'), again = () => { if (!isBack) s.count().onsuccess = again; };
            s.put('one', 1).onsuccess = () => { console.log('holding'); again(); };
            over(tx).then(async (end) => console.log(end, await wait(db.transaction('s').objectStore('s').get(1))));
        };
        document.write('<button onclick=hold()>Hold</button>');
        start(async () => { db = await open(1, (db) => db.createObjectStore('s')); });",
        &temp,
    );
    let until = |page: &mut Running, line: &str| {
        while page.log.last().is_none_or(|last| last != line) {
            page.next();
        }
    };
    let button = one.find("Hold");
    one.tell(ToPage::Click(button));
    until(&mut one, "log: holding");
    one.tell(ToPage::Shown(false));
    until(&mut one, "log: hidden");
    let two = Running::with_databases(
        "start(async () => {
            const db = await wait(indexedDB.open('d')), begin = performance.now(), tx = db.transaction('s', 'readwrite');
            tx.objectStore('s').put('two', 1); console.log(await over(tx), performance.now() - begin < 1500);
        });",
        &temp,
    );
    assert_eq!(two.log, ["log: complete true"]);
    one.tell(ToPage::Shown(true));
    until(&mut one, "log: abort AbortError two");
}

#[test]
fn components_keep_their_inside_to_themselves() {
    let out = js(r#"
        const host = document.createElement('div'); host.id = 'host'; document.body.append(host);
        const root = host.attachShadow({ mode: 'open' }); root.innerHTML = '<b class=in id=in>in</b><i id=p>other</i>';
        const all = (list) => [...list].map((e) => e.id || e.localName).join();
        console.log(all(document.querySelectorAll('b')), all(root.querySelectorAll('*')), document.querySelector('.in'), document.getElementById('in'), root.getElementById('in').id);
        console.log(document.getElementById('p').localName, all(host.querySelectorAll('*')), root.querySelector('b').closest('div'), all(document.querySelectorAll(':not(p, b, script, html, head, body, style)')));
        console.log(document.getElementsByTagName('i').length, host.shadowRoot.contains(root.firstChild), document.contains(root.firstChild));
        const button = document.createElement('button'); button.popoverTargetElement = host; console.log(button.popoverTargetElement === host, button.getAttribute('popovertarget') === '');
    "#);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "b in,p null null in",
            "p  null host",
            "0 true false",
            "true true",
        ]
    );
}

#[test]
fn components_show_their_own_content_only_where_they_want_it() {
    let page = Running::start(
        r#"<p>[<time-ago>Oct 3 <b>old</b></time-ago>] [<a-card>Text</a-card>] [<not-yet>Wait</not-yet>] [<no-script>Fine</no-script>]</p>
        <script>
            const define = (name, html) => customElements.define(name, class extends HTMLElement {
                connectedCallback() { this.attachShadow({ mode: 'open' }).innerHTML = html; }
            });
            define('time-ago', '<style>i { color: red }</style><i>2 months ago</i>');
            define('a-card', '<b>Card: </b><slot></slot>');
            define('not-yet', '<style>i { color: red }</style>');
            console.log(document.querySelector('time-ago').textContent, document.querySelector('time-ago').attributes.length);
        </script>"#,
    );
    let text = page.text();
    let line = text.lines().find(|line| line.contains("months")).unwrap();
    assert!(line.contains("[2 months ago]"), "{line}");
    assert!(line.contains("Text") && line.contains("Card:"), "{line}");
    assert!(text.contains("[Wait]") && text.contains("[Fine]"), "{text}");
    assert_eq!(page.log, ["log: Oct 3 old 0"]);
}

#[test]
fn ads_stay_hidden_whatever_scripts_do() {
    let mut page = Running::start(
        r#"<style>p:has(> .sold) { display: none }</style>
        <p class=an-ad style="display: block !important">Ad 1</p><p id=a>Text <b>new</b></p><p id=b>More <b class=sold>old</b></p>
        <button onclick="document.querySelector('#a b').className = 'sold'; document.querySelector('#b b').className = ''">Go</button>
        <script>
            const ad = document.createElement('div'); ad.className = 'an-ad'; ad.textContent = 'Ad 2'; document.body.append(ad);
            console.log(ad.offsetHeight, getComputedStyle(ad).display);
        </script>"#,
    );
    assert_eq!(page.log, ["log: 0 none"]);
    let text = page.text();
    assert!(text.contains("Text new"), "{text}");
    assert!(!text.contains("Ad") && !text.contains("More"), "{text}");
    // What an element holds can also change how it looks itself.
    page.click("Go");
    let text = page.text();
    assert!(
        text.contains("More old") && !text.contains("Text"),
        "{text}"
    );
}

/// What a page has wanted from its connections since the last time.
fn wanted(page: &mut Running) -> Vec<String> {
    page.catch_up();
    let said = std::mem::take(&mut page.said);
    let said = said.into_iter().map(|message| match message {
        FromPage::Connect(Connect { id, url, protocols }) => {
            format!("{id} connect {url} {}", protocols.join(","))
        }
        FromPage::Listen(Listen {
            id,
            url,
            credentials,
            last,
        }) => format!("{id} listen {url} {credentials:?} {last}"),
        FromPage::Transmit { id, message } => format!("{id} send {message:?}"),
        FromPage::HangUp { id, goodbye } => format!("{id} end {goodbye:?}"),
        FromPage::Heard { id, bytes } => format!("{id} heard {bytes}"),
        FromPage::Fetch(fetch) => format!("{} fetch {}", fetch.id, fetch.url),
        FromPage::Cancel(id) => format!("{id} cancel"),
        _ => "something else".into(),
    });
    said.collect()
}

#[test]
fn scripts_talk_to_servers_that_stay() {
    let mut page = Running::start(
        "<script>const say = (...all) => console.log(...all);
        const ws = new WebSocket('/live?a', ['x', 'y']); ws.binaryType = 'arraybuffer';
        try { ws.send('early') } catch (e) { say(e.name) }
        ws.onopen = () => { say('open', ws.readyState, ws.protocol, ws.url);
            ws.send('h\u{e9}\\ud800'); ws.send(new Uint8Array([1, 2, 3]).subarray(1)); ws.send(new Blob(['b'])); ws.send(5);
            say(ws.bufferedAmount) };
        ws.addEventListener('message', (e) => say(typeof e.data === 'string' ? e.data : new Uint8Array(e.data).join(), e.origin, ws.bufferedAmount));
        ws.onclose = (e) => say('close', e.code, e.reason, e.wasClean, ws.readyState);
        ws.onerror = () => say('error');
        const end = () => { ws.close(3001, 'bye'); say(ws.readyState); ws.close(); ws.send('late'); say(ws.bufferedAmount) }</script>",
    );
    assert_eq!(wanted(&mut page), ["1 connect wss://a.test/live?a x,y"]);
    let tell = |page: &mut Running, news| page.tell(ToPage::Socket { id: 1, news });
    tell(&mut page, SocketNews::Open("y".into()));
    assert_eq!(
        wanted(&mut page),
        [
            "1 send Text(\"h\u{e9}\u{fffd}\")",
            "1 send Bytes([2, 3])",
            "1 send Bytes([98])",
            "1 send Text(\"5\")",
        ]
    );
    tell(&mut page, SocketNews::Sent(6));
    tell(
        &mut page,
        SocketNews::Message(SocketMessage::Text("one".into())),
    );
    tell(
        &mut page,
        SocketNews::Message(SocketMessage::Bytes(vec![7, 8])),
    );
    let goodbye = Goodbye {
        code: None,
        reason: String::new(),
    };
    tell(&mut page, SocketNews::Closed(goodbye));
    // Nothing comes after that.
    tell(
        &mut page,
        SocketNews::Message(SocketMessage::Text("two".into())),
    );
    assert_eq!(wanted(&mut page), [""; 0]);
    let log = page.log.iter().map(|line| line.trim_start_matches("log: "));
    assert_eq!(
        log.collect::<Vec<_>>(),
        [
            "InvalidStateError",
            "open 1 y wss://a.test/live?a",
            "10",
            "one wss://a.test 4",
            "7,8 wss://a.test 4",
            "close 1005  true 3",
        ]
    );
}

#[test]
fn scripts_can_end_their_connections() {
    let mut page = Running::start(
        "<button id=b>End</button><script>const all = {};
        for (const name of ['open', 'waiting', 'lost', 'full']) {
            const ws = all[name] = new WebSocket('ws://b.test/' + name);
            for (const type of ['open', 'message', 'error', 'close']) ws.addEventListener(type, (e) => console.log(name, type, e.code ?? '', ws.readyState));
        }
        b.onclick = () => { for (const ws of Object.values(all)) if (ws !== all.lost) ws.close(3001, 'bye'); console.log(all.open.readyState, all.waiting.readyState) };
        all.full.onopen = () => { const much = new Uint8Array(40 << 20); all.full.send(much); all.full.send(much); console.log('full', all.full.readyState, all.full.bufferedAmount >> 20) };
        </script>",
    );
    assert_eq!(wanted(&mut page).len(), 4);
    let tell = |page: &mut Running, id, news| page.tell(ToPage::Socket { id, news });
    tell(&mut page, 1, SocketNews::Open(String::new()));
    tell(&mut page, 3, SocketNews::Lost("no reason".into()));
    tell(&mut page, 4, SocketNews::Open(String::new()));
    let said = wanted(&mut page);
    let said: Vec<_> = said
        .iter()
        .map(|line| &line[..line.len().min(20)])
        .collect();
    assert_eq!(said, ["4 send Bytes([0, 0, ", "4 end None"]);
    page.click("End");
    let end = r#"Some(Goodbye { code: Some(3001), reason: "bye" })"#;
    assert_eq!(
        wanted(&mut page),
        [format!("1 end {end}"), "2 end None".into()]
    );
    // It is too late for these.
    tell(
        &mut page,
        1,
        SocketNews::Message(SocketMessage::Text("x".into())),
    );
    tell(&mut page, 2, SocketNews::Open(String::new()));
    let goodbye = Goodbye {
        code: Some(3001),
        reason: "bye".into(),
    };
    tell(&mut page, 1, SocketNews::Closed(goodbye));
    wanted(&mut page);
    let log = page.log.iter().map(|line| line.trim_start_matches("log: "));
    let log: Vec<_> = log.filter(|line| !line.starts_with("WebSocket")).collect();
    assert_eq!(
        log,
        [
            "open open  1",
            "lost error  3",
            "lost close 1006 3",
            "full open  1",
            "full 2 40",
            "full error  3",
            "full close 1006 3",
            "2 2",
            "waiting error  3",
            "waiting close 1006 3",
            "open close 3001 3",
        ]
    );
}

#[test]
fn servers_do_not_get_ahead_of_scripts() {
    let mut page = Running::start(
        "<p id=p></p><script>let n = 0; const ws = new WebSocket('/'); ws.onmessage = () => { p.textContent = `${++n} came` }</script>",
    );
    wanted(&mut page);
    let tell = |page: &mut Running, news| page.tell(ToPage::Socket { id: 1, news });
    tell(&mut page, SocketNews::Open(String::new()));
    let part = SocketMessage::Text("x".repeat(MOST_UNHEARD / 8));
    for _ in 0..5 {
        tell(&mut page, SocketNews::Message(part.clone()));
    }
    // It says so from time to time, and never more than it has got.
    let two = 2 * part.weight();
    assert_eq!(
        wanted(&mut page),
        [format!("1 heard {two}"), format!("1 heard {two}")]
    );
    assert!(page.text().contains("5 came"));
}

#[test]
fn wrong_connections_are_refused() {
    let out = js(r#"
        const wrong = (...all) => { try { new WebSocket(...all); return 'fine' } catch (e) { return e.name } };
        console.log(wrong(), wrong('ftp://a.test/'), wrong('ws://'), wrong('ws://a.test/#x'), wrong('/', ['a', 'a']), wrong('/', 'a b'), wrong('/', ''), wrong('/', ['']));
        console.log(wrong('live'), wrong('http://a.test/'), wrong('/', []), wrong('/', 'soap'), wrong('/', undefined));
        const ws = new WebSocket('/');
        const close = (...all) => { try { ws.close(...all); return ws.readyState } catch (e) { return e.name } };
        console.log(close(999), close(1001), close(2999), close(5000), close(3000, 'é'.repeat(62)), close(3000, 'é'.repeat(61)), close(1));
        console.log(WebSocket.OPEN, ws.CLOSED, WebSocket.length, String(ws), Object.keys(ws).length, 'onmessage' in WebSocket.prototype, ws.binaryType);
    "#);
    assert_eq!(
        out.lines().take(4).collect::<Vec<_>>(),
        [
            "TypeError SyntaxError SyntaxError SyntaxError SyntaxError SyntaxError SyntaxError SyntaxError",
            "fine fine fine fine fine",
            "InvalidAccessError InvalidAccessError InvalidAccessError InvalidAccessError SyntaxError 2 InvalidAccessError",
            "1 3 1 [object WebSocket] 0 true blob",
        ]
    );
}

#[test]
fn scripts_listen_to_servers() {
    let mut page = Running::start(
        "<script>const say = (...all) => console.log(...all);
        const es = new EventSource('/live', { withCredentials: true });
        es.onopen = () => say('open', es.readyState);
        es.onmessage = (e) => say('message', e.data, e.lastEventId, e.origin, e instanceof MessageEvent);
        es.addEventListener('add', (e) => { say('add', JSON.stringify(e.data)); if (e.data === 'end') { es.close(); say(es.readyState) } });
        es.onerror = () => say('error', es.readyState);
        const wrong = (...all) => { try { new EventSource(...all); return 'fine' } catch (e) { return e.name } };
        say(es.url, es.withCredentials, wrong(), wrong('http://'), EventSource.CLOSED, es.OPEN, String(es), Object.keys(es).length)</script>",
    );
    let tell = |page: &mut Running, id, news| page.tell(ToPage::Socket { id, news });
    let say = |page: &mut Running, id, text: &str| {
        let bytes = SocketMessage::Bytes(text.into());
        page.tell(ToPage::Socket {
            id,
            news: SocketNews::Message(bytes),
        });
    };
    let url = "https://a.test/live";
    assert_eq!(wanted(&mut page), [format!("1 listen {url} Always ")]);
    // The address that it came from in the end is the one that counts.
    tell(&mut page, 1, SocketNews::Open("https://b.test/x".into()));
    say(
        &mut page,
        1,
        "retry: 1\n\ndata: one\nid: 1\n\nevent: add\nda",
    );
    say(&mut page, 1, "ta: a\ndata: b\n\nid: 2\n\ndata: lost");
    assert_eq!(wanted(&mut page), [""; 0]);
    // It connects again after a while, and says where to go on.
    tell(&mut page, 1, SocketNews::Closed(Goodbye::default()));
    while page.said.is_empty() {
        page.next();
    }
    assert_eq!(wanted(&mut page), [format!("2 listen {url} Always 2")]);
    say(&mut page, 1, "data: too late\n\n");
    tell(&mut page, 2, SocketNews::Open(url.into()));
    say(
        &mut page,
        2,
        "data: two\n\nevent: add\ndata: end\n\ndata: more\n\n",
    );
    assert_eq!(wanted(&mut page), ["2 end None"]);
    assert_eq!(
        page.log
            .iter()
            .map(|line| line.trim_start_matches("log: "))
            .collect::<Vec<_>>(),
        [
            "https://a.test/live true TypeError SyntaxError 2 1 [object EventSource] 0",
            "open 1",
            "message one 1 https://b.test true",
            r#"add "a\nb""#,
            "error 0",
            "open 1",
            "message two 2 https://a.test true",
            r#"add "end""#,
            "2",
        ]
    );
}

#[test]
fn scripts_give_up_on_servers_that_refuse() {
    let mut page = Running::start(
        "<script>const all = ['/a', '/b', '/c'].map((url) => {
            const es = new EventSource(url); es.onerror = () => { console.log(url, es.readyState); if (url === '/c') es.close() }; return es });</script>",
    );
    assert_eq!(wanted(&mut page).len(), 3);
    let tell = |page: &mut Running, id, news| page.tell(ToPage::Socket { id, news });
    tell(&mut page, 1, SocketNews::Refused("no".into()));
    tell(&mut page, 2, SocketNews::Open("https://a.test/b".into()));
    let endless = vec![b'x'; crate::net::MAX_BODY + 1];
    tell(
        &mut page,
        2,
        SocketNews::Message(SocketMessage::Bytes(endless)),
    );
    tell(&mut page, 3, SocketNews::Lost("gone".into()));
    assert_eq!(wanted(&mut page), ["2 end None"]);
    let log = page.log.iter().filter(|line| line.starts_with("log: "));
    assert_eq!(
        log.collect::<Vec<_>>(),
        ["log: /a 2", "log: /b 2", "log: /c 0"]
    );
}

/// Runs a script that asks for `/parts` first, and tells it these parts of the answer.
fn with_parts(script: &str, all: Vec<More>) -> Running {
    let mut page = Running::start(&format!(
        "<p id=p></p><script>const say = (...all) => console.log(...all);
        const text = (part) => new TextDecoder().decode(part); (async () => {{ {script} }})()</script>"
    ));
    for more in all {
        page.tell(ToPage::More { id: 1, more });
        page.catch_up();
    }
    page
}

fn part(text: &str) -> More {
    More::Part(text.into())
}

#[test]
fn scripts_read_answers_while_they_arrive() {
    let run = |script: &str, all: Vec<More>| {
        let mut page = with_parts(script, all);
        let mut log = page.log.clone();
        for line in &mut log {
            *line = line.trim_start_matches("log: ").to_owned();
        }
        // What the page has asked for is known.
        let mut said = wanted(&mut page);
        said.retain(|line| !line.contains("fetch"));
        log.extend(said);
        log
    };
    let abc = || vec![part("ab"), part("c"), More::End];
    let read = "const r = await fetch('/parts'); say(r.status, r.bodyUsed);";
    let each =
        format!("{read} for await (const part of r.body) say(text(part)); say('end', r.bodyUsed)");
    assert_eq!(run(&each, Vec::new()), ["200 false"]);
    assert_eq!(run(&each, vec![part("ab")]), ["200 false", "ab"]);
    assert_eq!(run(&each, abc()), ["200 false", "ab", "c", "end true"]);
    // Parts can end in the middle of a letter.
    let halves = vec![
        More::Part(vec![b'a', 0xc3]),
        More::Part(vec![0xa9]),
        More::End,
    ];
    assert_eq!(
        run("say(await (await fetch('/parts')).text())", halves),
        ["aé"]
    );
    let json = vec![part("[1,"), part("2]"), More::End];
    assert_eq!(
        run("say((await (await fetch('/parts')).json())[1])", json),
        ["2"]
    );
    // Whoever comes late gets everything in one piece.
    let late = "const r = await fetch('/parts'), reader = r.body.getReader(); p.innerHTML = '<button>Read</button>';
        p.onclick = async () => { for (let i = 0; i < 2; i++) { const { value, done } = await reader.read(); say(value && text(value), done) } }";
    let mut page = with_parts(late, abc());
    page.click("Read");
    assert_eq!(page.log, ["log: abc false", "log: undefined true"]);

    // Both copies can be read, one after the other.
    let copy = "const r = await fetch('/parts'), s = r.clone(); say(await r.text(), await s.text(), r.bodyUsed);
        try { r.clone() } catch (e) { say(e.name) }";
    assert_eq!(run(copy, abc()), ["abc abc true", "TypeError"]);
    let piped = "for await (const part of (await fetch('/parts')).body.pipeThrough(new TextDecoderStream())
        .pipeThrough(new TransformStream({ transform(part, out) { for (const letter of part) out.enqueue(letter) }, flush(out) { out.enqueue('.') } }))) say(part)";
    assert_eq!(run(piped, abc()), ["a", "b", "c", "."]);

    // What was read is good, even if the rest never comes.
    let broken = || vec![part("ab"), More::Lost("gone".into())];
    let careful = format!("try {{ {each} }} catch (e) {{ say(e.name, e.message.split(': ')[1]) }}");
    assert_eq!(
        run(&careful, broken()),
        ["200 false", "ab", "TypeError gone"]
    );
    let text = "await (await fetch('/parts')).text().catch((e) => say(e.name))";
    assert_eq!(run(text, broken()), ["TypeError"]);
}

#[test]
fn scripts_can_stop_an_answer() {
    let run = |script: &str| {
        let mut page = with_parts(script, vec![part("ab"), part("c")]);
        let mut all = page.log.clone();
        all.extend(
            wanted(&mut page)
                .into_iter()
                .filter(|line| !line.contains("fetch")),
        );
        all
    };
    let read = "const stop = new AbortController(); const r = await fetch('/parts', { signal: stop.signal });";
    assert_eq!(
        run(&format!(
            "{read} const reader = r.body.getReader(); say(text((await reader.read()).value)); setTimeout(() => stop.abort()); await reader.read().catch((e) => say(e.name))"
        )),
        ["log: ab", "log: AbortError", "1 cancel"]
    );
    assert_eq!(
        run(&format!(
            "{read} setTimeout(() => stop.abort(), 200); await r.text().catch((e) => say(e.name))"
        )),
        ["log: AbortError", "1 cancel"]
    );
    assert_eq!(
        run(&format!(
            "{read} for await (const part of r.body) {{ say(text(part)); break }}"
        )),
        ["log: ab", "1 cancel"]
    );
    // This has to get from one end to the other, although nothing arrives any more.
    let piped = "const reader = r.body.pipeThrough(new TextDecoderStream()).pipeThrough(new TransformStream()).getReader();";
    assert_eq!(
        run(&format!(
            "{read} {piped} say((await reader.read()).value, (await reader.read()).value); reader.read().then(({{ done }}) => say(done)); setTimeout(() => reader.cancel())"
        )),
        ["log: ab c", "log: true", "1 cancel"]
    );
    assert_eq!(
        run(
            "const xhr = new XMLHttpRequest(); xhr.open('GET', '/parts'); xhr.onprogress = () => { say(xhr.responseText); xhr.abort(); say(xhr.readyState) }; xhr.onabort = () => say('stopped', xhr.readyState, xhr.status); xhr.send()"
        ),
        ["log: ab", "log: stopped 4 0", "log: 0", "1 cancel"]
    );
}

#[test]
fn requests_of_the_old_kind_also_show_what_has_arrived() {
    let script = "const xhr = new XMLHttpRequest(); xhr.open('GET', '/parts');
        for (const type of ['readystatechange', 'progress', 'load', 'error', 'loadend']) xhr.addEventListener(type, (e) =>
            say(type, xhr.readyState, xhr.status, type.startsWith('l') || type === 'progress' ? `${e.loaded}/${e.total}` : '', JSON.stringify(xhr.response)));
        xhr.send()";
    let log = |all: Vec<More>| {
        let page = with_parts(script, all);
        let log = page
            .log
            .iter()
            .map(|line| line.trim_start_matches("log: ").to_owned());
        log.collect::<Vec<_>>()
    };
    let start = [
        r#"readystatechange 2 200  """#,
        r#"readystatechange 3 200  "ab""#,
        r#"progress 3 200 2/6 "ab""#,
    ];
    assert_eq!(log(vec![part("ab")]), start);
    let halves = vec![
        part("ab"),
        More::Part(vec![0xc3]),
        More::Part(vec![0xa9]),
        part("cd"),
        More::End,
    ];
    let all = log(halves);
    assert_eq!(all[..3], start);
    // A part of a letter is no letter yet.
    assert!(all.iter().all(|line| !line.contains('\u{fffd}')), "{all:?}");
    assert_eq!(
        all[all.len() - 5..],
        [
            r#"readystatechange 3 200  "abécd""#,
            r#"progress 3 200 6/6 "abécd""#,
            r#"readystatechange 4 200  "abécd""#,
            r#"load 4 200 6/6 "abécd""#,
            r#"loadend 4 200 6/6 "abécd""#,
        ]
    );
    let broken = log(vec![part("ab"), More::Lost("gone".into())]);
    assert_eq!(
        broken[3..],
        [
            r#"readystatechange 4 0  """#,
            r#"error 4 0  """#,
            r#"loadend 4 0 0/0 """#
        ]
    );
}

#[test]
fn servers_wait_until_scripts_have_read_an_answer() {
    let quarter = || More::Part(vec![b'x'; MOST_UNREAD / 4]);
    let heard = |page: &mut Running| {
        let mut said = wanted(page);
        said.retain(|line| !line.contains("fetch"));
        said
    };
    let four = || (0..4).map(|_| quarter()).collect::<Vec<_>>();
    // Nobody has read anything yet.
    let mut page = with_parts(
        "window.r = await fetch('/parts'); onkeydown = 0; p.innerHTML = '<button>Read</button>'; p.onclick = async () => { let n = 0; for await (const part of r.body) n += part.length; say(n) }",
        four(),
    );
    assert_eq!(heard(&mut page), [""; 0]);
    page.click("Read");
    let all = format!("1 heard {MOST_UNREAD}");
    assert_eq!(heard(&mut page), [all.as_str()]);
    // The server also waits while nobody looks at the page.
    page.tell(ToPage::Shown(false));
    page.tell(ToPage::More {
        id: 1,
        more: quarter(),
    });
    page.tell(ToPage::More {
        id: 1,
        more: quarter(),
    });
    thread::sleep(Duration::from_millis(200));
    page.tell(ToPage::Shown(true));
    let half = format!("1 heard {}", MOST_UNREAD / 2);
    assert_eq!(heard(&mut page), [half.as_str()]);
    page.tell(ToPage::More {
        id: 1,
        more: More::End,
    });
    page.catch_up();
    assert_eq!(page.log, [format!("log: {}", MOST_UNREAD / 2 * 3)]);

    // An answer that nobody can read any more only goes on if it is short.
    let forget =
        "say((await fetch('/parts')).status); for (let i = 0; i < 200000; i++) ({ i, own: [i] })";
    let mut page = with_parts(forget, vec![quarter(), quarter(), More::End]);
    assert_eq!(heard(&mut page), [""; 0]);
    let mut page = with_parts(forget, four());
    assert_eq!(heard(&mut page), ["1 cancel"]);
    // Someone is waiting for this one, although no script holds on to it.
    let wait = "const reader = (await fetch('/parts')).body.getReader(); let n = 0;
        for (;;) { const { value, done } = await reader.read(); for (let i = 0; i < 50000; i++) ({ i, own: [i] }); if (done) break; n += value.length } say(n)";
    let mut parts = four();
    parts.push(More::End);
    let mut page = with_parts(wait, parts);
    assert_eq!(page.log, [format!("log: {MOST_UNREAD}")]);
    assert!(heard(&mut page).iter().all(|line| line.contains("heard")));
}

#[test]
fn scripts_know_what_can_be_played() {
    let code = "const v = document.createElement('video'), a = new Audio('/s.mp3');\
        const can = (type) => v.canPlayType(type) || 'no';\
        console.log(can('video/mp4'), can('Video/WebM; codecs=\"vp9, opus\"'), can('application/vnd.apple.mpegurl'),\
            can(' audio/mpeg ;codecs=mp3'), can('application/dash+xml'), can('video/x-flv'), can('video/mp4x'), can(''), can(null));\
        console.log(a.currentSrc, `[${v.currentSrc}]`, v.paused, v.error);\
        v.innerHTML = '<source type=video/mp4><source src=one.mp4><source src=two.mp4>'; console.log(v.currentSrc);\
        v.src = '/three.mp4'; console.log(v.currentSrc);\
        v.play().catch((e) => console.log(e.name));";
    assert_eq!(
        js(code),
        "maybe probably maybe probably maybe no no no no\n\
         https://a.test/s.mp3 [] true null\n\
         https://a.test/dir/one.mp4\n\
         https://a.test/three.mp4\n\
         NotAllowedError"
    );
}

#[test]
fn only_players_with_sound_ask_to_be_played() {
    let wants = |code: &str| {
        let html = format!("<video id=v src=a.mp4></video><script>{code}</script>");
        let page = Running::start(&html);
        assert_eq!(page.log, [""; 0], "{code}");
        let wishes = page.said.iter();
        wishes.filter(|it| matches!(it, FromPage::Play)).count()
    };
    let play = "v.play().catch(() => {});";
    assert_eq!(wants(play), 1);
    assert_eq!(wants(&format!("v.muted = true; {play}")), 0);
    assert_eq!(wants(&format!("v.setAttribute('muted', ''); {play}")), 0);
    let removed = "const w = v; w.remove(); w.play().catch(() => {});";
    assert_eq!(wants(removed), 0);
}

#[test]
fn ids_are_names_for_scripts_however_elements_come_in() {
    let log = logged(
        "<p id=first>1</p><div id=box></div><script>
            box.innerHTML = '<p id=second>2</p>';
            box.insertAdjacentHTML('beforeend', '<p ID = third>3</p><p id=console>4</p>');
            console.log(first.textContent, second.textContent, third.textContent, typeof console.log);
            third.remove();
            console.log(typeof third, typeof fourth);
        </script>",
    );
    assert_eq!(log, ["1 2 3 function", "undefined undefined"]);
}

/// A page that logs what it hears about its animations.
const MOVING: &str = "<style>
        @keyframes in { from { opacity: 0 } to { opacity: 1 } }
        @keyframes out { to { opacity: 0 } }
        .in { animation: in 2s } .out { animation: out 1s 5s 2 both } .on { animation: in 1s infinite }
        #c::before { content: 'x'; animation: in 1s }
    </style>
    <script>
        for (const type of ['animationstart', 'animationend', 'animationiteration', 'animationcancel']) {
            document.addEventListener(type, (e) => console.log(type, e.target.id, e.animationName, e.elapsedTime, e.pseudoElement, e instanceof AnimationEvent));
        }
    </script>";

#[test]
fn scripts_learn_that_animations_are_over() {
    let log = logged(&format!(
        "{MOVING}<p id=a class=in>1</p><p id=b class=out>2</p><p id=c>3</p><p id=d class=on>4</p>"
    ));
    let of = |id: &str| -> Vec<&str> {
        let lines = log.iter().map(String::as_str);
        let is_own = |line: &&str| line.split(' ').nth(1) == Some(id);
        lines.filter(is_own).collect()
    };
    for (id, expected) in [
        (
            "a",
            ["animationstart a in 0  true", "animationend a in 2  true"],
        ),
        (
            "b",
            ["animationstart b out 0  true", "animationend b out 2  true"],
        ),
        (
            "c",
            [
                "animationstart c in 0 ::before true",
                "animationend c in 1 ::before true",
            ],
        ),
    ] {
        assert_eq!(of(id), expected);
    }
    // This one has no end.
    assert_eq!(of("d"), ["animationstart d in 0  true"]);
}

#[test]
fn what_waits_for_an_animation_goes_on() {
    let mut page = Running::start(&format!(
        "{MOVING}<div id=box onanimationend=this.remove()>Dialog</div><button onclick=box.className='out'>Close</button>"
    ));
    assert!(page.text().contains("Dialog") && page.log.is_empty());
    page.click("Close");
    page.catch_up();
    assert!(!page.text().contains("Dialog"), "{}", page.text());
}

#[test]
fn scripts_learn_that_endless_animations_have_been_stopped() {
    let mut page = Running::start(&format!(
        "{MOVING}<p id=wait class=on>Loading</p><p id=done class=in>Done</p>\
         <button onclick=\"wait.className = done.className = ''\">stop</button>"
    ));
    page.log.clear();
    page.click("stop");
    page.catch_up();
    // The other one has ended, so there is nothing to stop.
    assert_eq!(page.log, ["log: animationcancel wait in 0  true"]);
}

#[test]
fn drawings_do_not_start_animations_again() {
    let text = "The margay is a small wild cat that lives in the forests of Central America. ";
    let mut page = Running::start(&format!(
        "{MOVING}<nav class=in>Menu</nav><div id=text class=in>{}</div>\
         <button onclick=text.append('more')>more</button><button onclick=text.className=''>stop</button>\
         <button onclick=text.className='in'>again</button>",
        format!("<p class=in>{}</p>", text.repeat(3)).repeat(5)
    ));
    assert_eq!(page.log.len(), 14);
    page.log.clear();
    for is_wanted in [true, false, true, false] {
        page.tell(ToPage::Read(is_wanted));
        page.catch_up();
    }
    page.click("more");
    page.catch_up();
    assert_eq!(page.log, Vec::<String>::new());
    for name in ["stop", "again"] {
        page.click(name);
        page.catch_up();
    }
    assert_eq!(page.log.len(), 2, "{:?}", page.log);
}

#[test]
fn the_log_shows_errors_inside_of_objects() {
    let log = logged(
        "<script>console.error({ at: 1, err: new TypeError('no such cat') }, [new DOMException('gone', 'AbortError')])</script>",
    );
    assert_eq!(log.len(), 1);
    for part in ["at", "TypeError: no such cat", "AbortError: gone"] {
        assert!(log[0].contains(part), "{log:?}");
    }
}

/// A page that logs what it hears about its transitions.
const CHANGING: &str = "<style>
        .box { transition: opacity .3s, visibility 0s 1s } .gone { opacity: 0 } .off { visibility: hidden }
        #p::before { content: 'x'; color: red; transition: color 1s } #p.on::before { color: blue }
        .deep, .deep * { transition: color .5s } .deep.on { color: blue }
    </style>
    <script>
        for (const type of ['transitionrun', 'transitionstart', 'transitionend', 'transitioncancel']) {
            document.addEventListener(type, (e) => console.log(type, e.target.id, e.propertyName, e.elapsedTime.toFixed(1), e.pseudoElement, e instanceof TransitionEvent));
        }
    </script>";

#[test]
fn scripts_learn_that_transitions_are_over() {
    let log = logged(&format!(
        "{CHANGING}<p id=a class='box off'>1</p><p id=p>2</p><p id=c>3</p>\
         <script>
             onload = () => {{
                 a.className = 'box gone';
                 p.className = c.className = 'on';
                 const style = getComputedStyle(a);
                 console.log('now a', style.opacity, style.visibility, style.transitionDuration, style.transitionProperty);
                 console.log('now p', getComputedStyle(p, '::before').color);
             }};
         </script>"
    ));
    let of = |id: &str, name: &str| -> Vec<&str> {
        let lines = log.iter().map(String::as_str);
        let is_wanted = |line: &&str| {
            let mut words = line.split(' ').skip(1);
            words.next() == Some(id) && words.next() == Some(name)
        };
        lines.filter(is_wanted).collect()
    };
    let steps = |id: &str, name: &str, seconds: &str, part: &str| {
        ["run 0.0", "start 0.0", &format!("end {seconds}")].map(|step| {
            let (step, seconds) = step.split_once(' ').unwrap();
            format!("transition{step} {id} {name} {seconds} {part} true")
        })
    };
    assert_eq!(of("a", "opacity"), steps("a", "opacity", "0.3", ""));
    // This one has no length, and only starts later.
    assert_eq!(of("a", "visibility"), steps("a", "visibility", "0.0", ""));
    assert_eq!(of("p", "color"), steps("p", "color", "1.0", "::before"));
    // The page looks at once like it does in the end. Scripts that ask how long that takes need not wait.
    assert!(log.contains(&"now a 0 visible 0s none".to_owned()));
    assert!(log.contains(&"now p rgb(0, 0, 255)".to_owned()));
    assert_eq!(log.len(), 11, "{log:?}");
}

#[test]
fn what_waits_for_a_transition_goes_on() {
    let mut page = Running::start(
        "<style>.box { transition: opacity .3s } .gone { opacity: 0 }</style>
         <div id=box class=box>Dialog</div><p id=log></p>
         <button onclick=\"box.ontransitionend = () => box.remove(); box.classList.add('gone')\">Close</button>
         <script>
             const add = (name, wait) => {
                 const el = document.createElement('i');
                 el.className = 'box gone';
                 el.addEventListener('transitionend', () => log.append(name + ' '));
                 document.body.append(el);
                 wait(() => el.classList.remove('gone'));
             };
             add('frames', (show) => requestAnimationFrame(() => requestAnimationFrame(show)));
             add('timer', (show) => setTimeout(show, 20));
             const early = document.createElement('i');
             early.className = 'box';
             early.addEventListener('transitionend', () => log.append('load '));
             document.body.append(early);
             onload = () => early.classList.add('gone');
         </script>",
    );
    for text in ["Dialog", "frames", "timer", "load"] {
        assert!(page.text().contains(text), "{text}: {}", page.text());
    }
    page.click("Close");
    page.catch_up();
    assert!(!page.text().contains("Dialog"), "{}", page.text());
}

#[test]
fn transitions_start_while_nobody_looks_at_the_page() {
    for wait in ["requestAnimationFrame", "((next) => setTimeout(next, 20))"] {
        let mut page = Running::start(&format!(
            "<style>i {{ transition: opacity .3s }} .gone {{ opacity: 0 }}</style>
             <button onclick=start()>Start</button>
             <script>
                 const start = () => {{
                     document.body.append('drawn');
                     const el = document.createElement('i');
                     el.className = 'gone';
                     el.ontransitionend = () => console.log('over');
                     const steps = [() => {{}}, () => document.body.append(el), () => el.classList.remove('gone')];
                     const go = () => {{ steps.shift()(); if (steps.length) {wait}(go); }};
                     {wait}(go);
                 }};
             </script>"
        ));
        page.tell(ToPage::Click(page.find("Start")));
        // The page is only drawn again once it has heard that the last drawing was seen.
        thread::sleep(Duration::from_millis(400));
        page.catch_up();
        assert_eq!(page.log, ["log: over"], "{wait}");
    }
}

#[test]
fn transitions_reach_what_is_deep_inside() {
    let page = Running::start(&format!(
        "{CHANGING}<style>#d {{ visibility: hidden }} #d.on {{ visibility: visible }} #d * {{ transition: all 1s }}</style>\
         <div id=d class=deep>{}<p>Bottom</p>{}</div><script>onload = () => {{ d.classList.add('on') }}</script>",
        "<div>".repeat(60),
        "</div>".repeat(60),
    ));
    assert!(page.text().contains("Bottom"), "{}", page.text());
}

#[test]
fn endless_transitions_and_animations_leave_the_page_in_peace() {
    let mut page = Running::start(
        "<style>
             @keyframes in { from { opacity: 0 } } .a { animation: in .01s } .b { animation: in .02s }
             #t { transition: opacity .01s }
         </style><p id=t>1</p><p id=a class=a>2</p>
         <script>
             const counts = { t: 0, a: 0 };
             t.ontransitionend = () => { counts.t++; t.style.opacity = t.style.opacity === '0.5' ? 1 : 0.5 };
             a.onanimationend = () => { counts.a++; a.className = ''; a.offsetWidth; a.className = 'a' };
             onload = () => { t.style.opacity = 0.5 };
             setTimeout(() => console.log(counts.t, counts.a), 1500);
         </script>",
    );
    // It has settled, although both go on all the time.
    while page.log.is_empty() {
        page.next();
    }
    let counts: Vec<u32> = page.log[0]
        .trim_start_matches("log: ")
        .split(' ')
        .map(|count| count.parse().unwrap())
        .collect();
    assert!(
        counts.iter().all(|count| (3..12).contains(count)),
        "{counts:?}"
    );
}

#[test]
fn only_the_last_of_many_transitions_ends() {
    let mut page = Running::start(
        "<style>#a { transition: opacity .2s } #a.gone { opacity: 0 }</style><p id=a>1</p>
         <script>
             a.ontransitionend = () => console.log('end', a.className);
             const wait = (time) => new Promise((resolve) => setTimeout(resolve, time));
             onload = async () => {
                 for (let i = 1; i < 10; i++) { a.className = i % 2 ? 'gone ' + i : i; a.offsetWidth; await wait(5); }
                 await wait(2300);
                 console.log('over');
             };
         </script>",
    );
    while !page.log.contains(&"log: over".to_owned()) {
        page.next();
    }
    // The first ones are over at once.
    let ends = [
        "end gone 1",
        "end 2",
        "end gone 3",
        "end 4",
        "end gone 9",
        "over",
    ];
    assert_eq!(page.log, ends.map(|end| format!("log: {end}")));
}

#[test]
fn drawings_do_not_start_transitions() {
    let text = "The margay is a small wild cat that lives in the forests of Central America. ";
    let mut page = Running::start(&format!(
        "{CHANGING}<style>* {{ transition: all 1s }} nav {{ height: 64px; overflow: auto; width: 200px }}</style>\
         <nav>{}</nav><div id=text>{}</div><button onclick=text.append('more')>more</button>\
         <button onclick=\"text.style.opacity = 0.5\">change</button>",
        "<p>Menu</p>".repeat(20),
        format!("<p>{}</p>", text.repeat(3)).repeat(5)
    ));
    for is_wanted in [true, false, true, false] {
        page.tell(ToPage::Read(is_wanted));
        page.catch_up();
    }
    page.click("more");
    page.catch_up();
    assert_eq!(page.log, Vec::<String>::new());
    page.click("change");
    page.catch_up();
    assert_eq!(page.log.len(), 3, "{:?}", page.log);
}

#[test]
fn scripts_can_ask_for_transitions_in_several_ways() {
    let page = |attribute: &str, script: &str| {
        logged(&format!(
            "<style>#a {{ transition: opacity 1s }}</style><p id=a {attribute}>1</p>
             <script>{script}; onload = () => {{ a.style.opacity = 0.5 }}</script>"
        ))
    };
    let told = "console.log('told')";
    assert_eq!(page(&format!("ontransitionend={told}"), ""), ["told"]);
    assert_eq!(
        page("", &format!("a.ontransitionend = () => {told}")),
        ["told"]
    );
    let listener = format!("addEventListener('transitionend', () => {told})");
    assert_eq!(page("", &listener), ["told"]);
    // By then, styles have been looked at without them.
    let later = format!("a.offsetWidth; {listener}; a.offsetWidth");
    assert_eq!(page("", &later), ["told"]);
}

#[test]
fn attributes_of_elements_are_live() {
    let log = js("
        const p = document.createElement('p'), all = p.attributes;
        p.setAttribute('id', 'a'); p.title = 'b'; console.log(all.length); p.style.color = 'red';
        console.log(all === p.attributes, all.length, [...all].map((attr) => `${attr.name}=${attr.value}`).join(' '), Object.keys(all).join());
        console.log(all.id === all[0], all[0] === p.getAttributeNode('ID'), 'title' in all, 'lang' in all, all.lang, all.item(9), all.getNamedItem('x'));
        const id = all[0]; id.value = 'c';
        console.log(p.id, id.ownerElement === p, id.nodeType, id instanceof Attr);
        // This is how React takes over the outermost elements.
        while (all.length) p.removeAttributeNode(all[0]);
        console.log(all.length, p.outerHTML, id.ownerElement, id.value);
        id.value = 'd'; p.setAttributeNode(id);
        const other = document.createAttribute('ID'); other.value = 'e';
        console.log(p.id, p.setAttributeNode(id) === id, p.setAttributeNode(other) === id, id.value, id.ownerElement, p.id, all.length);
        const fails = (run) => { try { run(); return 'works'; } catch (e) { return e.name; } };
        console.log(fails(() => p.removeAttributeNode(id)), fails(() => document.body.setAttributeNode(other)), fails(() => all.removeNamedItem('x')), fails(() => p.setAttributeNode('id')));
        console.log(all.removeNamedItem('id') === other, other.value, p.outerHTML);
        p.setAttribute('v-on:click', 'f');
        console.log(all[0].localName, all[0].prefix);
        const form = document.createElement('form'); form.id = 'f';
        console.log(form.attributes[0].ownerElement === form);
    ");
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "2",
            "true 3 id=a title=b style=color: red; 0,1,2",
            "true true true false undefined null null",
            "c true 2 true",
            "0 <p></p> null c",
            "d true true d null e 1",
            "NotFoundError InUseAttributeError NotFoundError TypeError",
            "true e <p></p>",
            "v-on:click null",
            "true",
        ]
    );
}

#[test]
fn scripts_can_ask_drawings_for_their_values() {
    let log = js("
        document.body.innerHTML = `<svg width=200 height=100 viewBox='0 0 40 20' class=a><rect id=r x=5 width=50% height='1in' y=10% /><use xlink:href='#r' /></svg><svg id=s style='width: 80px; height: 32px'></svg>`;
        const svg = document.querySelector('svg'), r = document.getElementById('r'), use = document.querySelector('use');
        console.log(svg.className.baseVal, svg.className instanceof SVGAnimatedString, svg.className === svg.className, use.href.baseVal);
        svg.className.baseVal += ' b'; use.href.baseVal = '#x';
        console.log(svg.getAttribute('class'), use.outerHTML);
        console.log(svg.width.baseVal.value, svg.height.animVal.value, s.width.baseVal.value, s.height.baseVal.value, s.width.baseVal.valueAsString);
        console.log(r.x.baseVal.value, r.width.baseVal.value, r.y.baseVal.value, r.height.baseVal.value, r.rx.baseVal.value, r.width.baseVal.unitType === SVGLength.SVG_LENGTHTYPE_PERCENTAGE);
        r.x.baseVal.value = 7; r.width.baseVal.value = 10; r.height.baseVal.convertToSpecifiedUnits(5);
        console.log(r.getAttribute('x'), r.getAttribute('width'), r.getAttribute('height'));
        try { r.x.baseVal.valueAsString = 'wide'; } catch (e) { console.log(e.name); }
        const { x, width, height } = svg.viewBox.baseVal; svg.viewBox.baseVal.width = 80;
        console.log(x, width, height, svg.getAttribute('viewBox'), s.viewBox.baseVal.width);
        console.log(svg.getElementById('r') === r, s.getElementById('r'), svg.createSVGRect() instanceof SVGRect);
        const length = svg.createSVGLength(); length.newValueSpecifiedUnits(8, 2); console.log(length.value, length.valueAsString);
    ");
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "a true true #r",
            "a b <use xlink:href=\"#x\"></use>",
            "200 100 80 32 100%",
            "5 20 2 96 0 true",
            "7 25% 96px",
            "SyntaxError",
            "0 40 20 0 0 80 20 0",
            "true null true",
            "192 2in",
        ]
    );
}

#[test]
fn old_scripts_can_ask_the_window_for_the_event() {
    let log = js("
        const a = document.createElement('a'), b = document.createElement('b'); a.append(b);
        console.log(window.event, 'event' in window);
        let first;
        a.onclick = () => { console.log(event === first, event.type); b.dispatchEvent(new Event('inner')); console.log(event.type); };
        b.addEventListener('inner', () => console.log(event.type));
        b.addEventListener('click', (e) => { first = e; });
        b.click();
        console.log(window.event);
        event = 5; b.addEventListener('later', () => console.log(event)); b.dispatchEvent(new Event('later'));
    ");
    assert_eq!(
        log,
        "undefined true\ntrue click\ninner\nclick\nundefined\n5"
    );
}

#[test]
fn scripts_can_ask_how_the_page_was_loaded() {
    let log = js("
        const { navigation, timing } = performance;
        console.log(navigation.type === PerformanceNavigation.TYPE_NAVIGATE, PerformanceNavigation.TYPE_RELOAD, navigation instanceof PerformanceNavigation, JSON.stringify(navigation));
        console.log(timing instanceof PerformanceTiming, timing.navigationStart > 1e12, timing.unloadEventStart, Object.keys(timing.toJSON()).length, timing.nothing);
    ");
    assert_eq!(
        log,
        "true 1 true {\"type\":0,\"redirectCount\":0}\ntrue true 0 21 undefined"
    );
}

#[test]
fn elements_inside_of_components_can_be_defined_later() {
    let log = js("
        const outer = document.createElement('x-outer'); document.body.append(outer);
        outer.attachShadow({ mode: 'open' }).innerHTML = '<p><x-inner a=1></x-inner></p>';
        const inner = outer.shadowRoot.querySelector('x-inner'); inner.known = 'kept';
        customElements.define('x-inner', class extends HTMLElement {
            connectedCallback() { console.log('connected', this === inner, this.known, this.getAttribute('a')); }
        });
        console.log(document.querySelectorAll('x-inner').length);
    ");
    assert_eq!(log, "connected true kept 1\n0");
}

#[test]
fn requests_and_answers_have_their_values_in_their_classes() {
    let log = js("
        const has = (kind, ...names) => names.map((name) => typeof Object.getOwnPropertyDescriptor(kind.prototype, name)?.get).join();
        console.log(has(Request, 'url', 'method', 'headers', 'signal'), has(Response, 'status', 'url', 'headers', 'ok'), has(XMLHttpRequest, 'withCredentials', 'timeout', 'response'));
        const request = new Request('/a', { method: 'post', body: 'b', credentials: 'omit' }), copy = new Request(request.clone(), { method: 'put' });
        console.log(request.url.slice(-2), request.method, copy.method, copy.credentials, copy.headers.get('content-type'), Object.keys(request).length);
        const answer = new Response('c', { status: 201, statusText: 'New', headers: { d: 'e' } }), other = answer.clone();
        console.log(other.status, other.statusText, other.ok, other.headers.get('d'), Response.error().type, Response.json([1]).headers.get('content-type'));
        'use strict'; answer.status = 5; console.log(answer.status);
        const xhr = new XMLHttpRequest(); console.log(xhr.withCredentials, xhr.timeout); xhr.withCredentials = 1; xhr.timeout = 50;
        console.log(xhr.withCredentials, xhr.timeout);
    ");
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "function,function,function,function function,function,function,function function,function,function",
            "/a POST PUT omit text/plain;charset=UTF-8 0",
            "201 New true e error application/json",
            "201",
            "false 0",
            "true 50",
        ]
    );
}

#[test]
fn scripts_know_which_one_they_are_while_their_promises_run() {
    let log = js("
        const me = document.currentScript, name = () => (document.currentScript === me ? 'outer' : document.currentScript?.id);
        const inner = document.createElement('script'); inner.id = 'inner';
        inner.textContent = `console.log(document.currentScript.id); Promise.resolve().then(() => console.log('later', document.currentScript.id))`;
        Promise.resolve().then(() => console.log('first', name()));
        document.head.append(inner);
        console.log(name());
        setTimeout(() => console.log(document.currentScript));
    ");
    assert_eq!(log, "inner\nouter\nfirst outer\nlater \nnull");
}

#[test]
fn functions_of_the_window_give_its_values() {
    let log = js("
        const getter = (name) => Object.getOwnPropertyDescriptor(window, name).get;
        console.log(getter('closed').call(window), getter('navigator').call(window) === navigator, typeof getter('document'));
        name = 5; status = 'busy'; closed = true; devicePixelRatio = 2; opener = null;
        console.log(typeof name, name, status, closed, devicePixelRatio, opener, typeof localStorage.length, typeof crypto.subtle, isSecureContext);
    ");
    assert_eq!(
        log,
        "false true function\nstring 5 busy false 2 null number object true"
    );
}

#[test]
fn styles_only_count_as_part_of_the_page() {
    let log = js("
        const css = 'p { width: 40px }', p = document.createElement('p'), styled = (doc = document) => { const style = doc.createElement('style'); style.textContent = css; return style; };
        document.body.append(p);
        const width = () => { document.body.append(document.createElement('p')); p.className += 'a'; return getComputedStyle(p).width === '40px'; };
        const alone = styled(), box = document.createElement('div'), template = document.createElement('template'), frame = document.createElement('iframe');
        console.log(width());
        box.innerHTML = template.innerHTML = `<style>${css}</style>`;
        console.log(width());
        new DOMParser().parseFromString(template.innerHTML, 'text/html');
        document.implementation.createHTMLDocument('').head.append(styled());
        console.log(width());
        document.body.append(frame); frame.contentDocument.head.append(styled(frame.contentDocument)); template.content.append(styled());
        console.log(width());
        for (const node of [alone, box, template.content]) { document.body.append(node); const isStyled = width(); document.body.replaceChildren(p); console.log(isStyled, width()); }
    ");
    assert_eq!(
        log,
        "false\nfalse\nfalse\nfalse\ntrue false\ntrue false\ntrue false"
    );
}

#[test]
fn what_needs_no_scripts_is_only_text() {
    let page = Running::start(
        "<!DOCTYPE html><html><head><noscript><img src=/a.png alt=pixel><style>p { color: red }</style></noscript><meta name=m><title>T</title></head>
        <body><noscript id=n>Turn on <b>scripts</b> &amp; more</noscript><p>Text</p><script>
            console.log([...document.head.children].map((el) => el.localName).join(), document.querySelectorAll('img, b').length);
            console.log(n.textContent, '|', n.innerHTML, '|', n.children.length, '|', n.outerHTML);
            const box = document.createElement('div'); box.innerHTML = '<noscript><i>a</i></noscript><i>b</i>'; document.body.append(box);
            console.log(box.querySelectorAll('i').length, box.innerHTML, box.innerText);
            const all = document.createElement('div'); all.innerHTML = '<table><tr><td>1</table>x'; console.log(all.innerHTML);
        </script>",
    );
    assert_eq!(
        page.log,
        [
            "log: noscript,meta,title 0",
            "log: Turn on <b>scripts</b> &amp; more | Turn on <b>scripts</b> &amp; more | 0 | <noscript id=\"n\">Turn on <b>scripts</b> &amp; more</noscript>",
            "log: 1 <noscript><i>a</i></noscript><i>b</i> b",
            "log: <table><tbody><tr><td>1</td></tr></tbody></table>x",
        ]
    );
    assert!(!page.text().contains("Turn on"), "{}", page.text());
}

#[test]
fn windows_can_send_themselves_ports() {
    let log = js("
        const { port1, port2 } = new MessageChannel();
        addEventListener('message', (e) => { console.log(e.data.a, e.ports.length, e.data.port === e.ports[0]); e.ports[0].postMessage('hello'); });
        port1.onmessage = (e) => console.log(e.data);
        postMessage({ a: 1, port: port2 }, '*', [port2]);
        try { postMessage({ port: port1 }, '*'); } catch (e) { console.log(e.name); }
    ");
    assert_eq!(log, "DataCloneError\n1 1 true\nhello");
}

#[test]
fn visible_text_has_nothing_that_is_hidden() {
    let log = js("
        const box = document.createElement('div'); document.body.append(box);
        box.innerHTML = 'a<span style=\"display: none\"> b <i>c</i></span> <span style=\"visibility: hidden\">d</span>e';
        console.log(box.innerText, '|', box.querySelector('span').innerText, '|', box.textContent);
    ");
    assert_eq!(log, "a e |  b c | a b c de");
}

#[test]
fn scripts_can_ask_players_what_they_have_loaded() {
    let log = js("
        const video = document.createElement('video'), { mediaSession } = navigator, svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        console.log(video.buffered instanceof TimeRanges, video.played.length);
        try { video.buffered.end(0); } catch (e) { console.log(e.name); }
        mediaSession.metadata = new MediaMetadata({ title: 'T', artwork: [{ src: 'a.png' }] }); mediaSession.setActionHandler('play', () => {});
        console.log(mediaSession.metadata.title, mediaSession.metadata.album === '', mediaSession.metadata.artwork[0].src);
        svg.pauseAnimations(); svg.unpauseAnimations(); console.log(svg.getCurrentTime());
        const div = document.createElement('div'); div.style.float = 'left'; console.log(div.style.cssFloat, getComputedStyle(div).float !== undefined);
    ");
    assert_eq!(log, "true 0\nIndexSizeError\nT true a.png\n0\nleft true");
}
