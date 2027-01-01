//! Icons that are letters in fonts of the page.

use base64::Engine;

use super::*;
use crate::glyphs::tests::{PLAIN, Sample};
use crate::grid::Id;
use crate::prints::Print;

/// Loads a page for a terminal that draws pictures.
fn show(html: &str) -> Page {
    load_as(html, sharp())
}

fn sharp() -> page::Manner {
    page::Manner {
        density: Some(2.0),
        ..manner(40)
    }
}

fn open_from(server: &Url) -> Page {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let load = page::Loader::forgetful().load(Request::get(server.clone()), sharp());
    runtime.block_on(load).unwrap()
}

fn address(font: &[u8]) -> String {
    let text = base64::engine::general_purpose::STANDARD.encode(font);
    format!("data:font/ttf;base64,{text}")
}

/// A rule for a font with one icon.
fn rule(name: &str, more: &str, font: &[u8]) -> String {
    let address = address(font);
    format!("@font-face {{ font-family: {name}; src: url({address}); {more} }}")
}

/// A font whose icon is a box of another size, which can be told apart.
fn with_height(height: i16) -> Vec<u8> {
    let letters = &[('\u{E001}', 1000, [0, 0, 1000, height])];
    Sample { letters, name: "" }.font()
}

/// Where the icons are, with their columns and rows.
fn places(page: &Page) -> Vec<((i64, i64), (u32, u32))> {
    let prints = page.painting.prints.iter();
    prints.map(|print| (print.corner, print.size)).collect()
}

fn keys(page: &Page) -> Vec<u64> {
    let prints = page.painting.prints.iter();
    prints.map(|print| print.key).collect()
}

fn first_line(page: &Page) -> String {
    let text = page.painting.grid.to_text();
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim_end()
        .to_owned()
}

#[test]
fn icons_are_drawn_with_their_font() {
    let letters = &[
        ('\u{E001}', 1000, [0, 0, 1000, 1000]),
        ('\u{E002}', 500, [0, 0, 500, 1000]),
    ];
    let font = rule("F", "", &Sample { letters, name: "" }.font());
    let page = show(&format!(
        "<style>{font} i, b::before {{ font: 16px F }} b::before {{ content: '\u{E001}'; display: inline-block }}</style>\
         <div>One <i>\u{E001}</i> two <i>\u{E002}</i> three <b></b>four<h1><i>\u{E001}</i></h1>"
    ));
    assert_eq!(first_line(&page), "One    two   three   four");
    let places = places(&page);
    assert_eq!(
        places[..3],
        [((4, 0), (2, 1)), ((11, 0), (1, 1)), ((19, 0), (2, 1))]
    );
    let keys = keys(&page);
    assert_eq!(keys[0], keys[2]);
    assert_ne!(keys[0], keys[1]);
    assert!(page.painting.is_valid());
    // Nothing else can show them.
    let page = load(
        &format!("<style>{font} i {{ font: 16px F }}</style>One <i>\u{E001}</i> two"),
        40,
    );
    assert_eq!(first_line(&page), "One  two");
    assert!(page.painting.prints.is_empty());
}

#[test]
fn the_font_with_the_right_weight_is_taken() {
    let light = rule("F", "font-weight: 400", &with_height(300));
    let heavy = rule("F", "font-weight: 900", &with_height(900));
    let other = rule("G", "", &with_height(600));
    let html = |style: &str| {
        format!("<style>{light}{heavy}{other} i {{ {style} }}</style><i>\u{E001}</i>")
    };
    let key = |style: &str| keys(&show(&html(style)))[0];
    let light = key("font-family: F");
    let heavy = key("font-family: F; font-weight: 900");
    assert_ne!(light, heavy);
    assert_eq!(key("font-family: F; font-weight: bold"), heavy);
    assert_eq!(key("font-family: F; font-weight: 600"), heavy);
    assert_eq!(key("font-family: F; font-weight: 500"), light);
    assert_eq!(
        key("font-family: F; font-weight: 100; font-style: italic"),
        light
    );
    assert_eq!(key("font-family: missing, 'f', G"), light);
    assert!(![light, heavy].contains(&key("font-family: G, F")));
}

#[test]
fn the_last_of_the_same_fonts_is_taken() {
    let fonts = [300, 900].map(|height| rule("F", "", &with_height(height)));
    let html = |fonts: &str| {
        show(&format!(
            "<style>{fonts} i {{ font-family: F }}</style><i>\u{E001}</i>"
        ))
    };
    let [first, last] = [&fonts[0], &fonts[1]].map(|font| keys(&html(font)));
    assert_ne!(first, last);
    assert_eq!(keys(&html(&fonts.concat())), last);
    // One that cannot be read does not count.
    let broken = rule("F", "", b"broken");
    assert_eq!(keys(&html(&[&fonts[0], &*broken].concat())), first);
}

#[test]
fn names_of_icons_are_not_shown() {
    let empty = [0; 4];
    let letters = &[
        ('\u{E001}', 1000, [0, 0, 1000, 1000]),
        ('o', 600, empty),
        ('n', 600, empty),
    ];
    let font = Sample {
        letters,
        name: "on",
    };
    let font = rule("'Material Icons'", "", &font.font());
    let html = |name: &str| {
        show(&format!(
            "<style>{font} i {{ font-family: 'Material Icons' }}</style><div>One <i>{name}</i> two"
        ))
    };
    let page = html("on");
    assert_eq!(first_line(&page), "One    two");
    assert_eq!(places(&page), [((4, 0), (2, 1))]);
    // There is a character for this one, and none for the last.
    assert_eq!(first_line(&html("star")), "One ★ two");
    let page = html("no");
    assert_eq!(first_line(&page), "One  two");
    assert!(places(&page).is_empty());
}

#[test]
fn icons_stay_in_the_row_of_their_text() {
    let font = rule("F", "", &PLAIN.font());
    let item = "<p><i></i>Text</p>".repeat(8);
    let page = show(&format!(
        "<style>{font} p {{ margin: 0; overflow: hidden }} i::before {{ font-family: F; content: '\u{E001}'; \
         display: inline-block; vertical-align: -.125em }}</style>{item}"
    ));
    let expected: Vec<_> = (0..8).map(|row| ((0, row), (2, 1))).collect();
    assert_eq!(places(&page), expected);
    let text = page.painting.grid.to_text();
    assert!(text.lines().take(8).all(|line| line == "  Text"), "{text}");
}

#[test]
fn icons_have_the_color_of_their_text() {
    let font = rule("F", "", &PLAIN.font());
    let html = |color: &str| {
        show(&format!(
            "<style>{font} i {{ font-family: F; color: {color} }}</style><i>\u{E001}</i>"
        ))
    };
    let print = |color: &str| -> Print { html(color).painting.prints.remove(0) };
    assert_ne!(print("red").key, print("blue").key);
    // On a page that is made dark, they have another one.
    assert!(
        print("blue")
            .light
            .is_some_and(|light| light != print("blue").key)
    );
    assert!(html("transparent").painting.prints.is_empty());
}

#[test]
fn icons_over_pictures_can_be_seen() {
    // One can see the picture above and below this one. Its halves meet in the middle of its row.
    let font = rule("F", "", &with_height(300));
    let halves = two_halves(16, 16, image::ImageFormat::Png);
    let picture = base64::engine::general_purpose::STANDARD.encode(halves);
    let page = show(&format!(
        "<style>{font} body {{ margin: 0 }} i {{ font: 16px F; position: absolute; left: 128px; top: 16px }}</style>
         <img src='data:image/png;base64,{picture}' width=264 height=48><a href=/x><i>\u{E001}</i></a>"
    ));
    let prints = &page.painting.prints;
    let icon = prints.iter().position(|print| print.size == (2, 1));
    let icon = icon.expect("the icon is not there") as Id;
    let cells = page.painting.grid.sharp_cells(0..3);
    let cells: Vec<_> = cells.filter(|(_, _, id)| *id == icon).collect();
    assert_eq!(cells, [(16, 1, icon), (17, 1, icon)]);
}

#[test]
fn icons_in_links_can_be_clicked() {
    let font = rule("F", "", &PLAIN.font());
    let page = show(&format!(
        "<style>{font} a {{ font-family: F }}</style><a href=x title=Search>\u{E001}</a>"
    ));
    assert_eq!(first_line(&page), "");
    assert!((0..2).all(|col| page.painting.grid.action_at(0, col).is_some()));
    // Without the font, the name of the link is there.
    let page = show(&format!(
        "{ICON}<a href=x title=Search><i class=icon style='font-family: F'>\u{E001}</i></a>"
    ));
    assert_eq!(first_line(&page), "Search");
}

#[test]
fn only_fonts_with_icons_of_the_page_are_loaded() {
    let (server, requests) = serve_with(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        match path {
            "/" => "200 OK\r\nContent-Type: text/html\r\n\r\n\
                    <style>@font-face { font-family: T; src: url(/text.woff2) }\
                    @font-face { font-family: F; src: url(/old.eot); src: url(/old.eot?) format('embedded-opentype'), \
                    url(/f.woff2) format('woff2'), url(/f.ttf) }\
                    @font-face { font-family: F; font-weight: 900; src: url(/heavy.woff2) }\
                    @font-face { font-family: F; src: url(/other.woff2); unicode-range: U+E100-E200 }\
                    @font-face { font-family: L; src: url(/lost.woff2) }\
                    body { margin: 0; font-family: T } i { font-family: F, T } b { font-family: L }</style>\
                    <div>One <i>\u{E001}</i> two <b>\u{E001}</b> three"
                .into(),
            "/f.woff2" => [b"200 OK\r\n\r\n".to_vec(), PLAIN.woff2(0)].concat(),
            _ => b"404 Not Found\r\n\r\n".to_vec(),
        }
    });
    let page = open_from(&server);
    assert_eq!(places(&page), [((4, 0), (2, 1))]);
    // A font that does not come leaves no room.
    assert_eq!(first_line(&page), "One    two  three");
    let asked = requests.try_iter().skip(1);
    let mut asked: Vec<_> = asked
        .map(|request| request.split(' ').nth(1).unwrap().to_owned())
        .collect();
    asked.sort_unstable();
    assert_eq!(asked, ["/f.woff2", "/lost.woff2"]);
}

#[test]
fn fonts_of_other_sites_need_permission() {
    for (allows, count) in [("", 0), ("Access-Control-Allow-Origin: *\r\n", 1)] {
        let (other, _requests) = serve_with(move |_| {
            [format!("200 OK\r\n{allows}\r\n").into_bytes(), PLAIN.font()].concat()
        });
        let (server, _requests) = serve_with(move |_| {
            format!(
                "200 OK\r\nContent-Type: text/html\r\n\r\n<style>@font-face {{ font-family: F; \
                 src: url({other}f.ttf) }} i {{ font-family: F }}</style>One <i>\u{E001}</i> two"
            )
        });
        assert_eq!(places(&open_from(&server)).len(), count, "{allows}");
    }
}

#[test]
fn characters_of_pages_do_not_stand_for_icons() {
    let font = rule("F", "", &PLAIN.font());
    let page = show(&format!(
        "<style>{font} i {{ font-family: F }}</style><div>One <i>\u{E001}</i> \u{10F800}\u{10F000}two"
    ));
    assert_eq!(places(&page).len(), 1);
    assert_eq!(first_line(&page), "One    two");
}

#[test]
fn scripts_can_add_and_change_icons() {
    let font = rule("F", "", &with_height(1000));
    let other = rule("G", "", &with_height(500));
    let html = format!(
        "<style>{font} i {{ font-family: F }}</style><div>One <i></i> two</div><script>\
         const icon = document.querySelector('i');\
         const style = document.head.appendChild(document.createElement('style'));\
         setTimeout(() => {{ icon.textContent = '\u{E001}'; }}, 20);\
         setTimeout(() => {{ style.textContent = `{other} i {{ font-family: G !important }}`; }}, 120);\
         </script>"
    );
    let manner = page::Manner {
        scripts: page::Allow::All,
        ..sharp()
    };
    let server = serve_page(html);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let load = page::Loader::forgetful().load(Request::get(server), manner);
    let page = runtime.block_on(async {
        let mut page = load.await.unwrap();
        crate::finish(&mut page).await.unwrap();
        page
    });
    assert_eq!(places(&page), [((4, 0), (2, 1))]);
    let expected = show(&format!(
        "<style>{other} i {{ font-family: G }}</style>One <i>\u{E001}</i> two"
    ));
    assert_eq!(first_line(&page), first_line(&expected));
    assert_eq!(keys(&page), keys(&expected));
}

fn serve_page(html: String) -> Url {
    let page = format!(
        "200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<!doctype html>\
         <style>body {{ margin: 0 }}</style>{html}"
    );
    serve_with(move |_| page.clone()).0
}
