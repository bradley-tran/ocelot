//! Tests of what scripts draw.

use super::*;
use crate::grid::{InTheDark, Rgb};
use crate::wire::{Kind, Purpose};

/// A canvas that is 20 cells wide and 6 cells high, in the top left corner of the page.
const CANVAS: &str = "<style>body { margin: 0 } canvas { display: block }</style>
    <canvas id=c width=160 height=96></canvas>
    <script>const pen = c.getContext('2d');</script>";

pub const RED_SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='32' height='32'>\
    <rect width='32' height='32' fill='red'/></svg>";

/// Draws something, and lets a click on the button "more" run the second script.
fn drawn(first: &str, more: &str) -> Running {
    Running::start(&format!(
        "{CANVAS}<button onclick='more()'>more</button>
        <script>{first}; const more = () => {{ {more} }};</script>"
    ))
}

fn color(page: &Running, col: i64, row: i64) -> Rgb {
    page.view().painting.grid.background(col, row)
}

/// The first lines of the page, which are the canvas.
fn canvas(page: &Running) -> Vec<String> {
    let text = page.text();
    let lines = text.lines().take(6);
    lines.map(|line| line.trim_end().to_owned()).collect()
}

fn answer(page: &mut Running, id: u32, url: &str, headers: &[(&str, &str)]) {
    let headers = headers.iter().map(|(a, b)| ((*a).into(), (*b).into()));
    page.tell(ToPage::Answer {
        id,
        result: Ok(Answer {
            status: 200,
            url: url.into(),
            headers: headers.collect(),
            body: RED_SVG.into(),
            is_whole: true,
        }),
    });
}

#[test]
fn canvases_follow_the_standard() {
    assert_eq!(js(include_str!("canvas.js")), "119 good");
}

#[test]
fn light_sheets_become_dark_like_the_page() {
    let mut page = drawn(
        "pen.fillStyle = 'white'; pen.fillRect(0, 0, 160, 96); pen.fillStyle = 'black'; pen.fillText('word', 8, 40)",
        "pen.fillStyle = 'black'; pen.fillRect(0, 80, 160, 16); pen.fillStyle = '#c00'; pen.fillRect(80, 48, 80, 32)",
    );
    let corner = |page: &Running| {
        let mut grid = page.view().painting.grid.clone();
        grid.darken(|_| InTheDark::Fits);
        grid.background(2, 1)
    };
    assert_eq!(corner(&page), [30; 3]);
    assert!(canvas(&page).iter().any(|line| line.contains("word")));
    // What is dark becomes light, and colors stay what they are.
    page.click("more");
    assert_eq!(corner(&page), [30; 3]);
    assert!(canvas(&page).iter().any(|line| line.contains("word")));
    let mut grid = page.view().painting.grid.clone();
    grid.darken(|_| InTheDark::Fits);
    let [r, g, b] = grid.background(15, 3);
    assert!(r > 200 && g < 60 && b < 60, "{:?}", [r, g, b]);
    assert_eq!(grid.background(2, 5), [237; 3]);
}

#[test]
fn drawings_are_shown() {
    let mut page = drawn(
        "pen.fillStyle = 'red'; pen.fillRect(0, 0, 80, 48)",
        "pen.fillStyle = 'blue'; pen.fillRect(80, 48, 80, 48)",
    );
    let (red, blue, white) = ([255, 0, 0], [0, 0, 255], [255; 3]);
    let corners = |page: &Running| [color(page, 2, 1), color(page, 15, 4), color(page, 15, 1)];
    assert_eq!(corners(&page), [red, white, white]);
    page.click("more");
    assert_eq!(corners(&page), [red, blue, white]);
}

#[test]
fn texts_in_drawings_can_be_read() {
    let mut page = drawn(
        "pen.textAlign = 'center'; pen.textBaseline = 'middle';
        for (const [text, y] of [['title', 8], ['gone', 24], ['faint', 40], ['stays', 56]]) pen.fillText(text, 80, y);
        pen.clearRect(0, 16, 160, 16);
        pen.fillStyle = '#fff'; pen.fillRect(0, 32, 160, 16);
        pen.fillStyle = 'rgba(255, 0, 0, 0.2)'; pen.fillRect(0, 48, 160, 16);",
        "c.width = 160; pen.fillText('new', 0, 12)",
    );
    let title = "        title";
    assert_eq!(canvas(&page), [title, "", "", "        stays", "", ""]);
    page.click("more");
    assert_eq!(canvas(&page), ["new", "", "", "", "", ""]);
}

#[test]
fn texts_come_along_when_drawings_are_copied() {
    let page = drawn(
        "const other = document.createElement('canvas').getContext('2d');
        other.fillText('copied', 0, 12);
        pen.drawImage(other.canvas, 0, 0, 160, 80, 40, 32, 160, 80);
        pen.fillText('kept', 0, 12);
        const pixels = pen.getImageData(0, 0, 160, 96);
        pen.clearRect(0, 0, 160, 96); pen.fillText('later', 80, 12);
        pen.putImageData(pixels, 0, 0);",
        "",
    );
    assert_eq!(canvas(&page), ["kept", "", "     copied", "", "", ""]);
}

#[test]
fn lines_stay_visible_when_they_are_thin() {
    let page = drawn(
        "pen.beginPath(); pen.moveTo(0, 40); pen.lineTo(160, 40); pen.stroke()",
        "",
    );
    let line = &canvas(&page)[2];
    assert!(
        line.chars().count() == 20 && !line.contains(' '),
        "{line:?}"
    );
}

#[test]
fn hidden_drawings_are_shown_after_scrolling() {
    let mut page = Running::start(
        "<button onclick='draw()'>draw</button><div style='height: 3200px'></div>
        <canvas id=c width=160 height=96></canvas>
        <script>
            const pen = c.getContext('2d'); pen.fillText('above', 0, 12);
            // By then, the page has been drawn for the button.
            const draw = () => setTimeout(() => setTimeout(() => pen.fillText('below', 0, 44), 350), 350);
        </script>",
    );
    assert!(page.text().contains("above"));
    page.click("draw");
    assert!(!page.text().contains("below"));
    page.tell(ToPage::Scroll(180));
    while !page.text().contains("below") {
        page.next();
    }
}

#[test]
fn drawings_that_never_stop_do_not_keep_a_page_busy() {
    let page = Running::start(&format!(
        "{CANVAS}<p>after</p><script>
            let x = 0;
            const step = () => {{ x = (x + 1) % 160; pen.fillRect(x, 0, 9, 9); requestAnimationFrame(step); }};
            step();
        </script>"
    ));
    assert!(page.text().contains("after"));
    // While a long page is drawn, the next step of the animation is due.
    let words = "<p>some <b>words</b> in <i>a line</i> of text".repeat(8000);
    let page = Running::start(&format!(
        "{CANVAS}<script>
            let x = 0;
            const step = () => {{ x = (x + 1) % 160; pen.fillRect(x, 0, 9, 9); requestAnimationFrame(step); }};
            step();
        </script>{words}<p>after"
    ));
    assert!(page.text().contains("after"));
}

#[test]
fn only_a_page_s_own_pictures_can_be_read() {
    let files = [
        "https://a.test/own.svg",
        "https://b.test/other.svg",
        "https://a.test/dir/shown.svg",
    ]
    .map(|url| (url, "image/svg+xml", RED_SVG));
    let mut page = Running::with_files(
        &format!(
            "{CANVAS}<img id=shown src=shown.svg><img id=away src=https://b.test/other.svg>
            <button onclick='go()'>go</button><script>
            const read = (name, source) => {{
                const pen = document.createElement('canvas').getContext('2d');
                pen.drawImage(source, 0, 0);
                try {{ console.log(name, pen.getImageData(9, 9, 1, 1).data[0], pen.canvas.toDataURL().length > 99); }}
                catch (e) {{ console.log(name, e.name); }}
                return pen.canvas;
            }};
            const load = (src, permission) => new Promise((resolve) => {{
                const img = new Image();
                if (permission) img.crossOrigin = '';
                img.onload = () => resolve(img); img.onerror = () => resolve(null); img.src = src;
            }});
            const go = async () => {{
                read('shown', shown);
                read('copy', read('away', away));
                read('own', await load('/own.svg'));
                read('other', await load('https://b.test/other.svg'));
                const pattern = document.createElement('canvas').getContext('2d');
                pattern.fillStyle = pattern.createPattern(away, 'repeat'); pattern.fillRect(0, 0, 30, 30);
                read('pattern', pattern.canvas);
                read('bitmap', await createImageBitmap(away));
                const forwarded = load('/held.svg'), allowed = load('https://b.test/held.svg', true);
                read('forwarded', await forwarded);
                read('allowed', await allowed);
                console.log('done');
            }};
            </script>"
        ),
        &files,
    );
    page.said.clear();
    let button = page.find("go");
    page.tell(ToPage::Click(button));
    while !page.log.iter().any(|line| line.contains("done")) {
        page.next();
        while let Some(at) = page
            .said
            .iter()
            .position(|said| matches!(said, FromPage::Fetch(_)))
        {
            let FromPage::Fetch(fetch) = page.said.remove(at) else {
                unreachable!()
            };
            let kind = ("content-type", "image/svg+xml");
            match fetch.url.as_str() {
                "https://a.test/held.svg" => {
                    assert_eq!(fetch.kind, Kind::Image);
                    answer(&mut page, fetch.id, "https://b.test/elsewhere.svg", &[kind]);
                }
                // Ocelot itself refuses this if the other site does not allow it.
                "https://b.test/held.svg" => {
                    assert_eq!(fetch.purpose, Purpose::Data);
                    answer(&mut page, fetch.id, &fetch.url, &[kind]);
                }
                _ => {}
            }
        }
    }
    let log: Vec<_> = page.log.iter().map(|line| &line[5..]).collect();
    assert_eq!(
        log,
        [
            "shown 255 true",
            "away SecurityError",
            "copy SecurityError",
            "own 255 true",
            "other SecurityError",
            "pattern SecurityError",
            "bitmap SecurityError",
            "forwarded SecurityError",
            "allowed 255 true",
            "done",
        ]
    );
}

#[test]
fn pictures_that_are_not_shown_can_be_measured() {
    let page = Running::with_files(
        "<img id=broken src=missing.svg><script>onload = () => {
            const img = new Image();
            img.onload = () => {
                console.log(img.complete, img.naturalWidth, img.height);
                console.log(broken.complete, broken.naturalWidth);
            };
            img.src = 'red.svg';
        }</script>",
        &[("https://a.test/dir/red.svg", "image/svg+xml", RED_SVG)],
    );
    assert_eq!(page.log, ["log: true 32 32", "log: true 0"]);
}

#[test]
fn workers_can_draw_for_the_page() {
    let page = Running::start(&format!(
        "{CANVAS}<canvas id=d width=160 height=48></canvas><script>
            const code = `const sheet = new OffscreenCanvas(160, 96), pen = sheet.getContext('2d');
                pen.fillStyle = 'red'; pen.fillRect(0, 0, 160, 96);
                sheet.convertToBlob().then((file) => postMessage(file));`;
            const worker = new Worker(URL.createObjectURL(new Blob([code])));
            worker.onmessage = async ({{ data }}) => {{
                pen.drawImage(await createImageBitmap(data), 0, 0);
                const show = d.getContext('bitmaprenderer');
                console.log(d.getContext('2d'), c.getContext('bitmaprenderer'));
                const bitmap = await createImageBitmap(c);
                show.transferFromImageBitmap(bitmap);
                console.log(bitmap.width);
            }};
        </script>"
    ));
    assert_eq!(page.log, ["log: null null", "log: 0"]);
    assert_eq!([color(&page, 3, 3), color(&page, 3, 7)], [[255, 0, 0]; 2]);
}

#[test]
fn drawings_have_limits() {
    let log = js("
        const make = (width, height) => { const c = document.createElement('canvas'); c.width = width; c.height = height; const pen = c.getContext('2d'); pen.fillRect(0, 0, 9, 9); return c; };
        console.log(make(100000, 100000).toDataURL());
        // Four bytes for each of these pixels would be 4 GB.
        const all = Array.from({ length: 64 }, () => make(4096, 4096));
        const isThere = (c) => c.getContext('2d').getImageData(1, 1, 1, 1).data[3] === 255;
        console.log(isThere(all[0]), isThere(all[63]));
        const pen = make(200, 200).getContext('2d');
        for (let i = 0; i < 1e4; i++) pen.fillText('text ' + i, i % 200, i % 200);
        console.log('done');
    ");
    assert_eq!(log, "data:,\ntrue false\ndone");
}
