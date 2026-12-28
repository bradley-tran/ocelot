//! Check boxes and the like whose state comes from scripts.

use super::*;

/// The text of a page, with one space for each gap.
fn shown(page: &Running) -> String {
    page.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn boxes_can_be_partly_on() {
    let mut page = Running::start(
        "<input type=checkbox id=a> all <input type=radio id=b> one <button id=c>Go</button><script>
            a.indeterminate = b.indeterminate = true;
            c.onclick = () => { a.checked = true; a.indeterminate = false; };
        </script>",
    );
    assert_eq!(shown(&page), "◪ all ○ one Go");
    page.click("Go");
    assert_eq!(shown(&page), "■ all ○ one Go");
}

#[test]
fn marks_follow_what_scripts_say() {
    let mut page = Running::start(
        "<style>i { display: inline-block; width: 16px; height: 16px; background: #ccc }</style>
        <div id=a role=switch aria-checked=false><i></i> milk</div><script>
            a.onclick = () => { a.ariaChecked = String(a.ariaChecked !== 'true'); };
        </script>",
    );
    assert_eq!(shown(&page), "□ milk");
    page.click("□");
    assert_eq!(shown(&page), "■ milk");
    page.click("milk");
    assert_eq!(shown(&page), "□ milk");
}

#[test]
fn marks_in_labels_switch_the_button_that_is_meant() {
    let mut page = Running::start(
        "<style>i { display: inline-block; width: 32px; height: 16px; background: #ccc }
            button { position: absolute; width: 1px; height: 1px; padding: 0; overflow: hidden; clip: rect(0, 0, 0, 0) }</style>
        <div id=around><button id=a type=button role=switch aria-checked=false></button>
        <label for=a><i></i> milk</label></div><script>
            a.onclick = () => { a.ariaChecked = String(a.ariaChecked !== 'true'); };
            around.onclick = () => console.log('around');
        </script>",
    );
    assert_eq!(shown(&page), "□ milk");
    page.click("□");
    assert_eq!(shown(&page), "■ milk");
    page.click("■");
    assert_eq!(shown(&page), "□ milk");
    assert_eq!(page.log, ["log: around", "log: around"]);
}

#[test]
fn labels_hear_of_clicks_on_their_mark() {
    let mut page = Running::start(
        "<input type=checkbox id=a hidden><label for=a><i style='display: inline-block; width: 16px; height: 16px;
            background: #ccc'></i> milk</label><script>
            document.querySelector('label').onclick = () => console.log('label');
        </script>",
    );
    page.click("□");
    assert_eq!(shown(&page), "■ milk");
    assert_eq!(page.log, ["log: label"]);
}

#[test]
fn components_say_what_they_are() {
    let mut page = Running::start(
        "<style>x-box { display: inline-block; width: 16px; height: 16px; border: 1px solid }</style>
        <x-box id=a></x-box> milk <x-box id=b role=radio></x-box> tea <x-box id=c aria-checked=mixed></x-box> all
        <x-box id=d role=button></x-box> none <script>
            customElements.define('x-box', class extends HTMLElement {
                inside = this.attachInternals();
                connectedCallback() { this.inside.role = 'checkbox'; this.set('false'); this.onclick = () => this.set('true'); }
                set(state) { this.inside.ariaChecked = state; }
            });
        </script>",
    );
    // What is written on the page counts more.
    assert_eq!(shown(&page), "□ milk ○ tea ◪ all none");
    page.click("□");
    assert_eq!(shown(&page), "■ milk ○ tea ◪ all none");
    page.click("○");
    assert_eq!(shown(&page), "■ milk ● tea ◪ all none");
}
