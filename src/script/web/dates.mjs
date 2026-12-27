// Takes from Node how dates look in some languages, and writes `dates.json`, which `language.js` reads:
//   node dates.mjs > dates.json
// A pattern has the letters of Unicode in braces, such as `{MMM} {d}, {y}`. The key says how the weekday, the
// year, the month and the day are wanted: `s` short, `l` long, `w` narrow, `n` numeric, `2` two digits, `-` not.
// Keys of times do the same for the hour, the minute and the second, with `12` or `23` if the page asks for
// such a clock, and with `z` if the name of the time zone follows. A language only has what is different from its parent.
import { readFileSync } from "node:fs";

const LANGUAGES = { "en-US": "", "en-001": "en-US", "en-GB": "en-001", "en-AU": "en-001", "en-CA": "en-US", "en-IE": "en-001", "en-IN": "en-001", "en-NZ": "en-001", "en-ZA": "en-001", sv: "en-001" };
/** Those with short names for some time zones. All English ones have the same long names. */
const ZONED = ["en-US", "en-GB", "en-AU", "en-CA", "en-NZ", "en-IN", "en-IE", "en-ZA", "sv"];
const WIDTHS = { s: "short", l: "long", w: "narrow", n: "numeric", 2: "2-digit" };
const MORNING = new Date(Date.UTC(2026, 0, 5, 3, 4, 9)), DAY = 864e5;
const months = Array.from({ length: 12 }, (_, month) => new Date(Date.UTC(2026, month, 5)));
const days = Array.from({ length: 7 }, (_, day) => new Date(Date.UTC(2026, 2, 1 + day)));
const format = (locale, options) => new Intl.DateTimeFormat(locale, { timeZone: "UTC", ...options });
const partOf = (made, date, type) => made.formatToParts(date).find((part) => part.type === type)?.value;
const wanted = (names, key) => Object.fromEntries(names.map((name, index) => [name, WIDTHS[key[index]]]).filter(([, width]) => width));
const combine = (...lists) => lists.reduce((all, list) => all.flatMap((start) => [...list].map((end) => start + end)), [""]);

const languageOf = (locale) => {
  const names = (type, options, dates) => ["long", "short", "narrow"].map((width) => dates.map((date) => partOf(format(locale, { ...options, [type]: width }), date, type)));
  const made = { months: names("month", { day: "numeric" }, months), monthsAlone: names("month", {}, months), days: names("weekday", { day: "numeric" }, days), daysAlone: names("weekday", {}, days) };
  const hours = format(locale, { hour: "numeric", hour12: true });
  made.halves = [MORNING, new Date(+MORNING + DAY / 2)].map((date) => partOf(hours, date, "dayPeriod"));
  made.clock = format(locale, { hour: "numeric" }).resolvedOptions().hourCycle.slice(1);
  const letter = ({ type, value }) => {
    const two = /^0\d$/.test(value) ? 2 : 1;
    if (type === "literal") return value;
    if (type === "year") return value.length === 2 ? "{yy}" : "{y}";
    if (type === "month" && /^\d+$/.test(value)) return `{${"M".repeat(two)}}`;
    const find = (lists, index, name) => { const width = lists.findIndex((list) => list[index] === value); return width < 0 ? null : `{${name.repeat([4, 3, 5][width])}}`; };
    if (type === "month") return find(made.months, 0, "M") ?? find(made.monthsAlone, 0, "L");
    if (type === "weekday") return find(made.days, 1, "E") ?? find(made.daysAlone, 1, "c");
    if (type === "dayPeriod") return "{a}";
    if (type === "timeZoneName") return "{z}";
    return `{${{ day: "d", hour: "h", minute: "m", second: "s" }[type].repeat(two)}}`;
  };
  const patternOf = (options, keep = () => true) => {
    const letters = format(locale, options).formatToParts(MORNING).filter(keep).map(letter);
    if (letters.some((part) => !part)) throw new Error(`${locale} ${JSON.stringify(options)}`);
    // Some months are written differently when they are alone.
    const named = letters.findIndex((part) => /^\{MMM/.test(part)), list = { "{MMM}": 1, "{MMMM}": 0, "{MMMMM}": 2 }[letters[named]];
    const other = named < 0 ? -1 : made.months[list].findIndex((name, month) => name !== made.monthsAlone[list][month]);
    if (other >= 0 && partOf(format(locale, options), months[other], "month") === made.monthsAlone[list][other]) letters[named] = letters[named].replaceAll("M", "L");
    return letters.join("");
  };
  const TIMES = /hour|minute|second|dayPeriod/;
  /** The pattern of a date, and what comes between that and a time. A few dates are different with a time. */
  const both = (options, time) => {
    const date = patternOf(options), parts = format(locale, { ...options, ...time }).formatToParts(MORNING);
    const start = parts.slice(0, parts.findIndex(({ type }) => TIMES.test(type))).map(letter).join("");
    return start.startsWith(date) ? [date, start.slice(date.length)] : [date, "", start];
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
  const lastOf = (parts, place) => parts.formatToParts(MORNING).at(place).value;
  const zoned = (options) => lastOf(format(locale, { ...options, timeZoneName: "short" }), -2);
  made.zone = [zoned({ day: "numeric", month: "numeric", year: "numeric" }), zoned({ hour: "numeric", minute: "2-digit" })];
  for (const timeStyle of ["short", "medium"]) {
    made.times[timeStyle] = patternOf({ timeStyle });
    for (const [clock, hour12] of [["12", true], ["23", false]]) made.times[timeStyle + clock] = patternOf({ timeStyle, hour12 });
  }
  made.minus = lastOf(format(locale, { hour: "numeric", timeZone: "America/Lima", timeZoneName: "short" }), -1).replace(/[^-\u2212]/g, "") || "-";
  // Each country has short names for its own time zones. This says where they are in the lists of `zones`.
  const place = ZONED.indexOf(locale);
  made.zoneNames = place < 0 ? null : 2 + 2 * place;
  made.point = format(locale, { second: "numeric", fractionalSecondDigits: 3 }).formatToParts(MORNING).at(-2).value;
  return made;
};
/** Leaves out what is the same as in another language. */
const without = (made, other) => {
  if (!other) return made;
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b), rest = {};
  for (const [name, value] of Object.entries(made)) {
    if (same(value, other[name])) continue;
    rest[name] = name === "dates" || name === "times" ? Object.fromEntries(Object.entries(value).filter(([key, one]) => !same(one, other[name][key]))) : value;
  }
  return rest;
};

const zones = readFileSync("/usr/share/zoneinfo/tzdata.zi", "utf8").split("\n").flatMap((line) => (line.startsWith("Z ") ? [line.split(" ")[1]] : line.startsWith("L ") ? [line.split(" ")[2]] : []));
const seasons = [new Date(Date.UTC(2026, 0, 5)), new Date(Date.UTC(2026, 6, 5))];
const zoneNames = {};
for (const timeZone of zones.filter((name) => name !== "Factory").sort()) {
  const offset = (date) => { const [, sign, hours, minutes] = /GMT([+-])(\d+):(\d+)/.exec(partOf(new Intl.DateTimeFormat("en", { timeZone, timeZoneName: "longOffset" }), date, "timeZoneName")) ?? [, "+", 0, 0]; return Number(sign + (Number(hours) * 60 + Number(minutes))); };
  const dates = offset(seasons[1]) < offset(seasons[0]) ? [...seasons].reverse() : seasons;
  const name = (locale, timeZoneName) => dates.map((date) => { const name = partOf(new Intl.DateTimeFormat(locale, { timeZone, timeZoneName }), date, "timeZoneName"); return /^GMT[+\u2212-]/.test(name) ? "" : name; });
  const own = [...name("en-US", "long"), ...ZONED.flatMap((locale) => name(locale, "short"))];
  if (own.some(Boolean)) (zoneNames[own.join("|").replace(/\|+$/, "")] ??= []).push(timeZone);
}
const all = Object.fromEntries(Object.keys(LANGUAGES).map((locale) => [locale, languageOf(locale)]));
const languages = Object.entries(all).map(([locale, made]) => `    ${JSON.stringify(locale)}: ${JSON.stringify({ parent: LANGUAGES[locale] || undefined, ...without(made, all[LANGUAGES[locale]]) })}`);
const named = Object.entries(zoneNames).map(([names, zones]) => `    ${JSON.stringify(names)}: ${JSON.stringify(zones.join(" "))}`);
console.log(`{\n  "languages": {\n${languages.join(",\n")}\n  },\n  "zones": {\n${named.join(",\n")}\n  }\n}`);
