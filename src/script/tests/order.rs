//! Which of the stylesheets of a page counts when scripts add and move them.

use super::*;

/// Makes stylesheets that say how wide the element `p` is, and logs how wide it is.
const HELP: &str = "const make = (width) => { const el = document.createElement('style'); el.textContent = `#p { width: ${width}px }`; return el; };
    const made = (width) => { const sheet = new CSSStyleSheet(); sheet.replaceSync(`#p { width: ${width}px }`); return sheet; };
    const say = (...more) => console.log(p.offsetWidth, ...more);";

#[test]
fn stylesheets_count_in_the_order_of_the_page() {
    let html = format!(
        "<head><style id=a>#p {{ width: 1px }}</style><style id=b>#p {{ width: 2px }}</style></head>
        <body><div id=p></div><script>{HELP}
        const head = document.head, body = document.body, c = make(3), d = make(4), box = document.createElement('div');
        const all = () => say([...document.styleSheets].map((sheet) => sheet.cssRules[0].style.width.slice(0, 1)).join(''));
        all(); head.prepend(c); all(); b.before(d); all(); b.remove(); all();
        console.log('moves');
        head.append(c); all(); head.prepend(c); all(); head.append(a); all(); head.append(d, c); all();
        console.log('together with others');
        box.append(make(5), make(6)); body.prepend(box); all(); box.after(c); all(); body.append(box); all();
        box.firstChild.before(box.lastChild); all(); body.after(head); all(); body.before(head); box.remove(); all();
        console.log('changes');
        d.textContent = '#p {{ width: 7px }}'; all(); d.sheet.insertRule('#p {{ width: 8px }}', 1); all();
        body.append(d); all(); d.media = 'print'; all(); c.disabled = true; all(); d.media = ''; c.disabled = false; all();
        </script>"
    );
    assert_eq!(
        logged(&html),
        [
            "2 12",
            "2 312",
            "2 3142",
            "4 314",
            "moves",
            "3 143",
            "4 314",
            "1 341",
            "3 143",
            "together with others",
            "6 14356",
            "3 14563",
            "6 14356",
            "5 14365",
            "4 36514",
            "3 143",
            "changes",
            "3 173",
            "3 173",
            "8 137",
            "3 137",
            "1 137",
            "8 137",
        ]
    );
}

#[test]
fn stylesheets_that_scripts_have_made_come_last() {
    // They are the same for the page and for a shadow tree.
    let script = "const one = made(10), two = made(20), three = made(30);
        const all = () => say(root.adoptedStyleSheets.map((sheet) => sheet.cssRules[0].cssText.match(/\\d+/)[0]).join(' '));
        root.adoptedStyleSheets = [one]; all(); add(make(5)); all();
        root.adoptedStyleSheets = [one, two]; all(); root.adoptedStyleSheets = [two, one]; all(); root.adoptedStyleSheets = [two, one, two]; all(); root.adoptedStyleSheets = [two, one];
        console.log('in place');
        const list = root.adoptedStyleSheets;
        list.push(three); all(); list.pop(); all(); list.splice(0, 1, three, two); all(); list.reverse(); all(); list[2] = two; all(); list.length = 1; all();
        console.log('changes', list === root.adoptedStyleSheets);
        one.replaceSync('#p { width: 40px }'); all(); one.insertRule('#p { width: 50px }', 1); all(); one.disabled = true; all(); one.disabled = false; all();
        for (const wrong of [() => list.push(1), () => { list[9] = two; }, () => { root.adoptedStyleSheets = [two, null]; }]) {
            try { wrong(); } catch (e) { console.log(e.name); }
        }
        all(); root.adoptedStyleSheets = []; all(); list.push(two); all();
        // One stylesheet can be in both.
        if (root !== document) { document.adoptedStyleSheets = [two]; two.replaceSync('#p { width: 60px } #q { width: 60px }'); all(); console.log(q.offsetWidth); }";
    let page = format!(
        "<head></head><body><div id=p></div><script>{HELP}
        const root = document, add = (el) => document.body.append(el); {script}</script>"
    );
    let tree = format!(
        "<body><div id=q></div><div id=host></div><script>{HELP}
        const root = host.attachShadow({{ mode: 'open' }}); root.innerHTML = '<div id=p></div>';
        const p = root.firstChild, add = (el) => root.append(el); {script}</script>"
    );
    let expected = [
        "10 10",
        "10 10",
        "20 10 20",
        "10 20 10",
        "20 20 10 20",
        "in place",
        "30 20 10 30",
        "10 20 10",
        "10 30 20 10",
        "30 10 20 30",
        "20 10 20 20",
        "10 10",
        "changes true",
        "40 40",
        "50 40",
        "5 40",
        "50 40",
        "TypeError",
        "RangeError",
        "TypeError",
        "50 40",
        "5 ",
        "20 20",
    ];
    assert_eq!(logged(&page), expected);
    assert_eq!(logged(&tree), [&expected[..], &["60 60", "60"]].concat());
}

#[test]
fn stylesheets_of_links_count_where_the_link_is() {
    let files = ["1", "2", "3", "4"].map(|width| {
        let url = format!("https://a.test/dir/{width}.css");
        (url, format!("#p {{ width: {width}px; height: {width}em }}"))
    });
    let files: Vec<_> = files
        .iter()
        .map(|(url, css)| (&url[..], "text/css", &css[..]))
        .collect();
    let html = format!(
        "<head><style id=a>#p {{ width: 9px }}</style></head><body><div id=p></div><script>{HELP}
        const link = (name) => Object.assign(document.createElement('link'), {{ rel: 'stylesheet', href: name + '.css' }});
        const [first, last, gone, inner] = [1, 2, 3, 4].map(link), box = document.createElement('div');
        const height = () => p.offsetHeight / 16;
        document.head.prepend(first);
        first.onload = () => {{
            say(height()); document.head.append(first); say(height());
            document.head.append(last);
            // These are gone before their stylesheets arrive.
            document.head.append(gone); gone.remove(); box.append(inner); document.body.append(box); box.innerHTML = '';
            last.onload = () => setTimeout(() => {{ say(height(), String(gone.sheet), document.styleSheets.length); last.after(first); say(height()); }}, 50);
        }};
        </script>"
    );
    let page = Running::with_files(&html, &files);
    let log = page
        .log
        .iter()
        .filter_map(|line| line.strip_prefix("log: "));
    assert_eq!(log.collect::<Vec<_>>(), ["9 1", "1 1", "2 2 null 3", "1 1"]);
}

#[test]
fn stylesheets_keep_the_order_of_the_page() {
    // Moves, adds and removes stylesheets and boxes with some in them, in the page and in a shadow tree.
    let script = "let number = 1, seed = 7;
        const random = (count) => { seed = (seed * 48271) % 2147483647; return seed % count; };
        const wrong = [];
        for (let step = 0; step < 400; step++) {
            const boxes = [root, ...root.querySelectorAll('div:not(#p)')], all = [...root.querySelectorAll('style, div:not(#p)')];
            const el = all[random(all.length || 1)], to = boxes[random(boxes.length)], before = to.childNodes[random(to.childNodes.length + 1)] ?? null;
            const kind = random(8);
            if (kind < 2) to.insertBefore(make(number++), before);
            else if (kind < 3) to.insertBefore(document.createElement('div'), before);
            else if (kind < 6 && el && !el.contains(to) && el !== before) to.insertBefore(el, before);
            else if (kind < 7 && el) el.remove();
            if (random(3)) continue;
            // Without the last one, the one before it counts.
            const sheets = [...root.querySelectorAll('style')], off = [];
            for (let more = random(4) ? 1 : sheets.length; more; more--) {
                const last = sheets.pop(), width = last?.textContent.match(/\\d+/)[0] ?? '0';
                if (String(p.offsetWidth) !== width) wrong.push(`${step}: ${p.offsetWidth}, not ${width}`);
                if (!last) break;
                last.disabled = true;
                off.push(last);
            }
            for (const el of off) el.disabled = false;
        }
        console.log(number > 80, wrong.slice(0, 3).join('; '));";
    let page = format!(
        "<body><p id=p style='display: inline-block'></p><script>{HELP} const root = document.body; {script}</script>"
    );
    let tree = format!(
        "<body><div id=host></div><script>{HELP} const root = host.attachShadow({{ mode: 'open' }});
        root.innerHTML = '<p id=p style=\"display: inline-block\"></p>'; const p = root.firstChild; {script}</script>"
    );
    assert_eq!(logged(&page), ["true "]);
    assert_eq!(logged(&tree), ["true "]);
}
