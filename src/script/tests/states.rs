//! Selectors that ask for the state of an element, on pages with scripts.

use super::*;

/// Runs a script that can log which of these selectors match an element.
fn states(html: &str, code: &str) -> Vec<String> {
    let help = "const say = (el, ...names) => console.log(names.filter((name) => el.matches(name)).join(' '));";
    logged(&format!("<body>{html}<script>{help}{code}</script>"))
}

#[test]
fn scripts_see_what_state_fields_are_in() {
    let html = "<form id=f><input id=a type=email placeholder=x required><input type=checkbox id=b><select id=s><option>1<option>2</select><button id=g></button></form>";
    let code = "const all = [':invalid', ':valid', ':placeholder-shown', ':read-only', ':default', ':enabled', ':disabled', ':checked', ':indeterminate'];
        say(a, ...all); a.value = 'x'; say(a, ...all); a.value = 'x@y'; say(a, ...all); say(f, ...all);
        a.setCustomValidity('no'); say(a, ...all); say(f, ...all); console.log(a.validationMessage, a.validity.customError, f.checkValidity());
        a.setCustomValidity(''); say(f, ...all); a.readOnly = true; say(a, ...all); a.disabled = true; say(a, ...all);
        b.indeterminate = true; say(b, ...all); b.click(); say(b, ...all); console.log(b.indeterminate);
        s.value = '2'; console.log(document.querySelector('option:checked').text, s.options[0].matches(':checked')); say(g, ...all);
        const own = document.createElement('div'); own.innerHTML = '<input required>'; say(own.firstChild, ...all);
        console.log(document.querySelectorAll('form :valid').length, a.closest(':valid'), b.closest('form:valid').id);";
    let expected = [
        ":invalid :placeholder-shown :enabled",
        ":invalid :enabled",
        ":valid :enabled",
        ":valid :read-only",
        ":invalid :enabled",
        ":invalid :read-only",
        "no true false",
        ":valid :read-only",
        ":read-only :enabled",
        ":read-only :disabled",
        ":valid :read-only :enabled :indeterminate",
        ":valid :read-only :enabled :checked",
        "false",
        "2 false",
        ":valid :read-only :default :enabled",
        ":invalid :enabled",
        "3 <form> f",
    ];
    assert_eq!(states(html, code), expected);
}

/// Looking at the whole page takes too long to do it after every change, so this has to know which ones can
/// make a difference. In a debug build, the page also stops if it has missed one.
#[test]
fn every_change_that_makes_a_difference_counts() {
    let code = r#"const add = (name, to = r) => to.append(document.createElement(name)), set = (name, value) => (el) => el.setAttribute(name, value);
        const cases = [
            ['<input type=checkbox>', set('checked', ''), ':default', 0, 1],
            ['<input type=checkbox required>', (box) => { box.checked = true; }, ':valid', 0, 1],
            ['<p></p>', set('contenteditable', ''), ':read-write', 0, 1],
            ['<p contenteditable></p>', (p) => p.removeAttribute('contenteditable'), ':read-write', 1, 0],
            ['<button></button>', set('disabled', ''), ':disabled', 0, 1],
            ['<fieldset><input></fieldset>', set('disabled', ''), ':enabled', 2, 0],
            ['<fieldset><input></fieldset>', set('disabled', ''), 'input:disabled', 0, 1],
            ['<form id=f></form><input required>', (f, input) => input.setAttribute('form', 'f'), 'form:valid', 1, 0],
            ['<form></form><input form=f required>', (f) => { f.id = 'f'; }, 'form:valid', 1, 0],
            ['<input type=number value=5 min=1>', set('max', 4), ':in-range', 1, 0],
            ['<input type=number value=5 max=9>', set('min', 6), ':out-of-range', 0, 1],
            ['<input type=number value=1.5 min=0>', set('step', 'any'), ':valid', 0, 1],
            ['<select required><option value="" selected>x</select>', set('multiple', ''), 'select:valid', 0, 1],
            ['<select required><option value="" selected>x</select>', set('size', 3), 'select:valid', 0, 1],
            ['<select><option>1<option>2</select>', (menu) => menu.lastChild.setAttribute('selected', ''), ':default', 0, 1],
            ['<input type=radio name=a><input type=radio name=b checked>', (a, b) => b.setAttribute('name', 'a'), ':indeterminate', 1, 0],
            ['<input value=x>', set('pattern', 'y'), ':invalid', 0, 1],
            ['<input value=x>', set('type', 'email'), ':invalid', 0, 1],
            ['<input>', set('placeholder', 'x'), ':placeholder-shown', 0, 1],
            ['<input>', set('readonly', ''), ':read-only', 0, 1],
            ['<input>', set('required', ''), ':invalid', 0, 1],
            ['<input required>', set('value', 'x'), ':valid', 0, 1],
            ['<form><input value=x required></form>', (f) => { f.firstChild.value = ''; count(':invalid'); f.reset(); }, ':valid', 2, 2],
            ['', () => add('button'), ':enabled', 0, 1],
            ['', () => add('fieldset'), ':valid', 0, 1],
            ['', () => add('form'), ':valid', 0, 1],
            ['', () => add('input'), ':valid', 0, 1],
            ['', () => add('progress'), ':indeterminate', 0, 1],
            ['', () => add('select'), ':enabled', 0, 1],
            ['', () => add('textarea'), ':read-write', 0, 1],
            ['', () => add('b'), ':read-only', 0, 1],
            ['<select></select>', (menu) => add('optgroup', menu), ':enabled', 1, 2],
            ['<select></select>', (menu) => add('option', menu), ':checked', 0, 1],
            ['<select required><option></option></select>', (menu) => { menu.firstChild.textContent = 'x'; }, 'select:valid', 0, 1],
            ['<textarea required></textarea>', (field) => { field.textContent = 'x'; }, ':valid', 0, 1],
            ['<textarea required></textarea>', (field) => field.append('x'), ':valid', 0, 1],
            ['<textarea required>x</textarea>', (field) => { field.firstChild.data = ''; }, ':valid', 1, 0],
            ['<textarea readonly placeholder=x></textarea>', (field) => field.append('x'), ':placeholder-shown', 1, 0],
            ['<p contenteditable></p>', (p) => add('b', p), ':read-write', 1, 2],
            ['<p contenteditable><b></b></p><i></i>', (p, i) => i.append(p.firstChild), ':read-write', 2, 1],
            ['<form><input required></form>', (f) => f.firstChild.remove(), 'form:valid', 0, 1],
            ['<form></form>', (f) => { f.innerHTML = '<input required>'; }, 'form:invalid', 0, 1],
        ];
        const count = (selector) => r.querySelectorAll(selector).length;
        for (const [html, change, selector, ...expected] of cases) {
            r.innerHTML = html;
            const before = count(selector);
            change(r.firstChild, r.lastChild);
            const after = count(selector);
            if (`${[before, after]}` !== `${expected}`) console.log(html, selector, before, after);
        }
        const own = document.createElement('div'); own.innerHTML = '<form><input required></form>';
        console.log('done', !!own.querySelector('input').closest('form:invalid'));"#;
    assert_eq!(states("<div id=r></div>", code), ["done true"]);
}

#[test]
fn scripts_can_ask_what_is_wrong() {
    let html = "<input id=e type=radio name=g required><input id=h type=radio name=g><input id=i type=radio name='' required><input type=radio name='' checked>
        <form><input type=radio name=g checked></form><input id=k type=number pattern=x value=1><input id=l pattern=a value=b disabled><input id=m type=email multiple pattern=.@y value=x@y,z@y>
        <input id=a type=number min=2 max=5 step=0.5><input id=b pattern='(a)\\1' title=Twice><input id=c required disabled><input id=d type=email multiple value='a@b, c'>";
    let code = "const wrong = (el) => { const found = []; for (const name in el.validity) if (el.validity[name]) found.push(name); console.log(found.join(), el.validationMessage); };
        for (const value of ['', 'x', '1', '6', '2.25', '2.5']) { a.value = value; wrong(a); }
        a.step = ''; wrong(a); b.value = 'aa'; wrong(b); b.value = 'ab'; wrong(b); wrong(c); wrong(d);
        c.setCustomValidity('own'); wrong(c); console.log(c.willValidate, c.checkValidity());
        wrong(e); h.checked = true; [e, i, k, l, m].forEach(wrong);";
    let expected = [
        "valid ",
        "badInput Please enter a number",
        "rangeUnderflow This has to be at least 2",
        "rangeOverflow This can be at most 5",
        "stepMismatch This has to go in steps of 0.5",
        "valid ",
        "stepMismatch Please enter a whole number",
        "valid ",
        "patternMismatch Twice",
        "valid ",
        "typeMismatch Please enter an email address",
        "customError own",
        "false true",
        "valueMissing Please choose this",
        "valid ",
        "valueMissing Please choose this",
        "valid ",
        "valid ",
        "valid ",
    ];
    assert_eq!(states(html, code), expected);
}

#[test]
fn styles_follow_the_focus() {
    let html = "<style>p:focus-within { color: rgb(1, 2, 3) } i { display: none } :focus + i, div:focus-within > i, :focus-visible ~ b { display: block; color: red }</style>
        <div id=d><input id=a><i id=i></i><button id=b></button><i id=j></i></div><p id=p tabindex=0></p>";
    let code = "const all = [':focus', ':focus-within', ':focus-visible'], shown = () => console.log([i, j].map((el) => getComputedStyle(el).display).join());
        shown(); a.focus(); say(a, ...all); say(d, ...all); shown(); b.focus(); say(a, ...all); say(b, ...all); shown();
        p.focus(); say(d, ...all); shown(); console.log(document.querySelector(':focus').id); p.blur(); say(p, ...all);
        a.focus(); p.append(d); console.log(getComputedStyle(p).color); say(p, ...all); say(document.body, ...all); const old = a; a.remove(); say(p, ...all); say(old, ...all);";
    let expected = [
        "none,none",
        ":focus :focus-within :focus-visible",
        ":focus-within",
        "block,block",
        "",
        ":focus :focus-within :focus-visible",
        "block,block",
        "",
        "none,none",
        "p",
        "",
        "rgb(1, 2, 3)",
        ":focus-within",
        ":focus-within",
        "",
        "",
    ];
    assert_eq!(states(html, code), expected);
}

#[test]
fn clicks_only_show_the_focus_where_the_user_types() {
    let html = "<style>i { display: none } :focus-visible ~ i { display: inline }</style><button>Press</button><i>seen</i>
        <script>document.querySelector('button').onclick = (e) => console.log(e.target.matches(':focus'), e.target.matches(':focus-visible'));</script>";
    let mut page = Running::start(html);
    page.click("Press");
    assert_eq!(page.log, ["log: true false"]);
    assert!(!page.text().contains("seen"));

    let html = "<input id=a type=submit value=Press><p id=b contenteditable>Write</p><button id=c>Next</button><script>
        const say = (e) => console.log(document.activeElement.id, document.activeElement.matches(':focus-visible'));
        a.onclick = say; b.onclick = say; c.onclick = () => { say(); a.focus(); say(); a.blur(); a.focus(); say(); };</script>";
    let mut page = Running::start(html);
    for text in ["Press", "Write", "Next"] {
        page.click(text);
    }
    // A script that moves the focus on goes by how it got there.
    assert_eq!(
        page.log,
        [
            "log: a false",
            "log: b true",
            "log: c false",
            "log: a false",
            "log: a true"
        ]
    );
}

#[test]
fn what_is_in_components_is_not_written_in() {
    let html = "<div contenteditable><p id=p><b></b></p></div>";
    let code = "p.attachShadow({ mode: 'open' }).innerHTML = '<i></i><input>';
        say(p, ':read-write'); say(p.firstChild, ':read-write'); say(p.shadowRoot.firstChild, ':read-write'); say(p.shadowRoot.lastChild, ':read-write');";
    let expected = [":read-write", ":read-write", "", ":read-write"];
    assert_eq!(states(html, code), expected);
}

#[test]
fn what_is_open_has_a_state() {
    let html = "<style>[popover]:popover-open { display: flex } dialog:modal { color: rgb(1, 2, 3) }</style>
        <div popover id=p>menu</div><dialog id=d>text</dialog>";
    let code = "const all = [':popover-open', ':modal', ':open'], look = (el) => { const { display, color } = getComputedStyle(el); console.log(display, color); };
        look(p); p.showPopover(); say(p, ...all); look(p); p.hidePopover(); say(p, ...all); look(p);
        d.show(); say(d, ...all); look(d); d.close(); say(d, ...all); d.showModal(); say(d, ...all); look(d);
        say(d.cloneNode(true), ...all); d.close(); say(d, ...all); look(d); console.log(p.getAttributeNames().join());";
    let expected = [
        "none rgb(0, 0, 0)",
        ":popover-open",
        "flex rgb(0, 0, 0)",
        "",
        "none rgb(0, 0, 0)",
        ":open",
        "block rgb(0, 0, 0)",
        "",
        ":modal :open",
        "block rgb(1, 2, 3)",
        ":open",
        "",
        "none rgb(0, 0, 0)",
        "popover,id",
    ];
    assert_eq!(states(html, code), expected);
}

#[test]
fn components_have_states_of_their_own() {
    let html = "<style>x-a:state(on) { color: rgb(1, 2, 3) } x-a:state(on) + p { color: rgb(4, 5, 6) }</style><x-a id=x></x-a><p id=p></p>";
    let code = "let own; customElements.define('x-a', class extends HTMLElement { constructor() { super(); own = this.attachInternals();
            this.attachShadow({ mode: 'open' }).innerHTML = '<style>:host(:state(on)) b { color: rgb(7, 8, 9) }</style><b></b>'; } });
        const look = () => console.log(x.matches(':state(on)'), [x, p, x.shadowRoot.querySelector('b')].map((el) => getComputedStyle(el).color).join('|'), own.states.size);
        look(); own.states.add('on'); own.states.add('on'); look(); own.states.add('off'); console.log(own.states.delete('on'), own.states.delete('on')); look();
        own.states.add('on'); own.states.clear(); look(); console.log(own.states.has('on'), own.states instanceof Set);";
    let black = "rgb(0, 0, 0)|rgb(0, 0, 0)|rgb(0, 0, 0)";
    let expected = [
        format!("false {black} 0"),
        "true rgb(1, 2, 3)|rgb(4, 5, 6)|rgb(7, 8, 9) 1".to_owned(),
        "true false".to_owned(),
        format!("false {black} 1"),
        format!("false {black} 0"),
        "false true".to_owned(),
    ];
    assert_eq!(states(html, code), expected);
}

#[test]
fn addresses_that_scripts_change_name_a_part() {
    let html = "<p id=one>1</p><p id=two>2</p><a name=three>3</a>";
    let code = "const where = () => console.log(document.querySelector(':target')?.textContent ?? 'none');
        where(); location.hash = 'one'; where(); location.hash = '#two'; where(); history.pushState(null, '', '#one'); where();
        location.hash = 'three'; where(); location.hash = ''; where();
        location.hash = 'two'; const old = two; old.remove(); where(); document.body.append(old); where();";
    let expected = ["none", "1", "2", "2", "3", "none", "none", "2"];
    assert_eq!(states(html, code), expected);

    let html = format!(
        "{html}<script>location.hash = 'one'; onpopstate = () => console.log(document.querySelector(':target')?.textContent);</script>"
    );
    let mut page = Running::start(&html);
    page.log.clear();
    page.tell(ToPage::Visit {
        entry: 0,
        url: URL.into(),
    });
    page.catch_up();
    page.tell(ToPage::Visit {
        entry: 1,
        url: format!("{URL}#one"),
    });
    page.catch_up();
    assert_eq!(page.log, ["log: undefined", "log: 1"]);
}

#[test]
fn languages_can_change() {
    let html = "<div id=d><p id=p>x</p><b id=b></b></div><i id=i></i><style>:lang(vi) { color: rgb(1, 2, 3) } p:lang(en, fr) { color: rgb(4, 5, 6) }
        p.x:lang(de) + b { color: rgb(7, 8, 9) } div:lang(de) + i { color: rgb(7, 8, 9) } p:lang(\"\", 'x y') { top: 0 }</style>";
    let code = "const look = (el = p) => console.log(getComputedStyle(el).color); look(); d.lang = 'vi'; look(); p.lang = 'fr-CA'; look();
        p.className = 'x'; look(); p.removeAttribute('lang'); look(); d.lang = ''; look();
        d.lang = 'de'; look(b); look(i); p.className = ''; look(b); d.lang = ''; look(i);
        const rule = document.styleSheets[0].cssRules; console.log(rule[0].selectorText, rule[1].selectorText, rule[4].selectorText);";
    let expected = [
        "rgb(0, 0, 0)",
        "rgb(1, 2, 3)",
        "rgb(4, 5, 6)",
        "rgb(4, 5, 6)",
        "rgb(1, 2, 3)",
        "rgb(0, 0, 0)",
        "rgb(7, 8, 9)",
        "rgb(7, 8, 9)",
        "rgb(0, 0, 0)",
        "rgb(0, 0, 0)",
        r#":lang(vi) p:lang(en, fr) p:lang("", x\ y)"#,
    ];
    assert_eq!(states(html, code), expected);
}

#[test]
fn pages_show_what_is_wrong_after_the_user_has_been_there() {
    let html = "<style>b, i, u { display: none } :user-invalid ~ b { display: inline } input:not(:placeholder-shown) ~ i { display: inline } :focus ~ u { display: inline }</style>
        <form><input placeholder=Name required minlength=3><b>too short</b><i>your name</i><u>here</u> <button>Send</button></form>
        <script>document.forms[0].onsubmit = (e) => { e.preventDefault(); console.log('sent'); }</script>";
    let words = |page: &Running| {
        let text = page.text();
        let words = ["too short", "your name", "here"].into_iter();
        words
            .filter(|word| text.contains(word))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut page = Running::start(html);
    assert_eq!(words(&page), "");
    let field = page.view().painting.fields[0].id;
    page.type_text(0, "a");
    assert_eq!(words(&page), "your name,here");
    page.tell(ToPage::Leave(field));
    page.settle();
    assert_eq!(words(&page), "too short,your name");
    page.type_text(0, "bc");
    assert_eq!(words(&page), "your name,here");

    let mut page = Running::start(html);
    page.click("Send");
    assert_eq!((&*words(&page), page.log.len()), ("too short,here", 0));
}

#[test]
fn only_the_user_is_held_to_some_limits() {
    let html = "<form><input name=a><button id=b>Change</button><button type=reset>Reset</button></form><script>
        const [a] = document.forms[0], steps = [() => a.setAttribute('minlength', 3), () => a.setAttribute('minlength', 1), () => a.setAttribute('maxlength', 1), () => { a.value = 'four'; }];
        const say = () => console.log([':invalid', ':user-invalid', ':user-valid'].filter((state) => a.matches(state)).join(' '));
        a.oninput = say; b.onclick = (e) => { e.preventDefault(); steps.shift()(); say(); };
        document.forms[0].onreset = () => setTimeout(() => { a.setAttribute('value', 'more'); say(); });</script>";
    let mut page = Running::start(html);
    page.type_text(0, "ab");
    let field = page.view().painting.fields[0].id;
    page.tell(ToPage::Leave(field));
    page.settle();
    for _ in 0..4 {
        page.click("Change");
    }
    page.type_text(0, "x");
    page.click("Reset");
    page.catch_up();
    let wrong = "log: :invalid :user-invalid";
    let right = "log: :user-valid";
    let expected = ["log: ", "log: ", wrong, right, wrong, right, wrong, "log: "];
    assert_eq!(page.log, expected);
}

#[test]
fn what_the_user_has_chosen_is_checked_at_once() {
    let html = "<input type=checkbox id=a required checked><label for=a>Box</label>
        <select id=b required><option value=''>Choose<option>One</select><input type=file id=c required><button id=d>Empty</button><script>
        const say = () => console.log([a, b, c].map((el) => el.matches(':user-valid') ? 'right' : el.matches(':user-invalid') ? 'wrong' : 'new').join());
        say(); a.oninput = say; b.oninput = say; c.oninput = say; d.onclick = () => { c.value = ''; say(); };</script>";
    let mut page = Running::start(html);
    page.click("Box");
    let mut fields = page.view().painting.fields.iter();
    let menu = fields.find(|field| !field.choices.is_empty()).unwrap();
    let (select, option) = (menu.id, menu.choices[1].id);
    page.tell(ToPage::Choose { select, option });
    page.settle();
    let field = page.find("No file chosen");
    page.click("No file chosen");
    page.tell(ToPage::Attach {
        field,
        files: vec![upload("a.txt", b"x")],
    });
    page.settle();
    page.click("Empty");
    let expected = [
        "log: new,new,new",
        "log: wrong,new,new",
        "log: wrong,right,new",
        "log: wrong,right,right",
        "log: wrong,right,wrong",
    ];
    assert_eq!(page.log, expected);
}

#[test]
fn pages_can_say_themselves_what_is_wrong() {
    let html = "<form id=f action=/to><label>One <input name=a required></label><label>Two <input name=b required></label><button>Send</button></form>";
    for (who, notes) in [
        ("none", vec!["One: Please fill in this field"]),
        ("a", vec!["Two: Please fill in this field"]),
        ("a b", vec![]),
    ] {
        let script = format!("f.addEventListener('invalid', (event) => {{ console.log(event.target.name); if ('{who}'.split(' ').includes(event.target.name)) event.preventDefault(); }}, true);
            f.onsubmit = () => console.log('submit'); console.log(f.checkValidity(), f.elements.a.checkValidity());");
        let mut page = Running::start(&format!("{html}<script>{script}</script>"));
        page.click("Send");
        assert_eq!(
            page.log,
            [
                "log: a",
                "log: b",
                "log: a",
                "log: false false",
                "log: a",
                "log: b"
            ],
            "{who}"
        );
        let said = page.said.iter().filter_map(|said| match said {
            FromPage::Say(text) => Some(&**text),
            FromPage::Open(_) => Some("sent"),
            _ => None,
        });
        assert_eq!(said.collect::<Vec<_>>(), notes, "{who}");
    }
}
