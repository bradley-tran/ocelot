// === Databases ===
// They last as long as the page, like in the private windows of other browsers.
const databases = new Map();
const kindOfKey = (key) =>
  typeof key === "number" && !Number.isNaN(key) ? 1
  : key instanceof Date && !Number.isNaN(key.getTime()) ? 2
  : typeof key === "string" ? 3
  : key instanceof ArrayBuffer || ArrayBuffer.isView(key) ? 4
  : Array.isArray(key) && key.every(kindOfKey) ? 5 : 0;
const compareKeys = (a, b) => {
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
  if (!kindOfKey(key)) throw new DOMException("This cannot be a key", "DataError");
  return copyValue(key);
};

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
  store.entries.splice(place, isThere ? 1 : 0, { key, value });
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
      const { stores, queue } = transaction[STATE], isWriting = transaction.mode !== "readonly";
      const mayRun = ![...stores].some((name) => busy.has(name) || (isWriting && read.has(name)));
      for (const name of stores) (isWriting ? busy : read).add(name);
      if (!mayRun) continue;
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
    hide(this, { [STATE]: { db, stores: new Set(stores), queue: [], undo: new Map(), isOver: false, isActive: true, made: new Map() } });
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
    data.stores.set(name, { name, keyPath, autoIncrement: !!autoIncrement, next: 1, entries: [], indexes: new Map() });
    return upgrade.objectStore(name);
  }
  deleteObjectStore(name) {
    const { data, upgrade } = this[STATE];
    if (!upgrade) throw new DOMException("Only a new version can change this", "InvalidStateError");
    if (!data.stores.delete(String(name))) throw new DOMException(`There is no store "${name}"`, "NotFoundError");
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
    if (job.needsAlone() && data.open.size) {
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
    checkWaiting(data);
  });
};
const waitFor = (name, job) => {
  name = String(name);
  if (!databases.has(name)) databases.set(name, { name, version: 0, stores: new Map(), open: new Set(), waiting: [], transactions: new Set(), isWorking: false, isChecking: false, isChanging: false });
  const data = databases.get(name), request = new IDBOpenDBRequest(RANGE);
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
    const { version } = data;
    Object.assign(data, { version: 0, stores: new Map() });
    finishOpening(request, undefined, null, new IDBVersionChangeEvent("success", { oldVersion: version, newVersion: null }));
  },
}));
class IDBFactory {
  constructor() { illegal(); }
  open(name, version) { return openDatabase(name, version); }
  deleteDatabase(name) { return deleteDatabase(name); }
  async databases() { return [...databases.values()].filter((data) => data.version).map(({ name, version }) => ({ name, version })); }
  cmp(a, b) { return compareKeys(a, b); }
}
expose({ IDBFactory, IDBRequest, IDBOpenDBRequest, IDBVersionChangeEvent, IDBTransaction, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBDatabase, IDBKeyRange, DOMStringList, indexedDB: Object.create(IDBFactory.prototype) });
