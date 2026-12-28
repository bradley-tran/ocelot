//! Rules that only count for elements in some state, on pages without scripts.

use blitz_dom::NodeId;

use super::*;
use crate::forms::Control;
use crate::wire::Upload;

/// The names of the elements that a selector matches. The HTML is a list of names, each with an element.
fn matching(selector: &str, elements: &[(&str, &str)]) -> String {
    let elements = elements.iter();
    let elements: String = elements
        .map(|(name, element)| format!("{element}<u>{name}</u> "))
        .collect();
    let style = format!(
        "<style>* {{ display: none }} html, body {{ display: block }} {selector} + u {{ display: inline }}</style>"
    );
    lines(&(style + &elements), 200).concat().replace(' ', "")
}

#[test]
fn fields_know_whether_they_are_empty() {
    let fields = [
        ("a", "<input placeholder=x>"),
        ("b", "<input placeholder=x value=y>"),
        ("c", "<input placeholder=' ' type=email>"),
        ("d", "<input placeholder=''>"),
        ("e", "<input>"),
        ("f", "<textarea placeholder=x></textarea>"),
        ("g", "<textarea placeholder=x>y</textarea>"),
        ("h", "<input placeholder=x type=checkbox>"),
        ("i", "<input placeholder=x type=DATE>"),
        ("j", "<input placeholder=x type=nonsense>"),
        ("k", "<p placeholder=x></p>"),
    ];
    assert_eq!(matching(":placeholder-shown", &fields), "acfj");
    assert_eq!(matching("input:not(:placeholder-shown)", &fields), "bdehi");
}

#[test]
fn some_elements_can_be_written_in() {
    let elements = [
        ("a", "<input>"),
        ("b", "<input readonly>"),
        ("c", "<input disabled>"),
        ("d", "<input type=checkbox>"),
        ("e", "<textarea></textarea>"),
        ("f", "<textarea readonly></textarea>"),
        ("g", "<select></select>"),
        ("h", "<p></p>"),
        ("i", "<p contenteditable></p>"),
        ("j", "<p contenteditable=false></p>"),
        ("k", "<input type=time>"),
    ];
    assert_eq!(matching(":read-write", &elements), "aeik");
    assert_eq!(matching(":read-only", &elements), "bcdfghj");
    let html = "<style>i, input, textarea { display: none } :read-write > i { display: inline }</style>
        <div contenteditable><p><i>1</i></p><p contenteditable=false><i>2</i><b contenteditable><i>3</i></b></p></div><i>4</i>";
    assert_eq!(lines(html, 80).concat(), "13");
}

#[test]
fn groups_and_options_can_be_disabled() {
    let elements = [
        ("a", "<fieldset disabled><legend></legend></fieldset>"),
        ("b", "<fieldset></fieldset>"),
        ("c", "<button disabled></button>"),
        ("d", "<button></button>"),
        ("e", "<p disabled></p>"),
    ];
    assert_eq!(matching(":disabled", &elements), "ac");
    assert_eq!(matching(":enabled", &elements), "bd");
    let html = "<style>fieldset { border: 0 } u, input { display: none } :disabled + u { display: inline }</style><fieldset disabled>
        <legend><input><u>1</u></legend><input><u>2</u><div><fieldset><input><u>3</u></fieldset></div></fieldset><input><u>4</u>";
    let shown = lines(html, 80).concat();
    assert_eq!(shown.replace(' ', ""), "23");
    let menus = [
        ("a", "<select><option disabled>1</select>"),
        ("b", "<select><option>1<option selected>2</select>"),
        (
            "c",
            "<select><optgroup disabled><option>1</optgroup></select>",
        ),
    ];
    assert_eq!(matching("select:has(option:disabled)", &menus), "ac");
    assert_eq!(matching("select:has(option:enabled)", &menus), "b");
    assert_eq!(matching("select:has(optgroup:disabled)", &menus), "c");
    assert_eq!(matching("select:has(:default)", &menus), "b");
}

#[test]
fn buttons_and_boxes_know_how_they_started() {
    let html = "<style>u, input, button, form { display: inline } u { display: none } SELECTOR + u { display: inline }</style>
        <form><input type=button><u>1</u><input type=submit><u>2</u><button></button><u>3</u></form>
        <form><button type=reset></button><u>4</u><button form=f></button><u>5</u></form><form id=f><button></button><u>6</u></form>
        <button></button><u>7</u><input type=checkbox checked><u>8</u><input type=radio><u>9</u>";
    let shown = |selector: &str| lines(&html.replace("SELECTOR", selector), 80).concat();
    let digits = |text: String| {
        text.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
    };
    assert_eq!(digits(shown(":default")), "258");
    assert_eq!(digits(shown(":not(:default)")), "134679");
}

#[test]
fn some_controls_do_not_know_what_they_hold() {
    let elements = [
        ("a", "<progress></progress>"),
        ("b", "<progress value=0></progress>"),
        ("c", "<input type=radio name=x>"),
        ("d", "<input type=radio name=y>"),
        ("e", "<input type=radio name=y checked>"),
        ("f", "<input type=radio>"),
        ("g", "<input type=radio checked>"),
        ("h", "<input type=checkbox>"),
        ("i", "<form><input type=radio name=y><u></u></form>"),
    ];
    assert_eq!(matching(":indeterminate", &elements), "acf");
    assert_eq!(matching("form:has(:indeterminate)", &elements), "i");
}

#[test]
fn browsers_check_what_is_entered() {
    let fields = [
        ("a", "<input>"),
        ("b", "<input required>"),
        ("c", "<input required value=x>"),
        ("d", "<input type=email value=x>"),
        ("e", "<input type=email value=x@y>"),
        ("f", "<input type=email multiple value='x@y, y@z'>"),
        ("g", "<input type=url value=x>"),
        ("h", "<input type=url value=x:y>"),
        ("i", "<input pattern=[a-c]+ value=abc>"),
        ("j", "<input pattern=[a-c]+ value=abcd>"),
        ("k", "<input pattern=[a-c]+>"),
        ("l", "<input type=number value=x>"),
        ("m", "<input required disabled>"),
        ("n", "<input required readonly>"),
        ("o", "<input required type=hidden>"),
        ("p", "<input required type=checkbox>"),
        ("q", "<input required type=checkbox checked>"),
        ("r", "<textarea required></textarea>"),
        ("s", "<input minlength=3 value=x>"),
        ("t", "<button></button>"),
        ("u", "<button type=button></button>"),
        ("v", "<input required type=file>"),
        ("w", "<input required type=range>"),
        ("x", "<p required></p>"),
        ("y", "<input type=email value=' x@y '>"),
        ("z", "<input type=number value=inf>"),
        ("A", "<input type=number pattern=x value=1>"),
        ("B", "<input type=email multiple pattern=.@y value=x@y,z@y>"),
    ];
    assert_eq!(matching(":invalid", &fields), "bdgjlprvz");
    assert_eq!(matching(":valid", &fields), "acefhikqstwyAB");
    assert_eq!(matching(":is(:user-valid, :user-invalid)", &fields), "");
    let list = [("list", "<datalist><input required></datalist>")];
    assert_eq!(matching("datalist:has(:invalid)", &list), "");
}

#[test]
fn numbers_and_times_have_ranges() {
    let fields = [
        ("a", "<input type=number value=5>"),
        ("b", "<input type=number min=1 max=5 value=5>"),
        ("c", "<input type=number min=6 value=5>"),
        ("d", "<input type=number max=4 value=5>"),
        ("e", "<input type=number max=4>"),
        ("f", "<input type=range value=5>"),
        ("g", "<input max=4 value=5>"),
        ("h", "<input type=date min=2026-12-01 value=2026-02-28>"),
        ("i", "<input type=date min=2026-12-01 value=2026-12-28>"),
        (
            "j",
            "<input type=datetime-local max=2026-12-01T10:00 value='2026-12-01 10:00:01'>",
        ),
        ("k", "<input type=time min=22:00 max=06:00 value=23:00>"),
        ("l", "<input type=time min=22:00 max=06:00 value=12:00>"),
        ("m", "<input type=week max=2026-W05 value=2026-W06>"),
        ("n", "<input type=number max=4 value=5 disabled>"),
        ("o", "<input type=month min=soon value=2026-01>"),
        ("p", "<input type=number min=1 max=5 value=1.5>"),
        ("q", "<input type=time min=22:00 value=12:00>"),
        ("r", "<input type=time min=10:00 max=12:00 value=09:00>"),
        ("s", "<input type=date min=2026-12-01 value=2026-12>"),
    ];
    assert_eq!(matching(":in-range", &fields), "befikops");
    assert_eq!(matching(":out-of-range", &fields), "cdhjlmqr");
    let steps = [
        ("a", "<input type=number value=1.5>"),
        ("b", "<input type=number value=1.5 min=0 step=any>"),
        ("c", "<input type=number value=0.3 min=0 step=0.1>"),
        ("d", "<input type=number value=5 min=2 step=2>"),
        ("e", "<input type=number value=6 min=2 step=2>"),
        ("f", "<input type=number value=1.5 min=0 step=0>"),
    ];
    // The field starts at its own value, so that one is always on a step without a lowest one.
    assert_eq!(matching(":invalid", &steps), "df");
}

#[test]
fn menus_need_a_choice() {
    let menu = |attributes: &str, options: &str| {
        let html = format!("<select {attributes}>{options}</select>");
        matching(":invalid", &[("wrong", &html)]) == "wrong"
    };
    let line = "<option value=''>Choose<option>A";
    assert!(menu("required", line));
    assert!(!menu("", line));
    assert!(!menu(
        "required",
        "<option value=''>Choose<option selected>A"
    ));
    assert!(!menu("required", "<option>A<option value=''>B"));
    assert!(!menu("required", "<option>A<option value='' selected>B"));
    assert!(!menu("required size=3", "<option value='' selected>A"));
    assert!(menu("required size=1", line));
    assert!(menu("required readonly", line));
    assert!(menu("required multiple", "<option>A"));
    assert!(!menu("required multiple", "<option value='' selected>A"));
    assert!(!menu(
        "required",
        "<optgroup><option value=''>A</optgroup><option>B"
    ));
    assert!(menu("required", ""));
    let menus = [
        ("a", "<select><option>1<option selected>2</select>"),
        ("b", "<select><option>1<option>2</select>"),
    ];
    assert_eq!(matching("select:has(:checked:last-child)", &menus), "a");
    assert_eq!(matching("select:has(:checked:first-child)", &menus), "b");
}

#[test]
fn radio_buttons_are_checked_together() {
    let shown = |buttons: &str| {
        let style = "<style>u, form { display: none } form:valid + u { display: inline }</style>";
        lines(&format!("{style}<form>{buttons}</form><u>right</u>"), 80).concat() == "right"
    };
    assert!(!shown(
        "<input type=radio name=a required><input type=radio name=a>"
    ));
    assert!(shown(
        "<input type=radio name=a required><input type=radio name=a checked>"
    ));
    assert!(!shown(
        "<input type=radio name=a required><input type=radio name=b checked>"
    ));
    assert!(!shown(
        "<input type=radio name='' required><input type=radio name='' checked>"
    ));
    assert!(!shown(
        "<input type=radio name=a required><input type=checkbox name=a checked>"
    ));
    assert!(shown("<input type=radio name=a>"));
    assert!(!shown("<input type=radio required>"));
}

#[test]
fn forms_and_groups_are_as_good_as_their_fields() {
    let html = "<style>fieldset { border: 0 } u { display: none } input { display: none } SELECTOR > u { display: inline }</style>
        <form><u>1</u><fieldset><u>2</u><input></fieldset><fieldset><u>3</u><fieldset><u>4</u><input required></fieldset></fieldset></form>
        <form id=f><u>5</u></form><input form=f required><form><u>6</u><input required value=x></form><div><u>7</u><input required></div>";
    let shown = |selector: &str| {
        let lines = lines(&html.replace("SELECTOR", selector), 80);
        lines.concat().replace(' ', "")
    };
    assert_eq!(shown(":invalid"), "1345");
    assert_eq!(shown(":valid"), "26");
}

fn first_field(page: &Page) -> NodeId {
    page.painting.fields[0].id
}

#[test]
fn what_the_user_enters_changes_the_styles() {
    let html = "<style>label, i, b { display: none } input:not(:placeholder-shown) ~ label { display: block }
        form:has(:user-invalid) b { display: block } :user-valid ~ i { display: block }</style>
        <form><input type=email placeholder=Address><label>Your address</label><b>Wrong</b><i>Right</i></form>";
    let mut page = open(html, 40);
    let shown = |page: &Page| {
        let text = page.painting.grid.to_text();
        let words = ["Your address", "Wrong", "Right"].into_iter();
        words.filter(|word| text.contains(word)).collect::<Vec<_>>()
    };
    let mut enter = |text: &str| {
        let field = first_field(&page);
        page.set_text(field, text.into()).unwrap();
        // The text is there at once, and the styles come with the next layout.
        assert_eq!(page.text(field), text);
        assert!(page.has_new_states() && !page.fits(40, 40));
        page.refit(40, 40, 0).unwrap();
        assert!(!page.has_new_states() && page.fits(40, 40));
        shown(&page)
    };
    assert_eq!(enter("x"), ["Your address", "Wrong"]);
    assert_eq!(enter("x@y"), ["Your address", "Right"]);
    assert_eq!(enter(""), ["Right"]);

    // Only what the user enters has to keep to these, and an emoji is as long as two letters there.
    let html = "<style>i { display: none } :user-invalid + i { display: block }</style>
        <input minlength=2 maxlength=3 value=x><i>Wrong</i>";
    let mut page = open(html, 40);
    let mut is_wrong = |text: &str| {
        let field = first_field(&page);
        page.set_text(field, text.into()).unwrap();
        page.refit(40, 40, 0).unwrap();
        shown(&page) == ["Wrong"]
    };
    let texts = ["é", "éé", "😀", "abc", "abcd", ""];
    assert_eq!(
        texts.map(&mut is_wrong),
        [true, false, false, false, true, false]
    );

    let mut page = open("<input placeholder=x>", 40);
    page.set_text(first_field(&page), "y".into()).unwrap();
    assert!(!page.has_new_states(), "nothing depends on it");
}

#[test]
fn what_the_user_chooses_changes_the_styles() {
    let html = "<style>b, i { display: none } :user-valid + b, :user-invalid + b + i, :user-invalid + i, form:has(:checked) + b { display: block }</style>
        <select required><option value=''>Choose<option>A</select><b>Menu</b><i>No menu</i>
        <input type=file required><b>File</b><i>No file</i>
        <form><input type=checkbox required><i>No box</i></form><b>Box</b>";
    let mut page = open(html, 40);
    let shown = |page: &mut Page| {
        page.refit(40, 40, 0).unwrap();
        let text = page.painting.grid.to_text();
        let lines = text.lines().map(str::trim);
        let words = ["Menu", "No menu", "File", "No file", "Box", "No box"];
        let found = lines.filter(|line| words.contains(line));
        found.map(str::to_owned).collect::<Vec<_>>().join(", ")
    };
    let find = |page: &Page, wanted: Control| {
        let fields = page.painting.actions.iter().filter_map(|action| {
            let Action::Use(id) = action else { return None };
            Some(*id)
        });
        let mut found = fields.filter(|id| page.control(*id) == Some(wanted));
        found.next().unwrap()
    };
    assert_eq!(shown(&mut page), "");
    let menu = find(&page, Control::Select);
    let options = page.choices(menu);
    page.choose(menu, options[1].id).unwrap();
    assert_eq!(shown(&mut page), "Menu");
    page.choose(menu, options[0].id).unwrap();
    assert_eq!(shown(&mut page), "No menu");
    let field = find(&page, Control::File);
    let file = Upload {
        name: "a.txt".into(),
        kind: "text/plain".into(),
        modified: 0,
        content: Vec::new(),
    };
    page.attach(field, vec![file]).unwrap();
    assert_eq!(shown(&mut page), "No menu, File");
    let field = find(&page, Control::Check);
    page.toggle(field);
    assert_eq!(shown(&mut page), "No menu, File, Box");
    page.toggle(field);
    assert_eq!(shown(&mut page), "No menu, File, No box");

    let html = "<style>b { display: none } form:has(:checked) + b { display: block }</style><form><input type=checkbox></form><b>Box</b>";
    let mut page = open(html, 40);
    assert_eq!(shown(&mut page), "");
    page.toggle(find(&page, Control::Check));
    assert_eq!(shown(&mut page), "Box");
}

#[test]
fn addresses_name_a_part_of_the_page() {
    let html = "<style>p { display: none } p:target, :target > p, p:has(:target) { display: block }</style>
        <p id=one>1</p><div id=two><p>2</p></div><p id='đ ê'>3</p><p>4<a name=old></a></p><p>5<a name></a></p><p id='a%20b'>6</p>";
    let open = |fragment: &str| {
        let url = Url::parse(&format!("https://a.test/{fragment}")).unwrap();
        Page::new(url, html.to_owned(), 80, 40).unwrap()
    };
    let shown = |page: &Page| page.painting.grid.to_text().trim().to_owned();
    assert_eq!(shown(&open("")), "");
    assert_eq!(shown(&open("#")), "");
    assert_eq!(shown(&open("#one")), "1");
    assert_eq!(shown(&open("#two")), "2");
    assert_eq!(shown(&open("#%C4%91%20%C3%AA")), "3");
    assert_eq!(shown(&open("#old")), "4");
    assert_eq!(shown(&open("#a%20b")), "6");
    let mut page = open("#one");
    let mut aim = |fragment: &str| {
        page.aim(&Url::parse(&format!("https://a.test/{fragment}")).unwrap());
        page.refit(80, 40, 0).unwrap();
        shown(&page)
    };
    assert_eq!(
        [aim("#two"), aim("#nothing"), aim("#one"), aim("")],
        ["2", "", "1", ""]
    );

    let html = "200 OK\r\nContent-Type: text/html\r\n\r\n<style>p { display: none } :target { display: block }</style><p>1</p><p id=two>2</p>";
    let mut server = serve(Box::leak(Box::new([("/", html)])));
    server.set_fragment(Some("two"));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let loading = page::Loader::forgetful().load(Request::get(server), manner(40));
    assert_eq!(shown(&runtime.block_on(loading).unwrap()), "2");
}

#[test]
fn texts_have_a_language() {
    let html = "<html lang=en-GB><style>u { display: none } SELECTOR > u { display: inline }</style><body>
        <p><u>1</u></p><p lang=vi><u>2</u><b><u>3</u></b></p><p lang=ZH-hant-TW><u>4</u></p><p lang=''><u>5</u></p>
        <p lang=en-x-us><u>6</u></p><p lang=eng><u>7</u></p>";
    let picture = [("a", "<svg lang=en xml:lang=vi></svg>")];
    assert_eq!(matching("svg:lang(vi)", &picture), "a");
    assert_eq!(matching("svg:lang(en)", &picture), "");
    let shown = |languages: &str| {
        let selector = format!(":is(p, b):lang({languages})");
        lines(&html.replace("SELECTOR", &selector), 80).concat()
    };
    assert_eq!(shown("en"), "16");
    assert_eq!(shown("vi, zh"), "234");
    assert_eq!(shown("'vi', \"ZH-TW\""), "234");
    assert_eq!(shown("zh-CN"), "");
    assert_eq!(shown("zh-Hant"), "4");
    assert_eq!(shown("'*-tw', zh-hans"), "4");
    assert_eq!(shown("'zh-*-tw'"), "4");
    assert_eq!(shown("en-us"), "");
    assert_eq!(shown("''"), "5");
    assert_eq!(shown("'*'"), "123467");
    assert_eq!(shown("en, 5"), "");
}
