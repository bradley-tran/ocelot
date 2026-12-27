// === Texts, of which only the American English ones are known ===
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
const Intl = { PluralRules, RelativeTimeFormat, ListFormat, Segmenter, DisplayNames, Locale };
// These can also be called without `new`.
for (const [name, made] of Object.entries({ DateTimeFormat, NumberFormat, Collator })) Intl[name] = new Proxy(made, { apply: (target, _, args) => new target(...args) });
hide(Intl, {
  getCanonicalLocales(locales) { return [locales ?? []].flat().map((tag) => new Locale(tag).baseName); },
  supportedValuesOf(kind) { return kind === "timeZone" ? [...host.zone_names().filter((name) => /^(Africa|America|Antarctica|Arctic|Asia|Atlantic|Australia|Europe|Indian|Pacific)\//.test(name)), "UTC"].sort() : []; },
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
hide(String.prototype, { localeCompare(other, locales, options) { return compareTexts(this, other, options); } });
