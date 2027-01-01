// === The document ===
let currentScript = null, readyState = "loading", isVisible = true;
class DOMImplementation {
  createHTMLDocument(title) {
    const made = otherDocument("<!doctype html>");
    if (title !== undefined) made.title = title;
    return made;
  }
  createDocument(_, name) { const made = emptyDocument(); if (name) made.append(document.createElementNS(null, name)); return made; }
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
/** Scripts compare values with `document.all`, so that nothing that only claims to be empty gets past them. */
class HTMLAllCollection extends HTMLCollection {}
expose({ HTMLAllCollection });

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
  get baseURI() { return host.base_url(); }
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
    return activeIn(this) ?? this.body;
  }
  get fullscreenElement() { return null; }
  get fullscreenEnabled() { return false; }
  get pictureInPictureElement() { return null; }
  get pictureInPictureEnabled() { return false; }
  get pointerLockElement() { return null; }

  get all() { return keep(this, "all", () => host.deny(liveList(HTMLAllCollection.prototype, () => wrapAll(host.find_all(this[ID], "*") ?? [])))); }
  get forms() { return collect(this, "forms", "form"); }
  get images() { return collect(this, "images", "img"); }
  get links() { return collect(this, "links", "a[href],area[href]"); }
  get anchors() { return collect(this, "anchors", "a[name]"); }
  get scripts() { return collect(this, "scripts", "script"); }
  get embeds() { return collect(this, "embeds", "embed"); }
  get plugins() { return this.embeds; }
  get styleSheets() { return sheetsIn(this); }
  get adoptedStyleSheets() { return adoptedBy(this); }
  set adoptedStyleSheets(sheets) { adopt(this, sheets); }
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
    const content = fragmentOf(parts.join(""), true, true), { body } = this;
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
findTrees();
/** What addresses that scripts give are relative to. */
const baseUrl = () => document.baseURI;
const selection = new Selection();

/** A document that is never shown. */
const otherDocument = (html, hasTrees = false) => {
  const made = emptyDocument(), root = makeElement("html");
  host.insert(made[ID], [root[ID]], 0);
  setHtml(root, html, hasTrees);
  return made;
};
hide(Document, { parseHTMLUnsafe: (html) => otherDocument(String(html), true) });
class DOMParser {
  parseFromString(text, type) {
    text = String(text);
    if (type === "text/html") return otherDocument(text);
    const made = emptyDocument(), content = fragmentOf(text.replace(/^\s*<\?xml[^>]*\?>/, "").replace(/<!DOCTYPE[^>]*>/i, ""));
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
/** Lets the styles know which part of the page the address names. */
const aim = () => host.aim(here.hash.slice(1));
const scrollToHash = () => {
  aim();
  let name = here.hash.slice(1);
  try { name = decodeURIComponent(name); } catch { /* Then it is taken as it is. */ }
  const target = name && (document.getElementById(name) ?? document.querySelector(`a[name="${CSS.escape(name)}"]`));
  if (target) showElement(target);
  else if (name === "" || name === "top") g.scrollTo(0, 0);
};
const go = (url, isReplacement = false) => {
  const next = new URL(String(url), document.baseURI);
  if (next.protocol === "javascript:") {
    later(() => { try { host.run(decodeURIComponent(next.href.slice(11)), "address"); } catch (error) { reportError(error, "javascript: address"); } });
    return;
  }
  const isInside = next.href.includes("#") && next.href.split("#")[0] === here.href.split("#")[0];
  if (!isInside) return host.open(next.href, isReplacement, "own", "");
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
  get ancestorOrigins() { const sites = [...(host.around ?? [])]; return hide(sites, { item: (index) => sites[index] ?? null, contains: (site) => sites.includes(site) }); }
  assign(url) { go(url); }
  replace(url) { go(url, true); }
  reload() { host.open(here.href, true, "own", ""); }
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
if (NEED_STREAMS.test(location.hostname)) expose({ MediaSource });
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
  host.change_address(here.href);
  entry = number;
  aim();
  hashChanged(old, entries.get(number)?.state ?? null);
};
expose({ Location, History, history: Object.create(History.prototype) });

// === Storage ===
const STORAGE_LIMIT = 5 << 20;
class Storage { constructor() { illegal(); } }
/** How many changes this page has told Ocelot of. */
let changes = 0;
const storage = (isLasting, pairs) => {
  const kept = new Map();
  let size = 0;
  const put = (key, value) => {
    const old = kept.get(key);
    size += (value === undefined ? 0 : key.length + value.length) - (old === undefined ? 0 : key.length + old.length);
    if (value === undefined) kept.delete(key);
    else kept.set(key, value);
  };
  for (let i = 0; i < pairs.length; i += 2) put(pairs[i], pairs[i + 1]);
  /** The numbers of the last changes of this page for each key, and of the last one for all of them. */
  const own = new Map();
  let ownClear = 0;
  const tell = (key, value) => { host.store(isLasting, key, value); return ++changes; };
  const change = (key, value) => {
    const old = kept.get(key), before = size;
    if (value === old) return;
    put(key, value);
    if (size > before && size > STORAGE_LIMIT) { put(key, old); throw new DOMException("There is no more room", "QuotaExceededError"); }
    own.set(key, tell(key, value));
  };
  /** Another page has changed something. Ocelot had heard of the first `after` changes of this one by then. */
  const hear = (key, value, after, url) => {
    for (const [name, number] of own) if (number <= after) own.delete(name);
    // What this page has done since then is newer.
    if (ownClear > after || own.has(key)) return;
    const old = kept.get(key), names = key === null ? [...kept.keys()].filter((name) => !own.has(name)) : [key];
    if (key === null ? !names.length : value === old) return;
    for (const name of names) put(name, value);
    dispatch(g, new StorageEvent("storage", { key, oldValue: old ?? null, newValue: value ?? null, url, storageArea: area }));
  };
  const members = {
    getItem: (key) => kept.get(String(key)) ?? null,
    setItem: (key, value) => change(String(key), String(value)),
    removeItem: (key) => { change(String(key), undefined); },
    clear: () => { if (kept.size) ownClear = tell(); kept.clear(); size = 0; },
    key: (index) => [...kept.keys()][index] ?? null,
  };
  const area = new Proxy(Object.create(Storage.prototype), {
    get: (target, key) => (key === "length" ? kept.size : Object.hasOwn(members, key) ? members[key] : typeof key === "string" && kept.has(key) ? kept.get(key) : target[key]),
    set: (_, key, value) => { change(String(key), String(value)); return true; },
    has: (target, key) => kept.has(key) || key in members || key === "length" || key in target,
    deleteProperty: (_, key) => { change(String(key), undefined); return true; },
    ownKeys: () => [...kept.keys()],
    getOwnPropertyDescriptor: (_, key) => (kept.has(key) ? { value: kept.get(key), writable: true, enumerable: true, configurable: true } : undefined),
  });
  return { area, hear };
};
const lasting = storage(true, host.local), ofTab = storage(false, host.session);
const stored = (isLasting, key, value, after, url) => (isLasting ? lasting : ofTab).hear(key ?? null, value ?? undefined, after, url);
for (const name of ["getItem", "setItem", "removeItem", "clear", "key"]) hide(Storage.prototype, { [name](...args) { return this[name](...args); } });
expose({ Storage, localStorage: lasting.area, sessionStorage: ofTab.area });

// === How the page was loaded ===
class PerformanceNavigationTiming extends PerformanceEntry {}
loaded.push(Object.assign(Object.create(PerformanceNavigationTiming.prototype), makeEntry(host.url, "navigation", 0, 0), { type: "navigate", redirectCount: 0, domContentLoadedEventEnd: 0, domInteractive: 0, loadEventEnd: 0, responseStart: 1, responseEnd: 1, requestStart: 0, fetchStart: 0, transferSize: 0, activationStart: 0, nextHopProtocol: "h2" }));
/** The older way to ask for the same. */
class PerformanceNavigation {
  constructor() { illegal(); }
  get type() { return 0; }
  get redirectCount() { return 0; }
  toJSON() { return { type: this.type, redirectCount: this.redirectCount }; }
}
for (const kind of [PerformanceNavigation, PerformanceNavigation.prototype]) hide(kind, { TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 });
class PerformanceTiming {
  constructor() { illegal(); }
  toJSON() { return Object.fromEntries(LOADING_STEPS.map((step) => [step, this[step]])); }
}
const LOADING_STEPS = "navigationStart unloadEventStart unloadEventEnd redirectStart redirectEnd fetchStart domainLookupStart domainLookupEnd connectStart connectEnd secureConnectionStart requestStart responseStart responseEnd domLoading domInteractive domContentLoadedEventStart domContentLoadedEventEnd domComplete loadEventStart loadEventEnd".split(" ");
for (const step of LOADING_STEPS) {
  const never = /^(unload|redirect)/.test(step);
  Object.defineProperty(PerformanceTiming.prototype, step, { configurable: true, enumerable: true, get: () => (never ? 0 : Math.round(started)) });
}
Object.assign(performance, { timing: Object.create(PerformanceTiming.prototype), navigation: Object.create(PerformanceNavigation.prototype) });
Object.defineProperty(g, "event", {
  configurable: true, enumerable: true,
  get: () => currentEvent,
  set(value) { Object.defineProperty(g, "event", { value, writable: true, configurable: true, enumerable: true }); },
});
expose({ PerformanceNavigationTiming, PerformanceNavigation, PerformanceTiming, PerformanceResourceTiming: emptyClass("PerformanceResourceTiming") });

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
const ResizeObserverEntry = tellingClass("ResizeObserverEntry", ["target", "contentRect", "contentBoxSize", "borderBoxSize", "devicePixelContentBoxSize"]);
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
      changed.push(makeTelling(ResizeObserverEntry, { target, contentRect: new DOMRect(x, y, ...inner), contentBoxSize: boxSize(inner), borderBoxSize: boxSize(outer), devicePixelContentBoxSize: boxSize(inner) }));
    }
    if (!changed.length) continue;
    try { callback.call(observer, changed, observer); } catch (error) { reportError(error, "ResizeObserver"); }
  }
};
const IntersectionObserverEntry = tellingClass("IntersectionObserverEntry", ["time", "rootBounds", "boundingClientRect", "intersectionRect", "isIntersecting", "isVisible", "intersectionRatio", "target"]);
const viewObservers = new Set();
class IntersectionObserver {
  constructor(callback, options = {}) {
    const thresholds = [options.threshold ?? 0].flat().map(Number).sort((a, b) => a - b);
    const [sides, scrollSides] = [options.rootMargin, options.scrollMargin].map((margin) => {
      const [top, right = top, bottom = top, left = right] = String(margin || "0px").trim().split(/\s+/);
      return [top, right, bottom, left];
    });
    hide(this, { [STATE]: { callback, targets: new Map(), records: [], sides, scrollSides } });
    Object.assign(this, { root: options.root ?? null, rootMargin: sides.join(" "), scrollMargin: scrollSides.join(" "), thresholds });
  }
  observe(target) {
    if (!isNode(target) || target[KIND] !== 1) throw new TypeError("This is not an element");
    if (!this[STATE].targets.has(target)) this[STATE].targets.set(target, { level: null, isReached: false, place: null });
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
    const { callback, targets, sides, scrollSides, records } = observer[STATE], { root } = observer;
    const isArea = isNode(root) && root[KIND] === 1;
    const area = isArea ? root.getBoundingClientRect() : new DOMRect(0, 0, innerWidth, innerHeight);
    const sizeOf = (side, index) => (parseFloat(side) || 0) * (side.endsWith("%") ? (index % 2 ? area.width : area.height) / 100 : 1);
    // The second kind of margin is only for areas that scroll, and not for the window.
    const margins = sides.map((side, index) => sizeOf(side, index) + (isArea ? sizeOf(scrollSides[index], index) : 0));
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
      // The end of a list that has only got a little longer is still close. The list has to learn when
      // the user really gets there, or it would not load any more.
      const isReached = isIntersecting && top <= bounds.bottom - early && bottom >= bounds.top + early;
      const isMoved = isReached && !seen.isReached && target.offsetTop !== seen.place;
      seen.isReached = isReached;
      if (level === seen.level && !isMoved) continue;
      Object.assign(seen, { level, place: isIntersecting ? target.offsetTop : null });
      records.push(makeTelling(IntersectionObserverEntry, {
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
  lookAgain();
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
  if (g.scrollY !== before) later(() => tellScrolled([], true));
};
/** Scrolls an element. The whole page scrolls with its outermost one. */
const scrollBox = (el, { left, top }) => {
  if (el === document.scrollingElement) { if (top !== undefined) scrollTo(top); return; }
  const id = el[ID], [oldLeft, oldTop] = host.box_scroll(id);
  const place = (value, old) => (value === undefined ? old : Number(value) || 0);
  if (host.scroll_box(id, place(left, oldLeft), place(top, oldTop))) later(() => tellScrolled([el], false));
};
/** Tells the page which of its elements have scrolled, and whether the page itself has. */
const tellScrolled = (elements, hasPage) => {
  for (const type of ["scroll", "scrollend"]) {
    for (const el of elements) dispatch(el, new Event(type));
    if (hasPage) dispatch(document, new Event(type, { bubbles: true }));
  }
  host.want_frame();
};
/** The same after the user has scrolled. */
const scrolled = (ids, hasPage) => tellScrolled(ids.map(wrap), hasPage);
/** Until when the last animations and transitions of elements would really go on, and which timers wait for that. */
const endings = new WeakMap();
/** Tells the page about its animations and transitions. Those that end are over as soon as they start. */
const animated = (motions) => {
  for (const [id, type, name, elapsedTime, pseudoElement] of motions) {
    const el = wrap(id), isTransition = type.startsWith("transition");
    const init = { bubbles: true, elapsedTime, pseudoElement };
    const event = isTransition ? new TransitionEvent(type, { ...init, propertyName: name }) : new AnimationEvent(type, { ...init, animationName: name });
    if (!endings.has(el)) endings.set(el, new Map());
    const all = endings.get(el), key = `${isTransition} ${name} ${pseudoElement}`, now = host.now();
    const last = all.get(key) ?? { start: 0, time: 0, timer: null, rounds: 0 };
    // What starts now takes the place of what has not ended yet.
    if (timers.delete(last.timer)) last.time = last.start;
    if (!type.endsWith("end")) { dispatch(el, event); continue; }
    // Some scripts start the same thing again whenever it ends, and would keep the page busy without a break.
    const rounds = last.time > now ? last.rounds + 1 : 0, start = rounds > 3 ? last.time : now;
    const timer = start > now ? setTimer(() => dispatch(el, event), start - now, false, []) : null;
    all.set(key, { start, time: start + Math.max(elapsedTime * 1000, 1000), timer, rounds });
    if (!timer) dispatch(el, event);
  }
};
let nextLook = 0;
/**
 * Brings the styles up to date, as other browsers do for each frame. Without that, what a script adds and
 * changes a moment later would never have looked different, so there would be no transition.
 */
const lookAgain = () => {
  const start = host.now();
  if (!hearsTransitions || start < nextLook) return;
  host.lay_out();
  const end = host.now();
  nextLook = end + Math.max(3 * (end - start), 10);
};
/** Scrolls everything around an element that can, so that the element is at a place on screen. */
const showElement = (el, place = "start") => {
  const distance = (top, height) => {
    const rect = el.getBoundingClientRect(), above = rect.top - top, below = rect.bottom - top - height;
    if (place === "end") return below;
    if (place === "center") return (above + below) / 2;
    if (place !== "nearest") return above;
    return above >= 0 && below <= 0 ? 0 : Math.abs(above) < Math.abs(below) ? above : below;
  };
  if (!host.rects(el[ID]).length) return;
  for (let id = host.scroller(el[ID]); id; id = host.scroller(id)) {
    const box = wrap(id), top = box.getBoundingClientRect().top + box.clientTop;
    scrollBox(box, { top: box.scrollTop + distance(top, box.clientHeight) });
  }
  if (!host.stays_in_window(el[ID])) scrollTo(g.scrollY + distance(0, g.innerHeight));
};

// === What only pages ask the browser ===
const none = async () => { throw new DOMException("This is not allowed", "NotAllowedError"); };
/** Lists that are always empty. Scripts go through what these have themselves. */
class PluginArray { constructor() { illegal(); } }
class MimeTypeArray { constructor() { illegal(); } }
for (const { prototype } of [PluginArray, MimeTypeArray]) hide(prototype, { get length() { return 0; }, item: () => null, namedItem: () => null, refresh() {}, [Symbol.iterator]: () => [][Symbol.iterator]() });
const plugins = Object.create(PluginArray.prototype), mimeTypes = Object.create(MimeTypeArray.prototype);
/** Pages cannot leave anything behind that works on without them, as in the private windows of other browsers. */
class ServiceWorkerContainer extends EventTarget {
  constructor() { illegal(); }
  get controller() { return null; }
  get ready() { return neverReady; }
  async register() { throw new DOMException("Service workers are not allowed here", "SecurityError"); }
  async getRegistration() {}
  async getRegistrations() { return []; }
  startMessages() {}
}
handlers(ServiceWorkerContainer.prototype, ["controllerchange", "message", "messageerror"]);
const neverReady = new Promise(() => {}), serviceWorker = Object.create(ServiceWorkerContainer.prototype);
class Navigator { constructor() { illegal(); } }
hide(Navigator.prototype, browser);
hide(Navigator.prototype, {
  get productSub() { return "20100101"; }, get vendor() { return ""; }, get vendorSub() { return ""; }, get oscpu() { return "Linux x86_64"; }, get cookieEnabled() { return true; }, get doNotTrack() { return "unspecified"; },
  get maxTouchPoints() { return 0; }, get webdriver() { return false; }, get pdfViewerEnabled() { return false; }, get plugins() { return plugins; }, get mimeTypes() { return mimeTypes; }, get serviceWorker() { return serviceWorker; },
  javaEnabled() { return false; }, vibrate() { return false; }, registerProtocolHandler() {},
  sendBeacon(url, body = null) {
    const full = host.parse_url(String(url), baseUrl())?.[0];
    if (!full) throw new TypeError(`Invalid URL: ${url}`);
    const [bytes, type] = body === null ? [null, null] : encodeBody(body);
    startRequest("POST", full, type ? ["content-type", type] : [], bytes, "notice", "include", "default", () => {});
    return true;
  },
  clipboard: Object.assign(new EventTarget(), { writeText: none, readText: none, write: none, read: none }),
  mediaDevices: Object.assign(new EventTarget(), { async enumerateDevices() { return []; }, getUserMedia: none, getSupportedConstraints() { return {}; } }),
  geolocation: { getCurrentPosition(_, failed) { if (failed) later(() => failed({ code: 1, message: "This is not allowed" })); }, watchPosition(_, failed) { this.getCurrentPosition(_, failed); return 0; }, clearWatch() {} },
  get mediaSession() { return mediaSession; },
});
const navigator = Object.create(Navigator.prototype);
/** What a page tells about what it plays. Nobody asks for that here. */
class MediaMetadata {
  constructor({ title = "", artist = "", album = "", artwork = [] } = {}) {
    Object.assign(this, { title: String(title), artist: String(artist), album: String(album), artwork: [...artwork].map((picture) => ({ sizes: "", type: "", ...picture })) });
  }
}
class MediaSession { constructor() { illegal(); } setActionHandler() {} setPositionState() {} }
const mediaSession = Object.assign(Object.create(MediaSession.prototype), { metadata: null, playbackState: "none" });
class Notification extends EventTarget { static get permission() { return "denied"; } static async requestPermission() { return "denied"; } close() {} }
expose({ MediaMetadata, MediaSession, MimeTypeArray, Notification, PluginArray, ServiceWorkerContainer, Navigator, navigator, clientInformation: navigator });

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
  origin: host.is_nobody ? "null" : here.origin, isSecureContext: here.protocol === "https:" || here.hostname === "localhost" || here.protocol === "file:", crossOriginIsolated: false,
  locationbar: bar, menubar: bar, toolbar: bar, statusbar: bar, scrollbars: bar, personalbar: bar,
  alert: function alert(message = "") { host.say(String(message)); },
  confirm: function confirm(message = "") { return host.ask(String(message), undefined) !== undefined; },
  prompt: function prompt(message = "", suggestion = "") { return host.ask(String(message), String(suggestion ?? "")) ?? null; },
  print() {}, stop() {}, focus() {}, blur() {}, close() { if (!host.around) host.shut("own", ""); }, moveTo() {}, moveBy() {}, resizeTo() {}, resizeBy() {},
  open: function open(url, name, features) { return openWindow(url, name, features); },
  postMessage: function postMessage(data, options, transfer) {
    const target = typeof options === "string" ? options : options?.targetOrigin ?? "/";
    const moved = movedOf(typeof options === "string" ? transfer : options), copy = copyMessage(data, moved);
    if (target !== "*" && target !== "/" && !URL.canParse(target)) throw new DOMException(`Invalid target: ${target}`, "SyntaxError");
    if (target !== "*" && target !== "/" && new URL(target).origin !== g.origin) return;
    later(() => dispatch(g, new MessageEvent("message", { data: copy, ports: portsIn(moved), origin: g.origin, source: g })));
  },
  getSelection: function getSelection() { return selection; },
  find: () => false,
  scrollTo: function (...args) { const { top } = scrollPlace(args); if (top !== undefined) scrollTo(top); },
  scrollBy: function (...args) { const { top } = scrollPlace(args); if (top) scrollTo(g.scrollY + top); },
  External: emptyClass("External"),
});
expose({ scroll: g.scrollTo });
hide(g, { [Symbol.toStringTag]: "Window" });
