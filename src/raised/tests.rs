use crate::tests::render;

/// Shows a line in which `{2}` is raised and `[2]` is lowered.
#[track_caller]
fn assert_shown(cases: &[(&str, &str)]) {
    for (line, text) in cases {
        let html = line
            .replace('{', "<sup>")
            .replace('}', "</sup>")
            .replace('[', "<sub>")
            .replace(']', "</sub>");
        let shown = render(&format!("<p>{html}</p>"), 100).to_text();
        assert_eq!(shown.trim(), *text, "{line}");
    }
}

#[test]
fn powers_are_not_part_of_a_number() {
    assert_shown(&[
        ("9.87 × 10{2} m", "9.87 × 10^2 m"),
        ("7.51 × 10{−9}", "7.51 × 10^−9"),
        ("2{136,279,841} − 1", "2^136,279,841 − 1"),
        ("10{2}3", "10^2 3"),
        ("m{3}, s{-1} and km{2}/s", "m^3, s^-1 and km^2/s"),
        ("(a + b){2}", "(a + b)^2"),
        ("SO[4]{2−} and [SO4]{4−}", "SO4^2− and SO4^4−"),
        (
            "x{n} + 2{n} + (x){n} + e{x} + e{iπ}",
            "x^n + 2^n + (x)^n + e^x + e^(iπ)",
        ),
        ("A{T}, R{n}, 2{m}, e{a}", "A^T, R^n, 2^m, e^a"),
        ("(x){2}Y, Δ{2} + 1", "(x)^2Y, Δ^2 + 1"),
        ("2{n+1} = 2{n − 1}", "2^(n+1) = 2^(n − 1)"),
        ("2{2{n}} + 1", "2^(2^n) + 1"),
        ("<a href=/a>10{7}</a>", "10^7"),
        ("10<b>{7}</b>", "10^7"),
        ("<i>x</i>{2}", "x^2"),
    ]);
}

#[test]
fn notes_and_endings_stay_apart_from_words() {
    assert_shown(&[
        (
            "three years{3} and more.{4} Then{5,6}",
            "three years^3 and more.^4 Then^5,6",
        ),
        ("in 2019{<a href=#a>3</a>}", "in 2019^3"),
        ("text{<a href=#a>&#91;12&#93;</a>}", "text[12]"),
        ("text{<a href=#a>&#91;a&#93;</a>}{: 14}", "text[a]: 14"),
        ("17{th}, 2{e}, 1{er}, 3{a}", "17th, 2e, 1er, 3a"),
        ("XIX{e} siècle, I{er}, V{e}", "XIXe siècle, Ier, Ve"),
        ("n{o} 3, M{lle}", "no 3, Mlle"),
        (
            "name{a}, name{†}, Name{TM}, Anna{a,b}",
            "namea, name†, NameTM, Annaa,b",
        ),
        ("OH{−} and H[3]O{+}", "OH− and H3O+"),
        ("so{ (key)}", "so (key)"),
        ("{1}2020 and {14}C", "1 2020 and 14C"),
        ("δ{13}C, {16}O(n,{3}He){14}C", "δ13C, 16O(n,3He)14C"),
        ("one,{3} Two", "one,^3 Two"),
        ("Done.\n{2} More", "Done. 2 More"),
        ("23{h} 56{m} 4{s}, −2,94{m}", "23h 56m 4s, −2,94m"),
        ("more {n+1}", "more n+1"),
        ("“{2}", "“2"),
        ("a{ }b{}c", "a bc"),
    ]);
}

#[test]
fn indices_are_not_part_of_a_number() {
    assert_shown(&[
        ("H[2]O, Fe[2]O[3], (NH[4])[2]", "H2O, Fe2O3, (NH4)2"),
        ("1010[2] = 10[10], 1001[b]", "1010_2 = 10_10, 1001_b"),
        ("CO[2]400", "CO2 400"),
        ("{14}[7]N", "14_7N"),
        ("x[n], T[max], log[b] x, pK[s]", "x_n, T_max, log_b x, pKs"),
        ("Δ[f]H", "Δ_f H"),
        (
            "a[n+1], a[i,j], t[1/2], x[−1]",
            "a_(n+1), a_(i,j), t_(1/2), x_(−1)",
        ),
        ("a[n]{2}, (x)[n+1]", "a_n^2, (x)_(n+1)"),
        ("a[with many words]", "awith many words"),
    ]);
}

#[test]
fn fractions_are_not_part_of_a_number() {
    assert_shown(&[
        ("1{1}⁄[2] cups", "1 1⁄2 cups"),
        ("{1}⁄[2] cup ({1}⁄[2])", "1⁄2 cup (1⁄2)"),
        ("a {1}⁄[2]3", "a 1⁄2 3"),
        (
            "1<span style='position:absolute;left:-800px'>+</span>{1}⁄[2]",
            "1 1⁄2",
        ),
    ]);
}

#[test]
fn only_what_is_beside_it_counts() {
    assert_shown(&[
        ("10<br>{2}", "10\n2"),
        ("one,{3}<br>Two", "one,^3\nTwo"),
        (
            "10<span style='position:absolute;left:80px'>10{3}</span>{2}",
            "10^2      10^3",
        ),
        (
            "10<span style='float:left'>10{3}&nbsp;</span>{2}",
            "10^3 10^2",
        ),
        ("10\u{200b}{2}", "10^2"),
        ("10<span style='display:none'>.</span>{2}", "10^2"),
        ("10<span style='display:inline-block'></span>{2}", "102"),
    ]);
}
