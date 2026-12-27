use crate::page::Page;
use crate::tests::open;

const TEXT: &str = "The margay is a small wild cat that lives in the forests of Central and South \
    America. It hunts at night, sleeps in trees and climbs down from them with its head first. ";

/// A page with an article of four paragraphs, and with something around it.
fn article(before: &str, inside: &str, after: &str) -> String {
    let text = format!("<p>{TEXT}</p>");
    format!(
        "<title>The margay - Cats of the world</title>{before}<h1>The margay</h1>\
        <div class=text>{text}{inside}{text}{text}{text}</div>{after}"
    )
}

fn read(html: &str, cols: usize) -> Page {
    let mut page = open(html, cols);
    page.read(true);
    page.refit(cols, 40, 0).unwrap();
    page
}

fn lines(page: &Page) -> Vec<String> {
    let text = page.painting.grid.to_text();
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.map(String::from).collect()
}

/// What the reading view shows apart from the usual heading and paragraphs.
fn extra(html: &str) -> String {
    let page = read(html, 100);
    assert!(page.shows_article(), "{html}");
    let text = lines(&page).join(" ");
    let paragraph = TEXT.trim();
    assert_eq!(text.matches(paragraph).count(), 4, "{text}");
    let text = text.replace(paragraph, "");
    let text = text.strip_prefix("The margay").unwrap_or(&text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn only_the_article_is_left_and_everything_comes_back() {
    let html = article(
        "<header>Cats of the world <a href=/>Home</a></header><nav><a href=/a>All cats</a></nav>",
        "",
        "<aside>More cats</aside><footer>Imprint</footer>",
    );
    let mut page = open(&html, 60);
    let before = page.painting.grid.to_text();
    assert!(before.contains("Home") && before.contains("Imprint"));
    page.read(true);
    for _ in 0..3 {
        page.refit(60, 40, 0).unwrap();
        let lines = lines(&page);
        assert_eq!(lines[0], "The margay");
        assert!(lines[1].starts_with("The margay is a small"));
        let text = lines.join(" ");
        for other in ["Home", "All cats", "More cats", "Imprint"] {
            assert!(!text.contains(other), "{other}");
        }
    }
    page.read(false);
    page.refit(60, 40, 0).unwrap();
    assert_eq!(page.painting.grid.to_text(), before);
}

#[test]
fn extras_in_the_article_are_hidden() {
    let hidden = [
        "<div class=share-buttons><p>Share this</p></div>",
        "<div class=newsletterSignup>Get our mails</div>",
        "<section id=related><h2>Related</h2><p>Other cats</p></section>",
        "<my-ad>Buy this</my-ad>",
        "<div class='box RELATED'>Other cats</div>",
        "<nav>Pages</nav>",
        "<table class=nav><tr><td>Pages</table>",
        "<aside>Other cats</aside>",
        "<form>Your name <input></form>",
        "<div role=toolbar>Print</div>",
        "<div style='position:fixed'>Accept</div>",
        "<div><a href=/a>Forests</a> <a href=/b>Cats</a></div>",
        "<div><button>Print</button></div>",
        "<div class=comments><p>I like cats</p></div>",
        "<div style='display:none'>Later</div>",
        "<div style='position:absolute;left:-900px'>Skip</div>",
    ];
    for html in hidden {
        assert_eq!(extra(&article("", html, "")), "", "{html}");
    }
    let shown = [
        "<h2>Forests</h2><p>Wide</p>",
        "<aside class=note>Careful</aside>",
        "<ul><li><a href=/a>Forests</a><li><a href=/b>Cats</a></ul>",
        "<div>By <a href=/a>A cat</a> <time>today</time></div>",
        "<div class=byline><a href=/a>A cat</a> <a href=/b>A dog</a></div>",
        "<p><a href=/a>Forests</a></p>",
        "<table><tr><td>7 kg</table>",
        "<div class=readable>Read on</div>",
        "<h2>Links</h2><nav>Pages</nav><p>Wide</p>",
        "<h2>Links</h2><h3>Wide</h3><p>Wide</p>",
    ];
    for html in shown {
        assert_ne!(extra(&article("", html, "")), "", "{html}");
    }
    let quote = "<blockquote><p>Cats!</p><footer>A cat</footer></blockquote>";
    assert_eq!(extra(&article("", quote, "")), "Cats! A cat");
    // The text can go on in one more part.
    let more = |class: &str| format!("<div class={class}><p>In short: {TEXT}</p></div>");
    let last = |html: &str| lines(&read(html, 100)).join(" ").contains("In short");
    assert!(last(&article("", "", &more("text"))));
    assert!(!last(&article("", "", &more("other"))));
    // Nothing is left under these headings.
    let empty = "<h2>Links</h2><nav>Pages</nav><h3>More links</h3><nav>Pages</nav>";
    let boxed = "<section><div><h2>Links</h2></div><div><nav>Pages</nav></div></section>";
    for empty in [empty, boxed] {
        let mut html = article("", &format!("{empty}<h2>Forests</h2>"), "");
        html.insert_str(html.rfind("</div>").unwrap(), empty);
        assert_eq!(extra(&html), "Forests", "{empty}");
    }
}

#[test]
fn names_from_headings_do_not_hide_sections() {
    // Pages make these from what the heading of a section says.
    for (id, class) in [
        ("SQL-FOR-UPDATE-SHARE", "refsect"),
        ("comments", "section"),
        ("language.tags", "section"),
        ("related-uris", ""),
    ] {
        let section = |id: &str, text: &str| {
            format!("<div id='{id}' class='{class}'><h2>Part {id}</h2><p>{text}</p></div>")
        };
        let own = "Everything that there is to say about this one is in this paragraph.";
        let others = ["one", "two"].map(|id| section(id, own));
        let html = article("", &format!("{}{}", others.concat(), section(id, own)), "");
        assert!(extra(&html).contains(&format!("Part {id} {own}")), "{id}");
    }
    let headings = [
        "nav_through_forests",
        "name-related-cats",
        "comments",
        "ads",
    ];
    for id in headings {
        let html = article("", &format!("<h2 id={id}>Forests</h2><p>Wide</p>"), "");
        assert_eq!(extra(&html), "Forests Wide", "{id}");
    }
    // Without others like it, it is what it is called.
    let html = article(
        "",
        &format!("<div id=comments><p>{}</p></div>", "Cats! ".repeat(20)),
        "",
    );
    assert_eq!(extra(&html), "");
}

#[test]
fn names_of_tools_only_count_for_things_with_little_text() {
    let long = "Climbing down with the head first is rare among cats. ".repeat(6);
    let short = "Send this text to all the people who like small wild cats as much as you.";
    for class in ["share", "nav", "tags", "social-menu"] {
        let of = |text: &str| {
            extra(&article(
                "",
                &format!("<div class={class}><p>{text}</p></div>"),
                "",
            ))
        };
        assert_eq!(of(short), "", "{class}");
        assert_eq!(of(&long), long.trim(), "{class}");
    }
    let html = article("", &format!("<div id=share><p>{short}</p></div>"), "");
    assert_eq!(extra(&html), short);
    let html = article("", "<div id=share>Send this</div>", "");
    assert_eq!(extra(&html), "");
}

#[test]
fn links_do_not_make_a_menu_of_everything() {
    let link = |text: &str| format!("<a href='/{text}'>{text}</a>");
    let links = ["Forests", "Savannas", "Mountains", "Riverbanks"].map(link);
    let links = links.join(" ");
    let many = [links.as_str(); 4].join(" ");
    let text = "It also lives in all of these places as long as there are trees to sleep in: ";
    let shown = [
        // A paragraph, however many links it has.
        format!("<div><p>{text}{many}</p></div>"),
        // The links of a heading to itself.
        "<div><h2><a href='#part'>5.</a> <a href='#notes'>Notes</a></h2>None.</div>".to_string(),
        // The text of a comment that has links under it.
        format!("<div>{text}<div>{many}</div></div>"),
        format!("<div role=note class=nav>See also: {links}</div>"),
        // Something from elsewhere that the page is about.
        "<div><h3><a href=https://cats.example/toy>Toy</a></h3><div>$9 \
            <a href=https://cats.example/toy>Buy it there</a></div></div>"
            .to_string(),
    ];
    for html in shown {
        assert_ne!(extra(&article("", &html, "")), "", "{html}");
    }
    let hidden = [
        format!("<div>{links}</div>"),
        format!("<div><p>{many}</p></div>"),
        "<div><h3><a href=/toy>Toy</a></h3><div>$9 <a href=/toy>Buy it here</a></div></div>"
            .to_string(),
        // This leads to no other site.
        "<div><h3><a href='mailto:a@cats.example'>Mail</a></h3><a href=/ask>Ask us here</a></div>"
            .to_string(),
    ];
    for html in hidden {
        assert_eq!(extra(&article("", &html, "")), "", "{html}");
    }
}

#[test]
fn descriptions_of_missing_pictures_stay_like_pictures() {
    let words = "A small cat with large eyes on a branch in the forest at night, seen from below";
    let image = format!("<img src='' alt='{words}'>");
    for picture in [
        image.clone(),
        format!("<div>{image}</div>"),
        format!("<div class=wide><a href=/large>{image}</a></div>"),
        format!("<div><div><a href=/1>{image}</a></div></div>"),
        format!("<div><button>{image}</button></div>"),
    ] {
        assert_eq!(extra(&article("", &picture, "")), words, "{picture}");
    }
    // They are not what an article consists of.
    let teaser = format!("<p><a href=/a>{image}</a> {image}</p>");
    let page = read(
        &format!("<h1>Pictures</h1><div>{}</div>", teaser.repeat(9)),
        60,
    );
    assert!(!page.shows_article());
}

#[test]
fn headings_stay_if_there_is_something_under_them() {
    let edit = "<span class=editsection><a href=/edit>edit</a></span>";
    let heading = format!("<div><h2>Forests</h2>{edit}</div>");
    let picture = "<svg width=20 height=20><rect width=20 height=20 /></svg>";
    for under in [
        "<p>Wide</p>",
        "Wide",
        "<div><div>Wide</div></div>",
        "<ul><li>Wide</ul>",
        picture,
        "<img src='' alt=Wide>",
    ] {
        for more in ["", "<h3>More</h3><nav>Pages</nav>"] {
            let html = article("", &format!("{heading}{more}{under}{heading}"), "");
            assert_eq!(extra(&html).matches("Forests").count(), 2, "{under} {more}");
        }
    }
    // The page has nothing there itself, and the title always stays.
    let html = article("", "<h2>Forests</h2><h2>Cats</h2>", "");
    assert_eq!(extra(&html), "Forests Cats");
    let html = article("", "", "").replace(
        "</h1><div class=text>",
        "</h1><nav>Pages</nav><h1>Cats</h1>",
    );
    let html = html.replace("<h1>The", "<div class=text><h1>The");
    assert_eq!(lines(&read(&html, 100))[..2], ["The margay", "Cats"]);
}

#[test]
fn lists_of_other_pages_are_hidden() {
    let list = |item: &str| item.repeat(4);
    let after = |list: &str| article("<main>", &format!("<div>{list}</div>"), "</main>");
    let picture = "<svg width=20 height=20><rect width=20 height=20 /></svg>";
    let text = "These cats live in other places than the margay, and most of them are larger.";
    let teaser = format!("<div>{picture}<h3><a href=/other>Other cats</a></h3><p>{text}</p></div>");
    assert_eq!(extra(&after(&list(&teaser))), "");
    let shown = [
        // One of them can be part of the text.
        teaser.clone(),
        list(&teaser.replace("/other", "https://b.test/other")),
        list(&teaser.replace("/other", "#other")),
        list(&teaser.replace(picture, "")),
        list(&teaser.replace(text, &text.repeat(3))),
        list(&teaser) + &"<div>Cats</div>".repeat(2),
    ];
    for html in shown {
        assert!(extra(&after(&html)).contains("Other cats"), "{html}");
    }
    // This is all that a front page has.
    let page = read(&format!("<main>{}</main>", teaser.repeat(9)), 100);
    assert!(page.shows_article());
    assert_eq!(lines(&page).join(" ").matches("Other cats").count(), 9);
}

#[test]
fn the_heading_is_found_where_pages_put_it() {
    let first = |html: &str| lines(&read(html, 100)).swap_remove(0);
    let text = format!("<p>{TEXT}</p>").repeat(4);
    let page = |head: &str| {
        format!(
            "<title>Margays in the wild | Cats of the world</title>\
            <div>{head}</div><div><div>{text}</div></div>"
        )
    };
    let start = TEXT.split(" lives").next().unwrap();
    let found = [
        "<h1>Margays in the wild</h1>",
        "<h1>Cats of the world</h1><h2>Margays in the wild</h2>",
        "<h1><a href=/>Margays in the wild</a></h1><h1>Margays in the wild</h1>",
        "<nav><h1>Cats</h1></nav><h1>Margays in the wild</h1><h2>Newest</h2>",
        // Nothing here says so, but the title does.
        "<h3>Newest</h3><div><b>Margays in the Wild</b></div>",
    ];
    for head in found {
        let line = first(&page(head)).to_lowercase();
        assert_eq!(line, "margays in the wild", "{head}");
    }
    let missing = [
        "<h1><a href=/>Cats of the world</a></h1>",
        "<h3>Newest</h3>",
        "<nav><h1>Cats</h1></nav>",
    ];
    for head in missing {
        assert!(first(&page(head)).starts_with(start), "{head}");
    }
    // A menu that has the name too is only needed without a heading.
    let menu = "<div><a href=/a>Cats of the world</a> <a href=/b>Margays in the wild</a></div>";
    let has_menu = |head: &str| {
        let html = page(head).replacen("<p>", &format!("{menu}<p>"), 1);
        lines(&read(&html, 100)).join(" ").contains("Cats of")
    };
    assert!(has_menu(""));
    assert!(!has_menu("<h1>Margays in the wild</h1>"));
    // Who has written it stands between the heading and the text.
    let html = page("<h1>Margays in the wild</h1><p>By A. Cat</p><nav>Menu</nav>");
    assert_eq!(lines(&read(&html, 100))[1], "By A. Cat");
    // The text has its own.
    let html = page("<h1>Cats</h1>").replacen("<p>", "<h1>Margays</h1><p>", 1);
    assert_eq!(first(&html), "Margays");
}

#[test]
fn a_page_without_an_article_stays_as_it_is() {
    let links = "<a href=/a>All about the small wild cats that live in the forests</a><br>";
    let pages = [
        String::new(),
        "<p>Hello</p>".into(),
        links.repeat(30),
        format!("<nav><p>{}</p></nav>", TEXT.repeat(9)),
        format!("<p>{}</p>", TEXT.repeat(2)),
        "<p>One short line</p>".repeat(90),
        format!("<p style='display:none'>{}</p>", TEXT.repeat(9)),
    ];
    for html in pages {
        let mut page = open(&html, 80);
        let before = page.painting.grid.to_text();
        page.read(true);
        page.refit(80, 40, 0).unwrap();
        assert!(!page.shows_article() && page.lacks_article(), "{html}");
        assert_eq!(page.painting.grid.to_text(), before);
    }
    // A short text is enough if the title says what it is.
    let html = format!(
        "<title>The margay - Cats</title><h1>The margay</h1><p>{}</p>",
        TEXT.repeat(2)
    );
    assert!(read(&html, 80).shows_article());
}

#[test]
fn comments_do_not_count_as_the_article() {
    let replies = format!(
        "<div id=comments>{}</div>",
        format!("<p>I disagree. {TEXT}</p>").repeat(20)
    );
    assert_eq!(extra(&article("", "", &replies)), "");
    // Without anything else, they are what there is to read.
    let page = read(&replies, 100);
    assert!(page.shows_article());
    let text = lines(&page).join(" ");
    assert_eq!(text.matches("I disagree").count(), 20);
}

#[test]
fn the_article_gets_a_column_of_its_own() {
    // The start and the end of its first line.
    let place = |page: &Page| {
        let text = page.painting.grid.to_text();
        let line = text.lines().find(|line| line.contains("The margay is"));
        let line = line.unwrap_or_else(|| panic!("{text}"));
        let start = line.len() - line.trim_start().len();
        (start, line.trim_end().chars().count())
    };
    let ways = [
        "",
        // Boxes around it that are narrow, somewhere else, or move it.
        "<div style='width:200px;margin-left:300px'>",
        "<div style='float:right;width:30%'>",
        "<div style='position:absolute;left:200px;top:900px;width:200px'>",
        "<div style='display:flex'><div style='width:500px'>Menu</div><div style='width:100px'>",
        "<div style='display:grid;grid-template-columns:3fr 1fr'><div>Menu</div><div>",
        "<div style='padding:0 100px;border:10px solid'>",
        "<div style='height:40px;overflow:hidden'>",
    ];
    for way in ways {
        let page = read(&article(way, "", ""), 100);
        let (start, end) = place(&page);
        assert!((9..=11).contains(&start), "{way}: {start}");
        assert!((85..=91).contains(&end), "{way}: {end}");
        let narrow = read(&article(way, "", ""), 40);
        let (start, end) = place(&narrow);
        assert!(
            start <= 1 && (32..=40).contains(&end),
            "{way}: {start} {end}"
        );
        assert_eq!(lines(&narrow)[0], "The margay");
    }
    // Not every element is a box.
    let text = format!("<p>{TEXT}</p>").repeat(4);
    for (before, after) in [
        ("<table><tr><td>", "</table>"),
        ("<div><my-text>", "</my-text></div>"),
        (
            "<div style='display:flex'><div>Menu</div><div style='display:inline-block'>",
            "</div></div>",
        ),
    ] {
        let page = read(&format!("<nav>Menu</nav>{before}{text}{after}"), 100);
        let (start, end) = place(&page);
        assert!(
            (9..=11).contains(&start) && (85..=91).contains(&end),
            "{before}: {start} {end}"
        );
    }
    // This uses its column to the end even if the page does not.
    let narrow = [
        "<div style='width:300px'>",
        "<div style='padding:0 200px'>",
        "<div style='margin-left:300px'>",
        "<div style='display:grid;grid-template-columns:200px 1fr 200px'><p>",
    ];
    let long = TEXT.repeat(2);
    for around in narrow {
        let html = article("", &format!("{around}<p>First. {long}</p></div>"), "");
        let page = read(&html, 100);
        let lines = lines(&page);
        let line = lines
            .iter()
            .find(|line| line.starts_with("First."))
            .unwrap();
        assert!(line.chars().count() >= 70, "{around}: {line}");
    }
    // Things that are not paragraphs stay beside each other.
    let html = "<div style='display:flex'><div style='width:200px'>Weight</div>\
        <div style='width:200px'>3 kg</div></div>";
    let lines = lines(&read(&article("", html, ""), 100));
    let is_beside = |line: &String| line.starts_with("Weight") && line.ends_with("3 kg");
    assert!(lines.iter().any(is_beside), "{lines:?}");
}

#[test]
fn nothing_sticks_out_of_the_column() {
    let mark = |style: &str| {
        let html = format!("<div style='height:16px;{style}'>&lt;x</div>");
        let page = read(&article("", &html, ""), 120);
        let text = page.painting.grid.to_text();
        let line = text.lines().find(|line| line.contains("<x")).unwrap();
        line.find("<x").unwrap()
    };
    let inside = 20..=22;
    assert!(inside.contains(&mark("")));
    assert!(inside.contains(&mark("margin-left:-150px")));
    assert!(inside.contains(&mark("position:absolute;left:-150px;width:300px")));
    assert!(inside.contains(&mark("float:right;width:600px;margin-right:-300px")));
    assert!(inside.contains(&mark("float:right;width:500px")));
    // This leaves enough room for the text beside it.
    assert!(mark("float:right;width:200px") > 60);
    // The page has kept this place free for it.
    let html = "<div style='position:relative;padding-top:96px'>\
        <div style='position:absolute;top:0;left:0;width:100%;height:96px'>Over</div></div>";
    let page = read(&article("", html, ""), 100);
    let text = page.painting.grid.to_text();
    let rows: Vec<_> = text.lines().map(str::trim).collect();
    let over = rows.iter().position(|row| *row == "Over").unwrap();
    assert!(
        rows[over - 2..over]
            .iter()
            .any(|row| row.ends_with("first."))
    );
}

#[test]
fn the_article_starts_at_the_top() {
    let room = "<div style='height:90px'></div>";
    let html = article(
        &format!("{room}<div style='padding-top:90px'>{room}"),
        "",
        "</div>",
    )
    .replace("<h1>", "<h1 style='margin-top:90px'>");
    let rows = |page: Page| {
        let text = page.painting.grid.to_text();
        text.lines()
            .take_while(|line| line.trim().is_empty())
            .count()
    };
    assert!(rows(open(&html, 80)) > 15);
    assert_eq!(rows(read(&html, 80)), 0);
    // The empty box is in the article itself.
    let html = article("", "", "").replace("<h1>The margay</h1>", "");
    let html = html.replace("<div class=text>", &format!("<div class=text>{room}"));
    assert_eq!(rows(read(&html, 80)), 0);
}

#[test]
fn what_sticks_out_of_a_box_beside_the_page_can_be_read() {
    let outside =
        "<div style='width:20px;margin-left:-60px'><div style='margin-left:80px;width:600px'>";
    assert_eq!(extra(&article(outside, "", "</div></div>")), "");
    let hidden = "<div style='margin-left:-2000px;width:900px'><h2>Skip</h2></div>";
    assert_eq!(extra(&article("", hidden, "")), "");
}

#[test]
fn the_same_text_stays_at_the_top_of_the_screen() {
    let marks: String = (0..30).map(|n| format!("<p>Part{n}. {TEXT}</p>")).collect();
    let menu = "<nav><p>Menu</p><p>Menu</p><p>Menu</p></nav>";
    let mut page = open(&article(menu, &marks, menu), 100);
    let row = |page: &Page, mark: &str| {
        let text = page.painting.grid.to_text();
        text.lines().position(|line| line.contains(mark)).unwrap()
    };
    let top = row(&page, "Part20.");
    page.read(true);
    let top = page.refit(100, 40, top).unwrap();
    assert_eq!(top, row(&page, "Part20."));
    let top = page.refit(50, 40, top).unwrap();
    assert_eq!(top, row(&page, "Part20."));
    page.read(false);
    let top = page.refit(50, 40, top).unwrap();
    assert_eq!(top, row(&page, "Part20."));
    // What is there is not in the article.
    page.read(true);
    assert_eq!(page.refit(50, 40, 2).unwrap(), 0);
}

#[test]
fn links_and_fields_still_work() {
    let html = article(
        "",
        "<p>See <a href=/dogs>dogs</a></p><h2 id=part>Dogs</h2>",
        "",
    );
    let page = read(&html, 100);
    let grid = &page.painting.grid;
    let text = grid.to_text();
    let row = text
        .lines()
        .position(|line| line.contains("See dogs"))
        .unwrap();
    let below = text.lines().position(|line| line.trim() == "Dogs").unwrap();
    assert_eq!(page.painting.anchors["part"], below);
    assert!(row < below && !page.painting.actions.is_empty());
}

#[test]
fn components_can_hold_everything_in_an_article() {
    let component = |tree: &str, content: &str| {
        format!("<x-a><template shadowrootmode=open>{tree}</template>{content}</x-a>")
    };
    let page = |heading: &str, text: &str| {
        format!(
            "<title>The margay - Cats of the world</title><nav><a href=/>Home</a></nav>{heading}{text}"
        )
    };
    // So little text is only an article if there is a heading that says what the page is called.
    let text = format!("<p>{TEXT}</p>").repeat(2);
    let heading = component(
        "<style>h1 { color: red }</style><h1><slot></slot></h1>",
        "The margay",
    );
    let shown = lines(&read(&page(&heading, &text), 60));
    assert_eq!(shown[0], "The margay");
    assert_eq!(
        shown[1..],
        lines(&read(&page("<h1>The margay</h1>", &text), 60))[1..]
    );

    // Links in a list are no menu.
    let list = "<ul><li><a href=/1>One source</a></li><li><a href=/2>Other source</a></li></ul>";
    let list = component("<div><slot></slot></div>", list);
    assert_eq!(
        extra(&article("", &list, "")),
        "• One source • Other source"
    );
}
