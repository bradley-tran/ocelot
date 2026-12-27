// Takes from Node how dates and numbers look in all languages it knows, and writes `languages.json`, which
// `language.js` reads:
//   node languages.mjs > languages.json
// Each language has a line of its own, and only has what is different from its parent there.
// Patterns of dates have the letters of Unicode in braces, such as `{MMM} {d}, {y}`. The keys say how the weekday, the
// year, the month and the day are wanted: `s` short, `l` long, `w` narrow, `n` numeric, `2` two digits, `-` not.
// Keys of times do the same for the hour, the minute and the second, with `12` or `23` if the page asks for
// such a clock, and with `z` if the name of the time zone follows. A pattern is followed by all its keys.
// Patterns of numbers have `{0}` for the digits, `{$}` for the currency, and `{-}`, `{+}` and `{%}` for these signs.
import { execFile } from "node:child_process";
import { readFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { fileURLToPath } from "node:url";

const ALL = "af am ar as az be bg bn bs ca cs cy da de el en es et eu fa fi fil fr ga gl gu he hi hr hu hy id is it ja ka kk km kn ko ky lo lt lv mk ml mn mr ms my nb ne nl or pa pl ps pt ro ru si sk sl so sq sr sv sw ta te th tk tr uk ur uz vi zh zu".split(" ");
/** The countries of a language can be more like one of these than like the language itself. */
const GROUPS = ["en-001", "en-150", "es-419", "pt-PT", "zh-Hant", "zh-Hant-HK", "sr-Latn", "ar-EG", "fr-CA"];
const LETTERS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"], REGIONS = [...LETTERS.flatMap((a) => LETTERS.map((b) => a + b)), "419", "001", "150"];
const SCRIPTS = ["", "-Latn", "-Cyrl", "-Arab", "-Hans", "-Hant", "-Deva", "-Guru"];
const WIDTHS = { s: "short", l: "long", w: "narrow", n: "numeric", 2: "2-digit" }, SIZES = ["long", "short", "narrow"];
const DAY = 864e5, year = Array.from({ length: 365 }, (_, day) => new Date(Date.UTC(2026, 0, 1 + day, 3, 4, 9)));
const dayDates = Array.from({ length: 7 }, (_, day) => new Date(Date.UTC(2026, 2, 1 + day)));
const partOf = (made, date, type) => made.formatToParts(date).find((part) => part.type === type)?.value;
const wanted = (names, key) => Object.fromEntries(names.map((name, index) => [name, WIDTHS[key[index]]]).filter(([, width]) => width));
const combine = (...lists) => lists.reduce((all, list) => all.flatMap((start) => [...list].map((end) => start + end)), [""]);
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// === Dates ===
const datesOf = (locale) => {
  // Digits are read here, so they have to be the usual ones.
  const format = (options) => new Intl.DateTimeFormat(locale, { timeZone: "UTC", numberingSystem: "latn", ...options });
  const calendar = format({}).resolvedOptions().calendar, numbers = new Intl.DateTimeFormat("en", { timeZone: "UTC", calendar, month: "numeric", day: "numeric" });
  const placeOf = (date) => ["month", "day"].map((type) => Number(partOf(numbers, date, type)));
  const monthDates = Array.from({ length: 12 }, (_, month) => year.find((date) => same(placeOf(date), [month + 1, 5])));
  // A Monday in the first month, or another one with a single digit, shows how small numbers are written.
  const morning = year.find((date) => date.getUTCDay() === 1 && placeOf(date).every((number) => number < 10)), [here] = placeOf(morning);
  // Many languages have other names for months and days within a date. Some have only numbers in most places.
  const names = (type, dates) => {
    const number = "numeric", places = [{}, { day: number }, { year: number }, { day: number, year: number }, { day: "2-digit" }, { month: number, day: number }, { weekday: "long", month: "long", day: number, year: number }];
    const lists = SIZES.map((width) => {
      const all = places.map((options) => dates.map((date) => partOf(format({ ...options, [type]: width }), date, type))), named = all.filter((list) => !/^\d+$/.test(list[0]));
      return named.length ? named : all;
    });
    return [lists.map((list) => list.find((one) => !same(one, list[0])) ?? list[0]), lists.map((list) => list[0])];
  };
  const [months, monthsAlone] = names("month", monthDates), [days, daysAlone] = names("weekday", dayDates);
  const made = { months, monthsAlone, days, daysAlone };
  made.calendar = calendar;
  const hours = format({ hour: "numeric", hour12: true });
  made.halves = [morning, new Date(+morning + DAY / 2)].map((date) => partOf(hours, date, "dayPeriod"));
  made.clock = format({ hour: "numeric" }).resolvedOptions().hourCycle.slice(1);
  const letter = ({ type, value }) => {
    const two = /^0\d$/.test(value) ? 2 : 1;
    if (type === "literal") return value;
    if (type === "year") return value.length === 2 ? "{yy}" : "{y}";
    if (type === "month" && /^\d+$/.test(value)) return `{${"M".repeat(two)}}`;
    const find = (lists, index, name) => { const width = lists.findIndex((list) => list[index] === value); return width < 0 ? null : `{${name.repeat([4, 3, 5][width])}}`; };
    if (type === "month") return find(made.months, here - 1, "M") ?? find(made.monthsAlone, here - 1, "L");
    if (type === "weekday") return find(made.days, 1, "E") ?? find(made.daysAlone, 1, "c");
    // Some languages have more names for parts of the day than two.
    if (type === "dayPeriod") return value === made.halves[0] ? "{a}" : "{B}";
    if (type === "timeZoneName") return "{z}";
    if (type === "era") { made.era ??= value; return value === made.era ? "{G}" : null; }
    return `{${{ day: "d", hour: "h", minute: "m", second: "s" }[type].repeat(two)}}`;
  };
  const patternOf = (options) => {
    const letters = format(options).formatToParts(morning).map(letter);
    if (letters.some((part) => part === null)) throw new Error(`${locale} ${JSON.stringify(options)} ${format(options).format(morning)}`);
    // Names that are the same here can still be different for other months and days.
    for (const [type, within, alone, letter, other, dates] of [["month", months, monthsAlone, "M", "L", monthDates], ["weekday", days, daysAlone, "E", "c", dayDates]]) {
      const named = letters.findIndex((part) => new RegExp(`^\\{${letter}{3}`).test(part)), list = [1, 0, 2][letters[named]?.length - 5];
      const index = named < 0 ? -1 : within[list].findIndex((name, index) => name !== alone[list][index]);
      if (index >= 0 && partOf(format(options), dates[index], type) === alone[list][index]) letters[named] = letters[named].replaceAll(letter, other);
    }
    return letters.join("");
  };
  const TIMES = /hour|minute|dayPeriod/;
  /** The pattern of a date, and what comes between that and a time. A few dates are different with a time, or come after it:
   * then these are the texts before and after the time, with `@` for the same date, and `2` if the hour gets two digits only here. */
  const both = (options, time) => {
    const date = patternOf(options), parts = format({ ...options, ...time }).formatToParts(morning), whole = parts.map(letter), clock = patternOf(time);
    let texts = whole.join("").split(clock), two = "";
    if (texts.length < 2) { texts = whole.join("").split(clock.replace("{h}", "{hh}")); two = "|2"; }
    if (texts.length < 2) { const [first, last] = [parts.findIndex(({ type }) => TIMES.test(type)), parts.findLastIndex(({ type }) => TIMES.test(type))]; texts = [whole.slice(0, first).join(""), whole.slice(last + 1).join("")]; two = ""; }
    const [start, end] = texts;
    return start.startsWith(date) && !end && !two ? `${date}|${start.slice(date.length)}` : `${date}||${start.replace(date, "@")}|${end.replace(date, "@")}${two}`;
  };
  made.dates = {};
  for (const key of combine("-slw", "-n2", "-n2lsw", "-n2")) {
    if (key === "----") continue;
    made.dates[key] = both(wanted(["weekday", "year", "month", "day"], key), { hour: "numeric", minute: "2-digit" });
  }
  for (const dateStyle of ["full", "long", "medium", "short"]) made.dates[dateStyle] = both({ dateStyle }, { timeStyle: "short" });
  made.times = {};
  for (const key of combine("-n2", "-n2", "-n2")) {
    if (key === "---") continue;
    const options = wanted(["hour", "minute", "second"], key);
    for (const clock of key[0] === "-" ? [""] : ["", "12", "23"]) {
      const wish = { ...options, ...(clock && { hourCycle: `h${clock}` }) };
      made.times[key + clock] = patternOf(wish);
      made.times[`${key}${clock}z`] = patternOf({ ...wish, timeZoneName: "short" });
    }
  }
  for (const timeStyle of ["short", "medium", "long", "full"]) {
    made.times[timeStyle] = patternOf({ timeStyle });
    for (const [clock, hour12] of [["12", true], ["23", false]]) made.times[timeStyle + clock] = patternOf({ timeStyle, hour12 });
  }
  const lastOf = (parts, place) => parts.formatToParts(morning).at(place).value;
  const zoned = (options) => { const parts = format({ ...options, timeZoneName: "short" }).formatToParts(morning); return parts.at(-1).type === "timeZoneName" ? parts.at(-2).value : " "; };
  made.zone = [zoned({ day: "numeric", month: "numeric", year: "numeric" }), zoned({ hour: "numeric", minute: "2-digit" })];
  // Distances from Greenwich: `GMT+{h}:{m}`, for both directions, first the short and then the long ones.
  const distance = (timeZone, timeZoneName) => partOf(format({ timeZone, timeZoneName }), morning, "timeZoneName");
  made.distances = ["shortOffset", "longOffset"].flatMap((name) => ["+05:30", "-05:30"].map((zone) => distance(zone, name).replace(/0?5/, (hours) => `{${"h".repeat(hours.length)}}`).replace("30", "{mm}")));
  made.point = new Intl.DateTimeFormat(locale, { second: "numeric", fractionalSecondDigits: 3 }).formatToParts(morning).at(-2).value;
  if (Object.values(made.times).some((pattern) => pattern.includes("{B}"))) {
    const clock = format({ timeStyle: "short", hour12: true });
    made.periods = Array.from({ length: 24 }, (_, hour) => partOf(clock, new Date(Date.UTC(2026, 0, 5, hour)), "dayPeriod"));
  }
  made.until = format({ dateStyle: "short" }).formatRangeToParts(new Date(Date.UTC(2025, 0, 5)), new Date(Date.UTC(2026, 1, 6))).find(({ source }) => source === "shared").value;
  return made;
};

// === Names of time zones ===
const zones = readFileSync("/usr/share/zoneinfo/tzdata.zi", "utf8").split("\n").flatMap((line) => (line.startsWith("Z ") ? [line.split(" ")[1]] : line.startsWith("L ") ? [line.split(" ")[2]] : [])).filter((name) => name !== "Factory").sort();
const seasons = [new Date(Date.UTC(2026, 0, 5)), new Date(Date.UTC(2026, 6, 5))];
const seasonsOf = new Map(zones.map((timeZone) => {
  const made = new Intl.DateTimeFormat("en", { timeZone, timeZoneName: "longOffset" });
  const [winter, summer] = seasons.map((date) => { const [, sign, hours, minutes] = /GMT([+-])(\d+):(\d+)/.exec(partOf(made, date, "timeZoneName")) ?? [, "+", 0, 0]; return Number(sign + (Number(hours) * 60 + Number(minutes))); });
  return [timeZone, summer < winter ? [...seasons].reverse() : seasons];
}));
const zoneNames = (locale, timeZone, timeZoneName) => { const made = new Intl.DateTimeFormat(locale, { timeZone, timeZoneName }); return seasonsOf.get(timeZone).map((date) => partOf(made, date, "timeZoneName")); };
/** Time zones with the same names. Languages have the numbers of these groups. */
const zoneGroups = Object.values(Object.groupBy(zones, (zone) => zoneNames("en", zone, "long").join("|")));
/** The names without and with summer time, each followed by its groups of time zones. */
const zoneNamesOf = (locale, timeZoneName, some = zones) => {
  const made = {};
  zoneGroups.forEach((group, index) => {
    if (!group.some((zone) => some.includes(zone))) return;
    const distances = zoneNames(locale, group[0], `${timeZoneName}Offset`), own = zoneNames(locale, group[0], timeZoneName).map((name, index) => (name === distances[index] ? "" : name));
    if (own.some(Boolean)) (made[own.join("|")] ??= []).push(index);
  });
  return Object.fromEntries(Object.entries(made).map(([names, list]) => [names, list.join(" ")]));
};

// === Numbers ===
const CURRENCIES = Intl.supportedValuesOf("currency"), SIMPLE = Intl.supportedValuesOf("unit");
const COMMON = "USD EUR GBP JPY CNY INR KRW CHF CAD AUD NZD SEK NOK DKK PLN CZK HUF RON RUB UAH TRY BRL MXN ARS SGD HKD TWD THB VND IDR MYR PHP ZAR ILS AED SAR".split(" ");
const RATES = ["kilometer-per-hour", "mile-per-hour", "meter-per-second", "mile-per-gallon", "liter-per-kilometer", ..."bit kilobit megabit gigabit byte kilobyte megabyte gigabyte".split(" ").map((unit) => `${unit}-per-second`)];
/** Where these signs are in the list of symbols, and how patterns show them. */
const SIGNS = { minusSign: [2, "-"], plusSign: [3, "+"], percentSign: [4, "%"] };
const DIGITS = /^(integer|group|decimal|fraction)$/;
/** The text of a part. Marks for the direction of writing next to a sign belong to that, so they can be left out. */
const signOf = (parts, type) => {
  const MARKS = /^[\u061c\u200e\u200f]+$/, at = parts.findIndex((part) => part.type === type), marksAt = (index) => (parts[index]?.type === "literal" && MARKS.test(parts[index].value) ? parts[index].value : "");
  return at < 0 ? "" : type === "percentSign" ? parts[at].value + marksAt(at + 1) : marksAt(at - 1) + parts[at].value;
};
/** What is around the digits of a number. */
const around = (parts, symbols = []) => {
  const first = parts.findIndex(({ type }) => DIGITS.test(type)), last = parts.findLastIndex(({ type }) => DIGITS.test(type));
  const text = parts.map(({ type, value }, index) => (index === first ? "{0}" : index > first && index <= last ? "" : type === "currency" ? "{$}" : value)).join("");
  return Object.entries(SIGNS).reduce((text, [type, [index, letter]]) => (symbols[index] && parts.some((part) => part.type === type) ? text.replace(symbols[index], `{${letter}}`) : text), text);
};
const symbolsOf = (locale, numberingSystem) => {
  const find = (type, value, options) => signOf(new Intl.NumberFormat(locale, { numberingSystem, ...options }).formatToParts(value), type);
  const money = { style: "currency", currency: "EUR" };
  return [find("decimal", 1.5), find("group", 1234567), find("minusSign", -1), find("plusSign", 1, { signDisplay: "always" }), find("percentSign", 1, { style: "percent" }), find("exponentSeparator", 1, { notation: "scientific" }), find("exponentMinusSign", 0.1, { notation: "scientific" }), find("infinity", Infinity), find("nan", NaN), find("decimal", 1.5, money), find("group", 1234567, money)];
};
/** Leaves out words such as "million", and the space next to them. */
const withoutSize = (parts) => {
  const at = parts.findIndex(({ type }) => type === "compact"), digits = parts.findIndex(({ type }) => DIGITS.test(type));
  if (at < 0) return parts;
  const space = at < digits ? at + 1 : at - 1;
  return parts.filter((part, index) => index !== at && !(index === space && part.type === "literal" && /^\s+$/.test(part.value)));
};
/** Leaves out the largest powers of ten if they only have more digits than the one before. */
const shortened = (table) => {
  while (table.length > 12 && table.at(-1)[0] === table.at(-2)[0] + 1 && same(table.at(-1)[1], table.at(-2)[1])) table.pop();
  return table;
};
const numbersOf = (locale) => {
  // Digits are read here, so they have to be the usual ones. What is around them is taken from those of the language.
  const format = (options) => new Intl.NumberFormat(locale, { numberingSystem: "latn", ...options }), own = (options) => new Intl.NumberFormat(locale, options);
  const { numberingSystem: system } = own({}).resolvedOptions();
  const made = { system, symbols: Object.fromEntries([...new Set(["latn", system, "arab", "arabext"])].map((name) => [name, symbolsOf(locale, name)])) };
  // How many digits the last group and the others have, and how many have to be before them.
  const groupsOf = (options) => {
    const groups = format({ useGrouping: "always", ...options }).formatToParts(12345678).filter(({ type }) => type === "integer").map(({ value }) => value.length);
    return [groups.at(-1), groups.at(-2), format({ ...options, maximumFractionDigits: 0 }).formatToParts(options.style === "percent" ? 12.34 : 1234).some(({ type }) => type === "group") ? 1 : 2];
  };
  made.groups = groupsOf({});
  made.percentGroups = groupsOf({ style: "percent" });
  made.moneyGroups = groupsOf({ style: "currency", currency: "EUR" });

  const signs = [["never", 1], ["auto", -1], ["always", 1]], one = { maximumFractionDigits: 0 };
  const withSigns = (options, size = 1) => signs.map(([signDisplay, value]) => around(withoutSize(own({ ...one, ...options, signDisplay }).formatToParts(value * size)), made.symbols[system]));
  made.plain = withSigns({});
  made.percent = withSigns({ style: "percent" }, 0.01);
  const sign = ["EUR", "GBP", "JPY"].find((currency) => /^\p{S}$/u.test(partOf(format({ style: "currency", currency, currencyDisplay: "narrowSymbol" }), 1, "currency")));
  // Letters next to digits have a space between them.
  const money = (options, size) => [{ currency: sign, currencyDisplay: "narrowSymbol" }, { currency: "CHF", currencyDisplay: "code" }].map((currency) => ["standard", "accounting"].flatMap((currencySign) => withSigns({ style: "currency", currencySign, ...currency, ...options }, size)));
  made.money = money({});
  // A few languages put it in another place if a word such as "million" follows the digits.
  made.shortMoney = money({ notation: "compact" }, 2e6);
  // Sometimes, both the sign and the name are there.
  made.moneyName = around(own({ ...one, style: "currency", currency: "EUR", currencyDisplay: "name" }).formatToParts(5)).replace(/\{\$\}(?=.*\{\$\})/, "");
  const symbols = (currencyDisplay) => Object.fromEntries(CURRENCIES.map((currency) => [currency, partOf(format({ style: "currency", currency, currencyDisplay }), 1, "currency")]));
  made.signs = symbols("symbol");
  made.shortSigns = symbols("narrowSymbol");

  // Finds a number for each kind of plural, a whole one if possible.
  const plurals = new Intl.PluralRules(locale), samples = {};
  for (const number of [...Array(121).keys(), 1000, 1e6, 0.5, 1.5, 0.1, 2.5, 10.5]) samples[plurals.select(number)] ??= number;
  const perKind = (make) => {
    const { other, ...rest } = Object.fromEntries(Object.entries(samples).map(([kind, number]) => [kind, make(number)]));
    const special = Object.entries(rest).filter(([, text]) => text !== other);
    return special.length ? { ...Object.fromEntries(special), other } : other;
  };
  const perSize = (make) => { const list = SIZES.map(make); while (list.length > 1 && same(list.at(-1), list.at(-2))) list.pop(); return list; };
  const unitsOf = (options) => { const made = format({ maximumFractionDigits: 3, ...options }); return perKind((number) => around(made.formatToParts(number))); };
  made.units = Object.fromEntries([...SIMPLE, ...RATES].map((unit) => [unit, perSize((unitDisplay) => unitsOf({ style: "unit", unit, unitDisplay }))]));
  made.moneyNames = Object.fromEntries((locale.startsWith("en") ? CURRENCIES : COMMON).map((currency) => {
    const made = format({ style: "currency", currency, currencyDisplay: "name", minimumFractionDigits: 0, maximumFractionDigits: 3 });
    return [currency, perKind((number) => made.formatToParts(number).findLast(({ type }) => type === "currency").value)];
  }));

  // How many digits are left for each power of ten from 1,000 on, and what follows them.
  const compact = (compactDisplay) => shortened(Array.from({ length: 18 }, (_, index) => {
    const power = index + 3, made = format({ notation: "compact", compactDisplay, maximumFractionDigits: 0, useGrouping: false }), exact = format({ notation: "compact", compactDisplay, maximumFractionDigits: 15, useGrouping: false });
    const shown = Number(made.formatToParts(2 * 10 ** power).find(({ type }) => type === "integer")?.value), left = String(shown).length;
    const factor = 10 ** (power + 1 - left), start = 10 ** (left - 1);
    const texts = {};
    for (const number of [...[2, 3, 5, 1.5, 7, 1.1, 2.1, 9.5, 4, 1, 2.5].map((number) => number * start), ...Array.from({ length: 121 }, (_, number) => number)]) {
      if (number < start || number >= start * 10) continue;
      const parts = exact.formatToParts(Number((number * factor).toPrecision(12)));
      if (!parts.some(({ type }) => type === "integer")) { texts.exact = around([{ type: "literal", value: parts.map(({ value }) => value).join("") }]); continue; }
      texts[plurals.select(number)] ??= around(parts);
    }
    const { other = Object.values(texts)[0], ...rest } = texts, special = Object.entries(rest).filter(([, text]) => text !== other);
    return [left, special.length ? { ...Object.fromEntries(special), other } : other];
  }));
  made.compact = [compact("short"), compact("long")];
  // "3 g/L" needs what is between two units. It is taken from one that ends like the other unit does alone.
  made.per = SIZES.map((unitDisplay, size) => {
    const first = around(format({ style: "unit", unit: "gram", unitDisplay }).formatToParts(5));
    for (const second of ["liter", "kilometer", "day", "hour", "minute", "week", "meter", "year"]) {
      const whole = around(format({ style: "unit", unit: `gram-per-${second}`, unitDisplay }).formatToParts(5)), texts = made.units[second][Math.min(size, made.units[second].length - 1)], name = (texts.one ?? texts.other ?? texts).replace("{0}", "").trim();
      if (whole.startsWith(first) && whole.endsWith(name) && whole.length > first.length + name.length) return whole.slice(first.length, -name.length);
    }
    return "/";
  });
  made.to = format({}).formatRangeToParts(3, 5).find(({ source }) => source === "shared").value;
  made.about = format({}).formatRangeToParts(3, 3).find(({ type }) => type === "approximatelySign").value;

  // === Texts with numbers ===
  made.relative = Object.fromEntries("second minute hour day week month quarter year".split(" ").map((unit) => [unit, perSize((style) => {
    const made = new Intl.RelativeTimeFormat(locale, { style, numberingSystem: "latn" }), named = new Intl.RelativeTimeFormat(locale, { style, numeric: "auto", numberingSystem: "latn" });
    const texts = [-1, 1].map((sign) => perKind((number) => around(made.formatToParts(sign * number, unit))));
    const words = [-3, -2, -1, 0, 1, 2, 3].map((number) => [number, named.formatToParts(number, unit)]).filter(([, parts]) => !parts.some(({ type }) => type === "integer"));
    return [...texts, Object.fromEntries(words.map(([number, parts]) => [number, parts.map(({ value }) => value).join("")]))];
  })]));
  made.lists = Object.fromEntries(["conjunction", "disjunction", "unit"].map((type) => [type, perSize((style) => {
    const [pair, many] = [2, 4].map((count) => new Intl.ListFormat(locale, { type, style }).format(Array(count).fill("\u0001")).split("\u0001"));
    if (pair[0] || many[0]) throw new Error(`${locale} lists ${type}`);
    // What comes between two, then between the first two of more, the next ones and the last two. A few languages end with a text.
    return [pair[1], ...many.slice(1, 4), ...(pair[2] || many[4] ? [pair[2], many[4]] : [])];
  })]));
  return made;
};

// === All languages ===
/** What is stored one by one, so that a language only needs those that are different. */
const MERGED = ["dates", "times", "symbols", "signs", "shortSigns", "units", "moneyNames", "relative", "lists"], GROUPED = ["dates", "times"];
const without = (made, other) => {
  if (!other) return made;
  const rest = {};
  for (const [name, value] of Object.entries(made)) {
    if (same(value, other[name])) continue;
    rest[name] = MERGED.includes(name) ? Object.fromEntries(Object.entries(value).filter(([key, one]) => !same(one, other[name]?.[key]))) : value;
  }
  return rest;
};
const grouped = (list) => { const made = {}; for (const [key, pattern] of Object.entries(list)) (made[pattern] ??= []).push(key); return Object.fromEntries(Object.entries(made).map(([pattern, keys]) => [pattern, keys.join(" ")])); };
const textOf = (parent, rest) => JSON.stringify({ parent, ...Object.fromEntries(Object.entries(rest).map(([name, value]) => [name, GROUPED.includes(name) ? grouped(value) : value])) });

const knows = (locale) => new Intl.NumberFormat(locale).resolvedOptions().locale === locale;
/** The lines of a language and its countries. */
const linesOf = (language, english) => {
  const bases = SCRIPTS.map((script) => language + script).filter(knows), tags = bases.flatMap((base) => [base, ...REGIONS.map((region) => `${base}-${region}`).filter(knows)]);
  const regions = [...new Set(tags.map((tag) => new Intl.Locale(tag).region).filter((region) => /^[A-Z]{2}$/.test(region)))];
  const places = language === "en" ? zones : [...new Set(["UTC", ...regions.flatMap((region) => new Intl.Locale(`und-${region}`).getTimeZones() ?? [])])].filter((zone) => seasonsOf.has(zone)).sort();
  if (tags.some((tag) => new Intl.DateTimeFormat(tag).resolvedOptions().calendar !== "gregory")) tags.push(`${language}-u-ca-gregory`);
  // Those that others are made from come first.
  const isParent = (tag) => bases.includes(tag) || GROUPS.includes(tag), parents = new Map(english && [["en-001", english]]);
  return [...tags.filter(isParent), ...tags.filter((tag) => !isParent(tag))].flatMap((tag) => {
    const made = wholeOf(tag, places);
    const texts = [...parents].map(([parent, whole]) => textOf(parent, without(made, whole))).sort((a, b) => a.length - b.length);
    // Most languages have a lot in common with international English, but not with each other.
    if (tag === language) parents.clear();
    if (isParent(tag)) parents.set(tag, made);
    // A country that is just like its language needs no line.
    const text = texts[0] ?? textOf(undefined, made);
    return text === JSON.stringify({ parent: language }) ? [] : [lineOf(tag, text)];
  });
};
const wholeOf = (tag, places) => ({ ...datesOf(tag), ...numbersOf(tag.split("-u-")[0]), longZones: zoneNamesOf(tag, "long", places), shortZones: zoneNamesOf(tag, "short") });
const lineOf = (name, text) => `  ${JSON.stringify(name)}: ${text}`;

// Each language takes a while, so many are made at the same time.
if (process.argv[2]) {
  console.log(linesOf(process.argv[2], process.argv[2] === "en" ? null : wholeOf("en-001", zones)).join(",\n"));
  process.exit();
}
const waiting = ALL.filter(knows), done = new Map();
await Promise.all(Array.from({ length: Math.ceil(availableParallelism() * 0.75) }, async () => {
  while (waiting.length) {
    const language = waiting.sort((a, b) => (b === "en") - (a === "en")).shift();
    done.set(language, await new Promise((resolve, reject) => execFile(process.execPath, [fileURLToPath(import.meta.url), language], { maxBuffer: 1e9 }, (error, text) => (error ? reject(error) : resolve(text.trimEnd())))));
  }
}));
const lines = [...done.keys()].sort().map((language) => done.get(language)), add = (name, value) => lines.push(lineOf(name, JSON.stringify(value)));
const systems = "latn arab arabext beng deva fullwide gujr guru hanidec khmr knda laoo mlym mymr orya tamldec telu thai tibt".split(" ");
add("zones", zoneGroups.map((group) => group.join(" ")));
const weeks = {};
for (const name of [...ALL.filter(knows), ...REGIONS.slice(0, -3)]) { const { firstDay, weekend } = new Intl.Locale(name.length === 2 && name === name.toUpperCase() ? `und-${name}` : name).getWeekInfo(); (weeks[[firstDay, ...weekend].join(" ")] ??= []).push(name); }
// Most countries begin the week on a Monday.
delete weeks["1 6 7"];
add("weeks", Object.fromEntries(Object.entries(weeks).map(([week, names]) => [week, names.join(" ")])));
// Node cannot say by which rules it chooses the kinds of plurals, so they come from where it has got them.
const ruleGroups = {};
for (const [type, file, key] of [["cardinal", "plurals", "plurals-type-cardinal"], ["ordinal", "ordinals", "plurals-type-ordinal"], ["ranges", "pluralRanges", "plurals"]]) {
  const answer = await fetch(`https://raw.githubusercontent.com/unicode-org/cldr-json/${process.versions.cldr}.0/cldr-json/cldr-core/supplemental/${file}.json`), groups = {};
  for (const [name, rules] of Object.entries((await answer.json()).supplemental[key])) {
    if (!ALL.includes(name.split("-")[0])) continue;
    // The kinds of both ends lead to that of the whole range: `one few`. All that is missing is `other`.
    const read = (kind) => kind.replace("pluralRule-count-", "").replace(/^pluralRange-start-(\w+)-end-(\w+)$/, "$1 $2");
    const own = Object.entries(rules).map(([kind, rule]) => [read(kind), rule.replace(/\s*@.*/, "")]).filter(([kind, rule]) => kind !== "other" && rule !== "other");
    if (own.length) (groups[JSON.stringify(Object.fromEntries(own))] ??= []).push(name);
  }
  ruleGroups[type] = Object.entries(groups).map(([rules, names]) => [names.join(" "), JSON.parse(rules)]);
}
add("plurals", ruleGroups);
add("digits", Object.fromEntries(systems.map((numberingSystem) => [numberingSystem, new Intl.NumberFormat("en", { numberingSystem, useGrouping: false, minimumIntegerDigits: 10 }).format(123456789)])));
const decimals = {};
for (const currency of CURRENCIES) { const count = new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions().maximumFractionDigits; if (count !== 2) (decimals[count] ??= []).push(currency); }
add("decimals", Object.fromEntries(Object.entries(decimals).map(([count, list]) => [count, list.join(" ")])));
console.log(`{\n${lines.join(",\n")}\n}`);
