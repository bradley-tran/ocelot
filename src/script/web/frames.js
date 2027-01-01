// === Frames ===
// The page in a frame runs in a process of its own, also if it belongs to the same site. So scripts can
// send it messages or another address, and learn when it has loaded, but they cannot look into it. What
// they write into an empty frame becomes a page there.

const FRAME = Symbol("frame");
const FRAMES = "iframe,frame";
const forbidden = (what) => { throw new DOMException(`Scripts cannot use "${String(what)}" of another page`, "SecurityError"); };
/** Sends another window to an address. The kind and the name say which one, see `window` in `stage.rs`. */
const goThere = (url, isReplacement, kind, name) => {
  const next = new URL(String(url), document.baseURI);
  if (!/^(https?|file):$/.test(next.protocol)) return;
  if (kind === "inside") leaveFrame(wrap(Number(name)));
  host.open(next.href, isReplacement, kind, name);
};
const sendMessage = (kind, name, data, options, transfer) => {
  const target = typeof options === "string" ? options : options?.targetOrigin ?? "/";
  let site = "";
  if (target === "/") site = g.origin;
  else if (target !== "*") {
    if (!URL.canParse(target)) throw new DOMException(`Invalid target: ${target}`, "SyntaxError");
    site = new URL(target).origin;
  }
  const moved = movedOf(typeof options === "string" ? transfer : options);
  ship(data, moved, (parcel) => host.post(kind, name, site, parcel));
};

/** Whether only the scripts of this page say what is in a frame. */
const isEmptyFrame = (el) => !el[FRAME]?.isAway && host.attr(el[ID], "srcdoc") === undefined && /^(about:.*|javascript:.*|)$/is.test((host.attr(el[ID], "src") ?? "").trim());
/** Whether the user sees anything of a frame. It is not loaded if not, see `paint.rs`. */
const isSeen = (el) => {
  const [, , width, height] = host.rect(el[ID]);
  return host.rects(el[ID]).length > 0 && width >= 32 && height >= 16;
};
const frameOf = (el) => {
  if (!el[FRAME]) hide(el, { [FRAME]: { window: makeWindow("inside", String(el[ID]), el), document: null, isWritten: false, isAway: false, isTelling: false, isAwaited: false, wish: null } });
  return el[FRAME];
};
/** The document of an empty frame. Changes to it make a new page of all that is in there. */
const documentIn = (el) => {
  const state = frameOf(el);
  if (state.document) return state.document;
  const made = otherDocument("<head></head><body></body>"), root = made.documentElement;
  let written = null, isWaiting = false;
  const read = () => {
    setHtml(root, written);
    watcher.takeRecords();
  };
  const send = () => {
    isWaiting = false;
    const hasContent = Boolean(made.head?.firstChild || made.body?.firstChild);
    host.fill_frame(el[ID], written ?? (hasContent ? `<!doctype html>${host.html(root[ID], true)}` : undefined));
  };
  const sendSoon = () => {
    if (!isWaiting) setTimer(() => { if (isWaiting) send(); }, 50, false, []);
    isWaiting = true;
  };
  const watcher = new MutationObserver(() => { written = null; sendSoon(); });
  watcher.observe(made, { subtree: true, childList: true, attributes: true, characterData: true });
  let isOpen = false;
  hide(made, {
    get defaultView() { return state.window; },
    open() { [written, isOpen] = ["", true]; return this; },
    write(...parts) {
      if (!isOpen) this.open();
      written += parts.join("");
      read();
      sendSoon();
    },
    close() {
      if (!isOpen) return;
      isOpen = false;
      // Many pages write into a frame each time that it has loaded.
      state.isWritten = !state.isTelling;
      send();
    },
  });
  state.document = made;
  return made;
};

/** The address of a window around this one, if it belongs to the same site. */
const addressAround = (kind) => host.places?.at(kind === "parent" ? 0 : kind === "top" ? -1 : host.places.length) ?? null;
/** What this page knows about windows that it has opened, and about the one that has opened its own. */
const glimpses = new Map(), opened = new Set();
const glimpse = (kind, name, state, address) => { glimpses.set(`${kind} ${name}`, { state, address }); };
/** The address of such a window, if this page may know it. */
const addressThere = (kind, name) => {
  const { state, address } = glimpses.get(`${kind} ${name}`) ?? { state: "empty" };
  return state === "empty" ? "about:blank" : state === "address" ? address : null;
};
/** Another window. Unless it belongs to an empty frame, scripts only get to use a few things of it. */
const makeWindow = (kind, name, el = null) => {
  const isApart = kind === "opened" || kind === "opener";
  const isOpen = () => (el ? el.isConnected : glimpses.get(`${kind} ${name}`)?.state !== "closed"), isEmpty = () => el !== null && isEmptyFrame(el);
  const place = new Proxy({}, {
    get(_, key) {
      if (key === "assign" || key === "replace") return (url) => goThere(url, key === "replace", kind, name);
      const url = isEmpty() ? "about:blank" : el ? null : isApart ? addressThere(kind, name) : addressAround(kind);
      if (key === "reload" && isApart && url !== null) return () => goThere(url, true, kind, name);
      if (url !== null) return key === "toString" ? () => url : new URL(url)[key];
      return typeof key === "symbol" ? undefined : forbidden(key);
    },
    set(_, key, url) { if (key !== "href") forbidden(key); goThere(url, false, kind, name); return true; },
  });
  const members = {
    postMessage(data, options, transfer) { if (isOpen()) sendMessage(kind, name, data, options, transfer); },
    close() {
      if (kind !== "opened" || !isOpen()) return;
      glimpse(kind, name, "closed", "");
      host.shut(kind, name);
    },
    focus() {}, blur() {}, opener: null,
    get closed() { return !isOpen(); },
    get location() { return place; },
    get length() { return 0; },
    get window() { return made; },
    get self() { return made; },
    get frames() { return el ? made : framesThere; },
    get top() { return g.top; },
    get parent() { return el ? g : kind === "parent" && host.around.length > 1 ? g.top : made; },
  };
  // Pages that consist of frames reach each other through the one around them.
  const framesThere = new Proxy({}, { get: (_, key) => (Object.hasOwn(members, key) ? members[key] : typeof key === "symbol" ? undefined : windowOf("named", key)) });
  const made = new Proxy(new EventTarget(), {
    get(own, key) {
      if (Object.hasOwn(members, key)) return members[key];
      if (isEmpty()) return key === "document" ? documentIn(el) : key in own ? own[key] : g[key];
      // Promises ask for the first one.
      return key === "then" || typeof key === "symbol" ? undefined : forbidden(key);
    },
    set(own, key, value) {
      if (key === "location") goThere(value, false, kind, name);
      else if (isEmpty() || key === "opener") own[key] = value;
      else forbidden(key);
      return true;
    },
    has: (own, key) => Object.hasOwn(members, key) || (isEmpty() && (key in own || key in g)),
  });
  return made;
};
const otherWindows = new Map();
/** A window that is not in a frame of this page. */
const windowOf = (kind, name = "") => {
  // The page around this one is often the outermost one.
  if (kind === "top" && host.around.length === 1) kind = "parent";
  const key = `${kind} ${name}`;
  if (!otherWindows.has(key)) otherWindows.set(key, makeWindow(kind, name));
  return otherWindows.get(key);
};
hide(HTMLIFrameElement.prototype, {
  get contentWindow() { return this.isConnected ? frameOf(this).window : null; },
  get contentDocument() { return this.isConnected && isEmptyFrame(this) ? documentIn(this) : null; },
});

const frameNamed = (name) => (name ? document.querySelector(`:is(${FRAMES})[name="${CSS.escape(name)}"]`) : null);
/** Lets scripts use a frame like a variable, by its name and by its number. */
const nameFrame = (el) => {
  const add = (name, find) => {
    if (name === "" || name in g) return;
    Object.defineProperty(g, name, { configurable: true, get: () => find()?.contentWindow, set(value) { Object.defineProperty(g, name, { value, writable: true, configurable: true, enumerable: true }); } });
  };
  const name = el.getAttribute("name") ?? "", number = host.find_all(document[ID], FRAMES).indexOf(el[ID]);
  add(name, () => frameNamed(name));
  add(String(number), () => document.querySelectorAll(FRAMES)[number]);
};
/** Whether a script of the page waits for messages from other windows. */
const hearsMessages = () => g[LISTENERS]?.get("message")?.length > 0 || Boolean(g[HANDLERS]?.get("message")?.run);
/** Whether an address asks who is logged in without showing anything. This is how OpenID Connect says that. Other frames
 * that hide first, such as questions about cookies, come to the front when they have loaded. */
const asksSilently = (src) => /[?&]prompt=none(?:[&#]|$)/.test(src);
const loadFrame = (el) => {
  nameFrame(el);
  const src = (host.attr(el[ID], "src") ?? "").trim(), hasFile = /^blob:/i.test(src) && !el.hasAttribute("srcdoc");
  const wish = {}, state = frameOf(el);
  [state.wish, state.isAway, state.isAwaited] = [wish, false, false];
  el[HAS_LOADED] = false;
  if (isEmptyFrame(el)) { later(() => tellFrame(el)); return; }
  const file = hasFile ? localFile(address(src)) : null;
  host.fill_frame(el[ID], file ? host.read_text(file[BYTES], file.type, "utf-8") : undefined);
  const isWaiting = () => state.wish === wish && el[HAS_LOADED] === false;
  // Such a login answers with a message.
  if (asksSilently(src)) setTimer(() => {
    if (!isWaiting() || !el.isConnected || !hearsMessages() || isSeen(el)) return;
    state.isAwaited = true;
    host.await_frame(el[ID]);
  }, 10, false, []);
  setTimer(() => { if (isWaiting() && !state.isAwaited && !(el.isConnected && isSeen(el))) tellFrame(el); }, 200, false, []);
  // Ocelot does not load all of them, which a page should not wait for.
  setTimer(() => { if (isWaiting()) tellFrame(el); }, 10_000, false, []);
};
/** Tells a frame that its page has loaded. */
const tellFrame = (el) => {
  const state = frameOf(el);
  state.isTelling = true;
  try { partDone(el, true); } finally { state.isTelling = false; }
};
/** The same when it really has. */
const frameLoaded = (id) => {
  const el = wrap(id);
  if (!el?.isConnected) return;
  const state = frameOf(el);
  // An empty frame has loaded long before scripts have put something in there.
  if (isEmptyFrame(el) && !state.isWritten) return;
  state.isWritten = false;
  tellFrame(el);
};
/** A frame is only loaded when the user gets near it, and may never be. */
const frameWaits = (id) => {
  const el = wrap(id);
  if (el) frameOf(el).wish = null;
};
/** A script of another window has sent a message. */
const posted = (kind, name, site, ...content) => {
  const { data, ports } = unship(...content);
  const source = kind === "own" ? g : kind === "inside" ? wrap(Number(name))?.contentWindow : windowOf(kind, name);
  dispatch(g, new MessageEvent("message", { data, ports, origin: site, source: source ?? null }));
};

/** The page in a frame is about to become another one than the element says. */
const leaveFrame = (el) => { frameOf(el).isAway = true; };
/** The kind and the name of the window that shows what a link or form leads to. */
const windowFor = (el) => {
  const name = host.window_of(el[ID]), frame = frameNamed(name);
  if (frame) return ["inside", String(frame[ID])];
  return isOwnName(name) ? ["own", ""] : [opened.has(name) ? "opened" : "named", name];
};
/** Whether a name means the window of this page. */
const isOwnName = (name) => name === "" || name === g.name || /^_self$/i.test(name) || (!host.around && /^_(parent|top)$/i.test(name));
const isPage = (url) => /^(https?|file):$/.test(new URL(url, document.baseURI).protocol);
const followLink = (el, url) => {
  const [kind, name] = windowFor(el);
  if (kind === "own" || !isPage(url)) go(url);
  else goThere(url, false, kind, name);
};
/** Whether the user has just done something, so that a script can open a window. That works once each time. */
const mayOpen = () => {
  const may = !hasOpened && (isTrusting || host.now() - actedAt < 5000);
  if (may) hasOpened = true;
  return may;
};
const openWindow = (url, name, features) => {
  [url, name, features] = [url, name, features].map((it) => String(it ?? "").trim());
  const frame = frameNamed(name), isBlank = name === "" || /^_blank$/i.test(name);
  // Many scripts open an empty window while the user clicks, and find out later what belongs there.
  const isEmpty = url === "" || /^about:blank\b/i.test(url);
  const show = (kind, id) => {
    if (isEmpty) return;
    if (kind === "own" || !isPage(url)) go(url);
    else goThere(url, false, kind, id);
  };
  if (frame) { show("inside", String(frame[ID])); return frame.contentWindow; }
  if (!isBlank && isOwnName(name)) { show("own"); return g; }
  if (!mayOpen()) return null;
  if (features.toLowerCase().split(/[\s,]+/).some((word) => /^no(opener|referrer)(=(?!0$|no$|false$).*)?$/.test(word))) {
    show("named", isBlank ? "_blank" : name);
    return null;
  }
  // Scripts can only tell it from others that have no name if it gets one.
  const id = isBlank ? `_blank ${crypto.randomUUID()}` : name;
  opened.add(id);
  if (glimpses.get(`opened ${id}`)?.state === "closed") glimpses.delete(`opened ${id}`);
  show("opened", id);
  return windowOf("opened", id);
};
Object.defineProperty(g, "length", { get: () => host.find_all(document[ID], FRAMES).length, set(value) { Object.defineProperty(g, "length", { value, writable: true, configurable: true }); }, configurable: true });
if (host.around) {
  for (const name of ["top", "parent"]) Object.defineProperty(g, name, { value: windowOf(name), writable: name !== "top", configurable: true, enumerable: true });
  g.name = host.frame_name;
}
if (host.opener) {
  glimpse("opener", "", ...host.opener);
  g.opener = windowOf("opener");
  if (!host.window_name.startsWith("_blank")) g.name = host.window_name;
}
// Everywhere else, functions of the window give these. Some libraries take those functions and use them
// later, so a plain value would not do.
{
  const texts = ["name", "status"], replaceable = ["opener", "origin", "screen", "visualViewport", "devicePixelRatio", "performance"];
  for (const name of [...texts, ...replaceable, "closed", "frameElement", "isSecureContext", "crossOriginIsolated", "navigator", "history", "customElements", "localStorage", "sessionStorage", "indexedDB", "crypto"]) {
    let value = g[name];
    const replace = (value) => { Object.defineProperty(g, name, { value, writable: true, configurable: true, enumerable: true }); };
    const set = texts.includes(name) ? (text) => { value = String(text); } : replaceable.includes(name) ? replace : undefined;
    Object.defineProperty(g, name, { configurable: true, enumerable: true, get: () => value, set });
  }
}
