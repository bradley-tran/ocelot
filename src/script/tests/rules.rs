//! Scripts that change single rules of a stylesheet.

use super::*;

/// The heights of elements, and the name of what goes wrong.
const HELP: &str = "const say = (...facts) => console.log(facts.map((fact) => fact?.offsetHeight ?? String(fact)).join(' '));
    const problem = (run) => { try { run(); return 'fine'; } catch (e) { return e.name; } };";

#[test]
fn scripts_can_change_rules() {
    let html = format!(
        "<style id=s>#p {{ height: 16px; width: 5px }} .x {{ height: 32px }} .y {{ height: 48px }}
        @media (min-width: 1px) {{ @supports (color: red) {{ #q {{ height: 16px }} }} }} @media print {{ #q {{ height: 160px }} }}
        #n {{ & b {{ display: block; height: 16px }} }}</style>
        <div id=p></div><div id=o class=x></div><div id=q></div><div id=n><b id=b></b></div>
        <script>{HELP}
        const [rule, x, y, wide, print, nest] = s.sheet.cssRules, {{ style }} = rule, deep = wide.cssRules[0].cssRules[0];
        style.height = '32px'; say(p, style.cssText);
        style.setProperty('height', '64px', 'important'); p.style.height = '16px'; say(p, style.getPropertyPriority('height'));
        style.height = '48px'; say(p, style.getPropertyPriority('height') === ''); p.style = ''; say(p, style.height); say(style.removeProperty('height'), p);
        style.cssText = '--h: 80px; height: var(--h)'; say(p, style.length, style[1] ?? style.item(1)); style.setProperty('--h', '96px'); say(p);
        style.height = 'nonsense'; rule.style = 'height: 16px'; say(p, rule.cssText);
        console.log('selectors'); say(o); y.selectorText = '.x'; say(o, y.selectorText); y.selectorText = '.y'; say(o); y.selectorText = '!'; say(o, y.selectorText);
        console.log('inside'); say(q); deep.style.height = '32px'; say(q); wide.cssRules[0].insertRule('#q {{ height: 64px }}', 1); say(q); wide.deleteRule(0); say(q);
        nest.cssRules[0].style.height = '32px'; say(b, nest.cssRules[0].selectorText); nest.insertRule('& b {{ height: 48px }}', 1); say(b);
        console.log('media'); const {{ media }} = print; say(q, media.mediaText, media.length); media.appendMedium('screen'); say(q, media, media[1]);
        media.deleteMedium('screen'); say(q, problem(() => media.deleteMedium('tv'))); print.media = '(min-width: 9px)'; say(q, print.conditionText);
        </script>"
    );
    let expected = [
        "32 height: 32px; width: 5px;",
        "64 important",
        "16 true",
        "48 48px",
        "48px 0",
        "80 2 height",
        "96",
        "16 #p { height: 16px; }",
        "selectors",
        "32",
        "48 .x",
        "32",
        "32 .y",
        "inside",
        "16",
        "32",
        "64",
        "0",
        "32 & b",
        "48",
        "media",
        "0 print 1",
        "160 print, screen screen",
        "0 NotFoundError",
        "160 (min-width: 9px)",
    ];
    assert_eq!(logged(&html), expected);
}

#[test]
fn rules_stay_the_same_for_scripts() {
    let html = format!(
        "<style id=s>a {{ top: 1px }} b {{ top: 2px }} @media all {{ c {{ top: 3px }} d {{ top: 4px }} }} e {{ top: 5px }}</style>
        <script>{HELP}
        const {{ sheet }} = s, {{ cssRules }} = sheet, [a, b, media, e] = cssRules, [c, d] = media.cssRules, tops = (...rules) => rules.map((rule) => rule.style.top).join(' ');
        say(cssRules === sheet.cssRules, a === cssRules[0], a.style === a.style, a.style.parentRule === a, a.parentRule, a.parentStyleSheet === sheet, c.parentRule === media, c.parentStyleSheet === sheet);
        sheet.insertRule('new {{ top: 9px }}', 1); media.insertRule('inner {{ top: 8px }}'); say(tops(a, b, c, d, e), b === cssRules[2], d === media.cssRules[2], cssRules.length);
        sheet.deleteRule(0); d.style.top = '14px'; e.style.top = '15px'; say(tops(b, c, d, e), cssRules[3].style.top, media.cssRules[2].style.top);
        console.log('gone'); say(a.selectorText, a.parentStyleSheet, tops(a)); a.style.top = '11px'; say(tops(a), cssRules[0].style.top);
        sheet.deleteRule(2); say(media.parentStyleSheet, c.parentRule === media, c.parentStyleSheet, tops(c, d, e), cssRules[2] === e, cssRules[3]);
        console.log('lists'); say([...cssRules].map((rule) => rule.selectorText), Object.keys(cssRules), 2 in cssRules, 3 in cssRules, cssRules.item(3), cssRules instanceof CSSRuleList);
        say(problem(() => sheet.insertRule('nonsense')), problem(() => sheet.insertRule('a {{}}', 9)), problem(() => sheet.deleteRule(3)), problem(() => sheet.replaceSync('')), cssRules.length);
        console.log('another text'); s.textContent = 'f {{ top: 6px }}'; e.style.top = '1px'; say(sheet === s.sheet, sheet.ownerNode, s.sheet.ownerNode === s, s.sheet === s.sheet, tops(e, ...s.sheet.cssRules));
        console.log('kinds'); s.textContent = '@font-face {{ font-family: x; src: local(y) }} @keyframes k {{ from {{ top: 1px }} 50% {{ top: 2px }} }} @layer m, n; @supports (top: 1px) {{}} @layer o {{ g {{ top: 1px }} }}';
        const [font, frames, names, supports, layer] = s.sheet.cssRules; say(...[...s.sheet.cssRules].map((rule) => `${{rule.constructor.name}} ${{rule.type}}`));
        font.style.setProperty('font-family', 'z'); say(font.style.getPropertyValue('font-family'), names.nameList, supports.conditionText, layer.name, font instanceof CSSGroupingRule, layer.type === CSSRule.STYLE_RULE, supports.SUPPORTS_RULE);
        frames.appendRule('to {{ top: 3px }}'); say(frames.name, frames.length, frames.cssRules[2].keyText, tops(frames.findRule('FROM'))); frames.deleteRule('50%'); say(...[...frames.cssRules].map((rule) => rule.cssText), frames.findRule('50%'));
        </script>"
    );
    let expected = [
        "true true true true null true true true",
        "1px 2px 3px 4px 5px true true 5",
        "2px 3px 14px 15px 15px 14px",
        "gone",
        "a null 1px",
        "11px 9px",
        "null true null 3px 14px 15px true undefined",
        "lists",
        "new,b,e 0,1,2 true false null true",
        "SyntaxError IndexSizeError IndexSizeError NotAllowedError 3",
        "another text",
        "false null true true 1px 6px",
        "kinds",
        "CSSFontFaceRule 5 CSSKeyframesRule 7 CSSLayerStatementRule 0 CSSSupportsRule 12 CSSLayerBlockRule 0",
        "z m,n (top: 1px) o false false 12",
        "k 3 100% 1px",
        "0% { top: 1px; } 100% { top: 3px; } null",
    ];
    assert_eq!(logged(&html), expected);
}

#[test]
fn stylesheets_of_scripts_have_rules() {
    let html = format!(
        "<style>#p, #q {{ height: 16px }}</style><div id=p></div><div id=q></div><div id=host></div>
        <script>{HELP}
        const made = new CSSStyleSheet(), other = new CSSStyleSheet({{ media: 'print', disabled: true }}), root = host.attachShadow({{ mode: 'open' }});
        made.replaceSync('#p {{ height: 32px }} @media all {{ :host {{ height: 48px; display: block }} }}'); other.insertRule('#p {{ height: 160px }}');
        const [rule, media] = made.cssRules, [inner] = media.cssRules; say(made.cssRules.length, p, other.disabled);
        document.adoptedStyleSheets = [made, other]; say(p, host); rule.style.height = '64px'; say(p, rule.parentStyleSheet === made);
        root.innerHTML = '<style>:host {{ height: 16px }}</style>'; say(host); root.adoptedStyleSheets = [made]; say(host);
        inner.style.height = '80px'; say(host, p); media.insertRule(':host {{ height: 96px }}', 1); say(host); made.insertRule('#q {{ height: 32px }}', 2); say(q, inner.style.height);
        console.log('on and off'); made.disabled = true; say(p, host, made.disabled); made.disabled = false; say(p, host);
        made.media.mediaText = 'print'; say(p, host, made.media); made.media = ''; say(p, host); other.disabled = false; say(p, other.media); other.media = 'screen'; say(p); other.disabled = true;
        console.log('others'); const [own] = root.querySelector('style').sheet.cssRules; root.adoptedStyleSheets = []; say(host); own.style.height = '112px'; say(host); inner.style.height = '16px'; say(host);
        made.replaceSync('#p {{ height: 128px }}'); say(p, q, made.cssRules.length, made.cssRules[0] === rule, rule.style.height, rule.parentStyleSheet, inner.style.height);
        const same = new CSSStyleSheet(); same.replaceSync('#p {{ height: 128px }}'); document.adoptedStyleSheets = [made]; same.cssRules[0].style.height = '32px'; say(p, made.cssRules[0].style.height);
        </script>"
    );
    let expected = [
        "2 16 true",
        "32 0",
        "64 true",
        "16",
        "48",
        "80 64",
        "96",
        "32 80px",
        "on and off",
        "16 16 true",
        "64 96",
        "16 16 print",
        "64 96",
        "64 print",
        "160",
        "others",
        "16",
        "112",
        "112",
        "128 16 1 false 64px null 16px",
        "128 128px",
    ];
    assert_eq!(logged(&html), expected);
}

#[test]
fn rules_that_load_a_stylesheet_can_be_removed() {
    let html = format!(
        "<style id=s>@import 'more.css'; #q {{ height: 16px }}</style><div id=p></div><div id=q></div><script>{HELP}
        onload = () => {{
            const {{ sheet }} = s, [rule] = sheet.cssRules; say(p, rule.type, rule.href, rule.media.length);
            sheet.deleteRule(0); say(p, q, sheet.cssRules.length, rule.parentStyleSheet, rule.cssText === '');
        }};</script>"
    );
    let page = Running::with_files(
        &html,
        &[(
            "https://a.test/dir/more.css",
            "text/css",
            "#p { height: 32px }",
        )],
    );
    let expected = [
        "log: 32 3 https://a.test/dir/more.css 0",
        "log: 0 16 1 null true",
    ];
    assert_eq!(page.log, expected);
    let loaded = page.said.iter().filter(|said| match said {
        FromPage::Fetch(fetch) => fetch.url.ends_with("more.css"),
        _ => false,
    });
    assert_eq!(loaded.count(), 1);
}

#[test]
fn styles_of_elements_can_become_less_important() {
    let html = format!(
        "<style>#p {{ height: 16px !important }}</style><div id=p></div><script>{HELP}
        const {{ style }} = p; style.setProperty('height', '32px', 'important'); say(p); style.height = '48px'; say(p, style.cssText);
        style.cssText = 'margin-left: 1px; height: 32px !important'; style.margin = '2px'; say(p, style.cssText);
        </script>"
    );
    let expected = [
        "32",
        "16 height: 48px;",
        "32 margin: 2px; height: 32px !important;",
    ];
    assert_eq!(logged(&html), expected);
}

#[test]
fn changed_rules_count_like_new_ones() {
    // Keeps a list of what is in the stylesheets, which says how high each element has to be.
    let script = "let seed = 11, problems = [], checks = 0;
        const random = (count) => { seed = (seed * 48271) % 2147483647; return seed % count; };
        const elements = [0, 1, 2].map((number) => { const el = document.createElement('div'); el.className = `k${number}`; root.append(el); return el; });
        const newRule = () => ({ name: random(3), height: 16 * (1 + random(60)), isImportant: !random(5) });
        const newGroup = () => ({ isOn: !!random(3), inside: Array.from({ length: random(4) }, newRule) });
        const textOf = (item) => (item.inside ? `@media ${item.isOn ? 'all' : 'print'} { ${item.inside.map(textOf).join(' ')} }` : `.k${item.name} { height: ${item.height}px${item.isImportant ? ' !important' : ''}; }`);
        const start = () => Array.from({ length: 4 }, () => (random(3) ? newRule() : newGroup()));
        const el = document.createElement('style'), made = new CSSStyleSheet(), models = [start(), start()].map((inside) => ({ isOn: true, inside }));
        el.textContent = models[0].inside.map(textOf).join('\\n'); root.append(el);
        made.replaceSync(models[1].inside.map(textOf).join('\\n')); tree.adoptedStyleSheets = [made];
        models[0].object = el.sheet; models[1].object = made;
        const all = (item) => (item.inside ? (item.isOn ? item.inside.flatMap(all) : []) : [item]);
        const wantedHeight = (name) => { const rules = models.flatMap(all).filter((rule) => rule.name === name); return (rules.findLast((rule) => rule.isImportant) ?? rules.at(-1))?.height ?? 0; };
        // Scripts mostly keep some of the rules, so remember only those that are looked at.
        const see = (holder, index) => { const item = holder.inside[index], rule = holder.object.cssRules[index]; if (item.object && item.object !== rule) problems.push(`another object for ${textOf(item)}`); item.object = rule; return item; };
        const holderOf = () => { const top = models[random(2)], groups = top.inside.flatMap((item, index) => (item.inside ? [index] : [])); return groups.length && random(2) ? see(top, groups[random(groups.length)]) : top; };
        for (let step = 0; step < STEPS; step++) {
            const holder = holderOf(), { inside, object } = holder, index = random(inside.length || 1), item = inside[index], kind = random(12);
            if (kind < 3 && inside.length < 9) { const place = random(inside.length + 1), added = models.includes(holder) && !random(3) ? newGroup() : newRule(); object.insertRule(textOf(added), place); inside.splice(place, 0, added); }
            else if (kind < 5 && item) { object.deleteRule(index); inside.splice(index, 1); }
            else if (kind < 6 && models.includes(holder)) { object.disabled = holder.isOn; holder.isOn = !holder.isOn; }
            else if (item?.inside) { item.isOn = !item.isOn; see(holder, index).object.media.mediaText = item.isOn ? 'all' : 'print'; }
            else if (item) {
                const { object: rule } = see(holder, index), next = newRule();
                if (kind < 8) { item.name = next.name; rule.selectorText = `.k${next.name}`; }
                else if (kind < 9) { Object.assign(item, { height: next.height, isImportant: false }); rule.style.height = `${next.height}px`; }
                else { Object.assign(item, next, { name: item.name }); if (kind < 10) rule.style.cssText = textOf(item).match(/{(.*)}/)[1]; else rule.style.setProperty('height', `${next.height}px`, next.isImportant ? 'important' : ''); }
            }
            if (random(3)) continue;
            checks++;
            elements.forEach((el, name) => { if (el.offsetHeight !== wantedHeight(name)) problems.push(`step ${step}: ${el.offsetHeight}, not ${wantedHeight(name)}`); });
            for (const model of models) model.inside.forEach((item, index) => {
                const now = model.object.cssRules[index].cssText.replace(/\\s+/g, ' '), wanted = textOf(item).replace(/@media \\w+ {  }/, (empty) => empty.replace('  ', ' '));
                if (now !== wanted) problems.push(`step ${step}: ${now}, not ${wanted}`);
            });
        }
        console.log(checks > STEPS / 5, problems.length, problems.slice(0, 3).join('; '));".replace("STEPS", "600");
    let page =
        format!("<body><script>const tree = document, root = document.body; {script}</script>");
    let tree = format!(
        "<body><div id=host></div><script>const tree = host.attachShadow({{ mode: 'open' }}), root = tree; {script}</script>"
    );
    assert_eq!(logged(&page), ["true 0 "]);
    assert_eq!(logged(&tree), ["true 0 "]);
}

#[test]
fn custom_properties_can_have_a_type() {
    let mut page = Running::start(
        "<style>
            body { --step: calc(1em / 2); --plain: calc(1em / 2) } i { font-size: 1px }
            b { margin-left: calc(2 * var(--step)); --own: red } u { margin-left: calc(2 * var(--plain)) }
        </style><body style='margin: 0'><p><b>one</b><u><i>gone</i>two</u></p><button>go</button>
        <script>
            const step = { name: '--step', syntax: '<length>', inherits: true, initialValue: '1px' };
            const value = (tag, name) => getComputedStyle(document.querySelector(tag)).getPropertyValue(name);
            document.querySelector('button').onclick = () => {
                CSS.registerProperty(step);
                CSS.registerProperty({ name: '--own', inherits: false });
                CSS.registerProperty({ name: '--new', syntax: '<color>', inherits: true, initialValue: 'red' });
                console.log(value('b', '--step'), value('b', '--plain'), value('b', '--own'), value('b', '--new'));
                for (const wrong of [
                    step, { name: 'step', inherits: true }, { name: '--a', syntax: '<nothing>', inherits: true, initialValue: '1' },
                    { name: '--a', syntax: '<length>', inherits: true }, { name: '--a', syntax: '<length>', inherits: true, initialValue: '2em' },
                    { name: '--a' }, { inherits: true }, undefined,
                ]) try { CSS.registerProperty(wrong); console.log('no error', JSON.stringify(wrong)); } catch (error) { console.log(error.name); }
            };
        </script>",
    );
    page.click("go");
    assert_eq!(page.log[0], "log: 8px calc(1em / 2) red rgb(255, 0, 0)");
    let errors: Vec<_> = page.log[1..]
        .iter()
        .map(|line| &line["log: ".len()..])
        .collect();
    assert_eq!(errors[0], "InvalidModificationError");
    assert_eq!(errors[1..5], ["SyntaxError"; 4]);
    assert_eq!(errors[5..], ["TypeError"; 3]);
}
