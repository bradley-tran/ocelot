//! Rules with selectors that have no effect here, but that scripts can add as in other browsers.

use super::*;

const HELP: &str = "const { sheet } = document.head.appendChild(document.createElement('style'));
    const add = (text) => { try { sheet.insertRule(text); return sheet.cssRules[0]; } catch (e) { return e; } };";

#[test]
fn scripts_can_add_rules_for_other_browsers() {
    let html = format!(
        "<body><script>{HELP}
        const show = (...list) => list.forEach((name) => {{ const rule = add(`${{name}} {{ top: 1px }}`); console.log(rule.selectorText ?? rule.name); }});
        show('a::-webkit-scrollbar', '::-WebKit-Scrollbar-Thumb:Horizontal:hover', '::-webkit-scrollbar-button:start:decrement', '::-webkit-any\\\\:thing', 'a::first-line', 'video::cue(b, .c)', '::highlight( Found )', '::view-transition-old(*.a.b):only-child', '::view-transition-group( root )');
        show('::selection:window-inactive', '::file-selector-button:hover', '::-webkit-slider-thumb:focus-visible', ':-webkit-autofill', ':-webkit-any(a, b) c', ':dir(RTL)', 'li:nth-child(odd of .a, b)', ':picture-in-picture', ':active-view-transition-type(a,b)', '::slotted(a)::before');
        console.log('not these');
        show('::nonsense', ':nonsense', '::-moz-nonsense', '::before:hover', '::-webkit-a(b)', '::-webkit-', '::view-transition-old(a b)', '::view-transition-old(root):hover', '::view-transition-old()', '::highlight()', 'a::first-line b', '::-webkit-scrollbar:first-child', '::' + '-webkit-' + 'x'.repeat(999));
        </script>"
    );
    let expected = [
        "a::-webkit-scrollbar",
        "::-webkit-scrollbar-thumb:horizontal:hover",
        "::-webkit-scrollbar-button:start:decrement",
        "::-webkit-any\\:thing",
        "a::first-line",
        "video::cue(b, .c)",
        "::highlight(Found)",
        "::view-transition-old(*.a.b):only-child",
        "::view-transition-group(root)",
        "::selection:window-inactive",
        "::file-selector-button:hover",
        "::-webkit-slider-thumb:focus-visible",
        ":autofill",
        ":is(a, b) c",
        ":dir(rtl)",
        "li:nth-child(2n+1 of .a, b)",
        ":picture-in-picture",
        ":active-view-transition-type(a, b)",
        "::slotted(a)::before",
        "not these",
    ];
    let log = logged(&html);
    let (good, bad) = log.split_at(expected.len());
    assert_eq!(good, expected);
    assert_eq!(bad, ["SyntaxError"; 13]);
}

#[test]
fn scripts_know_the_kinds_of_rules_without_effect() {
    let html = format!(
        "<body><script>{HELP}
        const show = (text, ...facts) => {{ const rule = add(text); console.log([rule.constructor.name, rule.type, ...facts.map((name) => rule[name]?.cssText ?? rule[name]), rule.cssText.replace(/\\s+/g, ' ')].join(' | ')); return rule; }};
        show('@starting-style {{ a {{ top: 1px }} }}').insertRule('b {{ top: 2px }}'); console.log(sheet.cssRules[0].cssRules.length);
        show('@scope (.a) to (.b) {{ img {{ top: 1px }} }}', 'start', 'end'); show('@scope {{ }}', 'start');
        show('@counter-style thumbs {{ system: cyclic; symbols: a b; suffix: \" \" }}', 'name', 'system', 'symbols', 'suffix');
        console.log(show('@page wide:first {{ margin: 1cm; @top-left {{ }} }}', 'selectorText', 'style').cssRules[0].name);
        show('@font-palette-values --p {{ font-family: x; base-palette: 1 }}', 'name', 'fontFamily', 'basePalette');
        show('@view-transition {{ navigation: auto; types: a b }}', 'navigation', 'types');
        show('@position-try --t {{ top: 1px }}', 'name', 'style').style.top = '2px'; console.log(sheet.cssRules[0].style.top);
        console.log([add('@nonsense {{}}'), add('@function --f() {{}}')].map((e) => e.name).join());
        </script>"
    );
    let expected = [
        "CSSStartingStyleRule | 0 | @starting-style { a { top: 1px; } }",
        "2",
        "CSSScopeRule | 0 | .a | .b | @scope (.a) to (.b) { img { top: 1px; } }",
        "CSSScopeRule | 0 |  | @scope { }",
        "CSSCounterStyleRule | 11 | thumbs | cyclic | a b | \" \" | @counter-style thumbs { system: cyclic; suffix: \" \"; symbols: a b; }",
        "CSSPageRule | 6 | wide:first | margin: 1cm; | @page wide:first { margin: 1cm; @top-left { } }",
        "top-left",
        "CSSFontPaletteValuesRule | 0 | --p | x | 1 | @font-palette-values --p { font-family: x; base-palette: 1; }",
        "CSSViewTransitionRule | 0 | auto | a,b | @view-transition { navigation: auto; types: a b; }",
        "CSSPositionTryRule | 0 | --t | top: 1px; | @position-try --t { top: 1px; }",
        "2px",
        "SyntaxError,SyntaxError",
    ];
    assert_eq!(logged(&html), expected);
}

#[test]
fn scripts_can_ask_what_has_an_effect() {
    let code = "const has = (text) => CSS.supports(text);
        const yes = ['selector(:dir(rtl))', 'selector(:nth-child(1 of a))', 'selector(:-webkit-any(a))', 'selector(:paused)', 'selector(:-webkit-autofill)'];
        const no = ['selector(::-webkit-scrollbar)', 'selector(::cue)', 'selector(::highlight(a))', 'selector(::view-transition)', 'selector(:picture-in-picture)', 'selector(:nonsense)', 'at-rule(@page)', 'at-rule(@starting-style)', 'at-rule(@position-try)'];
        console.log(yes.filter((text) => !has(text)).join(), no.filter(has).join(), has('at-rule(@scope)'));
        console.log(p.matches(':-webkit-autofill'), p.matches(':playing, p'), document.querySelector('p::-webkit-scrollbar'), document.querySelectorAll(':-webkit-any(p, b)').length);";
    assert_eq!(js(code), "  true\nfalse true null 2");
}

#[test]
fn directions_and_places_of_styles_can_change() {
    let html = format!(
        "<body><div id=d><p id=p><b id=b>x</b></p><b id=c>y</b></div><script>{HELP}
        const say = () => console.log([b, c].map((el) => getComputedStyle(el)).map((style) => `${{style.top}} ${{style.left}}`).join(' | '));
        add('b:dir(rtl) {{ top: 1px }}'); add('@scope {{ b {{ left: 1px }} }}'); const style = sheet.ownerNode; say();
        document.body.dir = 'rtl'; say(); p.dir = 'ltr'; say(); p.removeAttribute('dir'); say();
        p.append(style); say(); d.append(style); say(); document.head.append(style); say(); document.body.dir = ''; say();
        </script>"
    );
    let expected = [
        "auto auto | auto auto",
        "1px auto | 1px auto",
        "auto auto | 1px auto",
        "1px auto | 1px auto",
        "1px 1px | 1px auto",
        "1px 1px | 1px 1px",
        "1px auto | 1px auto",
        "auto auto | auto auto",
    ];
    assert_eq!(logged(&html), expected);
}

#[test]
fn texts_have_a_direction() {
    let html = "<html><body><p id=a></p><div dir=RTL id=b><p id=c></p><p dir=ltr id=d></p><p dir=nonsense id=e></p>
        <input type=tel id=f><input id=g><textarea dir=auto id=h>\u{5d0}</textarea><textarea dir=auto id=i>x</textarea></div>
        <p dir=auto id=j>1 \u{5d0}b</p><p dir=auto id=k>2 b \u{5d0}</p><p dir=auto id=l><i dir=ltr id=m>a</i><script>b</script>\u{627}<i id=n></i></p>
        <p dir=auto id=o><input value=\u{5d0}>3</p><bdi id=p>\u{5d0}</bdi><svg id=q></svg><input dir=auto value=\u{5d0} id=r><input dir=auto value=a id=s></body>
        <script>for (const way of ['ltr', 'rtl', 'nonsense']) console.log([...document.body.querySelectorAll(`[id]:dir(${way})`)].map((el) => el.id).join(''));</script>";
    assert_eq!(logged(html), ["adfikmoqs", "bceghjlnpr", ""]);
}
