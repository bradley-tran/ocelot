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

class DateTimeFormat extends Format {
  constructor(locales, options = {}) {
    super(locales, options);
    const own = this[KINDS];
    const has = (...names) => names.some((name) => own[name] !== undefined);
    if (own.dateStyle || own.timeStyle) {
      const date = { full: { weekday: "long", month: "long", day: "numeric", year: "numeric" }, long: { month: "long", day: "numeric", year: "numeric" }, medium: { month: "short", day: "numeric", year: "numeric" }, short: { month: "numeric", day: "numeric", year: "2-digit" } }[own.dateStyle];
      const time = own.timeStyle && { hour: "numeric", minute: "2-digit", ...(own.timeStyle !== "short" && { second: "2-digit" }), ...(/full|long/.test(own.timeStyle) && { timeZoneName: "short" }) };
      hide(this, { [STATE]: { ...date, ...time, timeZone: own.timeZone, hour12: own.hour12, hourCycle: own.hourCycle, isWordy: /full|long/.test(own.dateStyle) } });
    } else {
      if (!has("weekday", "year", "month", "day", "hour", "minute", "second", "fractionalSecondDigits", "dayPeriod")) Object.assign(own, { year: "numeric", month: "numeric", day: "numeric" });
      hide(this, { [STATE]: { ...own } });
    }
    own.timeZone ??= host.time_zone || "UTC";
    own.calendar = "gregory";
    if (own.hour) own.hour12 ??= !/^h2/.test(own.hourCycle ?? "");
  }
  formatToParts(value) {
    const date = new Date(value === undefined ? Date.now() : value);
    if (Number.isNaN(date.getTime())) throw new RangeError("The date is not valid");
    const own = this[STATE], isUtc = /^(utc|gmt|etc\/(utc|gmt)|z)$/i.test(own.timeZone ?? "");
    const get = (name) => date[`get${isUtc ? "UTC" : ""}${name}`]();
    const parts = [], add = (type, value) => parts.push({ type, value: String(value) }), text = (value) => add("literal", value);
    const isNamed = /long|short|narrow/.test(own.month);
    const names = { long: (name) => name, short: (name) => name.slice(0, 3), narrow: (name) => name[0] };
    const digits = (number, how) => (how === "2-digit" ? two(number % 100) : String(number));
    if (own.weekday) add("weekday", names[own.weekday](DAYS[get("Day")]));
    if (own.weekday && (own.month || own.day || own.year)) text(", ");
    const year = own.year && digits(get("FullYear"), own.year);
    if (isNamed) {
      add("month", names[own.month](MONTHS[get("Month")]));
      if (own.day) { text(" "); add("day", digits(get("Date"), own.day)); }
      if (year) { text(own.day ? ", " : " "); add("year", year); }
    } else {
      const numbers = [["month", own.month && digits(get("Month") + 1, own.month)], ["day", own.day && digits(get("Date"), own.day)], ["year", year]];
      numbers.filter(([, value]) => value).forEach(([type, value], index) => { if (index) text("/"); add(type, value); });
    }
    if (!own.hour && !own.minute && !own.second) return parts;
    if (parts.length) text(own.isWordy ? " at " : ", ");
    const is12 = own.hour12 ?? !/^h2/.test(own.hourCycle ?? ""), hour = get("Hours");
    const times = [];
    if (own.hour) times.push(["hour", is12 ? (own.hour === "2-digit" ? two(hour % 12 || 12) : hour % 12 || 12) : two(hour)]);
    if (own.minute) times.push(["minute", own.hour || own.second ? two(get("Minutes")) : get("Minutes")]);
    if (own.second) times.push(["second", own.minute ? two(get("Seconds")) : get("Seconds")]);
    times.forEach(([type, value], index) => { if (index) text(":"); add(type, value); });
    if (own.fractionalSecondDigits) { text("."); add("fractionalSecond", String(get("Milliseconds")).padStart(3, "0").slice(0, own.fractionalSecondDigits)); }
    if (own.hour && is12) { text(" "); add("dayPeriod", hour < 12 ? "AM" : "PM"); }
    if (own.timeZoneName) {
      const minutes = isUtc ? 0 : -date.getTimezoneOffset(), size = Math.abs(minutes);
      text(" ");
      add("timeZoneName", isUtc ? "UTC" : `GMT${minutes ? `${minutes < 0 ? "-" : "+"}${Math.floor(size / 60)}${size % 60 ? `:${two(size % 60)}` : ""}` : ""}`);
    }
    return parts;
  }
  get format() { return (this[KEPT] ??= (value) => join(this.formatToParts(value))); }
  formatRange(from, to) { const [a, b] = [this.format(from), this.format(to)]; return a === b ? a : `${a} – ${b}`; }
  formatRangeToParts(from, to) { return [{ type: "literal", value: this.formatRange(from, to), source: "shared" }]; }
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
  supportedValuesOf(kind) { return kind === "timeZone" ? [host.time_zone || "UTC"] : []; },
  [Symbol.toStringTag]: "Intl",
});
expose({ Intl });
const DATE_PARTS = { year: "numeric", month: "numeric", day: "numeric" }, TIME_PARTS = { hour: "numeric", minute: "2-digit", second: "2-digit" };
const dateText = (date, locales, options, wanted) => {
  if (Number.isNaN(date.getTime())) return "Invalid Date";
  const names = ["weekday", ...Object.keys(wanted), "dateStyle", "timeStyle", "fractionalSecondDigits"];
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
