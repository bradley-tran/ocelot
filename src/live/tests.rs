use std::io::Write;
use std::time::Duration;

use tokio::runtime::Runtime;

use super::*;
use crate::grid::Grid;
use crate::page::Loader;
use crate::paint::{Area, Field, Painting};
use crate::wire::{
    Credentials, Extent, Focus, Kind, PortMessage, Posted, Purpose, Store, View, Window,
};

#[test]
#[ignore = "this is the program that runs pages for the other tests"]
fn page_process() {
    assert_eq!(run_page(), ExitCode::SUCCESS);
}

/// Ocelot's side of a page whose own process does not behave.
struct Hostage {
    runtime: Runtime,
    page: UnixStream,
    messages: Receiver<FromPage>,
    told: mpsc::Receiver<ToPage>,
    office: Arc<Office>,
}

impl Hostage {
    fn new(url: &str) -> Self {
        let runtime = Runtime::new().unwrap();
        let (page, ours) = UnixStream::pair().unwrap();
        let (to, told) = mpsc::channel();
        let (sender, messages) = channel(WAITING);
        let (scripts, url) = (Loader::forgetful().scripts, Url::parse(url).unwrap());
        let mail = Arc::new(Mail::new(to.clone()));
        let start = |_, _| ToPage::Seen;
        let peer = scripts
            .peers
            .join(&url, Arc::default(), mail.clone(), start);
        told.recv().unwrap();
        let berth = scripts.ports.join(mail.clone());
        let office = Arc::new(Office {
            is_paper: false,
            scripts,
            asker: Mutex::new(Asker::new(url, false, Reuse::Allowed)),
            sockets: Sockets::new(to),
            mail,
            peer,
            berth,
            requests: Mutex::default(),
            runtime: runtime.handle().clone(),
        });
        let reader = office.clone();
        thread::spawn(move || reader.listen(ours, &sender));
        Self {
            runtime,
            page,
            messages,
            told,
            office,
        }
    }

    fn say(&mut self, message: &FromPage) {
        // The connection may be closed already, which the caller finds out in another way.
        let _ = wire::write(&mut self.page, message);
    }

    /// Whether Ocelot has stopped listening to the page, after passing on this many messages.
    fn is_cut_off(&mut self, passed: usize) -> bool {
        let messages = &mut self.messages;
        let count = async {
            let mut count = 0;
            while messages.recv().await.is_some() {
                count += 1;
            }
            count
        };
        let limit = Duration::from_secs(5);
        let count = self
            .runtime
            .block_on(async { tokio::time::timeout(limit, count).await });
        count == Ok(passed)
    }

    fn answer(&self) -> ToPage {
        self.told.recv_timeout(Duration::from_secs(5)).unwrap()
    }
}

fn view(painting: Painting) -> FromPage {
    FromPage::View(Box::new(View {
        title: String::new(),
        painting,
        focus: Focus::Same,
        scroll: None,
        handled: 0,
        scrolls: 0,
        extent: Extent::Whole,
    }))
}

fn entry(url: &str) -> FromPage {
    FromPage::Entry {
        entry: 1,
        url: url.into(),
        is_replacement: true,
    }
}

#[test]
fn drawings_that_would_harm_the_terminal_are_refused() {
    let painting = |change: fn(&mut Painting)| {
        let mut painting = Painting::empty(10);
        painting.grid = Grid::new(10, 2, [255; 3]);
        change(&mut painting);
        view(painting)
    };
    let mut page = Hostage::new("https://a.test/");
    page.say(&painting(|_| {}));
    page.say(&painting(|p| p.grid.smuggle("é")));
    let bad: [fn(&mut Painting); 10] = [
        |p| p.grid.smuggle("\x1b"),
        |p| p.grid.smuggle("\u{9b}"),
        |p| p.grid.smuggle("\u{202e}x"),
        |p| p.grid.smuggle("wide"),
        // This would show any picture that the terminal has.
        |p| p.grid.smuggle("\u{10EEEE}"),
        |p| p.grid.refer_to_print(0),
        |p| p.grid.smuggle(""),
        |p| p.grid = Grid::new(1 << 16, 0, [0; 3]),
        |p| {
            p.anchors.insert("x".into(), 3);
        },
        |p| {
            p.fields.push(Field {
                id: blitz_dom::NodeId::from_u64(1),
                area: Area {
                    cols: 5..11,
                    rows: 0..1,
                },
                control: crate::forms::Control::Select,
                is_usable: true,
                text: String::new(),
                choices: Vec::new(),
                chosen: Vec::new(),
                takes_several: false,
                longest: None,
            });
        },
    ];
    for (index, change) in bad.into_iter().enumerate() {
        let mut page = Hostage::new("https://a.test/");
        page.say(&painting(change));
        page.say(&painting(|_| {}));
        assert!(page.is_cut_off(0), "drawing {index}");
    }
    page.say(&painting(bad[0]));
    assert!(page.is_cut_off(2));
}

#[test]
fn pages_cannot_take_the_address_of_another_site() {
    for (from, to, is_fine) in [
        ("https://a.test/x", "https://a.test/y?z#w", true),
        ("https://a.test/x", "https://b.test/x", false),
        ("https://a.test/x", "https://a.test:8443/x", false),
        ("https://a.test/x", "http://a.test/x", false),
        ("https://a.test/x", "nonsense", false),
        ("https://a.test/x", "file:///x", false),
        ("file:///home/a.html", "file:///home/a.html#b", true),
        ("file:///home/a.html", "file:///home/b.html", false),
    ] {
        let mut page = Hostage::new(from);
        page.say(&entry(to));
        page.say(&FromPage::Settled(0));
        if is_fine {
            page.page.shutdown(std::net::Shutdown::Both).unwrap();
        }
        assert!(page.is_cut_off(if is_fine { 2 } else { 0 }), "{to}");
        let now = lock(&page.office.asker).page.to_string();
        assert_eq!(now, if is_fine { to } else { from });
    }
}

#[test]
fn nonsense_ends_the_connection() {
    let mut huge = Vec::from(u32::MAX.to_le_bytes());
    huge.extend([0; 100]);
    let noise: Vec<u8> = (0..4000_u32).map(|n| (n * n % 251) as u8).collect();
    let mut framed = Vec::from(4000_u32.to_le_bytes());
    framed.extend(&noise);
    for bytes in [huge, noise, framed] {
        let mut page = Hostage::new("https://a.test/");
        let _ = page.page.write_all(&bytes);
        assert!(page.is_cut_off(0));
    }
}

#[test]
fn pages_only_get_what_belongs_to_their_site() {
    let mut page = Hostage::new("https://a.test/");
    let scripts = page.office.scripts.clone();
    let url = |url: &str| Url::parse(url).unwrap();
    let jar = scripts.gate.client.jar();
    jar.set_for_script(&url("https://b.test/"), "theirs=1");
    page.say(&FromPage::SetCookie("mine=1".into()));
    page.say(&FromPage::SetCookie("wide=1; domain=test".into()));
    page.say(&FromPage::SetCookie("other=1; domain=b.test".into()));
    page.say(&FromPage::Cookies);
    let ToPage::Cookies(cookies) = page.answer() else {
        panic!("this is not an answer")
    };
    assert_eq!(cookies, "mine=1");
    assert_eq!(jar.for_scripts(&url("https://b.test/")), "theirs=1");
    page.say(&FromPage::Store(Store {
        is_lasting: true,
        key: Some("k".into()),
        value: Some("v".into()),
    }));
    page.say(&FromPage::Cookies);
    page.answer();
    let kept = |address: &str| scripts.peers.storage().lasting(&url(address)).len();
    assert_eq!((kept("https://a.test/x"), kept("https://b.test/")), (1, 0));
    // What it asks for goes through the rules, whatever it says.
    page.say(&FromPage::Fetch(Fetch {
        id: 7,
        is_watched: false,
        in_parts: false,
        method: "GET".into(),
        url: "file:///etc/passwd".into(),
        headers: Vec::new(),
        body: Vec::new(),
        purpose: Purpose::Part,
        kind: Kind::Data,
        credentials: Credentials::Always,
        reuse: Reuse::Allowed,
    }));
    let ToPage::Answer { id: 7, result } = page.answer() else {
        panic!("this is not an answer")
    };
    assert!(result.is_err());
}

#[test]
fn pages_can_only_lead_to_other_pages() {
    let page = Url::parse("https://a.test/dir/").unwrap();
    let open = |url: &str, form: Option<(&str, &str)>| {
        let open = Open {
            url: url.into(),
            form: form.map(|(kind, body)| (kind.into(), body.into())),
            is_replacement: false,
            window: Window::Own,
        };
        request(&page, open).map(|request| (request.method.to_string(), request.url.to_string()))
    };
    let expected = |method: &str| Ok((method.to_owned(), "https://b.test/".to_owned()));
    assert_eq!(open("https://b.test/", None), expected("GET"));
    assert_eq!(
        open("//b.test", Some(("text/plain", "x"))),
        expected("POST")
    );
    for url in [
        "file:///etc/passwd",
        "javascript:x",
        "data:text/html,x",
        "about:blank",
    ] {
        assert!(open(url, None).is_err(), "{url}");
        assert!(open(url, Some(("text/plain", "x"))).is_err(), "{url}");
    }
}

#[test]
fn pages_close_their_ports() {
    let mut page = Hostage::new("https://a.test/");
    let (to, told) = mpsc::channel();
    let other = page.office.scripts.ports.join(Arc::new(Mail::new(to)));
    let ports = page.office.berth.take(&[3]);
    other.post(Posted {
        from: Window::Parent,
        site: String::new(),
        text: String::new(),
        bytes: Vec::new(),
        ports,
    });
    let say = |text: &str| {
        FromPage::Port(PortMessage {
            port: 3,
            text: text.into(),
            ..PortMessage::default()
        })
    };
    page.say(&say("hello"));
    page.say(&FromPage::ClosePort(2));
    page.say(&say("too late"));
    page.say(&FromPage::Loaded);
    assert!(matches!(
        page.messages.blocking_recv(),
        Some(FromPage::Loaded)
    ));
    let told = told.try_iter().map(|message| match message {
        ToPage::Port(message) => message.text,
        _ => "posted".into(),
    });
    assert_eq!(told.collect::<Vec<_>>(), ["posted", "hello"]);
}

#[test]
fn the_process_for_the_next_page_is_ready_before_it() {
    let scripts = Loader::forgetful().scripts;
    let spare = || lock(&scripts.spare).as_ref().map(|it| it.child.id());
    scripts.expect_page();
    let first = spare().unwrap();
    // One is enough, no matter how many pages have been asked for.
    scripts.expect_page();
    assert_eq!(spare(), Some(first));
    assert_eq!(scripts.process().unwrap().child.id(), first);
    assert_eq!(spare(), None);
    // One that has ended is of no use.
    scripts.expect_page();
    let mut ended = lock(&scripts.spare).take().unwrap();
    ended.child.kill().unwrap();
    ended.child.wait().unwrap();
    let id = ended.child.id();
    *lock(&scripts.spare) = Some(ended);
    let mut process = scripts.process().unwrap();
    assert!(process.child.id() != id && process.is_running());
}
