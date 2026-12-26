//! Tests of scripts that measure what is in an inline `<svg>`.

use super::*;

/// Runs a script on a page with a picture that is shown in twice its own size, 16 pixels from the left.
fn measured(content: &str, script: &str) -> Vec<String> {
    logged(&format!(
        "<style>body {{ margin: 0 }} svg {{ display: block; margin-left: 16px }}</style>
        <svg id=svg viewBox='0 0 96 48' width=192 height=96>{content}</svg>
        <script>
            const show = (...boxes) => console.log(...boxes.map(({{ x, y, width, height }}) => [x, y, width, height].map((n) => Math.round(n * 100) / 100).join(' ') + ';'));
            {script}
        </script>"
    ))
}

#[test]
fn shapes_have_sizes() {
    let log = measured(
        "<rect id=a x=10 y=5 width=20 height=10 />
        <g id=g transform='translate(50 0) scale(2)'><circle id=b cx=10 cy=10 r=5 /></g>
        <path id=c d='M0 0H30V40' /><polyline id=d points='1,2 11,2 11,7' />
        <line id=e x1=5 y1=6 x2=5 y2=16 /><rect id=f width=50% height=100% />
        <defs><rect id=h width=4 height=5 /></defs><use id=i href='#h' x=3 y=2 />
        <svg x=10 y=20 width=20 height=10 viewBox='0 0 10 10'><rect id=l width=4 height=5 /></svg>
        <use id=j href='#j' /><g id=k style='display:none'><rect width=5 height=5 /></g>",
        "for (const el of [a, b, g, c, d, e, f, i, j, k]) show(el.getBBox());
        show(a.getBoundingClientRect(), b.getBoundingClientRect(), k.getBoundingClientRect());
        show(l.getBBox(), l.getBoundingClientRect());",
    );
    let boxes = [
        "10 5 20 10;",
        "5 5 10 10;",
        // In its own coordinates, not in those around it.
        "5 5 10 10;",
        "0 0 30 40;",
        "1 2 10 5;",
        "5 6 0 10;",
        "0 0 48 48;",
        "3 2 4 5;",
        "0 0 0 0;",
        "0 0 0 0;",
        "36 10 40 20; 136 20 40 40; 0 0 0 0;",
        // The `<svg>` around it starts at 10 and has some room on the left.
        "0 0 4 5; 46 40 8 10;",
    ];
    assert_eq!(log, boxes);
}

#[test]
fn texts_in_pictures_have_sizes() {
    // A letter is 8 pixels wide, which is half of that in the coordinates of this picture.
    let log = measured(
        "<text id=a x=10 y=20 font-size=8>four</text>
        <text id=b x=50 y=20 font-size=8 text-anchor=middle>four<title>Not shown</title></text>
        <text id=c x=50 y=20 font-size=8 class=end>  two  <tspan id=d>parts</tspan> </text>
        <text id=e font-size=8 dominant-baseline=central y=20><tspan x=0>a</tspan><tspan x=0 dy=10>bc</tspan></text>
        <foreignObject id=f x=10 y=10 width=50 height=20><p id=g>some <b>words</b></p></foreignObject>
        <style>.end { text-anchor: end }</style>",
        "for (const el of [a, b, c, d, e]) show(el.getBBox());
        console.log(a.getComputedTextLength(), c.getComputedTextLength(), a.getNumberOfChars(), a.getSubStringLength(0, 2));
        show(a.getBoundingClientRect(), g.getBoundingClientRect());
        a.textContent = 'longer'; show(a.getBBox());",
    );
    let expected = [
        "10 14 16 8;",
        "42 14 16 8;",
        "14 14 36 8;",
        "30 14 20 8;",
        "0 16 8 18;",
        "16 36 4 8",
        "36 28 32 16; 36 20 80 16;",
        "10 14 24 8;",
    ];
    assert_eq!(log, expected);
}

#[test]
fn scripts_find_their_way_in_pictures() {
    let log = measured(
        "<g transform='translate(10 0)'><rect id=a x=10 y=5 width=20 height=10 transform='scale(2)' /></g>
        <path id=b d='M0 0H30V40' /><circle id=c r=10 />",
        "const list = ({ a, b, c, d, e, f }) => console.log(a, b, c, d, e, f);
        list(a.getCTM()); list(a.getScreenCTM()); list(svg.getScreenCTM());
        const at = svg.createSVGPoint(); at.x = 36; at.y = 10;
        const { x, y } = at.matrixTransform(svg.getScreenCTM().inverse()); console.log(x, y);
        console.log(b.getTotalLength(), Math.round(c.getTotalLength() * 10));
        for (const way of [-5, 10, 50, 99]) { const { x, y } = b.getPointAtLength(way); console.log(Math.round(x), Math.round(y)); }",
    );
    let expected = [
        "4 0 0 4 20 0",
        "4 0 0 4 36 0",
        "2 0 0 2 16 0",
        "10 5",
        "70 628",
        "0 0",
        "10 0",
        "30 20",
        "30 40",
    ];
    assert_eq!(log, expected);
}

#[test]
fn changes_of_styles_show_in_pictures() {
    let mut page = Running::start(
        "<style>body { margin: 0 } svg { display: block } .big text { text-anchor: end }
        .big rect { fill: rgb(0, 0, 255) }</style>
        <div id=d><svg width=160 height=32><rect y=16 width=160 height=16 />
        <text x=80 y=13>word</text></svg></div>
        <button onclick=\"d.className = 'big'\">change</button>",
    );
    let first = |page: &Running| page.text().lines().next().unwrap().trim_end().to_owned();
    let color = |page: &Running| page.view().painting.grid.background(3, 1);
    assert_eq!(
        (first(&page).as_str(), color(&page)),
        ("          word", [0; 3])
    );
    page.click("change");
    assert_eq!(
        (first(&page).as_str(), color(&page)),
        ("      word", [0, 0, 255])
    );
}

#[test]
fn all_nodes_get_their_names_from_the_same_place() {
    // Cleaners of HTML take this function and use it for every node.
    let names = js("
        const { get } = Object.getOwnPropertyDescriptor(Node.prototype, 'nodeName');
        const { firstChild } = p, attribute = p.getAttributeNode('id');
        const nodes = [p, firstChild, attribute, document, document.createDocumentFragment(), document.createComment('')];
        console.log(...nodes.map((node) => get.call(node)));
        console.log(...nodes.map((node) => node.nodeName));");
    let line = "P #text id #document #document-fragment #comment";
    assert_eq!(names, format!("{line}\n{line}"));
}
