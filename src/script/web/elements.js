// === Kinds of elements ===
const HAS_RUN = Symbol("has run"), HAS_LOADED = Symbol("has loaded"), CHOSEN = Symbol("chosen");
const makeElement = (name, space = HTML) => makeNode(host.create(name, space), 1, name, space);

/** Adds properties that stand for attributes. A name can be followed by that of the attribute. */
const reflect = (made, kind, names, fallback) => {
  for (const entry of names.split(" ")) {
    const [name, attribute = name.toLowerCase()] = entry.split("=");
    const read = (el) => host.attr(el[ID], attribute) ?? null;
    const access = {
      text: { get() { return read(this) ?? fallback ?? ""; }, set(value) { setAttr(this, attribute, value); } },
      flag: { get() { return read(this) !== null; }, set(value) { if (value) setAttr(this, attribute, ""); else removeAttr(this, attribute); } },
      number: {
        get() { const number = parseInt(read(this), 10); return Number.isNaN(number) ? fallback ?? 0 : number; },
        set(value) { setAttr(this, attribute, Math.trunc(Number(value)) || 0); },
      },
      url: { get() { const value = read(this); return value === null ? "" : address(value); }, set(value) { setAttr(this, attribute, value); } },
      // Nothing is different from an empty text for these.
      maybe: { get() { return read(this); }, set(value) { if (value === null || value === undefined) removeAttr(this, attribute); else setAttr(this, attribute, value); } },
      tokens: { get() { return tokenList(this, attribute); }, set(value) { setAttr(this, attribute, value); } },
    }[kind];
    Object.defineProperty(made.prototype, name, { get: access.get, set: access.set, configurable: true, enumerable: true });
  }
};
/** The full address for what an attribute says. */
const address = (value) => host.parse_link(String(value), document.baseURI)?.[0] ?? String(value);

/** Lets scripts use the `id` of an element as if it was a variable. */
const nameGlobally = (id) => {
  if (id in g || !/^[A-Za-z_$][\w$]*$/.test(id)) return;
  Object.defineProperty(g, id, {
    configurable: true, enumerable: false,
    get: () => wrap(host.by_id(id)) ?? undefined,
    set(value) { Object.defineProperty(g, id, { value, writable: true, configurable: true, enumerable: true }); },
  });
};

const nameInData = (key) => "data-" + String(key).replace(/[A-Z]/g, (letter) => "-" + letter.toLowerCase());
class DOMStringMap { constructor() { illegal(); } }
const dataMembers = {
  get(target, key) { return typeof key === "string" ? host.attr(target[ID], nameInData(key)) ?? target[key] : target[key]; },
  set(target, key, value) { setAttr(wrap(target[ID]), nameInData(key), value); return true; },
  has(target, key) { return (typeof key === "string" && (host.attr(target[ID], nameInData(key)) ?? null) !== null) || key in target; },
  deleteProperty(target, key) { removeAttr(wrap(target[ID]), nameInData(key)); return true; },
  ownKeys(target) {
    const names = host.attrs(target[ID]).filter((name) => name.startsWith("data-"));
    return names.map((name) => name.slice(5).replace(/-([a-z])/g, (_, letter) => letter.toUpperCase()));
  },
  getOwnPropertyDescriptor(target, key) {
    const value = typeof key === "string" ? host.attr(target[ID], nameInData(key)) ?? null : null;
    return value === null ? undefined : { value, writable: true, enumerable: true, configurable: true };
  },
};

/** What elements of every language have. */
const everyElement = {
  get dataset() {
    return keep(this, "dataset", () => new Proxy(hide(Object.create(DOMStringMap.prototype), { [ID]: this[ID] }), dataMembers));
  },
  get style() { return keep(this, "style", () => showStyles(new OwnStyles(this))); },
  set style(text) { setAttr(this, "style", text); },
  get tabIndex() {
    const number = parseInt(host.attr(this[ID], "tabindex"), 10);
    return Number.isNaN(number) ? (isFocusable(this) ? 0 : -1) : number;
  },
  set tabIndex(value) { setAttr(this, "tabindex", Number(value) || 0); },
  focus() { moveFocus(focusIn(this), this); },
  blur() { if (activeIn(this.getRootNode()) === this) moveFocus(null); },
};
const FOCUSABLE = new Set(["button", "input", "select", "textarea", "summary", "iframe"]);
const isFocusable = (el) => {
  if (el[KIND] !== 1 || !el.isConnected || (isField(el) && host.is_disabled(el[ID]))) return false;
  if ((host.attr(el[ID], "tabindex") ?? null) !== null || (host.attr(el[ID], "contenteditable") ?? "false") !== "false") return true;
  return FOCUSABLE.has(el[NAME]) ? !host.is_disabled(el[ID]) : el[NAME] === "a" && (host.attr(el[ID], "href") ?? null) !== null;
};
/** Where the user is, as seen from the page or from a shadow tree. What is in other components is not seen,
 * only the components. */
const activeIn = (root) => {
  let el = focused;
  for (let node = el; node; node = node.parentNode) {
    if (node === root) return el;
    if (node[SHADOW_HOST]) node = el = node[SHADOW_HOST];
  }
  return null;
};
/** What the user gets to who goes to an element. Some components pass them on to the first thing in them. */
const focusIn = (el) => {
  if (!el[SHADOW]?.delegatesFocus || !el.isConnected || (isField(el) && host.is_disabled(el[ID]))) return isFocusable(el) ? el : null;
  if (focused && pathOf(focused).includes(el)) return focused;
  for (const inner of wrapAll(host.find_all(el[SHADOW][ID], "*") ?? [])) {
    const found = focusIn(inner);
    if (found) return found;
  }
  return null;
};
/** Moves the user to a control. Some components only know themselves what that means for them. */
const goTo = (el) => react(el, "focus");
const takesText = (el) => el[NAME] === "textarea" || (el[NAME] === "input" && !NOT_TEXT.has(el.type)) || (host.attr(el[ID], "contenteditable") ?? "false") !== "false";
const NOT_TEXT = new Set(["button", "checkbox", "color", "file", "image", "radio", "range", "reset", "submit"]);
let focused = null;
/** Whether the page should show that the user is there. */
let isVisiblyFocused = true;
const moveFocus = (el, asked = el, isClick = false) => {
  // Asking for something that cannot have it changes nothing.
  if (el === focused || (asked && !el)) return;
  const old = focused;
  focused = el;
  isVisiblyFocused = !!el && (takesText(el) || (isClick ? false : isVisiblyFocused || !old));
  host.set_focus(el ? el[ID] : 0, isVisiblyFocused);
  if (old?.isConnected) {
    tellChange(old);
    dispatch(old, new FocusEvent("blur", { relatedTarget: el, composed: true }));
    dispatch(old, new FocusEvent("focusout", { relatedTarget: el, bubbles: true, composed: true }));
  }
  if (el && focused === el) {
    dispatch(el, new FocusEvent("focus", { relatedTarget: old, composed: true }));
    dispatch(el, new FocusEvent("focusin", { relatedTarget: old, bubbles: true, composed: true }));
  }
};

class HTMLElement extends Element {
  constructor() {
    const definition = constructors.get(new.target);
    if (!definition) illegal();
    // This is either called to make an element, or to improve one that is already there.
    let el = upgrading.at(-1);
    if (el?.[DEFINITION] === definition) upgrading.pop();
    else {
      el = hide(makeElement(definition.name), { [DEFINITION]: definition });
      host.set_defined(el[ID], definition.isField);
    }
    return Object.setPrototypeOf(el, new.target.prototype);
  }
  get innerText() { return host.inner_text(this[ID]); }
  set innerText(value) {
    const lines = String(value ?? "").split(/\r\n|\r|\n/);
    if (lines.length === 1) this.textContent = lines[0];
    else OWN.replaceChildren.call(this, ...lines.flatMap((line, index) => (index ? [makeElement("br"), line] : [line])).filter((part) => part !== ""));
  }
  get outerText() { return this.innerText; }
  set outerText(value) { OWN.replaceWith.call(this, document.createTextNode(String(value))); }
  get offsetWidth() { return Math.round(host.offset(this[ID])?.[2] ?? 0); }
  get offsetHeight() { return Math.round(host.offset(this[ID])?.[3] ?? 0); }
  get offsetLeft() { return Math.round(host.offset(this[ID])?.[0] ?? 0); }
  get offsetTop() { return Math.round(host.offset(this[ID])?.[1] ?? 0); }
  get offsetParent() {
    // Scripts go from one to the next until there is none, so this must never lead back.
    if (this === document.body || this === document.documentElement || !host.rects(this[ID]).length) return null;
    const { body } = document, found = wrap(host.offset_parent(this[ID]));
    return found && found !== document.documentElement ? found : body?.contains(this) ? body : null;
  }
  get contentEditable() { return host.attr(this[ID], "contenteditable") ?? "inherit"; }
  set contentEditable(value) { setAttr(this, "contenteditable", value); }
  get isContentEditable() { return false; }
  get spellcheck() { return host.attr(this[ID], "spellcheck") !== "false"; }
  set spellcheck(value) { setAttr(this, "spellcheck", !!value); }
  get draggable() { return host.attr(this[ID], "draggable") === "true"; }
  set draggable(value) { setAttr(this, "draggable", !!value); }
  get translate() { return host.attr(this[ID], "translate") !== "no"; }
  set translate(value) { setAttr(this, "translate", value ? "yes" : "no"); }
  get accessKeyLabel() { return ""; }
  click() {
    if (host.is_disabled(this[ID])) return;
    dispatch(this, new PointerEvent("click", { bubbles: true, cancelable: true, composed: true, view: g, detail: 1 }));
  }
  showPopover() { togglePopover(this, true); }
  hidePopover() { togglePopover(this, false); }
  togglePopover(force) { togglePopover(this, typeof force === "object" ? force?.force : force); return !!this[STATE]?.isPopover; }
  attachInternals() {
    const definition = this[DEFINITION], refuse = (reason) => { throw new DOMException(reason, "NotSupportedError"); };
    if (!definition) refuse("This element is not a component");
    if (definition.refused.has("internals")) refuse("This component does not want to be changed from inside");
    if (this[INTERNALS]) refuse("This component was already asked for its inside");
    hide(this, { [INTERNALS]: hide(Object.create(ElementInternals.prototype), { [STATE]: { el: this, states: new CustomStateSet(this), value: null, faults: {}, aria: {} } }) });
    return this[INTERNALS];
  }
}
hide(HTMLElement.prototype, everyElement);
reflect(HTMLElement, "text", "title lang dir accessKey nonce inputMode enterKeyHint autocapitalize");
reflect(HTMLElement, "flag", "hidden inert autofocus");
reflect(HTMLElement, "maybe", "popover");
handlers(HTMLElement.prototype, NODE_EVENTS);

const togglePopover = (el, force) => {
  if (el.popover === null) throw new DOMException("This element is not a popover", "NotSupportedError");
  if (!el[STATE]) hide(el, { [STATE]: {} });
  const isOpen = !!el[STATE].isPopover, wants = force === undefined ? !isOpen : !!force;
  if (isOpen === wants) return;
  const [oldState, newState] = isOpen ? ["open", "closed"] : ["closed", "open"];
  if (!dispatch(el, new ToggleEvent("beforetoggle", { cancelable: wants, oldState, newState }))) return;
  el[STATE].isPopover = wants;
  host.set_popover(el[ID], wants);
  later(() => dispatch(el, new ToggleEvent("toggle", { oldState, newState })));
};
/** What a component says about itself, for `:state()`. */
class CustomStateSet extends Set {
  constructor(el) { super(); hide(this, { [STATE]: el }); }
  add(name) { host.set_custom_state(this[STATE][ID], String(name), true); return super.add(String(name)); }
  delete(name) { host.set_custom_state(this[STATE][ID], String(name), false); return super.delete(String(name)); }
  clear() { for (const name of [...this]) this.delete(name); }
}
/** What a component knows about itself, and that pages do not get to see. */
const INTERNALS = Symbol("internals");
/** The component that this belongs to, if it works as a field. */
const fieldOf = (internals) => {
  const { el } = internals[STATE];
  if (!isField(el)) throw new DOMException("This component is not a field of a form", "NotSupportedError");
  return el;
};
class ElementInternals {
  constructor() { illegal(); }
  get shadowRoot() { return this[STATE].el[SHADOW] ?? null; }
  get states() { return this[STATE].states; }
  get form() { return wrap(host.form(fieldOf(this)[ID])); }
  get labels() { return labelsOf(fieldOf(this)); }
  get willValidate() { return willValidate(fieldOf(this)); }
  get validity() { return makeValidity(faultsOf(fieldOf(this))); }
  get validationMessage() { return Object.values(faultsOf(fieldOf(this)))[0] ?? ""; }
  setFormValue(value) {
    fieldOf(this);
    // What a script does with it later does not matter.
    this[STATE].value = value instanceof FormData ? [...value] : value === null || value === undefined ? null : formValue(value);
  }
  setValidity(flags, message, anchor) {
    const el = fieldOf(this), names = FAULTS.filter((name) => flags?.[name]);
    if (names.length && !message) throw new TypeError("This needs a message about what is wrong");
    if (anchor && !pathOf(anchor).includes(el)) throw new DOMException("This place is not in the component", "NotFoundError");
    this[STATE].faults = Object.fromEntries(names.map((name) => [name, String(message)]));
    host.set_rejected(el[ID], names.length > 0);
  }
  checkValidity() { return checkAll([fieldOf(this)]).isFine; }
  reportValidity() { return complain(checkAll([fieldOf(this)])); }
}
for (const name of ARIA) {
  Object.defineProperty(ElementInternals.prototype, name, {
    configurable: true, enumerable: true,
    get() { return this[STATE].aria[name] ?? null; },
    set(value) {
      const { el, aria } = this[STATE], old = aria[name] ?? null;
      aria[name] = value === null || value === undefined ? null : String(value);
      if (aria[name] !== old && (name === "role" || name === "ariaChecked")) host.set_said(el[ID], aria.role ?? "", aria.ariaChecked ?? "");
    },
  });
}
expose({ HTMLElement, DOMStringMap, CustomStateSet, ElementInternals });

const classes = new Map();
/** Makes the class for some elements. The names are the elements it is for. */
const elementKind = (name, tags, parent = HTMLElement) => {
  const made = { [name]: class extends parent {} }[name];
  for (const tag of tags.split(" ")) if (tag) classes.set(tag, made);
  expose({ [name]: made });
  return made;
};
class HTMLUnknownElement extends HTMLElement {}
class SVGElement extends Element {
  constructor() { illegal(); }
  get ownerSVGElement() { return this.parentElement?.closest("svg") ?? null; }
  get viewportElement() { return this.ownerSVGElement; }
  // These are objects in SVG. Pages use the plain attribute to get or set the text.
  get className() { return movable(SVGAnimatedString, this, "class"); }
  set className(value) { setAttr(this, "class", value); }
  get href() { return movable(SVGAnimatedString, this, "href"); }
}
/** What an SVG element gives for an attribute that could be animated. Here nothing ever is. */
const movable = (kind, el, name) => keep(el, "animated " + name, () => hide(Object.create(kind.prototype), { [STATE]: { el, name } }));
class SVGAnimatedString {
  constructor() { illegal(); }
  get baseVal() { const { el, name } = this[STATE]; return host.attr(el[ID], name) ?? ""; }
  set baseVal(value) { const { el, name } = this[STATE]; setAttr(el, name, value); }
  get animVal() { return this.baseVal; }
}
const SVG_UNITS = [null, "", "%", "em", "ex", "px", "cm", "mm", "in", "pt", "pc"];
const SVG_LENGTH = /^\s*([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)(%|em|ex|px|cm|mm|in|pt|pc|)\s*$/i;
/** A length as it is written somewhere. What 100% stands for depends on where that is. */
class SVGLength {
  constructor() { illegal(); }
  get valueAsString() { return this[STATE].read(); }
  set valueAsString(text) {
    if (!SVG_LENGTH.test(text)) throw new DOMException(`"${text}" is not a length`, "SyntaxError");
    this[STATE].write(String(text));
  }
  get unitType() { return SVG_UNITS.indexOf(partsOfLength(this)[1]); }
  get valueInSpecifiedUnits() { return partsOfLength(this)[0]; }
  set valueInSpecifiedUnits(value) { this.valueAsString = +value + partsOfLength(this)[1]; }
  get value() { const [number, unit] = partsOfLength(this); return number * unitSize(this, unit); }
  set value(value) { const unit = partsOfLength(this)[1]; this.valueAsString = +value / (unitSize(this, unit) || 1) + unit; }
  newValueSpecifiedUnits(type, value) {
    if (!(type >= 1 && type <= 10)) throw new DOMException("There is no such unit", "NotSupportedError");
    this.valueAsString = +value + SVG_UNITS[type];
  }
  convertToSpecifiedUnits(type) { const { value } = this; this.newValueSpecifiedUnits(type, 0); this.value = value; }
}
const partsOfLength = (length) => { const [, number, unit] = SVG_LENGTH.exec(length.valueAsString) ?? [null, 0, ""]; return [+number, unit.toLowerCase()]; };
const unitSize = (length, unit) => (unit === "%" ? length[STATE].whole() / 100 : unit ? FONT_UNITS[unit] : 1);
"UNKNOWN NUMBER PERCENTAGE EMS EXS PX CM MM IN PT PC".split(" ").forEach((name, type) => { for (const kind of [SVGLength, SVGLength.prototype]) hide(kind, { ["SVG_LENGTHTYPE_" + name]: type }); });
const newLength = (state) => hide(Object.create(SVGLength.prototype), { [STATE]: state });
class SVGAnimatedLength {
  constructor() { illegal(); }
  get baseVal() {
    const { el, name } = this[STATE];
    return keep(el, "length " + name, () => newLength({
      read: () => host.attr(el[ID], name) ?? (el[NAME] === "svg" && (name === "width" || name === "height") ? "100%" : "0"),
      write: (text) => setAttr(el, name, text),
      whole: () => lengthAround(el, name),
    }));
  }
  get animVal() { return this.baseVal; }
}
/** What 100% stands for in an attribute of an SVG element. */
const lengthAround = (el, name) => {
  const svg = el.ownerSVGElement;
  if (!svg) return host.rect(el[ID])[/height|^y|^cy|^ry/.test(name) ? 3 : 2] ?? 0;
  const box = viewBoxOf(svg), [width, height] = box.length === 4 ? box.slice(2) : host.rect(svg[ID]).slice(2);
  if (/^(height|c?y[12]?|ry)$/.test(name)) return height ?? 0;
  return /^(width|c?x[12]?|rx)$/.test(name) ? width ?? 0 : Math.hypot(width ?? 0, height ?? 0) / Math.SQRT2;
};
const viewBoxOf = (el) => { const box = (host.attr(el[ID], "viewBox") ?? "").trim().split(/[\s,]+/).map(Number); return box.length === 4 && box.every(Number.isFinite) ? box : []; };
/** The `viewBox` of an element. Changes to it go into the attribute. */
class SVGAnimatedRect {
  constructor() { illegal(); }
  get baseVal() {
    const { el } = this[STATE];
    return keep(el, "view box", () => {
      const made = Object.create(DOMRect.prototype);
      ["x", "y", "width", "height"].forEach((side, index) => Object.defineProperty(made, side, {
        enumerable: true,
        get: () => viewBoxOf(el)[index] ?? 0,
        set(value) { const box = viewBoxOf(el), all = box.length ? box : [0, 0, 0, 0]; all[index] = +value; setAttr(el, "viewBox", all.join(" ")); },
      }));
      return made;
    });
  }
  get animVal() { return this.baseVal; }
}
expose({ SVGAnimatedString, SVGLength, SVGAnimatedLength, SVGAnimatedRect });
hide(SVGElement.prototype, everyElement);
handlers(SVGElement.prototype, NODE_EVENTS);
class MathMLElement extends Element { constructor() { illegal(); } }
hide(MathMLElement.prototype, everyElement);
handlers(MathMLElement.prototype, NODE_EVENTS);
expose({ HTMLUnknownElement, SVGElement, MathMLElement });
const svgClasses = new Map();
/** The steps that `transform` can have in SVG. Their places are their numbers for scripts. */
const SVG_STEPS = ["", "matrix", "translate", "scale", "rotate", "skewX", "skewY"];
const STEP = Symbol("step"), STEP_LIST = Symbol("list of steps");
class SVGTransform {
  constructor() { hide(this, { [STEP]: ["matrix", 1, 0, 0, 1, 0, 0], [STEP_LIST]: null }); }
  get type() { return SVG_STEPS.indexOf(this[STEP][0]); }
  get angle() { return ["rotate", "skewX", "skewY"].includes(this[STEP][0]) ? this[STEP][1] : 0; }
  get matrix() {
    const [kind, ...numbers] = this[STEP], [first = 0, x = 0, y = 0] = numbers;
    if (kind === "matrix") return new DOMMatrix(numbers);
    if (kind === "rotate") return new DOMMatrix().translate(x, y).rotate(first).translate(-x, -y);
    return new DOMMatrix()[kind](...numbers);
  }
  setMatrix(matrix) { const { a, b, c, d, e, f } = matrix; setStep(this, ["matrix", a, b, c, d, e, f]); }
  setTranslate(x, y) { setStep(this, ["translate", +x, +y]); }
  setScale(x, y) { setStep(this, ["scale", +x, +y]); }
  setRotate(angle, x = 0, y = 0) { setStep(this, ["rotate", +angle, +x, +y]); }
  setSkewX(angle) { setStep(this, ["skewX", +angle]); }
  setSkewY(angle) { setStep(this, ["skewY", +angle]); }
}
const setStep = (made, step) => { made[STEP] = step; made[STEP_LIST]?.write(); };
const newStep = (step) => { const made = new SVGTransform(); made[STEP] = step; return made; };
/** What `transform.baseVal` gives: the steps in the attribute of an element, which follows them. */
class SVGTransformList {
  #el; #text = null; #steps = [];
  constructor(el) { this.#el = el; }
  #read() {
    const text = host.attr(this.#el[ID], "transform") ?? "";
    if (text === this.#text) return this.#steps;
    this.#text = text;
    const steps = text.matchAll(/(matrix|translate|scale|rotate|skewX|skewY)\s*\(([^)]*)\)/g);
    this.#steps = [...steps].map(([, kind, numbers]) => this.#own(newStep([kind, ...(numbers.match(/[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi) ?? []).map(Number)])));
    return this.#steps;
  }
  #own(step) { step[STEP_LIST] = this; return step; }
  #change(at, count, ...steps) {
    const all = this.#read();
    if (at < 0 || at + count > all.length) throw new DOMException("There is no such step", "IndexSizeError");
    const gone = all.splice(at, count, ...steps.map((step) => this.#own(step)));
    this.write();
    return gone;
  }
  write() {
    this.#text = this.#steps.map(({ [STEP]: [kind, ...numbers] }) => `${kind}(${numbers.join(" ")})`).join(" ");
    setAttr(this.#el, "transform", this.#text);
  }
  get numberOfItems() { return this.#read().length; }
  get length() { return this.#read().length; }
  getItem(at) { const step = this.#read()[at]; if (!step) throw new DOMException("There is no such step", "IndexSizeError"); return step; }
  clear() { this.#change(0, this.length); }
  initialize(step) { this.#change(0, this.length, step); return step; }
  appendItem(step) { this.#change(this.length, 0, step); return step; }
  insertItemBefore(step, at) { this.#change(Math.min(at, this.length), 0, step); return step; }
  replaceItem(step, at) { this.#change(at, 1, step); return step; }
  removeItem(at) { return this.#change(at, 1)[0]; }
  createSVGTransformFromMatrix(matrix) { const made = new SVGTransform(); made.setMatrix(matrix); return made; }
  consolidate() {
    if (!this.length) return null;
    const whole = this.#read().reduce((all, step) => all.multiply(step.matrix), new DOMMatrix());
    return this.initialize(this.createSVGTransformFromMatrix(whole));
  }
  *[Symbol.iterator]() { yield* this.#read(); }
}
SVG_STEPS.forEach((kind, number) => { hide(SVGTransform, { [`SVG_TRANSFORM_${kind.toUpperCase() || "UNKNOWN"}`]: number }); });
expose({ SVGTransform, SVGTransformList });
class SVGGraphicsElement extends SVGElement {
  get transform() { const list = keep(this, "steps", () => new SVGTransformList(this)); return { baseVal: list, animVal: list }; }
  createSVGTransform() { return new SVGTransform(); }
  createSVGTransformFromMatrix(matrix) { const made = new SVGTransform(); made.setMatrix(matrix); return made; }
  createSVGMatrix() { return new DOMMatrix(); }
  getBBox() { return new DOMRect(...(host.shape_bounds(this[ID]) ?? [])); }
  getCTM() { return new DOMMatrix(host.shape_way(this[ID], false) ?? undefined); }
  getScreenCTM() { return new DOMMatrix(host.shape_way(this[ID], true) ?? undefined); }
  getTotalLength() { return host.shape_length(this[ID]); }
  getPointAtLength(way) { return new DOMPoint(...(host.shape_point(this[ID], +way || 0) ?? [])); }
  getNumberOfChars() { return this.textContent.length; }
  getComputedTextLength() { return host.text_length(this[ID]); }
  getSubStringLength(start, count) { const { length } = this.textContent; return length && (host.text_length(this[ID]) * Math.min(count, length - start)) / length; }
  createSVGPoint() { return new DOMPoint(); }
}
expose({ SVGGraphicsElement });
const SVG_LENGTHS = {
  svg: "x y width height", rect: "x y width height rx ry", image: "x y width height", use: "x y width height", foreignObject: "x y width height",
  mask: "x y width height", pattern: "x y width height", filter: "x y width height", circle: "cx cy r", ellipse: "cx cy rx ry", line: "x1 y1 x2 y2",
  linearGradient: "x1 y1 x2 y2", radialGradient: "cx cy r fx fy",
};
for (const [name, tag] of Object.entries({ SVG: "svg", G: "g", Path: "path", Rect: "rect", Circle: "circle", Ellipse: "ellipse", Line: "line", Polyline: "polyline", Polygon: "polygon", Text: "text", TSpan: "tspan", Use: "use", Image: "image", Defs: "defs", Symbol: "symbol", Mask: "mask", Pattern: "pattern", ClipPath: "clipPath", LinearGradient: "linearGradient", RadialGradient: "radialGradient", Stop: "stop", Title: "title", Desc: "desc", Style: "style", Script: "script", ForeignObject: "foreignObject", Marker: "marker", A: "a", Filter: "filter" })) {
  const made = { [`SVG${name}Element`]: class extends SVGGraphicsElement {} }[`SVG${name}Element`];
  svgClasses.set(tag.toLowerCase(), made);
  expose({ [made.name]: made });
  for (const name of SVG_LENGTHS[tag]?.split(" ") ?? []) Object.defineProperty(made.prototype, name, { configurable: true, enumerable: true, get() { return movable(SVGAnimatedLength, this, name); } });
  if (["svg", "symbol", "marker", "pattern"].includes(tag)) Object.defineProperty(made.prototype, "viewBox", { configurable: true, enumerable: true, get() { return movable(SVGAnimatedRect, this, "viewBox"); } });
}
hide(svgClasses.get("svg").prototype, {
  getElementById(id) { return OWN.querySelector.call(this, "#" + CSS.escape(id)); },
  createSVGLength() { let text = "0"; return newLength({ read: () => text, write: (value) => { text = value; }, whole: () => 0 }); },
  createSVGRect() { return new DOMRect(); },
  createSVGNumber() { return { value: 0 }; },
  // Nothing in drawings moves by itself here.
  pauseAnimations() {}, unpauseAnimations() {}, animationsPaused() { return true; }, getCurrentTime() { return 0; }, setCurrentTime() {},
});
// Drawings had their own names for these once.
expose({ SVGRect: DOMRect, SVGPoint: DOMPoint, SVGMatrix: DOMMatrix });
const elementClass = (name, space) => {
  if (space === HTML) return classes.get(name) ?? (name.includes("-") ? HTMLElement : HTMLUnknownElement);
  if (space === SVG) return svgClasses.get(name.toLowerCase()) ?? SVGElement;
  return space.endsWith("MathML") ? MathMLElement : Element;
};
for (const tag of "abbr acronym address article aside b basefont bdi bdo big center cite code dd dfn dt em figcaption figure footer header hgroup i kbd main mark nav nobr noembed noframes noscript plaintext rb rp rt rtc ruby s samp search section small strike strong sub summary sup tt u var wbr".split(" ")) classes.set(tag, HTMLElement);
elementKind("HTMLHtmlElement", "html");
elementKind("HTMLHeadElement", "head");
elementKind("HTMLBodyElement", "body");
elementKind("HTMLDivElement", "div");
elementKind("HTMLSpanElement", "span");
elementKind("HTMLParagraphElement", "p");
elementKind("HTMLHeadingElement", "h1 h2 h3 h4 h5 h6");
elementKind("HTMLPreElement", "pre listing xmp");
elementKind("HTMLBRElement", "br");
elementKind("HTMLHRElement", "hr");
elementKind("HTMLDListElement", "dl");
reflect(elementKind("HTMLUListElement", "ul"), "text", "type");
elementKind("HTMLMenuElement", "menu");
elementKind("HTMLDirectoryElement", "dir");
reflect(elementKind("HTMLOListElement", "ol"), "number", "start", 1);
reflect(classes.get("ol"), "flag", "reversed");
reflect(classes.get("ol"), "text", "type");
reflect(elementKind("HTMLLIElement", "li"), "number", "value");
reflect(classes.get("li"), "text", "type");
reflect(elementKind("HTMLQuoteElement", "blockquote q"), "url", "cite");
reflect(elementKind("HTMLModElement", "ins del"), "text", "cite dateTime");
reflect(elementKind("HTMLTimeElement", "time"), "text", "dateTime");
reflect(elementKind("HTMLDataElement", "data"), "text", "value");
reflect(elementKind("HTMLBaseElement", "base"), "text", "target");
reflect(classes.get("base"), "url", "href");
reflect(elementKind("HTMLMetaElement", "meta"), "text", "name content httpEquiv=http-equiv media");
reflect(elementKind("HTMLParamElement", "param"), "text", "name value");
reflect(elementKind("HTMLMapElement", "map"), "text", "name");
hide(classes.get("map").prototype, { get areas() { return keep(this, "areas", () => liveList(HTMLCollection.prototype, () => wrapAll(host.find_all(this[ID], "area") ?? []))); } });
reflect(elementKind("HTMLSlotElement", "slot"), "text", "name");
hide(classes.get("slot").prototype, {
  assignedNodes({ flatten = false } = {}) { return flatten ? allNodesFor(this) : nodesFor(this); },
  assignedElements(options) { return this.assignedNodes(options).filter((node) => node[KIND] === 1); },
  assign() {},
});
elementKind("HTMLPictureElement", "picture");
reflect(elementKind("HTMLSourceElement", "source"), "text", "type srcset sizes media");
reflect(classes.get("source"), "url", "src");
reflect(classes.get("source"), "number", "width height");
hide(elementKind("HTMLTitleElement", "title").prototype, { get text() { return this.textContent; }, set text(value) { this.textContent = value; } });
const HTMLTemplateElement = elementKind("HTMLTemplateElement", "template");
hide(HTMLTemplateElement.prototype, { get content() { return wrap(host.contents(this[ID])); } });
reflect(HTMLTemplateElement, "flag", "shadowRootDelegatesFocus shadowRootClonable shadowRootSerializable");
Object.defineProperty(HTMLTemplateElement.prototype, "shadowRootMode", {
  configurable: true, enumerable: true,
  get() { const mode = this.getAttribute("shadowrootmode")?.toLowerCase(); return mode === "open" || mode === "closed" ? mode : ""; },
  set(mode) { this.setAttribute("shadowrootmode", mode); },
});
reflect(elementKind("HTMLObjectElement", "object"), "text", "type name width height");
reflect(classes.get("object"), "url", "data");
reflect(elementKind("HTMLEmbedElement", "embed"), "text", "type width height");
reflect(classes.get("embed"), "url", "src");
elementKind("HTMLFontElement", "font");
elementKind("HTMLMarqueeElement", "marquee");
elementKind("HTMLFrameSetElement", "frameset");

// === Tables ===
const HTMLTableElement = elementKind("HTMLTableElement", "table");
const HTMLTableSectionElement = elementKind("HTMLTableSectionElement", "thead tbody tfoot");
const HTMLTableRowElement = elementKind("HTMLTableRowElement", "tr");
const HTMLTableCellElement = elementKind("HTMLTableCellElement", "td th");
elementKind("HTMLTableCaptionElement", "caption");
reflect(elementKind("HTMLTableColElement", "col colgroup"), "number", "span", 1);
reflect(HTMLTableCellElement, "number", "colSpan rowSpan", 1);
reflect(HTMLTableCellElement, "text", "headers scope abbr");
const childrenOf = (el, ...names) => [...el.children].filter((child) => names.includes(child[NAME]));
const rowsOf = (el) => liveList(HTMLCollection.prototype, () => childrenOf(el, "tr"));
const insertAt = (el, list, name, index = -1) => {
  if (index < -1 || index > list.length) throw new DOMException("There is no such place", "IndexSizeError");
  const made = makeElement(name), before = index === -1 ? null : list[index] ?? null;
  (before?.parentNode ?? el).insertBefore(made, before);
  return made;
};
hide(HTMLTableElement.prototype, {
  get rows() {
    return keep(this, "rows", () => liveList(HTMLCollection.prototype, () => {
      const parts = (...names) => childrenOf(this, ...names).flatMap((part) => (part[NAME] === "tr" ? [part] : childrenOf(part, "tr")));
      return [...parts("thead"), ...parts("tbody", "tr"), ...parts("tfoot")];
    }));
  },
  get tBodies() { return keep(this, "tBodies", () => liveList(HTMLCollection.prototype, () => childrenOf(this, "tbody"))); },
  get tHead() { return childrenOf(this, "thead")[0] ?? null; },
  get tFoot() { return childrenOf(this, "tfoot")[0] ?? null; },
  get caption() { return childrenOf(this, "caption")[0] ?? null; },
  createTHead() { return this.tHead ?? insertAt(this, this.children, "thead", 0); },
  createTFoot() { return this.tFoot ?? insertAt(this, this.children, "tfoot"); },
  createTBody() { return insertAt(this, this.children, "tbody"); },
  createCaption() { return this.caption ?? insertAt(this, this.children, "caption", 0); },
  deleteTHead() { this.tHead?.remove(); }, deleteTFoot() { this.tFoot?.remove(); }, deleteCaption() { this.caption?.remove(); },
  insertRow(index) { const body = childrenOf(this, "tbody").at(-1); return insertAt(body ?? this, this.rows, "tr", index); },
  deleteRow(index) { this.rows[index < 0 ? this.rows.length - 1 : index]?.remove(); },
});
hide(HTMLTableSectionElement.prototype, {
  get rows() { return keep(this, "rows", () => rowsOf(this)); },
  insertRow(index) { return insertAt(this, this.rows, "tr", index); },
  deleteRow(index) { this.rows[index < 0 ? this.rows.length - 1 : index]?.remove(); },
});
hide(HTMLTableRowElement.prototype, {
  get cells() { return keep(this, "cells", () => liveList(HTMLCollection.prototype, () => childrenOf(this, "td", "th"))); },
  get rowIndex() { const table = OWN.closest.call(this, "table"); return table ? [...table.rows].indexOf(this) : -1; },
  get sectionRowIndex() { return childrenOf(this.parentNode, "tr").indexOf(this); },
  insertCell(index) { return insertAt(this, this.cells, "td", index); },
  deleteCell(index) { this.cells[index < 0 ? this.cells.length - 1 : index]?.remove(); },
});
hide(HTMLTableCellElement.prototype, { get cellIndex() { return childrenOf(this.parentNode, "td", "th").indexOf(this); } });

// === Links ===
const linkParts = (made) => {
  URL_PARTS.forEach((part, index) => {
    if (part === "href") return;
    Object.defineProperty(made.prototype, part, {
      configurable: true, enumerable: true,
      get() { const value = host.attr(this[ID], "href") ?? null; return (value === null ? null : host.parse_link(value, document.baseURI)?.[index]) ?? (part === "protocol" ? ":" : ""); },
      set(value) { const url = part === "origin" ? null : host.change_url(this.href, part, String(value)); if (url) this.href = url[0]; },
    });
  });
  reflect(made, "url", "href");
  reflect(made, "text", "target download ping rel referrerPolicy hreflang type");
  reflect(made, "tokens", "relList=rel");
  hide(made.prototype, { toString() { return this.href; }, get text() { return this.textContent; }, set text(value) { this.textContent = value; } });
};
linkParts(elementKind("HTMLAnchorElement", "a"));
linkParts(elementKind("HTMLAreaElement", "area"));
reflect(classes.get("area"), "text", "alt coords shape");

// === What pages load ===
const HTMLLinkElement = elementKind("HTMLLinkElement", "link");
reflect(HTMLLinkElement, "url", "href");
reflect(HTMLLinkElement, "text", "rel media type hreflang as integrity referrerPolicy fetchPriority imageSrcset imageSizes");
reflect(HTMLLinkElement, "maybe", "crossOrigin");
reflect(HTMLLinkElement, "tokens", "relList=rel sizes blocking");
const HTMLStyleElement = elementKind("HTMLStyleElement", "style");
reflect(HTMLStyleElement, "text", "media type");
for (const made of [HTMLLinkElement, HTMLStyleElement]) {
  hide(made.prototype, {
    get sheet() { return sheetOf(this); },
    get disabled() { return this.sheet?.disabled ?? false; },
    set disabled(value) { if (this.sheet) this.sheet.disabled = value; },
  });
}
const HTMLScriptElement = elementKind("HTMLScriptElement", "script");
reflect(HTMLScriptElement, "url", "src");
reflect(HTMLScriptElement, "text", "type charset integrity referrerPolicy fetchPriority");
reflect(HTMLScriptElement, "flag", "defer noModule");
reflect(HTMLScriptElement, "maybe", "crossOrigin");
const NOT_ASYNC = Symbol("not async");
hide(HTMLScriptElement, { supports(type) { return ["classic", "module", "importmap"].includes(type); } });
hide(HTMLScriptElement.prototype, {
  get text() { return this.textContent; }, set text(value) { this.textContent = value; },
  // Scripts that other scripts add run as soon as they have arrived, unless this is turned off.
  get async() { return !this[NOT_ASYNC]; },
  set async(value) { if (!value) hide(this, { [NOT_ASYNC]: true }); else delete this[NOT_ASYNC]; OWN.toggleAttribute.call(this, "async", !!value); },
});
const HTMLImageElement = elementKind("HTMLImageElement", "img");
reflect(HTMLImageElement, "url", "src");
reflect(HTMLImageElement, "text", "alt srcset sizes useMap loading decoding referrerPolicy fetchPriority name align");
reflect(HTMLImageElement, "maybe", "crossOrigin");
reflect(HTMLImageElement, "flag", "isMap");
const sizeOf = (el, name, index) => {
  const number = parseInt(host.attr(el[ID], name), 10);
  if (!Number.isNaN(number)) return number;
  if (el[NAME] === "img" && !host.is_shown(el[ID])) return index ? el.naturalHeight : el.naturalWidth;
  return Math.round(host.rect(el[ID])[index + 2] ?? 0);
};
const givenSize = { get width() { return sizeOf(this, "width", 0); }, set width(value) { setAttr(this, "width", value); }, get height() { return sizeOf(this, "height", 1); }, set height(value) { setAttr(this, "height", value); } };
hide(HTMLImageElement.prototype, givenSize);
hide(HTMLImageElement.prototype, {
  get complete() { return this[HAS_LOADED] !== false; },
  get naturalWidth() { return naturalSize(this, 0); },
  get naturalHeight() { return naturalSize(this, 1); },
  get currentSrc() { const src = sourceOf(this); return src ? address(src) : ""; },
  get x() { return this.offsetLeft; }, get y() { return this.offsetTop; },
  decode() { return Promise.resolve(); },
});
const PICTURE = Symbol("picture"), IS_BROKEN = Symbol("is broken");
/**
 * Whether the page uses pictures that it does not show. Most pages only load these ahead of time, so
 * they are not loaded until a script draws or measures one.
 */
let usesPictures = false;
/** The address of the version that an `<img>` uses, as the page has it. */
const sourceOf = (el) => host.chosen_image(el[ID]) ?? host.attr(el[ID], "src") ?? null;
const isAllowed = (el) => (host.attr(el[ID], "crossorigin") ?? null) !== null;
/** How to ask for a picture outside of the page. With permission, scripts can also read its pixels. */
const pictureRequest = (el, url) => ["GET", url, [], null, isAllowed(el) ? "data" : "image", /^use-credentials$/i.test(el.crossOrigin ?? "") ? "include" : "same-origin", "default"];
/** Reads a picture. One that came with permission counts as the page's own. */
const readPicture = (el, bytes, from) => host.read_picture(bytes, isAllowed(el) ? "" : from) ?? null;
const localPicture = (url) => { const file = localFile(url); return file && (host.read_picture(file[BYTES], "") ?? null); };
/** What an `<img>` shows as something to draw. Gets it now if nobody has until now. */
const pictureOf = (el) => {
  const src = sourceOf(el), url = src === null ? "" : address(src);
  const known = el[PICTURE];
  if (known?.url === url && known.sheet !== undefined) return known.sheet;
  if (el[HAS_LOADED] !== true) return null;
  const isShown = host.is_shown(el[ID]);
  let sheet = isShown ? host.picture(el[ID], url) ?? null : null;
  const isGood = sheet && !(isAllowed(el) && host.is_foreign(sheet));
  if (!isGood && src !== null && (!isShown || sheet)) {
    usesPictures = true;
    if (/^(blob|data):/.test(url)) sheet = localPicture(url);
    else {
      const [error, status, from, , buffer] = host.fetch_now(...pictureRequest(el, url));
      if (!error && status >= 200 && status < 300) sheet = readPicture(el, new Uint8Array(buffer), from);
    }
  }
  hide(el, { [PICTURE]: { url, sheet } });
  return sheet;
};
/** Gets a picture outside of the page, and tells the element how that went. */
const loadPicture = (el, url) => {
  const wish = { url, sheet: undefined };
  hide(el, { [PICTURE]: wish });
  const done = (sheet) => {
    if (el[PICTURE] !== wish) return;
    wish.sheet = sheet;
    partDone(el, sheet !== null);
  };
  if (/^(blob|data):/.test(url)) later(() => done(localPicture(url)));
  else startRequest(...pictureRequest(el, url), (error, answer) => done(!error && answer.status >= 200 && answer.status < 300 ? readPicture(el, answer.bytes, answer.url) : null));
};
const naturalSize = (el, index) => {
  const size = host.image_size(el[ID]);
  if (size) return size[index];
  if (el[HAS_LOADED] !== true || el[IS_BROKEN]) return 0;
  if (host.is_shown(el[ID])) return 1;
  const sheet = pictureOf(el);
  return sheet ? Math.round(host.sheet_size(sheet)[index] / host.chosen_density(el[ID])) : 0;
};
const HTMLIFrameElement = elementKind("HTMLIFrameElement", "iframe frame");
reflect(HTMLIFrameElement, "url", "src");
reflect(HTMLIFrameElement, "text", "srcdoc name width height allow loading referrerPolicy frameBorder scrolling");
reflect(HTMLIFrameElement, "flag", "allowFullscreen");
reflect(HTMLIFrameElement, "tokens", "sandbox");

/** Parts that are on their way, by address. */
const awaitedParts = new Map();
const partDone = (el, isGood) => {
  el[HAS_LOADED] = true;
  hide(el, { [IS_BROKEN]: !isGood });
  dispatch(el, new Event(isGood ? "load" : "error"));
};
/** Tells an element when what it shows or uses has arrived. */
const loadPart = (el) => {
  if (el[HAS_LOADED] !== undefined) return;
  const name = el[NAME];
  if (name === "iframe" || name === "frame") return loadFrame(el);
  if (name === "meta") {
    const kind = host.attr(el[ID], "http-equiv") ?? "", content = host.attr(el[ID], "content") ?? null;
    if (/^refresh$/i.test(kind) && content !== null) host.refresh(content);
    return;
  }
  let url = null;
  if (name === "link") {
    const rel = (host.attr(el[ID], "rel") ?? "").toLowerCase(), href = host.attr(el[ID], "href") ?? null;
    if (href === null) return;
    if (/\bmodulepreload\b/.test(rel)) host.load_module(address(href));
    else if (/\bstylesheet\b/.test(rel)) url = address(href);
    else if (!/\bpreload\b/.test(rel)) return;
  } else if (name === "img") {
    const src = sourceOf(el);
    if (src === null) return;
    url = address(src);
    if (!host.is_shown(el[ID])) {
      if (url !== null && (usesPictures || /^(blob|data):/.test(url))) { el[HAS_LOADED] = false; return loadPicture(el, url); }
      url = null;
    }
  }
  el[HAS_LOADED] = false;
  const state = url === null ? 2 : host.part_state(url);
  if (state >= 2) { later(() => partDone(el, state === 2)); return; }
  if (!awaitedParts.has(url)) awaitedParts.set(url, new Set());
  awaitedParts.get(url).add(el);
  // Some are never asked for, for example because they are for another kind of screen.
  setTimer(() => { if (host.part_state(url) !== 1) checkParts(url, host.part_state(url) !== 3); }, 500, false, []);
};
const checkParts = (url, isGood) => {
  const all = awaitedParts.get(url);
  awaitedParts.delete(url);
  for (const el of all ?? []) partDone(el, isGood);
};
const NOTICED = new Set(["disabled", "form", "id", "src", "srcdoc", "href", "srcset", "open", "width", "height"]);
const attrChanged = (el, name, value) => {
  if (name === "disabled" || name === "form" || name === "id") {
    // Forms are found by their id, and a group disables what is in it.
    const changed = name === "id" ? el[NAME] === "form" : name === "disabled" && el[NAME] === "fieldset";
    if (name !== "id" && isField(el)) settleField(el);
    else if (changed && fields.size) for (const field of [...fields]) if (name === "id" || el.contains(field)) settleField(field);
    return;
  }
  if (name === "width" || name === "height") {
    if (el[NAME] === "canvas") emptyCanvas(el);
    return;
  }
  if (name === "open") {
    if (el[NAME] !== "details") return;
    const [oldState, newState] = value === null ? ["open", "closed"] : ["closed", "open"];
    later(() => dispatch(el, new ToggleEvent("toggle", { oldState, newState })));
  } else if (el[NAME] === "iframe" || el[NAME] === "frame") {
    el[HAS_LOADED] = undefined;
    if (host.is_shown(el[ID])) loadFrame(el);
  } else if (value !== null && (el[NAME] === "img" || el[NAME] === "link")) {
    el[HAS_LOADED] = undefined;
    // Pages often load pictures ahead of time, without showing them yet.
    if (el[NAME] === "img" || host.is_shown(el[ID])) loadPart(el);
  } else if (el[NAME] === "source" && name === "srcset" && el.parentNode?.[NAME] === "picture") {
    for (const image of OWN.querySelectorAll.call(el.parentNode, "img")) {
      image[HAS_LOADED] = undefined;
      loadPart(image);
    }
  } else if (el[NAME] === "script" && value !== null && name === "src" && host.is_shown(el[ID])) runScript(el);
};

// === Pictures, sound and video ===
const HTMLCanvasElement = elementKind("HTMLCanvasElement", "canvas");
reflect(HTMLCanvasElement, "number", "width", 300);
reflect(HTMLCanvasElement, "number", "height", 150);
class CanvasRenderingContext2D { constructor() { illegal(); } }
canDraw(CanvasRenderingContext2D);
expose({ CanvasRenderingContext2D });
const canvasSize = (el) => [Math.max(0, el.width), Math.max(0, el.height)];
/** Setting the size of a canvas empties it, also if it stays the same. */
const emptyCanvas = (el) => {
  if (!el[KEPT]?.sheet) return;
  host.resize_sheet(el[KEPT].sheet, ...canvasSize(el));
  if (el[KEPT].pen) startPen(el[KEPT].pen);
};
for (const name of ["width", "height"]) {
  const { get, set } = Object.getOwnPropertyDescriptor(HTMLCanvasElement.prototype, name);
  Object.defineProperty(HTMLCanvasElement.prototype, name, {
    get, configurable: true, enumerable: true,
    // Many do this for each picture of an animation. The page does not have to be laid out again then.
    set(value) { if (host.attr(this[ID], name) === String(Math.trunc(Number(value)) || 0)) emptyCanvas(this); else set.call(this, value); },
  });
}
hide(HTMLCanvasElement.prototype, {
  get [SHEET]() { return keep(this, "sheet", () => host.canvas(this[ID], ...canvasSize(this), false)); },
  [FIND_SCALE]() { host.find_scale(this[ID]); },
  getContext(kind, options) {
    if (kind === "bitmaprenderer") return this[KEPT]?.pen ? null : keep(this, "bitmaps", () => makeBitmapRenderer(this));
    if (kind !== "2d" || this[KEPT]?.bitmaps) return null;
    const isSolid = options?.alpha === false;
    if (isSolid && !this[KEPT]?.pen) keep(this, "sheet", () => host.canvas(this[ID], ...canvasSize(this), true));
    return keep(this, "pen", () => makePen(CanvasRenderingContext2D, this, isSolid));
  },
  toDataURL(kind, quality) {
    const file = fileOf(this, kind, quality);
    return file ? dataUrlOf(file) : "data:,";
  },
  toBlob(callback, kind, quality) {
    const file = fileOf(this, kind, quality);
    later(() => callback(file));
  },
  captureStream() { throw new DOMException("There is no video", "NotSupportedError"); },
});
hide(HTMLImageElement.prototype, { get [SHEET]() { return pictureOf(this); } });

const HTMLMediaElement = elementKind("HTMLMediaElement", "");
reflect(HTMLMediaElement, "url", "src");
reflect(HTMLMediaElement, "text", "preload");
reflect(HTMLMediaElement, "maybe", "crossOrigin");
reflect(HTMLMediaElement, "flag", "autoplay controls loop defaultMuted=muted");
hide(HTMLMediaElement.prototype, {
  /** Another program plays it, but only the user can start that. Without sound, it is enough if the mouse is there. */
  play() {
    if (this.muted && this.currentSrc && canPlayAtMouse(this)) { startClip(this); return Promise.resolve(); }
    // Without sound it is often only there to look nice.
    if (!this.muted && host.is_shown(this[ID])) host.play();
    return Promise.reject(new DOMException("Only the user can play this", "NotAllowedError"));
  },
  canPlayType(type) {
    const [, kind, parameters] = /^\s*([^\s;]*)\s*(.*)$/.exec(String(type).toLowerCase());
    return playable.test(kind) ? (/codecs\s*=/.test(parameters) ? "probably" : "maybe") : "";
  },
  pause() { stopClip(this); },
  load() {
    if (this.muted && this.currentSrc && canPlayAtMouse(this)) { keep(this, "isLoaded", () => false); this[KEPT].isLoaded = false; loadClip(this); }
  }, fastSeek() {}, addTextTrack() { return makeTrack(); },
  get paused() { return !this[KEPT]?.isPlaying; }, get ended() { return false; }, get seeking() { return false; }, get duration() { return NaN; }, get error() { return null; }, get readyState() { return this[KEPT]?.isLoaded ? 4 : 0; }, get networkState() { return 0; },
  get muted() { return this[KEPT]?.muted ?? this.defaultMuted; },
  set muted(value) { keep(this, "muted", () => !!value); this[KEPT].muted = !!value; host.silence(this[ID], !!value); },
  get currentSrc() { return this.src || this.querySelector("source[src]")?.src || ""; },
  get buffered() { return emptyRanges; }, get seekable() { return emptyRanges; }, get played() { return emptyRanges; }, get textTracks() { return Object.assign(new EventTarget(), { length: 0 }); },
});
const MEDIA_STATES = { NETWORK_EMPTY: 0, NETWORK_IDLE: 1, NETWORK_LOADING: 2, NETWORK_NO_SOURCE: 3, HAVE_NOTHING: 0, HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2, HAVE_FUTURE_DATA: 3, HAVE_ENOUGH_DATA: 4 };
hide(HTMLMediaElement, MEDIA_STATES);
hide(HTMLMediaElement.prototype, MEDIA_STATES);
/** A video without sound plays while the mouse is on it. Many pages only show it once they know that it does. */
const startClip = (video) => {
  if (!video.paused) return;
  loadClip(video);
  keep(video, "isPlaying", () => true);
  video[KEPT].isPlaying = true;
  later(() => { for (const type of ["play", "playing"]) if (!video.paused) dispatch(video, new Event(type)); });
};
/** Some pages wait for this before they play it. Ocelot only loads it then, but the page shows it at the same time. */
const loadClip = (video) => {
  if (video.readyState) return;
  keep(video, "isLoaded", () => true);
  video[KEPT].isLoaded = true;
  later(() => { for (const type of ["loadstart", "loadedmetadata", "loadeddata", "canplay", "canplaythrough"]) dispatch(video, new Event(type)); });
};
const stopClip = (video) => {
  if (video.paused) return;
  video[KEPT].isPlaying = false;
  later(() => dispatch(video, new Event("pause")));
};
const playClip = (id, isOn) => {
  const video = wrap(id);
  if (video?.isConnected) (isOn ? startClip : stopClip)(video);
};
/** Whether the mouse is on a video, or on something close around it. The video may not be shown yet. */
const canPlayAtMouse = (video) => mouseAt !== null && pathOf(video).slice(0, 5).some((el) => {
  if (el === document.body || el === document.documentElement) return false;
  const { left, right, top, bottom } = el.getBoundingClientRect();
  return left <= mouseAt.x && mouseAt.x < right && top <= mouseAt.y && mouseAt.y < bottom;
});
/** What other programs can play. Pages offer nothing to browsers that know none of these. */
const playable = /^((audio|video)\/(aac|flac|mp4|mpeg|ogg|wav|wave|webm|x-flac|x-m4a|x-m4v|x-matroska|x-wav|quicktime|x-mpegurl|mpegurl)|application\/(dash\+xml|ogg|vnd\.apple\.mpegurl|x-mpegurl))$/;
class TimeRanges {
  constructor() { illegal(); }
  get length() { return 0; }
  start() { throw new DOMException("There is nothing", "IndexSizeError"); }
  end() { throw new DOMException("There is nothing", "IndexSizeError"); }
}
const emptyRanges = Object.create(TimeRanges.prototype);
const makeTrack = () => Object.assign(new EventTarget(), { mode: "disabled", cues: [], addCue() {}, removeCue() {} });
expose({ TimeRanges });
for (const [name, value] of Object.entries({ volume: 1, currentTime: 0, playbackRate: 1, defaultPlaybackRate: 1, srcObject: null })) {
  Object.defineProperty(HTMLMediaElement.prototype, name, { configurable: true, enumerable: true, get() { return this[KEPT]?.[name] ?? value; }, set(changed) { keep(this, name, () => changed); this[KEPT][name] = changed; } });
}
/**
 * Videos that scripts put together. They never open here, because other programs play the videos. Only sites whose players
 * show nothing but an error without it get this. All others then use an address that these programs understand.
 */
class MediaSource extends EventTarget {
  static isTypeSupported(type) { return HTMLMediaElement.prototype.canPlayType(type) !== ""; }
  static get canConstructInDedicatedWorker() { return false; }
  get [IS_STREAM]() { return true; }
  get readyState() { return "closed"; } get duration() { return NaN; } set duration(_) { notOpen(); }
  get sourceBuffers() { return keep(this, "buffers", () => Object.assign(new EventTarget(), { length: 0 })); }
  get activeSourceBuffers() { return this.sourceBuffers; }
  addSourceBuffer() { notOpen(); } removeSourceBuffer() { notOpen(); } endOfStream() { notOpen(); }
  setLiveSeekableRange() { notOpen(); } clearLiveSeekableRange() { notOpen(); }
}
const notOpen = () => { throw new DOMException("The stream is not open", "InvalidStateError"); };
const NEED_STREAMS = /(^|\.)youtube(-nocookie)?\.com$/;
const HTMLVideoElement = elementKind("HTMLVideoElement", "video", HTMLMediaElement);
hide(HTMLVideoElement.prototype, givenSize);
hide(HTMLVideoElement.prototype, { [SHEET]: null, get videoWidth() { return 0; }, get videoHeight() { return 0; }, requestVideoFrameCallback() { return 0; }, cancelVideoFrameCallback() {} });
reflect(HTMLVideoElement, "url", "poster");
reflect(HTMLVideoElement, "flag", "playsInline");
elementKind("HTMLAudioElement", "audio", HTMLMediaElement);
reflect(elementKind("HTMLTrackElement", "track"), "text", "kind srclang label");
reflect(classes.get("track"), "url", "src");
reflect(classes.get("track"), "flag", "default");
hide(classes.get("track").prototype, { get readyState() { return 0; }, get track() { return keep(this, "track", makeTrack); } });

/** Constructors for elements that existed before `createElement`. */
const oldConstructor = (name, tag, fill) => {
  const made = { [name]: function (...args) { const el = makeElement(tag); fill(el, ...args); return el; } }[name];
  made.prototype = classes.get(tag).prototype;
  expose({ [name]: made });
};
oldConstructor("Image", "img", (el, width, height) => { if (width !== undefined) el.width = width; if (height !== undefined) el.height = height; });
oldConstructor("Audio", "audio", (el, src) => { if (src !== undefined) el.src = src; });

// === Parts that open and close ===
reflect(elementKind("HTMLDetailsElement", "details"), "flag", "open");
reflect(classes.get("details"), "text", "name");
const HTMLDialogElement = elementKind("HTMLDialogElement", "dialog");
reflect(HTMLDialogElement, "flag", "open");
hide(HTMLDialogElement.prototype, {
  get returnValue() { return this[KEPT]?.returnValue ?? ""; },
  set returnValue(value) { keep(this, "returnValue", () => ""); this[KEPT].returnValue = String(value); },
  show() { this.open = true; },
  showModal() {
    if (this.open) return;
    if (!this.isConnected) throw new DOMException("The dialog is not part of the page", "InvalidStateError");
    this.open = true;
    host.set_modal(this[ID], true);
    this.querySelector("[autofocus]")?.focus();
  },
  close(value) {
    if (!this.open) return;
    this.open = false;
    host.set_modal(this[ID], false);
    if (value !== undefined) this.returnValue = value;
    later(() => dispatch(this, new Event("close")));
  },
  requestClose(value) { if (dispatch(this, new Event("cancel", { cancelable: true }))) this.close(value); },
});

// === Forms ===
/** Gives access to the controls of a form by their names. */
const namedControls = {
  get(target, key, self) {
    if (typeof key !== "string" || key in target) return Reflect.get(target, key, self);
    const list = controlsOf(target), index = indexOf(key);
    if (index >= 0) return list[index];
    const found = list.filter((el) => el.id === key || host.attr(el[ID], "name") === key);
    return found.length > 1 ? fixedList(RadioNodeList.prototype, found) : found[0];
  },
  has(target, key) {
    return key in target || (typeof key === "string" && controlsOf(target).some((el) => el.id === key || host.attr(el[ID], "name") === key));
  },
};
const controlsOf = (form) => wrapAll(host.controls(form[ID], false));
const HTMLFormElement = elementKind("HTMLFormElement", "form");
reflect(HTMLFormElement, "text", "name target acceptCharset=accept-charset enctype encoding=enctype autocomplete rel");
reflect(HTMLFormElement, "flag", "noValidate");
hide(HTMLFormElement.prototype, {
  get action() { const value = OWN.getAttribute.call(this, "action"); return value === null || value === "" ? document.URL : address(value); },
  set action(value) { setAttr(this, "action", value); },
  get method() { const value = (OWN.getAttribute.call(this, "method") ?? "").toLowerCase(); return ["post", "dialog"].includes(value) ? value : "get"; },
  set method(value) { setAttr(this, "method", value); },
  get elements() { return keep(this, "elements", () => liveList(HTMLFormControlsCollection.prototype, () => controlsOf(this))); },
  get length() { return controlsOf(this).length; },
  [Symbol.iterator]() { return controlsOf(this)[Symbol.iterator](); },
  submit() { sendForm(this, null); },
  requestSubmit(submitter = null) { submitForm(this, submitter); },
  reset() {
    if (!dispatch(this, new Event("reset", { bubbles: true, cancelable: true }))) return;
    host.reset(this[ID]);
    for (const el of controlsOf(this)) {
      if (el[KEPT]?.files) el[KEPT].files = new FileList();
      if (isField(el)) react(el, "formResetCallback");
    }
  },
  checkValidity() { return checkAll(controlsOf(this)).isFine; },
  reportValidity() { return complain(checkAll(controlsOf(this))); },
});
const submitForm = (form, submitter) => {
  if (!form.isConnected) return;
  const isUnchecked = form.noValidate || (submitter && submitter.hasAttribute("formnovalidate"));
  if (!isUnchecked) host.leave_controls(host.controls(form[ID], false));
  if (!isUnchecked && !form.reportValidity()) return;
  if (dispatch(form, new SubmitEvent("submit", { bubbles: true, cancelable: true, submitter }))) sendForm(form, submitter);
};
const sendForm = (form, submitter) => {
  const entries = gather(form, submitter, host.form_charset(form[ID]));
  if (!entries) return;
  const method = submitter?.getAttribute("formmethod") ?? form.method;
  if (method.toLowerCase() === "dialog") {
    form.closest("dialog")?.close(submitter?.value);
    return;
  }
  const [kind, name] = windowFor(submitter ?? form);
  if (kind === "inside") leaveFrame(wrap(Number(name)));
  const sent = entries.map(([name, value]) => [name, value instanceof File ? fileParts(value) : value]);
  host.send_form(document.URL, form[ID], submitter ? submitter[ID] : 0, sent, kind, name);
};

/** What is wrong with a control, as names of the fields of a `ValidityState`, each with a text for the user. */
const faultsOf = (el) => {
  if (isField(el)) return el[INTERNALS]?.[STATE].faults ?? {};
  const faults = {}, type = el[NAME] === "input" ? el.type : el[NAME];
  const names = new Set(host.faults(el[ID])), limit = (name) => el.getAttribute(name);
  const pattern = type === "textarea" ? null : limit("pattern");
  // The engine leaves out some patterns, which scripts can read.
  if (pattern !== null && el.value !== "" && /^(text|search|url|tel|email|password)$/.test(type) && willValidate(el)) {
    try {
      const expression = new RegExp(`^(?:${pattern})$`, "v"), values = type === "email" && el.multiple ? el.value.split(",") : [el.value];
      if (!values.every((value) => expression.test(value))) names.add("patternMismatch");
    } catch { /* Browsers ignore patterns that make no sense. */ }
  }
  for (const name of names) {
    faults[name] = {
      customError: () => el[KEPT]?.customError,
      valueMissing: () => /^(checkbox|radio|select|file)$/.test(type) ? "Please choose this" : "Please fill in this field",
      typeMismatch: () => type === "url" ? "Please enter a web address" : "Please enter an email address",
      patternMismatch: () => el.title || "Please use the requested format",
      badInput: () => "Please enter a number",
      rangeUnderflow: () => `This has to be at least ${limit("min")}`,
      rangeOverflow: () => `This can be at most ${limit("max")}`,
      stepMismatch: () => limit("step") ? `This has to go in steps of ${limit("step")}` : "Please enter a whole number",
      tooShort: () => `Please use at least ${limit("minlength")} characters`,
      tooLong: () => `Please use at most ${limit("maxlength")} characters`,
    }[name]();
  }
  // Scripts can also ask about controls that nobody can change now.
  if (el[KEPT]?.customError) faults.customError = el[KEPT].customError;
  return faults;
};
const willValidate = (el) => host.is_checked_over(el[ID]);
const FAULTS = ["valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort", "rangeUnderflow", "rangeOverflow", "stepMismatch", "badInput", "customError"];
class ValidityState { constructor() { illegal(); } }
const makeValidity = (faults) => {
  const state = Object.create(ValidityState.prototype);
  for (const name of FAULTS) state[name] = name in faults;
  state.valid = Object.keys(faults).length === 0;
  return state;
};
expose({ ValidityState });
/** Whether controls are fine, and those that the user has to be told about. The page can do that itself. */
const checkAll = (controls) => {
  const wrong = controls.filter((el) => willValidate(el) && Object.keys(faultsOf(el)).length);
  return { isFine: !wrong.length, unhandled: wrong.filter((el) => dispatch(el, new Event("invalid", { cancelable: true }))) };
};
const complain = ({ isFine, unhandled: [first] }) => {
  if (!first) return isFine;
  const label = labelsOf(first)[0]?.textContent.trim() || (isField(first) && first.getAttribute("label")) || first.getAttribute("aria-label") || first.getAttribute("placeholder") || first.getAttribute("name");
  host.say(`${label ? label.slice(0, 60) + ": " : ""}${Object.values(faultsOf(first))[0]}`);
  goTo(first);
  return false;
};
const labelsOf = (el) =>
  keep(el, "labels", () => liveList(NodeList.prototype, () => {
    const id = host.attr(el[ID], "id"), labels = id ? wrapAll(host.find_all(el.getRootNode()[ID], `label[for="${CSS.escape(id)}"]`) ?? []) : [];
    const around = OWN.closest.call(el, "label");
    if (around && !around.hasAttribute("for")) {
      const after = labels.findIndex((label) => around.compareDocumentPosition(label) & 4);
      labels.splice(after < 0 ? labels.length : after, 0, around);
    }
    return labels.filter((label) => label.control === el);
  }));
/** Members that all controls share. */
const controlMembers = {
  get form() { return wrap(host.form(this[ID])); },
  get labels() { return labelsOf(this); },
  get willValidate() { return willValidate(this); },
  get validity() { return makeValidity(faultsOf(this)); },
  get validationMessage() { return Object.values(faultsOf(this))[0] ?? ""; },
  checkValidity() { return checkAll([this]).isFine; },
  reportValidity() { return complain(checkAll([this])); },
  setCustomValidity(message) {
    keep(this, "customError", () => "");
    this[KEPT].customError = String(message);
    host.set_rejected(this[ID], this[KEPT].customError !== "");
  },
};
const control = (name, tags) => {
  const made = elementKind(name, tags);
  hide(made.prototype, controlMembers);
  reflect(made, "text", "name");
  reflect(made, "flag", "disabled");
  return made;
};
/** Members for controls that hold text. */
const textMembers = {
  get selectionStart() { return this[KEPT]?.selection?.[0] ?? this.value.length; }, set selectionStart(at) { this.setSelectionRange(at, Math.max(at, this.selectionEnd)); },
  get selectionEnd() { return this[KEPT]?.selection?.[1] ?? this.value.length; }, set selectionEnd(at) { this.setSelectionRange(Math.min(at, this.selectionStart), at); },
  get selectionDirection() { return "none"; }, set selectionDirection(_) {},
  setSelectionRange(start, end) { const { length } = this.value; keep(this, "selection", () => []); this[KEPT].selection = [Math.min(start ?? 0, length), Math.min(end ?? 0, length)]; },
  select() { this.setSelectionRange(0, this.value.length); },
  setRangeText(text, start = this.selectionStart, end = this.selectionEnd) {
    const { value } = this;
    this.value = value.slice(0, start) + text + value.slice(end);
    this.setSelectionRange(start + text.length, start + text.length);
  },
};
const INPUT_TYPES = new Set("button checkbox color date datetime-local email file hidden image month number password radio range reset search submit tel text time url week".split(" "));
const FIXED_VALUES = new Set(["button", "hidden", "image", "reset", "submit", "checkbox", "radio"]);
const groupOf = (el) => {
  const name = host.attr(el[ID], "name") ?? null;
  const all = name === null ? [] : wrapAll(host.find_all(el.getRootNode()[ID], `input[type=radio i][name="${CSS.escape(name)}"]`) ?? []);
  return all.filter((other) => other.form === el.form);
};
const HTMLInputElement = control("HTMLInputElement", "input");
// Libraries look for these on the class itself, and put their own in front of them.
const accessors = (made, members) => {
  for (const [name, member] of Object.entries(Object.getOwnPropertyDescriptors(members))) Object.defineProperty(made.prototype, name, { ...member, configurable: true, enumerable: true });
};
accessors(HTMLInputElement, {
  get value() {
    const { type } = this;
    if (type === "file") return this.files.length ? `C:\\fakepath\\${this.files[0].name}` : "";
    if (FIXED_VALUES.has(type)) return host.attr(this[ID], "value") ?? (type === "checkbox" || type === "radio" ? "on" : "");
    return host.value(this[ID]);
  },
  set value(value) {
    value = value === null || value === undefined ? "" : String(value);
    const { type } = this;
    if (FIXED_VALUES.has(type)) setAttr(this, "value", value);
    else if (type === "file") {
      // Pages empty the field this way. Only the user can put something in it.
      if (value === "") setFiles(this, []);
    } else {
      host.set_value(this[ID], value.replace(/[\r\n]/g, ""), false);
      if (this[KEPT]?.selection) this[KEPT].selection = undefined;
    }
  },
  get checked() { return host.is_checked(this[ID]); },
  set checked(value) { host.set_checked(this[ID], !!value); },
  get type() { const type = (host.attr(this[ID], "type") ?? "text").toLowerCase(); return INPUT_TYPES.has(type) ? type : "text"; },
  set type(value) { setAttr(this, "type", value); },
  get indeterminate() { return this[KEPT]?.indeterminate ?? false; },
  set indeterminate(value) { keep(this, "indeterminate", () => false); this[KEPT].indeterminate = !!value; host.set_indeterminate(this[ID], !!value); },
  get valueAsNumber() { return this.value === "" ? NaN : /date|time|month|week/.test(this.type) ? Date.parse(this.value) : Number(this.value); },
  set valueAsNumber(value) { this.value = Number.isNaN(value) ? "" : value; },
  get valueAsDate() { const time = Date.parse(this.value); return Number.isNaN(time) ? null : new Date(time); },
  set valueAsDate(value) { this.value = value ? value.toISOString().slice(0, 10) : ""; },
});
reflect(HTMLInputElement, "text", "defaultValue=value placeholder accept alt autocomplete pattern min max step dirName formEnctype formMethod formTarget capture");
reflect(HTMLInputElement, "url", "src formAction");
reflect(HTMLInputElement, "flag", "defaultChecked=checked readOnly required multiple formNoValidate");
reflect(HTMLInputElement, "number", "maxLength minLength", -1);
reflect(HTMLInputElement, "number", "size", 20);
hide(HTMLInputElement.prototype, textMembers);
hide(HTMLInputElement.prototype, givenSize);
class FileList {
  #files;
  constructor(files = []) { this.#files = files; Object.assign(this, files); }
  get length() { return this.#files.length; }
  item(index) { return this.#files[index] ?? null; }
  *[Symbol.iterator]() { yield* this.#files; }
}
/** Only holds files, which pages use to change what is in a field. Nothing can be dragged. */
class DataTransfer {
  #files = [];
  constructor() {
    const files = this.#files;
    this.items = {
      add(file) { if (file instanceof File) files.push(file); },
      remove(index) { files.splice(index, 1); },
      clear() { files.length = 0; },
      get length() { return files.length; },
    };
  }
  get files() { return new FileList([...this.#files]); }
  get types() { return this.#files.length ? ["Files"] : []; }
  getData() { return ""; } setData() {} clearData() {} setDragImage() {}
}
expose({ FileList, DataTransfer });
const setFiles = (input, files) => {
  keep(input, "files", () => null);
  input[KEPT].files = new FileList(files);
  host.set_files(input[ID], files.map(fileParts));
};
const fileParts = (file) => [file.name, file.type, file.lastModified, file[BYTES]];
/** The field that the user is choosing files for. Pages often do not keep it themselves. */
let picking = null;
const pickFile = (input) => { picking = input; host.pick_file(input[ID]); };
const step = (el, count) => {
  const size = Number(el.step) || 1, least = parseFloat(el.min), most = parseFloat(el.max);
  let value = (Number(el.value) || 0) + size * count;
  if (value < least) value = least;
  if (value > most) value = most;
  el.value = Number(value.toPrecision(12));
};
hide(HTMLInputElement.prototype, {
  get files() { return this.type === "file" ? keep(this, "files", () => new FileList()) : null; },
  set files(files) { if (this.type === "file" && files instanceof FileList) setFiles(this, [...files]); },
  get list() { const id = OWN.getAttribute.call(this, "list"); return id ? namedNear(this, id) : null; },
  stepUp(count = 1) { step(this, count); }, stepDown(count = 1) { step(this, -count); },
  showPicker() { if (this.type === "file") pickFile(this); },
});
const HTMLTextAreaElement = control("HTMLTextAreaElement", "textarea");
accessors(HTMLTextAreaElement, {
  get value() { return host.value(this[ID]); },
  set value(value) {
    host.set_value(this[ID], value === null || value === undefined ? "" : String(value).replace(/\r\n?/g, "\n"), false);
    if (this[KEPT]?.selection) this[KEPT].selection = undefined;
  },
});
hide(HTMLTextAreaElement.prototype, textMembers);
hide(HTMLTextAreaElement.prototype, { get type() { return "textarea"; }, get textLength() { return this.value.length; }, get defaultValue() { return this.textContent; }, set defaultValue(value) { this.textContent = value; } });
reflect(HTMLTextAreaElement, "text", "placeholder autocomplete wrap dirName");
reflect(HTMLTextAreaElement, "flag", "readOnly required");
reflect(HTMLTextAreaElement, "number", "maxLength minLength", -1);
reflect(HTMLTextAreaElement, "number", "rows", 2);
reflect(HTMLTextAreaElement, "number", "cols", 20);

const HTMLSelectElement = control("HTMLSelectElement", "select");
reflect(HTMLSelectElement, "flag", "multiple required");
reflect(HTMLSelectElement, "number", "size");
reflect(HTMLSelectElement, "text", "autocomplete");
const optionsOf = (select) => wrapAll(host.find_all(select[ID], "option") ?? []);
const chosenOf = (select) => {
  const chosen = new Set(host.chosen(select[ID]));
  return optionsOf(select).filter((option) => chosen.has(option[ID]));
};
const choose = (select, options) => host.set_chosen(select[ID], options.map((option) => option[ID]));
accessors(HTMLSelectElement, {
  get value() { return isEmptied(this) ? "" : chosenOf(this)[0]?.value ?? ""; },
  set value(value) {
    const option = optionsOf(this).find((option) => option.value === String(value));
    this.selectedIndex = option ? option.index : -1;
  },
  get selectedIndex() { return isEmptied(this) ? -1 : optionsOf(this).indexOf(chosenOf(this)[0]); },
  set selectedIndex(index) {
    const option = optionsOf(this)[index];
    keep(this, "isEmpty", () => false);
    this[KEPT].isEmpty = !option;
    choose(this, option ? [option] : []);
  },
  get length() { return optionsOf(this).length; },
  set length(length) {
    const options = optionsOf(this);
    for (const option of options.slice(length)) option.remove();
    for (let i = options.length; i < length; i++) OWN.append.call(this, makeElement("option"));
  },
});
/** A script can take away the choice, which users cannot do. */
const isEmptied = (select) => !!select[KEPT]?.isEmpty;
hide(HTMLSelectElement.prototype, {
  get type() { return this.multiple ? "select-multiple" : "select-one"; },
  get options() {
    return keep(this, "options", () => {
      const list = liveList(HTMLOptionsCollection.prototype, () => optionsOf(this));
      hide(list, { [KEPT]: this });
      return list;
    });
  },
  get selectedOptions() { return fixedList(HTMLCollection.prototype, isEmptied(this) ? [] : chosenOf(this)); },
  item(index) { return optionsOf(this)[index] ?? null; },
  namedItem(name) { return this.options.namedItem(name); },
  add(option, before = null) {
    const place = typeof before === "number" ? optionsOf(this)[before] ?? null : before;
    if (place) place.before(option);
    else OWN.append.call(this, option);
  },
  remove(index) { if (index === undefined) takeOut(this); else optionsOf(this)[index]?.remove(); },
  [Symbol.iterator]() { return optionsOf(this)[Symbol.iterator](); },
  showPicker() {},
});
const HTMLOptionElement = elementKind("HTMLOptionElement", "option");
reflect(HTMLOptionElement, "flag", "disabled defaultSelected=selected");
hide(HTMLOptionElement.prototype, {
  get value() { return host.attr(this[ID], "value") ?? this.text; }, set value(value) { setAttr(this, "value", value); },
  get text() { return this.textContent.trim().replace(/\s+/g, " "); }, set text(value) { this.textContent = value; },
  get label() { return OWN.getAttribute.call(this, "label") || this.text; }, set label(value) { setAttr(this, "label", value); },
  get index() { const select = OWN.closest.call(this, "select"); return select ? optionsOf(select).indexOf(this) : 0; },
  get form() { return OWN.closest.call(this, "select")?.form ?? null; },
  get selected() {
    const select = OWN.closest.call(this, "select");
    return select ? !isEmptied(select) && host.chosen(select[ID]).includes(this[ID]) : this[CHOSEN] ?? OWN.hasAttribute.call(this, "selected");
  },
  set selected(value) {
    const select = OWN.closest.call(this, "select");
    if (!select) {
      this[CHOSEN] = !!value;
      OWN.toggleAttribute.call(this, "selected", !!value);
      return;
    }
    const others = chosenOf(select).filter((option) => option !== this);
    if (select[KEPT]?.isEmpty) select[KEPT].isEmpty = false;
    if (select.multiple) choose(select, optionsOf(select).filter((option) => others.includes(option) || (option === this && value)));
    else if (value) choose(select, [this]);
    else if (!others.length) choose(select, []);
  },
});
oldConstructor("Option", "option", (el, text = "", value, isDefault, isSelected) => {
  if (text !== "") el.textContent = text;
  if (value !== undefined) el.value = value;
  if (isDefault || isSelected) el.setAttribute("selected", "");
});
const HTMLOptGroupElement = elementKind("HTMLOptGroupElement", "optgroup");
reflect(HTMLOptGroupElement, "text", "label");
reflect(HTMLOptGroupElement, "flag", "disabled");
hide(elementKind("HTMLDataListElement", "datalist").prototype, { get options() { return keep(this, "options", () => liveList(HTMLCollection.prototype, () => optionsOf(this))); } });

/** The element with an id that another one means, which has to be in the same tree. */
const namedNear = (el, id) => el.getRootNode().getElementById?.(id) ?? null;
/** Another element that a button is for. Scripts can name one that has no id. */
const TARGETS = Symbol("targets");
const targetOf = (el, name) => {
  const id = el.getAttribute(name), target = el[TARGETS]?.[name];
  return target && id === "" ? target : id ? namedNear(el, id) : null;
};
const setTarget = (el, name, target) => {
  if (!el[TARGETS]) hide(el, { [TARGETS]: {} });
  el[TARGETS][name] = target ?? null;
  if (target) setAttr(el, name, "");
  else removeAttr(el, name);
};
const HTMLButtonElement = control("HTMLButtonElement", "button");
reflect(HTMLButtonElement, "text", "value formEnctype formMethod formTarget popoverTargetAction command");
reflect(HTMLButtonElement, "url", "formAction");
reflect(HTMLButtonElement, "flag", "formNoValidate");
hide(HTMLButtonElement.prototype, {
  get type() { const type = (OWN.getAttribute.call(this, "type") ?? "").toLowerCase(); return ["button", "reset"].includes(type) ? type : "submit"; }, set type(value) { setAttr(this, "type", value); },
  get popoverTargetElement() { return targetOf(this, "popovertarget"); },
  set popoverTargetElement(el) { setTarget(this, "popovertarget", el); },
  get commandForElement() { return targetOf(this, "commandfor"); },
  set commandForElement(el) { setTarget(this, "commandfor", el); },
});
const HTMLFieldSetElement = control("HTMLFieldSetElement", "fieldset");
hide(HTMLFieldSetElement.prototype, { get type() { return "fieldset"; }, get elements() { return keep(this, "elements", () => liveList(HTMLFormControlsCollection.prototype, () => {
  const listed = "button,fieldset,input,object,output,select,textarea";
  if (!fields.size) return wrapAll(host.find_all(this[ID], listed) ?? []);
  return wrapAll(host.find_all(this[ID], "*") ?? []).filter((el) => isField(el) || OWN.matches.call(el, listed));
})); } });
const HTMLOutputElement = control("HTMLOutputElement", "output");
hide(HTMLOutputElement.prototype, { get type() { return "output"; }, get value() { return this.textContent; }, set value(value) { this.textContent = value; }, get defaultValue() { return this.textContent; } });
reflect(HTMLOutputElement, "tokens", "htmlFor=for");
const LABELED = "button,input:not([type=hidden i]),meter,output,progress,select,textarea";
const canHaveLabel = (el) => isField(el) || OWN.matches.call(el, LABELED);
const HTMLLabelElement = elementKind("HTMLLabelElement", "label");
reflect(HTMLLabelElement, "text", "htmlFor=for");
hide(HTMLLabelElement.prototype, {
  get control() {
    const id = OWN.getAttribute.call(this, "for");
    if (id !== null) {
      const el = namedNear(this, id);
      return el && canHaveLabel(el) ? el : null;
    }
    return wrapAll(host.find_all(this[ID], fields.size ? "*" : LABELED) ?? []).find(canHaveLabel) ?? null;
  },
  get form() { const { control } = this; return control && wrap(host.form(control[ID])); },
});
hide(elementKind("HTMLLegendElement", "legend").prototype, { get form() { return OWN.closest.call(this, "form"); } });
const decimals = (made, names, fallback) => {
  for (const name of names) {
    Object.defineProperty(made.prototype, name, {
      configurable: true, enumerable: true,
      get() { const value = parseFloat(OWN.getAttribute.call(this, name)); return Number.isNaN(value) ? fallback : value; },
      set(value) { setAttr(this, name, value); },
    });
  }
};
decimals(elementKind("HTMLProgressElement", "progress"), ["max"], 1);
decimals(classes.get("progress"), ["value"], 0);
hide(classes.get("progress").prototype, { get position() { return OWN.hasAttribute.call(this, "value") ? this.value / this.max : -1; } });
decimals(elementKind("HTMLMeterElement", "meter"), ["value", "min", "low"], 0);
decimals(classes.get("meter"), ["max", "high", "optimum"], 1);
for (const name of ["progress", "meter"]) Object.defineProperty(classes.get(name).prototype, "labels", Object.getOwnPropertyDescriptor(controlMembers, "labels"));

// === What clicks do ===
const isBox = (el) => el[NAME] === "input" && (el.type === "checkbox" || el.type === "radio");
/** Whether clicking an element does something on its own. */
const isActive = (el) => {
  if (el[KIND] !== 1) return false;
  switch (el[NAME]) {
    case "a": case "area": return el.hasAttribute("href") || el.hasAttribute("xlink:href");
    case "button": case "input": return !host.is_disabled(el[ID]);
    case "label": return true;
    case "summary": return el.parentElement?.[NAME] === "details";
    default: return false;
  }
};
const beforeClick = (el) => {
  if (!isBox(el)) return null;
  const wasChecked = el.checked, others = el.type === "radio" ? groupOf(el).filter((other) => other.checked) : [];
  // Not through the property, because libraries watch that to tell the user from a script.
  host.set_checked(el[ID], el.type === "radio" || !wasChecked);
  if (el[KEPT]?.indeterminate) el.indeterminate = false;
  return () => {
    host.set_checked(el[ID], wasChecked);
    for (const other of others) host.set_checked(other[ID], true);
  };
};
const afterClick = (el, target, event) => {
  const name = el[NAME];
  if (isBox(el)) {
    if (!el.isConnected) return;
    host.leave_controls([el[ID]]);
    dispatch(el, new Event("input", { bubbles: true, composed: true }));
    dispatch(el, new Event("change", { bubbles: true }));
  } else if (name === "a" || name === "area") {
    if (el[SPACE] === HTML) followLink(el, el.href);
    else followLink(el, address(el.getAttribute("href") ?? el.getAttribute("xlink:href")));
  } else if (name === "summary") el.parentElement.toggleAttribute("open");
  else if (name === "label") {
    const { control } = el;
    // A click on the control inside a label already did what it should.
    const inner = target.closest?.("a[href],button,input,select,textarea");
    if (!control || pathOf(target).includes(control) || (inner && el.contains(inner))) return;
    HTMLElement.prototype.click.call(control);
    if (event.isTrusted) goTo(control);
  } else {
    const other = targetOf(el, "popovertarget");
    if (other?.popover !== null && other) {
      const action = el.getAttribute("popovertargetaction");
      togglePopover(other, action === "show" ? true : action === "hide" ? false : undefined);
      return;
    }
    const commanded = el.hasAttribute("command") ? targetOf(el, "commandfor") : null;
    if (commanded) {
      const command = el.getAttribute("command");
      if (command === "show-modal") commanded.showModal?.();
      else if (command === "close" || command === "request-close") commanded.close?.();
      else if (command.endsWith("-popover")) togglePopover(commanded, command[0] === "s" ? true : command[0] === "h" ? false : undefined);
      else dispatch(commanded, Object.assign(new Event("command"), { command, source: el }));
      return;
    }
    const { form, type } = el;
    if (name === "input" && type === "file") return pickFile(el);
    if (!form) return;
    if (type === "submit" || type === "image") submitForm(form, el);
    else if (type === "reset") form.reset();
  }
};
