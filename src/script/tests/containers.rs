//! Styles that depend on the size of the box that something is in, while scripts change things.

use super::*;

/// The first column of the text is shown in containers that are wider than 200 pixels, and the second one in
/// others.
const STYLE: &str = "<style>
    .box { container-type: inline-size; width: 160px } .wide { width: 240px }
    .big { display: none } @container (width > 200px) { .big { display: inline } .small { display: none } }
</style>";
const TEXT: &str = "<i class=big>big</i><i class=small>small</i>";
/// Logs which texts are shown.
const SAY: &str = "const say = () => console.log([...document.querySelectorAll('i')]
    .filter((el) => el.offsetWidth).map((el) => el.textContent).join(' '));";

#[test]
fn styles_follow_the_containers() {
    let html = format!(
        "<body>{STYLE}<style id=more></style><div id=a class=box>{TEXT}</div><div id=b>{TEXT}</div><script>{SAY}
        say(); a.className = 'box wide'; say(); a.className = 'box'; say();
        a.style.width = '208px'; say(); a.style.paddingLeft = '8px'; say();
        a.style.boxSizing = 'border-box'; say(); a.style.width = '';
        console.log('types');
        b.style.width = '400px'; say(); b.style.containerType = 'inline-size'; say();
        b.style.containerType = 'size'; say(); b.style.containerType = ''; say();
        console.log('displays');
        b.className = 'box wide'; b.style.display = 'contents'; say(); b.style.display = ''; say();
        b.style.display = 'none'; say(); b.style.display = 'flex'; say();
        console.log('moves');
        a.append(b.firstChild); say(); b.prepend(a.lastChild); say();
        const last = b.cloneNode(true); last.className = 'box'; last.style.width = ''; b.after(last); say(); last.remove(); say();
        b.replaceChildren(a); say(); a.className = ''; say();
        </script>"
    );
    assert_eq!(
        logged(&html),
        [
            "small small",
            "big small",
            "small small",
            "big small",
            "big small",
            "small small",
            "types",
            "small small",
            "small big",
            "small big",
            "small small",
            "displays",
            "small small",
            "small big",
            "small",
            "small big",
            "moves",
            "small",
            "small big",
            "small big small",
            "small big",
            "small",
            "big",
        ]
    );
}

#[test]
fn names_of_containers_can_change() {
    let html = format!(
        "<body><style>.box {{ container-type: inline-size; width: 240px }} i {{ display: none }}
        @container one (width > 200px) {{ .a {{ display: inline }} }} @container two {{ .b {{ display: inline }} }}
        @container style(--good: yes) {{ .c {{ display: inline }} }}</style>
        <div class=box><p id=p><i class=a>a</i><i class=b>b</i><i class=c>c</i></p></div><script>{SAY}
        const box = p.parentNode;
        say(); box.style.containerName = 'one'; say(); box.style.containerName = 'two'; say();
        box.style.container = 'one two / inline-size'; say(); box.style.container = ''; say();
        p.style.containerName = 'two'; say(); p.style.containerName = 'one'; say();
        p.style.setProperty('--good', 'yes'); say(); p.style.setProperty('--good', 'no'); say();
        </script>"
    );
    assert_eq!(logged(&html), ["", "a", "b", "a b", "", "b", "", "c", ""]);
}

#[test]
fn scripts_can_change_the_rules_for_containers() {
    let html = format!(
        "<body><style id=s>.box {{ container-type: inline-size; width: 240px }} .big {{ display: none }}</style>
        <div class=box>{TEXT}</div><script>{SAY}
        const {{ sheet }} = s, rule = '@container (width > 200px) {{ .big {{ display: inline }} }}';
        say(); sheet.insertRule(rule, 2); say();
        const [,, {{ constructor, cssText, cssRules }}] = sheet.cssRules;
        console.log(constructor.name, cssText.replace(/\\s+/g, ' '), cssRules.length);
        sheet.deleteRule(2); say();
        s.textContent += rule.replace('200', '240'); say(); s.textContent += rule; say();
        for (const wrong of ['@container {{ i {{ color: red }} }}', '@container (width > ) {{']) {{
            try {{ sheet.insertRule(wrong); say(); }} catch (e) {{ console.log(e.name); }}
        }}
        console.log(CSS.supports('container-type: inline-size'), CSS.supports('width', '1cqw'));
        console.log(CSS.supports('container: a / size'), CSS.supports('container-type: big'));
        const own = new CSSStyleSheet(); own.replaceSync('@container (width > 200px) {{ .small {{ display: none }} }}');
        document.adoptedStyleSheets = [own]; say();
        </script>"
    );
    assert_eq!(
        logged(&html),
        [
            "small",
            "big small",
            "CSSContainerRule @container (width > 200px) { .big { display: inline; } } 1",
            "small",
            "small",
            "big small",
            "SyntaxError",
            "big small",
            "true true",
            "true false",
            "big",
        ]
    );
}

#[test]
fn lengths_follow_the_containers() {
    let html = "<body style='margin:0'><style>.box { container-type: size; width: 200px; height: 96px }</style>
        <div class=box id=a><p id=p style='width:50cqw;height:50cqh;margin:0'></p><b id=b hidden style='width:50cqw'></b></div><script>
        const say = () => console.log(p.offsetWidth, p.offsetHeight, getComputedStyle(b).width);
        say(); a.style.width = '400px'; say(); a.style.height = '160px'; say();
        a.style.containerType = 'inline-size'; say(); a.style.containerType = 'normal'; say();
        p.style.width = '80px'; a.style.containerType = 'size'; say(); a.style.height = '32px'; say();
        a.style.display = 'none'; say();
        </script>";
    // The window has 480 by 320 pixels.
    assert_eq!(
        logged(html),
        [
            "100 48 100px",
            "200 48 200px",
            "200 80 200px",
            "200 160 200px",
            "240 160 240px",
            "80 80 200px",
            "80 16 200px",
            "0 0 240px",
        ]
    );
}

#[test]
fn containers_follow_the_window() {
    let mut page = Running::start(&format!(
        "<body style='margin:0'>{STYLE}<div style='container-type: inline-size; width: 50%'>{TEXT}</div>"
    ));
    assert_eq!(page.text().trim(), "big");
    for (cols, text) in [(50, "small"), (51, "big"), (20, "small"), (60, "big")] {
        page.tell(ToPage::Resize { cols, rows: 20 });
        page.settle();
        assert_eq!(page.text().trim(), text, "{cols}");
    }
}

#[test]
fn nobody_sees_the_steps_in_between() {
    // The box is only as high as before once its styles fit its new width.
    let page = Running::with_files(
        "<body style='margin:0'><style>#a { container-type: inline-size; width: 400px }
        #b { height: 0; padding-top: 300%; background: url(wrong.png) }
        @container (width > 200px) { #b { background: url(wide.png) } }
        @container (width < 200px) { #b { padding-top: 1200%; background: url(small.png) } }</style>
        <div id=a><div id=b></div></div><script>
        let isChanged = false;
        const change = () => { a.style.width = '100px'; console.log(b.offsetHeight, scrollY); };
        new ResizeObserver(() => {
            console.log('size', b.offsetWidth, b.offsetHeight);
            if (!isChanged) setTimeout(change, 20);
            isChanged = true;
        }).observe(b);
        scrollTo(0, 800);
        </script>",
        &[],
    );
    let expected = ["size 400 1200", "1200 800", "size 100 1200"];
    let expected = expected.map(|line| format!("log: {line}"));
    let mut log = page.log.clone();
    log.retain(|line| line.starts_with("log: "));
    assert_eq!(log, expected);
    let pictures = page.said.iter().filter_map(|said| match said {
        FromPage::Fetch(fetch) => fetch.url.rsplit('/').next(),
        _ => None,
    });
    assert_eq!(pictures.collect::<Vec<_>>(), ["wide.png", "small.png"]);
}

#[test]
fn styles_of_components_follow_their_containers() {
    let html = format!(
        "<body><x-a id=a></x-a><x-a id=b><i class=big>slotted</i></x-a><script>{SAY}
        customElements.define('x-a', class extends HTMLElement {{ constructor() {{ super();
            this.attachShadow({{ mode: 'open' }}).innerHTML = `<style>
                :host {{ display: block; container-type: inline-size; width: 160px }} b, ::slotted(i) {{ display: none }}
                @container (width > 200px) {{ b, ::slotted(i) {{ display: inline }} }}</style><b>inside</b><slot></slot>`;
        }} }});
        const all = () => console.log([a.shadowRoot.querySelector('b'), b.shadowRoot.querySelector('b'), b.firstChild]
            .map((el) => el.offsetWidth > 0).join(' '));
        all(); a.style.width = '240px'; all(); b.style.width = '240px'; all(); a.style.width = ''; all();
        </script>"
    );
    assert_eq!(
        logged(&html),
        [
            "false false false",
            "true false false",
            "true true true",
            "false true true"
        ]
    );
}

#[test]
fn pages_that_never_come_to_rest_go_on() {
    // The box is as high as what is in it, and that depends on how high the box is.
    let html = "<body><style>#a { container-type: size; width: 80px } #b { display: none; height: 80px }
        @container (height < 32px) { #b { display: block } }</style><div id=a>a<div id=b></div></div><script>
        const first = a.offsetHeight, start = performance.now();
        for (let i = 0; i < 50; i++) { document.body.style.margin = `${i}px`; a.offsetHeight; }
        console.log(first === a.offsetHeight, performance.now() - start < 5000);
        </script>";
    assert_eq!(logged(html), ["true true"]);
}
