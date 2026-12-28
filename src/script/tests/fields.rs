//! Components that work as fields of forms.

use super::*;
use crate::wire::Open;

/// Defines a field whose value is its attribute `value`. It logs what it is told, if it has a name.
const FIELD: &str = "<script>
    const tell = (el, ...what) => { if (el.id) console.log(el.id, ...what.map((it) => it?.id ?? it)); };
    class Field extends HTMLElement {
        static formAssociated = true;
        static observedAttributes = ['value'];
        constructor() { super(); this.inside = this.attachInternals(); }
        attributeChangedCallback(name, old, value) { this.inside.setFormValue(value); }
        connectedCallback() { tell(this, 'connected'); }
        disconnectedCallback() { tell(this, 'gone'); }
        formAssociatedCallback(form) { tell(this, 'form', form); }
        formDisabledCallback(isDisabled) { tell(this, 'disabled', isDisabled); }
        formResetCallback() { tell(this, 'reset'); }
    }
    const find = (id) => document.getElementById(id), entries = (...args) => new URLSearchParams(new FormData(...args)).toString();
    const refused = (work) => { try { work(); return 'fine'; } catch (error) { return error.name; } };
</script>";
const DEFINE: &str = "customElements.define('x-f', Field);";

fn with_field(html: &str, script: &str) -> Running {
    Running::start(&format!("{FIELD}{html}<script>{script}</script>"))
}

/// What a script has logged about them.
fn told(html: &str, script: &str) -> Vec<String> {
    let page = with_field(html, script);
    let log = page.log.iter();
    log.map(|line| line.strip_prefix("log: ").unwrap_or(line).to_owned())
        .collect()
}

/// The addresses and contents that the page has asked for.
fn sent(page: &Running) -> Vec<(String, String)> {
    let sent = page.said.iter().filter_map(|said| match said {
        FromPage::Open(Open { url, form, .. }) => {
            let content = form
                .as_ref()
                .map(|(_, content)| String::from_utf8_lossy(content).into_owned());
            Some((url.clone(), content.unwrap_or_default()))
        }
        _ => None,
    });
    sent.collect()
}

/// Whether the user can pick something.
fn can_pick(page: &Running, text: &str) -> bool {
    let grid = &page.view().painting.grid;
    let all = grid.to_text();
    let mut lines = all.lines().enumerate();
    let (row, line) = lines.find(|(_, line)| line.contains(text)).unwrap();
    let col = line[..line.find(text).unwrap()].chars().count();
    grid.action_at(row, col).is_some()
}

/// What the page has told the user.
fn notes(page: &Running) -> Vec<&str> {
    let notes = page.said.iter().filter_map(|said| match said {
        FromPage::Say(text) => Some(&**text),
        _ => None,
    });
    notes.collect()
}

#[test]
fn components_belong_to_forms() {
    let html = "<form id=f><input name=a value=1><x-f name=b value=2></x-f><fieldset id=g><x-f name=c value=3></x-f><x-o name=d></x-o></fieldset><input type=image></form>
        <x-f name=e value=5 form=f></x-f><x-f name=g value=6></x-f>";
    let script = format!("customElements.define('x-o', class extends HTMLElement {{}});
        console.log(f.elements.length, entries(f)); {DEFINE}
        const b = document.querySelector('x-f');
        console.log([...f.elements].map((el) => el.getAttribute('name')).join(' '), f.elements.b === b, f.b === b, find('g').elements.length);
        console.log(b.inside.form === f, b.form, document.querySelector('[name=g]').inside.form, entries(f));");
    let expected = [
        "2 a=1",
        "a b  c e true true 1",
        "true undefined null a=1&b=2&c=3&e=5",
    ];
    assert_eq!(told(html, &script), expected);
}

#[test]
fn components_say_what_a_form_sends() {
    let html = "<form id=f><x-f name=b></x-f><x-f></x-f><datalist><x-f name=c value=7></x-f></datalist></form>";
    let script = format!("{DEFINE} const [b, plain] = document.querySelectorAll('x-f');
        const several = new FormData(); several.append('one', 1); several.append('two', new File(['text'], 'a.txt'));
        for (const value of [null, '', 'x', 5, several, new Blob(['1']), undefined]) {{
            b.inside.setFormValue(value); plain.inside.setFormValue(value);
            several.append('three', 3);
            console.log([...new FormData(f)].map(([name, value]) => name + '=' + (value.name ?? value)).join(' '));
        }}");
    let expected = [
        "",
        "b=",
        "b=x",
        "b=5",
        "one=1 two=a.txt three=3 three=3 three=3 three=3 one=1 two=a.txt three=3 three=3 three=3 three=3",
        "b=blob",
        "",
    ];
    assert_eq!(told(html, &script), expected);
}

#[test]
fn components_hear_about_their_form() {
    let html = "<form id=f><fieldset id=g><x-f id=a></x-f><x-f id=b disabled></x-f></fieldset></form><form id=h></form><x-f id=c form=h></x-f><x-f id=d></x-f>";
    for (script, expected) in [
        (
            "",
            &[
                "a connected",
                "a form f",
                "b connected",
                "b form f",
                "b disabled true",
                "c connected",
                "c form h",
                "d connected",
            ][..],
        ),
        ("g.disabled = true", &["a disabled true"]),
        (
            "g.disabled = true; g.disabled = true; g.disabled = false",
            &["a disabled true", "a disabled false"],
        ),
        (
            "find('b').removeAttribute('disabled'); find('b').disabled = true",
            &["b disabled false"],
        ),
        ("f.reset(); h.reset()", &["a reset", "b reset", "c reset"]),
        ("f.onreset = () => false; f.reset()", &[]),
        (
            "h.append(find('a'))",
            &["a gone", "a form null", "a form h", "a connected"],
        ),
        (
            // They still belong together somewhere else.
            "f.remove()",
            &["a gone", "b gone"],
        ),
        (
            "find('c').setAttribute('form', 'f'); find('c').removeAttribute('form')",
            &["c form f", "c form null"],
        ),
        ("h.id = 'other'; h.id = 'x'", &["c form null"]),
        (
            "find('d').setAttribute('form', 'f'); find('d').setAttribute('form', 'none')",
            &["d form f", "d form null"],
        ),
        (
            "const el = new Field(); el.id = 'new'; f.append(el)",
            &["new form f", "new connected"],
        ),
        (
            "const el = find('b').cloneNode(); el.id = 'new'; document.body.append(el)",
            &["b disabled true", "new connected"],
        ),
        (
            "g.disabled = true; g.insertAdjacentHTML('beforeend', '<legend><x-f id=l></x-f></legend><x-f id=m></x-f>')",
            &[
                "a disabled true",
                "l connected",
                "l form f",
                "m connected",
                "m form f",
                "m disabled true",
            ],
        ),
        (
            "const made = document.createElement('form'); made.id = 'made'; made.innerHTML = '<x-f id=u></x-f>'; customElements.upgrade(made)",
            &["u form made"],
        ),
    ] {
        let rest = if script.is_empty() {
            ""
        } else {
            "console.log('---');"
        };
        let all = told(
            html,
            &format!("const g = find('g'), h = find('h'); {DEFINE} {rest} {script}"),
        );
        let start = all
            .iter()
            .position(|line| line == "---")
            .map_or(0, |start| start + 1);
        assert_eq!(all[start..], *expected, "{script}");
    }
}

#[test]
fn components_say_what_is_wrong_with_them() {
    let html = "<form id=f><fieldset id=g><label for=a>Your name</label><x-f id=a name=a tabindex=0 required></x-f></fieldset><button>Send</button></form>";
    let script = format!("const a = find('a'); console.log(a.matches(':enabled')); {DEFINE} const {{ inside }} = a, g = find('g'); 
        a.addEventListener('invalid', (event) => console.log('invalid', event.cancelable, event.bubbles)); f.onsubmit = () => {{ console.log('submit'); return false; }};
        const say = () => console.log(inside.willValidate, inside.validity.valid, inside.validity.valueMissing, JSON.stringify(inside.validationMessage), ['valid', 'invalid', 'user-invalid', 'enabled', 'disabled', 'read-write'].filter((state) => a.matches(':' + state)).join(' '), f.matches(':invalid'), g.matches(':invalid'));
        say(); inside.setValidity({{ valueMissing: true, badInput: false }}, 'Please say it', a); say();
        console.log(inside.checkValidity(), f.checkValidity(), document.activeElement === a);
        a.setAttribute('readonly', ''); say(); a.removeAttribute('readonly'); g.disabled = true; say(); console.log(inside.checkValidity()); g.disabled = false;
        console.log(refused(() => inside.setValidity({{ customError: true }})), refused(() => inside.setValidity({{ customError: true }}, '')), refused(() => inside.setValidity({{ customError: true }}, 'x', document.body)));
        console.log(inside.reportValidity(), document.activeElement === a); a.blur();");
    let mut page = with_field(html, &script);
    let expected = [
        "false",
        r#"true true false "" valid enabled false false"#,
        r#"true false true "Please say it" invalid enabled true true"#,
        "invalid true false",
        "invalid true false",
        "false false false",
        r#"false false true "Please say it" enabled false false"#,
        r#"false false true "Please say it" disabled false false"#,
        "true",
        "TypeError TypeError NotFoundError",
        "invalid true false",
        "false true",
    ];
    let logged = |page: &Running| {
        let log = page.log.iter();
        let log = log.map(|line| line.trim_start_matches("log: ").to_owned());
        log.filter(|line| !line.starts_with("a "))
            .collect::<Vec<_>>()
    };
    assert_eq!(logged(&page), expected);
    assert_eq!(notes(&page), ["Your name: Please say it"]);
    // Nothing is sent until it is right.
    page.log.clear();
    page.said.clear();
    page.click("Send");
    assert_eq!(logged(&page), ["invalid true false"]);
    assert_eq!(notes(&page), ["Your name: Please say it"]);
}

#[test]
fn only_components_have_an_inside() {
    let html = "<div id=d></div><x-n id=n></x-n>";
    let script = "const inside = (el) => refused(() => el.attachInternals());
        class None extends HTMLElement { static disabledFeatures = ['internals', 'shadow']; }
        customElements.define('x-n', class extends HTMLElement {});
        customElements.define('x-u', None);
        const n = find('n'), own = n.attachInternals();
        console.log(inside(find('d')), inside(document.createElement('x-other')), inside(n), inside(new None()), refused(() => new None().attachShadow({ mode: 'open' })), refused(() => new ElementInternals()));
        console.log(['form', 'labels', 'willValidate', 'validity', 'validationMessage'].map((name) => refused(() => own[name])).join(' '));
        console.log([() => own.setFormValue(''), () => own.setValidity({}), () => own.checkValidity(), () => own.reportValidity()].map(refused).join(' '));
        console.log(own.shadowRoot, own.states.size, 'states' in ElementInternals.prototype, 'setFormValue' in ElementInternals.prototype, own.role, own.ariaLabel);
        own.role = 'button'; own.ariaLabel = 'Name'; console.log(own.role, own.ariaLabel, n.getAttribute('role'), n.ariaLabel);
        const root = n.attachShadow({ mode: 'closed' }); console.log(own.shadowRoot === root, n.shadowRoot);";
    let not = "NotSupportedError";
    let expected = [
        format!("{not} {not} {not} {not} {not} TypeError"),
        [not; 5].join(" "),
        [not; 4].join(" "),
        "null 0 true true null null".into(),
        "button Name null null".into(),
        "true null".into(),
    ];
    assert_eq!(told(html, script), expected);
}

#[test]
fn components_have_labels() {
    let html = "<p><label id=one for=a>First</label> <label id=two>Second <x-f id=a></x-f></label></p><p><label id=three>Third <x-o></x-o><x-f id=b></x-f><input></label><label id=four for=b></label></p>
        <label id=five for=c><x-f id=c disabled></x-f></label>";
    let script = format!("customElements.define('x-o', class extends HTMLElement {{ constructor() {{ super(); this.attachShadow({{ mode: 'open' }}).innerHTML = '<input>'; }} }}); {DEFINE}
        const [a, b, c] = ['a', 'b', 'c'].map(find), names = (list) => [...list].map((el) => el.id).join(' ');
        console.log(names(a.inside.labels), names(b.inside.labels), names(c.inside.labels), one.control === a, two.control === a, three.control === b, document.querySelector('input').labels.length);
        for (const el of [a, b, c]) {{ el.tabIndex = 0; el.onclick = () => console.log('click', el.id); el.onfocus = () => console.log('focus', el.id); }} console.log('---')");
    let mut page = with_field(html, &script);
    let start = page.log.iter().position(|line| line == "log: ---").unwrap();
    assert_eq!(
        page.log[start - 1],
        "log: one two three four five true true true 0"
    );
    page.log.clear();
    for text in ["First", "Second", "Third"] {
        page.click(text);
    }
    let expected = [
        "click a", "focus a", "click a", "focus a", "click b", "focus b",
    ];
    assert_eq!(page.log, expected.map(|line| format!("log: {line}")));
}

#[test]
fn components_that_are_off_do_nothing() {
    let html = "<fieldset id=g><x-f tabindex=0>press</x-f></fieldset><p><button id=b>this <b>also</b></button></p><p><button id=o>Off</button></p>
        <p><a disabled href=/there>link</a></p><fieldset disabled><b id=w>words</b></fieldset>";
    let script = format!("{DEFINE} const a = document.querySelector('x-f'), g = find('g'), b = find('b');
        for (const el of [a, b, document]) el.addEventListener('click', (event) => console.log('click', event.target.localName));
        find('o').onclick = (event) => {{ event.stopPropagation(); g.disabled = b.disabled = true; a.click(); a.focus(); console.log(document.activeElement === a, a.tabIndex, a.matches(':disabled')); }};
        find('w').onclick = (event) => {{ event.stopPropagation(); console.log('words'); }};");
    let mut page = with_field(html, &script);
    let both = ["press", "also"].map(|text| page.find(text));
    page.click("press");
    assert_eq!(page.log, ["log: click x-f"; 2]);
    page.log.clear();
    page.click("Off");
    assert_eq!(page.log, ["log: false 0 true"]);
    for id in both {
        page.tell(ToPage::Click(id));
    }
    assert_eq!(page.log, ["log: false 0 true"]);
    let can_pick = |text| can_pick(&page, text);
    assert_eq!(["press", "also", "Off"].map(can_pick), [false, false, true]);
    // Other elements are never off.
    page.log.clear();
    page.click("words");
    page.click("link");
    assert_eq!(page.log, ["log: words", "log: click a"]);
    assert_eq!(
        sent(&page),
        [("https://a.test/there".into(), String::new())]
    );
}

#[test]
fn forms_send_what_components_say() {
    let html = "<form id=f action=/to><input name=a value='ä b'><input name='n&#10;l' value=1><x-f name=b value='1&#10;2'></x-f><input type=hidden name=_charset_>
        <select name=s><optgroup disabled><option selected>off</optgroup></select><select name=e id=e><option>x</select>
        <input type=checkbox name=c checked><input type=checkbox name=d><textarea name=t>x&#10;y</textarea><fieldset disabled><input name=n></fieldset>
        <button name=go value=1>Send</button><button name=no>Other</button><input type=image name=i alt=Picture></form>";
    let base = "a=%C3%A4+b&n%0D%0Al=1&b=1%0D%0A2&_charset_=UTF-8&c=on&t=x%0D%0Ay";
    for (script, text, expected) in [
        ("", "Send", format!("https://a.test/to?{base}&go=1")),
        (
            "",
            "Picture",
            format!("https://a.test/to?{base}&i.x=0&i.y=0"),
        ),
        (
            "f.onformdata = (event) => { event.formData.delete('t'); event.formData.append('more', '€'); f.submit(); }",
            "Send",
            "https://a.test/to?a=%C3%A4+b&n%0D%0Al=1&b=1%0D%0A2&_charset_=UTF-8&c=on&go=1&more=%E2%82%AC"
                .into(),
        ),
        (
            "f.acceptCharset = 'latin1'",
            "Other",
            "https://a.test/to?a=%E4+b&n%0D%0Al=1&b=1%0D%0A2&_charset_=windows-1252&c=on&t=x%0D%0Ay&no="
                .into(),
        ),
    ] {
        let mut page = with_field(
            html,
            &format!("{DEFINE} find('e').selectedIndex = -1; {script}"),
        );
        page.click(text);
        assert_eq!(sent(&page), [(expected, String::new())], "{script} {text}");
        assert!(page.log.is_empty(), "{:?}", page.log);
    }
}

/// A component with these things in its shadow tree.
fn with_tree(name: &str, html: &str, more: &str) -> String {
    format!(
        "customElements.define('{name}', class extends Field {{ constructor() {{ super(); this.attachShadow({{ mode: 'open', delegatesFocus: true }}).innerHTML = `{html}`; }} {more} }});"
    )
}

#[test]
fn what_is_in_a_component_does_not_belong_to_the_form() {
    let html = "<form id=f action=/to><fieldset id=g><x-t name=a value=own></x-t></fieldset><input type=radio name=r checked><button>Send</button></form><input id=i><input type=radio name=q checked>";
    let tree = "<label id=l for=i>inner</label><input id=i name=a value=inner><label id=m><input type=radio name=q checked>pick</label><form id=f><input name=z></form><input name=y form=f><button id=n>press</button>";
    let script = format!("{} const t = document.querySelector('x-t'), inner = (id) => t.shadowRoot.getElementById(id);
        console.log(entries(f), f.elements.length, inner('i').form, inner('n').form, entries(inner('f')), inner('f').elements.length);
        console.log(inner('l').control === inner('i'), inner('i').labels[0] === inner('l'), i.labels.length, inner('m').control.checked, document.querySelector('[name=q]').checked);
        g.disabled = true; console.log(inner('i').matches(':disabled'), t.matches(':disabled')); g.disabled = false;
        inner('m').onclick = () => setTimeout(() => console.log(document.querySelector('[name=q]').checked, inner('m').control.checked)); f.onsubmit = () => console.log('sent');",
        with_tree("x-t", tree, ""));
    let mut page = with_field(html, &script);
    let expected = [
        "log: a=own&r=on 4 null null z=&y= 2",
        "log: true true 0 true true",
        "log: false true",
    ];
    assert_eq!(page.log, expected);
    // Its own button and the Enter key do not send the form.
    page.log.clear();
    page.click("pick");
    page.click("press");
    let field = page
        .view()
        .painting
        .fields
        .iter()
        .position(|field| field.text == "inner");
    page.type_text(field.unwrap(), "\n");
    // The click on the label is followed by one on its control.
    assert_eq!(page.log, ["log: true true"; 2]);
    assert_eq!(sent(&page), []);
    page.click("Send");
    assert_eq!(
        sent(&page),
        [("https://a.test/to?a=own&r=on".into(), String::new())]
    );
}

#[test]
fn components_pass_the_user_on() {
    let html = "<label id=l for=a>Name</label><x-t id=a name=a></x-t><x-t id=b disabled></x-t><x-p id=c></x-p><button id=o>open</button>";
    let tree = "<b>before</b><i>text</i><x-e></x-e><input name=first disabled><input name=second><input name=third>";
    let script = format!("{} customElements.define('x-e', class extends HTMLElement {{ constructor() {{ super(); this.attachShadow({{ mode: 'open', delegatesFocus: true }}).innerHTML = 'nothing'; }} }});
        customElements.define('x-p', class extends Field {{ focus() {{ console.log('own focus'); }} }});
        const [a, b, c] = ['a', 'b', 'c'].map(find), at = () => console.log('at', document.activeElement.id, a.shadowRoot.activeElement?.name ?? null);
        a.id = 'z'; a.id = 'a';
        a.focus(); at(); a.shadowRoot.querySelector('[name=third]').focus(); at(); a.focus(); at(); document.activeElement.blur(); b.focus(); at(); c.focus(); at();
        c.inside.setValidity({{ customError: true }}, 'wrong'); c.inside.reportValidity(); a.focus(); a.inside.setValidity({{ customError: true }}, 'bad'); a.inside.reportValidity(); at();
        a.shadowRoot.activeElement.blur(); o.onclick = () => at(); a.onclick = () => at(); l.onclick = () => setTimeout(at);",
        with_tree("x-t", tree, ""));
    let mut page = with_field(html, &script);
    page.log
        .retain(|line| line.contains(" at") || line.contains("own") || line.contains("rror"));
    let expected = [
        "at a second",
        "at a third",
        "at a third",
        "at  null",
        "own focus",
        "at  null",
        "own focus",
        "at a second",
    ];
    assert_eq!(page.log, expected.map(|line| format!("log: {line}")));
    for (text, expected) in [
        ("Name", "at a second"),
        ("open", "at o null"),
        ("text", "at a second"),
    ] {
        page.log.clear();
        page.click(text);
        assert_eq!(
            page.log.last().unwrap(),
            &format!("log: {expected}"),
            "{text}"
        );
    }
}

#[test]
fn what_belongs_together_is_in_the_same_tree() {
    let html = "<x-t></x-t><p><label for=i>both</label><input type=checkbox id=i></p><p><label for=only>inner</label></p>
        <p id=p><label for=k>twice</label><input type=checkbox id=k></p><p><label for=p>text</label></p><input type=radio name=q required checked>";
    let tree = "<input type=checkbox id=i disabled><input type=checkbox id=only><input type=checkbox id=k><input id=v list=l><datalist id=l></datalist>
        <button popovertarget=o></button><i id=o popover></i><input type=radio name=q required>";
    let script = format!("{} const {{ shadowRoot }} = document.querySelector('x-t'), first = document.createElement('input');
        first.type = 'checkbox'; first.id = 'k'; first.disabled = true; find('p').prepend(first);
        const control = (id) => document.querySelector(`[for=${{id}}]`).control;
        console.log(control('i') === i, control('only'), control('k') === first, control('p'));
        const own = (id) => shadowRoot.getElementById(id), radio = shadowRoot.querySelector('[type=radio]');
        console.log(own('v').list === own('l'), shadowRoot.querySelector('button').popoverTargetElement === own('o'));
        console.log(radio.matches(':invalid'), radio.validity.valueMissing, document.querySelector('[type=radio]').matches(':valid'));",
        with_tree("x-t", tree, ""));
    let page = with_field(html, &script);
    let expected = ["true null true null", "true true", "true true true"];
    assert_eq!(page.log, expected.map(|line| format!("log: {line}")));
    let can_pick = |text| can_pick(&page, text);
    assert_eq!(
        ["both", "inner", "twice"].map(can_pick),
        [true, false, false]
    );
}

#[test]
fn clicks_in_a_component_count_once() {
    let html = "<label>Name <x-t id=a></x-t></label>";
    let script = format!(
        "{} find('a').onclick = () => console.log('click');",
        with_tree("x-t", "<b style='cursor: pointer'>inside</b>", "")
    );
    let mut page = with_field(html, &script);
    page.click("inside");
    page.log.retain(|line| !line.contains(" a "));
    assert_eq!(page.log, ["log: click"]);
}

#[test]
fn components_show_themselves_what_is_wrong() {
    let html = "<form id=f><x-f id=x label=Size tabindex=0></x-f><input id=i required></form>";
    let script = format!("{DEFINE} const x = find('x'); x.inside.setValidity({{ customError: true }}, 'too small'); f.requestSubmit();
        x.id = ''; console.log([x, i].map((el) => el.matches(':user-invalid')).join(' '));");
    let page = with_field(html, &script);
    assert_eq!(page.log.last().unwrap(), "log: false true");
    assert_eq!(notes(&page), ["Size: too small"]);
}

#[test]
fn only_forms_can_be_read() {
    let html = "<form id=f><input name=a value=1><button id=go name=b value=2></button><button id=no type=button></button><input type=file name=c></form><form id=h></form>";
    let script = "console.log(entries(f, go), '|', entries(f, null));
        console.log(refused(() => new FormData(document.body)), refused(() => new FormData(f, no)), refused(() => new FormData(h, go)));
        f.onformdata = () => console.log(refused(() => new FormData(f))); new FormData(f); f.onformdata = null;
        console.log(refused(() => new FormData(f)), new FormData(f).get('c').size);";
    let expected = [
        "a=1&b=2&c=%5Bobject+File%5D | a=1&c=%5Bobject+File%5D",
        "TypeError TypeError NotFoundError",
        "InvalidStateError",
        "fine 0",
    ];
    assert_eq!(told(html, script), expected);
}

#[test]
fn components_can_send_files() {
    let html = "<form method=post enctype=multipart/form-data action=/to><x-f id=a name=file></x-f><button>Send</button></form>";
    let script = format!(
        "{DEFINE} find('a').inside.setFormValue(new File(['some text'], 'a.txt', {{ type: 'text/plain' }}));"
    );
    let mut page = with_field(html, &script);
    page.click("Send");
    let (url, content) = sent(&page).pop().unwrap();
    assert_eq!(url, "https://a.test/to");
    let expected =
        "name=\"file\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\nsome text\r\n";
    assert!(content.contains(expected), "{content}");
}
