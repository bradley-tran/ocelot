// === How languages write dates and numbers ===
// All of this is in `languages.json`, which `languages.mjs` has made. It also explains the patterns.
const looks = new Map(), OLD_NAMES = { no: "nb", iw: "he", in: "id", ji: "yi", jw: "jv", tl: "fil", mo: "ro", sh: "sr-Latn", bh: "bho", tw: "ak" };
/** Tables are only complete together with those of the parent. */
const TABLES = ["dates", "times", "symbols", "signs", "shortSigns", "units", "moneyNames", "relative", "lists"];
/** What there is to know about a language, or about one in a country, if that has something of its own. */
const lookOf = (name) => {
  if (!looks.has(name)) {
    const text = /^[a-z]{2,3}(-|$)/i.test(name) ? host.look(name) : null, own = text ? JSON.parse(text) : null;
    if (own) {
      const base = own.parent ? lookOf(own.parent) : {};
      // Patterns of dates have all their keys behind them.
      for (const name of ["dates", "times"]) own[name] = Object.fromEntries(Object.entries(own[name] ?? {}).flatMap(([pattern, keys]) => keys.split(" ").map((key) => [key, pattern])));
      for (const name of TABLES) own[name] = { ...base[name], ...own[name] };
      looks.set(name, { ...base, ...own, zones: {} });
    } else looks.set(name, null);
  }
  return looks.get(name);
};
const shared = {};
/** What all languages have in common: `digits`, `decimals`, `plurals`, `weeks` or `zones`. */
const sharedLook = (name) => (shared[name] ??= JSON.parse(host.look(name)));

const KEYWORDS = { ca: "calendar", co: "collation", hc: "hourCycle", kf: "caseFirst", kn: "numeric", nu: "numberingSystem" };
class Locale {
  constructor(tag, options) {
    const parts = String(tag).split("-"), end = parts.findIndex((part, index) => index && part.length === 1), [language, ...rest] = end < 0 ? parts : parts.slice(0, end);
    const wishes = { language: language.toLowerCase(), script: rest.find((part) => /^[a-z]{4}$/i.test(part)), region: rest.find((part) => /^([a-z]{2}|\d{3})$/i.test(part)) };
    // Wishes such as `-u-nu-latn`. One without a value is a yes.
    const from = parts.findIndex((part) => /^u$/i.test(part));
    for (let at = from + 1, name; from > 0 && at < parts.length && parts[at].length > 1; at++) {
      if (parts[at].length === 2) { name = KEYWORDS[parts[at].toLowerCase()]; if (name) wishes[name] = ""; }
      else if (name) wishes[name] += (wishes[name] && "-") + parts[at].toLowerCase();
    }
    for (const [name, value] of Object.entries(options ?? {})) if (value !== undefined) wishes[name] = value;
    this.language = wishes.language;
    this.script = wishes.script && wishes.script[0].toUpperCase() + wishes.script.slice(1).toLowerCase();
    this.region = wishes.region?.toUpperCase();
    this.baseName = [this.language, this.script, this.region].filter(Boolean).join("-");
    for (const name of Object.values(KEYWORDS)) this[name] = name === "numeric" ? /^(|true)$/.test(wishes.numeric ?? "no") : wishes[name] === undefined ? undefined : String(wishes[name]);
  }
  maximize() { return this; }
  minimize() { return this; }
  getWeekInfo() {
    const place = this.region ?? this.language, [week] = Object.entries(sharedLook("weeks")).find(([, names]) => names.split(" ").includes(place)) ?? ["1 6 7"], [firstDay, ...weekend] = week.split(" ").map(Number);
    return { firstDay, weekend };
  }
  get weekInfo() { return this.getWeekInfo(); }
  getTextInfo() { return { direction: /^(ar|fa|he|ps|ug|ur|yi)$/.test(this.language) ? "rtl" : "ltr" }; }
  get textInfo() { return this.getTextInfo(); }
  toString() {
    const wishes = Object.entries(KEYWORDS).filter(([, name]) => this[name] || this[name] === "").map(([key, name]) => (this[name] === true || !this[name] ? `-${key}` : `-${key}-${this[name]}`));
    return this.baseName + (wishes.length ? `-u${wishes.join("")}` : "");
  }
}

/** What is known about a language, the closest match first. */
const closest = ({ language, script, region }, find) => {
  const name = OLD_NAMES[language] ?? language;
  return (script && region && find(`${name}-${script}-${region}`)) || (script && find(`${name}-${script}`)) || (region && find(`${name}-${region}`)) || find(name);
};
const knownLook = (locale) => closest(locale, lookOf);
const found = new Map();
/** The first of these languages that is known, or else American English. */
const findLook = (locales) => {
  for (const tag of [locales ?? [], "en-US"].flat()) {
    const name = String(tag);
    if (!found.has(name)) { const locale = new Locale(name); found.set(name, { locale, look: knownLook(locale) }); }
    if (found.get(name).look) return found.get(name);
  }
};
/** Changes the usual digits to those of a language. */
const withDigits = (text, system) => {
  if (system === "latn") return text;
  const digits = [...sharedLook("digits")[system]];
  return text.replace(/\d/g, (digit) => digits[digit]);
};
/** The digits that the page or the language wants. */
const systemOf = (wish, { locale, look }) => [wish, locale.numberingSystem].find((name) => name && Object.hasOwn(sharedLook("digits"), name)) ?? look.system;
const rules = new Map();
/** What there is about plurals in a language: rules for `cardinal` or `ordinal` numbers, or for `ranges`. */
const pluralsOf = ({ language, region }, type) => {
  const own = OLD_NAMES[language] ?? language, find = (name) => sharedLook("plurals")[type].find(([names]) => names.split(" ").includes(name))?.[1];
  return (region && find(`${own}-${region}`)) ?? find(own) ?? {};
};
/** The rules for the kinds of plurals in a language, read from a text such as `i = 1 and v = 0 or n = 2..4`. */
const rulesOf = (locale, type) => {
  const key = `${type} ${locale.baseName}`;
  if (!rules.has(key)) {
    const read = (rule) => rule.split(" or ").map((all) => all.split(" and ").map((one) => { const [, name, part, not, values] = /^(\w)(?: % (\d+))? (!?)= (.*)$/.exec(one); return { name, part, not: !!not, values: values.split(",").map((range) => range.split("..").map(Number)) }; }));
    rules.set(key, Object.entries(pluralsOf(locale, type)).map(([kind, rule]) => [kind, read(rule)]));
  }
  return rules.get(key);
};
/** The kind of plural for a number that is written like this. How it is written matters: "1 mile", but "1.0 miles". With
 * `c6` at the end, it is a number of millions. */
const pluralOf = (locale, text, type = "cardinal") => {
  const [, start, part = "", power = 0] = /^(\d+)(?:\.(\d+))?(?:c(\d+))?$/.exec(text), whole = start + part.slice(0, power).padEnd(power, "0"), rest = part.slice(power), short = rest.replace(/0+$/, "");
  const numbers = { n: Number(`${whole}.${rest}`), i: Number(whole), v: rest.length, w: short.length, f: Number(rest), t: Number(short), c: Number(power), e: Number(power) };
  const valueOf = ({ name, part }) => (!part ? numbers[name] : name === "i" || (name === "n" && !short) ? Number(BigInt(whole) % BigInt(part)) : numbers[name] % part);
  const fits = (rule) => { const value = valueOf(rule); return rule.values.some(([from, to = from]) => Number.isInteger(value) && value >= from && value <= to) !== rule.not; };
  return rulesOf(locale, type).find(([, rule]) => rule.some((all) => all.every(fits)))?.[0] ?? "other";
};
/** The name of a language, with the wishes from it that count. */
const nameOf = (locale, wishes) => new Locale(locale.baseName, Object.fromEntries(Object.entries(wishes).filter(([name, value]) => value !== undefined && locale[name] === value))).toString();
/** Texts that are the same for all kinds of plurals are stored only once. */
const forKind = (texts, kind) => (typeof texts === "string" ? texts : texts[kind()] ?? texts.other);
/** Lists for `long`, `short` and `narrow` end where the rest is the same. */
const forSize = (list, size) => list[Math.min(["long", "short", "narrow"].indexOf(size), list.length - 1)];

const KINDS = Symbol("options");
class Format {
  constructor(_, options) { hide(this, { [KINDS]: { ...options } }); }
  resolvedOptions() { return { locale: "en-US", numberingSystem: "latn", ...this[KINDS] }; }
  static supportedLocalesOf(locales) { return [locales ?? []].flat().filter((tag) => knownLook(new Locale(tag))).map(String); }
}
/** One of the values that a page can choose from. */
const choice = (options, name, values, usual) => {
  const value = options[name];
  if (value === undefined) return usual;
  if (!values.includes(String(value))) throw new RangeError(`"${value}" is not a value of ${name}`);
  return String(value);
};
const join = (parts) => parts.map((part) => part.value).join("");
const two = (number) => String(number).padStart(2, "0");
const pieces = new Map();
/** The pieces of a pattern: a letter and its number, or the text between them. */
const piecesOf = (pattern) => {
  if (!pieces.has(pattern)) pieces.set(pattern, [...pattern.matchAll(/\{([^{}])([^{}]*)\}|[^{]+/g)].map(([text, letter, more]) => ({ text, letter, width: (more?.length ?? 0) + 1 })));
  return pieces.get(pattern);
};

