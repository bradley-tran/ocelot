use crate::tests::{open, render};

/// What a page loads to draw its formulas, without saying what is around them.
const LIBRARY: &str = "<script src='https://cdn.example/mathjax@3/es5/tex-chtml.js'></script>";
/// The same, for pages that have single dollar signs around them.
const DOLLARS: &str = r#"<script>
    MathJax = {tex: {inlineMath: [['$', '$'], ["\\(", "\\)"]]}};
    // MathJax = {tex: {inlineMath: [['#', '#']]}};
</script>"#;

fn shown(html: &str) -> String {
    render(html, 60).to_text().trim_matches('\n').to_owned()
}

#[track_caller]
fn assert_shown(head: &str, cases: &[(&str, &str)]) {
    for (html, text) in cases {
        assert_eq!(shown(&format!("{head}<p>{html}")).trim(), *text, "{html}");
    }
}

#[test]
fn formulas_in_the_text_are_readable() {
    assert_shown(
        LIBRARY,
        &[
            (r"so \(\frac{a+b}{2}\), and", "so (a + b)/2, and"),
            ("the $x^{10}$ and $n$.", "the x^10 and n."),
            ("$SL_2$-orbits, ($k = pq$)", "SL_2-orbits, (k = pq)"),
            (r"CO$_2$, 2$\times$3, $\sim$5, $<$5", "CO_2, 2×3, ∼5, <5"),
            (r"the $n$th, $\bar{x}$s, $ \pi$", "the nth, x̅s, π"),
            (r"\(a &lt; b\) &amp; \(c\)", "a < b & c"),
            (r"$\text{if $x$ is}$ 1", "if x is 1"),
            (r"$\sqrt{2}$$x$", "√2x"),
            (r"a$<$ b, $x y$", "a< b, xy"),
            (r"a \(b<br>+ <wbr>c<!-- + d -->\) e", "a b + c e"),
            (r"<b>\(x</b> + y\)", r"\(x + y\)"),
            (r"$x% the first one", "$x% the first one"),
            ("$\\alpha + % the first one\ny$", "α + y"),
        ],
    );
}

#[test]
fn formulas_with_their_own_line_have_one() {
    let html = |formula: &str| shown(&format!("{LIBRARY}<p>so {formula}, and</p>"));
    let lines = |text: &str| -> Vec<_> {
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        lines.map(|line| line.trim().to_owned()).collect()
    };
    for formula in [
        "$$x^2$$",
        r"\[x^2\]",
        r"\begin{equation}x^2\end{equation}",
        "<span>$$x^2$$</span>",
        "$$x<br>^2$$",
    ] {
        let text = html(formula);
        assert_eq!(lines(&text), ["so", "x^2", ", and"], "{formula}");
        let line = text.lines().find(|line| line.contains("x^2")).unwrap();
        assert!(line.starts_with(&" ".repeat(20)), "{line:?}");
    }
}

#[test]
fn equations_below_each_other_line_up() {
    let html = |formula: &str| shown(&format!("{LIBRARY}so {formula}"));
    let indent = " ".repeat(23);
    assert_eq!(
        html(r"\begin{align}a + b &= b \\ &= c \tag{4}\end{align}, and"),
        format!("so\n{indent}a + b = b\n{indent}      = c   (4)\n, and")
    );
    let cases = [
        (
            r"\begin{aligned}a + b &= b & c &= 1 \\ &= c & d + e &= 2\end{aligned}",
            "a + b = b       c = 1\n      = c   d + e = 2",
        ),
        (
            r"\begin{eqnarray}a + b & = & b \\ & = & c\end{eqnarray}",
            "a + b = b\n      = c",
        ),
        (
            r"\begin{array}{l|r}a + b & 1 \\ c & 100\end{array}",
            "a + b     1\nc       100",
        ),
        (
            r"\begin{array}{cr}a + b & 1 \\ c & 10\end{array}",
            "a + b    1\n  c     10",
        ),
        (r"a + b &= b \\ &= c", "a + b = b\n      = c"),
        // Nothing to line up.
        (r"\begin{gather}a + b \\ c\end{gather}", "a + b\nc"),
        (r"\begin{aligned}a &= b & c\end{aligned}", "a = b c"),
    ];
    for (tex, text) in cases {
        let shown = html(&format!(r"\({tex}\) and"));
        let shown = shown.strip_prefix("so").unwrap().trim_start();
        let shown = shown.strip_suffix("and").unwrap().trim_end();
        assert_eq!(shown, text, "{tex}");
    }
    // A mark after them has no line of its own.
    let after = |rest: &str| {
        let text = html(&format!(r"\(a &= b \\ &= c\){rest}"));
        let lines = text.lines().skip(2).map(|line| line.trim().to_owned());
        lines.collect::<Vec<_>>()
    };
    assert_eq!(after(", and"), ["= c,", "and"]);
    assert_eq!(after("."), ["= c."]);
    assert_eq!(after(".5"), ["= c", ".5"]);
}

#[test]
fn what_is_not_known_stays_as_it_is() {
    assert_shown(
        LIBRARY,
        &[
            (r"$\foo{x}$ and $y$", r"$\foo{x}$ and y"),
            (r"\(\foo{x}\) \[\foo\]", r"\(\foo{x}\) \[\foo\]"),
            (
                r"\begin{foo}x\end{foo} \begin{x}",
                r"\begin{foo}x\end{foo} \begin{x}",
            ),
            (r"$$ $$ \( \) \(x $$x", r"$$ $$ \( \) \(x $$x"),
            (r"\\(x\\) \$x$", r"\\(x\\) \$x$"),
            (r"5 $ or \(\pi\) a$", "5 $ or π a$"),
        ],
    );
}

#[test]
fn amounts_of_money_are_no_formulas() {
    let cases = [
        "from $5 to $10",
        "$5/$10",
        "US$5, A$6",
        "$5 million or 6 million$",
        "$/€ to €/$",
        "5$/6$",
        "$HOME/$USER",
        "$ 5$",
        "$about 5$",
        "$n $ a",
    ];
    for head in [LIBRARY, ""] {
        assert_shown(head, &cases.map(|text| (text, text)));
    }
    let cases = ["pay $5 now or $ 10", "$10 off, or 5 to 10$"];
    assert_shown(DOLLARS, &cases.map(|text| (text, text)));
    assert_shown(DOLLARS, &[(r"\$5 and $ x$ #x#", "$5 and x #x#")]);
    assert_eq!(shown(&format!("{DOLLARS}$$x$$")).trim(), "x");
}

#[test]
fn without_a_library_only_tex_is_a_formula() {
    let cases = [
        "$x$ and $HOME$",
        r"\(foo\) \(\d+\) \[\S+\]",
        "$$x$$",
        r"C:\dir$ \\server\share$",
        r"\begin{foo}",
    ];
    for text in cases {
        assert_shown("", &[(text, text)]);
    }
    assert_shown("", &[("$latex n$ and $5", "n and $5")]);
    // One that is certain says something about the others.
    assert_shown("", &[(r"$n$, $\frac{n}{2}$", "n, n/2")]);
    assert_shown("", &[(r"\(n\), \(\frac{n}{2}\)", "n, n/2")]);
}

#[test]
fn code_and_what_the_page_leaves_out_stay_as_they_are() {
    let cases = [
        (r"<code>$\alpha$</code>", r"$\alpha$"),
        (r"<pre>$\alpha$</pre>", r"$\alpha$"),
        (
            r"<span class='a tex2jax_ignore'>$\alpha$ <i>$x$</i> <i class=tex2jax_process>$x$</i></span>",
            r"$\alpha$ $x$ x",
        ),
        (
            r"<span class=mathjax_ignore>$x$ <i class=math>\(x\)</i></span>",
            "$x$ x",
        ),
    ];
    assert_shown(LIBRARY, &cases);
}

#[test]
fn elements_can_say_that_they_are_formulas() {
    let cases = [
        ("<span class='math inline'>x^{10}</span> y", "x^10 y"),
        (r"<span class='math inline'>\(x\)</span> y", "x y"),
        ("<span class=arithmatex>$x$</span>", "x"),
        ("<math-renderer>$x$</math-renderer>", "x"),
        ("<span class=math>x^{10}</span>", "x^{10}"),
        ("<code class='language-math'>x^{10}</code>", "x^10"),
        (
            r"<pre><var>N</var> <var>10^{18}</var> <var>\vdots</var></pre>",
            "N 10^18 ⋮",
        ),
        ("<var>x_y</var> <var>{x}</var>", "x_y {x}"),
        ("<var>x^{10}</var> for $5$", "x^10 for $5$"),
    ];
    assert_shown("", &cases);
    let text = shown("so <span class='math display'>x^{10}</span>");
    assert!(
        text.ends_with(&format!("\n{}x^10", " ".repeat(28))),
        "{text}"
    );
}

#[test]
fn pages_can_have_their_own_marks() {
    let codeforces = r#"<script>MathJax.Hub.Config({tex2jax: {
        inlineMath: [['$$$','$$$']], displayMath: [['$$$$$$','$$$$$$']]}});</script>"#;
    assert_shown(
        codeforces,
        &[("$$$n$$$ for $5 and $6, or $x$", "n for $5 and $6, or $x$")],
    );
    let text = shown(&format!("{codeforces}so $$$$$$n$$$$$$ is"));
    assert_eq!(
        text.split_whitespace().collect::<Vec<_>>(),
        ["so", "n", "is"]
    );
    assert_eq!(text.lines().count(), 3);

    let start = r"<script src=katex.js onload='renderMathInElement(document.body, {
        delimiters: [{left: `$`, right: `$`, display: false}]})'></script>";
    assert_shown(start, &[("$ x$", "x")]);
    let katex = |sides: &str| {
        format!("<script>renderMathInElement(katex, {{delimiters: [{sides}]}})</script>")
    };
    let with = katex(
        r#"{left: "$", right: "$", display: false}, {"left": "@", "right": "@@", "display": false}"#,
    );
    assert_shown(&with, &[("$ x$ @y@@", "x y")]);
    let without = katex(r#"{left: "$$", right: "$$", display: !0}"#);
    assert_shown(&without, &[(r"$x$ \(y\)", "$x$ y")]);
    assert_eq!(shown(&format!("{without}so $$x$$")).lines().count(), 2);
}

#[test]
fn pages_can_have_their_own_commands() {
    let own = r##"<script>window.MathJax = {tex: {
        inlineMath: {'[+]': [['$', '$']]},
        macros: {
            // The numbers
            RR: "\\mathbb{R}", 'half': ['\\frac{#1}{2}', 1], /* a, b */
            opt: ["#1_{#2}", 2, "x"], "\\two": "#1#2", raw: String.raw`\alpha`,
            size: {a: "b"}, sum: "\\beta" + x, sums: ["\\beta" + x, 1], sign: '\u2297'
        }}}</script>"##;
    assert_shown(
        own,
        &[
            (r"$\RR$, $\half{n}$, $\half n$, $\raw b$", "ℝ, n/2, n/2, αb"),
            (r"$\opt{n}$, $\opt[y]{n}$, $\two{x}\RR$", "x_n, y_n, xℝ"),
            (r"$a\sum b$ $\sums$", r"a ∑ b $\sums$"),
            ("$ x$", "x"),
            (r"$a\sign b$ $\size$ $\a$", r"a ⊗ b $\size$ $\a$"),
        ],
    );
}

#[test]
fn formulas_can_have_commands_for_the_ones_after_them() {
    let cases = [
        (r"\(\N\) \(\newcommand{\N}{\mathbf N}\N\) \(\N\)", "ℕ 𝐍 𝐍"),
        (
            r"\(\newcommand\f[2][x]{#1^{#2}} \f3\), \(\f[y]3\)",
            "x^3, y^3",
        ),
        (r"\(\def\p#1#2{#2#1}\p a{bc}d\)", "bcad"),
        (r"\(\def\v{\mathbf}\v x\)", "𝐱"),
        (r"\(\def\v#1{\mathbf#1}\v{x}\)", "𝐱"),
        (r"\(\def\v#1{\text{pre#1}}\v{fix}\)", "prefix"),
        (r"\(\newcommand{\size}[1]{\##1}\size{A}\)", "#A"),
        (r"\(\DeclareMathOperator{\tr}{tr}\tr A\)", "tr A"),
        (
            r"\(\DeclareMathOperator*{\best}{best}\best_x |A|\)",
            "best_x |A|",
        ),
        (r"\(\let\eps=\varepsilon \eps\)", "ε"),
        (
            r"\(\let\old\phi \let\phi\varphi \let\varphi\old \phi\varphi\)",
            "φϕ",
        ),
        (r"\(\renewcommand{\epsilon}{\varepsilon}\epsilon\)", "ε"),
        (r"\(\providecommand{\x}{1}\providecommand{\x}{2}\x\)", "1"),
        // These never end.
        (
            r"\(\def\a{\a}\a\) \(\def\b#1{\b{#1#1}}\b{12}\)",
            r"\(\def\a{\a}\a\) \(\def\b#1{\b{#1#1}}\b{12}\)",
        ),
        // Something is missing here.
        (r"\(\def\a#1{#1}{\a}\)", r"\(\def\a#1{#1}{\a}\)"),
    ];
    assert_shown(LIBRARY, &cases);
}

#[test]
fn text_can_name_equations() {
    let text = shown(&format!(
        r"{LIBRARY}<p>See \ref{{a}}, <i>\eqref{{b}}</i>, \ref{{c}} \$$$x \label{{a}}$$ $$y \tag{{2}} \label{{b}}$$
        $$z\label{{d}} \eqref{{b}}$$"
    ));
    let lines: Vec<_> = text.lines().filter(|line| !line.is_empty()).collect();
    let lines: Vec<_> = lines.iter().map(|line| line.trim()).collect();
    assert_eq!(
        lines,
        [r"See a, (2), \ref{c} \$", "x   (a)", "y   (2)", "z(2)"]
    );
    assert_shown("", &[(r"\ref{a} \label{a} $n$", r"\ref{a} \label{a} $n$")]);
    assert_shown(LIBRARY, &[(r"\ref{a} \label{a}", r"a \label{a}")]);
    assert_shown(LIBRARY, &[(r"\ref{a} \(x \label{a}\tag{3}\)", "3 x   (3)")]);
}

#[test]
fn scripts_can_be_formulas() {
    let html = r"<p>so <span class=MathJax_Preview>[math]</span><script type='math/tex'>% <![CDATA[
        a < b %]]></script> and <script type='math/tex'>\foo</script></p>
        <script type='math/tex; mode=display'>c</script>";
    let text = shown(html);
    assert!(text.starts_with("so a < b and \\foo\n"), "{text}");
    assert!(text.ends_with(&format!("{}c", " ".repeat(29))), "{text}");
    let html =
        r"<p>so <span class=MathJax_Preview>[math]</span><script type='math/tex'>\foo</script>";
    assert_eq!(shown(html), "so [math]");
    let html = r"<p>so <span class=MathJax_Preview></span><script type='math/tex'>\foo</script>";
    assert_eq!(shown(html), r"so \foo");
}

#[test]
fn titles_can_have_formulas() {
    let title = |title: &str| open(&format!("<title>{title}</title>{LIBRARY}"), 40).title;
    assert_eq!(title(r"On $\mathcal{H}$-spaces"), "On ℋ-spaces");
    assert_eq!(title("On $$x^{10}$$, or $5"), "On x^10, or $5");
    let title = format!(r"<title>\$5 for $x$ or \$6</title>{DOLLARS}");
    assert_eq!(open(&title, 40).title, "$5 for x or $6");
}
