// === Databases ===
// Ocelot keeps them. The page works with a copy, and tells Ocelot what a transaction has changed.
const databases = new Map();
const kindOfKey = (key) =>
  typeof key === "number" && !Number.isNaN(key) ? 1
  : key instanceof Date && !Number.isNaN(key.getTime()) ? 2
  : typeof key === "string" ? 3
  : key instanceof ArrayBuffer || ArrayBuffer.isView(key) ? 4
  : Array.isArray(key) && key.every(kindOfKey) ? 5 : 0;
const compareKeys = (a, b) => {
  // Almost all keys are like this.
  if (typeof a === typeof b && (typeof a === "string" || typeof a === "number")) {
    if (a < b) return -1;
    if (a > b) return 1;
    if (a === b) return 0;
  }
  const kind = kindOfKey(a), other = kindOfKey(b);
  if (!kind || !other) throw new DOMException("This cannot be a key", "DataError");
  if (kind !== other) return kind < other ? -1 : 1;
  if (kind >= 4) {
    const [one, two] = kind === 4 ? [bytesOf(a), bytesOf(b)] : [a, b];
    for (let i = 0; i < one.length && i < two.length; i++) {
      const order = kind === 4 ? Math.sign(one[i] - two[i]) : compareKeys(one[i], two[i]);
      if (order) return order;
    }
    return Math.sign(one.length - two.length);
  }
  if (kind === 2) [a, b] = [a.getTime(), b.getTime()];
  return a < b ? -1 : a > b ? 1 : 0;
};
const checkKey = (key) => {
  const kind = kindOfKey(key);
  if (!kind) throw new DOMException("This cannot be a key", "DataError");
  return kind === 2 ? new Date(key.getTime()) : kind === 4 ? bytesOf(key).slice().buffer : kind === 5 ? key.map(checkKey) : key;
};

// Scripts can replace these.
const { stringify, parse } = JSON;
const VIEWS = new Map([DataView, Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, BigInt64Array, BigUint64Array, Float32Array, Float64Array, g.Float16Array].filter(Boolean).map((kind) => [kind.name, kind]));
/**
 * Writes a value as JSON, with everything that `copyValue` can copy. What JSON does not have is a list
 * that starts with a letter. That goes for lists as well. The bytes of buffers go into another list,
 * and ports are only given by their place in the list of those that go along.
 */
const jsonOf = (value, buffers = [], ports = []) => {
  const known = new Map();
  let size = 0;
  const addBytes = (bytes) => { buffers.push(bytes); size += bytes.length; return `${size - bytes.length},${bytes.length}`; };
  const list = (kind, items) => { let text = `["${kind}"`; for (const item of items) text += `,${write(item)}`; return `${text}]`; };
  const writePlain = (value) => {
    let text = "{";
    for (const name of keysOf(value)) {
      const item = value[name];
      text += `${text === "{" ? "" : ","}${stringify(name)}:${typeof item === "string" ? stringify(item) : write(item)}`;
    }
    return `${text}}`;
  };
  const write = (value) => {
    if (typeof value === "string") return stringify(value);
    if (typeof value === "number") return Object.is(value, -0) ? '["n","-0"]' : Number.isFinite(value) ? `${value}` : `["n","${value}"]`;
    if (value === undefined) return '["u"]';
    if (typeof value === "bigint") return `["i","${value}"]`;
    if (typeof value === "function" || typeof value === "symbol") throw cannotCopy(value);
    if (typeof value !== "object" || value === null) return `${value}`;
    if (known.has(value)) return `["=",${known.get(value)}]`;
    known.set(value, known.size);
    if (Array.isArray(value)) {
      const names = keysOf(value), { length } = value;
      if (names.length === length && (!length || names[length - 1] === `${length - 1}`)) return list("a", value);
      return list("A", [length, ...names.flatMap((name) => [name, value[name]])]);
    }
    // Most objects are like this, and the checks below take a while.
    if (isPlain(value)) return writePlain(value);
    if (value instanceof Date) return list("d", [value.getTime()]);
    if (value instanceof RegExp) return list("r", [value.source, value.flags]);
    if (value instanceof ArrayBuffer) return `["b",${addBytes(new Uint8Array(value))}]`;
    if (ArrayBuffer.isView(value)) return list("v", [value instanceof DataView ? "DataView" : value[Symbol.toStringTag], value.buffer, value.byteOffset, value.length ?? value.byteLength]);
    if (value instanceof Map) return list("m", [...value].flat());
    if (value instanceof Set) return list("s", value);
    if (value instanceof DOMException) return list("x", [value.message, value.name]);
    if (value instanceof Error) return list("e", [value.name, value.message, ..."cause" in value ? [value.cause] : []]);
    if (value instanceof File) return `["F",${addBytes(value[BYTES])},${stringify(value.type)},${stringify(value.name)},${value.lastModified}]`;
    if (value instanceof Blob) return `["B",${addBytes(value[BYTES])},${stringify(value.type)}]`;
    if (value instanceof Boolean || value instanceof Number || value instanceof String) return list("o", [value.valueOf()]);
    if (isKey(value)) return `["k","${host.seal_key(keyState(value).secret)}"]`;
    if (ports.includes(value)) return `["p",${ports.indexOf(value)}]`;
    if (cannotLeave(value)) throw cannotCopy(value);
    return writePlain(value);
  };
  return write(value);
};
const valueOfJson = (text, bytes, ports) => {
  const known = [];
  // Whatever others can refer to has to be known before its content.
  const keep = (value, fill) => { known.push(value); fill?.(value); return value; };
  const read = (part) => {
    if (typeof part !== "object" || part === null) return part;
    if (!Array.isArray(part)) return keep(part, () => { for (const name of Object.keys(part)) part[name] = read(part[name]); });
    const [kind, one, two, three, four, five] = part;
    switch (kind) {
      case "a": return keep(new Array(part.length - 1), (all) => { for (let i = 1; i < part.length; i++) all[i - 1] = read(part[i]); });
      case "A": return keep(new Array(one), (all) => { for (let i = 2; i < part.length; i += 2) all[part[i]] = read(part[i + 1]); });
      case "n": return Number(one);
      case "u": return undefined;
      case "i": return BigInt(one);
      case "=": return known[one];
      case "d": return keep(new Date(read(one)));
      case "r": return keep(new RegExp(one, two));
      case "b": return keep(bytes.slice(one, one + two).buffer);
      case "v": {
        const place = known.push(null) - 1;
        return known[place] = new (VIEWS.get(one))(read(two), three, four);
      }
      case "m": return keep(new Map(), (map) => { for (let i = 1; i < part.length; i += 2) map.set(read(part[i]), read(part[i + 1])); });
      case "s": return keep(new Set(), (set) => { for (let i = 1; i < part.length; i++) set.add(read(part[i])); });
      case "e": return keep(copyValue(Object.assign(new Error(two), { name: one })), (error) => { if (part.length > 3) hide(error, { cause: read(three) }); });
      case "x": return keep(new DOMException(one, two));
      case "p": return keep(ports[one]);
      case "F": return keep(new File([bytes.subarray(one, one + two)], four, { type: three, lastModified: five }));
      case "B": return keep(new Blob([bytes.subarray(one, one + two)], { type: three }));
      case "o": return keep(Object(read(one)));
      case "k": {
        const secret = host.unseal_key(one);
        if (secret) return keep(keyWith(secret));
      }
    }
    throw new DOMException("This value cannot be read", "DataError");
  };
  return read(parse(text));
};
/** A value as Ocelot keeps it: the length of the text, the text, and the bytes of all buffers. */
const pack = (value) => {
  const buffers = [], text = host.encode(jsonOf(value, buffers));
  return joinBytes([new Uint8Array(new Uint32Array([text.length]).buffer), text, ...buffers]);
};
const unpack = (bytes) => {
  const end = 4 + new DataView(bytes.buffer, bytes.byteOffset).getUint32(0, true);
  return valueOfJson(decodeText(bytes.subarray(4, end)), bytes.subarray(end));
};
/** Keys are part of a name, so the same key always has to have the same text. */
const textOfKey = (key) => {
  if (typeof key === "string") return stringify(key);
  if (typeof key === "number") return Number.isFinite(key) ? `${key}` : `{"n":"${key}"}`;
  if (key instanceof Date) return `{"d":${key.getTime()}}`;
  if (Array.isArray(key)) return `[${key.map(textOfKey)}]`;
  return `{"b":"${Array.from(bytesOf(key), (byte) => byte.toString(16).padStart(2, "0")).join("")}"}`;
};
const keyOf = (part) => {
  if (Array.isArray(part)) return part.map(keyOf);
  if (typeof part !== "object") return part;
  return "n" in part ? Number(part.n) : "d" in part ? new Date(part.d) : Uint8Array.from(part.b.match(/../g) ?? [], (byte) => parseInt(byte, 16)).buffer;
};
/** Something in a store that is only read when it is needed. */
class Kept {
  constructor(key, bytes) { this.key = key; this.bytes = bytes; }
  get value() {
    if (this.bytes) { this.known = unpack(this.bytes); this.bytes = null; }
    return this.known;
  }
}

const RANGE = Symbol("range");
class IDBKeyRange {
  constructor(token, lower, upper, lowerOpen, upperOpen) {
    if (token !== RANGE) illegal();
    Object.assign(this, { lower, upper, lowerOpen: !!lowerOpen, upperOpen: !!upperOpen });
  }
  static only(key) { key = checkKey(key); return new IDBKeyRange(RANGE, key, key); }
  static lowerBound(lower, isOpen) { return new IDBKeyRange(RANGE, checkKey(lower), undefined, isOpen, true); }
  static upperBound(upper, isOpen) { return new IDBKeyRange(RANGE, undefined, checkKey(upper), true, isOpen); }
  static bound(lower, upper, lowerOpen, upperOpen) {
    if (compareKeys(lower, upper) > 0) throw new DOMException("The range ends before it starts", "DataError");
    return new IDBKeyRange(RANGE, checkKey(lower), checkKey(upper), lowerOpen, upperOpen);
  }
  includes(key) {
    const isAbove = this.lower === undefined || compareKeys(key, this.lower) >= (this.lowerOpen ? 1 : 0);
    return isAbove && (this.upper === undefined || compareKeys(key, this.upper) <= (this.upperOpen ? -1 : 0));
  }
}
const rangeOf = (query) => (query === undefined || query === null ? new IDBKeyRange(RANGE) : query instanceof IDBKeyRange ? query : IDBKeyRange.only(query));

/** Where a key is or belongs in a list that is in order. */
const placeOf = (entries, key) => {
  let start = 0, end = entries.length;
  while (start < end) {
    const middle = (start + end) >> 1;
    if (compareKeys(entries[middle].key, key) < 0) start = middle + 1;
    else end = middle;
  }
  return start;
};
/** The entries of a list that are in a range. */
const entriesIn = (entries, range) => {
  let start = range.lower === undefined ? 0 : placeOf(entries, range.lower);
  while (range.lowerOpen && range.lower !== undefined && start < entries.length && compareKeys(entries[start].key, range.lower) === 0) start++;
  let end = start;
  if (range.upper === undefined) end = entries.length;
  else for (end = placeOf(entries, range.upper); !range.upperOpen && end < entries.length && compareKeys(entries[end].key, range.upper) === 0;) end++;
  return entries.slice(start, Math.max(start, end));
};
const valueAt = (value, path) => {
  if (Array.isArray(path)) {
    const all = path.map((part) => valueAt(value, part));
    return all.some((part) => !kindOfKey(part)) ? undefined : all;
  }
  if (path === "") return value;
  for (const name of path.split(".")) {
    if (value === undefined || value === null) return undefined;
    value = value[name];
  }
  return value;
};
/** The entries of an index, which are found again after each change. */
const indexed = (store, index) => {
  if (index.entries) return index.entries;
  index.entries = [];
  for (const { key: primary, value } of store.entries) {
    let keys = [valueAt(value, index.keyPath)];
    if (index.multiEntry && Array.isArray(keys[0])) keys = keys[0].filter((key, i, all) => kindOfKey(key) && all.findIndex((other) => kindOfKey(other) && compareKeys(key, other) === 0) === i);
    for (const key of keys) if (kindOfKey(key)) index.entries.push({ key, primary, value });
  }
  index.entries.sort((a, b) => compareKeys(a.key, b.key) || compareKeys(a.primary, b.primary));
  return index.entries;
};
const changed = (store) => { for (const index of store.indexes.values()) index.entries = null; };
/** Keeps what a store had before the first change, in case that has to be undone. */
const beforeChange = (transaction, store) => {
  const state = transaction[STATE];
  if (transaction.mode === "readonly") throw new DOMException("This transaction can only read", "ReadOnlyError");
  if (!state.undo.has(store)) state.undo.set(store, { entries: store.entries, next: store.next });
  // Others may still go through the old list.
  if (state.undo.get(store).entries === store.entries) store.entries = store.entries.slice();
};
/** The names of what Ocelot keeps: "" is the shape of the database, and the others belong to stores. */
const nameOfNext = (store) => `n${store.id}`;
const nameOfEntry = (store, key) => `e${store.id}:${textOfKey(key)}`;
const shapeOf = ({ version, last, stores }) => jsonOf({
  version,
  last,
  stores: [...stores.values()].map(({ id, name, keyPath, autoIncrement, indexes }) => ({
    id, name, keyPath, autoIncrement, indexes: [...indexes.values()].map(({ name, keyPath, unique, multiEntry }) => ({ name, keyPath, unique, multiEntry })),
  })),
});
const setShape = (data, shape) => {
  const known = new Map([...data.stores.values()].map((store) => [store.id, store]));
  const { version, last, stores } = shape ? valueOfJson(shape) : { version: 0, last: 0, stores: [] };
  Object.assign(data, { shape, version, last, stores: new Map() });
  for (const { indexes, ...store } of stores) {
    const all = new Map(indexes.map((index) => [index.name, { ...index, entries: null }]));
    data.stores.set(store.name, Object.assign(known.get(store.id) ?? { next: 1, entries: [] }, store, { indexes: all }));
  }
};
/** The transactions that change something. Other pages wait until they are over. */
const writing = new Set();
const letOthersWrite = () => { if (!writing.size) host.leave_databases(); };
/** Reads what other pages have changed, unless a transaction has made changes to what is here. */
const refresh = (data, toChange) => {
  if ([...writing].some((transaction) => data.transactions.has(transaction))) return;
  const news = host.read_database(data.name, toChange), isAll = news[0], before = data.shape;
  if (!isAll && news.length === 1) return;
  const shape = isAll ? (news[1] === "" ? decodeText(news[2]) : "") : before;
  if (shape !== before) setShape(data, shape);
  if (isAll) for (const store of data.stores.values()) Object.assign(store, { next: 1, entries: [] });
  let stores = new Map([...data.stores.values()].map((store) => [store.id, store]));
  for (let i = 1; i < news.length; i += 2) {
    const name = news[i], bytes = news[i + 1];
    if (name === "") {
      if (isAll) continue;
      setShape(data, decodeText(bytes));
      stores = new Map([...data.stores.values()].map((store) => [store.id, store]));
      continue;
    }
    const end = name.indexOf(":"), store = stores.get(Number(name.slice(1, end < 0 ? undefined : end)));
    if (!store) continue;
    if (end < 0) { store.next = bytes ? unpack(bytes) : 1; continue; }
    const key = keyOf(parse(name.slice(end + 1)));
    if (isAll) { store.entries.push(new Kept(key, bytes)); continue; }
    const place = placeOf(store.entries, key), isThere = place < store.entries.length && compareKeys(store.entries[place].key, key) === 0;
    store.entries.splice(place, isThere ? 1 : 0, ...bytes ? [new Kept(key, bytes)] : []);
  }
  for (const store of data.stores.values()) {
    if (isAll) store.entries.sort((a, b) => compareKeys(a.key, b.key));
    changed(store);
  }
  // Another page has changed the version or deleted the database, so these cannot go on.
  if (data.shape !== before) for (const db of [...data.open]) {
    for (const transaction of [...data.transactions]) if (transaction.db === db) endTransaction(transaction, new DOMException("Another page has changed the database", "AbortError"));
    db.close();
    dispatch(db, new Event("close"));
  }
};
/** Lets Ocelot keep what a transaction has changed, and gives the problem if there is one. */
const save = (transaction) => {
  const { db, changes, undo } = transaction[STATE], { data } = db[STATE], list = [];
  const shape = transaction.mode === "versionchange" ? shapeOf(data) : data.shape;
  try {
    if (shape !== data.shape) list.push("", host.encode(shape));
    for (const [store, before] of undo) if (store.next !== before.next && data.stores.get(store.name) === store) list.push(nameOfNext(store), pack(store.next));
    for (const [name, entry] of changes) list.push(name, entry && pack(entry.value));
    const problem = list.length ? host.write_database(data.name, list) : null;
    if (!problem) { data.shape = shape; return null; }
    if (problem === "full") return new DOMException("There is no more room", "QuotaExceededError");
    if (problem === "outdated") return new DOMException("Another page has changed the database", "AbortError");
    return new DOMException(problem, "UnknownError");
  } catch (error) {
    return new DOMException(`This cannot be kept: ${error.message}`, "UnknownError");
  }
};
/** Starts a transaction with what is there now. */
const begin = (transaction) => {
  const state = transaction[STATE], { data } = state.db[STATE], isWriting = transaction.mode !== "readonly";
  // Nothing should change while someone only reads. But those who write have to know everything.
  if (isWriting || ![...data.transactions].some((other) => other[STATE].hasStarted)) refresh(data, isWriting);
  state.hasStarted = true;
  if (!isWriting) return;
  if (state.isOver) letOthersWrite();
  else writing.add(transaction);
};
const putEntry = (transaction, store, key, value, isNew) => {
  const place = placeOf(store.entries, key), isThere = place < store.entries.length && compareKeys(store.entries[place].key, key) === 0;
  if (isThere && isNew) throw new DOMException("There is something with this key already", "ConstraintError");
  for (const index of store.indexes.values()) {
    if (!index.unique) continue;
    const wanted = valueAt(value, index.keyPath);
    const found = kindOfKey(wanted) ? entriesIn(indexed(store, index), rangeOf(wanted)) : [];
    if (found.some((entry) => compareKeys(entry.primary, key) !== 0)) throw new DOMException(`There is something else with this ${index.name}`, "ConstraintError");
  }
  beforeChange(transaction, store);
  const entry = { key, value };
  store.entries.splice(place, isThere ? 1 : 0, entry);
  transaction[STATE].changes.set(nameOfEntry(store, key), entry);
  changed(store);
  return key;
};

class IDBRequest extends EventTarget {
  constructor(token) { if (token !== RANGE) illegal(); super(); Object.assign(this, { error: null, source: null, transaction: null, readyState: "pending" }); hide(this, { [STATE]: { result: undefined } }); }
  get result() {
    if (this.readyState === "pending") throw new DOMException("There is no answer yet", "InvalidStateError");
    return this[STATE].result;
  }
  get [EVENT_PARENT]() { return this.transaction; }
}
handlers(IDBRequest.prototype, ["success", "error"]);
class IDBOpenDBRequest extends IDBRequest {}
handlers(IDBOpenDBRequest.prototype, ["blocked", "upgradeneeded"]);
class IDBVersionChangeEvent extends Event {
  constructor(type, init = {}) { super(type, init); Object.assign(this, { oldVersion: init.oldVersion ?? 0, newVersion: init.newVersion ?? null }); }
}

/** Does something for a transaction when it is its turn. */
const ask = (transaction, source, work, request = new IDBRequest(RANGE)) => {
  const state = transaction[STATE];
  if (state.isOver || !state.isActive) throw new DOMException("This transaction is over", "TransactionInactiveError");
  Object.assign(request, { source, transaction, readyState: "pending" });
  state.queue.push({ request, work });
  startTransactions(state.db);
  return request;
};
const answer = (transaction, { request, work }) => {
  let event;
  try {
    request[STATE].result = work();
    request.error = null;
    event = new Event("success");
  } catch (error) {
    request[STATE].result = undefined;
    request.error = error;
    event = new Event("error", { bubbles: true, cancelable: true });
  }
  request.readyState = "done";
  transaction[STATE].isActive = true;
  const isAccepted = dispatch(request, event);
  if (request.error && isAccepted && !transaction[STATE].isOver) endTransaction(transaction, request.error);
};
/** How long requests may be answered in a row before something else gets a turn, in milliseconds. */
const DATABASE_TURN = 8;
/** Runs the transactions of a database in order. The ones that only read do not wait for each other. */
const startTransactions = (db) => {
  const { data } = db[STATE];
  if (data.isWorking) return;
  data.isWorking = true;
  later(() => {
    data.isWorking = false;
    const busy = new Set(), read = new Set();
    for (const transaction of [...data.transactions]) {
      const { stores, queue, isOver } = transaction[STATE], isWriting = transaction.mode !== "readonly";
      if (isOver) continue;
      const mayRun = ![...stores].some((name) => busy.has(name) || (isWriting && read.has(name)));
      for (const name of stores) (isWriting ? busy : read).add(name);
      if (!mayRun) continue;
      if (!transaction[STATE].hasStarted) begin(transaction);
      const start = host.now();
      while (queue.length && host.now() - start < DATABASE_TURN) {
        answer(transaction, queue.shift());
        // Scripts often ask for the next thing in a promise.
        host.run_jobs();
      }
      if (!queue.length) endTransaction(transaction, null);
    }
    if (data.transactions.size) startTransactions(db);
  });
};
const endTransaction = (transaction, error, isAborted = !!error) => {
  const state = transaction[STATE], { data } = state.db[STATE];
  if (state.isOver) return;
  state.isOver = true;
  data.transactions.delete(transaction);
  if (!isAborted) {
    error = save(transaction);
    isAborted = !!error;
  }
  if (writing.delete(transaction)) letOthersWrite();
  if (isAborted) {
    transaction.error = error;
    for (const [store, before] of state.undo) { Object.assign(store, before); changed(store); }
    state.revert?.();
    for (const { request } of state.queue.splice(0)) {
      Object.assign(request, { readyState: "done", error: new DOMException("The transaction was stopped", "AbortError") });
      dispatch(request, new Event("error", { bubbles: true, cancelable: true }));
    }
  }
  dispatch(transaction, new Event(isAborted ? "abort" : "complete", { bubbles: isAborted }));
  state.ended?.(isAborted);
};

class IDBTransaction extends EventTarget {
  constructor(token, db, stores, mode, options) {
    if (token !== RANGE) illegal();
    super();
    Object.assign(this, { db, mode, error: null, durability: options?.durability ?? "default" });
    hide(this, { [STATE]: { db, stores: new Set(stores), queue: [], undo: new Map(), changes: new Map(), hasStarted: false, isOver: false, isActive: true, made: new Map() } });
    db[STATE].data.transactions.add(this);
    startTransactions(db);
  }
  get objectStoreNames() { return nameList(this.mode === "versionchange" ? this.db[STATE].data.stores.keys() : this[STATE].stores); }
  get [EVENT_PARENT]() { return this.db; }
  objectStore(name) {
    const { stores, made, isOver, db } = this[STATE], data = db[STATE].data.stores.get(String(name));
    if (isOver) throw new DOMException("This transaction is over", "InvalidStateError");
    if (!data || (this.mode !== "versionchange" && !stores.has(String(name)))) throw new DOMException(`There is no store "${name}" in this transaction`, "NotFoundError");
    if (made.get(name)?.[STATE] !== data) made.set(name, Object.assign(hide(Object.create(IDBObjectStore.prototype), { [STATE]: data }), { transaction: this }));
    return made.get(name);
  }
  abort() {
    if (this[STATE].isOver) throw new DOMException("This transaction is over", "InvalidStateError");
    endTransaction(this, null, true);
  }
  commit() {}
}
handlers(IDBTransaction.prototype, ["complete", "error", "abort"]);
const nameList = (names) => {
  const list = [...names].sort();
  return Object.assign(Object.create(DOMStringList.prototype), list, { length: list.length });
};
class DOMStringList { constructor() { illegal(); } item(i) { return this[i] ?? null; } contains(name) { return [...this].includes(String(name)); } [Symbol.iterator]() { return Array.prototype[Symbol.iterator].call(this); } }

/** What stores and indexes have in common. */
const reading = {
  get(query) { const range = this.need(query); return this.read(() => copyValue(entriesIn(this.list(), range)[0]?.value)); },
  getKey(query) { const range = this.need(query); return this.read(() => { const found = entriesIn(this.list(), range)[0]; return found?.primary ?? found?.key; }); },
  getAll(query, count) { return this.all(query, count, (entry) => copyValue(entry.value)); },
  getAllKeys(query, count) { return this.all(query, count, (entry) => entry.primary ?? entry.key); },
  count(query) { const range = rangeOf(query); return this.read(() => entriesIn(this.list(), range).length); },
  openCursor(query, direction) { return openCursor(this, IDBCursorWithValue, query, direction); },
  openKeyCursor(query, direction) { return openCursor(this, IDBCursor, query, direction); },
};
const helpers = {
  need(query) { if (query === undefined || query === null) throw new DOMException("There has to be a key", "DataError"); return rangeOf(query); },
  read(work) { return ask(this.transaction ?? this.objectStore.transaction, this, work); },
  all(query, count, pick) {
    if (query && typeof query === "object" && !(query instanceof IDBKeyRange) && !kindOfKey(query)) ({ query, count } = query);
    const range = rangeOf(query);
    return this.read(() => entriesIn(this.list(), range).slice(0, count > 0 ? count : undefined).map(pick));
  },
};
const changesVersion = (transaction) => {
  if (transaction.mode !== "versionchange") throw new DOMException("Only a new version can change this", "InvalidStateError");
};
class IDBObjectStore {
  constructor() { illegal(); }
  get name() { return this[STATE].name; }
  get keyPath() { return this[STATE].keyPath; }
  get autoIncrement() { return this[STATE].autoIncrement; }
  get indexNames() { return nameList(this[STATE].indexes.keys()); }
  put(value, key) { return this.write(value, key, false); }
  add(value, key) { return this.write(value, key, true); }
  delete(query) {
    const range = this.need(query), store = this[STATE];
    if (this.transaction.mode === "readonly") throw new DOMException("This transaction can only read", "ReadOnlyError");
    return this.read(() => {
      const gone = new Set(entriesIn(store.entries, range));
      if (!gone.size) return;
      beforeChange(this.transaction, store);
      store.entries = store.entries.filter((entry) => !gone.has(entry));
      for (const { key } of gone) this.transaction[STATE].changes.set(nameOfEntry(store, key), null);
      changed(store);
    });
  }
  clear() { return this.delete(new IDBKeyRange(RANGE)); }
  index(name) {
    const index = this[STATE].indexes.get(String(name));
    if (!index) throw new DOMException(`There is no index "${name}"`, "NotFoundError");
    return Object.assign(hide(Object.create(IDBIndex.prototype), { [STATE]: index }), { objectStore: this });
  }
  createIndex(name, keyPath, { unique = false, multiEntry = false } = {}) {
    changesVersion(this.transaction);
    const { indexes } = this[STATE];
    if (indexes.has(String(name))) throw new DOMException(`There is an index "${name}" already`, "ConstraintError");
    indexes.set(String(name), { name: String(name), keyPath: Array.isArray(keyPath) ? keyPath.map(String) : String(keyPath), unique: !!unique, multiEntry: !!multiEntry, entries: null });
    return this.index(name);
  }
  deleteIndex(name) { changesVersion(this.transaction); this[STATE].indexes.delete(String(name)); }
}
hide(IDBObjectStore.prototype, reading);
hide(IDBObjectStore.prototype, {
  ...helpers,
  list() { return this[STATE].entries; },
  write(value, key, isNew) {
    const store = this[STATE], { transaction } = this;
    if (transaction.mode === "readonly") throw new DOMException("This transaction can only read", "ReadOnlyError");
    value = copyValue(value);
    if (store.keyPath !== null) {
      if (key !== undefined) throw new DOMException("The key is part of the value here", "DataError");
      key = valueAt(value, store.keyPath);
    }
    if (key !== undefined || !store.autoIncrement) key = checkKey(key);
    return ask(transaction, this, () => {
      if (key === undefined) {
        beforeChange(transaction, store);
        key = store.next++;
        if (store.keyPath !== null) {
          const names = store.keyPath.split("."), last = names.pop();
          let target = value;
          for (const name of names) target = target[name] ??= {};
          target[last] = key;
        }
      } else if (store.autoIncrement && typeof key === "number" && key >= store.next) {
        beforeChange(transaction, store);
        store.next = Math.floor(key) + 1;
      }
      return putEntry(transaction, store, key, value, isNew);
    });
  },
});
class IDBIndex {
  constructor() { illegal(); }
  get name() { return this[STATE].name; }
  get keyPath() { return this[STATE].keyPath; }
  get unique() { return this[STATE].unique; }
  get multiEntry() { return this[STATE].multiEntry; }
}
hide(IDBIndex.prototype, reading);
hide(IDBIndex.prototype, { ...helpers, list() { return indexed(this.objectStore[STATE], this[STATE]); } });

class IDBCursor {
  constructor() { illegal(); }
  continue(key) {
    const { isBackwards } = this[STATE];
    this.move((entry) => key === undefined || (isBackwards ? compareKeys(entry.key, key) <= 0 : compareKeys(entry.key, key) >= 0));
  }
  continuePrimaryKey(key, primary) { this.move((entry) => (compareKeys(entry.key, key) || compareKeys(entry.primary ?? entry.key, primary)) >= 0); }
  advance(count) { this.move(() => --count <= 0); }
  update(value) { const store = this.source.objectStore ?? this.source; return store.write(value, store.keyPath === null ? this.primaryKey : undefined, false); }
  delete() { return (this.source.objectStore ?? this.source).delete(this.primaryKey); }
}
class IDBCursorWithValue extends IDBCursor {}
const isPast = (one, other) => compareKeys(one.key, other.key) || compareKeys(one.primary ?? one.key, other.primary ?? other.key);
hide(IDBCursor.prototype, {
  move(isWanted) {
    const { source, request, range, isBackwards, isUnique } = this[STATE], last = this[STATE].entry;
    ask(request.transaction, source, () => {
      // The list can have changed since the last step.
      let rest = entriesIn(source.list(), range);
      if (isBackwards) rest.reverse();
      if (last) rest = rest.filter((entry) => (isUnique ? compareKeys(entry.key, last.key) : isPast(entry, last)) * (isBackwards ? -1 : 1) > 0);
      if (isUnique) rest = rest.filter((entry, i) => i === 0 || compareKeys(entry.key, rest[i - 1].key) !== 0);
      const next = rest.find(isWanted);
      if (!next) return null;
      this[STATE].entry = next;
      Object.assign(this, { key: next.key, primaryKey: next.primary ?? next.key });
      if (this instanceof IDBCursorWithValue) this.value = copyValue(next.value);
      return this;
    }, request);
  },
});
const openCursor = (source, Kind, query, direction = "next") => {
  if (query && typeof query === "object" && !(query instanceof IDBKeyRange) && !kindOfKey(query)) ({ query, direction = "next" } = query);
  const request = new IDBRequest(RANGE);
  request.transaction = source.transaction ?? source.objectStore.transaction;
  const cursor = Object.assign(Object.create(Kind.prototype), { source, direction, request });
  hide(cursor, { [STATE]: { source, request, range: rangeOf(query), isBackwards: direction.startsWith("prev"), isUnique: direction.endsWith("unique"), entry: null } });
  cursor.move(() => true);
  return request;
};

class IDBDatabase extends EventTarget {
  constructor(token, data) { if (token !== RANGE) illegal(); super(); hide(this, { [STATE]: { data, isClosed: false, upgrade: null } }); }
  get name() { return this[STATE].data.name; }
  get version() { return this[STATE].data.version; }
  get objectStoreNames() { return nameList(this[STATE].data.stores.keys()); }
  transaction(names, mode = "readonly", options) {
    const { data, isClosed, upgrade } = this[STATE];
    if (isClosed || upgrade) throw new DOMException("The database is closed or changes its version", "InvalidStateError");
    names = typeof names === "string" ? [names] : [...names].map(String);
    const missing = names.find((name) => !data.stores.has(name));
    if (missing !== undefined) throw new DOMException(`There is no store "${missing}"`, "NotFoundError");
    if (!names.length) throw new DOMException("A transaction needs a store", "InvalidAccessError");
    return new IDBTransaction(RANGE, this, names, mode, options);
  }
  createObjectStore(name, { keyPath = null, autoIncrement = false } = {}) {
    const { data, upgrade } = this[STATE];
    if (!upgrade) throw new DOMException("Only a new version can change this", "InvalidStateError");
    name = String(name);
    if (data.stores.has(name)) throw new DOMException(`There is a store "${name}" already`, "ConstraintError");
    if (keyPath !== null) keyPath = Array.isArray(keyPath) ? keyPath.map(String) : String(keyPath);
    // Numbers are never used again, so that nothing can end up in the wrong store.
    data.stores.set(name, { id: ++data.last, name, keyPath, autoIncrement: !!autoIncrement, next: 1, entries: [], indexes: new Map() });
    return upgrade.objectStore(name);
  }
  deleteObjectStore(name) {
    const { data, upgrade } = this[STATE];
    if (!upgrade) throw new DOMException("Only a new version can change this", "InvalidStateError");
    const store = data.stores.get(String(name)), { changes } = upgrade[STATE];
    if (!store) throw new DOMException(`There is no store "${name}"`, "NotFoundError");
    data.stores.delete(store.name);
    changes.set(nameOfNext(store), null);
    for (const { key } of store.entries) changes.set(nameOfEntry(store, key), null);
  }
  close() { const { data } = this[STATE]; this[STATE].isClosed = true; data.open.delete(this); checkWaiting(data); }
}
handlers(IDBDatabase.prototype, ["abort", "close", "error", "versionchange"]);

/** Does what waits for a database. Changing its version needs everyone else to close it. */
const checkWaiting = (data) => {
  if (data.isChecking) return;
  data.isChecking = true;
  later(() => {
    data.isChecking = false;
    const job = data.waiting[0];
    if (!job || data.isChanging) return;
    refresh(data, true);
    if (job.needsAlone() && data.open.size) {
      letOthersWrite();
      if (job.hasAsked) return;
      job.hasAsked = true;
      const versions = { oldVersion: data.version, newVersion: job.version ?? null };
      for (const db of [...data.open]) dispatch(db, new IDBVersionChangeEvent("versionchange", versions));
      if (data.open.size) dispatch(job.request, new IDBVersionChangeEvent("blocked", versions));
      else checkWaiting(data);
      return;
    }
    data.waiting.shift();
    job.run();
    letOthersWrite();
    checkWaiting(data);
  });
};
const databaseCalled = (name) => {
  if (!databases.has(name)) databases.set(name, { name, version: 0, last: 0, stores: new Map(), shape: "", open: new Set(), waiting: [], transactions: new Set(), isWorking: false, isChecking: false, isChanging: false });
  return databases.get(name);
};
const waitFor = (name, job) => {
  const data = databaseCalled(String(name)), request = new IDBOpenDBRequest(RANGE);
  data.waiting.push({ request, ...job(data, request) });
  checkWaiting(data);
  return request;
};
const finishOpening = (request, result, error, event) => {
  Object.assign(request, { readyState: "done", error, transaction: null });
  request[STATE].result = result;
  dispatch(request, event ?? (error ? new Event("error", { bubbles: true, cancelable: true }) : new Event("success")));
};
const openDatabase = (name, version) => {
  if (version !== undefined && !(Math.floor(version) >= 1)) throw new TypeError("This is not a version");
  return waitFor(name, (data, request) => ({
    version,
    needsAlone: () => (version ?? (data.version || 1)) > data.version,
    run() {
      const wanted = Math.floor(version ?? (data.version || 1)), before = data.version;
      if (wanted < before) return finishOpening(request, undefined, new DOMException(`The database has version ${before} already`, "VersionError"));
      const db = new IDBDatabase(RANGE, data);
      data.open.add(db);
      if (wanted === before) return finishOpening(request, db, null);
      const stores = new Map([...data.stores].map(([name, store]) => [name, { store, indexes: new Map(store.indexes) }]));
      data.isChanging = true;
      data.version = wanted;
      const upgrade = new IDBTransaction(RANGE, db, [], "versionchange");
      upgrade[STATE].hasStarted = true;
      writing.add(upgrade);
      db[STATE].upgrade = upgrade;
      Object.assign(upgrade[STATE], {
        revert() {
          data.version = before;
          data.stores = new Map([...stores].map(([name, { store, indexes }]) => [name, Object.assign(store, { indexes })]));
        },
        ended(isAborted) {
          db[STATE].upgrade = null;
          data.isChanging = false;
          if (isAborted) db.close();
          if (isAborted) finishOpening(request, undefined, upgrade.error ?? new DOMException("The change was stopped", "AbortError"));
          else finishOpening(request, db, null);
          checkWaiting(data);
        },
      });
      Object.assign(request, { readyState: "done", transaction: upgrade });
      request[STATE].result = db;
      dispatch(request, new IDBVersionChangeEvent("upgradeneeded", { oldVersion: before, newVersion: wanted }));
    },
  }));
};
const deleteDatabase = (name) => waitFor(name, (data, request) => ({
  needsAlone: () => true,
  run() {
    const { version } = data, problem = host.delete_database(data.name);
    if (problem) return finishOpening(request, undefined, new DOMException(problem, "UnknownError"));
    setShape(data, "");
    finishOpening(request, undefined, null, new IDBVersionChangeEvent("success", { oldVersion: version, newVersion: null }));
  },
}));
class IDBFactory {
  constructor() { illegal(); }
  open(name, version) { return openDatabase(name, version); }
  deleteDatabase(name) { return deleteDatabase(name); }
  async databases() {
    for (const name of host.database_names()) databaseCalled(name);
    for (const data of databases.values()) refresh(data, false);
    return [...databases.values()].filter((data) => data.version).map(({ name, version }) => ({ name, version }));
  }
  cmp(a, b) { return compareKeys(a, b); }
}
expose({ IDBFactory, IDBRequest, IDBOpenDBRequest, IDBVersionChangeEvent, IDBTransaction, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBDatabase, IDBKeyRange, DOMStringList, indexedDB: Object.create(IDBFactory.prototype) });
