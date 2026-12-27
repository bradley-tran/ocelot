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

// === How dates look ===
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
const distanceText = (look, minutes, isLong) => {
  const size = Math.abs(Math.trunc(minutes)), hours = Math.floor(size / 60), rest = size % 60;
  const pattern = look.distances[(isLong ? 2 : 0) + (minutes < 0 ? 1 : 0)];
  return (rest || isLong ? pattern : pattern.replace(/\}[^{}]*\{mm\}/, "}")).replace("{hh}", two(hours)).replace("{h}", hours).replace("{mm}", two(rest));
};
let zoneGroups = null;
/** The name of a time zone without or with summer time, if the language has one. */
const zoneNameOf = (look, zone, isLong, isSummer) => {
  zoneGroups ??= new Map(sharedLook("zones").flatMap((zones, index) => zones.split(" ").map((zone) => [zone, index])));
  const kind = isLong ? "longZones" : "shortZones";
  look.zones[kind] ??= new Map(Object.entries(look[kind]).flatMap(([names, groups]) => groups.split(" ").map((group) => [Number(group), names.split("|")])));
  return look.zones[kind].get(zoneGroups.get(zone))?.[isSummer ? 1 : 0] ?? "";
};
const zoneText = (look, zone, how, [ahead, isSummer]) => {
  const isLong = how.startsWith("long"), distance = distanceText(look, ahead, isLong);
  const name = /Offset$/.test(how) ? "" : zoneNameOf(look, zone, isLong, isSummer);
  if (/Generic$/.test(how)) return isLong ? name.replace(/ (Standard|Daylight|Summer) Time$/, " Time") || distance : /^[A-Z]{1,2}[SD]T$/.test(name) ? name.replace(/[SD]T$/, "T") : distance;
  // London was ahead of Greenwich all year for some time.
  return name && !(ahead && /^(GMT|Greenwich)/.test(name)) ? name : distance;
};
/** The days of the calendar that Iran and Afghanistan use. It begins in spring, and has 8 leap years in 33 years. */
const persianDay = (date) => {
  const today = Math.floor(date.getTime() / 864e5), daysIn = (year) => (((25 * year + 11) % 33) + 33) % 33 < 8 ? 366 : 365;
  // The year 1403 began on 20 March 2024.
  const passed = today - EngineDate.UTC(2024, 2, 20) / 864e5, turns = Math.floor(passed / 12053);
  let year = 1403 + 33 * turns, day = passed - 12053 * turns;
  while (day >= daysIn(year)) day -= daysIn(year++);
  return day < 186 ? [year, Math.floor(day / 31), (day % 31) + 1] : [year, 6 + Math.floor((day - 186) / 30), ((day - 186) % 30) + 1];
};
const CALENDARS = {
  gregory: (date) => [date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()],
  buddhist: (date) => [date.getUTCFullYear() + 543, date.getUTCMonth(), date.getUTCDate()],
  persian: persianDay,
};
const LETTERS = { y: "year", M: "month", L: "month", E: "weekday", c: "weekday", d: "day", h: "hour", m: "minute", s: "second", S: "fractionalSecond", a: "dayPeriod", B: "dayPeriod", z: "timeZoneName", G: "era" };
const WIDTHS = { short: "s", long: "l", narrow: "w", numeric: "n", "2-digit": "2" };
const DATE_FIELDS = ["weekday", "year", "month", "day"], TIME_FIELDS = ["hour", "minute", "second"];
const DATE_PARTS = { year: "numeric", month: "numeric", day: "numeric" }, TIME_PARTS = { hour: "numeric", minute: "numeric", second: "numeric" };

class DateTimeFormat extends Format {
  constructor(locales, options) {
    super(locales, options);
    const own = this[KINDS], found = findLook(locales), calendar = own.calendar ?? found.locale.calendar;
    let { look } = found;
    // Some languages have another calendar, but also names and patterns for the usual one.
    if (calendar && calendar !== look.calendar) look = lookOf(`${OLD_NAMES[found.locale.language] ?? found.locale.language}-u-ca-${calendar}`) ?? look;
    for (const name of Object.keys(own)) if (own[name] === undefined) delete own[name];
    const isStyled = own.dateStyle || own.timeStyle;
    if (!isStyled && ![...DATE_FIELDS, ...TIME_FIELDS, "dayPeriod", "fractionalSecondDigits"].some((name) => own[name])) Object.assign(own, DATE_PARTS);
    if (own.fractionalSecondDigits && own.minute) own.second ??= "2-digit";
    const keyOf = (names) => names.map((name) => WIDTHS[own[name]] ?? "-").join("");
    const clock = own.hour12 === undefined ? (own.hourCycle ?? found.locale.hourCycle)?.slice(1) : own.hour12 ? "12" : "23";
    const [date, glue, before, after, hourWidth] = (look.dates[own.dateStyle ?? keyOf(DATE_FIELDS)] ?? "").split("|");
    const timeKey = own.timeStyle ?? keyOf(TIME_FIELDS);
    const zoneName = own.timeZoneName ?? { full: "long", long: "short" }[own.timeStyle], ending = zoneName && !isStyled ? "z" : "";
    let time = (clock && look.times[timeKey + (clock < 13 ? "12" : "23") + ending]) ?? look.times[timeKey + ending] ?? "";
    if (own.fractionalSecondDigits && !isStyled) time = time ? time.replace(/\{s+\}/, (second) => `${second}${look.point}{S}`) : "{S}";
    if (own.dayPeriod && !time) time = "{a}";
    if (date && hourWidth && own.minute) time = time.replace("{h}", "{hh}");
    const around = (text) => text.replace("@", date);
    let pattern = !date || !time ? date + time : before === undefined ? date + glue + time : around(before) + time + around(after);
    if (zoneName && !time.includes("{z}")) pattern += `${look.zone[time ? 1 : 0]}{z}`;
    // Without a wish, the page gets what the rest of the engine takes for the time here.
    const zone = own.timeZone === undefined ? null : zoneOf(String(own.timeZone));
    const pieces = piecesOf(pattern), system = systemOf(own.numberingSystem, found);
    hide(this, { [STATE]: { look, zone, zoneName, pieces, system, clock: clock ?? look.clock, digits: own.fractionalSecondDigits } });
    const shown = pieces.filter(({ letter }) => letter && !/[aBSzG]/.test(letter)).map(({ letter, width }) => [LETTERS[letter], ["numeric", "2-digit", "short", "long", "narrow"][width - 1]]);
    const kinds = { locale: nameOf(found.locale, { calendar: look.calendar, numberingSystem: system, hourCycle: `h${this[STATE].clock}` }), calendar: look.calendar, numberingSystem: system, timeZone: zone ?? (host.time_zone || "UTC") };
    if (/\{h/.test(pattern)) Object.assign(kinds, { hourCycle: `h${this[STATE].clock}`, hour12: this[STATE].clock < 13 });
    if (!isStyled) Object.assign(kinds, Object.fromEntries(shown), own.fractionalSecondDigits && { fractionalSecondDigits: own.fractionalSecondDigits }, own.timeZoneName && { timeZoneName: own.timeZoneName });
    hide(this, { [KINDS]: { ...kinds, ...(own.dateStyle && { dateStyle: own.dateStyle }), ...(own.timeStyle && { timeStyle: own.timeStyle }) } });
  }
  formatToParts(value) {
    const time = value === undefined ? EngineDate.now() : new EngineDate(value).getTime(), { look, zone, zoneName, pieces, system, clock, digits } = this[STATE];
    if (Number.isNaN(time)) throw new RangeError("The date is not valid");
    const clocks = zone ? clocksIn(zone, time) : [-new EngineDate(time).getTimezoneOffset(), false];
    const date = new EngineDate(time + clocks[0] * 60000), hour = date.getUTCHours(), [year, month, monthDay] = CALENDARS[look.calendar](date), day = date.getUTCDay();
    const number = (number, width) => withDigits(width === 2 ? two(number % 100) : String(number), system);
    const named = (names, index, width) => withDigits(names[{ 3: 1, 4: 0, 5: 2 }[width]][index], system);
    const read = {
      y: (width) => number(year, width),
      M: (width) => (width < 3 ? number(month + 1, width) : named(look.months, month, width)),
      L: (width) => named(look.monthsAlone, month, width),
      E: (width) => named(look.days, day, width),
      c: (width) => named(look.daysAlone, day, width),
      d: (width) => number(monthDay, width),
      h: (width) => number({ 11: hour % 12, 12: hour % 12 || 12, 23: hour, 24: hour || 24 }[clock], width),
      m: (width) => number(date.getUTCMinutes(), width),
      s: (width) => number(date.getUTCSeconds(), width),
      S: () => withDigits(String(date.getUTCMilliseconds()).padStart(3, "0").slice(0, digits), system),
      a: () => look.halves[hour < 12 ? 0 : 1],
      B: () => look.periods[hour],
      G: () => look.era,
      z: () => {
        const here = zone ?? host.zone_name(host.time_zone);
        return withDigits(here ? zoneText(look, here, zoneName, clocksIn(here, time)) : distanceText(look, clocks[0], zoneName.startsWith("long")), system);
      },
    };
    return pieces.map(({ text, letter, width }) => (letter ? { type: LETTERS[letter], value: read[letter](width) } : { type: "literal", value: text }));
  }
  get format() { return (this[KEPT] ??= (value) => join(this.formatToParts(value))); }
  formatRange(from, to) { return join(this.formatRangeToParts(from, to)); }
  formatRangeToParts(from, to) {
    const [a, b] = [this.formatToParts(from), this.formatToParts(to)], sourced = (parts, source) => parts.map((part) => ({ ...part, source }));
    return join(a) === join(b) ? sourced(a, "shared") : [...sourced(a, "startRange"), { type: "literal", value: this[STATE].look.until, source: "shared" }, ...sourced(b, "endRange")];
  }
}

