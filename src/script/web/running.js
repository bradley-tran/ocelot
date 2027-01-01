// === Scripts of the page ===
const typeOf = (el) => {
  const type = (host.attr(el[ID], "type") ?? "").trim().toLowerCase();
  if (type === "module") return "module";
  return type === "" || /^(text|application)\/(x-)?(java|ecma)script$/.test(type) ? "classic" : null;
};
/** Runs the code of a script. If that belongs to the work of another one, the promises wait for that. */
const execute = (el, code, name, isInside = false) => {
  const before = currentScript;
  currentScript = el;
  try {
    host.run(code, name);
  } catch (error) {
    reportError(error, name.slice(0, 150));
  }
  // What the script has put off can still ask which one it belongs to.
  if (!isInside) host.run_jobs();
  currentScript = before;
};
const charsetOf = (script) => host.attr(script[ID], "charset") ?? "";
const startModule = (el) => {
  const src = host.attr(el[ID], "src") ?? null;
  if (src === null) return { urls: host.load_imports(host.text(el[ID])) };
  const url = address(src);
  if (url.startsWith("blob:")) {
    const code = decodeText(localFile(url)?.[BYTES] ?? new Uint8Array(0));
    return { urls: host.load_imports(code), code };
  }
  host.load_module(url);
  return { urls: [url], url };
};
const runModule = async (el, { urls, url, code }) => {
  await modulesReady(urls);
  await nextTurn();
  // A module can wait for something that never comes, which must not hold up the others.
  const done = url ? host.import(url) : host.run_module(code ?? host.text(el[ID]));
  await Promise.race([done, new Promise((resolve) => setTimer(resolve, 3000, false, []))]);
};
const finishScript = (el, error) => {
  const src = host.attr(el[ID], "src") ?? null;
  if (error) {
    if (src === null || error instanceof SyntaxError || error?.stack) report(`script ${(src ?? "inside the page").slice(0, 150)}`, error);
    dispatch(el, new Event("error"));
  } else if (src !== null) dispatch(el, new Event("load"));
};
const addImports = (el) => {
  try {
    for (const [name, url] of Object.entries(JSON.parse(host.text(el[ID])).imports ?? {})) if (typeof url === "string") host.map_import(host.parse_url(name, /^\.{0,2}\//.test(name) ? document.baseURI : "")?.[0] ?? name, address(url));
  } catch (error) {
    report("import map", error);
  }
};
/** Scripts that have to run in the order in which they were added. */
let ordered = Promise.resolve();
/** Runs a script that another script has added. */
const runScript = (el) => {
  if (el[HAS_RUN]) return;
  const src = host.attr(el[ID], "src") ?? null;
  if (src === null && host.first(el[ID]) === 0) return;
  if (host.attr(el[ID], "type") === "importmap") { el[HAS_RUN] = true; addImports(el); return; }
  const type = typeOf(el);
  if (!type || (type === "classic" && el.hasAttribute("nomodule"))) return;
  el[HAS_RUN] = true;
  if (type === "module") {
    runModule(el, startModule(el)).then(() => finishScript(el), (error) => finishScript(el, error));
    return;
  }
  if (src === null) { execute(el, host.text(el[ID]), "inline script", true); return; }
  const url = address(src), code = load(url, charsetOf(el));
  code.catch(() => {});
  const run = async () => {
    try {
      const text = await code;
      await nextTurn();
      execute(el, text, url);
      finishScript(el);
    } catch (error) {
      finishScript(el, error);
    }
  };
  if (el[NOT_ASYNC]) ordered = ordered.then(run);
  else run();
};
/** Waits for something, but not forever. */
const within6s = (promise) => Promise.race([promise, new Promise((resolve) => setTimer(resolve, 6000, false, []))]);
const changeReadiness = (state) => { readyState = state; dispatch(document, new Event("readystatechange")); };

const start = async () => {
  const all = [...document.querySelectorAll("script")].filter((el) => !el.closest("svg,template"));
  for (const el of all) if (host.attr(el[ID], "type") === "importmap") { el[HAS_RUN] = true; addImports(el); }
  for (const id of host.find_all(document[ID], "[id]")) nameGlobally(host.attr(id, "id"));
  if (host.find_all(document[ID], "[ontransitionend]").length) listen(document, "transitionend");
  aim();
  const first = [], last = [];
  for (const el of all) {
    if (el[HAS_RUN]) continue;
    const type = typeOf(el), src = host.attr(el[ID], "src") ?? null;
    if (!type || (type === "classic" && el.hasAttribute("nomodule"))) continue;
    el[HAS_RUN] = true;
    const isAsync = el.hasAttribute("async") && (src !== null || type === "module");
    const job = { el, type, src, isAsync, code: type === "classic" && src !== null ? load(address(src), charsetOf(el)) : null, module: type === "module" ? startModule(el) : null };
    job.code?.catch(() => {});
    if (!isAsync && (type === "module" || (src !== null && el.hasAttribute("defer")))) last.push(job);
    else first.push(job);
  }
  for (const id of host.special(document[ID])) {
    const el = wrap(id);
    if (el[NAME] !== "script" && !el[NAME].includes("-")) loadPart(el);
  }
  const run = async ({ el, type, src, code, module }) => {
    try {
      if (type === "module") await runModule(el, module);
      else {
        const text = src === null ? host.text(el[ID]) : await code;
        await nextTurn();
        execute(el, text, src === null ? "inline script" : address(src));
      }
      finishScript(el);
    } catch (error) {
      finishScript(el, error);
    }
  };
  // Scripts measure things, which makes no sense before there are styles.
  await within6s(new Promise((resolve) => {
    const check = () => { if (host.has_styles()) resolve(); else setTimer(check, 10, false, []); };
    check();
  }));
  host.start_layout();
  // People can already read the page while its scripts run.
  host.advance("styled");
  await nextTurn();
  // These can run as soon as they have arrived. But until then, a browser runs what comes after them, up to
  // the next script that it has to wait for, and pages rely on that.
  const extra = [], waiting = [];
  const startWaiting = () => extra.push(...waiting.splice(0).map(run));
  for (const job of first) {
    if (job.isAsync) { waiting.push(job); continue; }
    if (job.src !== null) startWaiting();
    await run(job);
  }
  startWaiting();
  changeReadiness("interactive");
  for (const job of last) await within6s(run(job));
  await nextTurn();
  dispatch(document, new Event("DOMContentLoaded", { bubbles: true }));
  host.advance("read");
  await nextTurn();
  await within6s(Promise.all(extra));
  await within6s(new Promise((resolve) => {
    const check = () => { if (awaitedParts.size || host.waits_for_styles()) setTimer(check, 50, false, []); else resolve(); };
    check();
  }));
  changeReadiness("complete");
  dispatchLoad();
  await nextTurn();
  dispatch(g, new PageTransitionEvent("pageshow"));
  if (here.hash) scrollToHash();
  host.advance("loaded");
};
const dispatchLoad = () => {
  // The body's `onload` is about the whole page.
  const code = document.body && host.attr(document.body[ID], "onload");
  if (code && !g.onload) {
    try { g.onload = new Function("event", code); } catch (error) { reportError(error, "onload"); }
  }
  dispatch(g, new Event("load"));
};

// === What the user does ===
let pointed = null;
/** Where the mouse rests, if Ocelot can play videos there. */
let mouseAt = null;
const trusted = (act) => {
  isTrusting = true;
  hasOpened = false;
  try { act(); } finally { [isTrusting, actedAt] = [false, host.now()]; }
};
/** An element and everything that people see around it. */
const pathOf = (el) => { const path = []; for (; el; el = slotOf(el) ?? el.parentNode ?? el[SHADOW_HOST]) if (el[KIND] === 1) path.push(el); return path; };
const point = (el, init) => {
  if (pointed === el) return;
  const old = pointed?.isConnected ? pathOf(pointed) : [], path = el ? pathOf(el) : [];
  if (old.length) {
    for (const [Kind, type] of [[PointerEvent, "pointerout"], [MouseEvent, "mouseout"]]) dispatch(old[0], new Kind(type, { ...init, relatedTarget: el }));
    for (const node of old) if (!path.includes(node)) for (const [Kind, type] of [[PointerEvent, "pointerleave"], [MouseEvent, "mouseleave"]]) dispatch(node, new Kind(type, { ...init, bubbles: false, relatedTarget: el }));
  }
  if (!el) { pointed = null; return; }
  for (const [Kind, type] of [[PointerEvent, "pointerover"], [MouseEvent, "mouseover"]]) dispatch(el, new Kind(type, { ...init, relatedTarget: pointed }));
  for (const node of path.reverse()) if (!old.includes(node)) for (const [Kind, type] of [[PointerEvent, "pointerenter"], [MouseEvent, "mouseenter"]]) dispatch(node, new Kind(type, { ...init, bubbles: false, relatedTarget: pointed }));
  slideOver(el, init);
  pointed = el;
};
const slideOver = (el, init) => { for (const [Kind, type] of [[PointerEvent, "pointermove"], [MouseEvent, "mousemove"]]) dispatch(el, new Kind(type, init)); };
/** The mouse rests on an element now, or has left the page. */
const rest = (id, x, y, canPlay) => {
  mouseAt = canPlay && id ? { x, y } : null;
  const el = wrap(id), before = hasOpened;
  // The user has not done anything yet, so the page may not open windows.
  [isTrusting, hasOpened] = [true, true];
  try {
    const box = el?.getBoundingClientRect() ?? { x, y };
    const init = { bubbles: true, cancelable: true, composed: true, view: g, detail: 0, clientX: x, clientY: y, screenX: x, screenY: y, offsetX: x - box.x, offsetY: y - box.y };
    if (pointed === el && el) slideOver(el, init); else point(el, init);
  } finally { [isTrusting, hasOpened] = [false, before]; }
};
/** Whether an element is a control that does not work now, together with everything in it. */
const isOff = (el) => el[NAME] !== "fieldset" && host.is_disabled(el[ID]);
const click = (id) => trusted(() => {
  const el = wrap(id);
  if (!el?.isConnected) return;
  const { x, y, width, height } = el.getBoundingClientRect();
  const init = { bubbles: true, cancelable: true, composed: true, view: g, detail: 1, clientX: x + width / 2, clientY: y + height / 2, screenX: x + width / 2, screenY: y + height / 2, offsetX: width / 2, offsetY: height / 2 };
  point(el, { ...init, detail: 0 });
  const isDown = dispatch(el, new PointerEvent("pointerdown", { ...init, buttons: 1, pressure: 0.5 }));
  // Pages stop this to keep the user in the field where they are.
  if (dispatch(el, new MouseEvent("mousedown", { ...init, buttons: 1 })) || !isDown) {
    let target = null;
    for (const node of pathOf(el)) if ((target = focusIn(node))) break;
    if (target || focused) moveFocus(target, target, true);
  }
  dispatch(el, new PointerEvent("pointerup", init));
  dispatch(el, new MouseEvent("mouseup", init));
  if (el.isConnected && !pathOf(el).some(isOff)) dispatch(el, new PointerEvent("click", init));
  offerTyping();
});
/** Lets the user type in the field that a script has moved them to. */
const offerTyping = () => host.focus(focused?.isConnected && /^(input|textarea)$/.test(focused[NAME]) ? focused[ID] : 0);

const CODES = { " ": ["Space", 32], Enter: ["Enter", 13], Backspace: ["Backspace", 8], Delete: ["Delete", 46], Tab: ["Tab", 9], Escape: ["Escape", 27], ArrowLeft: ["ArrowLeft", 37], ArrowUp: ["ArrowUp", 38], ArrowRight: ["ArrowRight", 39], ArrowDown: ["ArrowDown", 40], Home: ["Home", 36], End: ["End", 35] };
const keyEvent = (type, key) => {
  const isLetter = key.length === 1, upper = key.toUpperCase();
  const [code, number] = CODES[key] ?? (/^[a-z]$/i.test(key) ? [`Key${upper}`, upper.charCodeAt(0)] : /^\d$/.test(key) ? [`Digit${key}`, key.charCodeAt(0)] : ["", 0]);
  const keyCode = type === "keypress" ? (isLetter ? key.charCodeAt(0) : number) : number;
  return new KeyboardEvent(type, { bubbles: true, cancelable: true, composed: true, view: g, key, code, keyCode, which: keyCode, charCode: type === "keypress" ? keyCode : 0, shiftKey: isLetter && key !== key.toLowerCase() });
};
/** What a field held when the user started to type in it. */
const TEXT_BEFORE = Symbol("text before");
const tellChange = (el) => {
  if (el[TEXT_BEFORE] === undefined) return;
  const hasChanged = el[TEXT_BEFORE] !== host.value(el[ID]);
  el[TEXT_BEFORE] = undefined;
  if (!hasChanged) return;
  host.leave_controls([el[ID]]);
  dispatch(el, new Event("change", { bubbles: true }));
};
/** A script was stopped in the middle, so nothing that should follow it has happened. */
const stopped = () => {
  isTrusting = isReporting = false;
  currentScript = null;
  timerDepth = 0;
  upgrading.length = 0;
};
/** What a field holds after an edit that the user made without knowing what the page had put there. */
const redone = (now, before, text) => {
  let start = 0, end = 0;
  const shorter = Math.min(before.length, text.length);
  while (start < shorter && before[start] === text[start]) start += 1;
  while (end < shorter - start && before.at(-1 - end) === text.at(-1 - end)) end += 1;
  const removed = before.slice(start, before.length - end), added = text.slice(start, text.length - end);
  return (removed && now.endsWith(removed) ? now.slice(0, -removed.length) : now) + added;
};
const type = (id, key, before, text) => trusted(() => {
  const el = wrap(id);
  if (!el?.isConnected) return;
  if (focused !== el) moveFocus(el);
  el[TEXT_BEFORE] ??= host.value(id);
  const target = () => focused ?? el;
  let isWanted = key === "" || dispatch(target(), keyEvent("keydown", key));
  if (isWanted && (key.length === 1 || key === "Enter")) isWanted = dispatch(target(), keyEvent("keypress", key));
  const isMany = el[NAME] === "textarea", now = host.value(id);
  const wanted = text === before || now === before ? text : redone(now, before, text);
  if (isWanted && text !== before && wanted !== now) {
    const inputType = key === "Backspace" ? "deleteContentBackward" : key === "Delete" ? "deleteContentForward" : key === "" ? "insertFromPaste" : key === "Enter" ? "insertLineBreak" : "insertText";
    const data = key.length === 1 ? key : null;
    if (dispatch(el, new InputEvent("beforeinput", { bubbles: true, cancelable: true, composed: true, data, inputType }))) {
      // Not through the property, because libraries watch that to tell the user from a script.
      host.set_value(id, wanted, true);
      if (el[KEPT]?.selection) el[KEPT].selection = undefined;
      dispatch(el, new InputEvent("input", { bubbles: true, composed: true, data, inputType }));
    }
  } else if (isWanted && key === "Enter" && !isMany) {
    tellChange(el);
    const form = wrap(host.form(id)), button = form && wrap(host.default_button(form[ID]));
    if (button) button.click();
    else if (form && controlsOf(form).filter((other) => other[NAME] === "input" && !FIXED_VALUES.has(other.type)).length === 1) submitForm(form, null);
  }
  if (key !== "") dispatch(target().isConnected ? target() : document.body, keyEvent("keyup", key));
  offerTyping();
});
const leave = (id) => trusted(() => {
  const el = wrap(id);
  if (!el) return;
  tellChange(el);
  if (focused === el) moveFocus(null);
  // Even if the page wants the user back in the field, or they could never leave.
  host.focus(0);
});
const pick = (id, optionId) => trusted(() => {
  const el = wrap(id), option = wrap(optionId);
  if (!el?.isConnected || !option) return;
  if (focused !== el) moveFocus(el);
  if (el.multiple) option.selected = !option.selected;
  else if (option.selected) return;
  else option.selected = true;
  host.leave_controls([id]);
  dispatch(el, new Event("input", { bubbles: true, composed: true }));
  dispatch(el, new Event("change", { bubbles: true }));
});
const attach = (id, files) => trusted(() => {
  const el = picking?.[ID] === id ? picking : wrap(id);
  picking = null;
  if (el?.type !== "file") return;
  setFiles(el, files.map(([name, type, lastModified, bytes]) => new File([bytes], name, { type, lastModified })));
  host.leave_controls([id]);
  dispatch(el, new Event("input", { bubbles: true, composed: true }));
  dispatch(el, new Event("change", { bubbles: true }));
});
const showPage = (isShown) => {
  // It cannot go on with its changes for now.
  if (!isShown && writing.size) host.leave_databases();
  if (isShown === isVisible) return;
  isVisible = isShown;
  dispatch(document, new Event("visibilitychange", { bubbles: true }));
};
const resized = () => {
  dispatch(g, new UIEvent("resize"));
  dispatch(visualViewport, new Event("resize"));
  checkQueries();
};

// === Cleaning up ===
const TREE = Symbol("tree");
/** Lets go of nodes that are no longer part of the page and that no script can reach. */
const sweep = () => {
  const trees = new Map();
  for (const [id, node] of nodes) {
    if (node === document || host.is_shown(id)) continue;
    const root = host.top(id);
    if (!trees.has(root)) trees.set(root, []);
    trees.get(root).push(node);
  }
  // As long as one node of a tree is in use, a script can get from there to all the others.
  const kept = [];
  for (const tree of trees.values()) {
    for (const node of tree) { node[TREE] = tree; nodes.delete(node[ID]); }
    kept.push([new WeakRef(tree), tree.length]);
  }
  trees.clear();
  return kept;
};
let swept = [];
const startSweep = () => { swept = sweep(); };
const endSweep = () => {
  const alive = [];
  for (const [ref] of swept) {
    for (const node of ref.deref() ?? []) { delete node[TREE]; nodes.set(node[ID], node); alive.push(node[ID]); }
  }
  swept = [];
  host.forget(alive);
};

return {
  start, stopped, answered, arriving, sending, hear, heed, part: checkParts, modules: checkModules, rejected, problem: makeProblem, failed: (error) => reportError(error, "microtask"), frame, isWatching,
  next_timer: () => nextTimer()?.time ?? -1, run_timer: () => { lookAgain(); runTimer(); },
  click, rest, playClip, type, leave, pick, attach, visit, showPage, resized, scrolled, animated, frameLoaded, frameWaits, posted, stored, glimpse, startSweep, endSweep,
};
