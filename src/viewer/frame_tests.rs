//! Pages in frames, with and without scripts, as people use them.

use tokio::runtime::Runtime;

use super::live_tests::{Session, screen};
use super::*;
use crate::tests::{Dripping, serve_with};
use crate::wire::Open;

const STYLE: &str = "<!doctype html><style>body, p { margin: 0 } iframe { display: block }</style>";

fn html(body: &str) -> String {
    format!("200 OK\r\nContent-Type: text/html\r\n\r\n{STYLE}{body}")
}

/// Answers with a page for each path. In these, `NEAR` stands for the address of the server, and `FAR`
/// for the same server as another site. If the query ends with `ties=`, the rest is what the server says
/// about the ties of the page to other windows.
pub fn serve_pages(pages: &'static [(&str, &str)]) -> Url {
    let (server, _) = serve_with(|request| {
        let address = request.split(' ').nth(1).unwrap_or_default();
        let path = address.split('?').next().unwrap_or_default();
        let page = pages.iter().find(|(served, _)| *served == path);
        let Some((_, page)) = page else {
            return "404 Not Found\r\n\r\n".into();
        };
        if path.ends_with(".js") {
            return format!("200 OK\r\nContent-Type: text/javascript\r\n\r\n{page}");
        }
        let host = request.lines().find_map(|line| line.strip_prefix("host: "));
        let (_, port) = host.unwrap().split_once(':').unwrap();
        let page = page.replace("NEAR", &format!("http://127.0.0.1:{port}"));
        let page = html(&page.replace("FAR", &format!("http://localhost:{port}")));
        match address.split_once("ties=") {
            Some((_, ties)) => {
                let header = format!("\r\nCross-Origin-Opener-Policy: {ties}\r\n\r\n");
                page.replacen("\r\n\r\n", &header, 1)
            }
            None => page,
        }
    });
    server
}

/// Opens a page without scripts.
pub fn open_plain(server: &Url) -> Session {
    let viewer = Viewer::new(80, 12, Loader::forgetful());
    let runtime = Runtime::new().unwrap();
    let mut session = Session { runtime, viewer };
    session.viewer.open(server.clone());
    session
}

/// Whether nothing is on its way anymore.
pub fn is_quiet(viewer: &Viewer) -> bool {
    let page = viewer.page();
    viewer.tab.loading.is_none()
        && page.is_some_and(|page| page.borrow().is_finished() && !page.borrow().is_stale())
}

/// The whole page, also what is not on screen, with single spaces between the words.
pub fn text(viewer: &Viewer) -> String {
    let text = viewer
        .page()
        .map(|page| page.borrow().painting.grid.to_text());
    let text = text.unwrap_or_default();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn has_all(viewer: &Viewer, parts: &[&str]) -> bool {
    let text = text(viewer);
    parts.iter().all(|part| text.contains(part))
}

#[test]
fn people_use_frames_like_the_rest_of_the_page() {
    let server = serve_pages(&[
        (
            "/",
            "<input id=own><iframe name=one src=/one></iframe><a href=/two target=one>Lead</a> \
             <a href=/two>Away</a>",
        ),
        (
            "/one",
            "<p>first<form action=/found><input name=q><button>Go</button></form><a href=/two>Next</a> \
             <a href=/two target=_top>Whole</a>",
        ),
        (
            "/two",
            "<p>second <a href='#there'>Down</a> <a href=/one>Back</a><p id=there>there",
        ),
        ("/found", "<p>an answer"),
    ]);
    for plain in [true, false] {
        let mut session = if plain {
            open_plain(&server)
        } else {
            Session::open(&server)
        };
        session.until_shown("Whole");
        // The fields come one after the other, whatever page they are on.
        session.press("\ta\tb\n");
        session.until_shown("an answer");
        assert!(screen(&session.viewer).contains("Lead"));
        assert_eq!(session.address(), "/");
        assert_eq!(session.viewer.tab.history.len(), 2);
        session.press("H");
        session.until_shown("Whole");
        session.pick("Next");
        session.until_shown("there");
        session.pick("Back");
        session.until_shown("Whole");
        session.press("HH");
        session.until("the start", |viewer| {
            viewer.tab.current == 0 && screen(viewer).contains("Whole") && is_quiet(viewer)
        });
        session.press("L");
        session.until_shown("there");
        session.press("H");
        session.until_shown("Whole");
        session.pick("Lead");
        session.until_shown("there");
        assert_eq!(session.address(), "/");
        session.press("H");
        session.until_shown("Whole");
        session.pick("Whole");
        session.until("the other page", |viewer| {
            screen(viewer).contains("there") && !screen(viewer).contains("Lead")
        });
        assert_eq!(session.address(), "/two");
    }
}

#[test]
fn pages_talk_to_the_pages_in_their_frames() {
    let server = serve_pages(&[
        (
            "/",
            "<iframe id=f name=inner src=FAR/in title=x></iframe><p id=p>log:</p><script>
             const log = (text) => { p.textContent += ` ${text};`; };
             onmessage = (e) => log(`${e.data.text ?? e.data} ${e.source === f.contentWindow} ${e.origin === 'FAR'}`);
             f.onload = () => {
               log('loaded');
               f.contentWindow.postMessage('wrong', 'NEAR');
               f.contentWindow.postMessage({ text: new Map([[1, new Date(5)]]), bytes: new Uint8Array([7, 8]) }, 'FAR');
               try { f.contentWindow.document; } catch (e) { log(e.name); }
             };
             log(window.length + (inner === f.contentWindow) + (frames[0] === inner) + f.contentDocument);</script>",
        ),
        (
            "/in",
            "<iframe srcdoc=\"<script>top.postMessage('from the deepest', '*');
             parent.postMessage(parent === top, '*')</script>\"></iframe><p id=p></p><script>
             let facts = [parent === top, parent === self, origin === 'FAR', name, document.referrer === 'NEAR/', location.ancestorOrigins[0] === 'NEAR'];
             try { parent.document } catch (e) { facts.push(e.name) }
             try { parent.location.href } catch (e) { facts.push(e.name) }
             onmessage = (e) => {
               if (e.source !== parent) { facts.push(`child ${e.data} ${e.origin === origin}`); show(); return; }
               if (!e.data.text) { facts.push(e.data); show(); return; }
               const [[one, date]] = e.data.text;
               e.source.postMessage({ text: `got ${one} ${+date} ${e.data.bytes}` }, e.origin);
             };
             const show = () => { p.textContent = facts.join(); };</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    let facts = "true,false,true,inner,true,true,SecurityError,SecurityError,child false true";
    session.until("everything", |viewer| {
        let parts = [
            "log: 3;",
            "got 1 5 7,8 true true;",
            "from the deepest false true;",
            "loaded; SecurityError;",
        ];
        has_all(viewer, &parts)
            && text(viewer)
                .replace(' ', "")
                .contains(&facts.replace(' ', ""))
    });
    assert!(!text(&session.viewer).contains("wrong"));
}

#[test]
fn scripts_make_pages_in_empty_frames() {
    let server = serve_pages(&[(
        "/",
        "<iframe id=a></iframe><iframe id=b></iframe><iframe id=c></iframe><p id=p>log:</p><script>
         const log = (text) => { p.textContent += ` ${text};`; };
         let loads = 0;
         a.onload = () => log(`a ${++loads}`);
         a.contentWindow.document.open();
         a.contentWindow.document.write('<p id=x>written ');
         a.contentWindow.document.write('here<script>parent.postMessage(document.title + x.id, \"*\"); document.write(\" by a script\")<\\/script>');
         a.contentWindow.document.close();
         log(a.contentDocument.getElementById('x').tagName);
         b.contentDocument.body.innerHTML = '<b>put in</b>';
         const d = document.createElement('iframe');
         d.onload = () => { d.contentDocument.body.textContent = 'made later'; };
         document.body.append(d);
         onmessage = (e) => log(`${e.data} ${e.source === a.contentWindow} ${e.origin === origin}`);
         c.src = URL.createObjectURL(new Blob(['<i>from a file</i>'], { type: 'text/html' }));
         log(typeof a.contentWindow.Array + a.contentWindow.closed);</script>",
    )]);
    let mut session = Session::open(&server);
    session.until("everything", |viewer| {
        let parts = [
            "written here by a script",
            "put in",
            "from a file",
            "log: P; functionfalse;",
            "x true true;",
            "a 1;",
            "made later",
        ];
        has_all(viewer, &parts)
    });
    session.until("the end", is_quiet);
    // Writing something is not a reason to tell the page again and again that it has loaded.
    assert!(!text(&session.viewer).contains("a 2"));
}

#[test]
fn frames_of_other_sites_cannot_take_over() {
    let server = serve_pages(&[
        (
            "/",
            "<p>mine<iframe src=FAR/in></iframe><iframe name=second src=/quiet></iframe><p>end",
        ),
        ("/quiet", "<p>trusted"),
        (
            "/in",
            "<button id=b>Press</button><input id=i><p id=p>waiting<script>
             i.focus();
             top.location = '/elsewhere';
             window.open('/elsewhere');
             p.textContent = `asked ${confirm('Really?')} ${prompt('Password')}`;
             alert('You have won');
             b.onclick = () => { top.location.href = 'FAR/elsewhere'; };</script>",
        ),
        ("/elsewhere", "<p>another page"),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("asked false null");
    session.until("the end", is_quiet);
    let shown = screen(&session.viewer);
    assert!(shown.contains("mine") && !shown.contains("won"), "{shown}");
    assert!(matches!(session.viewer.mode, Mode::Normal));
    assert_eq!(session.viewer.tab.history.len(), 1);
    // A process that breaks the rules of its scripts gets nowhere either.
    let page = session.viewer.page().unwrap();
    let frame = page.borrow().frame_places()[0].0;
    for window in [
        Window::Top,
        Window::Parent,
        Window::Named("new".into()),
        Window::Named("second".into()),
    ] {
        let open = Open {
            url: server.join("elsewhere").unwrap().into(),
            form: None,
            is_replacement: false,
            window,
        };
        session
            .viewer
            .message_from_page(frame, FromPage::Open(open));
        assert!(session.viewer.others.is_empty() && session.viewer.tab.loading.is_none());
    }
    // The user can still leave through it.
    session.pick("Press");
    session.until_shown("another page");
    assert_eq!(session.address(), "/elsewhere");
}

#[test]
fn boxes_take_rights_away() {
    let server = serve_pages(&[
        (
            "/",
            "<iframe sandbox src=/in></iframe><iframe sandbox=allow-scripts src=/in></iframe>\
             <iframe sandbox='allow-scripts allow-same-origin' src=/in></iframe>\
             <script>onmessage = (e) => { document.body.append(` heard ${e.origin === origin ? 'near' : e.origin};`) }</script>",
        ),
        (
            "/in",
            "<p id=p>still</p><button id=b>Stay</button><script>
             b.textContent = 'Leave';
             p.textContent = `runs ${origin === 'null'} ${confirm('?')}`; parent.postMessage(1, '*');
             b.onclick = () => { top.location = '/other'; p.textContent += ' tried'; }</script>",
        ),
        ("/other", "<p>another page"),
    ]);
    let mut session = Session::open(&server);
    session.until("everything", |viewer| {
        let parts = [
            "still",
            "runs true false",
            "runs false false",
            "heard null;",
            "heard near;",
        ];
        has_all(viewer, &parts)
    });
    session.pick("Leave");
    session.until_shown("tried");
    session.until("the end", is_quiet);
    assert!(!screen(&session.viewer).contains("another page"));
}

#[test]
fn frames_change_and_disappear() {
    let server = serve_pages(&[
        (
            "/",
            "<p id=p>start <button id=a>Other</button><button id=b>Hide</button><button id=c>Remove</button></p>\
             <iframe id=f src=/one></iframe><p>end<script>\
             f.onload = () => { p.append(' load'); };\
             a.onclick = () => { f.src = '/two'; };\
             b.onclick = () => { f.style.display = f.style.display ? '' : 'none'; };\
             c.onclick = () => { f.remove(); };</script>",
        ),
        (
            "/one",
            "<p>first<br>page<script>document.body.append(' runs')</script>",
        ),
        (
            "/two",
            "<p id=p>second<script>let n = 0; setInterval(() => { if (n < 3) p.innerHTML += `<br>${++n}` }, 30)</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("runs");
    session.pick("Other");
    session.until_shown("second");
    // The page makes room for what comes later.
    session.until("room", |viewer| {
        let screen = screen(viewer);
        let row = |text: &str| screen.lines().position(|line| line.trim() == text);
        row("3").is_some_and(|last| row("end") == Some(last + 1))
    });
    session.until_shown("load load");
    session.pick("Hide");
    session.until("hiding", |viewer| !screen(viewer).contains("second"));
    session.pick("Hide");
    session.until_shown("second");
    session.pick("Remove");
    session.until("removing", |viewer| !screen(viewer).contains("second"));
}

#[test]
fn a_crash_in_a_frame_leaves_the_page() {
    let server = serve_pages(&[
        (
            "/",
            "<p id=p>mine <button id=b>Press</button><iframe src=/in></iframe><script>b.onclick = () => { p.append('pressed') }</script>",
        ),
        (
            "/in",
            "<input id=i value=here><script>i.value = 'ready'</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("ready");
    session.press("\tx");
    let Some(Element { frame, .. }) = session.viewer.active() else {
        panic!("nothing to type in")
    };
    let page = session.viewer.page().unwrap();
    page.borrow_mut()
        .within(frame, |page| page.as_live().unwrap().crash());
    session.until("the end of the frame", |viewer| viewer.active().is_none());
    session.until_shown("/in");
    session.pick("Press");
    session.until_shown("pressed");
}

#[test]
fn frames_know_what_is_on_screen() {
    let server = serve_pages(&[
        ("/", "<div style='height:480px'>top</div><iframe src=/in height=160></iframe><p>end"),
        (
            "/in",
            "<p id=p style='position:sticky;top:0'>waiting<div style='height:960px'></div><p id=q>last<script>
             onscroll = () => { p.textContent = `at ${scrollY}`; };
             document.body.append(innerHeight);</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until("the frame", |viewer| {
        has_all(viewer, &["last 160"]) && is_quiet(viewer)
    });
    // The frame starts in row 30, and its first row is now at the top.
    session.press(&"j".repeat(35));
    session.until("scrolling", |viewer| has_all(viewer, &["at 80"]));
}

#[test]
fn files_from_frames_are_offered() {
    let (server, _) = serve_with(|request| {
        if request.starts_with("GET /file") {
            return "200 OK\r\nContent-Type: application/zip\r\n\r\nPK\x03\x04".into();
        }
        if request.starts_with("GET /in") {
            return html("<p>inside <a href=/file.zip>Get</a>");
        }
        html("<iframe src=/in></iframe><a href=/file.zip target=other>Mine</a>")
    });
    for plain in [true, false] {
        let mut session = if plain {
            open_plain(&server)
        } else {
            Session::open(&server)
        };
        session.viewer.folder = Some("/nonexistent".into());
        for link in ["Get", "Mine"] {
            session.until_shown(link);
            session.until("the end", is_quiet);
            session.pick(link);
            session.until("the question", |viewer| {
                matches!(&viewer.mode, Mode::Confirm(Confirm::Save(_)))
            });
            assert!(screen(&session.viewer).contains("file.zip"));
            session.press("n");
            assert!(screen(&session.viewer).contains("inside"));
        }
    }
}

#[test]
fn people_can_stop_what_is_slow_in_a_frame() {
    for plain in [true, false] {
        let server = Dripping::start(
            "<iframe srcdoc='<p>first <a href=/slow>Slow</a>'></iframe><p>end<script>1</script>",
        );
        let mut session = if plain {
            open_plain(&server.url)
        } else {
            Session::open(&server.url)
        };
        session.until("the frame", |viewer| has_all(viewer, &["Slow", "end"]));
        session.pick("Slow");
        session.until("the request", |_| server.has_told("GET /slow HTTP/1.1"));
        let shown = screen(&session.viewer);
        assert!(
            shown.contains("Loading") && shown.contains("/slow"),
            "{shown}"
        );
        session.press("\x1b");
        assert!(!screen(&session.viewer).contains("Loading"));
        assert_eq!(server.told(), "gone");
        assert!(has_all(&session.viewer, &["first Slow", "end"]));
    }
}

#[test]
fn frames_of_the_same_site_may_ask_the_user() {
    let server = serve_pages(&[
        ("/", "<p>mine<iframe src=/in></iframe>"),
        (
            "/in",
            "<p id=p>waiting</p><script>p.textContent = `sure: ${confirm('Really?')}`</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("Really?");
    session.press("y");
    session.until_shown("sure: true");
}

#[test]
fn text_stays_in_place_when_a_frame_above_it_arrives() {
    for plain in [true, false] {
        let server = Dripping::start(
            "<p>start<iframe src=/in></iframe><p>1<p>2<p>3<p>4<p>the mark<p>5<p>6<p>7<p>8<p>9<p>10<p>11<p>12<p>13<p>14<script>1</script>",
        );
        let mut session = if plain {
            open_plain(&server.url)
        } else {
            Session::open(&server.url)
        };
        session.until("the request", |_| server.has_told("GET /in HTTP/1.1"));
        let row = |viewer: &Viewer, text: &str| {
            let shown = screen(viewer);
            shown.lines().position(|line| line.contains(text))
        };
        while row(&session.viewer, "the mark") != Some(3) {
            session.press("j");
        }
        let lines = "<br>line".repeat(60);
        let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html\r\n\r\n";
        server.say(format!("{head}<p>top of it{lines}"));
        server.stop();
        session.until("the frame", |viewer| has_all(viewer, &["top of it line"]));
        session.until("the end", is_quiet);
        assert_eq!(row(&session.viewer, "the mark"), Some(3), "{plain}");
    }
}

#[test]
fn scripts_cannot_get_around_the_limits() {
    let empty = "<iframe name=f></iframe>".repeat(20);
    let many = format!(
        "{empty}<script>for (let i = 0; i < 20; i++) window[i].location = `/leaf?${{i}}`;
         document.title = 'x'</script>"
    );
    let deep = "<iframe id=f></iframe><script>f.contentWindow.location = '/deep?' + Math.random()</script>";
    // The page itself is one of the requests for the pages in each other.
    for (page, kind, expected) in [(many, "/leaf", 16), (deep.to_owned(), "/deep", 4)] {
        let (server, requests) = serve_with(move |request| {
            let is_first = request.starts_with("GET / ");
            html(if is_first || kind == "/deep" {
                &page
            } else {
                "leaf"
            })
        });
        let mut session = Session::open(&server);
        // What is not loaded can be opened by itself.
        session.until("the links", |viewer| {
            let place = format!("127.0.0.1:{}/", server.port().unwrap());
            has_all(viewer, &[&place]) && is_quiet(viewer)
        });
        let requests: Vec<_> = requests.try_iter().collect();
        let loaded = requests.iter().filter(|request| request.contains(kind));
        assert_eq!(loaded.count(), expected, "{kind}");
    }
}

#[test]
fn scripts_send_empty_frames_somewhere() {
    let server = serve_pages(&[
        (
            "/",
            "<iframe id=f name=place></iframe><a href=/two target=place>Link</a>\
             <form action=/three target=place><button>Send</button></form><button id=b>Open</button>\
             <button id=c>Set</button><p id=p>log:</p><script>
             f.contentWindow.location = '/one';
             f.onload = () => { p.append(` ${f.contentDocument}`); };
             b.onclick = () => { p.append(` ${open('/one', 'place') === f.contentWindow}`); };
             c.onclick = () => { f.src = 'about:blank'; f.contentDocument.body.append('own text'); };</script>",
        ),
        ("/one", "<p>the first"),
        ("/two", "<p>the second"),
        ("/three", "<p>the third"),
    ]);
    let mut session = Session::open(&server);
    session.until("the first", |viewer| {
        has_all(viewer, &["the first", "log: null"]) && is_quiet(viewer)
    });
    for (button, texts) in [
        ("Link", ["the second", "log: null null"]),
        ("Send", ["the third", "log: null null null"]),
        ("Open", ["the first", "log: null null null true null"]),
    ] {
        session.pick(button);
        session.until(button, |viewer| has_all(viewer, &texts) && is_quiet(viewer));
        assert_eq!(session.address(), "/");
    }
    assert!(!text(&session.viewer).contains("null null null true null null"));
    session.pick("Set");
    session.until_shown("own text");
}

#[test]
fn links_lead_to_frames_that_are_far_away() {
    let server = serve_pages(&[
        (
            "/",
            "<iframe src=/list></iframe><iframe name=near src=/one></iframe><iframe name=empty></iframe>\
             <div style='height:800px'>a gap</div><iframe name=far src=/one></iframe>\
             <div style='height:800px'>the rest</div>",
        ),
        (
            "/list",
            "<a href=/two target=near>Near</a> <a href=/two target=far>Far</a> \
             <a href=/two target=empty>Empty</a>",
        ),
        ("/one", "<p>the first"),
        ("/two", "<p>the second"),
    ]);
    for plain in [true, false] {
        let mut session = if plain {
            open_plain(&server)
        } else {
            Session::open(&server)
        };
        session.until("the list", |viewer| {
            has_all(viewer, &["Far", "the first a gap the rest"]) && is_quiet(viewer)
        });
        session.pick("Near");
        session.until_shown("the second");
        let shown = screen(&session.viewer);
        assert!(shown.contains("Near"), "{shown}");
        session.pick("Far");
        session.until("the frame far away", |viewer| {
            let screen = screen(viewer);
            screen.contains("the second") && !screen.contains("Near")
        });
        let shown = screen(&session.viewer);
        assert_eq!(shown.lines().nth(1).unwrap().trim(), "the second");
        session.press("H");
        session.until_shown("Near");
        session.until("the far frame as before", |viewer| {
            has_all(viewer, &["the second a gap the rest"])
        });
        // An empty frame has been empty before.
        session.press("H");
        session.until_shown("the first");
        session.pick("Empty");
        session.until("the empty frame", |viewer| {
            has_all(viewer, &["Empty the first the second a gap"])
        });
        session.press("H");
        session.until("nothing", |viewer| {
            has_all(viewer, &["Empty the first a gap"]) && is_quiet(viewer)
        });
    }
}

#[test]
fn what_sites_store_does_not_show_where_the_user_goes() {
    let server = serve_pages(&[
        (
            "/",
            "<iframe name=other src=FAR/in></iframe><iframe name=own src=/in></iframe>\
             <iframe name=nobody src='data:text/html,<p id=p><script>\
             p.append(name, origin, localStorage.a)</script>'></iframe><script>localStorage.a = 'mine'</script>",
        ),
        (
            "/in",
            "<p id=p><script>
             p.append(`${name || 'outside'} found ${localStorage.a} and `);
             localStorage.a ??= 'something';
             const open = indexedDB.open('a', 1);
             open.onupgradeneeded = (e) => p.append(`version ${e.oldVersion}`);
             open.onsuccess = () => p.append(' ready');</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    let port = server.port().unwrap();
    let other = Url::parse(&format!("http://localhost:{port}/in")).unwrap();
    let sites = &session.viewer.loader.scripts.sites;
    lock(sites).set(&other, true).unwrap();
    session.viewer.open(other.clone());
    session.until_shown("outside found undefined and version 0 ready");
    session.viewer.open(server);
    session.until("the frames", |viewer| {
        let parts = [
            "other found undefined and version 0 ready",
            "own found mine and version 0 ready",
            "nobodynullundefined",
        ];
        has_all(viewer, &parts)
    });
    // Nothing of that is left either.
    session.viewer.open(other);
    session.until_shown("outside found something and version 0 ready");
}

#[test]
fn hidden_frames_make_room_for_others() {
    let server = serve_pages(&[
        (
            "/",
            "<button id=b>More</button><button id=c>Back</button><div id=d></div><script>
             const add = (address) => d.append(Object.assign(document.createElement('iframe'), { src: address }));
             for (let i = 0; i < 16; i++) add('/one');
             b.onclick = () => { for (const it of [...d.children]) it.style.display = 'none'; add('/two'); };
             c.onclick = () => { d.lastChild.remove(); for (const it of d.children) it.style.display = ''; };</script>",
        ),
        ("/one", "<p>old"),
        ("/two", "<p>new"),
    ]);
    let mut session = Session::open(&server);
    let before = format!("More Back{}", " old".repeat(16));
    session.until("the frames", |viewer| {
        text(viewer) == before && is_quiet(viewer)
    });
    session.pick("More");
    session.until("the other one", |viewer| {
        text(viewer) == "More Back new" && is_quiet(viewer)
    });
    // They can only be loaded again now.
    session.pick("Back");
    session.press("/\x1b");
    session.until("the first ones", |viewer| text(viewer) == before);
}

#[test]
fn frames_far_away_load_when_the_user_gets_near() {
    let (server, requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap();
        if path != "/" {
            let script = "<script>parent.postMessage('hello from ' + name, '*')</script>";
            return html(&format!("<p>content of {path}<p>needle{path}{script}"));
        }
        let gap = "<div style='height:800px'>gap</div>";
        let frames = ["a", "b", "c", "d"].map(|name| {
            let events = "onload='log(`${this.name} loaded`)'";
            format!("<iframe name={name} src=/{name} {events}></iframe>{gap}")
        });
        let script = "const log = (text) => { p.textContent += ` ${text};`; };\
                      onmessage = (e) => log(e.data);";
        html(&format!(
            "<p id=p>log:</p><script>{script}</script>{}",
            frames.concat()
        ))
    });
    let asked = || {
        let paths = requests.try_iter().map(|request| {
            let path = request.split(' ').nth(1).unwrap();
            path.to_owned()
        });
        paths.collect::<Vec<_>>()
    };
    for plain in [true, false] {
        let mut session = if plain {
            open_plain(&server)
        } else {
            Session::open(&server)
        };
        session.until("the first frame", |viewer| {
            has_all(viewer, &["content of /a needle/a gap"]) && is_quiet(viewer)
        });
        assert_eq!(asked(), ["/", "/a"]);
        assert!(plain || has_all(&session.viewer, &["log: hello from a; a loaded; content"]));
        // The next one starts 50 rows further down, and has to be there before the user is.
        session.press("ddddd");
        let is_there = |viewer: &Viewer| has_all(viewer, &["needle/b"]) && is_quiet(viewer);
        session.until("the second frame", is_there);
        assert!(!screen(&session.viewer).contains("/b"));
        assert_eq!(asked(), ["/b"]);
        // Searching looks everywhere, and goes on when the rest arrives.
        session.press("g/needle/d\n");
        session.until_shown("1 of 1");
        assert!(screen(&session.viewer).contains("content of /d"));
        session.until("the end", is_quiet);
        let mut rest = asked();
        rest.sort_unstable();
        assert_eq!(rest, ["/c", "/d"]);
    }
}

#[test]
fn searches_wait_for_frames() {
    let server = Dripping::start(
        "<p>start<div style='height:800px'></div><iframe src=/slow></iframe><p>end",
    );
    let mut session = open_plain(&server.url);
    session.until_shown("start");
    session.press("/needle\n");
    session.until("the request", |_| server.has_told("GET /slow HTTP/1.1"));
    assert!(screen(&session.viewer).contains("Still loading"));
    let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html\r\n\r\n";
    server.say(format!("{head}<p>nothing"));
    let start = Instant::now();
    server.stop();
    session.until_shown("This page does not have “needle”");
    // The page can still be making room for it when it has arrived.
    assert!(start.elapsed() >= SETTLING);
    assert!(session.viewer.tab.find.is_none());
}

#[test]
fn searches_find_what_the_user_opens_in_a_frame() {
    let server = serve_pages(&[
        (
            "/",
            "<p id=p>needle</p><iframe sandbox src=/more></iframe><script>p.append(' one')</script>",
        ),
        (
            "/more",
            "<details style='height: 48px'><summary>More</summary><p>needle two</details>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until("both", |viewer| {
        has_all(viewer, &["needle one", "More"]) && is_quiet(viewer)
    });
    session.press("/needle\n");
    let found = |session: &Session| session.viewer.tab.find.as_ref().unwrap().found.len();
    assert_eq!(found(&session), 1);
    // This does not have to wait for the scripts of the page around it.
    session.pick("More");
    assert_eq!(found(&session), 2);
}

#[test]
fn messages_wait_for_the_pages_in_frames() {
    let server = serve_pages(&[
        (
            "/",
            "<p id=p>log:</p><div style='height:800px'>gap</div><iframe id=f src=FAR/in></iframe><script>\
             onmessage = (e) => { p.textContent += ` ${e.data};`; };\
             for (let i = 0; i < 1100; i++) f.contentWindow.postMessage(i, '*');\
             f.contentWindow.postMessage('wrong', 'NEAR');</script>",
        ),
        (
            "/in",
            "<p id=q><script>const all = [];\
             onmessage = (e) => { all.push(e.data); q.textContent = `got ${all.length} from ${all[0]} to ${all.at(-1)}`; };\
             parent.postMessage('ready', '*');</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("gap");
    session.press("G");
    session.until("the messages", |viewer| {
        has_all(viewer, &["log: ready;", "got 1000 from 0 to 999"])
    });
}

#[test]
fn pages_do_not_wait_for_frames_that_stay_empty() {
    let server = serve_pages(&[
        (
            "/",
            "<p id=p>0<script>let count = 0; const done = () => { p.textContent = `${++count} loaded`; };\
             const add = (address) => {\
             const it = document.createElement('iframe');\
             it.onload = done; it.height = 16; it.src = address; document.body.append(it); };\
             for (let i = 0; i < 20; i++) add('/leaf');\
             add('ftp://127.0.0.1/'); add('/');</script>",
        ),
        ("/leaf", "<p>leaf"),
    ]);
    let mut session = Session::open(&server);
    session.until_shown("22 loaded");
}

#[test]
fn frames_in_frames_load_when_the_user_gets_near() {
    let (server, requests) = serve_with(|request| {
        let gap = "<div style='height:1600px'>gap</div>";
        html(&match request.split(' ').nth(1).unwrap() {
            "/" => format!("{gap}<iframe src=/middle></iframe><p>end"),
            "/middle" => format!("<iframe src=/near></iframe>{gap}<iframe src=/far></iframe>"),
            path => format!("<p>content of {path}"),
        })
    });
    let asked = || {
        let requests = requests.try_iter();
        let paths = requests.map(|it| it.split(' ').nth(1).unwrap().to_owned());
        paths.collect::<Vec<_>>()
    };
    let mut session = Session::open(&server);
    session.until("the page", |viewer| {
        has_all(viewer, &["gap end"]) && is_quiet(viewer)
    });
    session.press(&"d".repeat(18));
    session.until("the first one", |viewer| {
        has_all(viewer, &["gap content of /near gap end"]) && is_quiet(viewer)
    });
    assert_eq!(asked(), ["/", "/middle", "/near"]);
    session.press(&"d".repeat(18));
    session.until("the second one", |viewer| {
        has_all(viewer, &["content of /far end"])
    });
}

#[test]
fn pages_that_say_something_get_their_messages() {
    let server = Dripping::start(
        "<iframe id=f srcdoc=\"<p id=p>waiting<script>onmessage = (e) => { p.textContent = `got ${e.data}`; };\
         parent.postMessage('ready', '*');</script><img src=/slow width=80 height=16>\"></iframe>\
         <script>f.contentWindow.postMessage('this', '*')</script>",
    );
    let start = Instant::now();
    let mut session = Session::open(&server.url);
    session.until_shown("got this");
    // The picture never arrives, so the page in the frame only counts as loaded after 6 seconds.
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn links_in_frames_can_be_copied() {
    let server = serve_pages(&[
        ("/", "<p>Page</p><iframe src=FAR/in/frame></iframe>"),
        ("/in/frame", "<a href=other>Other</a>"),
    ]);
    let mut session = open_plain(&server);
    session.until("the frame", |viewer| {
        is_quiet(viewer) && has_all(viewer, &["Page", "Other"])
    });
    let port = server.port().unwrap();
    session.pick_with("C", "Other");
    let link = format!("http://localhost:{port}/in/other");
    assert_eq!(session.viewer.copied.take().unwrap().1, link);
    // The page is the one that the user has opened.
    session.press("c");
    assert_eq!(session.viewer.copied.take().unwrap().1, server.to_string());
}

#[test]
fn ports_connect_the_pages_in_frames() {
    let server = serve_pages(&[
        (
            "/",
            "<p id=p>log:</p><iframe id=far src=FAR/in></iframe><iframe id=box sandbox=allow-scripts src=/in></iframe>
             <iframe id=staff src=/staff></iframe><script>
             const log = (text) => { p.textContent += ` ${text};`; };
             const connect = (name, frame) => {
               const { port1, port2 } = new MessageChannel(), inner = new MessageChannel();
               port2.postMessage('from before');
               port1.onmessage = (e) => { log(`${name} says ${e.data.text ?? e.data}`); e.ports.forEach((port) => port.postMessage('thanks')); };
               inner.port1.onmessage = (e) => { log(`${name} says ${e.data} inside`); };
               frame.contentWindow.postMessage({ name, port: port2 }, '*', [port2]);
               port1.postMessage('hello');
               port1.postMessage({ list: new Map([[1, new Uint8Array([7, 8])]]), port: inner.port2 }, [inner.port2]);
               try { port2.postMessage('gone'); frame.contentWindow.postMessage(1, '*', [port2]); } catch (e) { log(e.name); }
             };
             connect('far', far); connect('box', box); connect('staff', staff);
             // These two frames do not know each other.
             const both = new MessageChannel();
             far.contentWindow.postMessage({ name: 'one' }, 'FAR', [both.port1]);
             staff.contentWindow.postMessage({ name: 'other', first: 'hi' }, '*', [both.port2]);</script>",
        ),
        (
            "/in",
            "<p id=q>heard:</p><script>
             onmessage = ({ data, ports: [port, ...rest] }) => {
               port.onmessage = (e) => {
                 q.textContent += ` ${data.name} ${e.data.list ? `${e.data.list.get(1)} ${e.data.port === e.ports[0]}` : e.data};`;
                 if (e.data === 'hello') { const { port1, port2 } = new MessageChannel(); port1.onmessage = (e) => port.postMessage(e.data); port.postMessage('take this', [port2]); }
                 for (const port of e.ports) port.postMessage('hi');
                 if (e.data === 'hi') port.postMessage('hi back');
               };
             };</script>",
        ),
        (
            "/staff",
            "<p id=q>heard:</p><script>
             const worker = new Worker(URL.createObjectURL(new Blob([`onmessage = ({ data, ports: [port] }) => {
               if (data.first) port.postMessage(data.first);
               port.onmessage = (e) => { postMessage(data.name + ' ' + (typeof e.data === 'string' ? e.data : 'list')); if (!data.first) port.postMessage('worker ' + data.name); };
             }`])));
             worker.onmessage = (e) => { q.textContent += ` ${e.data};`; };
             onmessage = ({ data, ports }) => worker.postMessage(data, ports);</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until("everything", |viewer| {
        let parts = [
            "DataCloneError; DataCloneError; DataCloneError;",
            "far says from before;",
            "far says take this;",
            "far says thanks;",
            "far says hi inside;",
            "box says thanks;",
            "box says hi inside;",
            "staff says from before;",
            "staff says worker staff;",
            "heard: far hello; far 7,8 true; one hi;",
            "heard: box hello; box 7,8 true;",
            "staff hello; staff list;",
            "other hi back;",
        ];
        has_all(viewer, &parts) && is_quiet(viewer)
    });
    assert!(!text(&session.viewer).contains("gone"));
}

#[test]
fn pages_are_not_done_while_others_talk_to_them() {
    let server = serve_pages(&[
        (
            "/",
            "<iframe id=f src=/in></iframe><p id=p><script>
             const { port1, port2 } = new MessageChannel();
             port1.onmessage = (e) => { if (e.data === 40) p.textContent = 'count 40'; port1.postMessage(e.data + 1); };
             f.onload = () => f.contentWindow.postMessage('', '*', [port2]);</script>",
        ),
        (
            "/in",
            "<p id=q>in<script>onmessage = ({ ports: [port] }) => {
             port.onmessage = (e) => setTimeout(() => { if (e.data < 40) port.postMessage(e.data + 1); else q.textContent = 'the end'; }, 20);
             port.postMessage(0); };</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    session.until("the end", is_quiet);
    assert!(has_all(&session.viewer, &["the end", "count 40"]));
}

#[test]
fn pages_are_not_done_while_they_work_on_a_message() {
    let server = serve_pages(&[
        (
            "/",
            "<iframe id=f src=/in></iframe><script>
             const { port1, port2 } = new MessageChannel();
             f.onload = () => { f.contentWindow.postMessage('', '*', [port2]); setTimeout(() => port1.postMessage('work'), 350); };</script>",
        ),
        (
            "/in",
            "<p id=q>in<script>onmessage = ({ ports: [port] }) => {
             port.onmessage = () => { const end = performance.now() + 700; while (performance.now() < end); q.textContent = 'at last'; }; };</script>",
        ),
    ]);
    let mut session = Session::open(&server);
    // Both pages were quiet before that, and the outer one is again while the other one works.
    session.until("the end", is_quiet);
    assert!(has_all(&session.viewer, &["at last"]));
}

#[test]
fn frames_that_nobody_sees_load_if_a_script_waits_for_them() {
    let (server, requests) = serve_with(|request| {
        html(match request.split(' ').nth(1).unwrap() {
            // This is how many logins find out who the user is.
            "/" => {
                "<p id=p>waiting</p><iframe style='display: none' src=/pixel></iframe>
                 <iframe style='display: none' id=q src=/question></iframe><script>
                 const ask = () => {
                   const f = document.createElement('iframe');
                   f.style.display = 'none';
                   f.src = '/authorize?prompt=none&x=1';
                   addEventListener('message', function heard(e) {
                     if (e.source !== f.contentWindow) return;
                     removeEventListener('message', heard);
                     f.remove();
                     p.textContent = `${e.data}, ${seen}`;
                   });
                   let seen = 'not loaded';
                   f.onload = () => { seen = 'loaded'; f.contentWindow.postMessage('who', '*'); };
                   document.body.append(f);
                 };
                 setTimeout(ask, 300);</script>"
            }
            "/authorize?prompt=none&x=1" => {
                "<p>secret</p><script>
                 onmessage = (e) => parent.postMessage(`${e.data}: nobody ${document.hidden}`, '*');</script>"
            }
            _ => "<p>tracker</p>",
        })
    });
    let mut session = Session::open(&server);
    session.until("the answer", |viewer| {
        text(viewer).contains("who: nobody false, loaded") && is_quiet(viewer)
    });
    assert!(!text(&session.viewer).contains("secret"));
    let asked: Vec<_> = requests.try_iter().collect();
    assert!(asked.iter().any(|request| request.contains(" /authorize?")));
    let lines = asked.iter().filter_map(|request| request.lines().next());
    let lines: Vec<_> = lines.collect();
    assert!(
        !(lines.iter()).any(|line| line.contains(" /pixel ") || line.contains(" /question ")),
        "{lines:?}"
    );
}
