// The parts that everything else is built with.
//
// The files in this folder are one function, which gets `host`: what the page's process can do for
// scripts. Nothing here is visible to the page unless it is exposed. Workers have a function of their
// own that leaves out some of the files, see `engine.rs`.

const g = globalThis;

/** What nodes have. Workers have none, but the files that they share with pages look for them. */
const ID = Symbol("id"), KIND = Symbol("kind"), NAME = Symbol("name"), SHADOW_HOST = Symbol("shadow host"), KEPT = Symbol("kept");
/** What objects have that cannot be copied. */
const STAYS = Symbol("stays");
const isNode = (value) => typeof value === "object" && value !== null && value[ID] !== undefined;

// Memory that threads share. Browsers only offer it to the few sites that keep all others out, and
// here it cannot be sent to a worker, so scripts should not count on it.
delete g.SharedArrayBuffer;

/** Adds members that do not show up when a script lists what an object has. */
const hide = (target, members) => {
  for (const key of Reflect.ownKeys(members)) {
    const member = Object.getOwnPropertyDescriptor(members, key);
    Object.defineProperty(target, key, { ...member, enumerable: false, configurable: true });
  }
  return target;
};

/** Makes things available to the page. */
const expose = (members) => {
  for (const [name, value] of Object.entries(members)) {
    Object.defineProperty(g, name, { value, writable: true, configurable: true, enumerable: false });
    if (typeof value === "function" && value.prototype && !Object.hasOwn(value.prototype, Symbol.toStringTag)) {
      hide(value.prototype, { [Symbol.toStringTag]: name });
    }
  }
};

/**
 * What nodes can do, by name. Pages replace these functions with ones that call the old ones, so if
 * one of ours called another through the node, that could go on forever.
 */
const OWN = {};

const illegal = () => {
  throw new TypeError("Illegal constructor");
};

/** An interface that pages only look for, or that has nothing to offer here. */
const emptyClass = (name) => ({ [name]: class { constructor() { illegal(); } } })[name];
/** An interface that only tells something. Pages look into the prototype for what it knows, and add what
 * they do not find there. */
const tellingClass = (name, keys) => {
  const kind = emptyClass(name);
  for (const key of keys) Object.defineProperty(kind.prototype, key, { get() { return this[STATE][key]; }, enumerable: true, configurable: true });
  return kind;
};
const makeTelling = (kind, known) => hide(Object.create(kind.prototype), { [STATE]: known });

const describe = (error) => {
  if (!(error instanceof Error) && !(error instanceof DOMException)) return `${typeof error}: ${String(error)}`;
  const place = String(error.stack ?? "").split("\n").slice(0, 3).map((line) => line.trim()).join(" < ");
  return `${error.name}: ${error.message}${place ? ` (${place})` : ""}`;
};

const report = (what, error) => {
  try {
    host.report(`${what}: ${describe(error)}`.slice(0, 2000));
  } catch {
    host.report(what);
  }
};

// === Timers ===
const timers = new Map();
/** The same timers as a heap: the one at `n` comes before those at `2n + 1` and `2n + 2`. Pages can have thousands.
 *  One that was stopped stays in here until it would be next. */
let waiting = [];
let lastTimer = 0;
let lastTurn = 0;
let timerDepth = 0;

const comesBefore = (a, b) => a.time < b.time || (a.time === b.time && a.turn < b.turn);
const addTimer = (id, timer) => {
  Object.assign(timer, { id, turn: ++lastTurn });
  timers.set(id, timer);
  if (waiting.length > 2 * timers.size + 100) {
    waiting = [...timers.values()].sort((a, b) => (comesBefore(a, b) ? -1 : 1));
    return;
  }
  let at = waiting.length;
  while (at > 0) {
    const above = (at - 1) >> 1;
    if (!comesBefore(timer, waiting[above])) break;
    waiting[at] = waiting[above];
    at = above;
  }
  waiting[at] = timer;
};
const dropFirst = () => {
  const last = waiting.pop(), count = waiting.length;
  if (!count) return;
  let at = 0;
  for (;;) {
    let below = 2 * at + 1;
    if (below + 1 < count && comesBefore(waiting[below + 1], waiting[below])) below++;
    if (below >= count || comesBefore(last, waiting[below])) break;
    waiting[at] = waiting[below];
    at = below;
  }
  waiting[at] = last;
};

const setTimer = (callback, delay, repeats, args) => {
  const depth = timerDepth + 1;
  delay = Math.max(Number(delay) || 0, depth > 5 || repeats ? 4 : 0);
  const id = ++lastTimer;
  addTimer(id, { callback, delay, repeats, args, depth, time: host.now() + delay });
  return id;
};

/** Does something as soon as the scripts that are running now are done. */
const later = (callback) => {
  addTimer(++lastTimer, { callback, delay: 0, repeats: false, args: [], depth: 0, time: host.now() });
};

const nextTimer = () => {
  while (waiting.length && timers.get(waiting[0].id) !== waiting[0]) dropFirst();
  return waiting[0] ?? null;
};

const runTimer = () => {
  const timer = nextTimer();
  if (!timer || timer.time > host.now()) return;
  dropFirst();
  timers.delete(timer.id);
  if (timer.repeats) {
    timer.time = host.now() + timer.delay;
    addTimer(timer.id, timer);
  }
  timerDepth = timer.depth;
  try {
    if (typeof timer.callback === "function") timer.callback.apply(g, timer.args);
    else host.run(String(timer.callback), "timer");
  } catch (error) {
    reportError(error, "timer");
  } finally {
    timerDepth = 0;
  }
};

expose({
  setTimeout: function setTimeout(callback, delay, ...args) { return setTimer(callback, delay, false, args); },
  setInterval: function setInterval(callback, delay, ...args) { return setTimer(callback, delay, true, args); },
  clearTimeout: function clearTimeout(id) { timers.delete(Number(id)); },
  clearInterval: function clearInterval(id) { timers.delete(Number(id)); },
});

// === Text and bytes ===
const bytesOf = (data) =>
  data instanceof ArrayBuffer ? new Uint8Array(data)
  : ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
  : new Uint8Array(0);

class TextEncoder {
  get encoding() { return "utf-8"; }
  encode(text = "") { return host.encode(String(text)); }
  encodeInto(text, target) {
    let read = 0, written = 0;
    for (const letter of String(text)) {
      const bytes = host.encode(letter);
      if (written + bytes.length > target.length) break;
      target.set(bytes, written);
      written += bytes.length;
      read += letter.length;
    }
    return { read, written };
  }
}

class TextDecoder {
  #name;
  #read;
  constructor(label = "utf-8", options = {}) {
    const fatal = !!options?.fatal, ignoreBOM = !!options?.ignoreBOM;
    const parts = host.decoder(String(label), fatal, ignoreBOM);
    if (!parts) throw new RangeError(`The encoding ${label} is not supported`);
    [this.#name, this.#read] = parts;
    Object.assign(this, { fatal, ignoreBOM });
  }
  get encoding() { return this.#name; }
  decode(data, options) {
    const text = this.#read(data === undefined ? new Uint8Array(0) : bytesOf(data), !options?.stream);
    if (typeof text !== "string") throw new TypeError(`The data is not valid ${this.#name}`);
    return text;
  }
}
expose({ TextEncoder, TextDecoder });
const decodeText = (bytes) => host.decode(bytes, "");

// === Addresses ===
const URL_PARTS = ["href", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash", "origin"];

const decodeForm = (text) => {
  text = text.replace(/\+/g, " ");
  try {
    return decodeURIComponent(text);
  } catch {
    const bytes = [];
    const source = host.encode(text);
    for (let i = 0; i < source.length; i++) {
      const hex = source[i] === 37 ? parseInt(String.fromCharCode(source[i + 1], source[i + 2]), 16) : NaN;
      if (Number.isNaN(hex)) bytes.push(source[i]);
      else { bytes.push(hex); i += 2; }
    }
    return decodeText(Uint8Array.from(bytes));
  }
};
const encodeForm = (text) =>
  encodeURIComponent(String(text).toWellFormed()).replace(/%20/g, "+").replace(/[!'()~]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());

class URLSearchParams {
  #list = [];
  #changed = () => {};
  constructor(init = "") {
    if (typeof init === "object" && init !== null && !(init instanceof String)) {
      if (typeof init[Symbol.iterator] === "function") {
        for (const [name, value] of init) this.#list.push([String(name), String(value)]);
      } else for (const name of Object.keys(init)) this.#list.push([name, String(init[name])]);
    } else this.#read(String(init));
  }
  #read(text) {
    const parts = text.replace(/^\?/, "").split("&").filter(Boolean);
    this.#list = parts.map((part) => {
      const at = part.indexOf("=");
      return at < 0 ? [decodeForm(part), ""] : [decodeForm(part.slice(0, at)), decodeForm(part.slice(at + 1))];
    });
  }
  /** Keeps the parameters and the address they belong to the same. */
  static attach(url, change) {
    const params = new URLSearchParams(url.search);
    params.#changed = () => change(params.toString());
    return { params, update: () => params.#read(url.search) };
  }
  get size() { return this.#list.length; }
  append(name, value) { this.#list.push([String(name), String(value)]); this.#changed(); }
  delete(name, value) {
    this.#list = this.#list.filter((pair) => pair[0] !== String(name) || (value !== undefined && pair[1] !== String(value)));
    this.#changed();
  }
  get(name) { return this.#list.find((pair) => pair[0] === String(name))?.[1] ?? null; }
  getAll(name) { return this.#list.filter((pair) => pair[0] === String(name)).map((pair) => pair[1]); }
  has(name, value) { return this.#list.some((pair) => pair[0] === String(name) && (value === undefined || pair[1] === String(value))); }
  set(name, value) {
    const first = this.#list.find((pair) => pair[0] === String(name));
    if (!first) return this.append(name, value);
    first[1] = String(value);
    this.#list = this.#list.filter((pair) => pair === first || pair[0] !== String(name));
    this.#changed();
  }
  sort() { this.#list.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)); this.#changed(); }
  forEach(callback, self) { for (const [name, value] of this) callback.call(self, value, name, this); }
  *entries() { for (const pair of this.#list) yield [...pair]; }
  *keys() { for (const pair of this.#list) yield pair[0]; }
  *values() { for (const pair of this.#list) yield pair[1]; }
  [Symbol.iterator]() { return this.entries(); }
  toString() { return this.#list.map(([name, value]) => `${encodeForm(name)}=${encodeForm(value)}`).join("&"); }
}

/** Marks videos that scripts put together. */
const IS_STREAM = Symbol("stream");

class URL {
  #parts;
  #query = null;
  constructor(url, base) {
    this.#parts = host.parse_url(String(url), base === undefined ? "" : String(base));
    if (!this.#parts) throw new TypeError(`Invalid URL: ${url}`);
  }
  static canParse(url, base) { return !!host.parse_url(String(url), base === undefined ? "" : String(base)); }
  static parse(url, base) { return URL.canParse(url, base) ? new URL(url, base) : null; }
  static createObjectURL(blob) {
    const url = `blob:${g.origin}/${crypto.randomUUID()}`;
    if (blob[IS_STREAM]) return url;
    // Everything that belongs to the page can use this address, also its workers.
    if (!host.keep_file(url, blob.type, blob[BYTES])) throw new DOMException("There is no more room", "QuotaExceededError");
    return url;
  }
  static revokeObjectURL(url) { host.drop_file(String(url)); }
  static {
    URL_PARTS.forEach((part, index) => {
      Object.defineProperty(URL.prototype, part, {
        enumerable: true,
        configurable: true,
        get() { return this.#parts[index]; },
        set: part === "origin" ? undefined : function (value) {
          const parts = host.change_url(this.#parts[0], part, String(value));
          if (part === "href" && !host.parse_url(String(value), "")) throw new TypeError(`Invalid URL: ${value}`);
          this.#parts = parts;
          this.#query?.update();
        },
      });
    });
  }
  get searchParams() {
    this.#query ??= URLSearchParams.attach(this, (query) => { this.#parts = host.change_url(this.#parts[0], "search", query); });
    return this.#query.params;
  }
  toString() { return this.#parts[0]; }
  toJSON() { return this.#parts[0]; }
}
expose({ URL, URLSearchParams });

// === Copies ===
const cannotCopy = (value) => new DOMException(`${typeof value === "function" ? "A function" : Object.prototype.toString.call(value)} could not be cloned`, "DataCloneError");
const cannotLeave = (value) => value instanceof EventTarget || value instanceof Promise || value instanceof WeakMap || value instanceof WeakSet || value instanceof Event || value[STAYS] === true;
/** Scripts can replace these. */
const { getPrototypeOf, keys: keysOf } = Object;
const isPlain = (value) => { const proto = getPrototypeOf(value); return proto === Object.prototype || proto === null; };

const copyValue = (value, known = new Map()) => {
  if (typeof value === "function" || typeof value === "symbol") throw cannotCopy(value);
  if (typeof value !== "object" || value === null) return value;
  if (known.has(value)) return known.get(value);
  const keep = (copy) => { known.set(value, copy); return copy; };
  const fill = (copy) => { for (const key of keysOf(value)) copy[key] = copyValue(value[key], known); return copy; };
  // Most objects are like this, and the checks below take a while.
  if (Array.isArray(value)) return fill(keep(new Array(value.length)));
  if (isPlain(value)) return fill(keep({}));
  if (value instanceof Date) return keep(new Date(value.getTime()));
  if (value instanceof RegExp) return keep(new RegExp(value.source, value.flags));
  if (value instanceof ArrayBuffer) return keep(value.slice(0));
  if (ArrayBuffer.isView(value)) {
    const buffer = copyValue(value.buffer, known);
    return keep(value instanceof DataView ? new DataView(buffer, value.byteOffset, value.byteLength) : new value.constructor(buffer, value.byteOffset, value.length));
  }
  if (value instanceof Boolean || value instanceof Number || value instanceof String) return keep(Object(value.valueOf()));
  if (value instanceof Map) {
    const copy = keep(new Map());
    for (const [key, item] of value) copy.set(copyValue(key, known), copyValue(item, known));
    return copy;
  }
  if (value instanceof Set) {
    const copy = keep(new Set());
    for (const item of value) copy.add(copyValue(item, known));
    return copy;
  }
  if (value instanceof DOMException) return keep(new DOMException(value.message, value.name));
  if (value instanceof Error) {
    const made = keep(new ({ EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError }[value.name] ?? Error)(value.message));
    if ("cause" in value) hide(made, { cause: copyValue(value.cause, known) });
    return made;
  }
  if (g.Blob && value instanceof g.Blob) return keep(value);
  if (isKey(value)) return keep(copyKey(value));
  if (cannotLeave(value)) throw cannotCopy(value);
  return fill(keep({}));
};
expose({ structuredClone: function structuredClone(value, options) { return copyMessage(value, movedOf(options)); } });

// === Patterns ===
/** The same pattern, but it does not look further than the start of the text. */
const ANCHORED = Symbol("anchored");
/** Whether everything that a pattern can match begins at the start of the text. */
const isAnchored = ({ source, flags }) => {
  if (source[0] !== "^" || /[gmy]/.test(flags)) return false;
  let depth = 0, isInSet = false;
  for (let i = 1; i < source.length; i++) {
    const c = source[i];
    if (c === "\\") i++;
    else if (isInSet) isInSet = c !== "]";
    else if (c === "[") isInSet = true;
    else if (c === "(") depth++;
    else if (c === ")") depth--;
    else if (c === "|" && depth === 0) return false;
  }
  return true;
};
const { exec } = RegExp.prototype;
/** The last match of the page's own scripts. Its parts are only read again when a script asks for them. */
const last = { pattern: null, text: "", input: "", start: 0, parts: null };
hide(RegExp.prototype, {
  /** All other functions that look for a pattern call this one. */
  exec(text) {
    let pattern = this;
    // The engine looks for a match everywhere in the text, even if there can only be one at the start.
    // Programs that take a long text apart from the front would take forever because of that.
    if (typeof text === "string" && text.length >= 500) {
      let twin = this[ANCHORED];
      if (twin === undefined) {
        twin = isAnchored(this) ? new RegExp(this.source, `${this.flags}y`) : null;
        if (Object.isExtensible(this)) hide(this, { [ANCHORED]: twin });
      }
      if (twin) {
        twin.lastIndex = 0;
        pattern = twin;
      }
    }
    const found = exec.call(pattern, text);
    if (found !== null && host.is_page_asking()) {
      last.pattern = pattern;
      last.text = last.input = found.input;
      last.start = found.index;
      last.parts = null;
    }
    return found;
  },
});
const lastParts = () => {
  if (!last.parts && last.pattern) {
    const again = new RegExp(last.pattern.source, `${last.pattern.flags.replace(/[gy]/g, "")}y`);
    again.lastIndex = last.start;
    last.parts = exec.call(again, last.text);
  }
  return last.parts ?? [""];
};
/** Old scripts read the last match like this, for example to find out which browser it is. */
const LAST_MATCH = {
  lastMatch: ["$&", () => lastParts()[0]],
  lastParen: ["$+", () => (lastParts().length > 1 ? lastParts().at(-1) : "")],
  leftContext: ["$`", () => last.text.slice(0, last.start)],
  rightContext: ["$'", () => last.text.slice(last.start + lastParts()[0].length)],
};
for (let i = 1; i <= 9; i++) LAST_MATCH[`$${i}`] = [`$${i}`, () => lastParts()[i]];
for (const [name, [sign, read]] of Object.entries(LAST_MATCH)) {
  const get = () => read() ?? "";
  for (const key of [name, sign]) Object.defineProperty(RegExp, key, { get, configurable: true });
}
for (const key of ["input", "$_"]) {
  Object.defineProperty(RegExp, key, { get: () => last.input, set: (value) => { last.input = String(value); }, configurable: true });
}
