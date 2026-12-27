use super::tex;
use crate::tests::{open, render};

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
        ("mfrac( msqrt( mi:x ) mn:2 )", "√x/2"),
        ("mfrac( mn:1 mrow( mo:| mi:x mo:| ) )", "1/|x|"),
        (
            "mfrac( mrow( mo:| mi:x mo:| mi:y mo:| mi:z mo:| ) mn:2 )",
            "|x|y|z|/2",
        ),
        ("msqrt( mo:| mi:x mo:| mi:y mo:| mi:z mo:| )", "√(|x|y|z|)"),
        (
            "mfrac( mrow( mi:a mo:( mi:b mo:+ mi:c mo:) ) mn:2 )",
            "a(b + c)/2",
        ),
        (
            "mfrac( mrow( mo:( mi:b mo:+ mi:c msup( mo:) mn:2 ) mi:a ) mn:2 )",
            "(b + c)^2 a/2",
        ),
        (
            "mfrac( mn:1 mrow( mo:( mi:b mo:+ mi:c msup( mo:) mn:2 ) ) )",
            "1/(b + c)^2",
        ),
        (
            "mfrac( mn:1 msup( mrow( mo:| mi:b mo:| ) mn:2 ) )",
            "1/|b|^2",
        ),
        (
            "mfrac( mi:a mi:c ) msup( mrow( mo:| mi:b mo:| ) mn:2 )",
            "(a/c)|b|^2",
        ),
        (
            "mover( mrow( mi:f mo:( mi:x mo:) ) mo:→ )",
            "f\u{20d7}(\u{20d7}x\u{20d7})\u{20d7}",
        ),
        (
            "mfrac( mrow( mi:a mo:( mi:b mo:) mo:+ mi:c ) mn:2 )",
            "(a(b) + c)/2",
        ),
        ("mfrac( mrow( mo:{ mi:b mo:+ mi:c ) mn:2 )", "({b + c)/2"),
        ("msub( mi:f msub( mrow( ) mi:x ) )", "f_(_x)"),
        ("msub( mrow( mi:f mo:( mi:x mo:) mo:| ) mn:0 )", "f(x)|_0"),
        ("msup( mrow( mo:| mi:x mo:| ) mn:2 )", "|x|^2"),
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
        ("mi:N mspace( ) mo:| mi:x mo:|", "N |x|"),
        ("mi:N mspace( ) mo:| mspace( ) mi:x", "N | x"),
        ("mo:| mi:x mspace( ) mo:| mi:y", "|x|y"),
        ("mi:p mo:∣ mi:q", "p ∣ q"),
        ("mi:A mo:≍ mo:, mi:b", "A ≍, b"),
        ("mfrac( mi:a mi:b ) mi:.", "a/b."),
        ("mi:a mo:, mo:. mo:. mo:. mo:, mi:b", "a, ..., b"),
        ("mi:a mo:, mo:... mo:, mi:b", "a, ..., b"),
        ("munder( mo:lim_sup mi:x ) mi:y", "lim sup_x y"),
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
            "xy   z",
        ),
        (
            "mi:x mo:, mspace.width=2em( ) mi:y mspace.width=0.2em( ) mi:z",
            "x,   y z",
        ),
        ("mi:log mo:| mi:x mo:| mo:+ mi:y", "log|x| + y"),
        ("mi:log mspace( ) mo:| mi:x mo:|", "log |x|"),
        ("mfenced.open=[( mi:a mi:b )", "[a, b)"),
        ("mphantom( mi:a ) mi:b", "b"),
        ("maction( mi:a mi:b )", "a"),
        ("semantics( mrow( mi:a ) annotation:TeX )", "a"),
        (
            "semantics( mtable( mtr( mtd( mi:a ) ) mtr( mtd( ) ) mtr( mtd( mi:b ) ) ) annotation:TeX )",
            "a\nb",
        ),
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
    assert_eq!(shown(&html("")), "so\n1    2\n    = 4\nand");
    let indent = " ".repeat(47);
    assert_eq!(
        shown(&html("display=block")),
        format!("so\n{indent}1    2\n{indent}    = 4\nand")
    );
    let numbered = "mtable( mlabeledtr( mtd( mtext:(1) ) mtd( mi:x mo:= mn:1 ) ) )";
    assert_written(&[(numbered, "x = 1")]);
}

/// Two equations with something else that says on which side their cells are.
fn equations(table: &str, row: &str, [left, right]: [&str; 2]) -> String {
    let row = |cells: [&str; 2]| {
        let [first, second] = cells.map(markup);
        format!("<mtr {row}><mtd {left}>{first}</mtd><mtd {right}>{second}</mtd></mtr>")
    };
    let rows = [
        row(["mi:x mo:+ mi:y", "mo:= mn:1"]),
        row(["mi:z", "mo:< mn:22"]),
    ];
    format!("<math><mtable {table}>{}</mtable></math>", rows.concat())
}

#[test]
fn equations_line_up() {
    let lined_up = "x + y = 1\n    z < 22";
    for (table, row, cells) in [
        ("columnalign='right left'", "", ["", ""]),
        ("columnalign=left", "columnalign='right left'", ["", ""]),
        ("", "", ["columnalign=right", "columnalign=left"]),
        (
            "",
            "",
            [
                "style='text-align: right'",
                "style='padding: 0; text-align:left;'",
            ],
        ),
        (
            "",
            "",
            [
                "class='mwe-math-columnalign-r'",
                "class='x mwe-math-columnalign-l'",
            ],
        ),
        ("", "", ["class=tml-right", "class=tml-left"]),
    ] {
        assert_eq!(
            shown(&equations(table, row, cells)),
            lined_up,
            "{table} {row} {cells:?}"
        );
    }
    // With an older KaTeX, only the TeX says it.
    let with_tex = |tex: &str| {
        let equations = equations("", "", ["", ""]);
        let table = equations.replace("<math>", "<math><semantics>");
        let tex = format!(
            r"<annotation encoding='application/x-other'>\begin{{array}}{{ll}}</annotation>
            <annotation encoding='application/x-tex'>{tex}</annotation></semantics>"
        );
        shown(&table.replace("</math>", &format!("{tex}</math>")))
    };
    assert_eq!(
        with_tex(r"\begin{aligned}x + y &amp;= 1\foo\end{aligned}"),
        lined_up
    );
    assert_eq!(with_tex(r"\begin{array}[t]{r|l}x"), lined_up);
    assert_eq!(with_tex(r"\begin{alignedat}{2}x"), lined_up);
    assert_eq!(with_tex("x"), "x + y    = 1\n  z     < 22");
    // The last side is for the others as well.
    let text = shown(&equations("columnalign=right", "", ["", ""]));
    assert_eq!(text, "x + y    = 1\n    z   < 22");
    let text = shown(&equations("", "", ["", ""]));
    assert_eq!(text, "x + y    = 1\n  z     < 22");
}

#[test]
fn only_the_equations_are_shown() {
    let cells = "mtd( ) mtd( mi:a mo:+ mi:b ) mtd( mo:= mi:c ) mtd( )";
    let table = format!(
        "mtable.columnalign=left_right_left( mlabeledtr( mtd( mtext:(1) ) {cells} ) mlabeledtr( mtd( ) {cells} ) )"
    );
    let table = markup(&table).replace("left_right_left", "'left right left'");
    let html = format!(
        "<style>
            mtd {{ display: table-cell; padding: 20px; width: 300px }}
            math {{ display: inline-block }}
        </style>\
        <math><semantics><mstyle><mrow>{table}</mrow></mstyle><annotation>TeX</annotation></semantics></math>"
    );
    assert_eq!(shown(&html), "a + b = c\na + b = c");
    let html = format!("so {html}, and").replace("</style>", "</style>so ");
    assert_eq!(shown(&html[3..]), "so\na + b = c\na + b = c\n, and");
    // One row is a part of its sentence.
    let row = markup("mtr( mtd( mi:a ) mtd( mo:= mi:b ) )");
    let html = format!("so <math><mtable>{row}</mtable></math>, and");
    assert_eq!(shown(&html), "so a = b, and");
}

#[test]
fn equations_line_up_if_there_is_space() {
    let html = |first: &str| {
        let row = |first: &str, second: &str| {
            markup(&format!(
                "mtr( mtd( mi:{first} ) mtd( mo:= mtext:{second} ) )"
            ))
        };
        let rows = row(first, "one_two_three_four_five_six") + &row("a", "b");
        format!("<math><mtable columnalign='right left'>{rows}</mtable></math>")
    };
    let lines = |html: &str, cols: usize| -> Vec<String> {
        let text = render(html, cols).to_text();
        let lines = text.lines().filter(|line| !line.is_empty());
        lines
            .map(|line| line.trim_end().replace('\u{a0}', " "))
            .collect()
    };
    assert_eq!(
        lines(&html("abcdef"), 40),
        ["abcdef = one two three four five six", "     a = b"]
    );
    assert_eq!(
        lines(&html("abcdef"), 25),
        [
            "abcdef = one two three",
            "       four five six",
            "     a = b"
        ]
    );
    // Only the last column can go on in the next line.
    let words = ["abc"; 9].join(" ");
    let spaced = html("abcdef").replace("abcdef", &words);
    let wrapped = lines(&spaced, 60);
    assert!(
        wrapped[0].starts_with(&format!("{words} = one")),
        "{wrapped:#?}"
    );
    // Without enough space for the second column, they are lines of text.
    let long = lines(&html(&"a".repeat(75)), 100);
    assert_eq!(long.last().unwrap(), "a = b");
    assert_eq!(
        lines(&html("abcdefghijklm"), 25),
        ["abcdefghijklm = one two", "three four five six", "a = b"]
    );
    // Here, the other columns need all of it with their gaps.
    for (sides, width) in [("right left ", 8 + 4 + 3 * 3), ("center ", 8 + 7 * 3)] {
        let row = markup("mtr( mtd( mi:a ) mtd( mi:b ) mtd( mi:c ) mtd( mi:d ) )");
        let row = row.replace("<mtr >", "").replace("</mtr>", "");
        let row = format!("<mtr>{row}{row}</mtr>");
        let sides = sides.repeat(4);
        let html = format!("<math><mtable columnalign='{sides}'>{row}{row}</mtable></math>");
        let gaps = |cols| lines(&html, cols)[0].matches("   ").count();
        assert_eq!((gaps(width - 1), gaps(width) > 2), (0, true), "{sides}");
    }
    let mut page = open(&html("abcdefghijklm"), 25);
    page.refit(60, 40, 0).unwrap();
    let text = page.painting.grid.to_text();
    assert!(text.contains("\n            a = b"), "{text}");
    page.refit(25, 40, 0).unwrap();
    let text = page.painting.grid.to_text();
    assert!(text.contains("\na = b"), "{text}");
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
    // The second version of MathJax.
    let older = format!(
        "<style>.MJX_Assistive_MathML {{ position: absolute !important; clip: rect(1px,1px,1px,1px); padding: 1px 0 0 !important; height: 1px !important; width: 1px !important; overflow: hidden !important; display: block !important }}</style>\
        so <span data-mathml=MathML><nobr>1 2</nobr><span class=MJX_Assistive_MathML><math>{math}</math></span></span>, and \
        <span data-mathml=MathML><nobr>3</nobr></span>"
    );
    assert_eq!(shown(&older), "so 1/2 + x, and 3");
    let new = "so <mjx-container><mjx-math data-latex='\\frac 12'>1 2</mjx-math></mjx-container>, and \
        <mjx-container><mjx-math>3</mjx-math></mjx-container>";
    assert_eq!(shown(new), "so 1/2, and 3");
}

#[test]
fn pictures_of_formulas_are_text() {
    let picture = |attributes: &str| {
        shown(&format!(
            "so <img {attributes} style='width:32px;height:16px'>, and"
        ))
    };
    for (attributes, text) in [
        ("class=latex alt='\\zeta(s) = 0'", "ζ(s) = 0"),
        ("class=latex alt='{\\displaystyle {x}^{n+1}}'", "x^(n+1)"),
        (
            "class='a mwe-math-image' alt='\\displaystyle{ x^2 }'",
            "x^2",
        ),
        (
            "class=inlineFormula alt='\\displaystyles + \\{ 1 \\}'",
            "\\displaystyles + \\{ 1 \\}",
        ),
        ("class=numberedequation alt='\\[ x + y \\]'", "x + y"),
        ("class=math alt='{a\\} \\{b}'", "a}{b"),
        ("class=math alt='{a'", "{a"),
        (
            "class=math alt='sum_(n=1)^(infty)1/n'",
            "sum_(n=1)^(infty)1/n",
        ),
        ("class=math alt='mu in U_{211d}'", "mu in U_{211d}"),
        ("class=math alt='span{a,0<b}'", "span{a,0<b}"),
        ("class=math alt='sigma ^{2} = 4'", "sigma^2 = 4"),
        ("alt='\\frac{a}{b}'", "a/b"),
        ("alt='\\alpha\\\\\\beta'", "α\nβ"),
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
        "alt='C:\\alpha\\Users'",
        "alt='one \\ two'",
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

#[track_caller]
fn assert_tex(cases: &[(&str, &str)]) {
    for (tex, text) in cases {
        assert_eq!(tex::written(tex).as_deref(), Some(*text), "{tex}");
    }
}

#[test]
fn tex_is_the_same_as_other_formulas() {
    assert_tex(&[
        (
            r"\frac{a+b}{2} + \dfrac12 + \tfrac{1}{x^2}",
            "(a + b)/2 + 1/2 + 1/x^2",
        ),
        (
            r"{a+1 \over b} {n \choose k} {a \atop b}",
            "((a + 1)/b)(n; k)a; b",
        ),
        (
            r"\binom{n}{k}, x^{n+1}_i, x^12, x_\alpha",
            "(n; k), x_i^(n+1), x^1 2, x_α",
        ),
        (r"{ab}^2 {}^{14}C a_{b_c}", "(ab)^2^14 Ca_(b_c)"),
        (r"\sqrt2 \sqrt[3]{x+1} \sqrt[n]{x}", "√2 ∛(x + 1)x^(1/n)"),
        (
            r"f'(x) + f''_1{}^2 + 90^\circ + f^* + {}^\circ C",
            "f′(x) + f″_1^2 + 90° + f∗ + °C",
        ),
        (
            r"\sum\limits_{n=1}^\infty \int_0^1 x \, dx",
            "∑_(n=1)^∞ ∫_0^1 x dx",
        ),
        (
            r"2 \sin x + \log_b(x) + \max_i a_i + \limsup x",
            "2 sin x + log_b(x) + max_i a_i + lim sup x",
        ),
        (
            r"\operatorname{Hom}(A,B) \operatorname*{arg\,max}_x f",
            "Hom(A, B) arg max_x f",
        ),
        (r"\mathrm{PSL}(2) \mathrm d x {\rm ab} c", "PSL(2)dx ab c"),
        (
            r"x \text{ if } y \mbox{or $z^{n+1}$ 5\% \} {c}}",
            "x if y or z^(n+1) 5% } c",
        ),
        (
            r"3.14 \cdot 1,000{,}000 \cdot .5 + 1234,567.",
            "3.14 ⋅ 1,000,000 ⋅ .5 + 1234, 567.",
        ),
        (r"a-b*c~d := e", "a − b ∗ c d := e"),
        (r"^\circ C, ..., x^{3.14}", "°C, …, x^3.14"),
        (r"a \not= b \not\in C \not\sim d", "a ≠ b ∉ C ≁ d"),
        (r"a \pmod n, a \bmod n", "a (mod n), a mod n"),
        (
            r"A \stackrel{f}{\to} B \xrightarrow[a]{b+c} C \underset{x}{\max} y",
            "A →^f B →_a^(b+c) C max_x y",
        ),
        (
            r"\bar x \hat{y} \overline{ab} \vec v \underline{z} \underbrace{c}_n",
            "x̅y\u{302}a̅b̅v⃗z̲c_n",
        ),
        (
            r"\color{red} a \textcolor{blue}{b} \label{e:1} \vphantom| c \hspace{1em} d",
            "abc d",
        ),
        (r"\Gamma\backslash G \# \{x\}", "Γ\\G#{x}"),
    ]);
}

#[test]
fn tex_has_letters_in_other_styles() {
    assert_tex(&[
        (
            r"\mathbb{R}^n \mathbb{CP}^2 \mathbb E \mathbb{1}",
            "ℝ^n ℂℙ^2 𝔼𝟙",
        ),
        (
            r"\mathbf{x}_1 \boldsymbol{\sigma\Omega} \mathbf{0}+",
            "𝐱_1 𝛔𝛀𝟎 +",
        ),
        (
            r"\mathcal{FAo} \mathfrak{gC} {\cal L} {\bf v} w \mathcal{\alpha}",
            "ℱ𝒜ℴ 𝔤ℭ ℒ𝐯wα",
        ),
    ]);
    // Every letter has a character of its own.
    for command in ["mathbb", "mathbf", "mathcal", "mathfrak"] {
        let letters: String = ('A'..='Z').chain('a'..='z').collect();
        let text = tex::written(&format!("\\{command}{{{letters}}}")).unwrap();
        let characters: std::collections::HashSet<_> = text.chars().collect();
        assert_eq!(characters.len(), 52, "{command}");
        assert!(text.chars().all(|c| c.is_alphabetic() && !c.is_ascii()));
    }
}

#[test]
fn tex_has_parentheses_of_all_sizes() {
    assert_tex(&[
        (
            r"\left( \frac{a}{b} \right)^2 \left. f(x) \right|_0 + \left|x\right|^2",
            "(a/b)^2 f(x)|_0 + |x|^2",
        ),
        (
            r"\left\{ x \,\middle|\, y \right\} \left< a, b \right>",
            "{x | y}⟨a, b⟩",
        ),
        (
            r"\bigl( x \bigr) \Big| y \Big| \biggl| z \biggr|",
            "(x)|y||z|",
        ),
        (
            r"\lvert x \rvert + \|y\| + \lfloor z \rfloor",
            "|x| + ‖y‖ + ⌊z⌋",
        ),
        (r"[0,1) \frac{1}{\left|x\right|}", "[0, 1)(1/|x|)"),
    ]);
}

#[test]
fn tex_can_name_signs_and_numbers() {
    assert_tex(&[
        (r"x \unicode{x2297} \unicode{945}", "x ⊗ α"),
        (r"a = b \tag{2.1}", "a = b \u{a0} (2.1)"),
        (r"a = b \label{x} \tag*{A}", "a = b \u{a0} A"),
        (r"\eqref{x} \ref{y}", "(x)y"),
        (r"x = $3.25", "x = $3.25"),
        (r"a\kern2pt b\mkern-1.5mu c \mskip 3mu d", "a bc d"),
        (r"{\small x} \textup{E}", "x E"),
        (
            r"a = b \quad\text{if } c, \qquad d",
            "a = b \u{a0} if c, \u{a0} d",
        ),
        (r"x^{a \quad b}", "x^(a b)"),
        (
            r"\cancel{\bar{x} y + 1}",
            "x\u{338}\u{305}y\u{338} +\u{338} 1\u{338}",
        ),
        (r"\log|\det A|", "log|det A|"),
        (r"\log\big|x\big| \sin|x|", "log|x|sin|x|"),
        (
            r"\frac{\cancel{ab}}{\cancelto{0}{c}}",
            "a\u{338}b\u{338}/(c\u{338} → 0)",
        ),
        (
            r"\ce{2H2 + O2 <=> 2H2O} \; \ce{SO4^{2-}}, \ce{A -> B}",
            "2H2 + O2 ⇌ 2H2O SO4^2-, A → B",
        ),
    ]);
}

#[test]
fn tex_can_have_rows() {
    assert_tex(&[
        (
            "\\begin{align*}\na &= b \\\\[2pt]\n &= c \\\\\n\\end{align*}",
            "a = b\n= c",
        ),
        (r"a \\ b", "a\nb"),
        (r"\begin{matrix} a \\ b \end{matrix}, c", "a; b, c"),
        (r"\begin{matrix} a \\ b \end{matrix} .", "a\nb."),
        (
            r"\begin{split} a \\ b \end{split},\tag{1}",
            "a\nb, \u{a0} (1)",
        ),
        (
            r"\begin{split} a \\ b \end{split}\tag{1}",
            "a\nb \u{a0} (1)",
        ),
        (r"\begin{split} a \\ b \end{split}\label{x}", "a\nb"),
        (
            r"\begin{array}{cc} a & b \\ \hline c & d \end{array}",
            "a b\nc d",
        ),
        (r"\begin{alignat}{2} a &= b \end{alignat}", "a = b"),
        (
            r"A = \begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}",
            "A = (1 2; 3 4)",
        ),
        (
            r"\begin{bmatrix} 1 \end{bmatrix} \begin{vmatrix} 2 \end{vmatrix}",
            "[1]|2|",
        ),
        (
            r"\begin{cases} x & y > 0 \\ 0 & \text{otherwise} \end{cases}",
            "{x \u{a0} y > 0; 0 \u{a0} otherwise",
        ),
        (r"\sum_{\substack{p \le x \\ q}} p", "∑_(p≤x; q) p"),
    ]);
}

#[test]
fn tex_that_is_not_known_stays() {
    let deep = |count: usize| format!("{}x{}", "{".repeat(count), "}".repeat(count));
    let commands = |count: usize| format!("{}x", "\\sqrt".repeat(count));
    let over = |count: usize| "a \\over ".repeat(count) + "b";
    assert!(tex::written(&deep(30)).is_some());
    for tex in [
        r"\newcommand{x}",
        r"\frac{a}",
        r"\frac{a",
        r"a}",
        r"a & b \end{align}",
        r"\left( a",
        r"\begin{align} a \end{array}",
        r"\begin{tikzpicture} a \end{tikzpicture}",
        r"x^",
        r"a \",
        r"50 % b",
        r"$x",
        r"\ce{A ->[\Delta] B}",
        r"\unicode{x}",
        r"\text{\foo}",
        &deep(100_000),
        &commands(100_000),
        &over(100_000),
    ] {
        assert_eq!(tex::written(tex), None, "{:.40}", tex);
    }
}
