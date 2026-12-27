// === Dates that the engine cannot read ===
const EngineDate = g.Date, MONTHS = "January February March April May June July August September October November December".split(" ");
const DAYS = "Sunday Monday Tuesday Wednesday Thursday Friday Saturday".split(" ");
const minutesOf = (zone) => {
  const [, sign, hours, minutes = 0] = /([+-])(\d{2}):?(\d{2})?$/.exec(zone) ?? [];
  return sign ? (sign === "-" ? -1 : 1) * (Number(hours) * 60 + Number(minutes)) : 0;
};
const readDate = (text) => {
  text = String(text).trim();
  const known = EngineDate.parse(text);
  if (!Number.isNaN(known)) return known;
  const build = (year, month, day, hour = 0, minute = 0, second = 0, part = 0, zone) =>
    zone === undefined ? new EngineDate(year, month, day, hour, minute, second, part).getTime()
    : EngineDate.UTC(year, month, day, hour, minute, second, part) - minutesOf(zone) * 60000;
  let found = /^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})(?:[T ]+(\d{1,2}):(\d{2})(?::(\d{2})(?:[.,](\d+))?)?\s*(Z|GMT|UTC|[+-]\d{2}:?\d{2})?)?$/i.exec(text);
  if (found) return build(found[1], found[2] - 1, found[3], found[4], found[5], found[6], found[7] ? Math.floor(Number(`0.${found[7]}`) * 1000) : 0, found[8]);
  found = /^(?:[a-z]{3,9}\.?,?\s+)?(?:([a-z]{3,9})\.?\s+(\d{1,2})(?:st|nd|rd|th)?|(\d{1,2})\s+([a-z]{3,9})\.?),?\s+(\d{4})(?:,?\s+(?:at\s+)?(\d{1,2}):(\d{2})(?::(\d{2}))?\s*(am|pm)?\s*(Z|(?:GMT|UTC)?(?:[+-]\d{2}:?\d{2})?)?)?$/i.exec(text);
  if (!found) return NaN;
  const name = (found[1] ?? found[4]).slice(0, 3).toLowerCase();
  const month = MONTHS.findIndex((other) => other.toLowerCase().startsWith(name));
  if (month < 0) return NaN;
  let hour = Number(found[6] ?? 0);
  if (found[9]) hour = (hour % 12) + (/pm/i.test(found[9]) ? 12 : 0);
  return build(found[5], month, found[2] ?? found[3], hour, found[7], found[8], 0, found[10] || undefined);
};
const PageDate = new Proxy(EngineDate, {
  construct: (target, args, made) => Reflect.construct(target, args.length === 1 && typeof args[0] === "string" ? [readDate(args[0])] : args, made),
  get: (target, key) => (key === "parse" ? readDate : target[key]),
});
EngineDate.prototype.constructor = PageDate;
expose({ Date: PageDate });

// === Languages, of which there is only American English ===
const KINDS = Symbol("options");
class Format {
  constructor(_, options) { hide(this, { [KINDS]: { ...options } }); }
  resolvedOptions() { return { locale: "en-US", numberingSystem: "latn", ...this[KINDS] }; }
  static supportedLocalesOf(locales) { return [locales ?? []].flat().filter((name) => /^en\b/i.test(name)); }
}
const join = (parts) => parts.map((part) => part.value).join("");
const two = (number) => String(number).padStart(2, "0");

// === How dates look ===
// The patterns are in `dates.json`, which `dates.mjs` has made.
let looks = null;
/** How a language writes dates. It takes what it does not say from its parent. */
const lookOf = (name) => {
  looks ??= { ...JSON.parse(host.dates()), whole: {} };
  if (!Object.hasOwn(looks.languages, name)) return null;
  return (looks.whole[name] ??= (() => {
    const { parent, ...own } = looks.languages[name], base = parent ? lookOf(parent) : {};
    return { ...base, ...own, dates: { ...base.dates, ...own.dates }, times: { ...base.times, ...own.times } };
  })());
};
/** The first of these languages that is known, or else American English. */
const findLook = (locales) => {
  for (const tag of [locales ?? []].flat()) {
    const { language, region, baseName } = new Locale(tag), locale = region ? `${language}-${region}` : language;
    // Countries without rules of their own write English like most of the world does.
    const look = lookOf(locale) ?? lookOf(language) ?? (language === "en" ? lookOf(region ? "en-001" : "en-US") : null);
    if (look) return { locale: baseName, look };
  }
  return { locale: "en-US", look: lookOf("en-US") };
};
/** The names of a time zone: the long ones, then the short ones in each language, each time without and with
 * summer time. */
const zoneNamesOf = (zone) => {
  if (!looks.zoneNames) {
    looks.zoneNames = new Map();
    for (const [names, zones] of Object.entries(looks.zones)) for (const one of zones.split(" ")) looks.zoneNames.set(one, names.split("|"));
  }
  return looks.zoneNames.get(zone) ?? [];
};
/** Finds a time zone, which can also be a distance such as `+05:30`. */
const zoneOf = (wanted) => {
  const [, sign, hours, minutes = "00"] = /^([+-])([01]\d|2[0-3])(?::?([0-5]\d))?$/.exec(wanted) ?? [];
  const zone = sign ? `${sign}${hours}:${minutes}` : /^(etc\/)?(utc|gmt|uct|zulu|universal|greenwich|gmt[+-]?0)$/i.test(wanted) ? "UTC" : host.zone_name(wanted);
  if (!zone) throw new RangeError(`There is no time zone "${wanted}"`);
  return zone;
};
const isDistance = (zone) => /^[+-]/.test(zone);
/** How many minutes a time zone is ahead at a time, and whether that is summer time. */
const clocksIn = (zone, time) => {
  if (isDistance(zone)) return [minutesOf(zone), false];
  const [ahead, isSummer] = host.zone_clocks(zone, time);
  return [ahead / 60, !!isSummer];
};
const distanceText = (minutes, isLong, minus = "-") => {
  const size = Math.abs(Math.trunc(minutes)), hours = Math.floor(size / 60), rest = size % 60;
  return `GMT${minutes < 0 ? minus : "+"}${isLong ? two(hours) : hours}${rest || isLong ? `:${two(rest)}` : ""}`;
};
const zoneText = (look, zone, how, [ahead, isSummer]) => {
  const isLong = how.startsWith("long"), first = isLong ? 0 : look.zoneNames, distance = distanceText(ahead, isLong, look.minus);
  const name = /Offset$/.test(how) || first === null ? "" : zoneNamesOf(zone)[first + isSummer] ?? "";
  if (/Generic$/.test(how)) return isLong ? name.replace(/ (Standard|Daylight|Summer) Time$/, " Time") || distance : /^[A-Z]{1,2}[SD]T$/.test(name) ? name.replace(/[SD]T$/, "T") : distance;
  // London was ahead of Greenwich all year for some time.
  if (name && !(ahead && /^(GMT|Greenwich)/.test(name))) return name;
  return ahead || /Offset$/.test(how) ? distance : "GMT";
};
const LETTERS = { y: "year", M: "month", L: "month", E: "weekday", c: "weekday", d: "day", h: "hour", m: "minute", s: "second", S: "fractionalSecond", a: "dayPeriod", z: "timeZoneName" };
const WIDTHS = { short: "s", long: "l", narrow: "w", numeric: "n", "2-digit": "2" };
const patterns = new Map();
/** The letters of a pattern and the texts between them. */
const piecesOf = (pattern) => {
  if (!patterns.has(pattern)) patterns.set(pattern, [...pattern.matchAll(/\{(\w)(\w*)\}|[^{]+/g)].map(([text, letter, more]) => ({ text, letter, width: (more?.length ?? 0) + 1 })));
  return patterns.get(pattern);
};
const DATE_FIELDS = ["weekday", "year", "month", "day"], TIME_FIELDS = ["hour", "minute", "second"];

class DateTimeFormat extends Format {
  constructor(locales, options = {}) {
    super(locales, options);
    const own = this[KINDS], { locale, look } = findLook(locales);
    for (const name of Object.keys(own)) if (own[name] === undefined) delete own[name];
    const isStyled = own.dateStyle || own.timeStyle;
    if (!isStyled && ![...DATE_FIELDS, ...TIME_FIELDS, "dayPeriod", "fractionalSecondDigits"].some((name) => own[name])) Object.assign(own, DATE_PARTS);
    if (own.fractionalSecondDigits && own.minute) own.second ??= "2-digit";
    const keyOf = (names) => names.map((name) => WIDTHS[own[name]] ?? "-").join("");
    const clock = own.hour12 === undefined ? own.hourCycle?.slice(1) : own.hour12 ? "12" : "23";
    const [date, glue, before] = look.dates[own.dateStyle ?? keyOf(DATE_FIELDS)] ?? [""];
    const style = own.timeStyle && (own.timeStyle === "short" ? "short" : "medium");
    const timeKey = style || keyOf(TIME_FIELDS);
    const zoneName = own.timeZoneName ?? { full: "long", long: "short" }[own.timeStyle], ending = zoneName && !isStyled ? "z" : "";
    let time = (clock && look.times[timeKey + (clock < 13 ? "12" : "23") + ending]) ?? look.times[timeKey + ending] ?? "";
    if (own.fractionalSecondDigits && !isStyled) time = time ? time.replace(/\{s+\}/, (second) => `${second}${look.point}{S}`) : "{S}";
    if (own.dayPeriod && !time) time = "{a}";
    let pattern = date && time ? (before ?? date + glue) + time : date + time;
    if (zoneName && !time.includes("{z}")) pattern += `${look.zone[time ? 1 : 0]}{z}`;
    // Without a wish, the page gets what the rest of the engine takes for the time here.
    const zone = own.timeZone === undefined ? null : zoneOf(String(own.timeZone));
    const pieces = piecesOf(pattern);
    hide(this, { [STATE]: { look, zone, zoneName, pieces, clock: clock ?? look.clock, digits: own.fractionalSecondDigits } });
    const shown = pieces.filter(({ letter }) => letter && !/[aSz]/.test(letter)).map(({ letter, width }) => [LETTERS[letter], ["numeric", "2-digit", "short", "long", "narrow"][width - 1]]);
    const kinds = { locale, calendar: "gregory", numberingSystem: "latn", timeZone: zone ?? (host.time_zone || "UTC") };
    if (/\{h/.test(pattern)) Object.assign(kinds, { hourCycle: `h${this[STATE].clock}`, hour12: this[STATE].clock < 13 });
    if (!isStyled) Object.assign(kinds, Object.fromEntries(shown), own.fractionalSecondDigits && { fractionalSecondDigits: own.fractionalSecondDigits }, own.timeZoneName && { timeZoneName: own.timeZoneName });
    hide(this, { [KINDS]: { ...kinds, ...(own.dateStyle && { dateStyle: own.dateStyle }), ...(own.timeStyle && { timeStyle: own.timeStyle }) } });
  }
  formatToParts(value) {
    const time = value === undefined ? EngineDate.now() : new EngineDate(value).getTime(), { look, zone, zoneName, pieces, clock, digits } = this[STATE];
    if (Number.isNaN(time)) throw new RangeError("The date is not valid");
    const clocks = zone ? clocksIn(zone, time) : [-new EngineDate(time).getTimezoneOffset(), false];
    const date = new EngineDate(time + clocks[0] * 60000), hour = date.getUTCHours();
    const number = (number, width) => (width === 2 ? two(number % 100) : String(number));
    const named = (names, index, width) => names[{ 3: 1, 4: 0, 5: 2 }[width]][index];
    const month = date.getUTCMonth(), day = date.getUTCDay();
    const read = {
      y: (width) => number(date.getUTCFullYear(), width),
      M: (width) => (width < 3 ? number(month + 1, width) : named(look.months, month, width)),
      L: (width) => named(look.monthsAlone, month, width),
      E: (width) => named(look.days, day, width),
      c: (width) => named(look.daysAlone, day, width),
      d: (width) => number(date.getUTCDate(), width),
      h: (width) => number({ 11: hour % 12, 12: hour % 12 || 12, 23: hour, 24: hour || 24 }[clock], width),
      m: (width) => number(date.getUTCMinutes(), width),
      s: (width) => number(date.getUTCSeconds(), width),
      S: () => String(date.getUTCMilliseconds()).padStart(3, "0").slice(0, digits),
      a: () => look.halves[hour < 12 ? 0 : 1],
      z: () => {
        const here = zone ?? host.zone_name(host.time_zone);
        return here ? zoneText(look, here, zoneName, clocksIn(here, time)) : distanceText(clocks[0], zoneName.startsWith("long"), look.minus);
      },
    };
    return pieces.map(({ text, letter, width }) => (letter ? { type: LETTERS[letter], value: read[letter](width) } : { type: "literal", value: text }));
  }
  get format() { return (this[KEPT] ??= (value) => join(this.formatToParts(value))); }
  formatRange(from, to) { const [a, b] = [this.format(from), this.format(to)]; return a === b ? a : `${a} – ${b}`; }
  formatRangeToParts(from, to) { return [{ type: "literal", value: this.formatRange(from, to), source: "shared" }]; }
  static supportedLocalesOf(locales) { return [locales ?? []].flat().filter((name) => /^(en|sv)\b/i.test(name)); }
}

const SYMBOLS = { USD: "$", EUR: "€", GBP: "£", JPY: "¥", INR: "₹", CNY: "CN¥", KRW: "₩", VND: "₫", BRL: "R$", CAD: "CA$", AUD: "A$", MXN: "MX$", NZD: "NZ$", ILS: "₪", TWD: "NT$", HKD: "HK$" };
const UNITS = { byte: "byte", kilobyte: "kB", megabyte: "MB", gigabyte: "GB", terabyte: "TB", bit: "bit", percent: "%", celsius: "°C", fahrenheit: "°F", degree: "deg", kilometer: "km", meter: "m", centimeter: "cm", millimeter: "mm", mile: "mi", foot: "ft", inch: "in", kilogram: "kg", gram: "g", pound: "lb", ounce: "oz", liter: "L", milliliter: "mL", second: "sec", millisecond: "ms", minute: "min", hour: "hr", day: "day", week: "wk", month: "mth", year: "yr", "kilometer-per-hour": "km/h", "mile-per-hour": "mph" };
class NumberFormat extends Format {
  constructor(locales, options = {}) {
    super(locales, options);
    const own = this[KINDS];
    own.style ??= "decimal";
    own.notation ??= "standard";
    const isMoney = own.style === "currency", whole = own.currency === "JPY" || own.currency === "KRW" || own.currency === "VND";
    if (isMoney && !own.currency) throw new TypeError("The currency is missing");
    const least = own.minimumFractionDigits ?? Math.min(isMoney && !whole && own.notation !== "compact" ? 2 : 0, own.maximumFractionDigits ?? 2);
    own.maximumFractionDigits ??= Math.max(least, isMoney ? (whole ? 0 : 2) : own.style === "percent" ? 0 : own.notation === "compact" ? 0 : 3);
    own.minimumFractionDigits = least;
    if (own.maximumFractionDigits < least || own.maximumFractionDigits > 100) throw new RangeError("The number of digits is not valid");
  }
  formatToParts(value) {
    const own = this[KINDS], parts = [], add = (type, value) => parts.push({ type, value: String(value) });
    let number = Number(value);
    const isNegative = number < 0 || Object.is(number, -0), sign = own.signDisplay ?? "auto";
    number = Math.abs(number);
    if (own.style === "percent") number *= 100;
    let size = "";
    if (own.notation === "compact" && Number.isFinite(number)) {
      const steps = own.compactDisplay === "long" ? [" thousand", " million", " billion", " trillion"] : ["K", "M", "B", "T"];
      let step = Math.min(4, Math.max(0, Math.floor(Math.log10(number || 1) / 3)));
      if (step < 4 && Number((number / 1000 ** step).toPrecision(number / 1000 ** step < 100 ? 2 : 3)) >= 1000) step++;
      number /= 1000 ** step;
      size = step ? steps[step - 1] : "";
    }
    const step = own.notation === "scientific" ? 1 : own.notation === "engineering" ? 3 : 0;
    let exponent = null;
    if (step && Number.isFinite(number)) {
      const [first, power] = number.toExponential().split("e"), rest = ((power % step) + step) % step;
      number = Number(`${first}e${rest}`);
      exponent = power - rest;
    }
    let digits;
    if (!Number.isFinite(number)) digits = Number.isNaN(number) ? "NaN" : "∞";
    else if (own.maximumSignificantDigits || own.minimumSignificantDigits) {
      digits = plain(Number(number.toPrecision(Math.min(100, own.maximumSignificantDigits ?? 21))));
      const missing = (own.minimumSignificantDigits ?? 1) - (digits.replace(".", "").replace(/^0+/, "").length || 1);
      if (missing > 0) digits += (digits.includes(".") ? "" : ".") + "0".repeat(missing);
    }
    else if (own.notation === "compact" && this[KINDS].maximumFractionDigits === 0 && number < 100) digits = plain(Number(number.toPrecision(2)));
    else {
      // Halves are rounded up as people expect, although most of them cannot be stored exactly.
      const { maximumFractionDigits: most, minimumFractionDigits: least } = own;
      digits = number < 1e21 ? Number(`${Math.round(Number(`${number}e${most}`))}e-${most}`).toFixed(most) : plain(number);
      if (digits === "NaN") digits = number.toFixed(most);
      while (digits.includes(".") && digits.length - digits.indexOf(".") - 1 > least && digits.endsWith("0")) digits = digits.slice(0, -1);
      if (digits.endsWith(".")) digits = digits.slice(0, -1);
    }
    if (exponent !== null && Number(digits) >= 10 ** step) {
      digits = digits.replace(/^10*/, "1");
      exponent += step;
    }
    const isZero = Number(digits) === 0, isMinus = isNegative && !(isZero && sign === "negative");
    const mark = sign === "never" ? "" : isMinus && !(sign === "exceptZero" && isZero) ? "-" : !isMinus && (sign === "always" || (sign === "exceptZero" && !isZero)) ? "+" : "";
    const isAccounting = own.currencySign === "accounting" && mark === "-";
    if (isAccounting) add("literal", "(");
    else if (mark) add(mark === "-" ? "minusSign" : "plusSign", mark);
    if (own.style === "currency") {
      const symbol = own.currencyDisplay === "code" ? own.currency : own.currencyDisplay === "narrowSymbol" ? (SYMBOLS[own.currency] ?? own.currency).replace(/^[A-Z]+(?=\W)/, "") : SYMBOLS[own.currency] ?? own.currency;
      if (own.currencyDisplay !== "name") { add("currency", symbol); if (/[A-Z]$/.test(symbol)) add("literal", "\u00a0"); }
    }
    let [whole, part] = digits.split(".");
    whole = whole.padStart(own.minimumIntegerDigits ?? 1, "0");
    const isGrouped = own.useGrouping !== false && own.useGrouping !== "false" && /^\d+$/.test(whole) && !(own.useGrouping === "min2" && whole.length < 5) && !(own.notation === "compact" && whole.length < 5);
    (isGrouped ? whole.replace(/\B(?=(\d{3})+$)/g, ",") : whole).split(",").forEach((group, index) => { if (index) add("group", ","); add(/^\d/.test(group) ? "integer" : group === "NaN" ? "nan" : "infinity", group); });
    if (part) { add("decimal", "."); add("fraction", part); }
    if (exponent !== null) { add("exponentSeparator", "E"); if (exponent < 0) add("exponentMinusSign", "-"); add("exponentInteger", Math.abs(exponent)); }
    if (size) add("compact", size);
    if (own.style === "percent") add("percentSign", "%");
    if (own.style === "currency" && own.currencyDisplay === "name") add("currency", ` ${own.currency}`);
    if (own.style === "unit") {
      const isLong = own.unitDisplay === "long", unit = isLong ? own.unit.replace(/-/g, " ") + (Number(digits) === 1 && !exponent ? "" : "s") : UNITS[own.unit] ?? own.unit;
      if (/^[a-z]/i.test(unit)) add("literal", " ");
      add("unit", unit);
    }
    if (isAccounting) add("literal", ")");
    return parts;
  }
  get format() { return (this[KEPT] ??= (value) => join(this.formatToParts(value))); }
  formatRange(from, to) { return `${this.format(from)}–${this.format(to)}`; }
}
const plain = (number) => { const text = String(number); return text.includes("e") ? BigInt(Math.round(number)).toString() : text; };
class PluralRules extends Format {
  constructor(locales, options) {
    super(locales, options);
    const { minimumFractionDigits, maximumFractionDigits, minimumSignificantDigits, maximumSignificantDigits } = this[KINDS];
    this[KINDS].type ??= "cardinal";
    hide(this, { [KEPT]: new NumberFormat("en", { minimumFractionDigits, maximumFractionDigits, minimumSignificantDigits, maximumSignificantDigits, useGrouping: false }) });
  }
  select(number) {
    // What counts is how the number is shown: "1 mile", but "1.00 miles".
    const shown = this[KEPT].format(Math.abs(Number(number)));
    if (this[KINDS].type !== "ordinal") return shown === "1" ? "one" : "other";
    const last = Number(shown) % 10, lastTwo = Number(shown) % 100;
    return last === 1 && lastTwo !== 11 ? "one" : last === 2 && lastTwo !== 12 ? "two" : last === 3 && lastTwo !== 13 ? "few" : "other";
  }
  selectRange(from, to) { return this[KINDS].type === "ordinal" ? this.select(to) : "other"; }
  resolvedOptions() { return { ...super.resolvedOptions(), pluralCategories: this[KINDS].type === "ordinal" ? ["few", "one", "two", "other"] : ["one", "other"] }; }
}
const SHORT_UNITS = { second: "sec.", minute: "min.", hour: "hr.", day: "day", week: "wk.", month: "mo.", quarter: "qtr.", year: "yr." };
class RelativeTimeFormat extends Format {
  format(value, unit) {
    unit = String(unit).replace(/s$/, "");
    if (!(unit in SHORT_UNITS)) throw new RangeError(`${unit} is not a unit of time`);
    if (this[KINDS].numeric === "auto") {
      const special = { day: ["yesterday", "today", "tomorrow"], second: [, "now"] }[unit] ?? [`last ${unit}`, `this ${unit}`, `next ${unit}`];
      if (Number.isInteger(value) && special[value + 1] && !(value !== 0 && (unit === "hour" || unit === "minute"))) return special[value + 1];
    }
    const count = Math.abs(value), isShort = this[KINDS].style === "short" || this[KINDS].style === "narrow";
    const name = isShort && unit !== "day" ? SHORT_UNITS[unit] : unit + (count === 1 ? "" : "s");
    const text = `${new NumberFormat().format(count)} ${name}`;
    return value < 0 || Object.is(value, -0) ? `${text} ago` : `in ${text}`;
  }
  formatToParts(value, unit) { return [{ type: "literal", value: this.format(value, unit) }]; }
}
class ListFormat extends Format {
  formatToParts(list) {
    const items = [...list].map(String), word = this[KINDS].type === "disjunction" ? "or" : "and", isUnit = this[KINDS].type === "unit";
    const parts = [];
    items.forEach((value, index) => {
      if (index) parts.push({ type: "literal", value: index < items.length - 1 || isUnit ? ", " : items.length === 2 ? ` ${word} ` : `, ${word} ` });
      parts.push({ type: "element", value });
    });
    return parts;
  }
  format(list) { return join(this.formatToParts(list)); }
}
const bare = (text) => text.normalize("NFD").replace(/[\u0300-\u036f]/g, "");
const compareTexts = (a, b, { numeric, sensitivity = "variant" } = {}) => {
  const order = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  a = String(a);
  b = String(b);
  const [x, y] = [bare(a).toLowerCase(), bare(b).toLowerCase()];
  if (numeric) {
    const split = (text) => text.match(/\d+|\D+/g) ?? [];
    const [left, right] = [split(x), split(y)];
    for (let i = 0; i < Math.min(left.length, right.length); i++) {
      const answer = /^\d/.test(left[i]) && /^\d/.test(right[i]) ? Number(left[i]) - Number(right[i]) : order(left[i], right[i]);
      if (answer) return Math.sign(answer);
    }
    if (left.length !== right.length) return Math.sign(left.length - right.length);
  } else if (x !== y) return order(x, y);
  if (sensitivity === "base") return 0;
  if (sensitivity !== "case") { const answer = order(a.toLowerCase(), b.toLowerCase()); if (answer || sensitivity === "accent") return answer; }
  // Small letters come before capitals.
  return -order(a, b);
};
class Collator extends Format { get compare() { return (this[KEPT] ??= (a, b) => compareTexts(a, b, this[KINDS])); } }
class Segmenter extends Format {
  segment(input) {
    input = String(input);
    const { granularity = "grapheme" } = this[KINDS];
    const pattern = granularity === "word" ? /[\p{L}\p{N}\p{M}'’_]+|\s+|[^]/gu : granularity === "sentence" ? /[^.!?]+[.!?]*\s*|[.!?]+\s*/gu : /\p{RI}\p{RI}|\r\n|\P{M}(?:\p{M}|\u200d\P{M}|[\u{1f3fb}-\u{1f3ff}])*|[^]/gu;
    const list = [...input.matchAll(pattern)].map(({ 0: segment, index }) => ({ segment, index, input, ...(granularity === "word" && { isWordLike: /[\p{L}\p{N}]/u.test(segment) }) }));
    return { containing: (at = 0) => list.findLast(({ index }) => index <= at), [Symbol.iterator]: () => list[Symbol.iterator]() };
  }
}
class DisplayNames extends Format { of(code) { return this[KINDS].type === "language" && /^en\b/i.test(code) ? "English" : String(code); } }
class Locale {
  constructor(tag, options = {}) {
    const [language, ...rest] = String(tag).split("-");
    this.language = options.language ?? language.toLowerCase();
    this.script = options.script ?? rest.find((part) => part.length === 4);
    this.region = options.region ?? rest.find((part) => part.length === 2)?.toUpperCase();
    this.baseName = [this.language, this.script, this.region].filter(Boolean).join("-");
  }
  maximize() { return this; }
  minimize() { return this; }
  getWeekInfo() { return { firstDay: 7, weekend: [6, 7], minimalDays: 1 }; }
  getTextInfo() { return { direction: /^(ar|he|fa|ur)$/.test(this.language) ? "rtl" : "ltr" }; }
  get textInfo() { return this.getTextInfo(); }
  toString() { return this.baseName; }
}
const Intl = { PluralRules, RelativeTimeFormat, ListFormat, Segmenter, DisplayNames, Locale };
// These can also be called without `new`.
for (const [name, made] of Object.entries({ DateTimeFormat, NumberFormat, Collator })) Intl[name] = new Proxy(made, { apply: (target, _, args) => new target(...args) });
hide(Intl, {
  getCanonicalLocales(locales) { return [locales ?? []].flat().map((tag) => new Locale(tag).baseName); },
  supportedValuesOf(kind) { return kind === "timeZone" ? [...host.zone_names().filter((name) => /^(Africa|America|Antarctica|Arctic|Asia|Atlantic|Australia|Europe|Indian|Pacific)\//.test(name)), "UTC"].sort() : []; },
  [Symbol.toStringTag]: "Intl",
});
expose({ Intl });
const DATE_PARTS = { year: "numeric", month: "numeric", day: "numeric" }, TIME_PARTS = { hour: "numeric", minute: "numeric", second: "numeric" };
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
hide(Number.prototype, { toLocaleString(locales, options) { return new NumberFormat(locales, options).format(this); } });
hide(BigInt.prototype, { toLocaleString() { return String(this).replace(/\B(?=(\d{3})+$)/g, ","); } });
hide(String.prototype, { localeCompare(other, locales, options) { return compareTexts(this, other, options); } });
