// === Styles ===
class CSSStyleDeclaration {
  constructor() { illegal(); }
  get cssText() { const { el, isFixed } = this[STATE]; return isFixed ? "" : host.style_text(el[ID]); }
  set cssText(text) { const { el, isFixed } = this[STATE]; if (!isFixed) setAttr(el, "style", text); }
  get length() { return this[STATE].isFixed ? host.style_names().length : namesIn(this).length; }
  get parentRule() { return null; }
  item(index) { return (this[STATE].isFixed ? host.style_names() : namesIn(this))[index] ?? ""; }
  getPropertyValue(name) { return readStyle(this, dashed(name)); }
  getPropertyPriority(name) {
    const { el, isFixed } = this[STATE];
    return !isFixed && new RegExp(`(^|;)\\s*${CSS.escape(dashed(name))}\\s*:[^;]*!\\s*important`).test(host.style_text(el[ID])) ? "important" : "";
  }
  setProperty(name, value, priority = "") { writeStyle(this, dashed(name), value, String(priority).toLowerCase() === "important"); }
  removeProperty(name) { const old = this.getPropertyValue(name); writeStyle(this, dashed(name), "", false); return old; }
  *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this.item(i); }
}
const namesIn = (style) => host.style_text(style[STATE].el[ID]).split(/;(?![^(]*\))/).map((part) => part.split(":")[0].trim()).filter(Boolean);
const dashed = (name) => {
  name = String(name);
  return name.startsWith("--") ? name : name.toLowerCase();
};
const readStyle = (style, name) => {
  const { el, part, isFixed } = style[STATE];
  return (isFixed ? host.computed(el[ID], part, name) : host.style(el[ID], name)) ?? "";
};
const writeStyle = (style, name, value, isImportant = false) => {
  const { el, isFixed } = style[STATE];
  if (isFixed) return;
  const oldValue = watchers.size ? host.attr(el[ID], "style") ?? null : null;
  host.set_style(el[ID], name, value === null || value === undefined ? "" : String(value), isImportant);
  attrVersion++;
  if (watchers.size && oldValue !== (host.attr(el[ID], "style") ?? null)) record("attributes", el, { attributeName: "style", oldValue });
};
const SHORT_NAMES = "all animation background border border-block border-block-end border-block-start border-bottom border-color border-image border-inline border-inline-end border-inline-start border-left border-radius border-right border-style border-top border-width column-rule columns contain-intrinsic-size container flex flex-flow font font-variant gap grid grid-area grid-column grid-row grid-template inset inset-block inset-inline list-style margin margin-block margin-inline mask offset outline overflow overscroll-behavior padding padding-block padding-inline place-content place-items place-self scroll-margin scroll-padding text-decoration text-emphasis transition".split(" ");
for (const name of new Set([...host.style_names(), ...SHORT_NAMES])) {
  if (name.startsWith("--")) continue;
  const access = { configurable: true, enumerable: true, get() { return readStyle(this, name); }, set(value) { writeStyle(this, name, value); } };
  const camel = name.replace(/^-/, "").replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
  Object.defineProperty(CSSStyleDeclaration.prototype, name === "float" ? "cssFloat" : name.startsWith("-webkit-") ? "webkit" + camel.slice(6) : camel, access);
  if (name.includes("-") || name === "float") Object.defineProperty(CSSStyleDeclaration.prototype, name, { ...access, enumerable: false });
}
const styleOf = (el) => hide(Object.create(CSSStyleDeclaration.prototype), { [STATE]: { el, part: "", isFixed: false } });
expose({
  CSSStyleDeclaration,
  getComputedStyle: function getComputedStyle(el, part) {
    if (!isNode(el) || el[KIND] !== 1) throw new TypeError("This is not an element");
    return hide(Object.create(CSSStyleDeclaration.prototype), { [STATE]: { el, part: part ? String(part) : "", isFixed: true } });
  },
});

// === Stylesheets ===
class CSSRule { constructor() { illegal(); } get type() { return RULE_TYPES[this.constructor.name] ?? 0; } get parentRule() { return null; } get parentStyleSheet() { return this[STATE].sheet; } get cssText() { return this[STATE].text; } }
const RULE_TYPES = { CSSStyleRule: 1, CSSImportRule: 3, CSSMediaRule: 4, CSSFontFaceRule: 5, CSSKeyframesRule: 7, CSSSupportsRule: 12 };
class CSSStyleRule extends CSSRule {
  get selectorText() { return this.cssText.split("{")[0].trim(); }
  get style() {
    const el = makeElement("div");
    host.set_attr(el[ID], "style", this.cssText.slice(this.cssText.indexOf("{") + 1, this.cssText.lastIndexOf("}")));
    return styleOf(el);
  }
}
class CSSGroupingRule extends CSSRule {
  /** Copies of the rules inside. Changes to them do nothing. */
  get cssRules() {
    const { sheet, text } = this[STATE], rules = [];
    let start = text.indexOf("{") + 1, depth = 0;
    for (const { 0: brace, index } of text.slice(0, text.lastIndexOf("}")).matchAll(/"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[{}]/g)) {
      if (index < start || brace.length > 1) continue;
      depth += brace === "{" ? 1 : -1;
      if (depth) continue;
      const rule = text.slice(start, index + 1).trim();
      const kind = rule.startsWith("@") ? kindsOfRules.find(([name]) => rule.startsWith(name))?.[1] : "CSSStyleRule";
      rules.push(hide(Object.create((ruleClasses[kind] ?? CSSRule).prototype), { [STATE]: { sheet, text: rule } }));
      start = index + 1;
    }
    return rules;
  }
}
const kindsOfRules = [["@media", "CSSMediaRule"], ["@supports", "CSSSupportsRule"], ["@container", "CSSContainerRule"], ["@layer", "CSSLayerBlockRule"]];
class CSSMediaRule extends CSSGroupingRule { get conditionText() { return this.cssText.replace(/^@media\s*/, "").split("{")[0].trim(); } }
const ruleClasses = { CSSStyleRule, CSSMediaRule };
for (const name of ["CSSImportRule", "CSSFontFaceRule", "CSSKeyframesRule", "CSSKeyframeRule", "CSSSupportsRule", "CSSLayerBlockRule", "CSSLayerStatementRule", "CSSContainerRule", "CSSPropertyRule", "CSSNamespaceRule", "CSSPageRule"]) ruleClasses[name] = { [name]: class extends CSSGroupingRule {} }[name];
class StyleSheet {}
/** Either the styles of an element in the page, or ones that a script has made. */
class CSSStyleSheet extends StyleSheet {
  constructor(options = {}) { super(); hide(this, { [STATE]: { owner: null, rules: [], users: new Map(), media: options.media ?? "" } }); }
  get ownerNode() { return this[STATE].owner; }
  get ownerRule() { return null; }
  get parentStyleSheet() { return null; }
  get href() { const { owner } = this[STATE]; return owner?.[NAME] === "link" ? owner.href : null; }
  get type() { return "text/css"; }
  get title() { return this[STATE].owner?.title || null; }
  get media() { const { owner, media } = this[STATE]; return { mediaText: owner ? owner.media : String(media), length: 0 }; }
  get disabled() { return this[STATE].owner?.disabled ?? !!this[STATE].isOff; }
  set disabled(value) { const state = this[STATE]; if (state.owner) state.owner.disabled = value; else { state.isOff = !!value; showSheet(this); } }
  get cssRules() {
    const { owner } = this[STATE], list = [];
    if (owner && owner[NAME] === "link" && new URL(owner.href).origin !== g.origin) throw new DOMException("The styles are from another site", "SecurityError");
    // Pages mostly ask how many there are, so look at a rule only when it is needed.
    const count = owner ? host.rule_count(owner[ID]) ?? 0 : this[STATE].rules.length;
    const target = hide(Object.create(CSSRuleList.prototype), { length: count, item: (index) => ruleAt(this, index) });
    return new Proxy(target, { get: (target, key) => (indexOf(key) >= 0 ? ruleAt(this, indexOf(key)) ?? undefined : target[key]) });
  }
  get rules() { return this.cssRules; }
  insertRule(rule, index = 0) {
    const { owner, rules } = this[STATE];
    if (owner) {
      if (!host.insert_rule(owner[ID], String(rule), index)) throw new DOMException(`The rule is not valid: ${String(rule).slice(0, 100)}`, "SyntaxError");
    } else {
      rules.splice(index, 0, String(rule));
      showSheet(this);
    }
    return index;
  }
  deleteRule(index) {
    const { owner, rules } = this[STATE];
    if (owner ? !host.delete_rule(owner[ID], index) : index >= rules.length) throw new DOMException("There is no such rule", "IndexSizeError");
    if (!owner) { rules.splice(index, 1); showSheet(this); }
  }
  addRule(selector, style, index = this.cssRules.length) { this.insertRule(`${selector} {${style}}`, index); return -1; }
  removeRule(index = 0) { this.deleteRule(index); }
  replaceSync(text) { this[STATE].rules = [String(text)]; showSheet(this); }
  replace(text) { this.replaceSync(text); return Promise.resolve(this); }
}
class CSSRuleList { constructor() { illegal(); } *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this.item(i); } }
const ruleAt = (sheet, index) => {
  const { owner, rules } = sheet[STATE];
  const [kind, text] = owner ? host.rule(owner[ID], index) ?? [] : rules[index] === undefined ? [] : ["CSSStyleRule", rules[index]];
  return kind ? hide(Object.create((ruleClasses[kind] ?? CSSRule).prototype), { [STATE]: { sheet, text } }) : null;
};
const sheetOf = (el) => hide(Object.create(CSSStyleSheet.prototype), { [STATE]: { owner: el, rules: [], users: new Map(), media: "" } });
expose({ StyleSheet, CSSStyleSheet, CSSRule, CSSGroupingRule, CSSRuleList, ...ruleClasses, StyleSheetList: emptyClass("StyleSheetList"), MediaList: emptyClass("MediaList") });

const SLOTTED_STYLE = /(^|[{},;])\s*([^{},;]*?)::slotted\(((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\)/g;
/** Makes styles only apply inside one kind of shadow tree, which they are not aware of. */
const scoped = (text, name) => {
  text = text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/@(import|charset)[^;]*;/g, "");
  // The end is always true. It is there because a selector without `&` would only be about what is inside.
  const owner = `[ocelot-host~="${name}"]:where(&, *)`;
  text = text.replace(/:host-context\(([^()]*)\)/g, `:is($1) ${owner}`).replace(/:host\(((?:[^()]|\([^()]*\))*)\)/g, `:is($1)${owner}`).replace(/:host\b/g, owner);
  // This is about what is in the component, which is not in its shadow tree here.
  text = text.replace(SLOTTED_STYLE, (all, start, slot, what) => {
    const place = /\[\s*name\s*=\s*["']?([^"'\]]+)["']?\s*\]/.exec(slot)?.[1];
    const isPart = place ? `[slot="${place}"]` : /^slot:not\(\[name\]\)$/.test(slot) ? ":not([slot])" : "";
    return `${start}${owner} > :is(${what})${isPart}:not(ocelot-shadow)`;
  });
  return `[ocelot-shadow~="${name}"] {\n${text}\n}`;
};
const shadowStyles = new Map();
/** Shows styles in a shadow tree. Many components of the same kind share them. */
const addShadowStyle = (root, text) => {
  if (!text.trim()) return;
  let known = shadowStyles.get(text);
  if (!known) {
    known = { name: `s${shadowStyles.size + 1}` };
    shadowStyles.set(text, known);
    const el = makeElement("style");
    host.set_text(el[ID], scoped(text, known.name));
    host.hide(el[ID]);
    host.insert((document.head ?? document.documentElement)[ID], [el[ID]], 0);
  }
  for (const [id, mark] of [[root[ID], "ocelot-shadow"], [root[SHADOW_HOST][ID], "ocelot-host"]]) {
    const names = (host.attr(id, mark) ?? "").split(" ");
    if (!names.includes(known.name)) host.set_attr(id, mark, [...names, known.name].join(" ").trim());
  }
};
const setShadowSheets = (root, sheets) => {
  for (const sheet of sheets) {
    sheet[STATE].users.set(root, true);
    addShadowStyle(root, sheet[STATE].rules.join("\n"));
  }
};
/** Limits a style element to the shadow tree that it is in. */
const scopeStyle = (el) => {
  const root = el.getRootNode();
  if (!root[SHADOW_HOST]) return;
  const text = host.text(el[ID]);
  addShadowStyle(root, text);
  // What is left has no effect, but the script that made it still finds it.
  host.set_text(el[ID], "");
};
/** Puts what a script has made into the page. */
const showSheet = (sheet) => {
  const { rules, users, isOff } = sheet[STATE];
  const text = isOff ? "" : rules.join("\n");
  for (const [user, el] of users) {
    if (user === document) host.set_text(el[ID], text);
    else addShadowStyle(user, text);
  }
};
let adopted = [];
const adopt = (sheets) => {
  sheets = [...sheets];
  for (const sheet of adopted) {
    if (sheets.includes(sheet)) continue;
    host.remove(sheet[STATE].users.get(document)[ID]);
    sheet[STATE].users.delete(document);
  }
  for (const sheet of sheets) {
    if (!(sheet instanceof CSSStyleSheet)) throw new TypeError("This is not a stylesheet");
    if (sheet[STATE].users.has(document)) continue;
    const el = makeElement("style");
    sheet[STATE].users.set(document, el);
    host.hide(el[ID]);
    showSheet(sheet);
    host.insert((document.head ?? document.documentElement)[ID], [el[ID]], 0);
  }
  adopted = sheets;
};

const CSS = {
  escape(text) {
    text = String(text);
    let out = "";
    for (let i = 0; i < text.length; i++) {
      const code = text.charCodeAt(i), letter = text[i];
      if (code === 0) out += "\ufffd";
      else if (code < 32 || code === 127 || (code >= 48 && code <= 57 && (i === 0 || (i === 1 && text[0] === "-")))) out += `\\${code.toString(16)} `;
      else if (i === 0 && letter === "-" && text.length === 1) out += "\\-";
      else out += code >= 128 || /[\w-]/.test(letter) ? letter : `\\${letter}`;
    }
    return out;
  },
  supports(name, value) { return host.supports(value === undefined ? String(name) : `(${name}: ${value})`); },
  registerProperty() {},
};
for (const unit of ["px", "em", "rem", "percent", "number", "vh", "vw", "deg", "s", "ms"]) CSS[unit] = (value) => ({ value, unit, toString: () => `${value}${unit === "percent" ? "%" : unit === "number" ? "" : unit}` });
class FontFace {
  constructor(family, source, options = {}) { Object.assign(this, { family, status: "loaded", style: "normal", weight: "normal", ...options }); this.loaded = Promise.resolve(this); }
  load() { return this.loaded; }
}
class Animation extends EventTarget {
  constructor() { super(); Object.assign(this, { playState: "finished", currentTime: 0, startTime: 0, playbackRate: 1, effect: null, id: "" }); this.finished = this.ready = Promise.resolve(this); }
  play() {} pause() {} cancel() {} finish() {} reverse() {} commitStyles() {} persist() {} updatePlaybackRate() {}
}
// There is no time for anything to move here, so everything has ended from the start.
handlers(Animation.prototype, ["cancel", "remove"]);
Object.defineProperty(Animation.prototype, "onfinish", { configurable: true, get() { return null; }, set(callback) { if (typeof callback === "function") later(() => callback.call(this, new Event("finish"))); } });
hide(Animation.prototype, { addEventListener(type, callback, options) { if (type === "finish") later(() => callback.call?.(this, new Event("finish"))); else EventTarget.prototype.addEventListener.call(this, type, callback, options); } });
expose({ CSS, FontFace, Animation, KeyframeEffect: class KeyframeEffect {}, AnimationEffect: class AnimationEffect {}, DocumentTimeline: class DocumentTimeline {} });

// === Questions about the screen ===
class MediaQueryList extends EventTarget {
  constructor() { super(); }
  get media() { return this[STATE].media; }
  get matches() { return host.media(this[STATE].media); }
  addListener(callback) { this.addEventListener("change", callback); }
  removeListener(callback) { this.removeEventListener("change", callback); }
}
handlers(MediaQueryList.prototype, ["change"]);
/** The ones that scripts wait for changes of. */
const queries = new Set();
hide(MediaQueryList.prototype, {
  addEventListener(...args) { queries.add(this); EventTarget.prototype.addEventListener.apply(this, args); },
});
const checkQueries = () => {
  for (const query of queries) {
    const { matches, media } = query;
    if (matches === query[STATE].before) continue;
    query[STATE].before = matches;
    dispatch(query, new MediaQueryListEvent("change", { matches, media }));
  }
};
expose({
  MediaQueryList,
  matchMedia: function matchMedia(media) {
    media = String(media);
    return hide(new MediaQueryList(), { [STATE]: { media, before: host.media(media) } });
  },
});
