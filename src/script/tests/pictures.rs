//! What pages with scripts show and tell of pictures that cannot be loaded.

use super::canvas::RED_SVG;
use super::*;

#[test]
fn missing_pictures_have_a_description_that_scripts_do_not_see() {
    let mut page = Running::with_files(
        "<style>* { margin: 0 }</style>
        <p id=p>To <a href=/x><img id=i src=gone.svg alt='the next page'></a>.</p>
        <p><img src=/blocked.svg alt='A great offer'>.</p>
        <p><button onclick=\"i.onload = () => console.log(i.offsetWidth, i.offsetHeight); i.src = 'red.svg'\">Repair</button>
        <button onclick=\"i.alt = 'somewhere else'; i.src = 'gone.svg'\">Break</button>
        <button onclick=\"i.removeAttribute('src')\">Empty</button>
        <button onclick='console.log(tell())'>Tell</button></p>
        <script>const tell = () => [i.childNodes.length, p.textContent, p.innerText, p.querySelectorAll('*').length, i.outerHTML, i.complete, i.naturalWidth].join('|');</script>",
        &[("https://a.test/dir/red.svg", "image/svg+xml", RED_SVG)],
    );
    let first = |page: &Running| page.text().lines().next().unwrap().trim_end().to_owned();
    assert_eq!(first(&page), "To the next page.");
    // Nobody misses ads.
    assert_eq!(page.text().lines().nth(1).unwrap().trim_end(), ".");
    page.click("Tell");
    let told = "log: 0|To .|To .|2|<img id=\"i\" src=\"gone.svg\" alt=\"the next page\">|true|0";
    assert_eq!(page.log, [told]);
    // It belongs to the link.
    page.find("next page");

    page.click("Repair");
    assert_eq!(page.log[1..], ["log: 32 32"]);
    let text = page.text();
    assert!(!text.contains("next page"), "{text}");
    let grid = &page.view().painting.grid;
    assert_eq!(grid.background(3, 0), [255, 0, 0]);
    page.click("Break");
    assert_eq!(first(&page), "To somewhere else.");
    page.click("Empty");
    assert_eq!(first(&page), "To .");
}

#[test]
fn scripts_can_insert_pictures_with_styles() {
    let mut page = Running::with_files(
        "<style>* { margin: 0 } .on, .in::before { content: url(red.svg) }
        .large::before, .on.large { content: image-set(url(red.svg) 0.5x) } .hidden::before { visibility: hidden }
        .blue { content: url(blue.svg) }</style>
        <p id=p>words</p><img id=i src='data:image/svg+xml,<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"16\"/>'>
        <p><button onclick=\"p.className = 'on'\">Replace</button>
        <button onclick=\"p.className = 'in'\">Insert</button>
        <button onclick=\"p.className = ''\">Remove</button>
        <button onclick=\"p.className = 'in large'\">Enlarge</button>
        <button onclick=\"p.className = 'in hidden'\">Hide</button>
        <button onclick=\"p.className = 'on large'\">Stretch</button>
        <button onclick=\"p.className = 'on blue'\">Change</button>
        <button onclick=\"i.className = 'on'\">Cover</button>
        <button onclick='console.log([p.offsetHeight, p.textContent, i.offsetWidth, i.naturalWidth, i.src.length, getComputedStyle(p).content].join())'>Tell</button></p>",
        &[
            ("https://a.test/dir/red.svg", "image/svg+xml", RED_SVG),
            ("https://a.test/dir/blue.svg", "image/svg+xml", &RED_SVG.replace("red", "blue")),
        ],
    );
    let red = |page: &mut Running| {
        let grid = &page.view().painting.grid;
        (0..4)
            .map(|col| grid.background(col, 1) == [255, 0, 0])
            .collect::<Vec<_>>()
    };
    let has_words = |page: &Running| page.text().contains("words");
    assert!(has_words(&page) && red(&mut page) == [false; 4]);
    for _ in 0..2 {
        page.click("Replace");
        assert!(!has_words(&page) && red(&mut page) == [true; 4]);
        page.click("Insert");
        assert!(has_words(&page) && red(&mut page) == [true; 4]);
        let height = page.view().painting.grid.height();
        page.click("Enlarge");
        assert!(red(&mut page) == [true; 4]);
        assert_eq!(page.view().painting.grid.height(), height + 2);
        page.click("Hide");
        assert!(has_words(&page) && red(&mut page) == [false; 4]);
        assert_eq!(page.view().painting.grid.height(), height);
        page.click("Insert");
        assert!(red(&mut page) == [true; 4]);
        page.click("Replace");
        page.click("Stretch");
        assert_eq!(page.view().painting.grid.height(), height + 2);
        page.click("Replace");
        assert_eq!(page.view().painting.grid.height(), height);
        page.click("Change");
        assert!(!has_words(&page) && red(&mut page) == [false; 4]);
        assert_eq!(page.view().painting.grid.background(1, 1), [0, 0, 255]);
        page.click("Remove");
        assert!(has_words(&page) && red(&mut page) == [false; 4]);
    }
    page.click("Tell");
    // The image still has its own picture for scripts, but it takes the place of the other one.
    page.click("Cover");
    page.click("Replace");
    page.click("Tell");
    let told = page
        .log
        .iter()
        .map(|line| line.split(',').take(4).collect::<Vec<_>>().join(","));
    assert_eq!(
        told.collect::<Vec<_>>(),
        ["log: 16,words,8,8", "log: 32,words,32,8"]
    );
    assert!(
        page.log[1].ends_with("url(\"https://a.test/dir/red.svg\")"),
        "{}",
        page.log[1]
    );
}

#[test]
fn descriptions_come_and_go_in_every_kind_of_box() {
    let kinds = [
        "",
        "display: block",
        "display: inline-block; width: 40px",
        "float: left; width: 200px",
        "position: absolute; right: 0; width: 100px; height: 64px",
        "padding: 0 16px; border: 1px solid",
    ];
    let around = [
        "<p>Before IMG after</p>",
        "<div style='display: flex'>IMG<b>beside</b></div>",
        "<div style='display: grid; grid-template-columns: 1fr 1fr'>IMG<b>beside</b></div>",
        "<table><tr><td>IMG</td><td>beside</td></tr></table>",
        "<ul><li>IMG</li></ul>",
        "<p><a href=/x><span>IMG</span></a></p>",
    ];
    let open = |url: &str| {
        let boxes = around.iter().flat_map(|around| {
            kinds.iter().map(move |kind| {
                let image = format!("<img src={url} alt='a small red square' style='{kind}'>");
                let html = around.replace("IMG", &image);
                format!("<div style='position: relative; clear: both'>{html}</div>")
            })
        });
        let boxes: String = boxes.collect();
        Running::with_files(
            &format!(
                "<button onclick=\"show('red.svg')\">Repair</button> <button onclick=\"show('gone.svg')\">Break</button>
                {boxes}<script>const show = (url) => {{ for (const img of document.images) img.src = url; }}</script>"
            ),
            &[("https://a.test/dir/red.svg", "image/svg+xml", RED_SVG)],
        )
    };
    let look = |page: &Running| page.view().painting.grid.to_ansi();
    let mut page = open("gone.svg");
    let missing = look(&page);
    let count = page.text().matches("small").count();
    assert_eq!(count, kinds.len() * around.len());
    // Afterwards, it looks as if nothing had been wrong.
    let shown = look(&open("red.svg"));
    assert!(!shown.contains("small"));
    for _ in 0..2 {
        page.click("Repair");
        assert!(look(&page) == shown, "{}", page.text());
        page.click("Break");
        assert!(look(&page) == missing, "{}", page.text());
    }
}

#[test]
fn scripts_can_change_the_picture_behind_a_text() {
    let mut page = Running::with_files(
        "<style>* { margin: 0 } #d { width: 64px; height: 64px } .on { background: url(red.svg) }</style>
        <div id=d></div>
        <p><button onclick=\"d.className = 'on'\">Class</button>
        <button onclick=\"d.className = ''\">Nothing</button>
        <button onclick=\"d.style.backgroundImage = 'url(red.svg)'\">Style</button>
        <button onclick=\"d.style.backgroundSize = '32px'; d.style.backgroundRepeat = 'no-repeat'\">One</button></p>",
        &[("https://a.test/dir/red.svg", "image/svg+xml", RED_SVG)],
    );
    let colors = |page: &Running| {
        let grid = &page.view().painting.grid;
        [(0, 0), (7, 3)].map(|(col, row)| grid.background(col, row))
    };
    let (red, white) = ([255, 0, 0], [255; 3]);
    assert_eq!(colors(&page), [white; 2]);
    for (button, expected) in [
        ("Class", [red; 2]),
        ("Nothing", [white; 2]),
        ("Style", [red; 2]),
        ("One", [red, white]),
    ] {
        page.click(button);
        assert_eq!(colors(&page), expected, "{button}");
    }
}

#[test]
fn scripts_can_change_the_picture_of_a_border() {
    let mut page = Running::with_files(
        "<style>* { margin: 0 } #d { width: 32px; height: 32px; border: 16px solid }</style>
        <div id=d></div>
        <p><button onclick=\"d.style.borderImage = 'url(red.svg) 30%'\">Picture</button>
        <button onclick=\"d.style.borderImage = 'linear-gradient(#00f, #00f) 1'\">Gradient</button>
        <button onclick=\"d.style.borderImage = ''\">Nothing</button></p>",
        &[("https://a.test/dir/red.svg", "image/svg+xml", RED_SVG)],
    );
    let color = |page: &Running| page.view().painting.grid.background(3, 0);
    let (red, blue, black) = ([255, 0, 0], [0, 0, 255], [0; 3]);
    assert_eq!(color(&page), black);
    for (button, expected) in [
        ("Picture", red),
        ("Gradient", blue),
        ("Picture", red),
        ("Nothing", black),
    ] {
        page.click(button);
        assert_eq!(color(&page), expected, "{button}");
    }
}

#[test]
fn symbols_can_arrive_late() {
    let mut page = Running::with_files(
        "<style>* { margin: 0 } svg { display: block; width: 64px; height: 32px }</style>
        <svg viewBox='0 0 4 2'><use href='#late'></use></svg>
        <svg viewBox='0 0 4 2'><use id=i href='#none'></use></svg>
        <p><button onclick='add()'>Add</button>
        <button onclick=\"i.setAttribute('href', 'icons.svg#red')\">Change</button></p>
        <script>
            function add() {
                const sprite = document.createElement('div');
                sprite.style.display = 'none';
                sprite.innerHTML = '<svg><symbol id=late viewBox=\"0 0 4 2\"><path d=\"M0 0H4V2H0z\" fill=blue /></symbol></svg>';
                document.body.append(sprite);
            }
        </script>",
        &[(
            "https://a.test/dir/icons.svg",
            "image/svg+xml",
            "<svg xmlns='http://www.w3.org/2000/svg'><symbol id='red' viewBox='0 0 4 2'><path d='M0 0H4V2H0z' fill='red'/></symbol></svg>",
        )],
    );
    let colors = |page: &Running| {
        let grid = &page.view().painting.grid;
        [0, 2].map(|row| grid.background(3, row))
    };
    let none = [255; 3];
    assert_eq!(colors(&page), [none, none]);
    page.click("Add");
    assert_eq!(colors(&page), [[0, 0, 255], none]);
    page.click("Change");
    assert_eq!(colors(&page), [[0, 0, 255], [255, 0, 0]]);
}
