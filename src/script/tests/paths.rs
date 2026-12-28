//! How events travel through components.

use super::*;

/// A component with a slot, another one in its shadow tree, and scripts that note what they hear.
const PARTS: &str = r#"<body><main id=main><x-box id=box><b id=text>Text</b><b id=more slot=more>More</b></x-box></main>
    <script>
        const heard = [], name = (it) => it === window ? 'window' : it === document ? 'document'
            : it instanceof ShadowRoot ? `(${it.host.id})` : it?.id || it?.localName || String(it);
        const tell = (label) => { console.log(label, heard.join(' ')); heard.length = 0; };
        class Box extends HTMLElement {
            constructor() {
                super();
                const mode = this.getAttribute('mode') ?? 'open';
                this.tree = this.attachShadow({ mode });
                this.tree.innerHTML = this.inside ?? '<div id=frame><slot id=slot></slot><slot id=other name=more></slot><i id=one>One</i><i id=two>Two</i></div>';
            }
        }
        customElements.define('x-box', Box);
        const box = document.querySelector('#box'), text = document.querySelector('#text');
        const part = (id) => box.tree.getElementById(id);
        const listen = (type, nodes) => {
            for (const node of nodes) for (const isCapturing of [true, false]) node.addEventListener(type, (event) => {
                heard.push(`${isCapturing ? 'down' : 'up'}:${name(node)}:${name(event.target)}:${event.eventPhase}`);
            }, isCapturing);
        };
    </script>"#;

fn told(script: &str) -> Vec<String> {
    logged(&format!("{PARTS}<script>{script}</script>"))
}

#[test]
fn events_pass_through_the_slot() {
    let out = told(
        r#"
        listen('a', [text, part('slot'), box.tree, box, window]);
        text.dispatchEvent(new Event('a', { bubbles: true }));
        tell('text');
        const names = (event) => event.composedPath().map(name).join(' ');
        text.addEventListener('b', (event) => console.log(names(event)));
        text.dispatchEvent(new Event('b'));
        document.querySelector('#more').addEventListener('b', (event) => console.log(names(event)));
        document.querySelector('#more').dispatchEvent(new Event('b'));
        "#,
    );
    let heard = "text down:window:text:1 down:box:text:1 down:(box):text:1 down:slot:text:1 \
         down:text:text:2 up:text:text:2 up:slot:text:3 up:(box):text:3 up:box:text:3 \
         up:window:text:3";
    let path = "text slot frame (box) box main body html document window";
    let more = "more other frame (box) box main body html document window";
    assert_eq!(out, [heard, path, more]);
}

#[test]
fn events_leave_a_component_only_if_they_are_composed() {
    let out = told(
        r#"
        listen('a', [part('one'), box.tree, box, window]);
        part('one').dispatchEvent(new Event('a', { bubbles: true }));
        tell('kept');
        part('one').dispatchEvent(new Event('a', { bubbles: true, composed: true }));
        tell('told');
        // The component itself is a target, so it also hears what does not bubble.
        const quiet = new Event('a', { composed: true });
        part('one').dispatchEvent(quiet);
        tell('quiet');
        console.log(name(quiet.target), quiet.composedPath().length);
        const kept = new Event('a');
        part('one').dispatchEvent(kept);
        console.log(kept.target);
        // The target is the component afterwards, also if nobody outside has heard of the event.
        box.tree.addEventListener('b', (event) => event.stopPropagation(), true);
        const stopped = new Event('b', { composed: true });
        part('one').dispatchEvent(stopped);
        console.log(name(stopped.target));
        heard.length = 0;
        document.dispatchEvent(new Event('a'));
        tell('page');
        "#,
    );
    assert_eq!(
        out,
        [
            "kept down:(box):one:1 down:one:one:2 up:one:one:2 up:(box):one:3",
            "told down:window:box:1 down:box:box:2 down:(box):one:1 down:one:one:2 \
             up:one:one:2 up:(box):one:3 up:box:box:2 up:window:box:3",
            "quiet down:window:box:1 down:box:box:2 down:(box):one:1 down:one:one:2 \
             up:one:one:2 up:box:box:2",
            "box 0",
            "null",
            "box",
            "page down:window:document:1",
        ]
    );
}

#[test]
fn closed_components_keep_their_parts_to_themselves() {
    let out = told(
        r#"
        main.innerHTML = '<x-box id=shut mode=closed><b id=text>Text</b></x-box>';
        const shut = main.firstChild, inner = shut.tree.getElementById('one');
        const names = (event) => event.composedPath().map(name).join(' ');
        for (const node of [shut, inner]) node.addEventListener('a', (event) => console.log(name(node), 'hears', names(event)));
        inner.dispatchEvent(new Event('a', { composed: true }));
        shut.firstChild.dispatchEvent(new Event('a', { bubbles: true }));
        console.log(shut.firstChild.assignedSlot, shut.shadowRoot);
        // What is in an open one that is in a closed one cannot be seen either.
        const open = document.createElement('x-box');
        open.id = 'open';
        shut.tree.append(open);
        inner.id = 'outer';
        shut.addEventListener('c', (event) => console.log(names(event)));
        open.tree.getElementById('one').dispatchEvent(new Event('c', { composed: true }));
        "#,
    );
    assert_eq!(
        out,
        [
            "one hears one frame (shut) shut main body html document window",
            "shut hears shut main body html document window",
            "shut hears text shut main body html document window",
            "null null",
            "shut main body html document window",
        ]
    );
}

#[test]
fn moves_within_a_component_stay_in_it() {
    let out = told(
        r#"
        const move = (from, to) => from.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, composed: true, relatedTarget: to }));
        for (const node of [part('one'), box.tree, box, document]) node.addEventListener('mouseout', (event) => {
            heard.push(`${name(node)}:${name(event.target)}:${name(event.relatedTarget)}`);
        });
        move(part('one'), part('two'));
        tell('within');
        move(part('one'), main);
        tell('out');
        move(main, part('one'));
        tell('in');
        move(box, part('one'));
        tell('deeper');
        move(box, box);
        tell('same');
        "#,
    );
    assert_eq!(
        out,
        [
            "within one:one:two (box):one:two",
            "out one:one:main (box):one:main box:box:main document:box:main",
            "in document:main:box",
            "deeper ",
            "same box:box:box document:box:box",
        ]
    );
}

#[test]
fn components_hear_of_clicks_on_what_is_in_their_slots() {
    let mut running = Running::start(
        r#"<x-group><x-option value=s>Small</x-option><x-option value=l>Large</x-option></x-group>
        <x-outer><i>Slanted</i>Plain</x-outer>
        <x-off><span style="cursor: pointer">Switched off</span></x-off>
        <script>
            class Option extends HTMLElement {
                constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = '<span><slot></slot></span>'; }
            }
            customElements.define('x-option', Option);
            class Group extends HTMLElement {
                constructor() {
                    super();
                    this.attachShadow({ mode: 'open' }).innerHTML = '<div><slot></slot></div>';
                    this.shadowRoot.querySelector('slot').addEventListener('click', (event) => {
                        console.log('picked', event.target.closest('x-option').getAttribute('value'));
                    });
                }
            }
            customElements.define('x-group', Group);
            customElements.define('x-inner', class extends HTMLElement {
                constructor() {
                    super();
                    this.attachShadow({ mode: 'open' }).innerHTML = '<slot></slot>';
                    this.shadowRoot.firstChild.onclick = (event) => console.log('inner', event.target.localName);
                }
            });
            customElements.define('x-outer', class extends HTMLElement {
                constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = '<x-inner><slot style="display: inline-block"></slot></x-inner>'; }
            });
            class Off extends HTMLElement {
                constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = '<button disabled><slot></slot></button>'; }
            }
            customElements.define('x-off', Off);
            document.querySelector('x-off').addEventListener('click', () => console.log('off'));
        </script>"#,
    );
    running.click("Large");
    running.click("Small");
    running.click("Switched off");
    assert_eq!(running.log, ["log: picked l", "log: picked s"]);
    running.log.clear();
    running.click("Slanted");
    running.click("Plain");
    assert_eq!(running.log, ["log: inner i", "log: inner slot"]);
}

#[test]
fn whole_pages_in_a_slot_are_not_one_button() {
    let html = r#"<x-app><p>Words <button>1</button> <button>2</button> <button>3</button> <button>4</button></p></x-app>
        <script>
            customElements.define('x-app', class extends HTMLElement {
                constructor() {
                    super();
                    this.attachShadow({ mode: 'open' }).innerHTML = '<slot></slot>';
                    this.shadowRoot.firstChild.addEventListener('click', () => {});
                }
            });
        </script>"#;
    let running = Running::start(html);
    let grid = &running.view().painting.grid;
    let all = grid.to_text();
    let place = |text| {
        let mut lines = all.lines().enumerate();
        lines.find_map(|(row, line)| Some((row, line.find(text)?)))
    };
    let can_pick = |text| place(text).and_then(|(row, col)| grid.action_at(row, col));
    assert_eq!(can_pick("Words"), None);
    assert!(can_pick("1").is_some());
}

#[test]
fn links_around_slots_can_be_followed() {
    let mut running = Running::start(
        r#"<p style="text-decoration: line-through">Old <x-link to="/there"><b>Go there</b></x-link></p>
        <script>
            customElements.define('x-link', class extends HTMLElement {
                constructor() {
                    super();
                    const tree = this.attachShadow({ mode: 'open' });
                    tree.innerHTML = `<style>a { text-decoration: underline; display: inline-block }</style><a><slot></slot></a>`;
                    tree.querySelector('a').href = this.getAttribute('to');
                }
            });
        </script>"#,
    );
    // The line through the text around it does not go on in a box of its own.
    let shown = running.view().painting.grid.to_ansi();
    let (old, link) = shown.split_once("Old").unwrap();
    assert_eq!(
        (old.contains(";9;"), link.contains(";9;")),
        (true, false),
        "{shown:?}"
    );
    running.click("Go there");
    let Some(FromPage::Open(open)) = running.said.last() else {
        panic!("nothing was opened");
    };
    assert_eq!(open.url, "https://a.test/there");
}
