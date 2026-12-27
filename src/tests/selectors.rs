//! Selectors and rules that few pages can do without, or that only have an effect in other browsers.

use super::*;

/// Which of these selectors match something in the page, or do not spoil a rule for `<b>`.
fn counting<'a>(html: &str, selectors: &[&'a str]) -> Vec<&'a str> {
    let one = |selector: &&&str| {
        let html = format!(
            "<style>b, u {{ display: none }} b, {selector} {{ display: block }}</style>{html}<b>yes</b>"
        );
        lines(&html, 80).contains(&"yes".to_owned())
    };
    selectors.iter().filter(one).copied().collect()
}

/// The words that this style shows. All of them are in `<u>` elements.
fn shown(style: &str, html: &str) -> String {
    let html = format!("<style>u {{ display: none }} {style}</style>{html}");
    lines(&html, 80).concat()
}

#[test]
fn rules_for_other_browsers_keep_their_other_selectors() {
    let good = [
        "a::-webkit-scrollbar",
        "::-webkit-scrollbar-thumb:vertical",
        "::-webkit-slider-thumb:active",
        "input::-webkit-input-placeholder",
        "::file-selector-button:hover",
        "::first-line",
        "::cue",
        "::highlight(x)",
        "::view-transition-new(root):only-child",
        ":-webkit-autofill",
        ":-webkit-full-screen",
        ":-webkit-full-screen-ancestor",
        ":dir(rtl)",
        ":playing",
        "::slotted(a)::after",
    ];
    assert_eq!(counting("", &good), good);
    let bad = [
        "::nonsense",
        ":nonsense",
        "a::before:hover",
        "a::after:focus",
        "::-webkit-scrollbar(x)",
        "::-moz-focus-inner",
        ":-ms-input-placeholder",
    ];
    assert_eq!(counting("", &bad), [""; 0]);
}

#[test]
fn rules_can_be_about_a_part_of_the_page() {
    let html = "<div class=a><u>1</u><div class=b><u>2</u><div class=a><u>3</u></div></div></div><u>4</u>
        <div class=c><style>@scope { u { display: inline } }</style><u>5</u><p><u>6</u></p></div><u>7</u>";
    let own = |style: &str| shown(style, html).replace(['5', '6'], "");
    assert_eq!(shown("", html), "56");
    assert_eq!(own("@scope (.a) { u { display: inline } }"), "123");
    assert_eq!(own("@scope (.a) to (.b) { u { display: inline } }"), "13");
    assert_eq!(own("@scope (.b) { :scope > u { display: inline } }"), "2");
    assert_eq!(own(".b { @scope (& .a) { u { display: inline } } }"), "3");
    // The nearest one counts, wherever it is in the stylesheet.
    let near = "@scope (.b) { u { display: inline } } @scope (.a) { u { display: none } }";
    assert_eq!(own(near), "2");
}

#[test]
fn elements_are_counted_among_others_that_match() {
    let html = "<div><u class=a>1</u><u>2</u><u class=a>3</u><u class=a>4</u><u>5</u></div>";
    let nth = |selector: &str| shown(&format!("{selector} {{ display: inline }}"), html);
    assert_eq!(nth("u:nth-child(odd of .a)"), "14");
    assert_eq!(nth("u:nth-last-child(1 of :not(.a))"), "5");
    assert_eq!(nth("u:nth-child(1 of i, .a)"), "1");
}

#[test]
fn slots_can_have_content_before_and_after() {
    let html = "<div><template shadowrootmode=open><style>::slotted(b)::before { content: '<' }
        ::slotted(.a)::after { content: '>' }</style><slot></slot></template><b>1</b><b class=a>2</b></div>";
    assert_eq!(lines(html, 80), ["<1<2>"]);
}

#[test]
fn rules_without_effect_leave_the_page_alone() {
    let style = "u { display: inline; @starting-style { display: none } }
        @starting-style { u { display: none } } @page { u { display: none } }
        @page { display: none; @top-left { content: 'x' } } @view-transition { navigation: auto }
        @counter-style x { symbols: a } @position-try --x { display: none }
        @font-palette-values --x { font-family: x } u::-webkit-scrollbar { display: none }
        u::first-line, u::cue { display: none }";
    assert_eq!(shown(style, "<u>one</u>"), "one");
    let supports = |what: &str| {
        let style = format!("@supports {what} {{ u {{ display: inline }} }}");
        shown(&style, "<u>yes</u>")
    };
    assert_eq!(supports("selector(:dir(ltr))"), "yes");
    assert_eq!(supports("selector(u::-webkit-scrollbar)"), "");
    assert_eq!(supports("(not selector(::view-transition))"), "yes");
}

#[test]
fn media_does_not_play_within_a_page() {
    let is_shown = |selector: &str| {
        let html = "<video muted></video><u>one</u><audio></audio><u>two</u><p muted></p><u>-</u>";
        let style = "video { display: none }";
        shown(
            &format!("{style} {selector} + u {{ display: inline }}"),
            html,
        )
    };
    assert_eq!(is_shown(":paused"), "onetwo");
    assert_eq!(is_shown(":muted"), "one");
    assert_eq!(is_shown(":playing"), "");
    assert_eq!(is_shown(":not(u, :paused)"), "-");
}
