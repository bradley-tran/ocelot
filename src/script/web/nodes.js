// === Nodes ===
//
// A node is a small object that knows the number of the real one. Asking for the same node twice
// has to give the same object, since scripts put their own data on them.
const SPACE = Symbol("space"), SHADOW = Symbol("shadow"), LIST = Symbol("list");
const HTML = "http://www.w3.org/1999/xhtml", SVG = "http://www.w3.org/2000/svg";
const nodes = new Map();
/** Counts changes to which nodes there are and where. */
let version = 0;

const wrap = (id) => {
  if (!id) return null;
  return nodes.get(id) ?? makeNode(id, host.kind(id), host.name(id), host.space(id));
};
const makeNode = (id, kind, name, space) => {
  const proto = kind === 1 ? elementClass(name, space).prototype
    : { 3: Text, 8: Comment, 9: Document, 11: DocumentFragment }[kind]?.prototype;
  if (!proto) return null;
  let node = Object.create(proto);
  node[ID] = id;
  node[KIND] = kind;
  node[NAME] = name;
  node[SPACE] = space;
  if (name === "form" && space === HTML) node = new Proxy(node, namedControls);
  nodes.set(id, node);
  return node;
};
const wrapAll = (ids) => ids.map(wrap);

// === Lists of nodes ===
const listMembers = {
  item(index) { return this[LIST]()[index >>> 0] ?? null; },
  get length() { return this[LIST]().length; },
  [Symbol.iterator]() { return this[LIST]()[Symbol.iterator](); },
};
class NodeList { constructor() { illegal(); } }
hide(NodeList.prototype, {
  forEach(callback, self) { this[LIST]().forEach((node, index) => callback.call(self, node, index, this)); },
  keys() { return this[LIST]().keys(); }, values() { return this[LIST]().values(); }, entries() { return this[LIST]().entries(); },
});
class RadioNodeList extends NodeList {
  get value() { return this[LIST]().find((el) => el.checked)?.value ?? ""; }
  set value(value) { const el = this[LIST]().find((el) => el.value === String(value)); if (el) el.checked = true; }
}
class HTMLCollection { constructor() { illegal(); } }
hide(HTMLCollection.prototype, {
  namedItem(name) { return this[LIST]().find((el) => el.id === name || el.getAttribute("name") === name) ?? null; },
});
for (const kind of [NodeList, HTMLCollection]) {
  for (const key of Reflect.ownKeys(listMembers)) Object.defineProperty(kind.prototype, key, { ...Object.getOwnPropertyDescriptor(listMembers, key), enumerable: false });
}
class HTMLFormControlsCollection extends HTMLCollection {
  namedItem(name) {
    const found = this[LIST]().filter((el) => el.id === name || el.getAttribute("name") === name);
    return found.length > 1 ? fixedList(RadioNodeList.prototype, found) : found[0] ?? null;
  }
}
class HTMLOptionsCollection extends HTMLCollection {
  add(option, before) { this[KEPT].add(option, before); }
  remove(index) { this[KEPT].remove(index); }
  get selectedIndex() { return this[KEPT].selectedIndex; }
  set selectedIndex(index) { this[KEPT].selectedIndex = index; }
  get length() { return this[LIST]().length; }
  set length(length) { this[KEPT].length = length; }
}
const indexOf = (key) => (typeof key === "string" && /^(0|[1-9]\d*)$/.test(key) ? Number(key) : -1);
const namedIn = (list, key) => (typeof key === "string" ? (list.namedItem ?? list.getNamedItem)?.call(list, key) : null);
const liveMembers = {
  get(target, key) {
    const index = indexOf(key);
    if (index >= 0) return target[LIST]()[index];
    return key in target ? Reflect.get(target, key, target) : namedIn(target, key) ?? undefined;
  },
  set(target, key, value) { return Reflect.set(target, key, value, target); },
  has(target, key) {
    const index = indexOf(key);
    return index >= 0 ? index < target[LIST]().length : key in target || !!namedIn(target, key);
  },
  ownKeys(target) { return [...target[LIST]().keys()].map(String).concat(Reflect.ownKeys(target)); },
  getOwnPropertyDescriptor(target, key) {
    const value = target[LIST]()[indexOf(key)];
    return value ? { value, enumerable: true, configurable: true, writable: false } : Reflect.getOwnPropertyDescriptor(target, key);
  },
};
/** A list that always shows what is there now. */
const liveList = (proto, find) => {
  let list = [], seen = -1;
  const target = Object.create(proto);
  hide(target, { [LIST]() { if (seen !== version) { list = find(); seen = version; } return list; } });
  return new Proxy(target, liveMembers);
};
const fixedList = (proto, list) => {
  const made = Object.create(proto);
  hide(made, { [LIST]: () => list });
  list.forEach((node, index) => { made[index] = node; });
  return made;
};
/** Gives the same live list each time. */
const keep = (node, name, make) => {
  if (!node[KEPT]) hide(node, { [KEPT]: {} });
  return (node[KEPT][name] ??= make());
};
const NO_NODES = fixedList(NodeList.prototype, []);
expose({ NodeList, RadioNodeList, HTMLCollection, HTMLFormControlsCollection, HTMLOptionsCollection });

// === Watching for changes ===
const watchers = new Set();
class MutationRecord { constructor() { illegal(); } }
class MutationObserver {
  constructor(callback) {
    if (typeof callback !== "function") throw new TypeError("A MutationObserver needs a function");
    hide(this, { [STATE]: { callback, targets: [], records: [], isQueued: false } });
  }
  observe(target, options = {}) {
    const wants = { ...options };
    if (wants.attributes === undefined && (wants.attributeOldValue !== undefined || wants.attributeFilter)) wants.attributes = true;
    if (wants.characterData === undefined && wants.characterDataOldValue !== undefined) wants.characterData = true;
    if (!wants.childList && !wants.attributes && !wants.characterData) throw new TypeError("There is nothing to observe");
    const state = this[STATE];
    state.targets = state.targets.filter((entry) => entry.target !== target);
    state.targets.push({ target, wants });
    watchers.add(this);
  }
  disconnect() { Object.assign(this[STATE], { targets: [], records: [] }); watchers.delete(this); }
  takeRecords() { return this[STATE].records.splice(0); }
}
expose({ MutationObserver, WebKitMutationObserver: MutationObserver, MutationRecord });

const record = (type, target, detail) => {
  for (const watcher of watchers) {
    const state = watcher[STATE];
    const wants = state.targets.find(({ target: root, wants }) =>
      wants[type] && (root === target || (wants.subtree && host.contains(root[ID], target[ID]))) &&
      (type !== "attributes" || !wants.attributeFilter || wants.attributeFilter.includes(detail.attributeName)))?.wants;
    if (!wants) continue;
    const showsOld = type === "attributes" ? wants.attributeOldValue : wants.characterDataOldValue;
    state.records.push(Object.assign(Object.create(MutationRecord.prototype), {
      type, target, addedNodes: NO_NODES, removedNodes: NO_NODES, previousSibling: null, nextSibling: null, attributeName: null, attributeNamespace: null,
      ...detail, oldValue: showsOld ? detail.oldValue ?? null : null,
    }));
    if (state.isQueued) continue;
    state.isQueued = true;
    queueMicrotask(() => {
      state.isQueued = false;
      const records = watcher.takeRecords();
      if (!records.length) return;
      try {
        state.callback.call(watcher, records, watcher);
      } catch (error) {
        reportError(error, "MutationObserver");
      }
    });
  }
};

// === Custom elements ===
const definitions = new Map(), constructors = new Map(), awaited = new Map(), upgrading = [];
const DEFINITION = Symbol("definition"), IS_CONNECTED = Symbol("connected");
const react = (el, name, ...args) => {
  if (typeof el[name] !== "function") return;
  try {
    el[name](...args);
  } catch (error) {
    reportError(error, `<${el[NAME]}> ${name}`);
  }
};
/** Whether an element is a component that works as a field of a form. */
const isField = (el) => !!el[DEFINITION]?.isField;
/** The fields that are part of the page. */
const fields = new Set();
/** What a field knows about its place: the form that it belongs to, and whether it can be used. */
const PLACE = Symbol("place");
/** Tells a field what has changed about its place. */
const settleField = (el) => {
  const form = wrap(host.form(el[ID])), isDisabled = host.is_disabled(el[ID]);
  if (!el[PLACE]) hide(el, { [PLACE]: { form: null, isDisabled: false } });
  const old = { ...el[PLACE] };
  Object.assign(el[PLACE], { form, isDisabled });
  if (form !== old.form) react(el, "formAssociatedCallback", form);
  if (isDisabled !== old.isDisabled) react(el, "formDisabledCallback", isDisabled);
};
/** Gives an element what a script has said about it. If it is already on the page, it also has to `connect`. */
const upgrade = (el) => {
  const definition = definitions.get(el[NAME]);
  if (!definition || el[DEFINITION]) return;
  hide(el, { [DEFINITION]: definition });
  upgrading.push(el);
  try {
    new definition.constructor();
  } catch (error) {
    reportError(error, `<${el[NAME]}> constructor`);
  }
  if (upgrading.at(-1) === el) upgrading.pop();
  host.set_defined(el[ID], definition.isField);
  if (definition.isField) version++;
  for (const name of definition.observed) {
    const value = el.getAttribute(name);
    if (value !== null) react(el, "attributeChangedCallback", name, null, value, null);
  }
};
const connect = (el) => {
  const isNew = !el[DEFINITION];
  upgrade(el);
  if (!el[DEFINITION]) return;
  const isShown = host.is_shown(el[ID]);
  if (isField(el)) {
    if (isShown) fields.add(el);
    if (!isNew) settleField(el);
  }
  if (!el[IS_CONNECTED] && isShown) {
    el[IS_CONNECTED] = true;
    react(el, "connectedCallback");
  }
  if (isNew && isField(el)) settleField(el);
};
class CustomElementRegistry {
  define(name, constructor) {
    if (typeof constructor !== "function") throw new TypeError("This is not a constructor");
    if (!/^[a-z][^A-Z\s/>]*-/.test(name)) throw new DOMException(`"${name}" is not a valid name for an element`, "SyntaxError");
    if (definitions.has(name)) throw new DOMException(`"${name}" is already defined`, "NotSupportedError");
    const list = (key) => new Set([...(constructor[key] ?? [])].map(String));
    const definition = { name, constructor, observed: list("observedAttributes"), refused: list("disabledFeatures"), isField: !!constructor.formAssociated };
    definitions.set(name, definition);
    constructors.set(constructor, definition);
    for (const el of wrapAll(host.named(name))) connect(el);
    awaited.get(name)?.resolve(constructor);
    awaited.delete(name);
  }
  get(name) { return definitions.get(name)?.constructor; }
  getName(constructor) { return constructors.get(constructor)?.name ?? null; }
  whenDefined(name) {
    if (definitions.has(name)) return Promise.resolve(this.get(name));
    if (!awaited.has(name)) awaited.set(name, Promise.withResolvers());
    return awaited.get(name).promise;
  }
  upgrade(root) {
    for (const id of host.special(root[ID])) {
      if (!definitions.has(host.name(id))) continue;
      const el = wrap(id), isNew = !el[DEFINITION];
      upgrade(el);
      if (isNew && isField(el)) settleField(el);
    }
  }
}
expose({ CustomElementRegistry, customElements: new CustomElementRegistry() });

// === Changing the page ===
/** Scripts and components start to work once they are part of the page. */
const arrived = (node) => {
  if (node[KIND] !== 1) return;
  for (const id of host.special(node[ID])) {
    const el = wrap(id);
    if (el[NAME].includes("-")) connect(el);
    else if (el[NAME] === "script") runScript(el);
    else loadPart(el);
  }
};
const left = (node) => {
  if (node[KIND] !== 1 || !definitions.size) return;
  for (const id of host.special(node[ID])) {
    const el = nodes.get(id);
    if (el?.[IS_CONNECTED]) {
      el[IS_CONNECTED] = false;
      react(el, "disconnectedCallback");
    }
    if (fields.delete(el)) settleField(el);
  }
};
const takeOut = (node) => {
  const parent = node.parentNode;
  if (!parent) return;
  const isShown = host.is_shown(node[ID]);
  const detail = watchers.size ? { removedNodes: fixedList(NodeList.prototype, [node]), previousSibling: node.previousSibling, nextSibling: node.nextSibling } : null;
  host.remove(node[ID]);
  version++;
  if (detail) record("childList", parent, detail);
  if (parent[SHADOW]) lookAtSlots(parent[SHADOW]);
  if (isShown) left(node);
};
const put = (parent, added, before) => {
  for (const node of added) {
    if (host.surrounds(node[ID], parent[ID])) throw new DOMException("A node cannot be put inside itself", "HierarchyRequestError");
  }
  while (before && added.includes(before)) before = before.nextSibling;
  if (!added.length) return;
  for (const node of added) {
    // A node that only moves within the page still leaves its old place first.
    if (node.parentNode && (watchers.size || definitions.size)) takeOut(node);
  }
  host.insert(parent[ID], added.map((node) => node[ID]), before ? before[ID] : 0);
  version++;
  if (watchers.size) {
    record("childList", parent, { addedNodes: fixedList(NodeList.prototype, added), previousSibling: added[0].previousSibling, nextSibling: added.at(-1).nextSibling });
  }
  slotsMayChange(parent);
  if (host.is_shown(parent[ID])) for (const node of added) arrived(node);
};
/** The nodes that arguments stand for. The content of fragments takes their place. */
const nodesOf = (args) => {
  const found = [];
  for (const arg of args) {
    if (!isNode(arg)) found.push(document.createTextNode(String(arg)));
    else if (arg[KIND] === 11 && !arg[SHADOW_HOST]) found.push(...wrapAll(host.children(arg[ID])));
    else found.push(arg);
  }
  return found;
};
const needNode = (value) => {
  if (!isNode(value)) throw new TypeError("This is not a node");
  return value;
};
/** Replaces everything inside a node, with a function that does the actual work. */
const refill = (node, fill) => {
  const old = watchers.size || definitions.size ? wrapAll(host.children(node[ID])) : [];
  const isShown = host.is_shown(node[ID]);
  fill();
  version++;
  if (isShown) for (const child of old) left(child);
  if (watchers.size) {
    record("childList", node, { addedNodes: fixedList(NodeList.prototype, wrapAll(host.children(node[ID]))), removedNodes: fixedList(NodeList.prototype, old) });
  }
  slotsMayChange(node);
};
const setHtml = (node, html, hasTrees = false) => {
  refill(node, () => host.set_html(node[ID], String(html), hasTrees));
  if (hasTrees) findTrees();
  const within = node[NAME] === "template" ? host.contents(node[ID]) : node[ID];
  const isShown = host.is_shown(node[ID]);
  if (/\sid\s*=/i.test(html)) for (const id of host.find_all(within, "[id]")) nameGlobally(host.attr(id, "id"));
  for (const id of host.special(within)) {
    const el = wrap(id);
    if (el === node) continue;
    // Scripts that arrive this way never run.
    if (el[NAME] === "script") el[HAS_RUN] = true;
    else if (el[NAME].includes("-")) { if (isShown) connect(el); }
    else if (isShown) loadPart(el);
  }
};
const fragmentOf = (html, mayRun = false, hasTrees = false) => {
  const template = makeElement("template");
  setHtml(template, html, hasTrees);
  const content = wrap(host.contents(template[ID]));
  if (mayRun) for (const el of content.querySelectorAll("script")) el[HAS_RUN] = false;
  return content;
};

let hasOtherDocuments = false;
/** A document that nobody sees. */
const emptyDocument = () => { hasOtherDocuments = true; return wrap(host.create("#document", "")); };

class Node extends EventTarget {
  constructor() { super(); illegal(); }
  get nodeType() { return this[KIND]; }
  /** Libraries that clean up HTML use this one for all kinds of nodes. */
  get nodeName() { return { 3: "#text", 8: "#comment", 9: "#document", 11: "#document-fragment" }[this[KIND]] ?? this.tagName ?? this.name; }
  get nodeValue() { return null; }
  set nodeValue(_) {}
  get parentNode() { return this[SHADOW_HOST] ? null : wrap(host.parent(this[ID])); }
  get parentElement() { const parent = this.parentNode; return parent?.[KIND] === 1 ? parent : null; }
  get firstChild() { return wrap(host.first(this[ID])); }
  get lastChild() { return wrap(host.last(this[ID])); }
  get nextSibling() { return this[SHADOW_HOST] ? null : wrap(host.next(this[ID])); }
  get previousSibling() { return this[SHADOW_HOST] ? null : wrap(host.previous(this[ID])); }
  get childNodes() { return keep(this, "childNodes", () => liveList(NodeList.prototype, () => wrapAll(host.children(this[ID])))); }
  hasChildNodes() { return host.first(this[ID]) !== 0; }
  get isConnected() { return host.is_shown(this[ID]) || host.kind(host.top(this[ID])) === 9; }
  get ownerDocument() {
    if (this[KIND] === 9) return null;
    if (!hasOtherDocuments || host.is_shown(this[ID])) return document;
    const top = wrap(host.top(this[ID]));
    return top[KIND] === 9 ? top : document;
  }
  get baseURI() { return document.baseURI; }
  get textContent() { return this[KIND] === 9 ? null : host.text(this[ID]); }
  set textContent(value) { refill(this, () => host.set_text(this[ID], value === null || value === undefined ? "" : String(value))); }
  appendChild(node) { put(this, nodesOf([needNode(node)]), null); return node; }
  insertBefore(node, before) {
    if (before && before.parentNode !== this) throw new DOMException("The place to insert at is not inside this node", "NotFoundError");
    put(this, nodesOf([needNode(node)]), before ?? null);
    return node;
  }
  removeChild(node) {
    if (needNode(node).parentNode !== this) throw new DOMException("The node to remove is not inside this node", "NotFoundError");
    takeOut(node);
    return node;
  }
  replaceChild(node, old) {
    if (needNode(old).parentNode !== this) throw new DOMException("The node to replace is not inside this node", "NotFoundError");
    if (node === old) return old;
    const before = old.nextSibling;
    takeOut(old);
    put(this, nodesOf([needNode(node)]), before === node ? node.nextSibling : before);
    return old;
  }
  cloneNode(isDeep = false) {
    const copy = wrap(host.copy(this[ID], !!isDeep));
    for (const id of isDeep || this[NAME] === "script" ? host.special(copy[ID]) : []) {
      if (host.name(id) === "script") wrap(id)[HAS_RUN] = false;
    }
    if (hasTrees) findTrees();
    if (this[DEFINITION]) upgrade(copy);
    if (isField(copy)) settleField(copy);
    return copy;
  }
  contains(other) { return isNode(other) && host.contains(this[ID], other[ID]); }
  getRootNode(options) {
    let node = this, next;
    while ((next = node.parentNode ?? (options?.composed ? node[SHADOW_HOST] : null))) node = next;
    return node;
  }
  isSameNode(other) { return this === other; }
  isEqualNode(other) {
    if (!isNode(other) || this[KIND] !== other[KIND]) return false;
    return this[KIND] === 3 || this[KIND] === 8 ? this.data === other.data : host.html(this[ID], true) === host.html(other[ID], true);
  }
  normalize() {
    let last = null;
    for (const node of wrapAll(host.children(this[ID]))) {
      if (node[KIND] !== 3) { last = null; node.normalize(); }
      else if (!node.data) takeOut(node);
      else if (last) { last.data += node.data; takeOut(node); }
      else last = node;
    }
  }
  compareDocumentPosition(other) {
    if (this === other) return 0;
    if (OWN.contains.call(this, other)) return 20;
    if (other.contains(this)) return 10;
    const path = (node) => { const all = []; for (; node; node = node.parentNode) all.unshift(node); return all; };
    const a = path(this), b = path(other);
    if (a[0] !== b[0]) return 35;
    let i = 0;
    while (a[i] === b[i]) i++;
    const siblings = host.children(a[i - 1][ID]);
    return siblings.indexOf(a[i][ID]) < siblings.indexOf(b[i][ID]) ? 4 : 2;
  }
  lookupNamespaceURI(prefix) { return prefix ? null : HTML; }
  lookupPrefix() { return null; }
  isDefaultNamespace(space) { return space === HTML; }
}
const NODE_KINDS = { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, PROCESSING_INSTRUCTION_NODE: 7, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11, DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16 };
hide(Node, NODE_KINDS);
hide(Node.prototype, NODE_KINDS);

/** Members that several kinds of nodes share. */
const beside = {
  get nextElementSibling() { let node = this.nextSibling; while (node && node[KIND] !== 1) node = node.nextSibling; return node; },
  get previousElementSibling() { let node = this.previousSibling; while (node && node[KIND] !== 1) node = node.previousSibling; return node; },
  before(...args) { const parent = this.parentNode; if (parent) put(parent, nodesOf(args), this); },
  after(...args) {
    const parent = this.parentNode;
    if (!parent) return;
    const added = nodesOf(args);
    let next = this.nextSibling;
    while (added.includes(next)) next = next.nextSibling;
    put(parent, added, next);
  },
  replaceWith(...args) {
    const parent = this.parentNode;
    if (!parent) return;
    const added = nodesOf(args);
    let next = this.nextSibling;
    while (added.includes(next)) next = next.nextSibling;
    if (!added.includes(this)) takeOut(this);
    put(parent, added, next);
  },
  remove() { takeOut(this); },
};
const badSelector = (selector) => new DOMException(`"${selector}" is not a valid selector`, "SyntaxError");
const within = {
  get children() { return keep(this, "children", () => liveList(HTMLCollection.prototype, () => wrapAll(host.elements(this[ID])))); },
  get childElementCount() { return host.elements(this[ID]).length; },
  get firstElementChild() { return wrap(host.elements(this[ID])[0]); },
  get lastElementChild() { return wrap(host.elements(this[ID]).at(-1)); },
  append(...args) { put(this, nodesOf(args), null); },
  prepend(...args) { put(this, nodesOf(args), this.firstChild); },
  replaceChildren(...args) {
    const added = nodesOf(args);
    for (const node of wrapAll(host.children(this[ID]))) takeOut(node);
    put(this, added, null);
  },
  moveBefore(node, before) { OWN.insertBefore.call(this, node, before); },
  querySelector(selector) {
    const found = host.find(this[ID], String(selector));
    if (found === undefined || found === null) throw badSelector(selector);
    return wrap(found);
  },
  querySelectorAll(selector) {
    const found = host.find_all(this[ID], String(selector));
    if (!found) throw badSelector(selector);
    return fixedList(NodeList.prototype, wrapAll(found));
  },
};
const search = {
  getElementsByTagName(name) {
    name = String(name);
    return liveList(HTMLCollection.prototype, () => wrapAll(host.find_all(this[ID], name === "*" ? "*" : CSS.escape(name)) ?? []));
  },
  getElementsByTagNameNS(_, name) { return OWN.getElementsByTagName.call(this, name); },
  getElementsByClassName(names) {
    const selector = String(names).trim().split(/\s+/).filter(Boolean).map((name) => "." + CSS.escape(name)).join("");
    return liveList(HTMLCollection.prototype, () => (selector ? wrapAll(host.find_all(this[ID], selector) ?? []) : []));
  },
};

class CharacterData extends Node {
  get data() { return host.text(this[ID]); }
  set data(value) {
    const oldValue = watchers.size ? this.data : null;
    host.set_text(this[ID], value === null ? "" : String(value));
    if (watchers.size) record("characterData", this, { oldValue });
  }
  get nodeValue() { return this.data; }
  set nodeValue(value) { this.data = value ?? ""; }
  get textContent() { return this.data; }
  set textContent(value) { this.data = value ?? ""; }
  get length() { return this.data.length; }
  appendData(text) { this.data += text; }
  insertData(at, text) { this.replaceData(at, 0, text); }
  deleteData(at, count) { this.replaceData(at, count, ""); }
  replaceData(at, count, text) {
    const { data } = this;
    if (at > data.length) throw new DOMException("There is no text at this place", "IndexSizeError");
    this.data = data.slice(0, at) + text + data.slice(at + count);
  }
  substringData(at, count) { return this.data.substr(at, count); }
}
hide(CharacterData.prototype, beside);
class Text extends CharacterData {
  constructor(data = "") { return document.createTextNode(String(data)); }
  get wholeText() { return this.data; }
  get assignedSlot() { return this.parentNode?.shadowRoot ? slotOf(this) : null; }
  splitText(at) {
    const rest = document.createTextNode(this.data.slice(at));
    this.data = this.data.slice(0, at);
    if (this.parentNode) OWN.after.call(this, rest);
    return rest;
  }
}
class CDATASection extends Text {}
class Comment extends CharacterData {
  constructor(data = "") { return document.createComment(String(data)); }
}
class ProcessingInstruction extends CharacterData {}
class DocumentFragment extends Node {
  constructor() { return document.createDocumentFragment(); }
  getElementById(id) { return OWN.querySelector.call(this, "#" + CSS.escape(id)); }
}
hide(DocumentFragment.prototype, within);
/** What a component shows in place of its content. */
class ShadowRoot extends DocumentFragment {
  constructor() { illegal(); }
  get host() { return this[SHADOW_HOST]; }
  get mode() { return this[STATE].mode; }
  get delegatesFocus() { return this[STATE].delegatesFocus; }
  get clonable() { return this[STATE].clonable; }
  get serializable() { return this[STATE].serializable; }
  get slotAssignment() { return "named"; }
  get innerHTML() { return host.html(this[ID], false); }
  set innerHTML(html) { setHtml(this, html ?? ""); }
  setHTMLUnsafe(html) { setHtml(this, html, true); }
  getHTML() { return this.innerHTML; }
  get activeElement() { return activeIn(this); }
  get styleSheets() { return sheetsIn(this); }
  get adoptedStyleSheets() { return adoptedBy(this); }
  set adoptedStyleSheets(sheets) { adopt(this, sheets); }
  elementFromPoint(x, y) { return document.elementFromPoint(x, y); }
  elementsFromPoint(x, y) { return document.elementsFromPoint(x, y); }
  getSelection() { return document.getSelection(); }
}
expose({ Node, CharacterData, Text, CDATASection, Comment, ProcessingInstruction, DocumentFragment, ShadowRoot });

// === Shadow trees ===
const treeOf = (el, id, state) => {
  const root = Object.create(ShadowRoot.prototype);
  Object.assign(root, { [ID]: id, [KIND]: 11, [NAME]: "", [SPACE]: "" });
  hide(root, { [SHADOW_HOST]: el, [STATE]: state });
  nodes.set(id, root);
  hide(el, { [SHADOW]: root });
  lookAtSlots(root);
  return root;
};
/** Shows scripts the shadow trees that are written in the HTML. */
const findTrees = () => {
  for (const id of host.new_trees()) {
    const has = (name) => (host.attr(id, name) ?? null) !== null;
    treeOf(wrap(host.parent(id)), id, {
      mode: host.attr(id, "shadowrootmode"), isWritten: true, delegatesFocus: has("shadowrootdelegatesfocus"),
      clonable: has("shadowrootclonable"), serializable: has("shadowrootserializable"),
    });
  }
};

// === Slots ===
const slotsIn = (root) => wrapAll(host.slots(root[ID]));
const nodesFor = (slot) => wrapAll(host.content(slot[ID]));
/** The same without the slots of components around this one, which stand for what is in them. */
const allNodesFor = (slot) => {
  if (!host.tree(slot[ID])) return [];
  const own = nodesFor(slot);
  const all = own.length ? own : wrapAll(host.children(slot[ID])).filter(({ [KIND]: kind }) => kind === 1 || kind === 3);
  return all.flatMap((node) => (node[NAME] === "slot" && host.tree(node[ID]) ? allNodesFor(node) : [node]));
};
const SLOTTED = Symbol("slotted");
let hasTrees = false;
const changedTrees = new Set();
/** Tells the slots of a shadow tree soon if there is something else in them. */
const lookAtSlots = (root) => {
  hasTrees = true;
  if (!changedTrees.size) queueMicrotask(tellSlots);
  changedTrees.add(root);
};
const tellSlots = () => {
  const roots = [...changedTrees];
  changedTrees.clear();
  for (const slot of roots.flatMap(slotsIn)) {
    const old = slot[SLOTTED] ?? [], all = nodesFor(slot);
    if (all.length === old.length && all.every((node, index) => node === old[index])) continue;
    hide(slot, { [SLOTTED]: all });
    dispatch(slot, new Event("slotchange", { bubbles: true }));
  }
};
const slotsMayChange = (node) => {
  if (!hasTrees) return;
  if (node[SHADOW]) lookAtSlots(node[SHADOW]);
  const tree = nodes.get(host.tree(node[ID]));
  if (tree) lookAtSlots(tree);
};

/** Counts changes to attributes. */
let attrVersion = 0;
const ATTR_PREFIX = /^(xlink|xml|xmlns):/;
class Attr extends Node {
  get nodeType() { return 2; }
  get name() { return this[STATE].name; }
  get localName() { return this.name.replace(ATTR_PREFIX, ""); }
  get prefix() { return ATTR_PREFIX.exec(this.name)?.[1] ?? null; }
  get namespaceURI() { return null; }
  get specified() { return true; }
  get ownerElement() { return this[STATE].owner; }
  get value() { const { owner, name, value } = this[STATE]; return owner ? host.attr(owner[ID], name) ?? "" : value; }
  set value(value) { const state = this[STATE]; if (state.owner) setAttr(state.owner, state.name, value); else state.value = String(value); }
  get nodeValue() { return this.value; }
  set nodeValue(value) { this.value = value; }
  get textContent() { return this.value; }
  set textContent(value) { this.value = value; }
}
const makeAttr = (name, owner) => hide(Object.create(Attr.prototype), { [STATE]: { name, owner, value: "" } });
/** The objects that scripts have for the attributes of an element. */
const attrsOf = (el) => keep(el, "attribute objects", () => []);
/** The object for an attribute that is there. It stays the same until the attribute is removed. */
const attrOf = (el, name) => {
  const made = attrsOf(el), known = made.find((attr) => attr[STATE].name === name);
  if (known) return known;
  const attr = makeAttr(name, wrap(el[ID]));
  made.push(attr);
  return attr;
};
/** Lets the object for an attribute that is gone keep its last value. */
const freeAttr = (el, name, value) => {
  const made = el[KEPT]?.["attribute objects"], at = made ? made.findIndex((attr) => attr[STATE].name === name) : -1;
  if (at >= 0) Object.assign(made.splice(at, 1)[0][STATE], { owner: null, value });
};
/** The attributes of an element. This always shows what is there now. */
class NamedNodeMap {
  constructor() { illegal(); }
  get length() { return this[LIST]().length; }
  item(index) { return this[LIST]()[index >>> 0] ?? null; }
  getNamedItem(name) { return OWN.getAttributeNode.call(this[STATE], name); }
  setNamedItem(attr) { return OWN.setAttributeNode.call(this[STATE], attr); }
  removeNamedItem(name) {
    const attr = this.getNamedItem(name);
    if (!attr) throw new DOMException(`There is no attribute "${name}"`, "NotFoundError");
    return OWN.removeAttributeNode.call(this[STATE], attr);
  }
  getNamedItemNS(_, name) { return this.getNamedItem(name); }
  setNamedItemNS(attr) { return this.setNamedItem(attr); }
  removeNamedItemNS(_, name) { return this.removeNamedItem(name); }
}
hide(NamedNodeMap.prototype, { [Symbol.iterator]: Array.prototype.values });
const attributesOf = (el) => {
  let list = [], seen = -1;
  const map = hide(Object.create(NamedNodeMap.prototype), {
    [STATE]: el,
    [LIST]() {
      if (seen !== attrVersion) { list = host.attrs(el[ID]).map((name) => attrOf(el, name)); seen = attrVersion; }
      return list;
    },
  });
  return new Proxy(map, liveMembers);
};
class DOMTokenList {
  constructor() { illegal(); }
  get value() { const { el, name } = this[STATE]; return el.getAttribute(name) ?? ""; }
  set value(value) { const { el, name } = this[STATE]; el.setAttribute(name, value); }
  [LIST]() { return [...new Set(this.value.split(/\s+/).filter(Boolean))]; }
  get length() { return this[LIST]().length; }
  item(index) { return this[LIST]()[index] ?? null; }
  contains(name) { return this[LIST]().includes(String(name)); }
  add(...names) { changeTokens(this, (list) => names.reduce((all, name) => (all.includes(name) ? all : [...all, name]), list), names); }
  remove(...names) { changeTokens(this, (list) => list.filter((name) => !names.includes(name)), names); }
  toggle(name, force) {
    const isOn = force === undefined ? !this.contains(name) : !!force;
    if (isOn) this.add(name);
    else this.remove(name);
    return isOn;
  }
  replace(old, name) {
    if (!this.contains(old)) return false;
    changeTokens(this, (list) => [...new Set(list.map((other) => (other === old ? name : other)))], [old, name]);
    return true;
  }
  supports(name) { return ["stylesheet", "preload", "modulepreload", "icon"].includes(String(name).toLowerCase()); }
  toString() { return this.value; }
  forEach(callback, self) { this[LIST]().forEach((name, index) => callback.call(self, name, index, this)); }
  keys() { return this[LIST]().keys(); }
  values() { return this[LIST]().values(); }
  entries() { return this[LIST]().entries(); }
  [Symbol.iterator]() { return this.values(); }
}
const changeTokens = (tokens, change, names) => {
  for (const name of names) {
    if (name === "") throw new DOMException("A token cannot be empty", "SyntaxError");
    if (/\s/.test(name)) throw new DOMException("A token cannot contain spaces", "InvalidCharacterError");
  }
  const old = tokens[LIST](), list = change(old);
  if (list.length !== old.length || list.some((name, index) => name !== old[index])) tokens.value = list.join(" ");
};
const tokenList = (el, name) => keep(el, "tokens:" + name, () => {
  const list = hide(Object.create(DOMTokenList.prototype), { [STATE]: { el, name } });
  return new Proxy(list, {
    get(target, key) { const index = indexOf(key); return index >= 0 ? target[LIST]()[index] : Reflect.get(target, key, target); },
    set(target, key, value) { return Reflect.set(target, key, value, target); },
  });
});
expose({ Attr, NamedNodeMap, DOMTokenList });

const setAttr = (el, name, value) => {
  value = String(value);
  const isObserved = el[DEFINITION]?.observed.has(name);
  const oldValue = isObserved || watchers.size ? host.attr(el[ID], name) ?? null : null;
  host.set_attr(el[ID], name, value);
  attrVersion++;
  if (watchers.size) record("attributes", el, { attributeName: name, oldValue });
  if (isObserved) react(el, "attributeChangedCallback", name, oldValue, value, null);
  if (name === "id" || name === "name" || name === "class") version++;
  if (name === "id") nameGlobally(value);
  if (NOTICED.has(name)) attrChanged(el, name, value);
  if (hasTrees && (name === "slot" || name === "name")) slotsMayChange(name === "slot" ? el.parentNode ?? el : el);
};
const removeAttr = (el, name) => {
  const oldValue = host.attr(el[ID], name) ?? null;
  attrVersion++;
  if (oldValue === null) return;
  host.remove_attr(el[ID], name);
  freeAttr(el, name, oldValue);
  if (watchers.size) record("attributes", el, { attributeName: name, oldValue });
  if (el[DEFINITION]?.observed.has(name)) react(el, "attributeChangedCallback", name, oldValue, null, null);
  if (name === "id" || name === "name" || name === "class") version++;
  if (NOTICED.has(name)) attrChanged(el, name, null);
  if (hasTrees && (name === "slot" || name === "name")) slotsMayChange(name === "slot" ? el.parentNode ?? el : el);
};
/** Names of attributes only depend on case outside of HTML. */
const attrName = (el, name) => (el[SPACE] === HTML ? String(name).toLowerCase() : String(name));

const rectOf = ([x = 0, y = 0, width = 0, height = 0]) => new DOMRect(x, y, width, height);
const scrollPlace = (args) => (typeof args[0] === "object" && args[0] ? args[0] : { left: args[0], top: args[1] });

class Element extends Node {
  get tagName() { return this[SPACE] === HTML ? this[NAME].toUpperCase() : this[NAME]; }
  get localName() { return this[NAME]; }
  get namespaceURI() { return this[SPACE]; }
  get prefix() { return null; }

  get id() { return host.attr(this[ID], "id") ?? ""; }
  set id(value) { setAttr(this, "id", value); }
  get className() { return host.attr(this[ID], "class") ?? ""; }
  set className(value) { setAttr(this, "class", value); }
  get classList() { return tokenList(this, "class"); }
  set classList(value) { setAttr(this, "class", value); }
  get part() { return tokenList(this, "part"); }
  get slot() { return host.attr(this[ID], "slot") ?? ""; }
  set slot(value) { setAttr(this, "slot", value); }
  getAttribute(name) { return host.attr(this[ID], attrName(this, name)) ?? null; }
  setAttribute(name, value) {
    if (!/^[^\s"'<>/=\0]+$/.test(name)) throw new DOMException(`"${name}" is not a valid name for an attribute`, "InvalidCharacterError");
    setAttr(this, attrName(this, name), value);
  }
  removeAttribute(name) { removeAttr(this, attrName(this, name)); }
  hasAttribute(name) { return (host.attr(this[ID], attrName(this, name)) ?? null) !== null; }
  toggleAttribute(name, force) {
    const has = OWN.hasAttribute.call(this, name), wants = force === undefined ? !has : !!force;
    if (wants && !has) OWN.setAttribute.call(this, name, "");
    else if (!wants && has) OWN.removeAttribute.call(this, name);
    return wants;
  }
  getAttributeNames() { return host.attrs(this[ID]); }
  hasAttributes() { return host.attrs(this[ID]).length > 0; }
  getAttributeNS(space, name) { return space ? host.attr(this[ID], String(name)) ?? null : OWN.getAttribute.call(this, name); }
  setAttributeNS(space, name, value) {
    name = String(name);
    if (space === "http://www.w3.org/1999/xlink" && !name.includes(":")) name = "xlink:" + name;
    setAttr(this, name, value);
  }
  removeAttributeNS(_, name) { removeAttr(this, String(name)); }
  hasAttributeNS(_, name) { return (host.attr(this[ID], String(name)) ?? null) !== null; }
  getAttributeNode(name) { return OWN.hasAttribute.call(this, name) ? attrOf(this, attrName(this, name)) : null; }
  getAttributeNodeNS(_, name) { return OWN.getAttributeNode.call(this, name); }
  setAttributeNode(attr) {
    if (!(attr instanceof Attr)) throw new TypeError("This is not an attribute");
    const { name, owner, value } = attr[STATE];
    if (owner && owner[ID] === this[ID]) return attr;
    if (owner) throw new DOMException("The attribute belongs to another element", "InUseAttributeError");
    const oldValue = host.attr(this[ID], name) ?? null, old = oldValue === null ? null : attrOf(this, name);
    if (old) freeAttr(this, name, oldValue);
    attrsOf(this).push(attr);
    attr[STATE].owner = wrap(this[ID]);
    setAttr(this, name, value);
    return old;
  }
  setAttributeNodeNS(attr) { return OWN.setAttributeNode.call(this, attr); }
  removeAttributeNode(attr) {
    if (!(attr instanceof Attr)) throw new TypeError("This is not an attribute");
    if (attr[STATE].owner?.[ID] !== this[ID]) throw new DOMException("The attribute belongs to another element", "NotFoundError");
    removeAttr(this, attr[STATE].name);
    return attr;
  }
  get attributes() { return keep(this, "attributes", () => attributesOf(this)); }

  get innerHTML() { return host.html(this[ID], false); }
  set innerHTML(html) { setHtml(this, html ?? ""); }
  get outerHTML() { return host.html(this[ID], true); }
  set outerHTML(html) { OWN.replaceWith.call(this, fragmentOf(html)); }
  getHTML() { return this.innerHTML; }
  setHTMLUnsafe(html) { setHtml(this, html, true); }
  insertAdjacentElement(where, el) {
    const place = String(where).toLowerCase();
    if (place === "beforebegin") OWN.before.call(this, el);
    else if (place === "afterbegin") OWN.prepend.call(this, el);
    else if (place === "beforeend") OWN.append.call(this, el);
    else if (place === "afterend") OWN.after.call(this, el);
    else throw new DOMException(`"${where}" is not a place`, "SyntaxError");
    return el;
  }
  insertAdjacentText(where, text) { OWN.insertAdjacentElement.call(this, where, document.createTextNode(String(text))); }
  insertAdjacentHTML(where, html) { OWN.insertAdjacentElement.call(this, where, fragmentOf(html)); }
  matches(selector) {
    const answer = host.matches(this[ID], String(selector));
    if (answer === undefined || answer === null) throw badSelector(selector);
    return answer;
  }
  webkitMatchesSelector(selector) { return OWN.matches.call(this, selector); }
  closest(selector) {
    const found = host.closest(this[ID], String(selector));
    if (found === undefined || found === null) throw badSelector(selector);
    return wrap(found);
  }
  attachShadow(options = {}) {
    const mode = options.mode ?? "open", old = this[SHADOW];
    if (this[DEFINITION]?.refused.has("shadow")) throw new DOMException("This element does not want a shadow tree", "NotSupportedError");
    if (old) {
      // One that was only written in the HTML makes room once.
      if (!old[STATE].isWritten || old.mode !== mode) throw new DOMException("This element already has a shadow tree", "NotSupportedError");
      old[STATE].isWritten = false;
      setHtml(old, "");
      return old;
    }
    const id = host.create_shadow(this[ID]), state = { mode, isWritten: false };
    for (const name of ["delegatesFocus", "clonable", "serializable"]) state[name] = !!options[name];
    // Copies are found by what they say, like the ones in the HTML.
    if (state.clonable) for (const name in state) if (state[name]) host.set_attr(id, `shadowroot${name.toLowerCase()}`, name === "mode" ? mode : "");
    return treeOf(this, id, state);
  }
  get shadowRoot() { return this[SHADOW]?.mode === "open" ? this[SHADOW] : null; }
  get assignedSlot() { return this.parentNode?.shadowRoot ? slotOf(this) : null; }

  getBoundingClientRect() { return rectOf(host.rect(this[ID])); }
  getClientRects() {
    const numbers = host.rects(this[ID]), rects = [];
    for (let i = 0; i < numbers.length; i += 4) rects.push(rectOf(numbers.slice(i, i + 4)));
    return Object.assign(rects, { item: (index) => rects[index] ?? null });
  }
  get clientWidth() { return Math.round(host.inner_sizes(this[ID])[0]); }
  get clientHeight() { return Math.round(host.inner_sizes(this[ID])[1]); }
  get scrollWidth() { return Math.round(host.inner_sizes(this[ID])[2]); }
  get scrollHeight() { return Math.round(host.inner_sizes(this[ID])[3]); }
  get clientLeft() { return host.inner_sizes(this[ID])[4]; }
  get clientTop() { return host.inner_sizes(this[ID])[5]; }
  get scrollTop() { return this === document.scrollingElement ? g.scrollY : host.box_scroll(this[ID])[1]; }
  set scrollTop(value) { scrollBox(this, { top: value }); }
  get scrollLeft() { return host.box_scroll(this[ID])[0]; }
  set scrollLeft(value) { scrollBox(this, { left: value }); }
  scrollTo(...args) { scrollBox(this, scrollPlace(args)); }
  scroll(...args) { scrollBox(this, scrollPlace(args)); }
  scrollBy(...args) {
    const { left, top } = scrollPlace(args);
    scrollBox(this, { left: this.scrollLeft + (Number(left) || 0), top: this.scrollTop + (Number(top) || 0) });
  }
  scrollIntoView(place = {}) { showElement(this, place === false ? "end" : place?.block); }
  checkVisibility() { return this.isConnected && host.rects(this[ID]).length > 0; }
  setPointerCapture() {}
  releasePointerCapture() {}
  hasPointerCapture() { return false; }
  requestFullscreen() { return Promise.reject(new TypeError("Fullscreen is not available")); }
  requestPointerLock() {}
  animate() { return new Animation(); }
  getAnimations() { return []; }
  computedStyleMap() { return new Map(); }
}
hide(Element.prototype, beside);
hide(Element.prototype, within);
hide(Element.prototype, search);
const ARIA = ["role", "ariaAtomic", "ariaBusy", "ariaChecked", "ariaCurrent", "ariaDescription", "ariaDisabled", "ariaExpanded", "ariaHasPopup", "ariaHidden", "ariaInvalid", "ariaLabel", "ariaLevel", "ariaLive", "ariaModal", "ariaMultiSelectable", "ariaOrientation", "ariaPlaceholder", "ariaPosInSet", "ariaPressed", "ariaReadOnly", "ariaRequired", "ariaRoleDescription", "ariaSelected", "ariaSetSize", "ariaSort", "ariaValueMax", "ariaValueMin", "ariaValueNow", "ariaValueText"];
for (const name of ARIA) {
  const attribute = name === "role" ? name : "aria-" + name.slice(4).toLowerCase();
  Object.defineProperty(Element.prototype, name, {
    configurable: true, enumerable: true,
    get() { return OWN.getAttribute.call(this, attribute); },
    set(value) { if (value === null || value === undefined) OWN.removeAttribute.call(this, attribute); else OWN.setAttribute.call(this, attribute, value); },
  });
}
expose({ Element });

class DOMRectReadOnly {
  constructor(x = 0, y = 0, width = 0, height = 0) { Object.assign(this, { x, y, width, height }); }
  get left() { return Math.min(this.x, this.x + this.width); }
  get top() { return Math.min(this.y, this.y + this.height); }
  get right() { return Math.max(this.x, this.x + this.width); }
  get bottom() { return Math.max(this.y, this.y + this.height); }
  toJSON() { const { x, y, width, height, top, right, bottom, left } = this; return { x, y, width, height, top, right, bottom, left }; }
  static fromRect({ x, y, width, height } = {}) { return new this(x, y, width, height); }
}
class DOMRect extends DOMRectReadOnly {}
expose({ DOMRectReadOnly, DOMRect, WebKitCSSMatrix: DOMMatrix });

// === Walking through the page ===
const NodeFilter = { SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_ATTRIBUTE: 2, SHOW_TEXT: 4, SHOW_CDATA_SECTION: 8, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256, SHOW_DOCUMENT_FRAGMENT: 1024, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 };
const verdictOf = (walker, node) => {
  if (!((walker.whatToShow >>> (node[KIND] - 1)) & 1)) return 3;
  const { filter } = walker;
  return !filter ? 1 : typeof filter === "function" ? filter(node) : filter.acceptNode(node);
};
const following = (root, node, skipsInside) => {
  if (!skipsInside && node.firstChild) return node.firstChild;
  for (; node && node !== root; node = node.parentNode) if (node.nextSibling) return node.nextSibling;
  return null;
};
class TreeWalker {
  constructor() { illegal(); }
  nextNode() {
    let node = this.currentNode, verdict = 1;
    while ((node = following(this.root, node, verdict === 2))) {
      verdict = verdictOf(this, node);
      if (verdict === 1) return (this.currentNode = node);
    }
    return null;
  }
  previousNode() {
    let node = this.currentNode;
    while (node !== this.root) {
      let previous = node.previousSibling;
      if (previous) {
        let verdict = verdictOf(this, previous);
        while (verdict !== 2 && previous.lastChild) { previous = previous.lastChild; verdict = verdictOf(this, previous); }
        node = previous;
        if (verdict === 1) return (this.currentNode = node);
      } else {
        node = node.parentNode;
        if (!node) return null;
        if (verdictOf(this, node) === 1) return (this.currentNode = node);
      }
    }
    return null;
  }
  parentNode() {
    for (let node = this.currentNode; node && node !== this.root; ) {
      node = node.parentNode;
      if (node && verdictOf(this, node) === 1) return (this.currentNode = node);
    }
    return null;
  }
}
const stepTo = (walker, start, next) => {
  for (let node = start; node; ) {
    const verdict = verdictOf(walker, node);
    if (verdict === 1) return (walker.currentNode = node);
    const inside = verdict === 3 ? (next === "nextSibling" ? node.firstChild : node.lastChild) : null;
    if (inside) { node = inside; continue; }
    while (node && !node[next]) {
      node = node.parentNode;
      if (!node || node === walker.root || node === walker.currentNode) return null;
    }
    node = node?.[next];
  }
  return null;
};
hide(TreeWalker.prototype, {
  firstChild() { return stepTo(this, this.currentNode.firstChild, "nextSibling"); },
  lastChild() { return stepTo(this, this.currentNode.lastChild, "previousSibling"); },
  nextSibling() { return this.currentNode === this.root ? null : stepTo(this, this.currentNode.nextSibling, "nextSibling"); },
  previousSibling() { return this.currentNode === this.root ? null : stepTo(this, this.currentNode.previousSibling, "previousSibling"); },
});
class NodeIterator {
  constructor() { illegal(); }
  nextNode() {
    let node = this[STATE] ? following(this.root, this.referenceNode, false) : this.root;
    for (; node; node = following(this.root, node, false)) {
      this[STATE] = true;
      this.referenceNode = node;
      if (verdictOf(this, node) === 1) return node;
    }
    return null;
  }
  previousNode() {
    const walker = Object.assign(Object.create(TreeWalker.prototype), { ...this, currentNode: this.referenceNode });
    const node = walker.previousNode();
    if (node) this.referenceNode = node;
    return node;
  }
  detach() {}
}
expose({ NodeFilter, TreeWalker, NodeIterator });

// === Parts of the text ===
const lengthOf = (node) => (node[KIND] === 3 || node[KIND] === 8 ? node.data.length : host.children(node[ID]).length);
const indexIn = (node) => host.children(node.parentNode[ID]).indexOf(node[ID]);
class AbstractRange {
  get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
}
class Range extends AbstractRange {
  constructor() { super(); Object.assign(this, { startContainer: document, startOffset: 0, endContainer: document, endOffset: 0 }); }
  get commonAncestorContainer() {
    let node = this.startContainer;
    while (node && !node.contains(this.endContainer)) node = node.parentNode;
    return node ?? document;
  }
  setStart(node, offset) {
    Object.assign(this, { startContainer: node, startOffset: offset });
    if (node.getRootNode() !== this.endContainer.getRootNode() || this.comparePlaces(node, offset, this.endContainer, this.endOffset) > 0) this.collapse(true);
  }
  setEnd(node, offset) {
    Object.assign(this, { endContainer: node, endOffset: offset });
    if (node.getRootNode() !== this.startContainer.getRootNode() || this.comparePlaces(this.startContainer, this.startOffset, node, offset) > 0) this.collapse(false);
  }
  setStartBefore(node) { this.setStart(node.parentNode, indexIn(node)); }
  setStartAfter(node) { this.setStart(node.parentNode, indexIn(node) + 1); }
  setEndBefore(node) { this.setEnd(node.parentNode, indexIn(node)); }
  setEndAfter(node) { this.setEnd(node.parentNode, indexIn(node) + 1); }
  selectNode(node) { this.setStartBefore(node); this.setEndAfter(node); }
  selectNodeContents(node) { Object.assign(this, { startContainer: node, startOffset: 0, endContainer: node, endOffset: lengthOf(node) }); }
  collapse(toStart = false) {
    if (toStart) Object.assign(this, { endContainer: this.startContainer, endOffset: this.startOffset });
    else Object.assign(this, { startContainer: this.endContainer, startOffset: this.endOffset });
  }
  cloneRange() { return Object.assign(new Range(), this); }
  detach() {}
  comparePlaces(a, aOffset, b, bOffset) {
    if (a === b) return Math.sign(aOffset - bOffset);
    const position = a.compareDocumentPosition(b);
    if (position & 16) { let child = b; while (child.parentNode !== a) child = child.parentNode; return aOffset <= indexIn(child) ? -1 : 1; }
    if (position & 8) { let child = a; while (child.parentNode !== b) child = child.parentNode; return indexIn(child) < bOffset ? -1 : 1; }
    return position & 4 ? -1 : 1;
  }
  compareBoundaryPoints(how, other) {
    const [a, b] = [[this.startContainer, this.startOffset], [this.endContainer, this.endOffset]];
    const [c, d] = [[other.startContainer, other.startOffset], [other.endContainer, other.endOffset]];
    const [from, to] = [[a, c], [b, c], [b, d], [a, d]][how];
    return this.comparePlaces(...from, ...to);
  }
  comparePoint(node, offset) {
    if (this.comparePlaces(node, offset, this.startContainer, this.startOffset) < 0) return -1;
    return this.comparePlaces(node, offset, this.endContainer, this.endOffset) > 0 ? 1 : 0;
  }
  isPointInRange(node, offset) { return this.comparePoint(node, offset) === 0; }
  intersectsNode(node) {
    const parent = node.parentNode;
    if (!parent) return true;
    const at = indexIn(node);
    return this.comparePlaces(parent, at, this.endContainer, this.endOffset) < 0 && this.comparePlaces(parent, at + 1, this.startContainer, this.startOffset) > 0;
  }
  /** The nodes that are completely inside, without the ones inside those. */
  [LIST]() {
    const found = [];
    const visit = (node) => {
      for (const child of node.childNodes) {
        const at = indexIn(child);
        if (this.comparePlaces(node, at, this.startContainer, this.startOffset) >= 0 && this.comparePlaces(node, at + 1, this.endContainer, this.endOffset) <= 0) found.push(child);
        else if (this.intersectsNode(child)) visit(child);
      }
    };
    visit(this.commonAncestorContainer);
    return found;
  }
  toString() {
    const { startContainer: start, endContainer: end, startOffset, endOffset } = this;
    if (start === end && start[KIND] === 3) return start.data.slice(startOffset, endOffset);
    let text = start[KIND] === 3 ? start.data.slice(startOffset) : "";
    for (const node of this[LIST]()) if (node !== start && node !== end) text += node.textContent;
    return end[KIND] === 3 ? text + end.data.slice(0, endOffset) : text;
  }
  extractContents() {
    const { startContainer: start, endContainer: end, startOffset, endOffset } = this;
    const content = document.createDocumentFragment();
    if (start === end && start[KIND] === 3) {
      content.append(start.data.slice(startOffset, endOffset));
      start.deleteData(startOffset, endOffset - startOffset);
    } else {
      const whole = this[LIST]();
      if (start[KIND] === 3 && startOffset < start.length) { content.append(start.data.slice(startOffset)); start.data = start.data.slice(0, startOffset); }
      content.append(...whole);
      if (end[KIND] === 3 && endOffset > 0) { content.append(end.data.slice(0, endOffset)); end.data = end.data.slice(endOffset); }
    }
    this.collapse(true);
    return content;
  }
  deleteContents() { this.extractContents(); }
  cloneContents() {
    const content = document.createDocumentFragment();
    if (this.startContainer === this.endContainer && this.startContainer[KIND] === 3) content.append(this.toString());
    else content.append(...this[LIST]().map((node) => node.cloneNode(true)));
    return content;
  }
  insertNode(node) {
    const { startContainer: start, startOffset } = this;
    if (start[KIND] === 3) start.parentNode.insertBefore(node, startOffset ? start.splitText(startOffset) : start);
    else start.insertBefore(node, start.childNodes[startOffset] ?? null);
  }
  surroundContents(parent) { parent.append(this.extractContents()); this.insertNode(parent); this.selectNode(parent); }
  getClientRects() { const node = this.commonAncestorContainer; return (node[KIND] === 1 ? node : node.parentElement)?.getClientRects() ?? []; }
  getBoundingClientRect() { const node = this.commonAncestorContainer; return (node[KIND] === 1 ? node : node.parentElement)?.getBoundingClientRect() ?? new DOMRect(); }
  createContextualFragment(html) { const made = fragmentOf(html, true); g.customElements.upgrade(made); return made; }
}
hide(Range, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
class StaticRange extends AbstractRange { constructor(init) { super(); Object.assign(this, init); } }
class Selection {
  constructor() { hide(this, { [STATE]: { range: null } }); }
  get rangeCount() { return this[STATE].range ? 1 : 0; }
  get type() { return !this[STATE].range ? "None" : this.isCollapsed ? "Caret" : "Range"; }
  get isCollapsed() { return this[STATE].range?.collapsed ?? true; }
  get anchorNode() { return this[STATE].range?.startContainer ?? null; }
  get anchorOffset() { return this[STATE].range?.startOffset ?? 0; }
  get focusNode() { return this[STATE].range?.endContainer ?? null; }
  get focusOffset() { return this[STATE].range?.endOffset ?? 0; }
  getRangeAt() { if (!this[STATE].range) throw new DOMException("Nothing is selected", "IndexSizeError"); return this[STATE].range; }
  addRange(range) { this[STATE].range ??= range; }
  removeRange() { this[STATE].range = null; }
  removeAllRanges() { this[STATE].range = null; }
  empty() { this[STATE].range = null; }
  collapse(node, offset = 0) { this[STATE].range = null; if (node) { const range = new Range(); range.setStart(node, offset); range.collapse(true); this[STATE].range = range; } }
  setPosition(node, offset) { this.collapse(node, offset); }
  collapseToStart() { this[STATE].range?.collapse(true); }
  collapseToEnd() { this[STATE].range?.collapse(false); }
  selectAllChildren(node) { const range = new Range(); range.selectNodeContents(node); this[STATE].range = range; }
  setBaseAndExtent(a, aOffset, b, bOffset) { const range = new Range(); range.setStart(a, aOffset); range.setEnd(b, bOffset); this[STATE].range = range; }
  extend(node, offset = 0) { this[STATE].range?.setEnd(node, offset); }
  containsNode(node) { return this[STATE].range?.intersectsNode(node) ?? false; }
  deleteFromDocument() { this[STATE].range?.deleteContents(); }
  modify() {}
  toString() { return this[STATE].range?.toString() ?? ""; }
}
expose({ AbstractRange, Range, StaticRange, Selection });
for (const { prototype } of [Node, Element]) {
  for (const [name, { value }] of Object.entries(Object.getOwnPropertyDescriptors(prototype))) if (typeof value === "function") OWN[name] = value;
}
