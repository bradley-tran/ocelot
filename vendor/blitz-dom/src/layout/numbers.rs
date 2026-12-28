//! Ocelot: how the numbers of lists and counters are written, see
//! <https://drafts.csswg.org/css-counter-styles-3/>. The original only knew decimals and letters.

use std::collections::HashMap;
use std::rc::Rc;

use style::Atom;
use style::counter_style::{
    CounterBound, CounterStyle, CounterStyleRule, Symbol, Symbols, SymbolsType, System as Rule,
};
use style::shared_lock::SharedRwLockReadGuard;
use style::stylist::Stylist;

use crate::node::Marker;

/// The most characters that a number can have. Longer ones are written as decimals.
const LONGEST: usize = 60;

/// How often one kind of numbers can refer to another.
const MOST_REFERENCES: usize = 10;

#[derive(Clone, Debug, PartialEq)]
enum System {
    Cyclic,
    Numeric,
    Alphabetic,
    Symbolic,
    /// The number of the first symbol
    Fixed(i64),
    /// What each symbol stands for
    Additive(Vec<i64>),
    /// Written in Chinese characters
    Longhand(Longhand),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Longhand {
    /// Signs for ten, hundred and thousand
    marks: [&'static str; 3],
    ones: Ones,
    has_zeros: bool,
}

/// When there is a one before the sign for ten, hundred or thousand
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ones {
    Always,
    /// Not in 10 to 19
    NotFirstTen,
    Never,
}

/// One kind of numbers
#[derive(Clone, Debug)]
struct Numbers {
    system: System,
    symbols: Vec<String>,
    negative: (String, String),
    prefix: String,
    suffix: String,
    /// The numbers it is for, if not all that the system can write
    ranges: Vec<(i64, i64)>,
    /// The least length, and what fills it up
    pad: (usize, String),
    /// What the others are written as
    fallback: Atom,
}

fn strings(text: &str) -> Vec<String> {
    text.chars().map(String::from).collect()
}

impl Numbers {
    fn new(system: System, symbols: Vec<String>) -> Self {
        Self {
            system,
            symbols,
            negative: ("-".to_owned(), String::new()),
            prefix: String::new(),
            suffix: ". ".to_owned(),
            ranges: Vec::new(),
            pad: (0, String::new()),
            fallback: Atom::from("decimal"),
        }
    }

    fn decimal() -> Self {
        Self::digits('0')
    }

    /// Ten digits that follow each other in Unicode
    fn digits(zero: char) -> Self {
        let digits = zero..=char::from_u32(zero as u32 + 9).unwrap_or(zero);
        Self::new(System::Numeric, digits.map(String::from).collect())
    }

    fn additive(range: (i64, i64), symbols: impl IntoIterator<Item = (i64, String)>) -> Self {
        let (weights, symbols) = symbols.into_iter().unzip();
        Self::new(System::Additive(weights), symbols).within(range)
    }

    fn roman(is_upper: bool) -> Self {
        const SIGNS: [(i64, &str); 13] = [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ];
        let sign = |sign: &str| match is_upper {
            true => sign.to_uppercase(),
            false => sign.to_owned(),
        };
        Self::additive((1, 3999), SIGNS.map(|(weight, text)| (weight, sign(text))))
    }

    /// Letters that stand for 1 to 9, 10 to 90 and so on, from the highest on
    fn letters(range: (i64, i64), first: i64, letters: &str) -> Self {
        let mut weight = first;
        let symbols = letters.chars().map(|letter| {
            let this = weight;
            let step = 10_i64.pow(this.ilog10());
            weight = if this == step {
                step / 10 * 9
            } else {
                this - step
            };
            (this, letter.to_string())
        });
        Self::additive(range, symbols.collect::<Vec<_>>())
    }

    fn hebrew() -> Self {
        let mut all = Vec::new();
        let ones = "טחזוהדגבא";
        let thousands = std::iter::once('י').chain(ones.chars()).zip((1..=10).rev());
        all.extend(thousands.map(|(letter, weight)| (weight * 1000, format!("{letter}׳"))));
        let hundreds = "תשרק".chars().zip([400, 300, 200, 100]);
        let tens = "צפעסנמלכ"
            .chars()
            .zip((2..=9).rev().map(|weight| weight * 10));
        all.extend(
            hundreds
                .chain(tens)
                .map(|(letter, weight)| (weight, letter.to_string())),
        );
        let teens = ["יט", "יח", "יז", "טז", "טו"];
        all.extend((15..=19).rev().zip(teens.map(String::from)));
        all.push((10, "י".to_owned()));
        all.extend((1..=9).rev().zip(ones.chars().map(String::from)));
        Self::additive((1, 10999), all)
    }

    fn longhand(digits: &str, marks: [&'static str; 3], ones: Ones, has_zeros: bool) -> Self {
        let system = System::Longhand(Longhand {
            marks,
            ones,
            has_zeros,
        });
        let mut numbers = Self::new(system, strings(digits)).within((-9999, 9999));
        numbers.suffix = "、".to_owned();
        numbers.fallback = Atom::from("cjk-decimal");
        numbers
    }

    fn minus(mut self, text: &str) -> Self {
        self.negative.0 = text.to_owned();
        self
    }

    fn after(mut self, text: &str) -> Self {
        self.suffix = text.to_owned();
        self
    }

    fn within(mut self, range: (i64, i64)) -> Self {
        self.ranges = vec![range];
        self
    }

    fn padded(mut self, length: usize) -> Self {
        self.pad = (length, "0".to_owned());
        self
    }

    /// The kinds that every browser has
    fn known(name: &str) -> Option<Self> {
        const HIRAGANA: &str = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん";
        const IROHA: &str = "いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす";
        const CHINESE: [&str; 3] = ["十", "百", "千"];
        const FORMAL: [&str; 3] = ["拾", "佰", "仟"];
        let alphabet = |letters: &str| Self::new(System::Alphabetic, strings(letters));
        let bullet = |sign: &str| Self::new(System::Cyclic, strings(sign)).after(" ");
        let katakana = |hiragana: &str| {
            let letters = hiragana
                .chars()
                .filter_map(|it| char::from_u32(it as u32 + 0x60));
            alphabet(&letters.collect::<String>()).after("、")
        };
        let signs = |signs: &str| {
            let mut numbers = Self::new(System::Fixed(1), strings(signs)).after("、");
            numbers.fallback = Atom::from("cjk-decimal");
            numbers
        };
        let armenian = |first: char, last: char| {
            let letters = (first..=last).rev().collect::<String>();
            Self::letters((1, 9999), 9000, &letters)
        };
        Some(match name {
            "decimal" => Self::decimal(),
            "decimal-leading-zero" => Self::decimal().padded(2),
            "lower-alpha" | "lower-latin" => alphabet("abcdefghijklmnopqrstuvwxyz"),
            "upper-alpha" | "upper-latin" => alphabet("ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
            "lower-greek" => alphabet("αβγδεζηθικλμνξοπρστυφχψω"),
            "lower-roman" => Self::roman(false),
            "upper-roman" => Self::roman(true),
            "disc" => bullet("•"),
            "circle" => bullet("◦"),
            "square" => bullet("▪"),
            "disclosure-open" => bullet("▾"),
            "disclosure-closed" => bullet("▸"),
            "arabic-indic" => Self::digits('\u{660}'),
            "bengali" => Self::digits('\u{9e6}'),
            "cambodian" | "khmer" => Self::digits('\u{17e0}'),
            "devanagari" => Self::digits('\u{966}'),
            "gujarati" => Self::digits('\u{ae6}'),
            "gurmukhi" => Self::digits('\u{a66}'),
            "kannada" => Self::digits('\u{ce6}'),
            "lao" => Self::digits('\u{ed0}'),
            "malayalam" => Self::digits('\u{d66}'),
            "mongolian" => Self::digits('\u{1810}'),
            "myanmar" => Self::digits('\u{1040}'),
            "oriya" => Self::digits('\u{b66}'),
            "persian" => Self::digits('\u{6f0}'),
            "tamil" => Self::digits('\u{be6}'),
            "telugu" => Self::digits('\u{c66}'),
            "thai" => Self::digits('\u{e50}'),
            "tibetan" => Self::digits('\u{f20}'),
            "armenian" | "upper-armenian" => armenian('Ա', 'Ք'),
            "lower-armenian" => armenian('ա', 'ք'),
            "georgian" => {
                let letters = "ჵჰჯჴხჭწძცჩშყღქფჳტსრჟპოჲნმლკითჱზვედგბა";
                Self::letters((1, 19999), 10000, letters)
            }
            "hebrew" => Self::hebrew(),
            "hiragana" => alphabet(HIRAGANA).after("、"),
            "hiragana-iroha" => alphabet(IROHA).after("、"),
            "katakana" => katakana(HIRAGANA),
            "katakana-iroha" => katakana(IROHA),
            "cjk-earthly-branch" => signs("子丑寅卯辰巳午未申酉戌亥"),
            "cjk-heavenly-stem" => signs("甲乙丙丁戊己庚辛壬癸"),
            "cjk-decimal" => Self::new(System::Numeric, strings("〇一二三四五六七八九"))
                .within((0, i64::MAX))
                .after("、"),
            "japanese-informal" => {
                Self::longhand("〇一二三四五六七八九", CHINESE, Ones::Never, false)
                    .minus("マイナス")
            }
            "japanese-formal" => {
                let marks = ["拾", "百", "阡"];
                Self::longhand("零壱弐参四伍六七八九", marks, Ones::Always, false).minus("マイナス")
            }
            "korean-hangul-formal" => {
                let marks = ["십", "백", "천"];
                let numbers = Self::longhand("영일이삼사오육칠팔구", marks, Ones::Always, false);
                numbers.minus("마이너스 ").after(", ")
            }
            "korean-hanja-informal" => {
                let digits = "零一二三四五六七八九";
                let numbers = Self::longhand(digits, CHINESE, Ones::Never, false);
                numbers.minus("마이너스 ").after(", ")
            }
            "korean-hanja-formal" => {
                let marks = ["拾", "百", "仟"];
                let numbers = Self::longhand("零壹貳參四五六七八九", marks, Ones::Always, false);
                numbers.minus("마이너스 ").after(", ")
            }
            "simp-chinese-informal" => {
                let digits = "零一二三四五六七八九";
                Self::longhand(digits, CHINESE, Ones::NotFirstTen, true).minus("负")
            }
            "simp-chinese-formal" => {
                Self::longhand("零壹贰叁肆伍陆柒捌玖", FORMAL, Ones::Always, true).minus("负")
            }
            "trad-chinese-informal" | "cjk-ideographic" => {
                let digits = "零一二三四五六七八九";
                Self::longhand(digits, CHINESE, Ones::NotFirstTen, true).minus("負")
            }
            "trad-chinese-formal" => {
                Self::longhand("零壹貳參肆伍陸柒捌玖", FORMAL, Ones::Always, true).minus("負")
            }
            _ => return None,
        })
    }

    /// The ones that are written right in a style, with `symbols()`
    fn anonymous(ty: SymbolsType, symbols: &Symbols) -> Self {
        let system = match ty {
            SymbolsType::Cyclic => System::Cyclic,
            SymbolsType::Numeric => System::Numeric,
            SymbolsType::Alphabetic => System::Alphabetic,
            SymbolsType::Symbolic => System::Symbolic,
            SymbolsType::Fixed => System::Fixed(1),
        };
        Self::new(system, symbols.0.iter().map(text_of).collect()).after(" ")
    }

    fn is_in_range(&self, number: i64) -> bool {
        if !self.ranges.is_empty() {
            return self
                .ranges
                .iter()
                .any(|(first, last)| (*first..=*last).contains(&number));
        }
        match self.system {
            System::Alphabetic | System::Symbolic => number >= 1,
            System::Additive(_) => number >= 0,
            _ => true,
        }
    }

    /// Writes a number, if this kind can do that.
    fn write(&self, number: i64) -> Option<String> {
        if !self.is_in_range(number) {
            return None;
        }
        let has_sign = number < 0 && !matches!(self.system, System::Cyclic | System::Fixed(_));
        let text = self.write_symbols(if has_sign { -number } else { number })?;
        let (before, after) = match has_sign {
            true => (&*self.negative.0, &*self.negative.1),
            false => ("", ""),
        };
        let length = [before, &text, after]
            .map(|text| text.chars().count())
            .iter()
            .sum::<usize>();
        let missing = self.pad.0.saturating_sub(length);
        if length + missing > LONGEST {
            return None;
        }
        Some(format!(
            "{before}{}{text}{after}",
            self.pad.1.repeat(missing)
        ))
    }

    fn write_symbols(&self, number: i64) -> Option<String> {
        let symbols = &self.symbols;
        let count = i64::try_from(symbols.len())
            .ok()
            .filter(|count| *count > 0)?;
        let at = |index: i64| {
            usize::try_from(index)
                .ok()
                .and_then(|index| symbols.get(index))
        };
        match &self.system {
            System::Cyclic => at((number - 1).rem_euclid(count)).cloned(),
            System::Fixed(first) => at(number - first).cloned(),
            System::Symbolic => {
                let times = usize::try_from((number + count - 1) / count).ok()?;
                (times <= LONGEST)
                    .then(|| at((number - 1).rem_euclid(count)).map(|it| it.repeat(times)))?
            }
            System::Numeric | System::Alphabetic if count < 2 => None,
            System::Numeric | System::Alphabetic => {
                // In the letters, there is no zero.
                let less = i64::from(self.system == System::Alphabetic);
                let mut rest = number;
                let mut all = Vec::new();
                while rest > 0 {
                    all.push(at((rest - less) % count)?.as_str());
                    rest = (rest - less) / count;
                }
                if all.is_empty() {
                    all.push(at(0)?);
                }
                all.reverse();
                Some(all.concat())
            }
            System::Additive(weights) => {
                let (mut rest, mut text) = (number, String::new());
                for (weight, symbol) in weights.iter().zip(symbols) {
                    if *weight == 0 {
                        if number == 0 {
                            text.push_str(symbol);
                        }
                        continue;
                    }
                    let times = usize::try_from(rest / weight)
                        .ok()
                        .filter(|times| *times <= LONGEST)?;
                    text.push_str(&symbol.repeat(times));
                    rest %= weight;
                }
                (rest == 0 && !text.is_empty()).then_some(text)
            }
            System::Longhand(longhand) => {
                if number == 0 {
                    return at(0).cloned();
                }
                let mut text = String::new();
                let mut has_gap = false;
                for (place, power) in [1000, 100, 10, 1].into_iter().enumerate() {
                    let digit = number / power % 10;
                    if digit == 0 {
                        has_gap = !text.is_empty();
                        continue;
                    }
                    if has_gap && longhand.has_zeros {
                        text.push_str(at(0)?);
                    }
                    has_gap = false;
                    let is_left_out = match longhand.ones {
                        Ones::Always => false,
                        Ones::NotFirstTen => (10..20).contains(&number),
                        Ones::Never => true,
                    };
                    if digit != 1 || power == 1 || !is_left_out {
                        text.push_str(at(digit)?);
                    }
                    if power > 1 {
                        text.push_str(longhand.marks[2 - place]);
                    }
                }
                Some(text)
            }
        }
    }
}

fn text_of(symbol: &Symbol) -> String {
    match symbol {
        Symbol::String(text) => text.to_string(),
        Symbol::Ident(name) => name.0.to_string(),
    }
}

/// All kinds of numbers of a page
pub(crate) struct AllNumbers<'a> {
    stylist: &'a Stylist,
    guard: &'a SharedRwLockReadGuard<'a>,
    used: HashMap<Atom, Rc<Numbers>>,
}

impl<'a> AllNumbers<'a> {
    pub(crate) fn new(stylist: &'a Stylist, guard: &'a SharedRwLockReadGuard<'a>) -> Self {
        let used = HashMap::new();
        Self {
            stylist,
            guard,
            used,
        }
    }

    fn named(&mut self, name: &Atom, references: usize) -> Rc<Numbers> {
        if let Some(numbers) = self.used.get(name) {
            return numbers.clone();
        }
        let mut origins = self.stylist.iter_extra_data_origins();
        let rule = origins.find_map(|(data, _)| data.counter_styles.get(name));
        let numbers = match rule {
            Some(rule) => self.made_by(rule.read_with(self.guard), references),
            None => Numbers::known(name).unwrap_or_else(Numbers::decimal),
        };
        let numbers = Rc::new(numbers);
        // Within a circle, it depends on where one starts.
        if references == 0 {
            self.used.insert(name.clone(), numbers.clone());
        }
        numbers
    }

    /// The ones from an `@counter-style` rule
    fn made_by(&mut self, rule: &CounterStyleRule, references: usize) -> Numbers {
        let given = rule.descriptors();
        let symbols = given.symbols.iter().flat_map(|symbols| symbols.0.iter());
        let symbols = symbols.map(text_of).collect();
        let mut numbers = match rule.resolved_system() {
            Rule::Extends(_) if references == MOST_REFERENCES => Numbers::decimal(),
            Rule::Extends(other) => (*self.named(&other.0, references + 1)).clone(),
            Rule::Cyclic => Numbers::new(System::Cyclic, symbols),
            Rule::Numeric => Numbers::new(System::Numeric, symbols),
            Rule::Alphabetic => Numbers::new(System::Alphabetic, symbols),
            Rule::Symbolic => Numbers::new(System::Symbolic, symbols),
            Rule::Fixed { first_symbol_value } => {
                let first = first_symbol_value
                    .as_ref()
                    .and_then(|value| value.resolve());
                Numbers::new(System::Fixed(first.unwrap_or(1).into()), symbols)
            }
            Rule::Additive => {
                let all = given
                    .additive_symbols
                    .iter()
                    .flat_map(|symbols| symbols.0.iter());
                let all = all.map(|it| {
                    (
                        it.weight.resolve().map_or(0, i64::from),
                        text_of(&it.symbol),
                    )
                });
                let (weights, symbols) = all.unzip();
                Numbers::new(System::Additive(weights), symbols)
            }
        };
        if let Some(negative) = &given.negative {
            numbers.negative = (
                text_of(&negative.0),
                negative.1.as_ref().map(text_of).unwrap_or_default(),
            );
        }
        if let Some(prefix) = &given.prefix {
            numbers.prefix = text_of(prefix);
        }
        if let Some(suffix) = &given.suffix {
            numbers.suffix = text_of(suffix);
        }
        if let Some(ranges) = &given.range {
            let bound = |bound: &CounterBound, other: i64| match bound {
                CounterBound::Integer(value) => value.resolve().map_or(other, i64::from),
                CounterBound::Infinite => other,
            };
            let ranges = ranges.0.iter();
            let ranges = ranges.map(|it| (bound(&it.start, i64::MIN), bound(&it.end, i64::MAX)));
            numbers.ranges = ranges.collect();
        }
        if let Some(pad) = &given.pad {
            let length = pad
                .0
                .resolve()
                .and_then(|length| usize::try_from(length).ok());
            numbers.pad = (length.unwrap_or(0), text_of(&pad.1));
        }
        if let Some(fallback) = &given.fallback {
            numbers.fallback = fallback.0.0.clone();
        }
        numbers
    }

    fn find(&mut self, style: &CounterStyle) -> Option<Rc<Numbers>> {
        match style {
            CounterStyle::Name(name) => Some(self.named(&name.0, 0)),
            CounterStyle::Symbols { ty, symbols } => {
                Some(Rc::new(Numbers::anonymous(*ty, symbols)))
            }
            CounterStyle::None | CounterStyle::String(_) => None,
        }
    }

    fn write_as(&mut self, mut numbers: Rc<Numbers>, number: i32) -> String {
        for _ in 0..MOST_REFERENCES {
            if let Some(text) = numbers.write(number.into()) {
                return text;
            }
            let next = numbers.fallback.clone();
            numbers = self.named(&next, 0);
        }
        number.to_string()
    }

    /// A number as text
    pub(crate) fn write(&mut self, style: &CounterStyle, number: i32) -> String {
        match style {
            CounterStyle::String(text) => text.to_string(),
            _ => self
                .find(style)
                .map(|numbers| self.write_as(numbers, number))
                .unwrap_or_default(),
        }
    }

    /// What stands in front of an item of a list
    pub(crate) fn marker(&mut self, style: &CounterStyle, number: i32) -> Option<Marker> {
        if let CounterStyle::String(text) = style {
            return Some(Marker::String(text.to_string()));
        }
        let numbers = self.find(style)?;
        if style.is_bullet()
            && let Some(sign) = numbers.symbols.first().and_then(|sign| sign.chars().next())
        {
            return Some(Marker::Char(sign));
        }
        let text = self.write_as(numbers.clone(), number);
        Some(Marker::String(format!(
            "{}{text}{}",
            numbers.prefix, numbers.suffix
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, numbers: &[i64]) -> String {
        let known = Numbers::known(name).unwrap();
        let numbers = numbers
            .iter()
            .map(|number| known.write(*number).unwrap_or("?".to_owned()));
        numbers.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn numbers_are_written_as_the_specification_says() {
        for (name, numbers, wanted) in [
            ("decimal", &[0, 7, 10, -3, 1234][..], "0 7 10 -3 1234"),
            (
                "decimal-leading-zero",
                &[0, 7, 10, -3, 123],
                "00 07 10 -3 123",
            ),
            (
                "lower-alpha",
                &[1, 26, 27, 52, 53, 702, 703, 0],
                "a z aa az ba zz aaa ?",
            ),
            ("upper-latin", &[1, 28], "A AB"),
            ("lower-greek", &[1, 17, 18, 24, 25], "α ρ σ ω αα"),
            (
                "lower-roman",
                &[1, 4, 9, 14, 3999, 4000, 0],
                "i iv ix xiv mmmcmxcix ? ?",
            ),
            ("upper-roman", &[1994], "MCMXCIV"),
            ("disc", &[0, 5], "• •"),
            ("persian", &[1, 20], "۱ ۲۰"),
            ("thai", &[9], "๙"),
            ("armenian", &[1, 10, 9999], "Ա Ժ ՔՋՂԹ"),
            ("lower-armenian", &[1984], "ռջձդ"),
            ("georgian", &[1, 12, 19999], "ა იბ ჵჰშჟთ"),
            ("hebrew", &[1, 15, 16, 24, 5784], "א טו טז כד ה׳תשפד"),
            ("hiragana", &[1, 48, 49], "あ ん ああ"),
            ("katakana-iroha", &[1, 2], "イ ロ"),
            ("cjk-heavenly-stem", &[1, 10, 11], "甲 癸 ?"),
            ("cjk-decimal", &[0, 10, 21, -1], "〇 一〇 二一 ?"),
            (
                "cjk-ideographic",
                &[0, 10, 11, 20, 101, 110],
                "零 十 十一 二十 一百零一 一百一十",
            ),
            (
                "simp-chinese-formal",
                &[10, 1001, 1010, -5],
                "壹拾 壹仟零壹 壹仟零壹拾 负伍",
            ),
            (
                "japanese-informal",
                &[0, 1, 11, 1111, 2005, 9999],
                "〇 一 十一 千百十一 二千五 九千九百九十九",
            ),
            ("japanese-formal", &[1111, 10000], "壱阡壱百壱拾壱 ?"),
            ("korean-hangul-formal", &[111, -1], "일백일십일 마이너스 일"),
        ] {
            assert_eq!(write(name, numbers), wanted, "{name}");
        }
        assert!(Numbers::known("unheard-of").is_none());
    }
}
