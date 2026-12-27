//! Reads formulas in TeX, which is what most pages have as the text for pictures of formulas.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::commands::{braced, command};
use super::{
    Bond, GAP, Kind, Rows, Side, Term, fraction, join, lines, one_above_the_other, root,
    split_base, token, with_scripts, words,
};
use crate::cell_font::char_width;

/// Commands that stand for a sign or a letter.
const SIGNS: &str = "
    alpha α beta β gamma γ delta δ epsilon ϵ varepsilon ε zeta ζ eta η theta θ vartheta ϑ iota ι kappa κ
    varkappa ϰ lambda λ mu μ nu ν xi ξ omicron ο pi π varpi ϖ rho ρ varrho ϱ sigma σ varsigma ς tau τ
    upsilon υ phi ϕ varphi φ chi χ psi ψ omega ω digamma ϝ
    Alpha Α Beta Β Epsilon Ε Zeta Ζ Eta Η Iota Ι Kappa Κ Mu Μ Nu Ν Rho Ρ Tau Τ Chi Χ
    Gamma Γ Delta Δ Theta Θ Lambda Λ Xi Ξ Pi Π Sigma Σ Upsilon Υ Phi Φ Psi Ψ Omega Ω
    R ℝ N ℕ Z ℤ Q ℚ C ℂ Complex ℂ aleph ℵ beth ℶ hbar ℏ hslash ℏ ell ℓ imath ı jmath ȷ wp ℘ Re ℜ Im ℑ
    partial ∂ nabla ∇ infty ∞ infin ∞ emptyset ∅ varnothing ∅ forall ∀ exists ∃ nexists ∄ neg ¬ lnot ¬ top ⊤ bot ⊥
    angle ∠ measuredangle ∡ triangle △ square □ Box □ blacksquare ■ Diamond ◊ diamond ⋄ prime ′ surd √
    flat ♭ natural ♮ sharp ♯ clubsuit ♣ diamondsuit ♢ heartsuit ♡ spadesuit ♠ checkmark ✓ dagger † ddagger ‡
    ldots … dots … dotsc … dotso … cdots ⋯ dotsb ⋯ dotsm ⋯ dotsi ⋯ vdots ⋮ ddots ⋱ S § P ¶ pounds £ degree °
    pm ± mp ∓ times × div ÷ cdot ⋅ centerdot ⋅ ast ∗ star ⋆ bigstar ★ circ ∘ bullet ∙ cap ∩ cup ∪ uplus ⊎
    sqcap ⊓ sqcup ⊔ vee ∨ lor ∨ wedge ∧ land ∧ setminus ∖ smallsetminus ∖ backslash \\ oplus ⊕ ominus ⊖
    otimes ⊗ oslash ⊘ odot ⊙ boxplus ⊞ boxtimes ⊠ wr ≀ amalg ⨿ ltimes ⋉ rtimes ⋊ curlyvee ⋎ curlywedge ⋏
    le ≤ leq ≤ leqslant ⩽ ge ≥ geq ≥ geqslant ⩾ lt < gt > ll ≪ gg ≫ lll ⋘ ggg ⋙ ne ≠ neq ≠ equiv ≡
    sim ∼ simeq ≃ approx ≈ approxeq ≊ cong ≅ asymp ≍ doteq ≐ propto ∝ varpropto ∝ prec ≺ succ ≻ preceq ⪯
    succeq ⪰ lesssim ≲ gtrsim ≳ triangleq ≜ coloneqq ≔ in ∈ ni ∋ notin ∉ subset ⊂ supset ⊃ subseteq ⊆
    supseteq ⊇ subsetneq ⊊ supsetneq ⊋ nsubseteq ⊈ subsetneqq ⫋ supsetneqq ⫌ sqsubseteq ⊑ sqsupseteq ⊒ mid ∣ nmid ∤ parallel ∥
    nparallel ∦ perp ⊥ vdash ⊢ dashv ⊣ models ⊨ vDash ⊨ Vdash ⊩ nleq ≰ ngeq ≱ lhd ⊲ rhd ⊳ unlhd ⊴ unrhd ⊵
    trianglelefteq ⊴ trianglerighteq ⊵ vartriangleleft ⊲ vartriangleright ⊳ bowtie ⋈ frown ⌢ smile ⌣
    therefore ∴ because ∵
    to → rightarrow → gets ← leftarrow ← leftrightarrow ↔ longrightarrow ⟶ longleftarrow ⟵
    longleftrightarrow ⟷ Rightarrow ⇒ Leftarrow ⇐ Leftrightarrow ⇔ Longrightarrow ⟹ Longleftarrow ⟸
    Longleftrightarrow ⟺ implies ⟹ impliedby ⟸ iff ⟺ mapsto ↦ longmapsto ⟼ uparrow ↑ downarrow ↓
    lrarr ↔ nrightarrow ↛ nleftarrow ↚ nleftrightarrow ↮ nRightarrow ⇏ nLeftarrow ⇍ updownarrow ↕ Uparrow ⇑ Downarrow ⇓ Updownarrow ⇕ nearrow ↗ searrow ↘ swarrow ↙ nwarrow ↖
    hookrightarrow ↪ hookleftarrow ↩ twoheadrightarrow ↠ rightharpoonup ⇀ rightharpoondown ⇁
    leftharpoonup ↼ leftharpoondown ↽ rightleftharpoons ⇌ leftrightharpoons ⇋ rightsquigarrow ⇝ leadsto ⇝
    rightrightarrows ⇉ circlearrowleft ↺ circlearrowright ↻
    sum ∑ prod ∏ coprod ∐ int ∫ iint ∬ iiint ∭ oint ∮ oiint ∯ bigcup ⋃ bigcap ⋂ bigvee ⋁ bigwedge ⋀
    bigoplus ⨁ bigotimes ⨂ bigodot ⨀ biguplus ⨄ bigsqcup ⨆
    complement ∁ leftrightsquigarrow ↭ ldotp . cdotp ⋅ eth ð mho ℧ Finv Ⅎ Game ⅁ gimel ℷ daleth ℸ Bbbk 𝕜
    backepsilon ∍ between ≬ pitchfork ⋔ lesseqgtr ⋚ gtreqless ⋛ lessgtr ≶ gtrless ≷ precsim ≾ succsim ≿
    preccurlyeq ≼ succcurlyeq ≽ curlyeqprec ⋞ curlyeqsucc ⋟ lneq ⪇ gneq ⪈ nsim ≁ ncong ≇ nprec ⊀ nsucc ⊁
    nsupseteq ⊉ sqsubset ⊏ sqsupset ⊐ Vvdash ⊪ nvdash ⊬ nvDash ⊭ eqqcolon ≕ colonequals ≔ circledast ⊛ circledcirc ⊚
    circleddash ⊝ boxminus ⊟ boxdot ⊡ dotplus ∔ intercal ⊺ barwedge ⊼ veebar ⊻ Cap ⋒ Cup ⋓ divideontimes ⋇
    leftleftarrows ⇇ upuparrows ⇈ downdownarrows ⇊ rightleftarrows ⇄ leftrightarrows ⇆ upharpoonright ↾
    restriction ↾ multimap ⊸ rightarrowtail ↣ leftarrowtail ↢ Rrightarrow ⇛ Lleftarrow ⇚ lozenge ◊ blacklozenge ⧫
    triangledown ▽ blacktriangle ▲ triangleleft ◃ triangleright ▹ bigtriangleup △ bigtriangledown ▽ bigcirc ◯
    circledR ® yen ¥ euro € copyright © intop ∫ smallint ∫ iiiint ⨌
    langle ⟨ rangle ⟩ lfloor ⌊ rfloor ⌋ lceil ⌈ rceil ⌉ lbrace { rbrace } lbrack [ rbrack ] vert | Vert ‖
    lvert | rvert | lVert ‖ rVert ‖ colon : { { } } | ‖ # # % % & & $ $ _ _
";

/// Functions that have a command.
const FUNCTIONS: &str = "LaTeX TeX arccos arccot arccsc arcsec arcsin arctan arg cos cosh cot coth csc deg dim exp hom ker lg ln log sec sgn \
    sin sinh tan tanh";

/// The same, for those that can have something below them.
const LIMITS: &str = "argmax argmin det gcd inf lim max min Pr sup";

static KNOWN_SIGNS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    let parts: Vec<_> = SIGNS.split_whitespace().collect();
    parts.chunks(2).map(|pair| (pair[0], pair[1])).collect()
});

/// The text for a formula. Gives nothing if there is anything that is not known, because the rest could say
/// something else.
pub fn written(tex: &str) -> Option<String> {
    Some(rows(tex)?.text())
}

/// The same with its rows and columns, if there are more than one.
pub fn rows(tex: &str) -> Option<Rows> {
    let mut reader = Reader {
        rest: tex,
        depth: 0,
    };
    // Equations below each other can be everything there is.
    let mut table = reader;
    if table.next() == Some(Token::Command("begin"))
        && let Some(Table {
            around: ["", ""],
            mut rows,
            ..
        }) = table.environment(false)
    {
        // A mark after them, or their number, belongs to the last one.
        let rest = table.rest.trim_start();
        let after = rest.trim_start_matches(['.', ',', ';']).trim_start();
        let is_mark = after.is_empty()
            || ["\\tag", "\\label"]
                .iter()
                .any(|name| after.starts_with(name));
        if is_mark && let Some(cell) = rows.cells.last_mut().and_then(|row| row.last_mut()) {
            let mark = table.rows(false)?.concat().concat();
            if rest.starts_with('\\') && !mark.is_empty() {
                cell.push_str(GAP);
            }
            cell.push_str(&mark);
        }
        if table.is_at_end() {
            return Some(rows);
        }
    }
    let cells = reader.rows(false)?;
    let sides = vec![Side::Right, Side::Left];
    reader.is_at_end().then_some(Rows { cells, sides })
}

/// The sides of the columns of the first table in a formula.
pub fn sides(tex: &str) -> Option<Vec<Side>> {
    let (_, rest) = tex.split_once("\\begin")?;
    let mut reader = Reader { rest, depth: 0 };
    let name = reader.raw()?;
    reader.sides(name.trim_end_matches('*'))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    /// What comes after a backslash.
    Command(&'a str),
    Char(char),
}

/// Where a part of a formula ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Brace,
    Bracket,
    /// The command `\right`.
    Right,
    /// The end of a cell, a row or everything. This is still there afterwards.
    Cell,
}

/// How a part of a formula is set.
#[derive(Clone, Copy)]
struct Manner {
    /// Without spaces, as above and below something.
    is_small: bool,
    /// Letters next to each other are a name, and not one variable each.
    has_names: bool,
}

struct Table {
    /// What is on the left and on the right of it.
    around: [&'static str; 2],
    rows: Rows,
}

#[derive(Clone, Copy)]
struct Reader<'a> {
    rest: &'a str,
    depth: usize,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<Token<'a>> {
        self.rest = self.rest.trim_start();
        let first = self.rest.chars().next()?;
        if first != '\\' {
            self.rest = &self.rest[first.len_utf8()..];
            return Some(Token::Char(first));
        }
        let name;
        (name, self.rest) = command(self.rest)?;
        Some(Token::Command(name))
    }

    /// Goes on after a character if it is the next one.
    fn skip(&mut self, c: char) -> bool {
        let after = self.rest.trim_start().strip_prefix(c);
        self.rest = after.unwrap_or(self.rest);
        after.is_some()
    }

    fn is_at_end(&self) -> bool {
        self.rest.trim().is_empty()
    }

    /// Reads a part of what is being read, unless there are too many of them inside each other.
    fn inside<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        const DEEPEST: usize = 40;
        self.depth += 1;
        let part = if self.depth > DEEPEST {
            None
        } else {
            read(self)
        };
        self.depth -= 1;
        part
    }

    /// The text of the cells in the rows that are here, up to the end of the table.
    fn rows(&mut self, is_small: bool) -> Option<Vec<Vec<String>>> {
        let manner = Manner {
            is_small,
            has_names: false,
        };
        let mut rows = vec![Vec::new()];
        loop {
            let cell = join(self.list(manner, End::Cell)?, is_small).text;
            rows.last_mut()?.push(cell);
            let before = *self;
            match self.next() {
                Some(Token::Char('&')) => {}
                Some(Token::Command("\\" | "cr")) => {
                    // This is how far the next row is away.
                    if self.rest.starts_with('[') {
                        self.rest = self.rest.split_once(']')?.1;
                    }
                    rows.push(Vec::new());
                }
                _ => {
                    *self = before;
                    rows.retain(|row| row.iter().any(|cell| !cell.is_empty()));
                    return Some(rows);
                }
            }
        }
    }

    /// The parts up to an end. Those in braces are parts of the same list.
    fn list(&mut self, mut manner: Manner, end: End) -> Option<Vec<Term>> {
        let mut terms = Vec::new();
        loop {
            let before = *self;
            let Some(token) = self.next() else {
                return (end == End::Cell).then_some(terms);
            };
            match (token, end) {
                (Token::Char('}'), End::Brace)
                | (Token::Char(']'), End::Bracket)
                | (Token::Command("right"), End::Right) => return Some(terms),
                (Token::Char('}' | '&') | Token::Command("\\" | "cr" | "end"), End::Cell) => {
                    *self = before;
                    return Some(terms);
                }
                (Token::Command(name @ ("over" | "atop" | "choose")), _) => {
                    let over = join(terms, manner.is_small);
                    let under = self.inside(|reader| reader.list(manner, end))?;
                    let under = join(under, manner.is_small);
                    return Some(match name {
                        "over" => vec![fraction(over, under)],
                        "atop" => vec![one_above_the_other(&over, &under)],
                        _ => between("(", vec![one_above_the_other(&over, &under)], ")"),
                    });
                }
                (Token::Command(name @ ("rm" | "bf" | "sf" | "tt" | "it" | "cal")), _) => {
                    // Everything up to the end.
                    manner.has_names = true;
                    let mut rest = self.inside(|reader| reader.list(manner, end))?;
                    if matches!(name, "bf" | "cal") {
                        style(name, &mut rest);
                    }
                    terms.extend(rest);
                    return Some(terms);
                }
                _ => {
                    *self = before;
                    terms.extend(self.with_its_scripts(manner)?);
                }
            }
        }
    }

    /// The next part, with what is above and below it.
    fn with_its_scripts(&mut self, manner: Manner) -> Option<Vec<Term>> {
        let small = Manner {
            is_small: true,
            has_names: false,
        };
        let base = match self.rest.trim_start().chars().next() {
            Some('^' | '_') => Vec::new(),
            _ => self.part(manner)?,
        };
        let (mut below, mut above, mut primes) = (None, None, 0);
        loop {
            let before = *self;
            match self.next() {
                Some(Token::Char('_')) if below.is_none() => below = Some(self.argument(small)?),
                Some(Token::Char('^')) if above.is_none() => above = Some(self.argument(small)?),
                Some(Token::Char('\'')) => primes += 1,
                Some(Token::Command("limits" | "nolimits")) => {}
                _ => {
                    *self = before;
                    break;
                }
            }
        }
        if below.is_none() && above.is_none() && primes == 0 {
            return Some(base);
        }
        let mut terms = Vec::new();
        let mut base = split_base(base, manner.is_small, &mut terms);
        if primes > 0 {
            let primes = match primes {
                1..=4 => ["′", "″", "‴", "⁗"][primes - 1].to_owned(),
                _ => "′".repeat(primes),
            };
            let primes = Term::new(primes, Bond::Single, Kind::Operand);
            base = with_scripts(base, None, Some(primes));
            if below.is_some() || above.is_some() {
                base.bond = Bond::Single;
            }
        }
        terms.push(with_scripts(base, below, above));
        Some(terms)
    }

    /// What a command or a sign is followed by, as one term.
    fn argument(&mut self, manner: Manner) -> Option<Term> {
        Some(join(self.arguments(manner)?, manner.is_small))
    }

    /// The same, as a list. Without braces this is a single letter or digit.
    fn arguments(&mut self, manner: Manner) -> Option<Vec<Term>> {
        let mut after = *self;
        if let Some(Token::Char(c)) = after.next()
            && c.is_alphanumeric()
        {
            *self = after;
            return Some(
                token("mi", c.encode_utf8(&mut [0; 4]))
                    .into_iter()
                    .collect(),
            );
        }
        self.part(manner)
    }

    /// What is in braces, as it is there.
    fn raw(&mut self) -> Option<&'a str> {
        let raw;
        (raw, self.rest) = braced(self.rest.trim_start())?;
        Some(raw)
    }

    /// The next part, without what is above and below it.
    fn part(&mut self, manner: Manner) -> Option<Vec<Term>> {
        self.inside(|reader| {
            let before = *reader;
            let term = match reader.next()? {
                Token::Command(name) => return reader.command(name, manner),
                Token::Char('{') => return reader.list(manner, End::Brace),
                Token::Char('$') if reader.rest.starts_with(|c: char| c.is_ascii_digit()) => {
                    token("mo", "$")
                }
                Token::Char('}' | '^' | '_' | '&' | '$' | '#' | '%') => return None,
                Token::Char('~') => Some(space()),
                Token::Char('-') => token("mo", "−"),
                Token::Char('*') => token("mo", "∗"),
                Token::Char('\'') => token("mo", "′"),
                Token::Char(':') if reader.rest.starts_with('=') => {
                    reader.skip('=');
                    token("mo", ":=")
                }
                Token::Char('.') if reader.rest.starts_with("..") => {
                    reader.rest = &reader.rest[2..];
                    token("mo", "…")
                }
                Token::Char(c) if c.is_alphanumeric() || c == '.' => {
                    let start = before.rest.trim_start();
                    let length = match number(start) {
                        0 if manner.has_names => {
                            start.len() - start.trim_start_matches(char::is_alphabetic).len()
                        }
                        0 => c.len_utf8(),
                        length => length,
                    };
                    let text;
                    (text, reader.rest) = start.split_at(length.max(c.len_utf8()));
                    let tag = match c {
                        '.' if length == 1 => "mo",
                        '0'..='9' | '.' => "mn",
                        _ => "mi",
                    };
                    token(tag, &text.replace("{,}", ","))
                }
                Token::Char(c) => token("mo", c.encode_utf8(&mut [0; 4])),
            };
            Some(term.into_iter().collect())
        })
    }

    fn command(&mut self, name: &'a str, manner: Manner) -> Option<Vec<Term>> {
        let is_small = manner.is_small;
        let is_in = |names: &str| names.split_whitespace().any(|known| known == name);
        let names = Manner {
            has_names: true,
            ..manner
        };
        let term = match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                fraction(self.argument(manner)?, self.argument(manner)?)
            }
            "binom" | "dbinom" | "tbinom" => {
                let (over, under) = (self.argument(manner)?, self.argument(manner)?);
                return Some(between("(", vec![one_above_the_other(&over, &under)], ")"));
            }
            "sqrt" => {
                let small = Manner {
                    is_small: true,
                    ..manner
                };
                let degree = match self.skip('[') {
                    true => Some(join(self.list(small, End::Bracket)?, true)),
                    false => None,
                };
                root(&self.argument(manner)?, degree.as_ref())
            }
            "left" => {
                let open = self.delimiter()?;
                let inner = self.list(manner, End::Right)?;
                return Some(between(open, inner, self.delimiter()?));
            }
            "middle" | "big" | "Big" | "bigg" | "Bigg" | "bigm" | "Bigm" | "biggm" | "Biggm" => {
                return Some(token("mo", self.delimiter()?).into_iter().collect());
            }
            "bigl" | "Bigl" | "biggl" | "Biggl" => {
                Term::new(self.delimiter()?, Bond::Single, Kind::Open)
            }
            "bigr" | "Bigr" | "biggr" | "Biggr" => {
                Term::new(self.delimiter()?, Bond::Single, Kind::Close)
            }
            "lvert" | "lVert" => Term::new(*KNOWN_SIGNS.get(name)?, Bond::Single, Kind::Open),
            "rvert" | "rVert" => Term::new(*KNOWN_SIGNS.get(name)?, Bond::Single, Kind::Close),
            "bar" | "overline" => self.marked("¯", manner)?,
            "hat" | "widehat" => self.marked("^", manner)?,
            "tilde" | "widetilde" => self.marked("~", manner)?,
            "vec" | "overrightarrow" => self.marked("→", manner)?,
            "dot" => self.marked("˙", manner)?,
            "ddot" => self.marked("¨", manner)?,
            "check" => self.marked("ˇ", manner)?,
            "cancel" | "bcancel" | "xcancel" | "cancelto" => {
                let result = match name {
                    "cancelto" => Some(self.argument(manner)?),
                    _ => None,
                };
                let mut term = self.argument(manner)?;
                let is_mark = |c: char| c.is_whitespace() || char_width(c) == 0;
                let struck = |c| [Some(c), (!is_mark(c)).then_some('\u{338}')];
                term.text = term.text.chars().flat_map(struck).flatten().collect();
                match result {
                    Some(result) => Term::new(
                        format!("{} → {}", term.text, result.text),
                        Bond::Sum,
                        Kind::Operand,
                    ),
                    None => term,
                }
            }
            "ce" | "pu" => {
                let text = chemistry(self.raw()?)?;
                let bond = match text.contains(' ') {
                    true => Bond::Sum,
                    false => Bond::Product,
                };
                Term::new(text, bond, Kind::Operand)
            }
            "underline" => {
                let mark = Term::new("_", Bond::Single, Kind::Operand);
                with_scripts(self.argument(manner)?, Some(mark), None)
            }
            "overset" | "stackrel" | "underset" => {
                let small = Manner {
                    is_small: true,
                    ..manner
                };
                let (script, base) = (self.argument(small)?, self.argument(manner)?);
                match name {
                    "underset" => with_scripts(base, Some(script), None),
                    _ => with_scripts(base, None, Some(script)),
                }
            }
            "xrightarrow" | "xleftarrow" => {
                let small = Manner {
                    is_small: true,
                    ..manner
                };
                let below = match self.skip('[') {
                    true => Some(join(self.list(small, End::Bracket)?, true)),
                    false => None,
                };
                let arrow = if name == "xrightarrow" { "→" } else { "←" };
                let arrow = Term::new(arrow, Bond::Single, Kind::Relation);
                with_scripts(arrow, below, Some(self.argument(small)?))
            }
            "substack" => {
                self.skip('{').then_some(())?;
                let rows = lines(&self.rows(is_small)?, " ").join("; ");
                self.skip('}').then_some(())?;
                Term::new(rows, Bond::Sum, Kind::Operand)
            }
            "begin" => {
                let Table { around, rows } = self.environment(is_small)?;
                // What comes second is when the first is so.
                let gap = if around == ["{", ""] { GAP } else { " " };
                let rows = lines(&rows.cells, gap).join("; ");
                let table = Term::new(rows, Bond::Sum, Kind::Operand);
                return Some(between(around[0], vec![table], around[1]));
            }
            "not" => {
                let sign = self.argument(manner)?;
                let text = match &*sign.text {
                    "=" => "≠".to_owned(),
                    "∈" => "∉".to_owned(),
                    text => format!("{text}\u{338}"),
                };
                Term { text, ..sign }
            }
            "operatorname" | "operatornamewithlimits" => {
                // With a star it can have something below it.
                let kind = match self.skip('*') {
                    true => Kind::Large,
                    false => Kind::Word,
                };
                Term::new(self.argument(names)?.text, Bond::Single, kind)
            }
            "mathrm" | "mathsf" | "mathtt" | "mathit" => return self.arguments(names),
            "mathbf" | "bold" | "Bbb" | "mathds" | "mathbb" | "mathcal" | "mathscr"
            | "mathfrak" | "boldsymbol" | "bm" | "pmb" => {
                let is_name = !matches!(name, "boldsymbol" | "bm" | "pmb");
                let mut terms = self.arguments(if is_name { names } else { manner })?;
                style(name, &mut terms);
                return Some(terms);
            }
            "mathnormal" | "mathop" | "mathbin" | "mathrel" | "mathord" | "mathopen"
            | "mathclose" | "mathpunct" | "mathinner" | "overbrace" | "underbrace" | "smash"
            | "boxed" | "ensuremath" | "mathrlap" | "mathllap" | "mathclap" | "rlap" | "llap"
            | "clap" => {
                return self.arguments(manner);
            }
            "text" | "mbox" | "hbox" | "intertext" | "shortintertext" | "textrm" | "textbf"
            | "textit" | "textsf" | "texttt" | "textnormal" | "textup" | "textsc" | "textmd"
            | "textsl" | "emph" => {
                return self.text(is_small);
            }
            "tag" => {
                // The number of an equation, which the text around it can name.
                let is_whole = self.skip('*');
                let number = self.raw()?;
                let number = match is_whole {
                    true => number.to_owned(),
                    false => format!("({number})"),
                };
                let gap = Term::new(GAP, Bond::Sum, Kind::Space);
                return Some(vec![gap, Term::new(number, Bond::Single, Kind::Text)]);
            }
            // The last one is for the number of a figure on the sites of LibreTexts.
            "ref" | "eqref" | "PageIndex" => {
                let number = self.raw()?;
                let number = match name {
                    "eqref" => format!("({number})"),
                    _ => number.to_owned(),
                };
                Term::new(number, Bond::Single, Kind::Operand)
            }
            "unicode" => {
                let code = self.raw()?.trim();
                let code = match code.strip_prefix('x') {
                    Some(code) => u32::from_str_radix(code, 16),
                    None => code.parse(),
                };
                let sign = char::from_u32(code.ok()?)?;
                let tag = if sign.is_alphanumeric() { "mi" } else { "mo" };
                token(tag, sign.encode_utf8(&mut [0; 4]))?
            }
            "textcolor" | "class" | "cssId" | "style" | "href" | "colorbox" | "htmlClass"
            | "htmlId" | "htmlStyle" => {
                self.raw()?;
                return self.arguments(manner);
            }
            "color" | "label" | "require" | "phantom" | "vphantom" | "hphantom" => {
                self.skip('*');
                if self.raw().is_none() {
                    self.arguments(manner)?;
                }
                return Some(Vec::new());
            }
            "hspace" => {
                self.skip('*');
                self.raw()?;
                space()
            }
            "kern" | "mkern" | "mskip" | "hskip" => {
                let is_length = |c: char| c.is_ascii_digit() || matches!(c, '-' | '.' | ' ');
                let length = self.rest.trim_start_matches(is_length);
                let is_back = self.rest.trim_start().starts_with('-');
                self.rest = length.get(2..)?;
                return Some(if is_back { Vec::new() } else { vec![space()] });
            }
            "pmod" => {
                let name = Term::new("mod", Bond::Single, Kind::Word);
                let mut inner = vec![name, space()];
                inner.extend(self.arguments(manner)?);
                let mut terms = vec![space()];
                terms.extend(between("(", inner, ")"));
                return Some(terms);
            }
            "bmod" | "mod" => Term::new("mod", Bond::Single, Kind::Large),
            "limsup" | "varlimsup" => token("mo", "lim sup")?,
            "liminf" | "varliminf" => token("mo", "lim inf")?,
            " " | "," | ":" | ";" | ">" | "enspace" | "thinspace" => space(),
            "quad" | "qquad" => Term::new(GAP, Bond::Sum, Kind::Space),
            "!" | "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "hline"
            | "nonumber" | "notag" | "tiny" | "scriptsize" | "small" | "normalsize" | "large"
            | "Large" | "LARGE" | "huge" | "Huge" | "strut" | "mathstrut" | "null" | "hfill"
            | "allowbreak" | "nobreak" => return Some(Vec::new()),
            _ if is_in(FUNCTIONS) => token("mi", name)?,
            _ if is_in(LIMITS) => token("mo", name)?,
            _ => token("mo", KNOWN_SIGNS.get(name)?)?,
        };
        Some(vec![term])
    }

    /// The next part with a mark above it.
    fn marked(&mut self, mark: &str, manner: Manner) -> Option<Term> {
        let mark = Term::new(mark, Bond::Single, Kind::Operand);
        Some(with_scripts(self.argument(manner)?, None, Some(mark)))
    }

    /// A parenthesis or something like it. A dot stands for none.
    fn delimiter(&mut self) -> Option<&'a str> {
        let before = self.rest.trim_start();
        match self.next()? {
            Token::Char('.') => Some(""),
            Token::Char('<') => Some("⟨"),
            Token::Char('>') => Some("⟩"),
            Token::Char(c) if !c.is_alphanumeric() => Some(&before[..c.len_utf8()]),
            Token::Command(name) => KNOWN_SIGNS.get(name).copied(),
            Token::Char(_) => None,
        }
    }

    /// Words, which can have formulas between them.
    fn text(&mut self, is_small: bool) -> Option<Vec<Term>> {
        let mut terms = Vec::new();
        for (index, part) in self.raw()?.split('$').enumerate() {
            if index % 2 == 1 {
                let mut inner = Reader {
                    rest: part,
                    depth: self.depth,
                };
                let rows = inner.inside(|inner| inner.rows(is_small))?;
                inner.is_at_end().then_some(())?;
                let rows = lines(&rows, " ").join("; ");
                terms.push(Term::new(rows, Bond::Sum, Kind::Operand));
                continue;
            }
            let mut text = String::new();
            let mut chars = part.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => match chars.next()? {
                        sign @ ('%' | '&' | '#' | '_' | '{' | '}') => text.push(sign),
                        ' ' | ',' | ';' => text.push(' '),
                        _ => return None,
                    },
                    '~' => text.push(' '),
                    '{' | '}' => {}
                    _ => text.push(c),
                }
            }
            words(&text, &mut terms);
        }
        Some(terms)
    }

    /// The table after `\begin`.
    fn environment(&mut self, is_small: bool) -> Option<Table> {
        let name = self.raw()?;
        let kind = name.trim_end_matches('*');
        let around = match kind {
            "align" | "aligned" | "split" | "alignat" | "alignedat" | "flalign" | "eqnarray"
            | "matrix" | "smallmatrix" | "gather" | "gathered" | "equation" | "multline"
            | "array" => ["", ""],
            "pmatrix" => ["(", ")"],
            "bmatrix" => ["[", "]"],
            "Bmatrix" => ["{", "}"],
            "vmatrix" => ["|", "|"],
            "Vmatrix" => ["‖", "‖"],
            "cases" => ["{", ""],
            _ => return None,
        };
        let sides = self.sides(kind)?;
        let cells = self.inside(|reader| reader.rows(is_small))?;
        let is_whole = self.next()? == Token::Command("end") && self.raw()? == name;
        let rows = Rows { cells, sides };
        is_whole.then_some(Table { around, rows })
    }

    /// The sides of the columns in a table of this kind, which can be given between its name and its cells.
    fn sides(&mut self, kind: &str) -> Option<Vec<Side>> {
        if matches!(
            kind,
            "aligned" | "gathered" | "array" | "alignat" | "alignedat"
        ) && self.skip('[')
        {
            self.rest = self.rest.split_once(']')?.1;
        }
        Some(match kind {
            "align" | "aligned" | "split" | "flalign" => vec![Side::Right, Side::Left],
            "alignat" | "alignedat" => {
                // How many columns there are.
                self.raw()?;
                vec![Side::Right, Side::Left]
            }
            "eqnarray" => vec![Side::Right, Side::Center, Side::Left],
            // Such as `{r|l@{}}`.
            "array" => {
                let columns = self.raw()?.chars().filter_map(|c| match c {
                    'l' => Some(Side::Left),
                    'r' => Some(Side::Right),
                    'c' => Some(Side::Center),
                    _ => None,
                });
                columns.collect()
            }
            _ => vec![Side::Center],
        })
    }
}

fn space() -> Term {
    Term::new(" ", Bond::Sum, Kind::Space)
}

/// Puts parentheses or the like around terms.
fn between(open: &str, mut terms: Vec<Term>, close: &str) -> Vec<Term> {
    if !open.is_empty() {
        terms.insert(0, Term::new(open, Bond::Single, Kind::Open));
    }
    if !close.is_empty() {
        terms.push(Term::new(close, Bond::Single, Kind::Close));
    }
    terms
}

/// Writes a formula or a reaction from chemistry. These have their own rules in TeX, and are easy to read as
/// they are.
fn chemistry(raw: &str) -> Option<String> {
    let mut text = raw.to_owned();
    for (sign, better) in [
        ("<=>>", "⇌"),
        ("<<=>", "⇌"),
        ("<=>", "⇌"),
        ("<-->", "⇄"),
        ("<->", "↔"),
        ("->", "→"),
        ("<-", "←"),
        ("*", "·"),
        ("{", ""),
        ("}", ""),
    ] {
        text = text.replace(sign, better);
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.contains(['\\', '$'])).then_some(text)
}

/// How long the number at the start of a text is.
fn number(text: &str) -> usize {
    let digits =
        |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let mut length = digits(text);
    let can_have_thousands = (1..=3).contains(&length);
    while can_have_thousands
        && let rest = &text[length..]
        && let Some(sign) = ["{,}", ","].into_iter().find(|sign| rest.starts_with(sign))
        && digits(&rest[sign.len()..]) == 3
    {
        length += sign.len() + 3;
    }
    let after = text[length..].strip_prefix('.').map(digits);
    length + after.map_or(0, |after| 1 + after)
}

/// A letter or a digit in the style of a command, such as bold ones. There are characters for these.
fn styled(command: &str, letter: char) -> char {
    let (capital, small, digit) = match command {
        "mathbb" | "Bbb" | "mathds" => ('𝔸', '𝕒', '𝟘'),
        "cal" | "mathcal" | "mathscr" => ('𝒜', '𝒶', '0'),
        "mathfrak" => ('𝔄', '𝔞', '0'),
        _ => ('𝐀', '𝐚', '𝟎'),
    };
    let is_bold = capital == '𝐀';
    let (start, first) = match letter {
        'A'..='Z' => (capital, 'A'),
        'a'..='z' => (small, 'a'),
        '0'..='9' => (digit, '0'),
        'Α'..='Ω' if is_bold => ('𝚨', 'Α'),
        'α'..='ω' if is_bold => ('𝛂', 'α'),
        _ => return letter,
    };
    let code = start as u32 + letter as u32 - first as u32;
    // Those that were there before the others have another place.
    match code {
        0x1d49d => 'ℬ',
        0x1d4a0 => 'ℰ',
        0x1d4a1 => 'ℱ',
        0x1d4a3 => 'ℋ',
        0x1d4a4 => 'ℐ',
        0x1d4a7 => 'ℒ',
        0x1d4a8 => 'ℳ',
        0x1d4ad => 'ℛ',
        0x1d4ba => 'ℯ',
        0x1d4bc => 'ℊ',
        0x1d4c4 => 'ℴ',
        0x1d506 => 'ℭ',
        0x1d50b => 'ℌ',
        0x1d50c => 'ℑ',
        0x1d515 => 'ℜ',
        0x1d51d => 'ℨ',
        0x1d53a => 'ℂ',
        0x1d53f => 'ℍ',
        0x1d545 => 'ℕ',
        0x1d547 => 'ℙ',
        0x1d548 => 'ℚ',
        0x1d549 => 'ℝ',
        0x1d551 => 'ℤ',
        _ => char::from_u32(code).unwrap_or(letter),
    }
}

fn style(command: &str, terms: &mut [Term]) {
    for term in terms {
        term.text = term.text.chars().map(|c| styled(command, c)).collect();
    }
}
