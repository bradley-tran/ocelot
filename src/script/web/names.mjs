// Takes from Node how countries, languages, scripts, currencies, calendars and parts of a date are called in all languages
// of `languages.json`, and writes `names.json`, which `language.js` reads:
//   node names.mjs > names.json
// Each language has a line of its own, and only has what is different from its parent there. Languages that are not
// about another country have English as their parent, so names that are missing are English ones.
import { readFileSync } from "node:fs";

const LANGUAGES = Object.keys(JSON.parse(readFileSync(new URL("languages.json", import.meta.url)))).filter((name) => /^[a-z]{2,3}$/.test(name));
const LETTERS = [..."abcdefghijklmnopqrstuvwxyz"], twos = LETTERS.flatMap((a) => LETTERS.map((b) => a + b)), threes = twos.flatMap((a) => LETTERS.map((b) => a + b));
const PLACES = [...twos.map((code) => code.toUpperCase()), ...Array.from({ length: 1000 }, (_, code) => String(code).padStart(3, "0"))];
const SCRIPTS = "Arab Armn Beng Bopo Cher Cyrl Deva Ethi Geor Grek Gujr Guru Hang Hani Hans Hant Hebr Hira Jpan Kana Khmr Knda Kore Laoo Latn Mlym Mong Mymr Orya Sinh Taml Telu Tfng Thaa Thai Tibt".split(" ");
const FIELDS = "era year quarter month weekOfYear weekday day dayPeriod hour minute second timeZoneName".split(" ");
/** Languages with a country or a script that have a name of their own in many languages, such as "British English". */
const DIALECTS = "ar-001 az-Arab de-AT de-CH en-AU en-CA en-GB en-US es-419 es-ES es-MX fa-AF fr-CA fr-CH hi-Latn nds-NL nl-BE pt-BR pt-PT ro-MD sr-ME sw-CD zh-Hans zh-Hant".split(" ");
/** The countries of a language can be more like one of these than like the language itself. */
const GROUPS = ["en-001", "es-419", "zh-Hant", "zh-Hant-HK", "sr-Latn"];

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const namer = (locale, type, options) => {
  const names = new Intl.DisplayNames(locale, { type, fallback: "none", ...options });
  return (code) => { try { return names.of(code); } catch { return undefined; } };
};
const listOf = (codes, find) => Object.fromEntries(codes.map((code) => [code, find(code)]).filter(([, name]) => name !== undefined));
/** Only those that are different. */
const other = (list, usual) => Object.fromEntries(Object.entries(list).filter(([code, name]) => name !== usual[code]));

const english = namer("en", "language"), knows = (locale) => new Intl.DisplayNames(locale, { type: "region" }).resolvedOptions().locale === locale;
/** A few languages in another script have hardly any names. */
const hasNames = (locale) => namer(locale, "language", { languageDisplay: "standard" })("sr-Latn-RS") !== undefined;
// Languages that nobody writes programs in have only an English name here.
const everyLanguage = [...twos, ...threes].filter((code) => english(code) !== undefined), mostLanguages = everyLanguage.filter((code) => code.length === 2 || new Intl.NumberFormat(code).resolvedOptions().locale === code);
const places = PLACES.filter((code) => namer("en", "region")(code) !== undefined && new Intl.Locale(`und-${code}`).region === code);

/** All names in a language. */
const namesOf = (locale) => {
  const isEnglish = /^en\b/.test(locale), made = {}, language = namer(locale, "language"), short = namer(locale, "language", { style: "short" }), plain = namer(locale, "language", { languageDisplay: "standard" });
  made.region = listOf(places, namer(locale, "region"));
  made.shortRegion = other(listOf(places, namer(locale, "region", { style: "short" })), made.region);
  made.language = listOf((isEnglish ? everyLanguage : mostLanguages).filter((code) => new Intl.Locale(code).language === code), (code) => language(code) ?? (english(code).toLowerCase() === code ? code : undefined));
  made.shortLanguage = other(listOf(Object.keys(made.language), short), made.language);
  // Names that are only put together from two others need no place here.
  made.dialect = other(listOf(DIALECTS, language), listOf(DIALECTS, plain));
  made.shortDialect = other(listOf(DIALECTS, short), { ...listOf(DIALECTS, namer(locale, "language", { style: "short", languageDisplay: "standard" })), ...made.dialect });
  // Node leaves out names that are just like the code, such as "Thai" in German.
  made.script = listOf(SCRIPTS, (code) => namer(locale, "script")(code) ?? code);
  made.currency = listOf(Intl.supportedValuesOf("currency"), namer(locale, "currency"));
  made.calendar = listOf(Intl.supportedValuesOf("calendar"), namer(locale, "calendar"));
  for (const [name, style] of [["dateTimeField", "long"], ["shortDateTimeField", "short"], ["narrowDateTimeField", "narrow"]]) made[name] = listOf(FIELDS, namer(locale, "dateTimeField", { style }));
  // "Serbian (Serbia)" and "Serbian (Latin, Serbia)" show what is around and between the parts.
  const start = language("sr"), [open, close] = plain("sr-RS").slice(start.length).split(made.region.RS), latin = `${start}${open}${made.script.Latn}`;
  if (!plain("sr-Latn-RS").startsWith(latin)) throw new Error(`${locale} has other names inside of names`);
  made.around = [open, close, plain("sr-Latn-RS").slice(latin.length, -(made.region.RS.length + close.length))];
  return made;
};

// These are only stored where they are different, one by one.
const MERGED = ["region", "language", "script", "currency", "calendar", "dateTimeField", "shortDateTimeField", "narrowDateTimeField"];
const textOf = (parent, made, whole = {}) => {
  const rest = Object.entries(made).filter(([name, list]) => !same(list, whole[name])).map(([name, list]) => [name, MERGED.includes(name) ? other(list, whole[name] ?? {}) : list]);
  const joined = rest.map(([name, list]) => [name, Array.isArray(list) ? list : Object.entries(list).map(([code, text]) => { if (/[|=]/.test(text)) throw new Error(text); return `${code}=${text}`; }).join("|")]);
  return JSON.stringify({ parent, ...Object.fromEntries(joined) });
};
const usual = namesOf("en"), lines = [];
for (const language of LANGUAGES) {
  const parents = new Map(language === "en" ? [] : [["en", usual]]), tags = ["", "-Latn", "-Cyrl", "-Arab", "-Hans", "-Hant", "-Deva", "-Guru"].flatMap((script) => ["", ...PLACES.map((place) => `-${place}`)].map((place) => language + script + place)).filter(knows), named = tags.filter(hasNames);
  const isParent = (tag) => tag === language || GROUPS.includes(tag);
  for (const tag of [...named.filter(isParent), ...named.filter((tag) => !isParent(tag))]) {
    const made = namesOf(tag), text = parents.size ? [...parents].map(([parent, whole]) => textOf(parent, made, whole)).sort((a, b) => a.length - b.length)[0] : textOf(undefined, made);
    if (tag === language) parents.clear();
    if (isParent(tag)) parents.set(tag, made);
    // A country that is just like its language needs no line.
    if (text !== JSON.stringify({ parent: language })) lines.push(`  ${JSON.stringify(tag)}: ${text}`);
  }
}
console.log(`{\n${lines.join(",\n")}\n}`);
