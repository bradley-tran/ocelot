//! Grids that use the columns and rows of the grid around them.

use super::Running;

/// Pages, and the places of all boxes in them in Chromium.
const PAGES: [(&str, &[&str]); 8] = [
    // Cards with rows at the same height, with gaps of their own.
    (
        r#"<div class=g style="grid-template-columns: 1fr 1fr 1fr; gap: 16px 24px; width: 480px">
  <div class="g rows" style="grid-row: span 3; gap: 0"><i style="height:16px"></i><i style="height:80px"></i><i style="height:16px"></i></div>
  <div class="g rows" style="grid-row: span 3; gap: 0; padding: 16px 8px"><i style="height:48px"></i><i style="height:32px"></i><i style="height:16px"></i></div>
  <div class="g rows" style="grid-row: span 3"><i style="height:16px"></i><i style="height:16px"></i><i style="height:64px"></i></div>
</div>"#,
        &[
            "0 0 480 216",
            "0 0 144 216",
            "0 0 16 16",
            "0 64 16 80",
            "0 144 16 16",
            "168 0 144 216",
            "176 16 16 48",
            "176 64 16 32",
            "176 144 16 16",
            "336 0 144 216",
            "336 0 16 16",
            "336 72 16 16",
            "336 152 16 64",
        ],
    ),
    // Columns as wide as the widest box in any of the parts.
    (
        r#"<div class=g style="grid-template-columns: auto 1fr auto; column-gap: 8px; width: 400px">
  <div class="g cols" style="grid-column: 1 / -1"><i style="width:64px"></i><i></i><i style="width:32px"></i></div>
  <div class="g cols" style="grid-column: 1 / -1; padding: 0 16px"><i style="width:24px"></i><i></i><i style="width:80px"></i></div>
  <div class="g cols" style="grid-column: 1 / -1; column-gap: 24px"><i style="width:96px"></i><i></i><i style="width:8px"></i></div>
</div>"#,
        &[
            "0 0 400 48",
            "0 0 400 16",
            "0 0 64 16",
            "112 0 16 16",
            "304 0 32 16",
            "0 16 400 16",
            "16 16 24 16",
            "112 16 16 16",
            "304 16 80 16",
            "0 32 400 16",
            "0 32 96 16",
            "120 32 16 16",
            "312 32 8 16",
        ],
    ),
    // Names of lines from the grid around.
    (
        r#"<div class=g style="grid-template-columns: [full-start] 40px [content-start] 1fr [content-end] 40px [full-end]; width: 400px">
  <div class="g cols" style="grid-column: full"><i style="grid-column: content; width: auto"></i><i style="grid-column: full; width: auto"></i></div>
  <div class="g cols" style="grid-column: content"><i style="grid-column: content; width: auto"></i></div>
</div>"#,
        &[
            "0 0 400 48",
            "0 0 400 32",
            "40 0 320 16",
            "0 16 400 16",
            "40 32 320 16",
            "40 32 320 16",
        ],
    ),
    // Areas of the grid around.
    (
        r#"<div class=g style="grid-template-areas: 'a b b' 'c b b'; grid-template-columns: 80px 80px 80px; width: 240px">
  <div class="g cols rows" style="grid-area: b"><i style="height:32px; grid-area: 2 / 2"></i><i style="height:48px; grid-area: 1 / 1"></i></div>
  <i style="grid-area: a"></i><i style="grid-area: c; height: 64px"></i>
</div>"#,
        &[
            "0 0 240 112",
            "80 0 160 112",
            "160 48 16 32",
            "80 0 16 48",
            "0 0 16 16",
            "0 48 16 64",
        ],
    ),
    // Subgrids in subgrids.
    (
        r#"<div class=g style="grid-template-columns: repeat(4, auto); justify-content: start; width: 480px">
  <div class="g cols" style="grid-column: span 4"><i style="width:32px"></i>
    <div class="g cols" style="grid-column: span 3"><i style="width:40px"></i><i style="width:56px"></i><i style="width:24px"></i></div></div>
  <i style="width:48px"></i><i style="width:8px"></i><i style="width:64px"></i><i style="width:8px"></i>
</div>"#,
        &[
            "0 0 480 32",
            "0 0 176 16",
            "0 0 32 16",
            "48 0 128 16",
            "48 0 40 16",
            "88 0 56 16",
            "152 0 24 16",
            "0 16 48 16",
            "48 16 8 16",
            "88 16 64 16",
            "152 16 8 16",
        ],
    ),
    // Names after `subgrid`.
    (
        r#"<div class=g style="grid-template-columns: 100px 200px; width: 300px">
  <div class="g" style="grid-column: 1 / -1; grid-template-columns: subgrid [x] [y] [z]"><i style="grid-column: y; width: auto"></i><i style="grid-column: x / z; width: auto"></i></div>
</div>"#,
        &["0 0 300 32", "0 0 300 32", "100 0 200 16", "0 16 300 16"],
    ),
    // No grid around.
    (
        r#"<div style="width: 300px"><div class="g cols rows"><i></i><i></i></div></div>"#,
        &["0 0 300 32", "0 0 16 16", "0 16 16 16"],
    ),
    // Borders, and more than fits in one row.
    (
        r#"<div class=g style="grid-template-columns: 1fr 2fr; width: 300px">
  <div class="g cols" style="grid-column: 1 / -1; border: solid; border-width: 16px 8px; margin: 0 8px"><i style="width:100%"></i><i style="width:100%"></i><i style="width:50%"></i></div>
</div>"#,
        &[
            "0 0 300 64",
            "8 0 284 64",
            "16 16 84 16",
            "100 16 184 16",
            "16 32 42 16",
        ],
    ),
];

#[test]
fn grids_use_the_tracks_around_them() {
    let mut wrong = Vec::new();
    for (html, expected) in PAGES {
        let page = Running::start(&format!(
            "<style>
                * {{ margin: 0; padding: 0; box-sizing: border-box; min-width: 0 }}
                .g {{ display: grid }} i {{ display: block; width: 16px; height: 16px }}
                .cols {{ grid-template-columns: subgrid }} .rows {{ grid-template-rows: subgrid }}
            </style>{html}
            <script>
                for (const el of document.querySelectorAll('.g, i')) {{
                    const {{ x, y, width, height }} = el.getBoundingClientRect();
                    console.log([x, y, width, height].map((size) => Math.round(size * 100) / 100).join(' '));
                }}
            </script>"
        ));
        let expected: Vec<_> = expected.iter().map(|line| format!("log: {line}")).collect();
        if page.log != expected {
            wrong.push((html, page.log.clone(), expected));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn styles_can_ask_for_subgrids() {
    let page = Running::start(
        "<style>p { display: none } @supports (grid-template-rows: subgrid) { p { display: block } }</style><p id=p>Text</p>
        <div style='display: grid; grid-template-columns: 40px 80px'><div id=a style='display: grid; grid-column: span 2; grid-template-columns: subgrid [x]'></div></div>
        <script>
            console.log(CSS.supports('grid-template-columns', 'subgrid'), p.offsetHeight, getComputedStyle(a).gridTemplateColumns);
        </script>",
    );
    assert_eq!(page.log, ["log: true 16 subgrid [x]"]);
}

/// Every subgrid is measured several times, so many in each other could take forever.
#[test]
fn many_subgrids_in_each_other_do_not_take_long() {
    let grid = "<div style='display: grid; grid-template: subgrid / subgrid; grid-column: span 2'>";
    let html = format!(
        "<div style='display: grid; grid-template-columns: auto auto'>{}<b>Ocelot</b>{}</div>",
        grid.repeat(60),
        "</div>".repeat(60)
    );
    let start = std::time::Instant::now();
    let page = Running::start(&html);
    assert!(page.text().contains("Ocelot"));
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}
