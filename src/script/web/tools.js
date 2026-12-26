// === Time and chance ===
/** What scripts have measured, and how the page was loaded. */
const marks = [], loaded = [];
class PerformanceEntry {
  constructor() { illegal(); }
  toJSON() { return { ...this }; }
}
const makeEntry = (name, entryType, startTime, duration, detail) => Object.assign(Object.create(PerformanceEntry.prototype), { name: String(name), entryType, startTime, duration, detail: detail ?? null });
class Performance extends EventTarget {
  get timeOrigin() { return started; }
  now() { return host.now(); }
  mark(name, options = {}) { const made = makeEntry(name, "mark", options.startTime ?? host.now(), 0, options.detail); marks.push(made); return made; }
  measure(name, from, to) {
    const options = typeof from === "object" && from ? from : { start: from, end: to };
    const timeOf = (mark, other) => (typeof mark === "number" ? mark : marks.findLast((made) => made.name === mark)?.startTime ?? other);
    const start = timeOf(options.start, 0), end = timeOf(options.end, host.now());
    const made = makeEntry(name, "measure", start, options.duration ?? end - start, options.detail);
    marks.push(made);
    return made;
  }
  clearMarks(name) { clearEntries("mark", name); }
  clearMeasures(name) { clearEntries("measure", name); }
  clearResourceTimings() {}
  setResourceTimingBufferSize() {}
  getEntries() { return [...marks]; }
  getEntriesByType(type) { return [...loaded, ...marks].filter((made) => made.entryType === type); }
  getEntriesByName(name, type) { return marks.filter((made) => made.name === name && (!type || made.entryType === type)); }
  toJSON() { return { timeOrigin: started }; }
}
const clearEntries = (type, name) => {
  for (let i = marks.length - 1; i >= 0; i--) if (marks[i].entryType === type && (name === undefined || marks[i].name === name)) marks.splice(i, 1);
};
const started = Date.now() - host.now();
const performance = new Performance();
class PerformanceObserver { observe() {} disconnect() {} takeRecords() { return []; } }
hide(PerformanceObserver, { supportedEntryTypes: Object.freeze([]) });
class Crypto {
  constructor() { illegal(); }
  getRandomValues(array) {
    if (!ArrayBuffer.isView(array)) throw new TypeError("This is not an array of numbers");
    if (array.byteLength > 65536) throw new DOMException("This is too much at once", "QuotaExceededError");
    bytesOf(array).set(host.random(array.byteLength));
    return array;
  }
  randomUUID() {
    const bytes = host.random(16);
    bytes[6] = (bytes[6] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    return [...bytes].map((byte, index) => ([4, 6, 8, 10].includes(index) ? "-" : "") + byte.toString(16).padStart(2, "0")).join("");
  }
  get subtle() { return subtle; }
}
const HASHES = ["SHA-1", "SHA-256", "SHA-384", "SHA-512"];
const subtle = {
  async digest(kind, data) {
    const name = String(kind?.name ?? kind).toUpperCase();
    if (!HASHES.includes(name)) throw new DOMException(`${name} is not supported`, "NotSupportedError");
    return host.digest(name, bytesOf(data).slice()).buffer;
  },
};
for (const name of ["encrypt", "decrypt", "sign", "verify", "generateKey", "deriveKey", "deriveBits", "importKey", "exportKey", "wrapKey", "unwrapKey"]) subtle[name] = async () => { throw new DOMException(`${name} is not supported`, "NotSupportedError"); };
const crypto = Object.create(Crypto.prototype);
expose({ performance, Performance, PerformanceEntry, PerformanceObserver, PerformanceMark: PerformanceEntry, PerformanceMeasure: PerformanceEntry, Crypto, crypto, SubtleCrypto: emptyClass("SubtleCrypto"), CryptoKey: emptyClass("CryptoKey") });

// === The browser ===
const LANGUAGES = Object.freeze(["en-US", "en"]);
/** What pages and workers can both ask the browser. */
const browser = {
  get userAgent() { return host.user_agent; }, get appVersion() { return "5.0 (X11)"; }, get appName() { return "Netscape"; }, get appCodeName() { return "Mozilla"; },
  get product() { return "Gecko"; }, get platform() { return "Linux x86_64"; }, get language() { return "en-US"; }, get languages() { return LANGUAGES; }, get onLine() { return true; },
  get hardwareConcurrency() { return 4; },
  permissions: { async query({ name } = {}) { return Object.assign(new EventTarget(), { name, state: "denied", onchange: null }); } },
  // Only the user deletes what is kept. Local pages do not keep anything.
  storage: { async estimate() { return { usage: host.database_size(), quota: host.database_limit }; }, async persisted() { return g.origin !== "null"; }, async persist() { return this.persisted(); } },
  locks: { request: async (name, options, callback) => (callback ?? options)({ name, mode: "exclusive" }), query: async () => ({ held: [], pending: [] }) },
};

const console = {};
const isError = (value) => value instanceof Error || value instanceof DOMException;
const showValue = (value) => {
  if (typeof value === "string") return value;
  if (isError(value)) return describe(value);
  if (isNode(value)) return value[KIND] === 1 ? `<${value[NAME]}>` : value.nodeName;
  try { return typeof value === "object" && value !== null ? JSON.stringify(value, (key, part) => (isError(part) ? describe(part) : part)).slice(0, 300) : String(value); } catch { return Object.prototype.toString.call(value); }
};
for (const name of ["log", "info", "debug", "trace", "dir", "dirxml", "table", "group", "groupCollapsed", "groupEnd", "time", "timeEnd", "timeLog", "timeStamp", "count", "countReset", "clear", "profile", "profileEnd"]) console[name] = () => {};
for (const name of ["error", "warn"]) console[name] = (...args) => host.report(`console.${name}: ${args.slice(0, 6).map(showValue).join(" ")}`.slice(0, 2000));
if (host.shows_log) console.log = (...args) => host.report(`log: ${args.map(showValue).join(" ")}`);
console.assert = (isTrue, ...args) => { if (!isTrue) console.error("Assertion failed", ...args); };
expose({ console });
