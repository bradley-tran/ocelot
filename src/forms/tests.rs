use super::*;
use crate::page::frames::Element;
use crate::page::{self, Page};
use crate::paint::{Action, Area};

fn open(html: &str) -> Page {
    let html = format!("<!doctype html><style>body {{ margin: 0 }}</style>{html}");
    let url = Url::parse("https://user:pw@a.test/dir/page?old=1#part").unwrap();
    let mut doc = page::parse_still(&html.into(), 60, 40, Some(url.to_string()), None, "");
    doc.resolve_at_time_origin();
    Page::new(url, doc, 60).unwrap()
}

/// The controls that the user can pick, in the order they are drawn.
fn controls(page: &Page) -> Vec<NodeId> {
    let grid = &page.painting.grid;
    let spots = grid.actions_in(0..grid.height()).into_iter();
    spots
        .filter_map(|spot| match page.painting.actions[spot.id as usize] {
            Action::Use(control) => Some(control),
            _ => None,
        })
        .collect()
}

fn text(page: &Page) -> String {
    let text = page.painting.grid.to_text();
    let lines = text.lines().filter(|line| !line.is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

/// Sends the form of a page's last control. Gives the address and body.
fn submit(page: &Page) -> (String, String) {
    let request = page.submit(*controls(page).last().unwrap()).unwrap();
    let body = match request.body {
        Body::Bytes(bytes) => String::from_utf8(bytes.to_vec()).unwrap(),
        _ => String::new(),
    };
    (request.url.into(), body)
}

fn query(html: &str) -> String {
    let (url, _) = submit(&open(&format!("<form action=/s>{html}<button>Go")));
    url.strip_prefix("https://user:pw@a.test/s?")
        .unwrap()
        .to_owned()
}

#[test]
fn controls_show_their_value() {
    let page = open(
        "<input value=abc size=5>|<input placeholder=hint size=5>|<input type=password value=abc size=5>|<br>\
         <input type=checkbox>a <input type=checkbox checked>b <input type=radio>c <input type=radio checked>d<br>\
         <select><option>One<option selected>Two</select>|<input type=submit><input type=reset><br>\
         <INPUT TYPE=SUBMIT VALUE=Old><input type=image alt=Pic> <input type=date><br>\
         <textarea rows=2 cols=9>first line</textarea>",
    );
    assert_eq!(
        text(&page),
        "abc  |hint |•••  |\n\
         □ a ■ b ○ c ● d\n\
         Two ▾| Submit  Reset\n\
         \u{20}Old Pic yyyy-mm-dd\n\
         first\n\
         line"
    );
}

#[test]
fn fields_stand_out_from_the_page() {
    let page = open("<input size=3>");
    let grid = &page.painting.grid;
    assert!(grid.background(0, 0) != [255; 3] && grid.background(2, 0) != [255; 3]);
    assert_eq!(page.painting.grid.height(), 1);
}

fn area_of(page: &Page, node: NodeId) -> &Area {
    page.field_area(Element { frame: 0, node }).unwrap()
}

#[test]
fn fields_are_as_wide_as_the_page_says() {
    let width = |field: &str| {
        let page = open(field);
        area_of(&page, controls(&page)[0]).cols.len()
    };
    assert_eq!(width("<input>"), 20);
    assert_eq!(width("<input size=7>"), 7);
    assert_eq!(width("<input size=0>"), 20);
    assert_eq!(width("<input size=7 style='width:80px'>"), 10);
    let padded = "padding:0 16px;box-sizing:border-box";
    assert_eq!(width(&format!("<input size=7 style='{padded}'>")), 7);
    assert_eq!(width("<textarea cols=9></textarea>"), 9);
}

#[test]
fn tall_controls_keep_their_text_in_the_middle() {
    let page = open("<div style='height:5px'></div><input value=x style='height:44px;padding:0'>");
    let area = area_of(&page, controls(&page)[0]);
    assert_eq!(area.rows, 1..2);
    let shaded = |row| page.painting.grid.background(0, row) != [255; 3];
    assert_eq!([0, 1, 2, 3].map(shaded), [true, true, true, false]);
}

#[test]
fn only_usable_controls_can_be_picked() {
    let page = open(
        "<form><input type=hidden name=h><input disabled><input readonly value=x>\
         <button type=button>js</button><fieldset disabled><legend><input></legend><input></fieldset>\
         <button>Go</button></form><button>no form</button><label for=nothing>none</label>",
    );
    assert_eq!(controls(&page).len(), 2);
}

#[test]
fn labels_stand_in_for_hidden_boxes() {
    let mut page = open(
        "<style>.panel { display: none } :checked ~ .panel { display: block }</style>\
         <input type=checkbox id=menu style='opacity:0;position:absolute'><label for=menu>Menu</label>\
         <div class=panel>open</div>",
    );
    assert_eq!(text(&page), "Menu");
    let menu = controls(&page)[0];
    page.toggle(menu);
    page.refit(60, 40, 0).unwrap();
    assert_eq!(text(&page), "Menu\nopen");
    page.toggle(menu);
    page.refit(60, 40, 0).unwrap();
    assert_eq!(text(&page), "Menu");
}

#[test]
fn invisible_boxes_show_where_nothing_else_is() {
    let mut page = open(
        "<style>input { opacity: 0; position: absolute; left: 0; width: 40px; height: 16px; margin: 0 }\
         p { position: relative; margin: 0; padding-left: 40px }</style>\
         <p><input type=checkbox>milk<p><input type=radio checked>tea\
         <p><input type=checkbox style='width:1px'>none<p style='padding:0'><input type=checkbox>covered",
    );
    assert_eq!(text(&page), "□    milk\n●    tea\n     none\ncovered");
    assert_eq!(controls(&page).len(), 2);
    page.toggle(controls(&page)[0]);
    page.refit(60, 40, 0).unwrap();
    assert!(text(&page).starts_with("■    milk"));
}

#[test]
fn panels_that_would_fade_in_appear_at_once() {
    let mut page = open(
        "<style>.panel { opacity: 0; visibility: hidden; transition: opacity 1s, visibility 1s }\
         :checked ~ .panel { opacity: 1; visibility: visible }</style>\
         <input type=checkbox id=menu style='display:none'><label for=menu>Menu</label>\
         <div class=panel>open</div>",
    );
    assert_eq!(text(&page), "Menu");
    page.toggle(controls(&page)[0]);
    page.refit(60, 40, 0).unwrap();
    assert_eq!(text(&page), "Menu\nopen");
}

#[test]
fn details_open_and_close() {
    let mut page = open("<details><summary>More</summary><p>inside</details>");
    assert!(!text(&page).contains("inside"));
    page.toggle(controls(&page)[0]);
    page.refit(60, 40, 0).unwrap();
    assert!(text(&page).contains("inside"));
}

#[test]
fn radio_buttons_only_affect_their_own_group() {
    let mut page = open(
        "<form><input type=radio name=a checked><input type=radio name=a><input type=radio name=b checked></form>\
         <form><input type=radio name=a checked></form><input type=radio><input type=radio>",
    );
    page.toggle(controls(&page)[1]);
    page.toggle(controls(&page)[4]);
    page.refit(60, 40, 0).unwrap();
    let marks: String = text(&page).split_whitespace().collect();
    assert_eq!(marks, "○●●●●○");
}

#[test]
fn forms_send_what_was_entered() {
    let html = "<input name=q value='a b&c'><input value=unnamed><input name=off disabled value=x>\
        <input type=hidden name=h value=1><input type=checkbox name=c1><input type=checkbox name=c2 checked>\
        <input type=radio name=r value=x><input type=radio name=r value=y checked>\
        <textarea name=t>\ntwo\nlines</textarea><button name=other value=1 type=button>no</button>\
        <datalist><input name=list value=x></datalist>";
    assert_eq!(query(html), "q=a+b%26c&h=1&c2=on&r=y&t=two%0D%0Alines");
}

#[test]
fn menus_send_what_was_chosen() {
    let options = "<option value=1>One<option>Two  words<option disabled selected>Three";
    // The last selected option counts, even if it cannot be sent.
    assert_eq!(query(&format!("<select name=s>{options}</select>")), "");
    assert_eq!(query("<select name=s><option>A<option>B</select>"), "s=A");
    assert_eq!(
        query("<select name=s><option disabled>A<option>B</select>"),
        "s=B"
    );
    assert_eq!(
        query("<select name=s multiple><option>A<option>B</select>"),
        ""
    );
    let several = "<select name=s multiple><option selected>A<option value=b>B<option selected>C";
    assert_eq!(query(&format!("{several}</select>")), "s=A&s=C");

    let mut page = open(&format!("<form action=/s>{several}</select><button>Go"));
    let select = controls(&page)[0];
    let ids: Vec<_> = page.choices(select).iter().map(|c| c.id).collect();
    page.choose(select, ids[1]).unwrap();
    page.choose(select, ids[0]).unwrap();
    assert!(text(&page).starts_with("B, C"));
    assert!(submit(&page).0.ends_with("?s=b&s=C"));
}

#[test]
fn entered_text_is_shown_and_sent_until_it_is_reset() {
    let mut page =
        open("<form action=/s><input name=q value=old><input type=checkbox name=c><button>Go");
    let [field, check, _] = controls(&page)[..] else {
        panic!("three controls")
    };
    page.set_text(field, "new".into()).unwrap();
    page.toggle(check);
    assert!(text(&page).starts_with("new"));
    // What was entered survives a new layout.
    page.refit(30, 40, 0).unwrap();
    assert!(text(&page).starts_with("new"));
    assert!(submit(&page).0.ends_with("?q=new&c=on"));
    page.reset(field);
    page.refit(60, 40, 0).unwrap();
    assert!(submit(&page).0.ends_with("?q=old"));
}

#[test]
fn buttons_can_change_how_a_form_is_sent() {
    let page = open(
        "<form action=/a method=post id=f><input name=q value=1></form>\
         <button form=f formaction=/b?x=y formmethod=get name=how value=2>Go</button>",
    );
    assert_eq!(
        submit(&page).0,
        "https://user:pw@a.test/b?q=1&how=2",
        "the button belongs to a form elsewhere on the page"
    );
    // Without an action, the form goes to the page itself.
    let page = open("<form><input name=q value=1></form>");
    assert_eq!(submit(&page).0, "https://user:pw@a.test/dir/page?q=1");
}

#[test]
fn enter_sends_a_form_with_its_first_button() {
    let field = "<input name=q value=1>";
    let sent = |buttons: &str| {
        let page = open(&format!("<form action=/s>{field}{buttons}</form>"));
        let request = page.submit(controls(&page)[0]).unwrap();
        request.url.query().unwrap().to_owned()
    };
    assert_eq!(sent("<button name=b>1</button><button name=c>2"), "q=1&b=");
    assert_eq!(sent("<button name=b disabled>1</button>"), "q=1");
    assert_eq!(sent(""), "q=1");
    assert_eq!(sent("<input type=image name=i>"), "q=1&i.x=0&i.y=0");
    let page = open(field);
    assert!(page.submit(controls(&page)[0]).is_err());
}

#[test]
fn posted_forms_say_where_they_come_from() {
    let send = |action: &str| {
        let html = format!("<form method=POST action='{action}'><input name=q value='a b'>");
        let page = open(&html);
        page.submit(controls(&page)[0]).unwrap()
    };
    let header = |request: &Request, name: &str| {
        let value = request.headers.get(name)?.to_str().unwrap();
        Some(value.to_owned())
    };
    let request = send("/s?k=v");
    assert_eq!(request.method, Method::POST);
    assert_eq!(request.url.query(), Some("k=v"));
    assert!(matches!(&request.body, Body::Bytes(bytes) if bytes[..] == *b"q=a+b"));
    assert_eq!(header(&request, "origin").unwrap(), "https://a.test");
    // Names, passwords and fragments stay private.
    assert_eq!(
        header(&request, "referer").unwrap(),
        "https://a.test/dir/page?old=1"
    );
    let elsewhere = send("https://b.test/");
    assert_eq!(header(&elsewhere, "referer").unwrap(), "https://a.test/");
    assert_eq!(header(&send("http://a.test/"), "referer"), None);
}

/// The body of the form that a page's first button sends, with `X` in place of the boundary.
fn parts(page: &Page) -> Vec<u8> {
    let request = page.submit(*controls(page).last().unwrap()).unwrap();
    let content_type = request.content_type.unwrap();
    let boundary = content_type.strip_prefix("multipart/form-data; boundary=");
    let boundary = boundary.unwrap().as_bytes();
    let Body::Bytes(mut body) = request.body else {
        panic!("nothing is sent")
    };
    let mut parts = Vec::new();
    while let Some(at) = body.windows(boundary.len()).position(|p| p == boundary) {
        parts.extend_from_slice(&body.split_to(at));
        parts.push(b'X');
        drop(body.split_to(boundary.len()));
    }
    parts.extend_from_slice(&body);
    parts
}

fn upload(name: &str, content: &[u8]) -> Upload {
    Upload {
        name: name.into(),
        kind: crate::files::kind_of(name).into(),
        modified: 5,
        content: content.into(),
    }
}

#[test]
fn forms_with_files_use_their_own_format() {
    let mut page = open(
        "<form method=post enctype=multipart/form-data><input name='a\"b' value='----OcelotForm'>\
         <input type=file name=f multiple><button>Go",
    );
    let expected = "--X\r\n\
        Content-Disposition: form-data; name=\"a%22b\"\r\n\r\n----OcelotForm\r\n\
        --X\r\n\
        Content-Disposition: form-data; name=\"f\"; filename=\"\"\r\n\
        Content-Type: application/octet-stream\r\n\r\n\r\n\
        --X--\r\n";
    assert_eq!(String::from_utf8(parts(&page)).unwrap(), expected);

    let field = controls(&page)[1];
    let files = vec![upload("ö \"1\".PNG", b"\x89\xff\r\n\0"), upload("x", b"")];
    page.attach(field, files).unwrap();
    page.charset = encoding_rs::WINDOWS_1252;
    let expected = b"--X\r\n\
        Content-Disposition: form-data; name=\"f\"; filename=\"\xf6 %221%22.PNG\"\r\n\
        Content-Type: image/png\r\n\r\n\x89\xff\r\n\0\r\n\
        --X\r\n\
        Content-Disposition: form-data; name=\"f\"; filename=\"x\"\r\n\
        Content-Type: application/octet-stream\r\n\r\n\r\n\
        --X--\r\n";
    let sent = parts(&page);
    assert!(sent.ends_with(expected), "{}", sent.escape_ascii());
}

#[test]
fn chosen_files_are_shown() {
    let mut page = open(
        "<form><input type=file name=f multiple accept='.png, image/*'>|<br><input type=file disabled>|<br>\
         <label>Send a picture<input type=file name=h style='display:none'></label> <button type=reset>Reset</button><button>Go",
    );
    let none = "No file chosen          |";
    let shown = |page: &Page| text(page).lines().next().unwrap().to_owned();
    assert_eq!(shown(&page), none);
    // One of them cannot be used, and one is only reached by its label.
    let all = controls(&page);
    assert_eq!(all.len(), 4);
    let wish = page.file_wish(all[0]).unwrap();
    assert_eq!((wish.several, &*wish.accept), (true, ".png, image/*"));
    let wish = page.file_wish(all[1]).unwrap();
    assert!(!wish.several && wish.field != all[0]);
    assert_eq!(page.control(all[1]), Some(Control::File));

    let long = "a picture of something far away.png";
    page.attach(all[0], vec![upload(long, b"1")]).unwrap();
    assert_eq!(shown(&page), "a picture of…ar away.png|");
    page.attach(all[0], vec![upload("\x1b[1m\u{9b}a", b"1")])
        .unwrap();
    assert_eq!(shown(&page), "[1ma                    |");
    page.attach(all[0], vec![upload("a", b"1"), upload("b", b"2")])
        .unwrap();
    page.attach(all[1], vec![upload("c", b"3")]).unwrap();
    assert_eq!(shown(&page), "2 files                 |");
    // This format only has room for the names.
    assert!(submit(&page).0.ends_with("?f=a&f=b&h=c"));
    page.reset(all[2]);
    page.refit(60, 40, 0).unwrap();
    assert_eq!(shown(&page), none);
    assert!(submit(&page).0.ends_with("?f=&h="));
}

#[test]
fn web_pages_cannot_send_forms_to_local_files() {
    for action in ["file:///etc/passwd", "javascript:x"] {
        let page = open(&format!("<form action='{action}'><input name=q>"));
        assert!(page.submit(controls(&page)[0]).is_err());
    }
}

#[test]
fn forms_go_where_the_page_says() {
    let sent = |form: &str| {
        let page = open(&format!(
            "<base href=https://b.test/app/>{form}<input name=q value=1>"
        ));
        submit(&page).0
    };
    assert_eq!(sent("<form action=find>"), "https://b.test/app/find?q=1");
    // Without an address, a form goes back to the page itself.
    for form in ["<form>", "<form action>", "<form action=' '>"] {
        let url = sent(form);
        assert!(url.contains("a.test/dir/page?q=1"), "{url}");
    }
    let page = open("<base href=file:///etc/><form action=passwd><input name=q>");
    assert!(page.submit(controls(&page)[0]).is_err());
}

#[test]
fn forms_use_the_letters_of_the_page() {
    let mut page = open(
        "<form action=/s><input name=ä value='öя'><input type=hidden name=_charset_><button>Go",
    );
    let sent = |page: &Page| submit(page).0.split_once("/s?").unwrap().1.to_owned();
    assert_eq!(sent(&page), "%C3%A4=%C3%B6%D1%8F&_charset_=UTF-8");
    page.charset = encoding_rs::WINDOWS_1252;
    // Letters that it does not have become numbers.
    let expected = "%E4=%F6%26%231103%3B&_charset_=windows-1252";
    assert_eq!(sent(&page), expected);
    let link = |href: &str| page.resolve(href).unwrap().path().to_owned();
    assert_eq!(link("/ö"), "/%C3%B6");
    assert_eq!(page.resolve("?ö#ö").unwrap().query(), Some("%F6"));

    let html = "<form action=/s accept-charset='x koi8-r'><input name=q value=я><button>Go";
    assert_eq!(sent(&open(html)), "q=%D1");
    let mut page = open("<form method=post><input name=q value=ö><button>Go");
    page.charset = encoding_rs::WINDOWS_1252;
    assert_eq!(submit(&page).1, "q=%F6");
    let mut page =
        open("<form method=post enctype=multipart/form-data><input name=q value=ö><button>Go");
    page.charset = encoding_rs::WINDOWS_1252;
    assert!(parts(&page).windows(5).any(|part| part == b"\n\xf6\r\n-"));
}
