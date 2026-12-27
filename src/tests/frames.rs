//! Pages in frames of pages without scripts.

use tokio::runtime::Runtime;

use super::*;
use crate::page::frames::Element;
use crate::wire::Window;

/// Loads a page with everything in its frames.
fn load_all(url: &Url, cols: usize) -> Page {
    let runtime = Runtime::new().unwrap();
    runtime.block_on(async {
        let load = page::Loader::forgetful().load(Request::get(url.clone()), manner(cols));
        let mut page = load.await.unwrap();
        assert!(crate::finish(&mut page).await.unwrap().is_none());
        page
    })
}

/// The lines of a page that are not empty.
fn lines_of(page: &Page) -> Vec<String> {
    let text = page.painting.grid.to_text();
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.map(String::from).collect()
}

/// What a server answers for a small page.
fn html(body: &str) -> String {
    let style = "<!doctype html><style>body, p { margin: 0 } iframe:not([hidden]) { display: block }</style>";
    format!("200 OK\r\nContent-Type: text/html\r\n\r\n{style}{body}")
}

fn path(request: &str) -> &str {
    request.split(' ').nth(1).unwrap_or_default()
}

/// The paths that a server was asked for.
fn paths(requests: &Receiver<String>) -> Vec<String> {
    let mut paths: Vec<_> = requests.try_iter().map(|it| path(&it).to_owned()).collect();
    paths.sort_unstable();
    paths
}

#[test]
fn frames_are_as_tall_as_what_is_in_them() {
    let long: String = (1..=30).map(|row| format!("<p>row {row}</p>")).collect();
    let (server, _) = serve_with(move |request| match path(request) {
        "/" => html(
            "<p>before<iframe src=/long></iframe><p>between<iframe src=/short height=320></iframe>\
             <p>and<iframe srcdoc='<p>own</p><iframe src=/short></iframe>'></iframe>\
             <iframe src='data:text/html,<p>from%20data'></iframe><p>after",
        ),
        "/long" => html(&long),
        "/short" => html("<p>short"),
        _ => "404 Not Found\r\n\r\n".into(),
    });
    let page = load_all(&server, 40);
    let mut expected = vec!["before".to_owned()];
    expected.extend((1..=30).map(|row| format!("row {row}")));
    let rest = [
        "between",
        "short",
        "and",
        "own",
        "short",
        "from data",
        "after",
    ];
    expected.extend(rest.map(String::from));
    assert_eq!(lines_of(&page), expected);
    // The last two do not have the styles of the others, so they have margins.
    assert_eq!(page.painting.grid.height(), expected.len() + 4);
    assert_eq!(page.painting.grid.collisions, 0);
    let mut page = page;
    let row = page.painting.grid.to_text();
    let row = row.lines().position(|line| line.trim() == "after").unwrap();
    // What follows a frame is found again when the page wraps differently.
    let new_row = page.refit(20, 40, row).unwrap();
    let text = page.painting.grid.to_text();
    assert_eq!(text.lines().nth(new_row).map(str::trim), Some("after"));
}

#[test]
fn frames_get_taller_when_the_page_gets_narrower() {
    let words = "margay ".repeat(60);
    let (server, _) = serve_with(move |request| match path(request) {
        "/" => html("<p>before<iframe src=/text height=16></iframe><p>after"),
        "/text" => html(&format!("<p>{words}")),
        _ => "404 Not Found\r\n\r\n".into(),
    });
    let mut page = load_all(&server, 80);
    for cols in [80, 20, 50, 10, 80] {
        page.refit(cols, 40, 0).unwrap();
        let lines = lines_of(&page);
        assert_eq!(lines.last().map(String::as_str), Some("after"));
        assert_eq!(lines.concat().matches("margay").count(), 60);
        // Everything has a row of its own, and there are no others.
        assert_eq!(page.painting.grid.height(), lines.len(), "{cols}");
        assert_eq!(page.painting.grid.collisions, 0);
    }
}

#[test]
fn things_in_frames_belong_to_their_page() {
    let (server, _) = serve_with(|request| match path(request) {
        "/" => html(
            "<a href=a>one</a> <input value=own><iframe src=/in/page></iframe><a href=a>two</a>",
        ),
        "/in/page" => html(
            "<a href=a>three</a> <input value=inner><img alt=x width=80 height=32 src=b.png>\
             <iframe src=deep/page></iframe>",
        ),
        "/in/deep/page" => html("<a href=a>four</a>"),
        _ => "404 Not Found\r\n\r\n".into(),
    });
    let page = load_all(&server, 60);
    let grid = &page.painting.grid;
    let links = grid.actions_in(0..grid.height());
    let links = links.iter().filter_map(|spot| {
        let (frame, action) = page.painting.action(spot.id)?;
        let Action::Open { address, .. } = action else {
            return None;
        };
        let url = page.part(frame)?.resolve(address).ok()?;
        Some((spot.row, url.path().to_owned()))
    });
    let links: Vec<_> = links.collect();
    let expected = ["/a", "/in/a", "/in/deep/a", "/a"];
    assert_eq!(
        links.iter().map(|(_, path)| path).collect::<Vec<_>>(),
        expected
    );
    assert!(links.is_sorted());

    let fields = page.text_fields();
    let texts = fields.iter().map(|(Element { frame, node }, _)| {
        assert!(
            page.field_area(Element {
                frame: *frame,
                node: *node
            })
            .is_some()
        );
        page.part(*frame).unwrap().text(*node)
    });
    assert_eq!(texts.collect::<Vec<_>>(), ["own", "inner"]);
    let (inner, _) = fields[1];
    let image = grid.images_in(0..grid.height())[0];
    let (frame, source) = page.painting.image(image.id).unwrap();
    assert_eq!((frame, source), (inner.frame, "b.png"));
}

#[test]
fn typing_in_a_frame_only_changes_that() {
    let (server, _) = serve_with(|request| match path(request) {
        "/" => html("<input value=same><iframe src=/in></iframe>"),
        "/in" => html("<input value=same><p>end"),
        _ => "404 Not Found\r\n\r\n".into(),
    });
    let mut page = load_all(&server, 40);
    let fields = page.text_fields();
    // Both pages have the same elements, so only the frame tells the fields apart.
    let (own, inner) = (fields[0].0, fields[1].0);
    let change = page.within(inner.frame, |page| page.set_text(inner.node, "new".into()));
    change.unwrap().unwrap();
    assert_eq!(lines_of(&page)[..2], ["same", "new"]);
    assert_eq!(page.text(own.node), "same");
    // Drawing the page itself again keeps what is in its frames.
    page.set_text(own.node, "mine".into()).unwrap();
    assert_eq!(lines_of(&page)[..2], ["mine", "new"]);
}

#[test]
fn only_frames_that_are_seen_are_loaded() {
    let (server, requests) = serve_with(|request| match path(request) {
        "/" => html(
            "<iframe src=/seen></iframe><iframe hidden src=/hidden></iframe>\
             <iframe style='display:none' src=/none></iframe><iframe width=1 height=1 src=/tiny></iframe>\
             <iframe width=24 height=32 src=/narrow></iframe>\
             <iframe style='visibility:hidden' src=/invisible></iframe>\
             <iframe src='/#x'></iframe><iframe src=javascript:1></iframe><iframe src=about:blank></iframe>\
             <iframe src=ftp://127.0.0.1/></iframe><iframe src=file:///etc/hostname></iframe>",
        ),
        "/seen" => html("<p>seen<iframe src=/seen></iframe><iframe src=/a></iframe>"),
        "/a" => html("<iframe src=/b></iframe>"),
        "/b" => html("<iframe src=/c></iframe>"),
        "/c" => html("<p>deepest<iframe src=/d></iframe>"),
        _ => "404 Not Found\r\n\r\n".into(),
    });
    let page = load_all(&server, 60);
    assert_eq!(paths(&requests), ["/", "/a", "/b", "/c", "/seen"]);
    // The others can still be opened, except for those that are not pages of the web.
    let place = server.as_str().strip_prefix("http://").unwrap();
    let expected = [
        "seen".to_owned(),
        format!("{place}seen"),
        "deepest".into(),
        format!("{place}d"),
        format!("{place}#x"),
    ];
    assert_eq!(lines_of(&page), expected);
}

#[test]
fn there_is_a_limit_for_frames() {
    let (server, requests) = serve_with(|request| match path(request) {
        "/" => {
            let frames = (0..40).map(|index| format!("<iframe src=/{index}></iframe>"));
            html(&frames.collect::<String>())
        }
        _ => html("<p>one<iframe src=/more></iframe>"),
    });
    let page = load_all(&server, 60);
    let asked = paths(&requests).len() - 1;
    assert_eq!(asked, 16);
    let count = |text: &str| {
        let lines = lines_of(&page);
        lines.iter().filter(|line| line.ends_with(text)).count()
    };
    assert_eq!(count("one"), 16);
    assert_eq!(count("/39"), 1);
}

#[test]
fn servers_decide_who_shows_their_pages() {
    let (other, _) = serve_with(|request| {
        let rule = match path(request) {
            "/deny" => "X-Frame-Options: DENY",
            "/same" => "X-Frame-Options: SAMEORIGIN",
            "/none" => "Content-Security-Policy: default-src *; frame-ancestors 'none'",
            // The newer rule counts.
            "/both" => "X-Frame-Options: DENY\r\nContent-Security-Policy: frame-ancestors *",
            _ => "X-Other: 1",
        };
        let page = html(&format!("<p>content of {}", path(request)));
        page.replacen("\r\n", &format!("\r\n{rule}\r\n"), 1)
    });
    let names = ["deny", "same", "none", "both", "free"];
    let frames =
        names.map(|name| format!("<iframe title='the {name}' src={other}{name}></iframe>"));
    let frames = frames.concat();
    let (server, _) = serve_with(move |_| html(&frames));
    let page = load_all(&server, 60);
    let place = other.as_str().strip_prefix("http://").unwrap();
    let expected = [
        format!("the deny ({place}deny)"),
        format!("the same ({place}same)"),
        format!("the none ({place}none)"),
        "content of /both".into(),
        "content of /free".into(),
    ];
    assert_eq!(lines_of(&page), expected);
    // What is said instead opens the page by itself.
    let link = page.painting.grid.actions_in(0..1)[0];
    let (_, action) = page.painting.action(link.id).unwrap();
    let expected = Action::Open {
        address: format!("{other}deny"),
        window: "_top".into(),
    };
    assert_eq!(*action, expected);
}

#[test]
fn frames_of_other_sites_do_not_learn_who_the_user_is() {
    let (server, requests) = serve_with(|request| {
        let host = request.lines().find_map(|line| line.strip_prefix("host: "));
        let port = host.unwrap().split_once(':').unwrap().1;
        let cookie = |name: &str| format!("\r\nSet-Cookie: {name}=1; Path=/\r\n");
        match path(request) {
            "/" => html(&format!(
                "<iframe src=/near></iframe><iframe src=http://localhost:{port}/far></iframe>\
                 <iframe sandbox src=/boxed></iframe>"
            ))
            .replacen("\r\n", &cookie("own"), 1),
            "/near" => html("<img src=/near.png>"),
            "/far" => html("<img src=/far.png>").replacen("\r\n", &cookie("theirs"), 1),
            "/boxed" => html("<img src=/boxed.png>").replacen("\r\n", &cookie("boxed"), 1),
            _ => "404 Not Found\r\n\r\n".into(),
        }
    });
    load_all(&server, 60);
    let mut asked: Vec<_> = requests
        .try_iter()
        .map(|request| {
            let line = |name: &str| {
                let mut lines = request.lines();
                let value = lines.find_map(|line| line.strip_prefix(name));
                value.unwrap_or("-").to_owned()
            };
            let site = line("sec-fetch-site: ");
            (path(&request).to_owned(), line("cookie: "), site)
        })
        .collect();
    asked.sort_unstable();
    let expected = [
        ("/", "-", "-"),
        ("/boxed", "-", "same-origin"),
        ("/boxed.png", "boxed=1", "-"),
        ("/far", "-", "cross-site"),
        ("/far.png", "theirs=1", "-"),
        ("/near", "own=1", "same-origin"),
        ("/near.png", "own=1", "-"),
    ];
    let expected = expected.map(|(path, cookie, site)| (path.into(), cookie.into(), site.into()));
    assert_eq!(asked, expected);
}

#[test]
fn ads_in_frames_leave_no_room() {
    use crate::blocker::Blocker;
    let temp = crate::files::Temp::new("frames-blocked");
    let list = "||localhost^$subdocument\n";
    std::fs::create_dir_all(&temp.0).unwrap();
    std::fs::write(temp.0.join("easylist.txt"), list).unwrap();
    let (server, requests) = serve_with(|request| {
        let host = request.lines().find_map(|line| line.strip_prefix("host: "));
        let port = host.unwrap().split_once(':').unwrap().1;
        html(&format!(
            "<p>before<iframe src=http://localhost:{port}/ad height=320></iframe><p>after"
        ))
    });
    let blocker = Blocker::open(Some(temp.0.clone()), crate::storage::Sites::open(None));
    let runtime = Runtime::new().unwrap();
    let page = runtime.block_on(async {
        let loader = page::Loader::with(blocker);
        let mut page = loader.load(Request::get(server), manner(40)).await.unwrap();
        crate::finish(&mut page).await.unwrap();
        page
    });
    assert_eq!(page.painting.grid.to_text(), "before\nafter\n");
    assert_eq!(paths(&requests), ["/"]);
}

#[test]
fn pages_made_of_frames_can_be_read() {
    let (server, _) = serve_with(|request| {
        match path(request) {
        "/" => html(
            "<frameset cols='20%,80%'><frame src=/menu name=menu><frameset rows='50%,50%'>\
             <frame src=/top><frame src=/main name=main></frameset><noframes>No frames</noframes></frameset>",
        )
        .replace("<!doctype html><style>body, p { margin: 0 } iframe:not([hidden]) { display: block }</style>", ""),
        "/menu" => html("<p><a href=/other target=main>menu</a>"),
        "/top" => html("<p>top"),
        "/main" => html("<p>main"),
        _ => "404 Not Found\r\n\r\n".into(),
    }
    });
    let page = load_all(&server, 60);
    assert_eq!(page.painting.grid.to_text(), "menu\ntop\nmain\n");
    let link = page.painting.grid.actions_in(0..1)[0];
    let (menu, action) = page.painting.action(link.id).unwrap();
    let Action::Open { window, .. } = action else {
        panic!("not a link")
    };
    let window = crate::wire::Window::Named(window.clone());
    let main = page.find_window(menu, &window).unwrap();
    assert!(page.part(main).unwrap().url.path() == "/main" && main != menu);
}

#[test]
fn frames_stand_on_the_color_of_their_page() {
    let (server, _) = serve_with(|request| match path(request) {
        "/" => html(
            "<body style='background:#204060'><iframe src=/a></iframe><iframe src=/b></iframe>",
        ),
        "/a" => html("<p>none"),
        "/b" => html("<body style='background:yellow'><p>own"),
        _ => "404 Not Found\r\n\r\n".into(),
    });
    let page = load_all(&server, 60);
    let grid = &page.painting.grid;
    assert_eq!(grid.background(0, 0), [0x20, 0x40, 0x60]);
    assert_eq!(grid.background(0, 1), [255, 255, 0]);
    // The frame is only as wide as the page around it says.
    assert_eq!(grid.background(59, 1), [0x20, 0x40, 0x60]);
}

#[test]
fn links_say_which_window_they_open_in() {
    let page = open(
        "<base target=all><a href=a>a</a> <a href=b target=' main '>b</a> <a href=c target=_blank>c</a>",
        40,
    );
    let windows = page.painting.actions.iter().map(|action| match action {
        Action::Open { window, .. } => window.as_str(),
        _ => panic!("not a link"),
    });
    assert_eq!(windows.collect::<Vec<_>>(), ["all", "main", "_blank"]);
}

#[test]
fn empty_frames_wait_for_links() {
    let (server, requests) = serve_with(|request| {
        if path(request) == "/" {
            html(
                "<iframe name=here style='position:absolute'></iframe><p>behind it<p><a href=/in target=here>Go</a>",
            )
        } else {
            html("<p>inside")
        }
    });
    let mut page = load_all(&server, 40);
    // Nobody would see why the text is not there.
    assert_eq!(lines_of(&page), ["behind it", "Go"]);
    let window = Window::Named("here".into());
    let frame = page.find_window(0, &window).unwrap();
    let request = Request::get(server.join("in").unwrap());
    page.send_frame(0, frame, request, true);
    let runtime = Runtime::new().unwrap();
    let rest = runtime.block_on(crate::finish(&mut page));
    assert!(rest.unwrap().is_none());
    assert_eq!(lines_of(&page), ["inside", "Go"]);
    assert_eq!(paths(&requests), ["/", "/in"]);
}

#[test]
fn pages_of_the_web_do_not_show_files_in_frames() {
    let folder = Temp::new("frames");
    std::fs::create_dir_all(&folder.0).unwrap();
    let file = folder.0.join("secret.html");
    let frame = format!("<iframe src='file://{}'></iframe>", file.display());
    std::fs::write(&file, "<p>secret").unwrap();
    let (server, _) = serve_with({
        let frame = frame.clone();
        move |_| html(&frame)
    });
    assert!(lines_of(&load_all(&server, 200)).is_empty());
    // Files can show other files, as in documentation.
    let other = folder.0.join("start.html");
    std::fs::write(&other, frame).unwrap();
    let start = Url::from_file_path(&other).unwrap();
    assert_eq!(lines_of(&load_all(&start, 200)), ["secret"]);
}

#[test]
fn pages_inside_a_page_share_its_base_address() {
    let (server, _) = serve_with(|_| {
        html(
            "<base href='/sub/?a&amp;b=\"c'><iframe srcdoc='<!doctype html><a href=x>Link</a>'></iframe>",
        )
    });
    let page = load_all(&server, 40);
    let link = page
        .painting
        .grid
        .actions_in(0..page.painting.grid.height())[0];
    let (frame, action) = page.painting.action(link.id).unwrap();
    let Action::Open { address, .. } = action else {
        panic!("{action:?}")
    };
    let part = page.part(frame).unwrap();
    let address = part.resolve(address).unwrap();
    assert_eq!(address, server.join("/sub/x").unwrap());
}
