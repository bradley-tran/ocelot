//! Components, and where their content appears.

use super::*;

/// Defines components by what is in their shadow trees.
const DEFINE: &str =
    "const define = (name, html) => customElements.define(name, class extends HTMLElement {
    constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = html; }
});";

/// What is on the screen, without empty lines.
fn shown(running: &Running) -> Vec<String> {
    let text = running.text();
    let lines = text.lines().map(|line| line.trim_end().to_owned());
    lines.filter(|line| !line.is_empty()).collect()
}

#[test]
fn content_appears_where_its_slot_is() {
    let page = Running::start(&format!(
        "<body style='margin:0'><x-card><p>Body <b>one</b>.</p><h2 slot=title>Title</h2>rest<p slot=gone>never</p></x-card>
        <x-card><p>Body two.</p></x-card>
        <x-outer><i slot=a>passed on</i><i slot=b>never</i></x-outer>
        <x-none>only this</x-none><br><x-soon>until then</x-soon><x-blocked>never</x-blocked>
        <p>A <x-word>small</x-word> word.</p>
        <script>{DEFINE}
            define('x-card', '<div>[<slot name=title>No title</slot>]</div><slot></slot><slot> again</slot><div>end</div>');
            define('x-inner', '<div>inner <slot name=b>never</slot></div>');
            define('x-outer', '<x-inner><slot name=a slot=b></slot></x-inner><div>outer</div>');
            define('x-soon', '<style>p {{ color: red }}</style>');
            define('x-blocked', '<p>blocked</p>');
            define('x-word', '(<slot></slot>)');
        </script>"
    ));
    assert_eq!(
        shown(&page),
        [
            "[",
            "Title",
            "]",
            "Body one.",
            "rest again",
            "end",
            "[No title]",
            "Body two.",
            "again",
            "end",
            "inner passed on",
            "outer",
            "only this",
            "until then",
            "blocked",
            "A (small) word."
        ]
    );
}

#[test]
fn content_moves_between_slots() {
    let mut page = Running::start(&format!(
        "<body style='margin:0'><x-two id=x><b id=b>bold</b></x-two><button id=go>Go</button>
        <script>{DEFINE}
            define('x-two', '<div>1 <slot name=one>empty</slot></div><div>2 <slot id=two>empty</slot></div>');
            const b = document.getElementById('b'), steps = [
                () => {{ b.slot = 'one'; }},
                () => {{ x.append('text'); }},
                () => {{ b.textContent = 'changed'; }},
                () => {{ x.shadowRoot.getElementById('two').name = 'one'; }},
                () => {{ b.remove(); }},
                () => {{ x.replaceChildren(); x.shadowRoot.getElementById('two').remove(); }},
                () => {{ x.shadowRoot.innerHTML = '<slot></slot>'; x.append(b); b.slot = ''; }},
                () => {{ b.slot = 'gone'; }},
                () => {{ b.slot = ''; }},
                () => {{ document.body.prepend(b); }},
            ];
            go.onclick = () => {{ steps.shift()(); console.log(b.getBoundingClientRect().top, b.offsetHeight, x.innerHTML); }};
        </script>"
    ));
    let mut seen = vec![shown(&page)];
    for _ in 0..10 {
        page.click("Go");
        seen.push(shown(&page));
    }
    let seen: Vec<_> = seen.iter().map(|lines| lines.join("|")).collect();
    assert_eq!(
        seen,
        [
            "1 empty|2 bold|[Go]",
            "1 bold|2 empty|[Go]",
            "1 bold|2 text|[Go]",
            "1 changed|2 text|[Go]",
            // The first one with a name gets everything, and the text has no place any more.
            "1 changed|2 empty|[Go]",
            "1 empty|2 empty|[Go]",
            "1 empty|2|[Go]",
            "changed[Go]",
            "[Go]",
            "changed[Go]",
            "changed[Go]",
        ]
        .map(|lines| lines.replace("[Go]", seen[0].rsplit('|').next().unwrap()))
    );
    let changed = "<b id=\"b\" slot=\"\">changed</b>";
    assert_eq!(
        page.log,
        [
            "0 16 <b id=\"b\" slot=\"one\">bold</b>",
            "0 16 <b id=\"b\" slot=\"one\">bold</b>text",
            "0 16 <b id=\"b\" slot=\"one\">changed</b>text",
            "0 16 <b id=\"b\" slot=\"one\">changed</b>text",
            "0 0 text",
            "0 0 ",
            &format!("0 16 {changed}"),
            // Nobody sees it, so it has no size.
            "0 0 <b id=\"b\" slot=\"gone\">changed</b>",
            &format!("0 16 {changed}"),
            "0 16 ",
        ]
        .map(|line| format!("log: {line}"))
    );
}

#[test]
fn what_has_no_place_has_no_size() {
    let html = format!(
        "<body><x-a id=x><p id=p>one<br>two</p></x-a><script>{DEFINE}
            define('x-a', '<slot name=a><p>own</p></slot><slot></slot>');
            const own = x.shadowRoot.querySelector('p');
            for (const slot of ['', 'gone', 'a', 'gone', '']) {{
                p.slot = slot;
                console.log(p.offsetHeight, p.getClientRects().length, own.offsetHeight, own.getClientRects().length);
            }}
        </script>"
    );
    let (both, neither) = ("32 1 16 1", "0 0 16 1");
    assert_eq!(logged(&html), [both, neither, "32 1 0 0", neither, both]);
}

#[test]
fn scripts_know_what_is_in_a_slot() {
    let html = format!(
        "<body><x-a id=a><b slot=head>H</b>text<i>i</i><!--note--></x-a><script>{DEFINE}
        const names = (nodes) => nodes.map((node) => node.id || node.localName || node.data).join(' ') || '-';
        const wait = () => new Promise((done) => setTimeout(done));
        define('x-a', '<slot name=head id=head></slot><slot id=main></slot><slot name=none id=none><!--note--><u>fallback</u></slot>');
        define('x-b', '<x-a><slot id=outer></slot></x-a>');
        (async () => {{
            const root = a.shadowRoot, [head, main, none] = root.querySelectorAll('slot');
            const [bold] = a.children, text = a.childNodes[1];
            console.log(names(head.assignedNodes()), '|', names(main.assignedNodes()), '|', names(main.assignedElements()));
            console.log(names(none.assignedNodes()), '|', names(none.assignedNodes({{ flatten: true }})));
            console.log(bold.assignedSlot === head, text.assignedSlot === main, root.querySelector('u').assignedSlot, a.assignedSlot);
            console.log(names(document.createElement('slot').assignedNodes({{ flatten: true }})));
            root.addEventListener('slotchange', (e) => console.log('change', e.target.id, names(e.target.assignedNodes()), e.bubbles));
            await wait(); console.log('--');
            const p = document.createElement('p'); a.append(p); a.append('more'); await wait(); console.log('--');
            p.slot = 'none'; await wait(); console.log('--');
            bold.remove(); p.className = 'other'; await wait(); console.log('--');
            const b = document.createElement('x-b'); b.innerHTML = '<s>deep</s><em slot=head>lost</em>'; document.body.append(b);
            const inner = b.shadowRoot.querySelector('x-a').shadowRoot.getElementById('main');
            console.log(names(inner.assignedNodes()), '|', names(inner.assignedNodes({{ flatten: true }})), '|', b.lastChild.assignedSlot);
        }})();
        </script>"
    );
    assert_eq!(
        logged(&html),
        [
            "b | text i | i",
            "- | u",
            "true true null null",
            "-",
            "change head b true",
            "change main text i true",
            "--",
            "change main text i p more true",
            "--",
            "change main text i more true",
            "change none p true",
            "--",
            "change head - true",
            "--",
            "outer | s | null",
        ]
    );
}

#[test]
fn components_have_styles_for_what_is_in_their_slots() {
    let html = format!(
        "<body><x-a><h2 slot=title class=no>Title</h2><p>One</p><p class=no>Two</p></x-a>
        <h2 slot=title>Outside</h2><p class=no>Outside</p>
        <script>{DEFINE}
            define('x-a', `<style>slot[name=\"title\"]::slotted(*) {{ color: red; text-align: right }}
                slot:not([name])::slotted(*), a::slotted(b) {{ color: blue; font-style: italic }} ::slotted(*) {{ direction: rtl }}
                ::slotted(.no:not(h2)) {{ display: none }} em {{ color: lime }}</style><slot name=title></slot><slot></slot><em class=no>End</em>`);
            const styles = [...document.querySelectorAll('h2, p')].map((el) => getComputedStyle(el));
            for (const {{ color, display, textAlign, fontStyle, direction }} of styles) console.log(color, display, textAlign, fontStyle, direction);
            const end = document.querySelector('x-a').shadowRoot.querySelector('em');
            console.log(getComputedStyle(end).color, getComputedStyle(end).display, getComputedStyle(end).direction);
        </script>"
    );
    assert_eq!(
        logged(&html),
        [
            "rgb(255, 0, 0) block right normal rtl",
            "rgb(0, 0, 255) block start italic rtl",
            "rgb(0, 0, 255) none start italic rtl",
            "rgb(0, 0, 0) block start normal ltr",
            "rgb(0, 0, 0) block start normal ltr",
            "rgb(0, 255, 0) inline ltr",
        ]
    );
}

/// A shadow tree that comes with the HTML.
fn tree(html: &str) -> String {
    format!("<template shadowrootmode=open>{html}</template>")
}

#[test]
fn scripts_find_the_trees_in_the_html() {
    let html = format!(
        "<body style='margin:0'><x-a id=a>{}content</x-a>
        <div id=closed><template shadowrootmode=closed shadowrootdelegatesfocus shadowrootclonable shadowrootserializable>secret</template></div>
        <x-b id=b><template shadowrootmode=closed><i>kept</i></template></x-b><x-c id=c>{}</x-c><script>
        const {{ shadowRoot: root }} = a;
        console.log(root.mode, root.host === a, root.innerHTML, '|', a.innerHTML, a.childNodes.length, a.firstChild.data);
        console.log(root instanceof ShadowRoot, root.delegatesFocus, root.clonable, root.serializable, root.querySelector('slot').assignedNodes().length);
        console.log(document.querySelectorAll('b, template, ocelot-shadow').length, root.firstChild.getRootNode() === root);
        console.log(document.getElementById('closed').shadowRoot);
        customElements.define('x-b', class extends HTMLElement {{
            constructor() {{
                super(); const inner = this.attachInternals().shadowRoot;
                console.log(inner.mode, inner.innerHTML, this.shadowRoot);
            }}
        }});
        customElements.define('x-c', class extends HTMLElement {{
            constructor() {{
                super(); const old = this.shadowRoot;
                try {{ this.attachShadow({{ mode: 'closed' }}); }} catch (e) {{ console.log(e.name); }}
                const root = this.attachShadow({{ mode: 'open' }});
                console.log(root === old, root.innerHTML === ''); root.innerHTML = '<u>made</u>';
                try {{ this.attachShadow({{ mode: 'open' }}); }} catch (e) {{ console.log(e.name); }}
            }}
        }});
        </script>",
        tree("<b>tree</b><slot></slot>"),
        tree("written")
    );
    let page = Running::start(&html);
    assert_eq!(
        page.log,
        [
            "open true <b>tree</b><slot></slot> | content 1 content",
            "true false false false 1",
            "0 true",
            "null",
            "closed <i>kept</i> null",
            "NotSupportedError",
            "true true",
            "NotSupportedError",
        ]
        .map(|line| format!("log: {line}"))
    );
    assert_eq!(shown(&page), ["treecontent", "secret", "keptmade"]);
}

#[test]
fn only_some_html_of_scripts_has_trees() {
    let html = "<body style='margin:0'><div id=a></div><div id=b></div><div id=c></div><div id=d></div><script>
        const tree = (more = '') => `<x-a><template shadowrootmode=open${more}>tree <slot></slot></template>text</x-a>`;
        const tell = (part) => { const el = part.querySelector('x-a'); console.log(!!el.shadowRoot, el.childNodes.length, el.textContent); };
        a.innerHTML = tree(); tell(a);
        a.insertAdjacentHTML('beforeend', tree()); tell(a.lastChild.parentNode);
        b.setHTMLUnsafe(tree()); tell(b);
        tell(new DOMParser().parseFromString(tree(), 'text/html'));
        const other = Document.parseHTMLUnsafe(tree()); tell(other); c.append(other.querySelector('x-a'));
        // Copies only have a tree if it says so.
        const copy = b.firstChild.cloneNode(true); console.log(copy.shadowRoot, copy.childNodes.length);
        d.setHTMLUnsafe(tree(' shadowrootclonable')); const [first] = d.children;
        first.shadowRoot.firstChild.data = 'changed ';
        const same = first.cloneNode(true); console.log(same.shadowRoot.innerHTML, same.shadowRoot !== first.shadowRoot, same.shadowRoot.clonable);
        d.append(same); first.remove();
        const made = document.createElement('p'), bare = made.cloneNode(); made.attachShadow({ mode: 'open', clonable: true, delegatesFocus: true }).append('own');
        bare.attachShadow({ mode: 'open' }); const { shadowRoot: its } = made.cloneNode(); console.log(its.textContent, its.delegatesFocus, its.serializable, bare.cloneNode().shadowRoot);
        made.shadowRoot.setHTMLUnsafe(tree()); console.log(!!made.shadowRoot.firstChild.shadowRoot);
        document.write(tree()); const written = document.querySelectorAll('x-a'); console.log(!!written[written.length - 1].shadowRoot);
        const template = document.createElement('template'); template.setHTMLUnsafe(tree());
        console.log(template.content.firstChild.shadowRoot.host.localName);
        const { shadowRootMode, shadowRootClonable } = Object.assign(document.createElement('template'), { shadowRootMode: 'open', shadowRootClonable: true });
        console.log(shadowRootMode, shadowRootClonable, a.querySelector('template').shadowRootMode);
        a.remove();
    </script>";
    let page = Running::start(html);
    assert_eq!(
        page.log,
        [
            "false 2 text",
            "false 2 text",
            "true 1 text",
            "false 2 text",
            "true 1 text",
            "null 1",
            "changed <slot></slot> true true",
            "own true false null",
            "true",
            "true",
            "x-a",
            "open true open",
        ]
        .map(|line| format!("log: {line}"))
    );
    assert_eq!(
        shown(&page),
        ["tree text", "tree text", "changed text", "tree text"]
    );
}

#[test]
fn scripts_can_change_the_styles_of_trees() {
    let component = |name: &str| {
        format!(
            "<x-a id={name}>{}<i>i</i></x-a>",
            tree("<style>b { color: red }</style><b>b</b><slot></slot>")
        )
    };
    let html = format!(
        "<body><style>b, i {{ color: lime }}</style><b id=page>page</b>{}{}<script>
        const color = (el) => getComputedStyle(el).color;
        const tell = () => console.log(...[one, two].flatMap((el) => [el.shadowRoot.querySelector('b'), el.querySelector('i')]).concat(page).map(color));
        const root = one.shadowRoot, [sheet] = root.styleSheets; tell();
        console.log(document.styleSheets.length, root.styleSheets.length, sheet.cssRules.length, sheet.cssRules[0].cssText);
        // The other one has the same text, but it is not the same stylesheet.
        sheet.insertRule('::slotted(i) {{ color: blue !important }}', 1); tell();
        sheet.deleteRule(0); tell();
        sheet.disabled = true; tell(); sheet.disabled = false;
        root.querySelector('style').textContent = ':host {{ color: red }}'; tell();
        root.querySelector('style').remove(); tell();
        const made = new CSSStyleSheet(); made.replaceSync('b {{ color: blue }}');
        for (const el of [one, two]) el.shadowRoot.adoptedStyleSheets = [made]; tell();
        made.insertRule('b {{ color: red !important }}'); tell();
        made.replaceSync('b {{ color: lime }}'); tell();
        two.shadowRoot.adoptedStyleSheets = []; tell();
        // The tree takes its styles along, and what is in it can go somewhere else.
        const moved = root.querySelector('b'); page.append(one); tell(); page.append(moved); console.log(color(moved));
        try {{ root.adoptedStyleSheets = [1]; }} catch (e) {{ console.log(e.name, root.adoptedStyleSheets.length); }}
        </script>",
        component("one"),
        component("two")
    );
    let (red, lime, blue, black) = (
        "rgb(255, 0, 0)",
        "rgb(0, 255, 0)",
        "rgb(0, 0, 255)",
        "rgb(0, 0, 0)",
    );
    let rest = format!("{red} {lime} {lime}");
    let two = |first: &str, second: &str| format!("{first} {second} {rest}");
    assert_eq!(
        logged(&html),
        [
            two(red, lime),
            "1 1 1 b { color: red; }".into(),
            two(red, blue),
            two(black, blue),
            two(black, lime),
            two(red, lime),
            two(black, lime),
            // What is adopted comes last.
            format!("{blue} {lime} {blue} {lime} {lime}"),
            two(red, lime),
            format!("{lime} {lime} {lime} {lime} {lime}"),
            two(lime, lime),
            two(lime, lime),
            lime.into(),
            "TypeError 1".into(),
        ]
    );
}

#[test]
fn styles_of_trees_follow_changes() {
    let html = format!(
        "<body><style>x-a > i:first-child {{ color: red }}</style><x-a id=a>{}<i>i</i></x-a><script>
        const root = a.shadowRoot, find = (query) => root.querySelector(query), [i] = a.children;
        const color = (el) => console.log(getComputedStyle(el).color);
        // In front of the others. Its number is higher than the ones of all others.
        const unused = [...'some'].map((name) => document.createElement(name)), style = document.createElement('style'); style.textContent = 'b {{ color: red }} u {{ color: red }}'; find('style').before(style);
        color(find('b')); color(find('u'));
        // Under another condition.
        style.media = 'print'; color(find('u')); style.media = 'all'; color(find('u'));
        // Only styles in the tree ask for this.
        color(find('s')); find('input').checked = true; color(find('s'));
        // A tree is not the first one that is in a component.
        color(i); const first = document.createElement('i'); a.prepend(first); color(i); color(first);
        // Another slot in the same tree.
        i.slot = 'one'; color(i); i.slot = 'two'; color(i);
        </script>",
        tree(
            "<style>b { color: blue } :checked + s { color: lime } div { color: lime } p { color: blue }</style>
            <b>b</b><u>u</u><input type=checkbox><s>s</s><div><slot name=one></slot></div><p><slot name=two></slot></p>"
        )
    );
    let (black, red, lime, blue) = (
        "rgb(0, 0, 0)",
        "rgb(255, 0, 0)",
        "rgb(0, 255, 0)",
        "rgb(0, 0, 255)",
    );
    assert_eq!(
        logged(&html),
        [
            blue, red, black, red, black, lime, red, black, red, lime, blue
        ]
    );
}

#[test]
fn stylesheets_of_trees_can_come_late() {
    let mut page = Running::start(&format!(
        "<body style='margin:0'><x-a>{0}</x-a><x-a>{0}</x-a><button onclick='add()'>add</button><script>
        const styles = [...document.querySelectorAll('x-a')].map((el) => el.shadowRoot.querySelector('style'));
        // The size makes sure that there are styles without it before it arrives.
        const add = () => {{ for (const style of styles) style.textContent = '@import \"/held.css\";'; styles[0].getRootNode().host.offsetWidth; }};
        </script>",
        tree("<style></style><b>bold </b>text ")
    ));
    let button = page.find("add");
    page.tell(ToPage::Click(button));
    let id = loop {
        page.next();
        if let Some(FromPage::Fetch(fetch)) = page.said.last() {
            break fetch.id;
        }
    };
    assert_eq!(shown(&page), ["bold text bold text  add"]);
    page.tell(ToPage::Answer {
        id,
        result: Ok(Answer {
            status: 200,
            url: "https://a.test/held.css".into(),
            headers: vec![("content-type".into(), "text/css".into())],
            body: b"b { display: none }".to_vec(),
            is_whole: true,
        }),
    });
    page.catch_up();
    assert_eq!(shown(&page), ["text text  add"]);
}

#[test]
fn elements_of_scripts_are_defined_later() {
    let html = "<body style='margin:0'><style>:not(:defined) { display: none } x-a:defined { color: red }</style>
        <x-a>one</x-a><x-b>never</x-b><p>text</p><script>
            const defined = () => document.querySelectorAll('body > :defined').length;
            const [a] = document.getElementsByTagName('x-a'), early = document.createElement('x-a');
            console.log(a.matches(':defined'), defined(), getComputedStyle(a).display);
            customElements.define('x-a', class extends HTMLElement {});
            console.log(a.matches(':defined'), defined(), getComputedStyle(a).color, early.matches(':defined'));
            document.body.append(early, document.createElement('x-a'), new (customElements.get('x-a'))());
            console.log(document.querySelectorAll('x-a:defined').length, a.cloneNode().matches(':defined'));
        </script>";
    let page = Running::start(html);
    assert_eq!(
        page.log,
        ["false 3 none", "true 4 rgb(255, 0, 0) false", "4 true",]
            .map(|line| format!("log: {line}"))
    );
    assert_eq!(shown(&page), ["one", "text"]);
}

#[test]
fn parts_and_classes_of_components_can_change() {
    let html = format!(
        "<body><style>x-a::part(big) {{ color: red }} .on::part(big) {{ color: blue }}</style>
        <section><x-a id=a><b>slotted</b>{}</x-a></section><script>
        const root = a.shadowRoot, own = root.querySelector('i'), [slotted] = a.children, slot = root.querySelector('slot');
        const tell = () => console.log(...[own, slotted].map((el) => getComputedStyle(el).color.replace('rgb', '')), own.part.value);
        tell(); own.part.add('big'); tell(); a.className = 'on'; tell(); own.part.remove('big'); tell();
        a.className = ''; tell(); a.slot = 'any'; tell(); slot.name = 'other'; tell(); slotted.slot = 'other'; tell();
        </script>",
        tree(
            "<style>:host(.on) i { color: lime } :host([slot]) { color: red } slot:not([name])::slotted(b) { color: blue }</style>
            <i>own</i><slot></slot>"
        )
    );
    let (black, red, lime, blue) = ("(0, 0, 0)", "(255, 0, 0)", "(0, 255, 0)", "(0, 0, 255)");
    assert_eq!(
        logged(&html),
        [
            format!("{black} {blue} "),
            format!("{red} {blue} big"),
            // The page wins against the component.
            format!("{blue} {blue} big"),
            format!("{lime} {blue} "),
            format!("{black} {blue} "),
            format!("{red} {blue} "),
            format!("{red} {red} "),
            format!("{red} {red} "),
        ]
    );
}

#[test]
fn articles_can_be_made_of_components() {
    let sentence =
        "This is a sentence with a number of words in it, and here is some more of the text. ";
    let text = format!("<p>{}</p>", sentence.repeat(6)).repeat(4);
    let mut page = Running::start(&format!(
        "<title>The long story of slots</title><body><x-menu><a href=/a>Home</a> <a href=/b>News</a></x-menu>
        <x-page><h1 slot=title>The long story of slots</h1><div slot=side><a href=/1>Related</a></div>
        <article>{text}<x-note>Inside of the article is a note.</x-note><x-quote><p>Wise words</p><footer>Someone</footer></x-quote></article></x-page>
        <script>{DEFINE}
            define('x-menu', '<nav><slot></slot></nav>');
            define('x-page', '<header><slot name=title></slot></header><main><slot></slot></main><aside><slot name=side></slot></aside><footer>Footer</footer>');
            define('x-note', '<div><b>Note:</b> <slot></slot></div>');
            define('x-quote', '<blockquote><slot></slot></blockquote>');
        </script>"
    ));
    let whole = page.text();
    page.tell(ToPage::Read(true));
    page.settle();
    let article = page.text();
    assert!(
        article.trim().starts_with("The long story of slots"),
        "{article}"
    );
    let count = |text: &str, words: &str| text.matches(words).count();
    // Who said something is a part of the quote, although it is in a footer.
    for words in [
        "This is a",
        "Note: Inside of the article",
        "Wise words",
        "Someone",
    ] {
        assert!(count(&whole, words) > 0, "{words} in {whole}");
        assert_eq!(count(&article, words), count(&whole, words), "{article}");
    }
    for words in ["Home", "Related", "Footer"] {
        assert_eq!(count(&whole, words), 1, "{whole}");
        assert_eq!(count(&article, words), 0, "{article}");
    }
    page.tell(ToPage::Read(false));
    page.settle();
    assert_eq!(page.text(), whole);
}

#[test]
fn scripts_know_which_version_of_a_picture_is_shown() {
    let svg = |size: u32| {
        format!("<svg xmlns='http://www.w3.org/2000/svg' width='{size}' height='{size}'/>")
    };
    let (small, large) = (svg(40), svg(80));
    let kind = "image/svg+xml";
    let files = [
        ("https://a.test/dir/small.svg", kind, &*small),
        ("https://a.test/dir/large.svg", kind, &*large),
    ];
    let page = Running::with_files(
        "<body><picture><source id=s srcset='small.svg 0.5x, large.svg 1x' media='(min-width: 1px)'><img id=i src=other.svg></picture>
        <img id=plain src=large.svg><picture id=late><img src=small.svg></picture><script>
            const tell = () => console.log(i.currentSrc, i.naturalWidth, i.width, i.src, i.complete);
            const next = () => new Promise((done) => { i.onload = done; });
            onload = async () => {
                const s = document.getElementById('s'); tell();
                let loaded = next(); s.srcset = 'large.svg'; await loaded; tell();
                loaded = next(); i.src = 'small.svg'; s.media = 'print'; s.remove(); await loaded; tell();
                document.querySelector('picture').append(s); s.media = ''; tell();
                console.log(plain.currentSrc, plain.naturalWidth);
                const other = document.createElement('source'); other.srcset = 'late.svg'; late.prepend(other);
                console.log(late.lastChild.currentSrc);
            };
        </script>",
        &files,
    );
    let dir = "https://a.test/dir";
    assert_eq!(
        page.log,
        [
            format!("log: {dir}/small.svg 80 80 {dir}/other.svg true"),
            format!("log: {dir}/large.svg 80 80 {dir}/other.svg true"),
            format!("log: {dir}/small.svg 40 40 {dir}/small.svg true"),
            // This one comes after the image, so it does not count.
            format!("log: {dir}/small.svg 40 40 {dir}/small.svg true"),
            format!("log: {dir}/large.svg 80"),
            format!("log: {dir}/late.svg"),
        ]
    );
    let asked = |name: &str| {
        let is_name =
            |said: &&FromPage| matches!(said, FromPage::Fetch(fetch) if fetch.url.ends_with(name));
        page.said.iter().filter(is_name).count()
    };
    assert_eq!(asked("other.svg"), 0);
    assert_eq!(asked("late.svg"), 1);
}

#[test]
fn texts_keep_the_fonts_of_the_page() {
    let html = "<body><p id=p style='font-family: Georgia, serif'>text <i id=i style='font-family: Material Icons'>star</i></p>
        <script>console.log(getComputedStyle(p).fontFamily, '|', getComputedStyle(i).fontFamily, '|', p.textContent, '|', p.innerText);</script>";
    let page = Running::start(html);
    assert_eq!(
        page.log,
        ["log: Georgia, serif | Material Icons | text star | text star"]
    );
    assert_eq!(shown(&page), [" text ★"]);
}

#[test]
fn there_are_no_plugins_and_service_workers() {
    let log = js("
        const { plugins, mimeTypes, serviceWorker } = navigator;
        console.log(plugins instanceof PluginArray, plugins.length, plugins.item(0), plugins.namedItem('x'), [...plugins].length, Object.keys(plugins).length);
        for (const name in plugins) console.log('not empty', name);
        console.log(mimeTypes instanceof MimeTypeArray, mimeTypes.length);
        console.log(serviceWorker instanceof ServiceWorkerContainer, 'serviceWorker' in navigator, serviceWorker.controller);
        serviceWorker.addEventListener('message', () => {});
        serviceWorker.ready.then(() => console.log('never'));
        (async () => {
            console.log((await serviceWorker.getRegistrations()).length, await serviceWorker.getRegistration());
            await serviceWorker.register('/sw.js').catch((e) => console.log(e.name));
        })();
    ");
    assert_eq!(
        log,
        "true 0 null null 0 0\ntrue 0\ntrue true null\n0 undefined\nSecurityError"
    );
}

#[test]
fn nodes_know_the_document_that_they_are_in() {
    // Turbo only makes a part of an answer its own component if that is from another document.
    let html = "<div id=a></div><script>
        class Part extends HTMLElement { constructor() { super(); this.isMade = true; } }
        customElements.define('x-part', Part);
        const alone = document.createElement('p'); console.log(alone.ownerDocument === document);
        const other = new DOMParser().parseFromString('<x-part><b>New</b></x-part>', 'text/html');
        const part = other.querySelector('x-part'), text = part.firstChild.firstChild;
        console.log(part.ownerDocument === other, text.ownerDocument === other, other.ownerDocument, part instanceof Part);
        const own = document.importNode(part, true); console.log(own.ownerDocument === document, own instanceof Part, own.isMade);
        a.append(own, part); console.log(part.ownerDocument === document, a.ownerDocument === document, alone.ownerDocument === document);
        const made = document.createRange().createContextualFragment('<x-part></x-part>');
        console.log(made.firstChild instanceof Part, made.ownerDocument === document);
    </script>";
    assert_eq!(
        logged(html),
        [
            "true",
            "true true null false",
            "true true true",
            "true true true",
            "true true",
        ]
    );
}
