// === The document ===
let currentScript = null, readyState = "loading", isVisible = true;
class DOMImplementation {
  createHTMLDocument(title) {
    const made = otherDocument("<!doctype html>");
    if (title !== undefined) made.title = title;
    return made;
  }
  createDocument(_, name) { const made = wrap(host.create("#document", "")); if (name) made.append(document.createElementNS(null, name)); return made; }
  createDocumentType(name) { return makeDoctype(name); }
  hasFeature() { return true; }
}
class DocumentType {
  constructor() { illegal(); }
  get nodeType() { return 10; }
  get nodeName() { return this.name; }
  get publicId() { return ""; }
  get systemId() { return ""; }
  get parentNode() { return document; }
}
const makeDoctype = (name) => Object.assign(Object.create(DocumentType.prototype), { name });
const collect = (doc, name, selector) => keep(doc, name, () => liveList(HTMLCollection.prototype, () => wrapAll(host.find_all(doc[ID], selector) ?? [])));

class Document extends Node {
  constructor() { return document.implementation.createHTMLDocument(); }
  get documentElement() { return this.firstElementChild; }
  get head() { return childOf(this.documentElement, "head"); }
  get body() { return childOf(this.documentElement, "body"); }
  set body(el) { const old = this.body; if (old) old.replaceWith(el); else this.documentElement.append(el); }
  get scrollingElement() { return this.documentElement; }
  get title() { return (this.querySelector("title")?.textContent ?? "").trim().replace(/\s+/g, " "); }
  set title(value) {
    let el = this.querySelector("title");
    if (!el) { el = makeElement("title"); (this.head ?? this.documentElement)?.append(el); }
    el.textContent = value;
  }
  get doctype() { return keep(this, "doctype", () => makeDoctype("html")); }
  get implementation() { return keep(this, "implementation", () => new DOMImplementation()); }
  get defaultView() { return this === document ? g : null; }
  get location() { return this === document ? location : null; }
  set location(url) { location.href = url; }
  get URL() { return this === document ? here.href : "about:blank"; }
  get documentURI() { return this.URL; }
  get baseURI() {
    const base = host.find(document[ID], "base[href]");
    return (base && host.parse_url(host.attr(base, "href") ?? "", here.href)?.[0]) || here.href;
  }
  get domain() { return here.hostname; }
  set domain(_) {}
  get referrer() { return this === document ? host.referrer : ""; }
  get lastModified() { return new Date().toISOString().replace("T", " ").slice(0, 19); }
  get cookie() { return this === document ? host.cookies() : ""; }
  set cookie(value) { if (this === document) host.set_cookie(String(value)); }
  get characterSet() { return this === document ? host.charset : "UTF-8"; }
  get charset() { return this.characterSet; }
  get inputEncoding() { return this.characterSet; }
  get contentType() { return "text/html"; }
  get compatMode() { return "CSS1Compat"; }
  get designMode() { return "off"; }
  set designMode(_) {}
  get dir() { return this.documentElement.dir; }
  set dir(value) { this.documentElement.dir = value; }
  get readyState() { return this === document ? readyState : "complete"; }
  get visibilityState() { return isVisible ? "visible" : "hidden"; }
  get hidden() { return !isVisible; }
  hasFocus() { return isVisible; }
  get prerendering() { return false; }
  get wasDiscarded() { return false; }
  get currentScript() { return this === document ? currentScript : null; }
  get activeElement() {
    if (this !== document) return this.body;
    if (focused && !focused.isConnected) focused = null;
    let el = focused;
    // From outside, only the component that something is in can be seen.
    for (let node = el; node; node = node.parentNode) if (node[SHADOW_HOST]) node = el = node[SHADOW_HOST];
    return el ?? this.body;
  }
  get fullscreenElement() { return null; }
  get fullscreenEnabled() { return false; }
  get pictureInPictureElement() { return null; }
  get pictureInPictureEnabled() { return false; }
  get pointerLockElement() { return null; }

  get forms() { return collect(this, "forms", "form"); }
  get images() { return collect(this, "images", "img"); }
  get links() { return collect(this, "links", "a[href],area[href]"); }
  get anchors() { return collect(this, "anchors", "a[name]"); }
  get scripts() { return collect(this, "scripts", "script"); }
  get embeds() { return collect(this, "embeds", "embed"); }
  get plugins() { return this.embeds; }
  get styleSheets() {
    const sheets = wrapAll(host.find_all(this[ID], "style,link") ?? []).map((el) => el.sheet).filter(Boolean);
    return Object.assign(sheets, { item: (index) => sheets[index] ?? null });
  }
  get adoptedStyleSheets() { return this === document ? adopted : []; }
  set adoptedStyleSheets(sheets) { if (this === document) adopt(sheets); }
  get fonts() { return fonts; }
  get timeline() { return { currentTime: host.now() }; }

  getElementById(id) {
    if (this !== document) return this.querySelector("#" + CSS.escape(id));
    return wrap(host.by_id(String(id)));
  }
  getElementsByName(name) { return liveList(NodeList.prototype, () => wrapAll(host.find_all(this[ID], `[name="${CSS.escape(name)}"]`) ?? [])); }
  createElement(name) {
    name = String(name);
    if (!/^[A-Za-z_:][^\s/>\0]*$/.test(name)) throw new DOMException(`"${name}" is not a valid name for an element`, "InvalidCharacterError");
    name = name.toLowerCase();
    const definition = definitions.size && name.includes("-") ? definitions.get(name) : null;
    if (definition) {
      try {
        return new definition.constructor();
      } catch (error) {
        reportError(error, `<${name}>`);
      }
    }
    return makeElement(name);
  }
  createElementNS(space, name) {
    name = String(name);
    if (space === HTML) return this.createElement(name);
    return makeElement(name.replace(/^.*:/, ""), space === null || space === undefined ? "none" : String(space));
  }
  createTextNode(text) { return makeNode(host.create_text(String(text)), 3, "", ""); }
  createCDATASection(text) { return this.createTextNode(text); }
  createComment(text) { return makeNode(host.create_comment(String(text)), 8, "", ""); }
  createProcessingInstruction(name, text) { return this.createComment(`?${name} ${text}`); }
  createDocumentFragment() { return makeNode(host.create("#document-fragment", ""), 11, "", ""); }
  createAttribute(name) { return makeAttr(String(name).toLowerCase(), null); }
  createAttributeNS(_, name) { return makeAttr(String(name), null); }
  createRange() { return new Range(); }
  createEvent(name) {
    const kinds = { customevent: CustomEvent, mouseevent: MouseEvent, mouseevents: MouseEvent, keyboardevent: KeyboardEvent, uievent: UIEvent, uievents: UIEvent, focusevent: FocusEvent, messageevent: MessageEvent, hashchangeevent: HashChangeEvent };
    return new (kinds[String(name).toLowerCase()] ?? Event)("");
  }
  createTreeWalker(root, whatToShow = NodeFilter.SHOW_ALL, filter = null) {
    return Object.assign(Object.create(TreeWalker.prototype), { root, whatToShow: whatToShow >>> 0, filter, currentNode: root });
  }
  createNodeIterator(root, whatToShow = NodeFilter.SHOW_ALL, filter = null) {
    return Object.assign(Object.create(NodeIterator.prototype), { root, whatToShow: whatToShow >>> 0, filter, referenceNode: root });
  }
  createExpression() { return new XPathExpression(); }
  evaluate() { return new XPathResult(); }
  importNode(node, isDeep = false) { const copy = node.cloneNode(isDeep); if (copy[KIND] === 1 || copy[KIND] === 11) g.customElements.upgrade(copy); return copy; }
  adoptNode(node) { takeOut(node); return node; }
  elementFromPoint(x, y) { return wrap(host.at_point(Number(x), Number(y))); }
  elementsFromPoint(x, y) { const all = []; for (let el = this.elementFromPoint(x, y); el; el = el.parentElement) all.push(el); return all; }
  caretRangeFromPoint() { return null; }
  caretPositionFromPoint() { return null; }
  getSelection() { return selection; }
  open() {
    if (this === document && readyState !== "loading" && !currentScript) this.body?.replaceChildren();
    return this;
  }
  close() {}
  write(...parts) {
    const content = fragmentOf(parts.join(""), true), { body } = this;
    if (this === document && currentScript?.isConnected && body?.contains(currentScript)) {
      const place = keep(currentScript, "written", () => currentScript);
      const last = content.lastChild;
      (place.isConnected ? place : currentScript).after(content);
      if (last) currentScript[KEPT].written = last;
    } else (body ?? this.documentElement).append(content);
  }
  writeln(...parts) { this.write(...parts, "\n"); }
  execCommand() { return false; }
  queryCommandSupported() { return false; }
  queryCommandEnabled() { return false; }
  queryCommandState() { return false; }
  exitFullscreen() { return Promise.resolve(); }
  exitPointerLock() {}
  hasStorageAccess() { return Promise.resolve(true); }
  requestStorageAccess() { return Promise.resolve(); }
  getAnimations() { return []; }
  startViewTransition(change) {
    const done = Promise.resolve().then(() => (typeof change === "function" ? change : change?.update)?.());
    return { updateCallbackDone: done, ready: done, finished: done, skipTransition() {}, types: new Set() };
  }
}
hide(Document.prototype, within);
hide(Document.prototype, search);
handlers(Document.prototype, [...NODE_EVENTS, "readystatechange", "visibilitychange", "DOMContentLoaded", "fullscreenchange"]);
const childOf = (el, name) => (el ? wrapAll(host.elements(el[ID])).find((child) => child[NAME] === name) ?? null : null);
class HTMLDocument extends Document {}
class XMLDocument extends Document {}
class XPathResult { iterateNext() { return null; } snapshotItem() { return null; } get snapshotLength() { return 0; } get singleNodeValue() { return null; } get stringValue() { return ""; } get numberValue() { return 0; } get booleanValue() { return false; } }
hide(XPathResult, { ANY_TYPE: 0, NUMBER_TYPE: 1, STRING_TYPE: 2, BOOLEAN_TYPE: 3, UNORDERED_NODE_ITERATOR_TYPE: 4, ORDERED_NODE_ITERATOR_TYPE: 5, UNORDERED_NODE_SNAPSHOT_TYPE: 6, ORDERED_NODE_SNAPSHOT_TYPE: 7, ANY_UNORDERED_NODE_TYPE: 8, FIRST_ORDERED_NODE_TYPE: 9 });
class XPathExpression { evaluate() { return new XPathResult(); } }
class XPathEvaluator { createExpression() { return new XPathExpression(); } evaluate() { return new XPathResult(); } }
const document = wrap(host.root());
Object.setPrototypeOf(document, HTMLDocument.prototype);
const selection = new Selection();

/** A document that is never shown. */
const otherDocument = (html) => {
  const made = wrap(host.create("#document", "")), root = makeElement("html");
  host.insert(made[ID], [root[ID]], 0);
  setHtml(root, html);
  return made;
};
class DOMParser {
  parseFromString(text, type) {
    text = String(text);
    if (type === "text/html") return otherDocument(text);
    const made = wrap(host.create("#document", "")), content = fragmentOf(text.replace(/^\s*<\?xml[^>]*\?>/, "").replace(/<!DOCTYPE[^>]*>/i, ""));
    made.append(...content.children);
    return Object.setPrototypeOf(made, XMLDocument.prototype);
  }
}
class XMLSerializer {
  serializeToString(node) { return node[KIND] === 9 ? host.html(node[ID], false) : node[KIND] === 3 ? node.data : host.html(node[ID], node[KIND] !== 11); }
}
const fonts = Object.assign(new EventTarget(), { status: "loaded", size: 0, load: async () => [], check: () => true, add() { return fonts; }, delete() { return false; }, clear() {}, has() { return false; }, forEach() {}, values: () => [][Symbol.iterator](), [Symbol.iterator]: () => [][Symbol.iterator]() });
fonts.ready = Promise.resolve(fonts);
expose({ Document, HTMLDocument, XMLDocument, DocumentType, DOMImplementation, DOMParser, XMLSerializer, XPathResult, XPathExpression, XPathEvaluator, FontFaceSet: emptyClass("FontFaceSet") });

// === Address and history ===
let here = new URL(host.url);
/** What scripts have added to the history, by the number that Ocelot knows it by. */
const entries = new Map([[0, { state: null }]]);
let entry = 0, lastEntry = 0;
const enter = (url, state, isReplacement) => {
  here = url;
  if (!isReplacement) entry = ++lastEntry;
  entries.set(entry, { state });
  host.add_entry(entry, url.href, isReplacement);
};
const hashChanged = (old, state) => {
  dispatch(g, new PopStateEvent("popstate", { state }));
  if (old.hash !== here.hash) dispatch(g, new HashChangeEvent("hashchange", { oldURL: old.href, newURL: here.href }));
};
const scrollToHash = () => {
  let name = here.hash.slice(1);
  try { name = decodeURIComponent(name); } catch { /* Then it is taken as it is. */ }
  const target = name && (document.getElementById(name) ?? document.querySelector(`a[name="${CSS.escape(name)}"]`));
  if (target) scrollToElement(target);
  else if (name === "" || name === "top") g.scrollTo(0, 0);
};
const go = (url, isReplacement = false) => {
  const next = new URL(String(url), document.baseURI);
  if (next.protocol === "javascript:") {
    later(() => { try { host.run(decodeURIComponent(next.href.slice(11)), "address"); } catch (error) { reportError(error, "javascript: address"); } });
    return;
  }
  const isInside = next.href.includes("#") && next.href.split("#")[0] === here.href.split("#")[0];
  if (!isInside) return host.open(next.href, isReplacement);
  const old = here;
  if (next.href !== here.href) {
    enter(next, null, isReplacement);
    later(() => hashChanged(old, null));
  }
  scrollToHash();
};
class Location {
  constructor() { illegal(); }
  get href() { return here.href; }
  set href(url) { go(url); }
  get origin() { return here.origin; }
  get ancestorOrigins() { return { length: 0, item: () => null, contains: () => false }; }
  assign(url) { go(url); }
  replace(url) { go(url, true); }
  reload() { host.open(here.href, true); }
  toString() { return here.href; }
}
for (const part of ["protocol", "host", "hostname", "port", "pathname", "search", "hash"]) {
  Object.defineProperty(Location.prototype, part, {
    configurable: true, enumerable: true,
    get() { return here[part]; },
    set(value) { const next = new URL(here.href); next[part] = value; if (part !== "hash" || next.href !== here.href) go(part === "hash" && !next.hash ? `${next.href}#` : next.href); },
  });
}
const location = Object.create(Location.prototype);
class History {
  constructor() { illegal(); }
  get length() { return entries.size; }
  get state() { return entries.get(entry)?.state ?? null; }
  get scrollRestoration() { return "auto"; }
  set scrollRestoration(_) {}
  pushState(state, _, url) { changeAddress(state, url, false); }
  replaceState(state, _, url) { changeAddress(state, url, true); }
  go(steps = 0) { if (steps) host.go(steps | 0); else location.reload(); }
  back() { host.go(-1); }
  forward() { host.go(1); }
}
const changeAddress = (state, url, isReplacement) => {
  const next = url === undefined || url === null ? new URL(here.href) : new URL(String(url), document.baseURI);
  if (next.origin !== here.origin || next.protocol !== here.protocol) throw new DOMException("The address belongs to another site", "SecurityError");
  enter(next, state === undefined ? null : copyValue(state), isReplacement);
};
/** The user went back or forward to something that a script had added. */
const visit = (number, url) => {
  const old = here;
  here = new URL(url);
  entry = number;
  hashChanged(old, entries.get(number)?.state ?? null);
};
expose({ Location, History, history: Object.create(History.prototype) });

// === Storage ===
const STORAGE_LIMIT = 5 << 20;
class Storage { constructor() { illegal(); } }
const storage = (isLasting, pairs) => {
  const kept = new Map();
  let size = 0;
  for (let i = 0; i < pairs.length; i += 2) { kept.set(pairs[i], pairs[i + 1]); size += pairs[i].length + pairs[i + 1].length; }
  const change = (key, value) => {
    const old = kept.get(key);
    if (value === old) return;
    const added = (value === undefined ? -key.length : value.length + (old === undefined ? key.length : 0)) - (old?.length ?? 0);
    if (added > 0 && size + added > STORAGE_LIMIT) throw new DOMException("There is no more room", "QuotaExceededError");
    size += added;
    if (value === undefined) kept.delete(key);
    else kept.set(key, value);
    host.store(isLasting, key, value);
  };
  const members = {
    getItem: (key) => kept.get(String(key)) ?? null,
    setItem: (key, value) => change(String(key), String(value)),
    removeItem: (key) => { change(String(key), undefined); },
    clear: () => { if (kept.size) host.store(isLasting, undefined, undefined); kept.clear(); size = 0; },
    key: (index) => [...kept.keys()][index] ?? null,
  };
  return new Proxy(Object.create(Storage.prototype), {
    get: (target, key) => (key === "length" ? kept.size : Object.hasOwn(members, key) ? members[key] : typeof key === "string" && kept.has(key) ? kept.get(key) : target[key]),
    set: (_, key, value) => { change(String(key), String(value)); return true; },
    has: (target, key) => kept.has(key) || key in members || key === "length" || key in target,
    deleteProperty: (_, key) => { change(String(key), undefined); return true; },
    ownKeys: () => [...kept.keys()],
    getOwnPropertyDescriptor: (_, key) => (kept.has(key) ? { value: kept.get(key), writable: true, enumerable: true, configurable: true } : undefined),
  });
};
for (const name of ["getItem", "setItem", "removeItem", "clear", "key"]) hide(Storage.prototype, { [name](...args) { return this[name](...args); } });
expose({ Storage, localStorage: storage(true, host.local), sessionStorage: storage(false, host.session) });

// === Time and chance ===
const marks = [];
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
  getEntriesByType(type) { return type === "navigation" ? [navigation] : marks.filter((made) => made.entryType === type); }
  getEntriesByName(name, type) { return marks.filter((made) => made.name === name && (!type || made.entryType === type)); }
  toJSON() { return { timeOrigin: started }; }
}
const clearEntries = (type, name) => {
  for (let i = marks.length - 1; i >= 0; i--) if (marks[i].entryType === type && (name === undefined || marks[i].name === name)) marks.splice(i, 1);
};
const started = Date.now() - host.now();
const navigation = Object.assign(makeEntry(host.url, "navigation", 0, 0), { type: "navigate", redirectCount: 0, domContentLoadedEventEnd: 0, domInteractive: 0, loadEventEnd: 0, responseStart: 1, responseEnd: 1, requestStart: 0, fetchStart: 0, transferSize: 0, activationStart: 0, nextHopProtocol: "h2" });
class PerformanceNavigationTiming extends PerformanceEntry {}
Object.setPrototypeOf(navigation, PerformanceNavigationTiming.prototype);
expose({ PerformanceNavigationTiming, PerformanceResourceTiming: emptyClass("PerformanceResourceTiming") });
const performance = Object.assign(new Performance(), {
  timing: new Proxy({}, { get: (_, key) => (key === "toJSON" ? () => ({}) : Math.round(started)) }),
  navigation: { type: 0, redirectCount: 0 },
});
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

// === Seeing and measuring ===
let frames = [], lastFrame = 0;
const boxOf = (target) => {
  const [width, height, , , left, top] = host.inner_sizes(target[ID]);
  const style = (name) => parseFloat(host.computed(target[ID], "", name)) || 0;
  const paddings = ["left", "top", "right", "bottom"].map((side) => style(`padding-${side}`));
  const isShown = host.rects(target[ID]).length > 0;
  const inner = isShown ? [Math.max(0, width - paddings[0] - paddings[2]), Math.max(0, height - paddings[1] - paddings[3])] : [0, 0];
  const outer = isShown ? host.rect(target[ID]).slice(2) : [0, 0];
  return { inner, outer: outer.length ? outer : [0, 0], x: paddings[0], y: paddings[1], left, top };
};
class ResizeObserverEntry { constructor() { illegal(); } }
const resizeObservers = new Set();
class ResizeObserver {
  constructor(callback) { hide(this, { [STATE]: { callback, targets: new Map() } }); }
  observe(target, options = {}) {
    if (!isNode(target)) throw new TypeError("This is not an element");
    this[STATE].targets.set(target, { box: options.box ?? "content-box", size: null });
    resizeObservers.add(this);
    host.want_frame();
  }
  unobserve(target) { this[STATE].targets.delete(target); }
  disconnect() { this[STATE].targets.clear(); resizeObservers.delete(this); }
}
const checkSizes = () => {
  for (const observer of resizeObservers) {
    const { callback, targets } = observer[STATE], changed = [];
    for (const [target, seen] of targets) {
      const { inner, outer, x, y } = boxOf(target), size = (seen.box === "border-box" ? outer : inner).join();
      if (size === seen.size || (seen.size === null && size === "0,0")) continue;
      seen.size = size;
      const boxSize = ([inlineSize, blockSize]) => [{ inlineSize, blockSize }];
      changed.push(Object.assign(Object.create(ResizeObserverEntry.prototype), { target, contentRect: new DOMRect(x, y, ...inner), contentBoxSize: boxSize(inner), borderBoxSize: boxSize(outer), devicePixelContentBoxSize: boxSize(inner) }));
    }
    if (!changed.length) continue;
    try { callback.call(observer, changed, observer); } catch (error) { reportError(error, "ResizeObserver"); }
  }
};
class IntersectionObserverEntry { constructor() { illegal(); } }
const viewObservers = new Set();
class IntersectionObserver {
  constructor(callback, options = {}) {
    const thresholds = [options.threshold ?? 0].flat().map(Number).sort((a, b) => a - b);
    const sides = String(options.rootMargin || "0px").trim().split(/\s+/);
    const [top, right = top, bottom = top, left = right] = sides;
    hide(this, { [STATE]: { callback, targets: new Map(), records: [], sides: [top, right, bottom, left] } });
    Object.assign(this, { root: options.root ?? null, rootMargin: [top, right, bottom, left].join(" "), scrollMargin: "0px 0px 0px 0px", thresholds });
  }
  observe(target) {
    if (!isNode(target) || target[KIND] !== 1) throw new TypeError("This is not an element");
    if (!this[STATE].targets.has(target)) this[STATE].targets.set(target, { level: null });
    viewObservers.add(this);
    host.want_frame();
  }
  unobserve(target) { this[STATE].targets.delete(target); }
  disconnect() { this[STATE].targets.clear(); viewObservers.delete(this); }
  takeRecords() { return this[STATE].records.splice(0); }
}
const checkViews = () => {
  const { innerWidth, innerHeight } = g;
  for (const observer of viewObservers) {
    const { callback, targets, sides, records } = observer[STATE], { root } = observer;
    const area = isNode(root) && root[KIND] === 1 ? root.getBoundingClientRect() : new DOMRect(0, 0, innerWidth, innerHeight);
    const margins = sides.map((side, index) => (parseFloat(side) || 0) * (side.endsWith("%") ? (index % 2 ? area.width : area.height) / 100 : 1));
    // Things that come up only a little later look better if they are ready before the user gets
    // there, because a terminal moves by many lines at once.
    const early = margins[2] < 0 ? 0 : innerHeight;
    const bounds = { top: area.top - margins[0] - early, right: area.right + margins[1], bottom: area.bottom + margins[2] + early, left: area.left - margins[3] };
    for (const [target, seen] of targets) {
      const rect = target.getBoundingClientRect(), isShown = target.isConnected && host.rects(target[ID]).length > 0;
      const left = Math.max(rect.left, bounds.left), right = Math.min(rect.right, bounds.right), top = Math.max(rect.top, bounds.top), bottom = Math.min(rect.bottom, bounds.bottom);
      const isIntersecting = isShown && left <= right && top <= bottom, area = rect.width * rect.height;
      const ratio = !isIntersecting ? 0 : area ? ((right - left) * (bottom - top)) / area : 1;
      const level = isIntersecting ? observer.thresholds.filter((limit) => ratio >= limit).length : -1;
      if (level === seen.level) continue;
      seen.level = level;
      records.push(Object.assign(Object.create(IntersectionObserverEntry.prototype), {
        target, time: host.now(), isIntersecting: isIntersecting && level > 0, isVisible: false, intersectionRatio: Math.min(1, ratio), boundingClientRect: rect,
        intersectionRect: isIntersecting ? new DOMRect(left, top, right - left, bottom - top) : new DOMRect(), rootBounds: new DOMRect(bounds.left, bounds.top, bounds.right - bounds.left, bounds.bottom - bounds.top),
      }));
    }
    const changed = observer.takeRecords();
    if (!changed.length) continue;
    try { callback.call(observer, changed, observer); } catch (error) { reportError(error, "IntersectionObserver"); }
  }
};
/** Does what browsers do before they draw the page again. */
const frame = () => {
  const now = frames;
  frames = [];
  const time = host.now();
  for (const { callback, isCancelled } of now) {
    if (isCancelled) continue;
    try { callback(time); } catch (error) { reportError(error, "animation frame"); }
    host.run_jobs();
  }
  checkSizes();
  checkViews();
};
/** Whether a drawn page can matter to scripts. */
const isWatching = () => resizeObservers.size > 0 || viewObservers.size > 0;
expose({
  ResizeObserver, ResizeObserverEntry, IntersectionObserver, IntersectionObserverEntry,
  ReportingObserver: class ReportingObserver { observe() {} disconnect() {} takeRecords() { return []; } },
  requestAnimationFrame: function requestAnimationFrame(callback) {
    if (typeof callback !== "function") throw new TypeError("This is not a function");
    frames.push({ callback, id: ++lastFrame, isCancelled: false });
    host.want_frame();
    return lastFrame;
  },
  cancelAnimationFrame: function cancelAnimationFrame(id) { const entry = frames.find((entry) => entry.id === id); if (entry) entry.isCancelled = true; },
  requestIdleCallback: function requestIdleCallback(callback) {
    return setTimer(() => { const end = host.now() + 30; callback({ didTimeout: false, timeRemaining: () => Math.max(0, end - host.now()) }); }, 1, false, []);
  },
  cancelIdleCallback: function cancelIdleCallback(id) { timers.delete(Number(id)); },
});

const scrollTo = (y) => {
  const before = g.scrollY;
  host.scroll_to(Math.max(0, Number(y) || 0));
  if (g.scrollY !== before) later(scrolled);
};
const scrolled = () => {
  for (const type of ["scroll", "scrollend"]) dispatch(document, new Event(type, { bubbles: true }));
  host.want_frame();
};
const scrollToElement = (el) => { if (host.rects(el[ID]).length) scrollTo(g.scrollY + el.getBoundingClientRect().top); };

// === The browser ===
const none = async () => { throw new DOMException("This is not allowed", "NotAllowedError"); };
class Navigator { constructor() { illegal(); } }
hide(Navigator.prototype, {
  get userAgent() { return host.user_agent; }, get appVersion() { return "5.0 (X11)"; }, get appName() { return "Netscape"; }, get appCodeName() { return "Mozilla"; },
  get product() { return "Gecko"; }, get productSub() { return "20100101"; }, get vendor() { return ""; }, get vendorSub() { return ""; }, get platform() { return "Linux x86_64"; }, get oscpu() { return "Linux x86_64"; },
  get language() { return "en-US"; }, get languages() { return LANGUAGES; }, get onLine() { return true; }, get cookieEnabled() { return true; }, get doNotTrack() { return "unspecified"; },
  get maxTouchPoints() { return 0; }, get hardwareConcurrency() { return 4; }, get webdriver() { return false; }, get pdfViewerEnabled() { return false; }, get plugins() { return NOTHING; }, get mimeTypes() { return NOTHING; },
  javaEnabled() { return false; }, vibrate() { return false; }, registerProtocolHandler() {},
  sendBeacon(url, body = null) {
    const full = host.parse_url(String(url), document.baseURI)?.[0];
    if (!full) throw new TypeError(`Invalid URL: ${url}`);
    const [bytes, type] = body === null ? [null, null] : encodeBody(body);
    startRequest("POST", full, type ? ["content-type", type] : [], bytes, "notice", "include", "default", () => {});
    return true;
  },
  clipboard: Object.assign(new EventTarget(), { writeText: none, readText: none, write: none, read: none }),
  permissions: { async query({ name } = {}) { return Object.assign(new EventTarget(), { name, state: "denied", onchange: null }); } },
  mediaDevices: Object.assign(new EventTarget(), { async enumerateDevices() { return []; }, getUserMedia: none, getSupportedConstraints() { return {}; } }),
  geolocation: { getCurrentPosition(_, failed) { if (failed) later(() => failed({ code: 1, message: "This is not allowed" })); }, watchPosition(_, failed) { this.getCurrentPosition(_, failed); return 0; }, clearWatch() {} },
  // Only the user deletes what is kept. Local pages do not keep anything.
  storage: { async estimate() { return { usage: host.database_size(), quota: host.database_limit }; }, async persisted() { return g.origin !== "null"; }, async persist() { return this.persisted(); } },
  locks: { request: async (name, options, callback) => (callback ?? options)({ name, mode: "exclusive" }), query: async () => ({ held: [], pending: [] }) },
  mediaSession: { metadata: null, playbackState: "none", setActionHandler() {}, setPositionState() {} },
});
const LANGUAGES = Object.freeze(["en-US", "en"]);
const NOTHING = Object.freeze({ length: 0, item: () => null, namedItem: () => null, refresh() {}, [Symbol.iterator]: () => [][Symbol.iterator]() });
const navigator = Object.create(Navigator.prototype);

// === Messages between parts of a page ===
class MessagePort extends EventTarget {
  constructor() { illegal(); }
  postMessage(data, options) {
    const { other } = this[STATE];
    if (other) receiveMessage(other, copyValue(data), Array.isArray(options) ? options : options?.transfer ?? []);
  }
  start() { const state = this[STATE]; state.isStarted = true; for (const event of state.waiting.splice(0)) later(() => dispatch(this, event)); }
  close() { this[STATE].other = null; }
  get onmessage() { return handlerOf(this, "message"); }
  set onmessage(run) { startHandler.call(this, run); this.start(); }
}
handlers(MessagePort.prototype, ["messageerror"]);
const startHandler = (() => { const holder = {}; handlers(holder, ["message"]); return Object.getOwnPropertyDescriptor(holder, "onmessage").set; })();
const receiveMessage = (port, data, moved) => {
  const event = new MessageEvent("message", { data, ports: moved.filter((value) => value instanceof MessagePort) });
  if (port[STATE].isStarted) later(() => dispatch(port, event));
  else port[STATE].waiting.push(event);
};
class MessageChannel {
  constructor() {
    const [port1, port2] = [0, 1].map(() => hide(Object.create(MessagePort.prototype), { [STATE]: { other: null, isStarted: false, waiting: [] } }));
    port1[STATE].other = port2;
    port2[STATE].other = port1;
    Object.assign(this, { port1, port2 });
  }
}
const channels = new Set();
class BroadcastChannel extends EventTarget {
  constructor(name) { super(); this.name = String(name); channels.add(this); }
  postMessage(data) { for (const other of channels) if (other !== this && other.name === this.name) { const copy = copyValue(data); later(() => dispatch(other, new MessageEvent("message", { data: copy, origin: here.origin }))); } }
  close() { channels.delete(this); }
}
handlers(BroadcastChannel.prototype, ["message", "messageerror"]);
class Worker extends EventTarget {
  constructor() { super(); later(() => dispatch(this, new ErrorEvent("error", { message: "There are no workers", cancelable: true }))); }
  postMessage() {}
  terminate() {}
}
handlers(Worker.prototype, ["message", "messageerror", "error"]);
class Notification extends EventTarget { static get permission() { return "denied"; } static async requestPermission() { return "denied"; } close() {} }
expose({ MessagePort, MessageChannel, BroadcastChannel, Worker, Notification, Navigator, navigator, clientInformation: navigator });

// === The window ===
class Window extends EventTarget { constructor() { illegal(); } }
handlers(Window.prototype, [...NODE_EVENTS, "message", "messageerror", "popstate", "hashchange", "unload", "beforeunload", "pagehide", "pageshow", "online", "offline", "storage", "unhandledrejection", "rejectionhandled", "languagechange", "orientationchange", "afterprint", "beforeprint", "DOMContentLoaded"]);
Object.setPrototypeOf(g, Window.prototype);
const screenSize = (index) => ({ configurable: true, enumerable: true, get: () => host.window()[index], set(value) { Object.defineProperty(this, index ? "innerHeight" : "innerWidth", { value, writable: true, configurable: true }); } });
for (const name of ["innerWidth", "outerWidth"]) Object.defineProperty(g, name, screenSize(0));
for (const name of ["innerHeight", "outerHeight"]) Object.defineProperty(g, name, screenSize(1));
for (const name of ["scrollY", "pageYOffset"]) Object.defineProperty(g, name, { configurable: true, enumerable: true, get: () => host.window()[2] });
for (const name of ["scrollX", "pageXOffset", "screenX", "screenY", "screenLeft", "screenTop"]) Object.defineProperty(g, name, { value: 0, writable: true, configurable: true, enumerable: true });
Object.defineProperty(g, "location", { configurable: false, enumerable: true, get: () => location, set: (url) => go(url) });
Object.defineProperty(g, "document", { configurable: false, enumerable: true, get: () => document });
for (const name of ["window", "self", "frames", "top", "parent"]) Object.defineProperty(g, name, { value: g, writable: name !== "window" && name !== "top", configurable: true, enumerable: true });
const sized = (members) => Object.defineProperties(new EventTarget(), Object.fromEntries(Object.entries(members).map(([name, value]) => [name, { configurable: true, enumerable: true, get: typeof value === "function" ? value : () => value }])));
const orientation = sized({ type: "landscape-primary", angle: 0 });
const screen = sized({ width: () => g.innerWidth, height: () => g.innerHeight, availWidth: () => g.innerWidth, availHeight: () => g.innerHeight, availLeft: 0, availTop: 0, colorDepth: 24, pixelDepth: 24, orientation });
const visualViewport = sized({ width: () => g.innerWidth, height: () => g.innerHeight, scale: 1, offsetLeft: 0, offsetTop: 0, pageLeft: 0, pageTop: () => g.scrollY });
const bar = Object.freeze({ visible: true });
expose({
  Window, screen, Screen: emptyClass("Screen"), visualViewport, VisualViewport: emptyClass("VisualViewport"), devicePixelRatio: 1, opener: null, frameElement: null, closed: false, name: "", status: "",
  origin: here.origin, isSecureContext: here.protocol === "https:" || here.hostname === "localhost" || here.protocol === "file:", crossOriginIsolated: false,
  locationbar: bar, menubar: bar, toolbar: bar, statusbar: bar, scrollbars: bar, personalbar: bar,
  alert: function alert(message = "") { host.say(String(message)); },
  confirm: function confirm(message = "") { return host.ask(String(message), undefined) !== undefined; },
  prompt: function prompt(message = "", suggestion = "") { return host.ask(String(message), String(suggestion ?? "")) ?? null; },
  print() {}, stop() {}, focus() {}, blur() {}, close() {}, moveTo() {}, moveBy() {}, resizeTo() {}, resizeBy() {},
  // There are no tabs, so a page that a click should open in a new one replaces this one.
  open: function open(url) { if (isTrusting && url) go(url); return null; },
  postMessage: function postMessage(data, options) {
    const copy = copyValue(data), target = typeof options === "string" ? options : options?.targetOrigin ?? "/";
    if (target !== "*" && target !== "/" && !URL.canParse(target)) throw new DOMException(`Invalid target: ${target}`, "SyntaxError");
    if (target !== "*" && target !== "/" && new URL(target).origin !== here.origin) return;
    later(() => dispatch(g, new MessageEvent("message", { data: copy, origin: here.origin, source: g })));
  },
  getSelection: function getSelection() { return selection; },
  find: () => false,
  scrollTo: function (...args) { const { top } = scrollPlace(args); if (top !== undefined) scrollTo(top); },
  scrollBy: function (...args) { const { top } = scrollPlace(args); if (top) scrollTo(g.scrollY + top); },
  HTMLAllCollection: emptyClass("HTMLAllCollection"), External: emptyClass("External"),
});
Object.defineProperty(g, "length", { value: 0, writable: true, configurable: true });
expose({ scroll: g.scrollTo });
hide(g, { [Symbol.toStringTag]: "Window" });

const console = {};
const showValue = (value) => {
  if (typeof value === "string") return value;
  if (value instanceof Error || value instanceof DOMException) return describe(value);
  if (isNode(value)) return value[KIND] === 1 ? `<${value[NAME]}>` : value.nodeName;
  try { return typeof value === "object" && value !== null ? JSON.stringify(value).slice(0, 300) : String(value); } catch { return Object.prototype.toString.call(value); }
};
for (const name of ["log", "info", "debug", "trace", "dir", "dirxml", "table", "group", "groupCollapsed", "groupEnd", "time", "timeEnd", "timeLog", "timeStamp", "count", "countReset", "clear", "profile", "profileEnd"]) console[name] = () => {};
for (const name of ["error", "warn"]) console[name] = (...args) => host.report(`console.${name}: ${args.slice(0, 6).map(showValue).join(" ")}`.slice(0, 2000));
if (host.shows_log) console.log = (...args) => host.report(`log: ${args.map(showValue).join(" ")}`);
console.assert = (isTrue, ...args) => { if (!isTrue) console.error("Assertion failed", ...args); };
expose({ console });
