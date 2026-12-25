//! Areas that scroll are open in drawings, but not for scripts.

use super::*;

/// Runs a page with a header, two areas beside each other that scroll, and a footer.
fn app(more: &str) -> Running {
    Running::start(&format!(
        "<style>
            html, body {{ height: 100%; margin: 0 }}
            body {{ display: flex; flex-direction: column }}
            header, footer {{ height: 32px }}
            #middle {{ display: flex; flex: 1; min-height: 0 }}
            #main {{ flex: 1; overflow: auto; position: relative }}
            #side {{ width: 96px; overflow: auto }}
            p {{ margin: 0; height: 16px }}
        </style>
        <header>head</header>
        <div id=middle><div id=side></div><div id=main></div></div>
        <footer>foot</footer>
        <script>
            const fill = (el, name, count) => {{ for (let i = 1; i <= count; i++) {{ const p = document.createElement('p'); p.id = name + i; p.textContent = name + ' ' + i; el.append(p); }} }};
            const say = (name) => console.log(name, scrollY, side.scrollTop, main.scrollTop);
            fill(side, 'entry', 30); fill(main, 'row', 60);
        </script>{more}"
    ))
}

/// Scrolls as the user would, and gives what scripts log then.
fn scroll_to(page: &mut Running, row: usize) -> Vec<String> {
    page.log.clear();
    page.tell(ToPage::Scroll(row));
    page.catch_up();
    page.log.iter().map(|line| line[5..].to_owned()).collect()
}

/// Clicks on something. Gives the row that the page wants on screen then, and what scripts log.
fn click(page: &mut Running, text: &str) -> (Option<usize>, Vec<String>) {
    page.log.clear();
    page.click(text);
    let row = page.view().scroll;
    page.catch_up();
    // It only wants that once.
    assert_eq!(page.view().scroll, None);
    let log = page.log.iter().map(|line| line[5..].to_owned());
    (row, log.collect())
}

#[test]
fn everything_in_areas_that_scroll_is_shown() {
    let page = app("");
    let text = page.text();
    let lines: Vec<_> = text.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines[..2], ["head", "entry 1     row 1"]);
    assert_eq!(lines[30..32], ["entry 30    row 30", "            row 31"]);
    assert_eq!(lines[60..], ["            row 60", "foot"]);
}

#[test]
fn scripts_measure_areas_that_scroll_like_elsewhere() {
    let mut page = app("<script>
        const measure = () => console.log(innerHeight, document.documentElement.scrollHeight, main.clientHeight, main.scrollHeight, side.scrollHeight, main.getBoundingClientRect().height, document.querySelectorAll('[ocelot-full], [style]').length);
        measure(); document.onscroll = main.onscroll = measure;
    </script>");
    let sizes = "320 320 256 960 480 256 0";
    assert_eq!(page.log, [format!("log: {sizes}")]);
    assert_eq!(scroll_to(&mut page, 5), [sizes]);
}

#[test]
fn scripts_do_not_see_what_opens_areas() {
    let mut page = app("<script>
        main.style.color = 'red'; main.style.maxHeight = '200px';
        main.onscroll = () => {
            const names = (style) => [...style].filter((name) => name.includes('ocelot')).length;
            console.log(main.outerHTML.split('>')[0], main.style.length, names(main.style), names(getComputedStyle(main)), getComputedStyle(main).maxHeight);
        };
    </script>");
    let expected = "<div id=\"main\" style=\"color: red; max-height: 200px;\" 2 0 0 200px";
    assert_eq!(scroll_to(&mut page, 5), [expected]);
    assert_eq!(scroll_to(&mut page, 6), [expected]);
    assert!(page.text().contains("row 60"));
}

#[test]
fn areas_scroll_with_the_page() {
    let mut page = app("<script>
        main.onscroll = () => { say('main'); console.log(row1.getBoundingClientRect().top, main.getBoundingClientRect().top); };
        side.addEventListener('scroll', () => say('side'));
        addEventListener('scroll', () => say('page'));
    </script>");
    // What is on screen is where scripts think that it is.
    assert_eq!(page.text().lines().nth(2), Some("entry 1     row 1"));
    assert_eq!(
        scroll_to(&mut page, 10),
        ["side 0 160 160", "main 0 160 160", "-128 32"]
    );
    // One of them is at its end.
    assert_eq!(
        scroll_to(&mut page, 20),
        ["side 0 224 320", "main 0 224 320", "-288 32"]
    );
    assert_eq!(page.view().painting.grid.height(), 64);
    assert_eq!(scroll_to(&mut page, 44), ["main 0 224 704", "-672 32"]);
    assert_eq!(
        scroll_to(&mut page, 0),
        ["side 0 0 0", "main 0 0 0", "32 32"]
    );
}

#[test]
fn scripts_can_scroll_areas() {
    let mut page = app(
        "<button id=a>up</button> <button id=b>down</button> <button id=c>beside</button>
        <button id=d>show</button> <button id=e>near</button> <button id=f>new</button>
        <a href='#row50'>jump</a>
        <script>
            const foot = document.querySelector('footer');
            foot.append(...document.querySelectorAll('button, a'));
            a.onclick = () => { main.scrollTop = 0; };
            b.onclick = () => { main.scrollTo(0, 1e9); say('at'); };
            c.onclick = () => { side.scrollBy({ top: 48 }); say('at'); };
            d.onclick = () => { row30.scrollIntoView(); say('at'); };
            e.onclick = () => { entry30.scrollIntoView({ block: 'nearest' }); say('at'); };
            f.onclick = () => {
                const other = document.createElement('div');
                fill(other, 'new', 40);
                main.replaceWith(other);
                other.id = 'main';
            };
            main.onscroll = () => say('scroll');
        </script>",
    );
    let row = |page: &Running, text: &str| {
        let text_of_page = page.text();
        text_of_page.lines().position(|line| line.ends_with(text))
    };
    scroll_to(&mut page, 40);
    assert_eq!(
        click(&mut page, "up"),
        (Some(0), vec!["scroll 0 224 0".into()])
    );
    // The end of the area is on screen then, with the footer.
    let log = vec!["at 0 224 704".into(), "scroll 0 224 704".into()];
    assert_eq!(click(&mut page, "down"), (Some(44), log));
    // Moving something at the side does not move what the user reads.
    scroll_to(&mut page, 3);
    let log = vec!["at 0 96 48".into()];
    assert_eq!(click(&mut page, "beside"), (None, log));
    let log = vec!["at 0 224 48".into()];
    assert_eq!(click(&mut page, "near"), (None, log));
    // Elements are as far down on screen as in the area, which starts below the header.
    for (name, target, top) in [("show", "row 30", 464), ("jump", "row 50", 704)] {
        scroll_to(&mut page, 1);
        let (first, log) = click(&mut page, name);
        assert_eq!(first, Some(top / 16));
        assert_eq!(log.last().unwrap(), &format!("scroll 0 16 {top}"));
        let shown = first.unwrap()..first.unwrap() + 20;
        assert!(shown.contains(&row(&page, target).unwrap()), "{target}");
    }
    // Another page of the app starts at its top.
    scroll_to(&mut page, 30);
    assert_eq!(click(&mut page, "new").0, Some(0));
}

#[test]
fn lists_load_more_when_the_user_gets_to_their_end() {
    for how in [
        "new IntersectionObserver(([e]) => e.isIntersecting && more(), { root: main }).observe(end);",
        "new IntersectionObserver(([e]) => e.isIntersecting && more()).observe(end);",
        "main.onscroll = () => main.scrollTop + main.clientHeight >= main.scrollHeight - 50 && more();",
    ] {
        let mut page = app(&format!(
            "<script>
                const end = document.createElement('p'); end.id = 'end'; end.textContent = 'loading'; main.append(end);
                const more = () => setTimeout(() => {{ fill(main, 'more', 20); main.append(end); }}, 5);
                {how}
            </script>"
        ));
        for rows in [65, 85, 105] {
            assert_eq!(page.view().painting.grid.height(), rows, "{how}");
            scroll_to(&mut page, rows - 20);
        }
    }
}

#[test]
fn pages_go_on_below_areas_that_scroll() {
    let mut page = Running::start(
        "<style>body { margin: 0 } p { margin: 0; height: 16px }</style>
        <div id=a></div><div id=box style='height:160px;overflow:auto'></div><div id=b></div>
        <button onclick='b1.scrollIntoView()'>below</button>
        <button onclick='box30.scrollIntoView()'>inside</button>
        <script>
            const fill = (el) => { for (let i = 1; i <= 40; i++) { const p = document.createElement('p'); p.id = el.id + i; p.textContent = el.id + ' ' + i; el.append(p); } };
            fill(a); fill(box); fill(b);
            addEventListener('scroll', () => console.log('page', scrollY));
            box.onscroll = () => console.log('box', box.scrollTop);
        </script>",
    );
    assert_eq!(scroll_to(&mut page, 30), ["page 480"]);
    assert_eq!(scroll_to(&mut page, 50), ["box 160", "page 640"]);
    assert_eq!(scroll_to(&mut page, 60), ["box 320"]);
    assert_eq!(scroll_to(&mut page, 71), ["box 480", "page 656"]);
    assert_eq!(scroll_to(&mut page, 90), ["page 960"]);
    assert_eq!(scroll_to(&mut page, 0), ["box 0", "page 0"]);
    let log = vec!["page 800".into()];
    assert_eq!(click(&mut page, "below"), (Some(80), log));
    let (row, _) = click(&mut page, "inside");
    let text = page.text();
    let line = text.lines().nth(row.unwrap());
    assert_eq!(line, Some("box 30"));
}

#[test]
fn scripts_can_move_things_sideways() {
    let mut page = Running::start(
        "<div id=row style='width:160px;height:16px;overflow:hidden;white-space:nowrap'>\
        <span style='display:inline-block;width:160px'>first</span>\
        <span style='display:inline-block;width:160px'>second</span></div>
        <button onclick='row.scrollBy({ left: 164 }); console.log(row.scrollTop, row.scrollLeft > 100)'>next</button>",
    );
    assert!(page.text().contains("first") && !page.text().contains("second"));
    page.click("next");
    assert!(!page.text().contains("first") && page.text().contains("second"));
    assert_eq!(page.log, ["log: 0 true"]);
}

#[test]
fn areas_stay_open_while_styles_arrive() {
    let mut page = app("<button onclick='add()'>add</button><script>
        const foot = document.querySelector('footer');
        foot.append(document.querySelector('button'));
        const add = () => {
            const link = document.createElement('link');
            link.rel = 'stylesheet'; link.href = '/held.css';
            document.head.append(link);
            row1.textContent = 'changed';
        };
    </script>");
    scroll_to(&mut page, 40);
    let button = page.find("add");
    page.tell(ToPage::Click(button));
    let id = loop {
        page.next();
        assert_eq!(page.view().painting.grid.height(), 64);
        if let Some(FromPage::Fetch(fetch)) = page.said.last() {
            break fetch.id;
        }
    };
    // Nothing can be laid out now, so the page should not be drawn either.
    page.page
        .set_read_timeout(Some(Duration::from_millis(400)))
        .unwrap();
    assert!(wire::read::<FromPage>(&mut page.page).is_err());
    page.page
        .set_read_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    page.tell(ToPage::Answer {
        id,
        result: Ok(Answer {
            status: 200,
            url: "https://a.test/held.css".into(),
            headers: vec![("content-type".into(), "text/css".into())],
            body: b"header { height: 48px }".to_vec(),
            is_whole: true,
        }),
    });
    page.catch_up();
    assert_eq!(page.view().painting.grid.height(), 65);
    assert_eq!(page.view().scroll, None);
    assert!(page.text().contains("changed"));
}

#[test]
fn chats_start_at_their_end() {
    // The first element is at the bottom, and the area scrolls up from there.
    let mut page = app("<script>
            main.replaceChildren();
            Object.assign(main.style, { display: 'flex', flexDirection: 'column-reverse' });
            fill(main, 'message', 60);
            for (const el of main.children) el.style.flexShrink = 0;
            main.onscroll = () => console.log(main.scrollTop);
            console.log(main.scrollTop);
        </script>");
    assert_eq!(page.log, ["log: 0"]);
    let last = page.view().painting.grid.height() - 20;
    assert_eq!(page.view().scroll, Some(last));
    assert_eq!(scroll_to(&mut page, last - 10), ["-160"]);
    assert_eq!(scroll_to(&mut page, 0), ["-704"]);
    assert_eq!(scroll_to(&mut page, last), ["0"]);
}

/// Runs a page with long lines in areas that scroll sideways, between other lines.
fn code(more: &str) -> Running {
    Running::start(&format!(
        "<style>
            body {{ margin: 0 }} p, pre {{ margin: 0; height: 16px }}
            pre {{ height: auto; overflow-x: auto }}
        </style>
        <pre id=first></pre><div id=middle></div><pre id=second></pre><div id=rest></div>
        <script>
            const words = 'word '.repeat(60);
            first.textContent = second.textContent = words;
            const fill = (el, name, count) => {{ for (let i = 1; i <= count; i++) {{ const p = document.createElement('p'); p.id = name + i; p.textContent = name + ' ' + i; el.append(p); }} }};
            fill(middle, 'row', 30); fill(rest, 'last', 30);
            const top_of = (el) => el.getBoundingClientRect().top;
            const say = () => console.log(scrollY, top_of(row1), top_of(last1));
        </script>{more}"
    ))
}

#[test]
fn scripts_do_not_see_that_long_lines_wrap() {
    let mut page = code(
        "<script>
            say(); console.log(first.clientHeight, document.documentElement.scrollHeight);
            addEventListener('scroll', say);
        </script>",
    );
    assert_eq!(page.log, ["log: 0 16 512", "log: 16 992"]);
    let find = |page: &Running, text: &str| {
        let text_of_page = page.text();
        text_of_page.lines().position(|line| line == text).unwrap()
    };
    // The lines need several rows, for which the page seems to wait.
    let (row, last) = (find(&page, "row 1"), find(&page, "last 1"));
    assert_eq!(last - row - 30, row);
    assert!(row > 4);
    assert!(scroll_to(&mut page, row - 1).is_empty());
    assert_eq!(scroll_to(&mut page, row), ["16 0 496"]);
    assert_eq!(scroll_to(&mut page, row + 10), ["176 -160 336"]);
    assert_eq!(scroll_to(&mut page, last + 5), ["592 -576 -80"]);
    assert_eq!(scroll_to(&mut page, 0), ["0 16 512"]);
}

#[test]
fn scripts_do_not_see_that_boxes_get_narrower() {
    let mut page = Running::start(
        "<style>body { margin: 0 } #a, #b { margin-left: 80px; width: 800px }</style>
        <button>look</button>
        <div id=a style='color: red'>the first word in a box with a margin that is far too wide for this</div>
        <div id=b>another one that is far too wide for this window as well</div>
        <script>
            const look = (el) => [el.getAttribute('style'), el.getAttributeNames().join(), el.offsetWidth].join(' ');
            document.querySelector('button').onclick = () => { console.log(look(a)); console.log(look(b)); };
        </script>",
    );
    let is_whole = |page: &Running| {
        let text = page.text().split_whitespace().collect::<Vec<_>>().join(" ");
        text.contains("too wide for this another") && text.contains("window as well")
    };
    assert!(is_whole(&page), "{}", page.text());
    let seen = ["color: red id,style 800", " id 800"];
    for _ in 0..2 {
        assert_eq!(click(&mut page, "look").1, seen);
        assert!(is_whole(&page), "{}", page.text());
    }
}

#[test]
fn scripts_find_things_below_long_lines() {
    let mut page = code(
        "<button id=a>show</button> <a href='#last5'>jump</a>
        <script>
            first.before(a, document.querySelector('a'));
            a.onclick = () => { row10.scrollIntoView(); say(); };
        </script>",
    );
    let find = |page: &Running, text: &str| {
        let text_of_page = page.text();
        text_of_page.lines().position(|line| line == text)
    };
    let (row, last) = (find(&page, "row 10"), find(&page, "last 5"));
    assert_eq!(click(&mut page, "show").0, row);
    scroll_to(&mut page, 0);
    assert_eq!(click(&mut page, "jump").0, last);
}

#[test]
fn areas_stay_scrolled_to_the_side() {
    let mut page = code(
        "<button>draw</button>
        <script>
            first.scrollLeft = 160;
            const left = () => console.log(first.scrollLeft, first.getAttributeNames().join());
            document.querySelector('button').onclick = () => { row1.append('!'); left(); };
            addEventListener('scroll', left);
        </script>",
    );
    // The start can be seen too.
    let words = |page: &Running| page.text().matches("word").count();
    assert_eq!(words(&page), 120);
    assert_eq!(click(&mut page, "draw").1, ["160 id"]);
    assert_eq!(words(&page), 120);
    assert_eq!(scroll_to(&mut page, 20), ["160 id"]);
}
