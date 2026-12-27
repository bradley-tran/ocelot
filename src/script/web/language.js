// === Sorting ===
/** Special orders that some languages have, besides `emoji` and `eor`, which all have. */
const ORDERS = { ar: ["compat"], bn: ["trad"], de: ["phonebk"], es: ["trad"], fi: ["trad"], ja: ["unihan"], kn: ["trad"], ko: ["unihan"], ln: ["phonetic"], si: ["dict"], sv: ["trad"], vi: ["trad"], zh: ["pinyin", "stroke", "unihan", "zhuyin"] };
/** Languages with letters that are not found with others when searching. In all others, "đ" is found with "d". */
const STRICT = "az bs ca da es fi fo gl hr is kl nb nn se sk smn sr-Latn sv tr".split(" ");
const sortings = new Map();
/** The number of a way to sort. */
const sortingOf = (...wishes) => {
  const key = wishes.join();
  if (!sortings.has(key)) sortings.set(key, host.sorting(...wishes));
  return sortings.get(key);
};
const compareTexts = (sorting, a, b) => (a === b ? 0 : host.compare(sorting, a, b));
class Collator extends Format {
  constructor(locales, options) {
    super(locales, {});
    options ??= {};
    const { locale } = findLook(locales), { language, script, region } = locale, usage = choice(options, "usage", ["sort", "search"], "sort");
    const own = OLD_NAMES[language] ?? language, orders = ["emoji", "eor", ...(ORDERS[own] ?? [])], order = [options.collation, locale.collation].find((name) => orders.includes(name));
    if (options.collation !== undefined && !/^[a-z\d]{3,8}(-[a-z\d]{3,8})*$/i.test(options.collation)) throw new RangeError(`"${options.collation}" is not a collation`);
    const numeric = options.numeric === undefined ? locale.numeric : !!options.numeric, wish = /^(upper|lower|false)$/.test(locale.caseFirst) ? locale.caseFirst : undefined, caseFirst = choice(options, "caseFirst", ["upper", "lower", "false"], wish);
    const sensitivity = choice(options, "sensitivity", ["base", "accent", "case", "variant"], "variant"), ignorePunctuation = options.ignorePunctuation === undefined ? undefined : !!options.ignorePunctuation;
    // In German, one finds "Müller" with "Mueller", but not with "Muller".
    const name = usage === "sort" ? [own, script, region].filter(Boolean).join("-") : own === "de" ? own : [`${own}-${script}`, own].find((name) => STRICT.includes(name)) ?? "und", kind = usage === "sort" ? order : own === "de" ? "phonebk" : undefined;
    const wishes = `${kind ? `-co-${kind}` : ""}${caseFirst ? `-kf-${caseFirst}` : ""}${numeric ? "-kn" : ""}`;
    const sorting = sortingOf(name + (wishes && `-u${wishes}`), sensitivity, ignorePunctuation), isTaiwanese = script ? script === "Hant" : /^(TW|HK|MO)$/.test(region);
    hide(this, { [KINDS]: {
      locale: nameOf(locale, { collation: order, numeric, caseFirst }), usage, sensitivity, ignorePunctuation: ignorePunctuation ?? own === "th",
      collation: usage === "search" ? "default" : order ?? (own !== "zh" ? "default" : isTaiwanese ? "stroke" : "pinyin"), numeric, caseFirst: caseFirst ?? (/^(da|mt)$/.test(own) ? "upper" : "false"),
    }, [STATE]: sorting });
  }
  get compare() {
    const sorting = this[STATE], { usage, sensitivity } = this[KINDS];
    // Some Arabic letters are found with others.
    const plain = (text) => String(text).replace(/[آأإؤئىة]/g, (letter) => "اااويىه"["آأإؤئىة".indexOf(letter)]);
    return (this[KEPT] ??= usage === "search" && /^(base|case)$/.test(sensitivity) ? (a, b) => compareTexts(sorting, plain(a), plain(b)) : (a, b) => compareTexts(sorting, String(a), String(b)));
  }
  resolvedOptions() { return { ...this[KINDS] }; }
}
const usualSortings = new Map();
/** Compares only two texts, which scripts often do for a lot of them. */
const compareOnce = (locales, options, a, b) => {
  let key = locales;
  if (options !== undefined || typeof locales === "object") {
    const { usage, sensitivity, ignorePunctuation, numeric, caseFirst, collation } = options ?? {};
    key = `${locales} ${usage} ${sensitivity} ${ignorePunctuation === undefined ? "" : !!ignorePunctuation} ${numeric === undefined ? "" : !!numeric} ${caseFirst} ${collation}`;
  }
  let compare = usualSortings.get(key);
  if (!compare) usualSortings.set(key, compare = new Collator(locales, options).compare);
  return compare(a, b);
};

// === Other texts ===
class Segmenter extends Format {
  segment(input) {
    input = String(input);
    const { granularity = "grapheme" } = this[KINDS];
    const pattern = granularity === "word" ? /[\p{L}\p{N}\p{M}'’_]+|\s+|[^]/gu : granularity === "sentence" ? /[^.!?]+[.!?]*\s*|[.!?]+\s*/gu : /\p{RI}\p{RI}|\r\n|\P{M}(?:\p{M}|\u200d\P{M}|[\u{1f3fb}-\u{1f3ff}])*|[^]/gu;
    const list = [...input.matchAll(pattern)].map(({ 0: segment, index }) => ({ segment, index, input, ...(granularity === "word" && { isWordLike: /[\p{L}\p{N}]/u.test(segment) }) }));
    return { containing: (at = 0) => list.findLast(({ index }) => index <= at), [Symbol.iterator]: () => list[Symbol.iterator]() };
  }
}

// === Names of countries, languages and more ===
// All of them are in `names.json`, which `names.mjs` has made. A list looks like `DE=Germany|FR=France` there.
const namings = new Map(), nameLists = new Map();
const namingOf = (language) => {
  if (!namings.has(language)) namings.set(language, JSON.parse(host.naming(language) ?? "null"));
  return namings.get(language);
};
/** These are complete. The others are only complete together with those of the parent. */
const COMPLETE = ["shortRegion", "shortLanguage", "dialect", "shortDialect"];
const nameTable = (language, kind) => {
  const key = `${kind} ${language}`;
  if (!nameLists.has(key)) {
    const { parent, [kind]: list } = namingOf(language), others = parent && (list === undefined || !COMPLETE.includes(kind)) ? nameTable(parent, kind) : {};
    nameLists.set(key, list === undefined ? others : { ...others, ...Object.fromEntries(list.split("|").map((name) => name.split("="))) });
  }
  return nameLists.get(key);
};
/** What is around and between the parts of a name such as "Serbian (Latin, Serbia)". */
const aroundIn = (language) => { const { parent, around } = namingOf(language); return around ?? aroundIn(parent); };
const OLD_REGIONS = { AN: "CW", BU: "MM", CS: "RS", DD: "DE", DY: "BJ", FX: "FR", HV: "BF", NH: "VU", RH: "ZW", SU: "RU", TP: "TL", UK: "GB", VD: "VN", YD: "YE", YU: "RS", ZR: "CD" };
const upper = (code) => code.toUpperCase();
/** How codes look, and how they are written. */
const NAMED = {
  language: [/^([a-z]{2,3}|[a-z]{5,8})(?:-([a-z]{4}))?(?:-([a-z]{2}|\d{3}))?((?:-(?:[a-z\d]{5,8}|\d[a-z\d]{3}))*)$/i],
  region: [/^([a-z]{2}|\d{3})$/i, (code) => OLD_REGIONS[upper(code)] ?? upper(code)],
  script: [/^[a-z]{4}$/i, (code) => upper(code[0]) + code.slice(1).toLowerCase()],
  currency: [/^[a-z]{3}$/i, upper],
  calendar: [/^[a-z\d]{3,8}(-[a-z\d]{3,8})*$/i, (code) => code.toLowerCase()],
  dateTimeField: [/^(era|year|quarter|month|weekOfYear|weekday|day|dayPeriod|hour|minute|second|timeZoneName)$/, String],
};
/** The name of a language in the language `own`, with a script, a country or variants. */
const languageName = (own, { style, fallback, languageDisplay }, language, script, region, variants) => {
  const isShort = style !== "long", find = (kind, code) => (isShort ? nameTable(own, `short${kind}`)[code] : undefined) ?? nameTable(own, kind.toLowerCase())[code];
  language = language.toLowerCase();
  if (language !== "no" && OLD_NAMES[language]) [language, script = script] = OLD_NAMES[language].split("-");
  script &&= NAMED.script[1](script);
  region &&= NAMED.region[1](region);
  const code = script && region ? undefined : script ?? region, dialect = code && languageDisplay === "dialect" ? find("Dialect", `${language}-${code}`) : undefined;
  const parts = [...(dialect ? [] : [script && nameTable(own, "script")[script], region && find("Region", region)]), ...variants.split("-").slice(1).map(upper)], codes = dialect ? [] : [script, region];
  const name = dialect ?? find("Language", language);
  // A part without a name is only fine if codes may show up.
  if ((!name || parts.some((part, index) => codes[index] && !part)) && fallback === "none") return undefined;
  const [open, close, between] = aroundIn(own), brackets = { "(": "[", ")": "]", "（": "［", "）": "］" };
  const shown = parts.map((part, index) => (part ?? codes[index])?.replace(/[()（）]/g, (sign) => brackets[sign])).filter(Boolean);
  return (name ?? language) + (shown.length ? open + shown.join(between) + close : "");
};
class DisplayNames extends Format {
  constructor(locales, options) {
    super(locales, {});
    if (options?.type === undefined) throw new TypeError("The type of the names is missing");
    const { locale } = findLook(locales), style = choice(options, "style", ["narrow", "short", "long"], "long"), type = choice(options, "type", Object.keys(NAMED)), fallback = choice(options, "fallback", ["code", "none"], "code"), languageDisplay = choice(options, "languageDisplay", ["dialect", "standard"], "dialect");
    hide(this, { [KINDS]: { locale: locale.baseName, style, type, fallback, ...(type === "language" && { languageDisplay }) }, [STATE]: closest(locale, (name) => namingOf(name) && name) });
  }
  of(code) {
    code = String(code);
    const { type, style, fallback } = this[KINDS], [pattern, written] = NAMED[type], language = this[STATE];
    if (!pattern.test(code)) throw new RangeError(`"${code}" is not a ${type}`);
    if (type === "language") return languageName(language, this[KINDS], ...pattern.exec(code).slice(1));
    const own = written(code), isShort = style !== "long", kind = isShort && type === "dateTimeField" ? `${style}DateTimeField` : type;
    return (isShort && type === "region" ? nameTable(language, "shortRegion")[own] : undefined) ?? nameTable(language, kind)[own] ?? (fallback === "code" ? own : undefined);
  }
  resolvedOptions() { return { ...this[KINDS] }; }
}
const Intl = { PluralRules, RelativeTimeFormat, ListFormat, Segmenter, DisplayNames, Locale };
// These can also be called without `new`.
for (const [name, made] of Object.entries({ DateTimeFormat, NumberFormat, Collator })) Intl[name] = new Proxy(made, { apply: (target, _, args) => new target(...args) });
hide(Intl, {
  getCanonicalLocales(locales) { return [locales ?? []].flat().map((tag) => new Locale(tag).baseName); },
  supportedValuesOf(kind) {
    const lists = {
      calendar: () => Object.keys(nameTable("en", "calendar")), collation: () => ["emoji", "eor", ...Object.values(ORDERS).flat()], currency: () => Object.keys(nameTable("en", "currency")), numberingSystem: () => Object.keys(sharedLook("digits")),
      timeZone: () => [...host.zone_names().filter((name) => /^(Africa|America|Antarctica|Arctic|Asia|Atlantic|Australia|Europe|Indian|Pacific)\//.test(name)), "UTC"], unit: () => Object.keys(lookOf("en").units),
    };
    if (!Object.hasOwn(lists, kind)) throw new RangeError(`"${kind}" has no list of values`);
    return [...new Set(lists[kind]())].sort();
  },
  [Symbol.toStringTag]: "Intl",
});
expose({ Intl });
const dateText = (date, locales, options, wanted) => {
  if (Number.isNaN(date.getTime())) return "Invalid Date";
  const names = ["dateStyle", "timeStyle", ...("day" in wanted ? DATE_FIELDS : []), ...("hour" in wanted ? [...TIME_FIELDS, "dayPeriod", "fractionalSecondDigits"] : [])];
  return new DateTimeFormat(locales, names.some((name) => options?.[name] !== undefined) ? options : { ...options, ...wanted }).format(date);
};
hide(EngineDate.prototype, {
  toLocaleDateString(locales, options) { return dateText(this, locales, options, DATE_PARTS); },
  toLocaleTimeString(locales, options) { return dateText(this, locales, options, TIME_PARTS); },
  toLocaleString(locales, options) { return dateText(this, locales, options, { ...DATE_PARTS, ...TIME_PARTS }); },
});
hide(Number.prototype, { toLocaleString(locales, options) { return numberText(Number(this), locales, options); } });
hide(BigInt.prototype, { toLocaleString(locales, options) { return numberText(BigInt(this), locales, options); } });
hide(String.prototype, {
  localeCompare(other, locales, options) { return compareOnce(locales, options, this, other); },
});
