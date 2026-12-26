use crate::tests::render;

/// Elements as `mfrac( mi:x mn:2 )`, separated by spaces. An underscore is a space in a text.
fn markup(short: &str) -> String {
    let mut open = Vec::new();
    let elements = short.split_whitespace().map(|part| {
        if part == ")" {
            return format!("</{}>", open.pop().unwrap());
        }
        if let Some((name, text)) = part.split_once(':') {
            return format!("<{name}>{}</{name}>", text.replace('_', "&nbsp;"));
        }
        let start = part.strip_suffix('(').unwrap();
        let (name, attributes) = start.split_once('.').unwrap_or((start, ""));
        open.push(name);
        format!("<{name} {attributes}>")
    });
    elements.collect()
}

fn shown(html: &str) -> String {
    render(html, 100).to_close_text().trim().to_owned()
}

#[track_caller]
fn assert_written(cases: &[(&str, &str)]) {
    for (short, text) in cases {
        let html = format!("so <math>{}</math>, and", markup(short));
        assert_eq!(shown(&html), format!("so {text}, and"), "{short}");
    }
}

#[test]
fn fractions_powers_and_roots_keep_their_meaning() {
    assert_written(&[
        ("mfrac( mn:1 mn:2 ) mo:+ mi:i mi:t", "1/2 + it"),
        ("mfrac( mrow( mi:a mo:+ mi:b ) mn:2 )", "(a + b)/2"),
        ("mfrac( mrow( mn:2 mi:π ) mrow( mn:2 mi:n ) )", "2π/(2n)"),
        (
            "mfrac( mfrac( mi:a mi:b ) mfrac( mi:c mi:d ) )",
            "(a/b)/(c/d)",
        ),
        ("mfrac( mn:1 mrow( mo:− mn:2 ) )", "1/(−2)"),
        ("mfrac( mn:1 msup( mi:n mi:s ) )", "1/n^s"),
        (
            "mfrac( mrow( mo:( mi:a mo:+ mi:b mo:) ) mrow( mo:( mi:c mo:− mi:d mo:) ) )",
            "(a + b)/(c − d)",
        ),
        (
            "mfrac( mn:1 mrow( mo:( mi:a mo:) mo:( mi:b mo:) ) )",
            "1/((a)(b))",
        ),
        ("mn:1 mfrac( mn:1 mn:2 )", "1 1/2"),
        ("mfrac( mn:1 mn:2 ) mi:π", "(1/2)π"),
        ("mfrac( mn:1 mn:2 ) mspace( ) mo:( mi:x mo:)", "(1/2) (x)"),
        ("mn:2 mfrac( mi:n mi:k )", "2(n/k)"),
        ("mfrac( mn:1 mi:n ) mo:⋯", "1/n⋯"),
        ("msup( mn:2 mi:n ) mfrac( mn:1 mn:2 )", "2^n(1/2)"),
        ("mfrac( mrow( mi:a mtext:or mi:b ) mn:2 )", "(a or b)/2"),
        ("msup( mrow( mo:( mi:n mo:! mo:) ) mn:2 )", "(n!)^2"),
        ("msup( mi:e mrow( mo:− mi:x ) ) mi:y", "e^−x y"),
        ("msup( mi:e mrow( mo:− mfrac( mn:1 mn:2 ) ) )", "e^(−1/2)"),
        ("mfrac.linethickness=0( mi:n mi:k )", "n; k"),
        ("mn:5 mo:× msup( mn:10 mrow( mo:− mn:9 ) )", "5 × 10^−9"),
        ("msup( mi:e mrow( mi:i mi:π ) )", "e^(iπ)"),
        ("msup( mrow( mi:a mi:b ) mn:2 )", "(ab)^2"),
        ("msup( mrow( mo:( mi:a mo:+ mi:b mo:) ) mn:2 )", "(a + b)^2"),
        ("mo:( mi:a mo:+ mi:b msup( mo:) mn:2 )", "(a + b)^2"),
        ("msup( mi:e msup( mi:x mn:2 ) )", "e^(x^2)"),
        ("msup( mi:x mfrac( mn:1 mn:2 ) )", "x^(1/2)"),
        ("msub( mi:x mn:1 ) mi:y", "x_1 y"),
        ("msubsup( mi:x mrow( mi:i mo:, mi:j ) mn:2 )", "x_(i,j)^2"),
        ("msup( mi:f mo:′ ) mo:( mi:x mo:)", "f′(x)"),
        ("msup( mn:90 mo:∘ )", "90°"),
        ("msqrt( mn:2 ) mi:x", "√2 x"),
        ("msqrt( mi:x mo:+ mn:1 )", "√(x + 1)"),
        (
            "mroot( mi:x mn:3 ) mo:+ mroot( mi:x mn:4 ) mo:+ mroot( mi:x mi:n )",
            "∛x + ∜x + x^(1/n)",
        ),
        (
            "mmultiscripts( mi:C mn:6 none( ) mprescripts( ) mn:12 mn:3 )",
            "_12^3 C_6",
        ),
    ]);
}

#[test]
fn signs_have_the_space_they_need() {
    assert_written(&[
        ("mi:x mo:= mo:− mn:1 mo:− mi:y", "x = −1 − y"),
        ("mo:| mo:− mn:1 mo:| mo:= mn:1", "|−1| = 1"),
        ("mo:| mi:x mo:| mo:− mn:1", "|x| − 1"),
        ("mo:( mi:x mspace( ) mo:)", "(x)"),
        ("mn:1 mn:2 mi:x", "1 2x"),
        ("mi:log msqrt( mn:2 )", "log √2"),
        ("msub( mo:∑ mi:i ) mo:( mi:x mo:)", "∑_i (x)"),
        ("mi:x mo::= mn:1", "x := 1"),
        ("mi:f mo:: mi:A mo:→ mi:B", "f: A → B"),
        ("mi:a mo:/ mi:b", "a/b"),
        ("mn:2 mi:sin mo:\u{2061} mi:x", "2 sin x"),
        ("mi:sin mo:\u{2061} mo:( mi:x mo:)", "sin(x)"),
        ("mi:sin mfrac( mi:x mn:2 )", "sin(x/2)"),
        ("mi:n mo:! mo:+ mn:1", "n! + 1"),
        ("mi:x mtext:_if_ mi:y mtext:. mi:z", "x if y.z"),
        ("mi:x mtext:for mi:y", "x for y"),
        (
            "mo:( mtext:for mi:x mo:, mtext:or mo:, mi:y mo:)",
            "(for x, or, y)",
        ),
        (
            "munderover( mo:∑ mrow( mi:n mo:= mn:1 ) mi:∞ ) mfrac( mn:1 mi:n )",
            "∑_(n=1)^∞ 1/n",
        ),
        ("mn:2 msub( mo:∑ mi:i ) msub( mi:a mi:i )", "2 ∑_i a_i"),
        (
            "munder( mo:lim mrow( mi:n mo:→ mi:∞ ) ) mi:n",
            "lim_(n→∞) n",
        ),
        ("mo:max mo:( mi:x mo:)", "max(x)"),
        ("mover( mi:x mo:^ ) mover( mi:v mo:→ )", "x\u{302}v\u{20d7}"),
        ("mover( mrow( mi:A mi:B ) mo:¯ )", "A\u{305}B\u{305}"),
        ("munder( munder( mi:x mo:⏟ ) mi:n )", "x_n"),
        ("mover( mi:A mi:B )", "A^B"),
        (
            "mi:x mspace.width=-1em( ) mi:y mspace.width=1em( ) mi:z",
            "xy z",
        ),
        ("mfenced.open=[( mi:a mi:b )", "[a, b)"),
        ("mphantom( mi:a ) mi:b", "b"),
        ("maction( mi:a mi:b )", "a"),
        ("semantics( mrow( mi:a ) annotation:TeX )", "a"),
    ]);
}

#[test]
fn tables_are_rows_of_a_matrix_or_equations_below_each_other() {
    let row = |cells: &str| format!("mtr( {cells} )");
    let table = format!(
        "mtable( {} {} )",
        row("mtd( mn:1 ) mtd( mn:2 )"),
        row("mtd( ) mtd( mo:= mn:4 )")
    );
    assert_written(&[(&format!("mo:( {table} mo:)"), "(1 2; = 4)")]);
    let html = |attributes: &str| {
        let table = markup(&format!("mrow( {table} )"));
        format!("so <math {attributes}>{table}</math> and")
    };
    assert_eq!(shown(&html("")), "so 1 2\n= 4 and");
    let text = shown(&html("display=block"));
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines[0], "so");
    assert!(lines[1].starts_with("   ") && lines[1].trim() == "1 2");
    assert!(lines[2].starts_with("   ") && lines[2].trim() == "= 4");
    assert_eq!(lines[3], "and");
    let numbered = "mtable( mlabeledtr( mtd( mtext:(1) ) mtd( mi:x mo:= mn:1 ) ) )";
    assert_written(&[(numbered, "x = 1")]);
}

#[test]
fn formulas_of_libraries_are_there_once() {
    let math = markup("mfrac( mn:1 mn:2 ) mo:+ mi:x");
    let katex = format!(
        "<style>.katex-mathml {{ position: absolute; clip: rect(1px,1px,1px,1px); width: 1px; height: 1px; overflow: hidden }}</style>\
        so <span class=katex><span class=katex-mathml><math display=block>{math}</math></span>\
        <span class=katex-html><span>1</span><span>2</span></span></span>, and <span class=katex-html>3</span>"
    );
    let text = shown(&katex);
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    assert_eq!(lines, ["so", "1/2 + x", ", and 3"]);
    let old = format!(
        "<style>mjx-assistive-mml {{ position: absolute !important; clip: rect(1px,1px,1px,1px); padding: 1px 0 0 !important; display: block !important; width: auto !important; overflow: hidden !important }}</style>\
        so <mjx-container><mjx-math data-latex=TeX>1 2</mjx-math><mjx-assistive-mml><math>{math}</math>\
        </mjx-assistive-mml></mjx-container>, and"
    );
    assert_eq!(shown(&old), "so 1/2 + x, and");
    let new = "so <mjx-container><mjx-math data-latex='\\frac 12'>1 2</mjx-math></mjx-container>, and \
        <mjx-container><mjx-math>3</mjx-math></mjx-container>";
    assert_eq!(shown(new), "so \\frac 12, and 3");
}

#[test]
fn pictures_of_formulas_are_text() {
    let picture = |attributes: &str| {
        shown(&format!(
            "so <img {attributes} style='width:32px;height:16px'>, and"
        ))
    };
    for (attributes, text) in [
        ("class=latex alt='\\zeta(s) = 0'", "\\zeta(s) = 0"),
        ("class=latex alt='{\\displaystyle {x}^{2}}'", "{x}^{2}"),
        (
            "class='a mwe-math-image' alt='\\displaystyle{ x^2 }'",
            "x^2",
        ),
        (
            "class=inlineFormula alt='\\displaystyles + \\{ 1 \\}'",
            "\\displaystyles + \\{ 1 \\}",
        ),
        ("class=numberedequation alt='\\[ x + y \\]'", "x + y"),
        ("class=math alt='{a\\} \\{b}'", "a\\} \\{b"),
        ("class=tex alt='\\(x + y\\)'", "x + y"),
        ("alt='$ x^2 + y $'", "x^2 + y"),
    ] {
        assert_eq!(picture(attributes), format!("so {text}, and"));
    }
    for attributes in [
        "class=flag alt='Flag of France'",
        "class=text alt='Flag of France'",
        "class=latex alt=' '",
        "class=latex",
        "class='latex hidden' alt='x^2 + y^2' hidden",
        "alt='$10 or more'",
    ] {
        let text = picture(attributes);
        let words: Vec<_> = text.split_whitespace().collect();
        assert_eq!(words, ["so", ",", "and"], "{attributes}");
    }
    // Nothing else could say what these show.
    for attributes in ["alt=♥", "class=latex alt='{}'"] {
        let html = format!("<img {attributes} style='width:160px;height:64px'>");
        assert_eq!(render(&html, 100).height(), 4, "{attributes}");
    }
    // It can be anywhere in a line, and wraps like the rest of it.
    let html = "<p style='width:80px'>The<a href=/a><img class=latex alt='a + b + c + d'></a>.</p>";
    assert_eq!(shown(html), "Thea + b +\nc + d.");
}
