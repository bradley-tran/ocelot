// === Events ===
const STATE = Symbol("state"), LISTENERS = Symbol("listeners"), HANDLERS = Symbol("handlers");
/** Whether the event being made stands for something the user did. */
let isTrusting = false;
/** When the user last did something, and whether a script has opened a window since. */
let actedAt = -Infinity, hasOpened = false;

class Event {
  constructor(type, init) {
    if (arguments.length === 0) throw new TypeError("An event needs a type");
    init ??= {};
    this[STATE] = {
      type: String(type), bubbles: !!init.bubbles, cancelable: !!init.cancelable, composed: !!init.composed,
      isTrusted: isTrusting, timeStamp: host.now(), target: null, currentTarget: null, eventPhase: 0,
      isPrevented: false, isStopped: false, isEnded: false, isPassive: false, path: [],
    };
  }
  get srcElement() { return this[STATE].target; }
  get defaultPrevented() { return this[STATE].isPrevented; }
  get returnValue() { return !this[STATE].isPrevented; }
  set returnValue(value) { if (!value) this.preventDefault(); }
  get cancelBubble() { return this[STATE].isStopped; }
  set cancelBubble(value) { if (value) this[STATE].isStopped = true; }
  preventDefault() {
    const state = this[STATE];
    if (state.cancelable && !state.isPassive) state.isPrevented = true;
  }
  stopPropagation() { this[STATE].isStopped = true; }
  stopImmediatePropagation() { this[STATE].isStopped = this[STATE].isEnded = true; }
  composedPath() { return this[STATE].currentTarget ? [...this[STATE].path] : []; }
  initEvent(type, bubbles = false, cancelable = false) {
    Object.assign(this[STATE], { type: String(type), bubbles: !!bubbles, cancelable: !!cancelable, isPrevented: false });
  }
}
const readState = (proto, names) => {
  for (const name of names) {
    Object.defineProperty(proto, name, { configurable: true, enumerable: true, get() { return this[STATE][name]; } });
  }
};
readState(Event.prototype, ["type", "bubbles", "cancelable", "composed", "isTrusted", "timeStamp", "target", "currentTarget", "eventPhase"]);
for (const target of [Event, Event.prototype]) hide(target, { NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 });

/** Makes a kind of event that carries more fields, given with their default values. */
const eventClass = (name, parent, fields) => {
  const names = Object.keys(fields);
  const made = {
    [name]: class extends parent {
      constructor(type, init) {
        super(type, init);
        const state = this[STATE];
        for (const key of names) state[key] = init?.[key] !== undefined ? init[key] : fields[key];
      }
    },
  }[name];
  readState(made.prototype, names);
  expose({ [name]: made });
  return made;
};
expose({ Event });
const CustomEvent = eventClass("CustomEvent", Event, { detail: null });
hide(CustomEvent.prototype, { get detail() { return this[STATE].detail; }, initCustomEvent(type, bubbles, cancelable, detail) { this.initEvent(type, bubbles, cancelable); this[STATE].detail = detail; } });
const UIEvent = eventClass("UIEvent", Event, { detail: 0, view: null, which: 0 });
hide(UIEvent.prototype, { initUIEvent(type, bubbles, cancelable) { this.initEvent(type, bubbles, cancelable); } });
const MODIFIERS = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false };
const modifierState = { getModifierState(name) { return !!this[STATE][{ Control: "ctrlKey", Shift: "shiftKey", Alt: "altKey", Meta: "metaKey" }[name]]; } };
const MouseEvent = eventClass("MouseEvent", UIEvent, { ...MODIFIERS, screenX: 0, screenY: 0, clientX: 0, clientY: 0, movementX: 0, movementY: 0, offsetX: 0, offsetY: 0, button: 0, buttons: 0, relatedTarget: null });
hide(MouseEvent.prototype, {
  ...modifierState,
  get x() { return this.clientX; }, get y() { return this.clientY; }, get pageX() { return this.clientX; }, get pageY() { return this.clientY + g.scrollY; },
  initMouseEvent(type, bubbles, cancelable) { this.initEvent(type, bubbles, cancelable); },
});
const PointerEvent = eventClass("PointerEvent", MouseEvent, { pointerId: 1, width: 1, height: 1, pressure: 0, tangentialPressure: 0, tiltX: 0, tiltY: 0, twist: 0, pointerType: "mouse", isPrimary: true });
hide(PointerEvent.prototype, { getCoalescedEvents() { return []; }, getPredictedEvents() { return []; } });
eventClass("WheelEvent", MouseEvent, { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0 });
eventClass("DragEvent", MouseEvent, { dataTransfer: null });
const KeyboardEvent = eventClass("KeyboardEvent", UIEvent, { ...MODIFIERS, key: "", code: "", location: 0, repeat: false, isComposing: false, charCode: 0, keyCode: 0 });
hide(KeyboardEvent.prototype, modifierState);
const FocusEvent = eventClass("FocusEvent", UIEvent, { relatedTarget: null });
const InputEvent = eventClass("InputEvent", UIEvent, { data: null, isComposing: false, inputType: "", dataTransfer: null });
hide(InputEvent.prototype, { getTargetRanges() { return []; } });
eventClass("CompositionEvent", UIEvent, { data: "" });
eventClass("TouchEvent", UIEvent, { ...MODIFIERS, touches: [], targetTouches: [], changedTouches: [] });
const MessageEvent = eventClass("MessageEvent", Event, { data: null, origin: "", lastEventId: "", source: null, ports: [] });
const ErrorEvent = eventClass("ErrorEvent", Event, { message: "", filename: "", lineno: 0, colno: 0, error: null });
const PromiseRejectionEvent = eventClass("PromiseRejectionEvent", Event, { promise: null, reason: undefined });
const PopStateEvent = eventClass("PopStateEvent", Event, { state: null, hasUAVisualTransition: false });
const HashChangeEvent = eventClass("HashChangeEvent", Event, { oldURL: "", newURL: "" });
const ProgressEvent = eventClass("ProgressEvent", Event, { lengthComputable: false, loaded: 0, total: 0 });
const SubmitEvent = eventClass("SubmitEvent", Event, { submitter: null });
eventClass("StorageEvent", Event, { key: null, oldValue: null, newValue: null, url: "", storageArea: null });
const AnimationEvent = eventClass("AnimationEvent", Event, { animationName: "", elapsedTime: 0, pseudoElement: "" });
const TransitionEvent = eventClass("TransitionEvent", Event, { propertyName: "", elapsedTime: 0, pseudoElement: "" });
eventClass("ClipboardEvent", Event, { clipboardData: null });
const PageTransitionEvent = eventClass("PageTransitionEvent", Event, { persisted: false });
eventClass("BeforeUnloadEvent", Event, {});
const CloseEvent = eventClass("CloseEvent", Event, { code: 0, reason: "", wasClean: false });
const MediaQueryListEvent = eventClass("MediaQueryListEvent", Event, { media: "", matches: false });
const ToggleEvent = eventClass("ToggleEvent", Event, { oldState: "", newState: "" });
eventClass("FormDataEvent", Event, { formData: null });
eventClass("SecurityPolicyViolationEvent", Event, { blockedURI: "", violatedDirective: "" });

/** Tells whoever has started this worker about an error. The page itself has nobody to tell. */
let passOn = () => {};
const tellError = (message, error = null) => {
  if (dispatch(g, new ErrorEvent("error", { cancelable: true, message, error }))) passOn(message);
};
let isReporting = false;
/** Tells the page, and people who write pages, that a script failed. */
const reportError = (error, what) => {
  report(what ?? "script", error);
  if (isReporting) return;
  isReporting = true;
  try {
    tellError(error instanceof Error ? `Uncaught ${error.name}: ${error.message}` : `Uncaught ${String(error)}`, error);
  } catch {
    // The error itself could not be turned into text.
  } finally {
    isReporting = false;
  }
};

/** Promises that failed without anyone taking notice. */
const failures = new Map();
const rejected = (promise, reason, isHandled) => {
  if (isHandled) { failures.delete(promise); return; }
  if (!failures.size) later(tellFailures);
  failures.set(promise, reason);
};
const tellFailures = () => {
  const all = [...failures];
  failures.clear();
  for (const [promise, reason] of all) {
    report("promise", reason);
    dispatch(g, new PromiseRejectionEvent("unhandledrejection", { cancelable: true, promise, reason }));
  }
};

/** What an attribute such as `onclick` does. */
const inlineHandler = (target, type) => {
  const code = isNode(target) && target[KIND] === 1 ? host.attr(target[ID], "on" + type) ?? null : null;
  if (code === null) return null;
  const handlers = (target[HANDLERS] ??= new Map());
  let known = handlers.get(type);
  if (known?.code !== code) {
    known = { code, run: null };
    try {
      known.run = new Function("event", `with (document) { with (this) { ${code}\n} }`);
    } catch (error) {
      reportError(error, "on" + type);
    }
    handlers.set(type, known);
  }
  return known.run;
};
const handlerOf = (target, type) => {
  const known = target[HANDLERS]?.get(type);
  return known && known.code === undefined ? known.run : inlineHandler(target, type);
};

const invoke = (target, event, isCapturing) => {
  const state = event[STATE];
  state.currentTarget = target;
  const isWindowError = target === g && state.type === "error";
  const all = target[LISTENERS]?.get(state.type);
  if (all) {
    for (const entry of [...all]) {
      if (entry.isCapturing !== isCapturing || entry.isRemoved) continue;
      if (entry.isOnce) removeEntry(target, state.type, entry);
      state.isPassive = entry.isPassive;
      try {
        if (typeof entry.callback === "function") entry.callback.call(target, event);
        else entry.callback.handleEvent(event);
      } catch (error) {
        reportError(error, `${state.type} listener`);
      }
      state.isPassive = false;
      if (isTrusting) host.run_jobs();
      if (state.isEnded) return;
    }
  }
  if (isCapturing) return;
  const handler = handlerOf(target, state.type);
  if (typeof handler !== "function") return;
  try {
    const answer = isWindowError ? handler.call(target, event.message, event.filename, event.lineno, event.colno, event.error) : handler.call(target, event);
    if (answer === (isWindowError ? true : false)) event.preventDefault();
  } catch (error) {
    reportError(error, `on${state.type}`);
  }
  if (isTrusting) host.run_jobs();
};

/** Who else hears of an event that is not about an element. */
const EVENT_PARENT = Symbol("event parent");

/** The event that scripts hear of right now. Old ones ask the window for it. */
let currentEvent;

/** Sends an event to its target and everything around it. Gives whether nobody objected. */
const dispatch = (target, event) => {
  const state = event[STATE], path = [target], before = currentEvent;
  if (isNode(target)) {
    let node = target;
    while ((node = node.parentNode ?? node[SHADOW_HOST])) path.push(node);
    if (path.at(-1) === document && state.type !== "load") path.push(g);
  } else {
    for (let other = target[EVENT_PARENT]; other; other = other[EVENT_PARENT]) path.push(other);
  }
  Object.assign(state, { target, path, isStopped: false, isEnded: false });
  // Some elements already react before anyone hears of the click, and undo that if it is stopped.
  const isClick = state.type === "click" && event instanceof MouseEvent;
  const actor = isClick ? path.find((node, index) => (index === 0 || state.bubbles) && isActive(node)) : null;
  const undo = actor ? beforeClick(actor) : null;
  currentEvent = event;
  for (let i = path.length - 1; i >= 0 && !state.isStopped; i--) {
    state.eventPhase = i ? 1 : 2;
    invoke(path[i], event, true);
  }
  for (let i = 0; i < path.length && !state.isStopped; i++) {
    state.eventPhase = i ? 3 : 2;
    if (i === 0 || state.bubbles) invoke(path[i], event, false);
  }
  currentEvent = before;
  Object.assign(state, { eventPhase: 0, currentTarget: null, isStopped: false, isEnded: false });
  if (state.isPrevented) undo?.();
  else if (actor) afterClick(actor, target, event);
  return !state.isPrevented;
};

const removeEntry = (target, type, entry) => {
  entry.isRemoved = true;
  const all = target[LISTENERS]?.get(type);
  const at = all ? all.indexOf(entry) : -1;
  if (at >= 0) all.splice(at, 1);
};
const CLICKS = new Set(["click", "mousedown", "mouseup", "pointerdown", "pointerup"]);
/** Whether scripts want to hear of transitions. */
let hearsTransitions = false;
/** Notes what scripts want to hear of. */
const listen = (target, type) => {
  if (CLICKS.has(type) && isNode(target) && target[KIND] === 1) host.listen(target[ID]);
  if (hearsTransitions || !type.startsWith("transition")) return;
  hearsTransitions = true;
  // Workers have none.
  host.allow_transitions?.();
};

class EventTarget {
  addEventListener(type, callback, options) {
    const target = this ?? g;
    if (callback === null || callback === undefined) return;
    options = typeof options === "object" && options ? options : { capture: !!options };
    if (options.signal?.aborted) return;
    type = String(type);
    if (!Object.hasOwn(target, LISTENERS)) hide(target, { [LISTENERS]: new Map() });
    let all = target[LISTENERS].get(type);
    if (!all) target[LISTENERS].set(type, (all = []));
    const isCapturing = !!options.capture;
    if (all.some((entry) => entry.callback === callback && entry.isCapturing === isCapturing)) return;
    const entry = { callback, isCapturing, isOnce: !!options.once, isPassive: !!options.passive, isRemoved: false };
    all.push(entry);
    options.signal?.addEventListener("abort", () => removeEntry(target, type, entry), { once: true });
    listen(target, type);
  }
  removeEventListener(type, callback, options) {
    const target = this ?? g;
    const isCapturing = typeof options === "object" && options ? !!options.capture : !!options;
    const all = target[LISTENERS]?.get(String(type));
    const entry = all?.find((entry) => entry.callback === callback && entry.isCapturing === isCapturing);
    if (entry) removeEntry(target, String(type), entry);
  }
  dispatchEvent(event) {
    if (!(event instanceof Event)) throw new TypeError("This is not an event");
    return dispatch(this ?? g, event);
  }
}

const hasListeners = (target) => [...(target[LISTENERS]?.values() ?? [])].some((all) => all.length > 0) || [...(target[HANDLERS]?.values() ?? [])].some(({ run }) => run);

/** Adds properties such as `onclick`. */
const handlers = (proto, types) => {
  for (const type of types) {
    Object.defineProperty(proto, "on" + type, {
      configurable: true,
      enumerable: true,
      get() { return handlerOf(this, type); },
      set(run) {
        if (!Object.hasOwn(this, HANDLERS)) hide(this, { [HANDLERS]: new Map() });
        run = typeof run === "function" || (typeof run === "object" && run) ? run : null;
        this[HANDLERS].set(type, { run });
        if (run) listen(this, type);
      },
    });
  }
};
const NODE_EVENTS = "abort animationcancel animationend animationiteration animationstart auxclick beforeinput beforetoggle blur cancel canplay change click close contextmenu copy cut dblclick drag dragend dragenter dragleave dragover dragstart drop durationchange ended error focus focusin focusout formdata gotpointercapture input invalid keydown keypress keyup load loadeddata loadedmetadata loadstart lostpointercapture mousedown mouseenter mouseleave mousemove mouseout mouseover mouseup paste pause play playing pointercancel pointerdown pointerenter pointerleave pointermove pointerout pointerover pointerup progress ratechange reset resize scroll scrollend select selectionchange selectstart slotchange submit timeupdate toggle touchcancel touchend touchmove touchstart transitioncancel transitionend transitionrun transitionstart volumechange waiting wheel".split(" ");
expose({ EventTarget, reportError: function (error) { reportError(error); } });

// === Stopping things that take a while ===
class AbortSignal extends EventTarget {
  constructor() {
    super();
    hide(this, { [STATE]: { aborted: false, reason: undefined } });
  }
  get aborted() { return this[STATE].aborted; }
  get reason() { return this[STATE].reason; }
  throwIfAborted() { if (this.aborted) throw this.reason; }
  static abort(reason) { const controller = new AbortController(); controller.abort(reason); return controller.signal; }
  static timeout(delay) {
    const controller = new AbortController();
    setTimer(() => controller.abort(new DOMException("The operation timed out", "TimeoutError")), delay, false, []);
    return controller.signal;
  }
  static any(signals) {
    const controller = new AbortController();
    for (const signal of signals) {
      if (signal.aborted) controller.abort(signal.reason);
      else signal.addEventListener("abort", () => controller.abort(signal.reason), { once: true });
    }
    return controller.signal;
  }
}
handlers(AbortSignal.prototype, ["abort"]);
class AbortController {
  constructor() { this.signal = new AbortSignal(); }
  abort(reason = new DOMException("The operation was aborted", "AbortError")) {
    if (this.signal.aborted) return;
    Object.assign(this.signal[STATE], { aborted: true, reason });
    dispatch(this.signal, new Event("abort"));
  }
}
expose({ AbortSignal, AbortController });
