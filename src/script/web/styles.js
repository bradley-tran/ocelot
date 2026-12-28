// === Styles ===
/** The styles that an element has in its `style` */
class OwnStyles {
  constructor(el) { this.el = el; }
  text() { return host.style_text(this.el[ID]); }
  setText(text) { setAttr(this.el, "style", text); }
  names() { return this.text().split(/;(?![^(]*\))/).map((part) => part.split(":")[0].trim()).filter(Boolean); }
  get(name) { return host.style(this.el[ID], name); }
  isImportant(name) { return new RegExp(`(^|;)\\s*${CSS.escape(name)}\\s*:[^;]*!\\s*important`).test(this.text()); }
  set(name, value, isImportant) {
    const id = this.el[ID], oldValue = watchers.size ? host.attr(id, "style") ?? null : null;
    host.set_style(id, name, value, isImportant);
    attrVersion++;
    if (watchers.size && oldValue !== (host.attr(id, "style") ?? null)) record("attributes", this.el, { attributeName: "style", oldValue });
  }
}
/** The styles that an element has in the end. Nothing can change them. */
class FinalStyles {
  constructor(el, part) { this.el = el; this.part = part; }
  text() { return ""; }
  setText() {}
  names() { return host.style_names(); }
  get(name) { return host.computed(this.el[ID], this.part, name); }
  isImportant() { return false; }
  set() {}
}
/** The styles that are in a rule of a stylesheet */
class RuleStyles {
  constructor(rule) { this.rule = rule; }
  text() { return host.rule_styles(...whereIs(this.rule)) ?? ""; }
  setText(text) { host.set_rule_styles(...whereIs(this.rule), text); }
  names() { return host.rule_style_names(...whereIs(this.rule)) ?? []; }
  get(name) { return host.rule_style(...whereIs(this.rule), name); }
  isImportant(name) { return host.is_rule_style_important(...whereIs(this.rule), name); }
  set(name, value, isImportant) { host.set_rule_style(...whereIs(this.rule), name, value, isImportant); }
}
class CSSStyleDeclaration {
  constructor() { illegal(); }
  get cssText() { return this[STATE].text(); }
  set cssText(text) { this[STATE].setText(String(text)); }
  get length() { return this[STATE].names().length; }
  get parentRule() { return this[STATE].rule ?? null; }
  item(index) { return this[STATE].names()[index] ?? ""; }
  getPropertyValue(name) { return this[STATE].get(dashed(name)) ?? ""; }
  getPropertyPriority(name) { return this[STATE].isImportant(dashed(name)) ? "important" : ""; }
  setProperty(name, value, priority = "") { this[STATE].set(dashed(name), String(value ?? ""), String(priority).toLowerCase() === "important"); }
  removeProperty(name) { const old = this.getPropertyValue(name); this.setProperty(name, ""); return old; }
  *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this.item(i); }
}
const dashed = (name) => {
  name = String(name);
  return name.startsWith("--") ? name : name.toLowerCase();
};
const SHORT_NAMES = "all animation background border border-block border-block-end border-block-start border-bottom border-color border-image border-inline border-inline-end border-inline-start border-left border-radius border-right border-style border-top border-width column-rule columns contain-intrinsic-size container flex flex-flow font font-variant gap grid grid-area grid-column grid-row grid-template inset inset-block inset-inline list-style margin margin-block margin-inline mask offset outline overflow overscroll-behavior padding padding-block padding-inline place-content place-items place-self scroll-margin scroll-padding text-decoration text-emphasis transition".split(" ");
for (const name of new Set([...host.style_names(), ...SHORT_NAMES])) {
  if (name.startsWith("--")) continue;
  const access = { configurable: true, enumerable: true, get() { return this[STATE].get(name) ?? ""; }, set(value) { this[STATE].set(name, String(value ?? ""), false); } };
  const camel = name.replace(/^-/, "").replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
  Object.defineProperty(CSSStyleDeclaration.prototype, name === "float" ? "cssFloat" : name.startsWith("-webkit-") ? "webkit" + camel.slice(6) : camel, access);
  if (name.includes("-") || name === "float") Object.defineProperty(CSSStyleDeclaration.prototype, name, { ...access, enumerable: false });
}
const showStyles = (styles) => hide(Object.create(CSSStyleDeclaration.prototype), { [STATE]: styles });
expose({
  CSSStyleDeclaration,
  getComputedStyle: function getComputedStyle(el, part) {
    if (!isNode(el) || el[KIND] !== 1) throw new TypeError("This is not an element");
    return showStyles(new FinalStyles(el, part ? String(part) : ""));
  },
});

// === Stylesheets ===
// A stylesheet and a rule with rules inside have the same state: the rules that scripts have asked for, by their
// numbers. Scripts get the same object for a rule each time, also after others were added before it.
/** Where a rule is: the stylesheet, and its number there. It is several numbers if it is in other rules. */
const whereIs = (item) => {
  const path = [];
  for (; item[STATE].holder; item = item[STATE].holder) path.unshift(item[STATE].index);
  return [item[STATE].sheet, path];
};
const ruleAt = (holder, index) => {
  const { rules } = holder[STATE];
  if (rules.has(index)) return rules.get(index);
  const [sheet, path] = whereIs(holder), kind = host.rule_kind(sheet, [...path, index]);
  if (!kind) return null;
  const rule = hide(Object.create((ruleClasses[kind] ?? CSSRule).prototype), { [STATE]: { holder, index, rules: new Map() } });
  rules.set(index, rule);
  return rule;
};
const countRules = (holder) => host.rule_count(...whereIs(holder)) ?? 0;
/** Lets a rule go on without its stylesheet, as others may still hold it. */
const loosen = (rule, text) => {
  const sheet = host.make_stylesheet();
  // This would load the other stylesheet again.
  if (!(rule instanceof ruleClasses.CSSImportRule)) host.replace_stylesheet(sheet, text);
  Object.assign(rule[STATE], { holder: { [STATE]: { sheet, rules: new Map([[0, rule]]) } }, index: 0 });
};
const insertRule = (holder, text, index) => {
  index >>>= 0;
  const problem = host.insert_rule(...whereIs(holder), text, index);
  if (problem) throw new DOMException(`The rule cannot be added at ${index}: ${text.slice(0, 100)}`, problem);
  if (holder[STATE].rules.size && index < countRules(holder) - 1) moveRules(holder, index, 1);
  return index;
};
const deleteRule = (holder, index) => {
  index >>>= 0;
  const { rules } = holder[STATE], gone = rules.get(index), text = gone?.cssText;
  const problem = host.delete_rule(...whereIs(holder), index);
  if (problem) throw new DOMException(`There is no rule ${index}, or it has to stay`, problem);
  if (gone) loosen(gone, text);
  rules.delete(index);
  if (rules.size) moveRules(holder, index, -1);
};
/** Follows the rules that have another number now. */
const moveRules = ({ [STATE]: { rules } }, from, by) => {
  const known = [...rules.values()];
  rules.clear();
  for (const rule of known) {
    const own = rule[STATE];
    if (own.index >= from) own.index += by;
    rules.set(own.index, rule);
  }
};

class CSSRuleList {
  constructor() { illegal(); }
  get length() { return countRules(this[KEPT]); }
  item(index) { return ruleAt(this[KEPT], index >>> 0); }
  *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this.item(i); }
}
// Pages mostly ask how many there are, so look at a rule only when it is needed.
const ruleMembers = { ...liveMembers, get: (target, key) => (indexOf(key) >= 0 ? ruleAt(target[KEPT], indexOf(key)) ?? undefined : target[key]) };
const rulesIn = (holder) => (holder[STATE].list ??= new Proxy(hide(Object.create(CSSRuleList.prototype), { [KEPT]: holder, [LIST]() { return [...this]; } }), ruleMembers));

/** The screens that a stylesheet or a rule is for. Scripts can change them. */
class MediaList {
  constructor() { illegal(); }
  get mediaText() { return this[KEPT].read(); }
  set mediaText(text) { this[KEPT].write(String(text)); }
  appendMedium(medium) { this.mediaText = [...this[LIST]().filter((known) => known !== String(medium)), medium].join(", "); }
  deleteMedium(medium) {
    const left = this[LIST]().filter((known) => known !== String(medium));
    if (left.length === this.length) throw new DOMException(`It is not for ${medium}`, "NotFoundError");
    this.mediaText = left.join(", ");
  }
  toString() { return this.mediaText; }
}
hide(MediaList.prototype, listMembers);
const mediaOf = (item, read, write) => (item[STATE].media ??= new Proxy(hide(Object.create(MediaList.prototype), { [KEPT]: { read, write }, [LIST]: () => read().split(/,\s*/).filter(Boolean) }), liveMembers));

const RULE_KINDS = { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, KEYFRAMES_RULE: 7, KEYFRAME_RULE: 8, MARGIN_RULE: 9, NAMESPACE_RULE: 10, COUNTER_STYLE_RULE: 11, SUPPORTS_RULE: 12, FONT_FEATURE_VALUES_RULE: 14 };
class CSSRule {
  constructor() { illegal(); }
  get type() { return RULE_KINDS[this.constructor.name.slice(3).replace(/\B[A-Z]/g, "_$&").toUpperCase()] ?? 0; }
  get parentRule() { const { holder } = this[STATE]; return holder instanceof CSSRule ? holder : null; }
  get parentStyleSheet() {
    let { holder } = this[STATE];
    while (holder instanceof CSSRule) ({ holder } = holder[STATE]);
    return holder instanceof CSSStyleSheet ? holder : null;
  }
  get cssText() { return host.rule_text(...whereIs(this)) ?? ""; }
  set cssText(_) {}
}
hide(CSSRule, RULE_KINDS);
hide(CSSRule.prototype, RULE_KINDS);
const withFacts = (made, ...names) => {
  for (const name of names) Object.defineProperty(made.prototype, name, { configurable: true, enumerable: true, get() { return host.rule_fact(...whereIs(this), name) ?? ""; } });
  return made;
};
const withStyles = (made) => {
  Object.defineProperty(made.prototype, "style", { configurable: true, enumerable: true, get() { return (this[STATE].style ??= showStyles(new RuleStyles(this))); }, set(text) { this.style.cssText = text; } });
  return made;
};
class CSSGroupingRule extends CSSRule {
  get cssRules() { return rulesIn(this); }
  insertRule(rule, index = 0) { return insertRule(this, String(rule), index); }
  deleteRule(index) { deleteRule(this, index); }
}
class CSSStyleRule extends CSSGroupingRule {
  get selectorText() { return host.rule_fact(...whereIs(this), "selectorText") ?? ""; }
  set selectorText(text) { host.set_rule_selector(...whereIs(this), String(text)); }
}
class CSSConditionRule extends CSSGroupingRule {}
class CSSMediaRule extends CSSConditionRule {
  get media() { return mediaOf(this, () => this.conditionText, (text) => host.set_rule_media(...whereIs(this), text)); }
  set media(text) { this.media.mediaText = text; }
}
const stepName = (text) => String(text).toLowerCase().replace(/\bfrom\b/g, "0%").replace(/\bto\b/g, "100%").replace(/\s*,\s*/g, ", ").trim();
class CSSKeyframesRule extends CSSRule {
  get cssRules() { return rulesIn(this); }
  get length() { return countRules(this); }
  appendRule(rule) { insertRule(this, String(rule), this.length); }
  findRule(key) { return [...this.cssRules].findLast((rule) => rule.keyText === stepName(key)) ?? null; }
  deleteRule(key) { const gone = this.findRule(key); if (gone) deleteRule(this, gone[STATE].index); }
}
const ruleClasses = { CSSStyleRule: withStyles(CSSStyleRule), CSSMediaRule, CSSKeyframesRule: withFacts(CSSKeyframesRule, "name") };
withFacts(CSSConditionRule, "conditionText");
for (const name of ["CSSSupportsRule", "CSSContainerRule"]) ruleClasses[name] = { [name]: class extends CSSConditionRule {} }[name];
for (const [name, ...facts] of [["CSSLayerBlockRule", "name"], ["CSSPageRule", "selectorText"], ["CSSScopeRule"], ["CSSStartingStyleRule"]]) ruleClasses[name] = withFacts({ [name]: class extends CSSGroupingRule {} }[name], ...facts);
for (const [name, ...facts] of [["CSSImportRule", "href"], ["CSSFontFaceRule"], ["CSSKeyframeRule", "keyText"], ["CSSNestedDeclarations"], ["CSSPropertyRule", "name", "syntax", "initialValue"], ["CSSNamespaceRule", "namespaceURI", "prefix"]]) ruleClasses[name] = withFacts({ [name]: class extends CSSRule {} }[name], ...facts);
for (const [name, ...facts] of [["CSSCounterStyleRule", "name", "system", "negative", "prefix", "suffix", "range", "pad", "fallback", "symbols", "additiveSymbols", "speakAs"], ["CSSFontFeatureValuesRule", "fontFamily"], ["CSSFontPaletteValuesRule", "name", "fontFamily", "basePalette", "overrideColors"], ["CSSMarginRule", "name"], ["CSSPositionTryRule", "name"], ["CSSViewTransitionRule", "navigation"]]) ruleClasses[name] = withFacts({ [name]: class extends CSSRule {} }[name], ...facts);
for (const name of ["CSSFontFaceRule", "CSSKeyframeRule", "CSSMarginRule", "CSSNestedDeclarations", "CSSPageRule", "CSSPositionTryRule"]) withStyles(ruleClasses[name]);
hide(ruleClasses.CSSScopeRule.prototype, { get start() { return host.rule_fact(...whereIs(this), "start") ?? null; }, get end() { return host.rule_fact(...whereIs(this), "end") ?? null; } });
hide(ruleClasses.CSSViewTransitionRule.prototype, { get types() { return (host.rule_fact(...whereIs(this), "types") ?? "").split(" ").filter((type) => type && type !== "none"); } });
hide(ruleClasses.CSSPropertyRule.prototype, { get inherits() { return host.rule_fact(...whereIs(this), "inherits") === "true"; } });
hide(ruleClasses.CSSImportRule.prototype, { get media() { return mediaOf(this, () => host.rule_fact(...whereIs(this), "media") ?? "", () => {}); } });
ruleClasses.CSSLayerStatementRule = class CSSLayerStatementRule extends CSSRule { get nameList() { return (host.rule_fact(...whereIs(this), "nameList") ?? "").split(", ").filter(Boolean); } };

class StyleSheet {}
/** Either the styles of an element in the page, or ones that a script has made. */
class CSSStyleSheet extends StyleSheet {
  constructor(options) {
    super();
    const { media = "", disabled = false } = options ?? {};
    hide(this, { [STATE]: { sheet: host.make_stylesheet(), rules: new Map() } });
    if (String(media)) this.media = media;
    if (disabled) this.disabled = true;
  }
  get ownerNode() { const { sheet, owner } = this[STATE]; return owner && host.is_stylesheet_of(owner[ID], sheet) ? owner : null; }
  get ownerRule() { return null; }
  get parentStyleSheet() { return null; }
  get href() { const { owner } = this[STATE]; return owner?.[NAME] === "link" ? owner.href : null; }
  get type() { return "text/css"; }
  get title() { return this[STATE].owner?.title || null; }
  get media() { const { sheet } = this[STATE]; return mediaOf(this, () => host.stylesheet_media(sheet), (text) => host.set_stylesheet_media(sheet, text)); }
  set media(text) { this.media.mediaText = text; }
  get disabled() { return host.is_stylesheet_off(this[STATE].sheet); }
  set disabled(value) { host.turn_stylesheet(this[STATE].sheet, !!value); }
  get cssRules() {
    const { href } = this;
    if (href && new URL(href).origin !== g.origin) throw new DOMException("The styles are from another site", "SecurityError");
    return rulesIn(this);
  }
  get rules() { return this.cssRules; }
  insertRule(rule, index = 0) { return insertRule(this, String(rule), index); }
  deleteRule(index) { deleteRule(this, index); }
  addRule(selector, style, index = countRules(this)) { this.insertRule(`${selector} {${style}}`, index); return -1; }
  removeRule(index = 0) { this.deleteRule(index); }
  replaceSync(text) {
    const { sheet, owner, rules } = this[STATE];
    if (owner) throw new DOMException("Only stylesheets that a script has made can be replaced", "NotAllowedError");
    for (const rule of rules.values()) loosen(rule, rule.cssText);
    rules.clear();
    host.replace_stylesheet(sheet, String(text));
  }
  async replace(text) { this.replaceSync(text); return this; }
}
/** The stylesheet that an element has now. It gets another one when its text or its address changes. */
const sheetOf = (el) => {
  const known = el[KEPT]?.sheet;
  if (known && host.is_stylesheet_of(el[ID], known[STATE].sheet)) return known;
  const sheet = host.stylesheet_of(el[ID]);
  if (!sheet) return null;
  if (known) delete el[KEPT].sheet;
  return keep(el, "sheet", () => hide(Object.create(CSSStyleSheet.prototype), { [STATE]: { sheet, owner: el, rules: new Map() } }));
};
expose({ StyleSheet, CSSStyleSheet, CSSRule, CSSGroupingRule, CSSConditionRule, CSSRuleList, ...ruleClasses, StyleSheetList: emptyClass("StyleSheetList"), MediaList });

const sheetsIn = (tree) => {
  const sheets = wrapAll(host.find_all(tree[ID], "style,link") ?? []).map((el) => el.sheet).filter(Boolean);
  return Object.assign(sheets, { item: (index) => sheets[index] ?? null });
};
/** The stylesheets that scripts have made for the page or a shadow tree */
const adopted = new WeakMap();
const showAdopted = (tree) => host.adopt(tree[ID], adopted.get(tree).sheets.map((sheet) => sheet[STATE].sheet));
const needSheets = (sheets) => {
  if (!sheets.every((sheet) => sheet instanceof CSSStyleSheet)) throw new TypeError("This is not a stylesheet");
  return sheets;
};
/** The list that scripts see. They can also change it in place. */
const adoptedBy = (tree) => {
  if (!adopted.has(tree)) {
    const sheets = [];
    const list = new Proxy(sheets, {
      set(_, key, value) {
        if (indexOf(key) >= 0) needSheets([value]);
        if (indexOf(key) > sheets.length) throw new RangeError("There is no such place");
        sheets[key] = value;
        showAdopted(tree);
        return true;
      },
    });
    adopted.set(tree, { sheets, list });
  }
  return adopted.get(tree).list;
};
const adopt = (tree, sheets) => {
  sheets = needSheets([...sheets]);
  adoptedBy(tree);
  adopted.get(tree).sheets.splice(0, Infinity, ...sheets);
  showAdopted(tree);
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
  registerProperty(property) {
    const { name, syntax = "*", inherits, initialValue } = property ?? {};
    if (name === undefined || inherits === undefined) throw new TypeError("A property needs a name, and inherits says whether it is passed on");
    const problem = host.register_property(String(name), String(syntax), Boolean(inherits), initialValue === undefined ? undefined : String(initialValue));
    if (problem) throw new DOMException(`${name} ${problem}`, problem === "is there already" ? "InvalidModificationError" : "SyntaxError");
  },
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
