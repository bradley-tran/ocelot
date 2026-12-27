// === How numbers look ===
/** A number as its digits and the place of the point: -12.5 is `{ isMinus: true, digits: "125", point: 2 }`. */
const decimalOf = (value) => {
  let text = typeof value === "string" ? value.trim() : typeof value === "bigint" ? String(value) : Object.is(Number(value), -0) ? "-0" : String(Number(value));
  // Texts can have more digits than numbers can store.
  let found = /^([-+]?)(\d*)\.?(\d*)(?:e([-+]?\d{1,3}))?$/i.exec(text || "0");
  if (!found || !(found[2] + found[3])) found = /^([-+]?)(\d*)\.?(\d*)(?:e([-+]?\d+))?$/i.exec((text = Object.is(Number(text), -0) ? "-0" : String(Number(text))));
  if (!found) return { isMinus: text[0] === "-", special: text === "NaN" ? "nan" : "infinity" };
  const [, sign, whole, part, power = 0] = found, all = whole + part, digits = all.replace(/^0+/, "");
  return trimmed({ isMinus: sign === "-", digits, point: whole.length + Number(power) - (all.length - digits.length) });
};
const trimmed = ({ isMinus, digits, point }) => { digits = digits.replace(/0+$/, ""); return { isMinus, digits, point: digits ? point : 1 }; };
/** Keeps so many digits after the point, or rounds to tens and hundreds if there are less than none. */
const rounded = (number, place, mode = "halfExpand", step = 1) => {
  const { isMinus, digits, point } = number, count = point + place;
  if (digits.length <= count && step === 1) return number;
  const kept = BigInt(digits.slice(0, Math.max(0, count)).padEnd(Math.max(0, count), "0") || 0), rest = count < 0 ? "01" : digits.slice(count), left = kept % BigInt(step), missing = BigInt(step) - 2n * left;
  if (!left && !/[1-9]/.test(rest)) return trimmed({ isMinus, digits: String(kept), point: String(kept).length - place });
  // Whether what is cut off is less than a half, a half, or more than that.
  const middle = `${rest}0`.replace(/^5(?=0*$)/, "=")[0], half = missing > 1n ? -1 : missing < 0n ? 1 : missing === 1n ? (middle === "=" ? 0 : middle < "5" ? -1 : 1) : /[1-9]/.test(rest) ? 1 : 0;
  const isUp = { expand: true, trunc: false, ceil: !isMinus, floor: isMinus }[mode] ?? (half > 0 || (half === 0 && { halfExpand: true, halfTrunc: false, halfCeil: !isMinus, halfFloor: isMinus, halfEven: (kept / BigInt(step)) % 2n === 1n }[mode]));
  const made = kept - left + (isUp ? BigInt(step) : 0n), text = made ? String(made) : "";
  return trimmed({ isMinus, digits: text, point: text.length - place });
};
/** The digits before and after the point. */
const textsOf = ({ digits, point }, least) => [point > 0 ? digits.slice(0, point).padEnd(point, "0") || "0" : "0", (point > 0 ? digits.slice(point) : "0".repeat(-point) + digits).padEnd(least, "0")];

/** Money with letters next to the digits needs a space there. */
const isLetter = (character) => !/[\p{S}\p{Z}]/u.test(character ?? " ");
const SIGN_NAMES = { "-": "minusSign", "+": "plusSign", "%": "percentSign" }, SIGN_PLACES = { "-": 2, "+": 3, "%": 4 };
/** A text next to a number. The spaces and the marks for the direction of writing around it do not belong to it. */
const spaced = (text, type) => {
  const [, before, name, after] = /^([\s\u061c\u200e\u200f]*)(.*?)([\s\u061c\u200e\u200f]*)$/s.exec(text);
  return [{ type: "literal", value: before }, { type, value: name }, { type: "literal", value: after }];
};
/** Puts parts into a pattern such as `{-}{0} {$}`. */
const filled = (pattern, parts, type, currency, symbols) => {
  if (pattern === "{0}") return parts;
  const all = [];
  for (const { text, letter } of piecesOf(pattern))
    for (const part of letter === "0" ? parts : letter === "$" ? [{ type: "currency", value: currency }] : letter ? spaced(symbols[SIGN_PLACES[letter]], SIGN_NAMES[letter]) : spaced(text, type)) {
      if (part.type === "literal" && all.at(-1)?.type === "literal") all.push({ type: "literal", value: all.pop().value + part.value });
      else if (part.value) all.push(part);
    }
  return all;
};

const STYLES = ["decimal", "percent", "currency", "unit"], GROUPINGS = ["auto", "always", "min2", "true", "false", ""];
const ROUNDINGS = ["halfExpand", "ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfTrunc", "halfEven"];
const count = (options, name, least, most, usual) => {
  if (options[name] === undefined) return usual;
  const value = Math.floor(Number(options[name]));
  if (!(value >= least && value <= most)) throw new RangeError(`${name} is not valid`);
  return value;
};
const decimalsOf = (currency) => { for (const [count, names] of Object.entries(sharedLook("decimals"))) if (names.includes(currency)) return Number(count); return 2; };
/** How many digits a page wants, by the rules that all browsers have. */
const digitWishes = (options, least, most, isCompact) => {
  const wishes = { minimumIntegerDigits: count(options, "minimumIntegerDigits", 1, 21, 1) }, priority = choice(options, "roundingPriority", ["auto", "morePrecision", "lessPrecision"], "auto");
  const hasFraction = options.minimumFractionDigits !== undefined || options.maximumFractionDigits !== undefined, hasSignificant = options.minimumSignificantDigits !== undefined || options.maximumSignificantDigits !== undefined;
  const isSignificant = priority !== "auto" || hasSignificant, isFraction = priority !== "auto" || (!hasSignificant && (hasFraction || !isCompact));
  if (isFraction) {
    let low = count(options, "minimumFractionDigits", 0, 100), high = count(options, "maximumFractionDigits", 0, 100);
    low ??= Math.min(least, high ?? most);
    high ??= Math.max(most, low);
    if (low > high) throw new RangeError("The number of digits is not valid");
    Object.assign(wishes, { minimumFractionDigits: low, maximumFractionDigits: high });
  }
  if (isSignificant) {
    const low = count(options, "minimumSignificantDigits", 1, 21, 1);
    Object.assign(wishes, { minimumSignificantDigits: low, maximumSignificantDigits: count(options, "maximumSignificantDigits", low, 21, 21) });
  }
  if (!isFraction && !isSignificant) Object.assign(wishes, { minimumFractionDigits: 0, maximumFractionDigits: 0, minimumSignificantDigits: 1, maximumSignificantDigits: 2 });
  const step = Number(choice(options, "roundingIncrement", "1 2 5 10 20 25 50 100 200 250 500 1000 2000 2500 5000".split(" "), "1"));
  return { ...wishes, roundingIncrement: step, roundingMode: choice(options, "roundingMode", ROUNDINGS, "halfExpand"), roundingPriority: isFraction || isSignificant ? priority : "morePrecision", trailingZeroDisplay: choice(options, "trailingZeroDisplay", ["auto", "stripIfInteger"], "auto") };
};
/** Rounds a number like a page wants it, and says how many digits it has after the point at least. */
const roundedFor = (own, number) => {
  const { maximumFractionDigits: most, maximumSignificantDigits: digits, roundingPriority: priority, roundingMode: mode } = own;
  // With both kinds of wishes, the one that keeps more or fewer digits counts.
  const place = digits === undefined ? null : digits - number.point;
  const isSignificant = most === undefined || (place !== null && (priority === "lessPrecision" ? place < most : place > most));
  const made = rounded(number, isSignificant ? place : most, mode, own.roundingIncrement);
  const least = isSignificant ? Math.max(0, own.minimumSignificantDigits - made.point) : own.minimumFractionDigits;
  return [made, own.trailingZeroDisplay === "stripIfInteger" && made.digits.length <= made.point ? 0 : least];
};
/** The digits that a number has in a format, and what else follows from its size. */
const shownIn = (own, look, value) => {
  let number = decimalOf(value), step = 0, texts, power = null;
  if (number.special) return { number };
  const isZero = !number.digits, shifted = (by) => ({ ...number, point: isZero ? 1 : number.point + by });
  if (own.style === "percent") number = shifted(2);
  if (own.notation === "compact") {
    const table = look.compact[own.compactDisplay === "long" ? 1 : 0], largest = table.length + 3;
    const fit = (point) => { let left; [left, texts] = point < 4 ? [point] : table[Math.min(point, largest) - 4]; return (step = Math.max(0, Math.min(point, largest) - left)); };
    const whole = number.point, [made] = roundedFor(own, shifted(-fit(whole)));
    // 999,999 is a million when it is rounded.
    if (whole >= 3 && made.point > whole - step && fit(whole + 1) >= 0) number = { ...shifted(0), digits: "1", point: whole + 1 };
    number = shifted(-step);
    if (!step) texts = undefined;
  } else if (own.notation !== "standard") {
    const size = own.notation === "scientific" ? 1 : 3, fit = () => Math.floor((number.point - 1) / size) * size;
    power = isZero ? 0 : fit();
    const [made] = roundedFor(own, shifted(-power));
    if (made.point > size) { number = { ...number, digits: "1", point: number.point + 1 }; power = fit(); }
    number = shifted(-power);
  }
  const [made, least] = roundedFor(own, number), [whole, part] = textsOf(made, least);
  return { number: made, whole: whole.padStart(own.minimumIntegerDigits, "0"), part, step, texts, power };
};
/** How a number is written, for the kind of plural. */
const plainText = ({ whole, part, step, power }) => (power < 0 ? `0.${"0".repeat(-power - 1)}${whole}${part}` : `${whole}${part && `.${part}`}${step || power ? `c${step || power}` : ""}`);

/** Puts the unit next to a number. */
const withUnit = ({ unit, unitDisplay }, look, parts, kind) => {
  const textOf = (unit, kind) => forKind(forSize(look.units[unit], unitDisplay), kind);
  if (Object.hasOwn(look.units, unit)) return filled(textOf(unit, kind), parts, "unit");
  // Few of the units that are made of two have a name of their own.
  const [first, second] = unit.split("-per-");
  return filled(textOf(first, kind) + forSize(look.per, unitDisplay) + textOf(second, () => "one").replace("{0}", "").trim(), parts, "unit");
};

class NumberFormat extends Format {
  constructor(locales, options) {
    super(locales, {});
    options ??= {};
    const found = findLook(locales), { look } = found, style = choice(options, "style", STYLES, "decimal"), notation = choice(options, "notation", ["standard", "scientific", "engineering", "compact"], "standard");
    const system = systemOf(options.numberingSystem, found), own = { locale: nameOf(found.locale, { numberingSystem: system }), numberingSystem: system, style };
    const currency = options.currency === undefined ? undefined : String(options.currency).toUpperCase(), unit = options.unit === undefined ? undefined : String(options.unit);
    if (currency !== undefined && !/^[A-Z]{3}$/.test(currency)) throw new RangeError(`"${currency}" is not a currency`);
    if (unit !== undefined && !unit.split("-per-").every((one) => Object.hasOwn(look.units, one))) throw new RangeError(`"${unit}" is not a unit`);
    const display = choice(options, "currencyDisplay", ["code", "symbol", "narrowSymbol", "name"], "symbol"), currencySign = choice(options, "currencySign", ["standard", "accounting"], "standard"), unitDisplay = choice(options, "unitDisplay", ["short", "narrow", "long"], "short");
    if (style === "currency") {
      if (currency === undefined) throw new TypeError("The currency is missing");
      Object.assign(own, { currency, currencyDisplay: display, currencySign });
    }
    if (style === "unit") {
      if (unit === undefined) throw new TypeError("The unit is missing");
      Object.assign(own, { unit, unitDisplay });
    }
    const decimals = style === "currency" && notation === "standard" ? decimalsOf(currency) : 0;
    Object.assign(own, digitWishes(options, decimals, style === "currency" && notation === "standard" ? decimals : style === "percent" ? 0 : 3, notation === "compact"));
    const grouping = choice(options, "useGrouping", GROUPINGS, notation === "compact" ? "min2" : "auto");
    own.useGrouping = options.useGrouping === true ? "always" : options.useGrouping !== undefined && !options.useGrouping ? false : /^(true|false)$/.test(grouping) ? (notation === "compact" ? "min2" : "auto") : grouping;
    own.notation = notation;
    if (notation === "compact") own.compactDisplay = choice(options, "compactDisplay", ["short", "long"], "short");
    own.signDisplay = choice(options, "signDisplay", ["auto", "never", "always", "exceptZero", "negative"], "auto");
    hide(this, { [KINDS]: own, [STATE]: { look, language: found.locale, symbols: look.symbols[system] ?? look.symbols.latn } });
  }
  formatToParts(value) {
    const own = this[KINDS], { look, language, symbols } = this[STATE], shown = shownIn(own, look, value), { number, texts, power } = shown, isMoney = own.style === "currency", isPercent = own.unit === "percent" && own.unitDisplay !== "long";
    const add = (parts, type, text) => { if (text) parts.push({ type, value: withDigits(text, own.numberingSystem) }); return parts; };
    let parts = [];
    if (number.special) add(parts, number.special, symbols[number.special === "nan" ? 8 : 7]);
    else {
      const { whole, part } = shown, [last, others, least] = isMoney && own.currencyDisplay !== "name" ? look.moneyGroups : own.style === "percent" || isPercent ? look.percentGroups : look.groups, isGrouped = own.useGrouping && whole.length >= last + (own.useGrouping === "always" ? 1 : own.useGrouping === "min2" ? 2 : least);
      const groups = [isGrouped ? whole.slice(-last) : whole];
      if (isGrouped) for (let end = whole.length - last; end > 0; end -= others) groups.unshift(whole.slice(Math.max(0, end - others), end));
      groups.forEach((group, index) => add(index ? add(parts, "group", symbols[isMoney ? 10 : 1]) : parts, "integer", group));
      if (part) add(add(parts, "decimal", symbols[isMoney ? 9 : 0]), "fraction", part);
      if (power !== null) {
        add(parts, "exponentSeparator", symbols[5]);
        if (power < 0) add(parts, "exponentMinusSign", symbols[6]);
        add(parts, "exponentInteger", String(Math.abs(power)));
      }
      // One thousand is only "mille" in French.
      if (texts) parts = filled((typeof texts !== "string" && !part && whole === "1" && texts.exact) || forKind(texts, () => pluralOf(language, plainText({ ...shown, step: 0 }))), parts, "compact");
    }
    const isZero = !number.special && !number.digits, isMinus = number.isMinus && number.special !== "nan", sign = own.signDisplay;
    const isShown = sign === "never" ? false : sign === "exceptZero" ? !isZero && number.special !== "nan" : sign === "negative" ? isMinus && !isZero : sign === "always" || isMinus;
    const index = isShown ? (isMinus ? 1 : 2) : 0, kind = () => (number.special ? "other" : pluralOf(language, plainText(shown)));
    if (own.style === "percent") return filled(look.percent[index], parts, "literal", "", symbols);
    if (isPercent) return filled(look.percent[index], parts, "literal", "", symbols).map((part) => (part.type === "percentSign" ? { ...part, type: "unit" } : part));
    if (!isMoney || own.currencyDisplay === "name") {
      parts = filled(look.plain[index], parts, "literal", "", symbols);
      if (isMoney) return filled(look.moneyName, parts, "literal", look.moneyNames[own.currency] ? forKind(look.moneyNames[own.currency], kind) : own.currency);
      return own.unit ? withUnit(own, look, parts, kind) : parts;
    }
    const { currency, currencyDisplay } = own, name = currencyDisplay === "code" ? currency : look[currencyDisplay === "symbol" ? "signs" : "shortSigns"][currency] ?? currency;
    const money = shown.step ? look.shortMoney : look.money, [plain] = money[0], [edge] = plain.indexOf("{$}") < plain.indexOf("{0}") ? [...name].slice(-1) : name;
    return filled(money[isLetter(edge) && !number.special ? 1 : 0][index + (own.currencySign === "accounting" ? 3 : 0)], parts, "literal", name, symbols);
  }
  get format() { return (this[KEPT] ??= (value) => join(this.formatToParts(value))); }
  formatRange(from, to) { return join(this.formatRangeToParts(from, to)); }
  formatRangeToParts(from, to) {
    const { look } = this[STATE], a = this.formatToParts(from), b = this.formatToParts(to), sourced = (parts, source) => parts.map((part) => ({ ...part, source }));
    if ([from, to].some((value) => decimalOf(value).special === "nan")) throw new RangeError("The number is not valid");
    if (join(a) === join(b)) return sourced([{ type: "approximatelySign", value: look.about }, ...a], "shared");
    // What is around both numbers is only written once if that is more than one character: "3-5 km", but "$3 - $5".
    const isNumber = ({ type }) => /^(integer|group|decimal|fraction)$/.test(type), split = (parts) => { const start = parts.findIndex(isNumber), end = parts.findLastIndex(isNumber) + 1; return [parts.slice(0, start), parts.slice(start, end), parts.slice(end)]; };
    const [before, first, after] = split(a), [otherBefore, second, otherAfter] = split(b), size = [...join(before), ...join(after)].length;
    const isShared = join(before) === join(otherBefore) && join(after) === join(otherAfter) && (size > 1 || this[KINDS].style === "unit");
    const between = { type: "literal", value: size && !isShared && !/^\s/.test(look.to) ? ` ${look.to} ` : look.to };
    return [...sourced(isShared ? before : [], "shared"), ...sourced(isShared ? first : a, "startRange"), ...sourced([between], "shared"), ...sourced(isShared ? second : b, "endRange"), ...sourced(isShared ? after : [], "shared")];
  }
}
/** Most numbers are written without any wishes. */
const usualNumbers = new Map();
const numberText = (value, locales, options) => {
  if (options !== undefined || (locales !== undefined && typeof locales !== "string")) return new NumberFormat(locales, options).format(value);
  if (!usualNumbers.has(locales)) usualNumbers.set(locales, new NumberFormat(locales));
  return usualNumbers.get(locales).format(value);
};

class PluralRules extends Format {
  constructor(locales, options) {
    super(locales, {});
    const { locale } = findLook(locales), type = choice(options ?? {}, "type", ["cardinal", "ordinal"], "cardinal"), kinds = rulesOf(locale, type).map(([kind]) => kind);
    const { notation, ...digits } = digitWishes(options ?? {}, 0, 3, false);
    hide(this, { [KINDS]: { locale: locale.baseName, type, notation: "standard", ...digits, pluralCategories: [...["zero", "one", "two", "few", "many"].filter((kind) => kinds.includes(kind)), "other"] }, [STATE]: locale });
  }
  select(value) {
    const shown = shownIn(this[KINDS], null, value);
    // What counts is how the number is shown: "1 mile", but "1.00 miles".
    return shown.number.special ? "other" : pluralOf(this[STATE], plainText(shown), this[KINDS].type);
  }
  selectRange(from, to) { return this[KINDS].type === "ordinal" ? "other" : pluralsOf(this[STATE], "ranges")[`${this.select(from)} ${this.select(to)}`] ?? "other"; }
  resolvedOptions() { return { ...this[KINDS] }; }
}
class RelativeTimeFormat extends Format {
  constructor(locales, options) {
    super(locales, {});
    const found = findLook(locales), own = { locale: found.locale.baseName, style: choice(options ?? {}, "style", ["long", "short", "narrow"], "long"), numeric: choice(options ?? {}, "numeric", ["always", "auto"], "always"), numberingSystem: systemOf(options?.numberingSystem, found) };
    hide(this, { [KINDS]: own, [STATE]: { ...found, numbers: new NumberFormat(locales, { numberingSystem: own.numberingSystem }) } });
  }
  formatToParts(value, unit) {
    const { look, locale, numbers } = this[STATE], name = String(unit).replace(/s$/, "");
    value = Number(value);
    if (!Object.hasOwn(look.relative, name)) throw new RangeError(`${unit} is not a unit of time`);
    if (!Number.isFinite(value)) throw new RangeError("The number is not valid");
    const [past, future, words] = forSize(look.relative[name], this[KINDS].style);
    if (this[KINDS].numeric === "auto" && words[value] !== undefined) return [{ type: "literal", value: words[value] }];
    const size = Math.abs(value), texts = value < 0 || Object.is(value, -0) ? past : future;
    const pattern = forKind(texts, () => pluralOf(locale, plainText(shownIn(numbers[KINDS], look, size))));
    return piecesOf(pattern).flatMap(({ text, letter }) => (letter ? numbers.formatToParts(size).map((part) => ({ ...part, unit: name })) : [{ type: "literal", value: text }]));
  }
  format(value, unit) { return join(this.formatToParts(value, unit)); }
}
class ListFormat extends Format {
  constructor(locales, options) {
    super(locales, {});
    const { locale, look } = findLook(locales);
    hide(this, { [KINDS]: { locale: locale.baseName, type: choice(options ?? {}, "type", ["conjunction", "disjunction", "unit"], "conjunction"), style: choice(options ?? {}, "style", ["long", "short", "narrow"], "long") }, [STATE]: { look, language: locale.language } });
  }
  formatToParts(list) {
    const items = [...list], { look, language } = this[STATE], { type, style } = this[KINDS];
    if (items.some((item) => typeof item !== "string")) throw new TypeError("Only texts can be in a list");
    const [pair, start, middle, last, pairEnd, end] = forSize(look.lists[type], style), parts = [];
    items.forEach((value, index) => {
      let between = !index ? "" : items.length === 2 ? pair : index === items.length - 1 ? last : index === 1 ? start : middle;
      // These words are different before the same sound.
      if (language === "es") between = /^h?i(?!e|a)|^i/i.test(value) ? between.replace(/ y $/, " e ") : /^h?o|^8/i.test(value) ? between.replace(/ o $/, " u ") : between;
      if (between) parts.push({ type: "literal", value: between });
      parts.push({ type: "element", value });
    });
    const ending = items.length === 2 ? pairEnd : items.length > 2 ? end : "";
    return ending ? [...parts, { type: "literal", value: ending }] : parts;
  }
  format(list) { return join(this.formatToParts(list)); }
  resolvedOptions() { return { ...this[KINDS] }; }
}
