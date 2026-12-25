// === What only workers have ===
const baseUrl = () => host.base;
const here = new URL(host.url);
class WorkerLocation {
  constructor() { illegal(); }
  toString() { return here.href; }
}
for (const part of URL_PARTS) {
  if (part !== "username" && part !== "password") Object.defineProperty(WorkerLocation.prototype, part, { configurable: true, enumerable: true, get() { return here[part]; } });
}
class WorkerNavigator { constructor() { illegal(); } }
hide(WorkerNavigator.prototype, browser);

class WorkerGlobalScope extends EventTarget { constructor() { illegal(); } }
handlers(WorkerGlobalScope.prototype, ["error", "languagechange", "offline", "online", "rejectionhandled", "unhandledrejection"]);
class DedicatedWorkerGlobalScope extends WorkerGlobalScope {}
handlers(DedicatedWorkerGlobalScope.prototype, ["message", "messageerror"]);
Object.setPrototypeOf(g, DedicatedWorkerGlobalScope.prototype);
hide(g, { [Symbol.toStringTag]: "DedicatedWorkerGlobalScope" });
Object.defineProperty(g, "self", { value: g, writable: false, configurable: true, enumerable: true });

/** The content of a file while everything else waits. */
const fileNow = (url) => {
  if (/^(blob|data):/.test(url)) return localFile(url);
  const [error, status, , headers, buffer] = host.fetch_now("GET", url, [], null, "script", "include", "default");
  if (error || status >= 400) return null;
  return new Blob([buffer], { type: headersOf(headers).get("content-type") ?? "" });
};
class FileReaderSync {
  readAsText(blob, label) { return host.read_text(blob[BYTES], label === undefined ? blob.type : `;charset=${label}`, "utf-8"); }
  readAsArrayBuffer(blob) { return blob[BYTES].slice().buffer; }
  readAsBinaryString(blob) { return host.decode(blob[BYTES], "latin1"); }
  readAsDataURL(blob) { return dataUrlOf(blob); }
}
const { origin } = new URL(host.base);
expose({
  WorkerGlobalScope, DedicatedWorkerGlobalScope, WorkerLocation, WorkerNavigator, FileReaderSync, origin, name: host.name,
  location: Object.create(WorkerLocation.prototype), navigator: Object.create(WorkerNavigator.prototype),
  isSecureContext: /^(https|file):/.test(host.base) || new URL(host.base).hostname === "localhost", crossOriginIsolated: false,
  importScripts: function importScripts(...urls) {
    const all = urls.map((url) => {
      const full = host.parse_url(String(url), baseUrl())?.[0];
      if (!full) throw new DOMException(`Invalid URL for a script: ${url}`, "SyntaxError");
      return full;
    });
    for (const url of all) {
      const file = fileNow(url);
      if (!file) throw new DOMException(`Could not load ${url.slice(0, 200)}`, "NetworkError");
      host.run(host.read_text(file[BYTES], file.type, "utf-8"), url);
    }
  },
  postMessage: function postMessage(data, options) { ship(data, movedOf(options), host.tell_boss); },
  close: function close() { host.finish(); },
});
// There is nothing to look at or click on here.
for (const name of ["UIEvent", "MouseEvent", "PointerEvent", "WheelEvent", "DragEvent", "KeyboardEvent", "FocusEvent", "InputEvent", "CompositionEvent", "TouchEvent", "PopStateEvent", "HashChangeEvent", "SubmitEvent", "StorageEvent", "AnimationEvent", "TransitionEvent", "ClipboardEvent", "PageTransitionEvent", "BeforeUnloadEvent", "MediaQueryListEvent", "ToggleEvent", "FormDataEvent"]) delete g[name];
delete XMLHttpRequest.prototype.responseXML;

/** Messages that have arrived before there was anyone to hear them, or nothing if there is. */
let early = [];
hearBoss = (message) => { if (early) early.push(message); else tellMessage(g, message); };
const start = async () => {
  passOn = host.tell_problem;
  const [url] = host.url.split("#"), { code = null } = host;
  try {
    let done;
    if (!host.is_module) {
      const text = code ?? (await load(url, "utf-8"));
      try { host.run(text, url); } catch (error) { reportError(error, "worker"); }
    } else {
      if (code === null) host.load_module(url);
      await modulesReady(code === null ? [url] : host.load_imports(code));
      done = code === null ? host.import(url) : host.run_module(code);
    }
    // A module can wait for messages before it is done.
    await Promise.race([done, nextTurn()]);
    for (const message of early.splice(0)) later(() => tellMessage(g, message));
    early = null;
    await done;
  } catch (error) {
    early = null;
    report("worker", error);
    host.tell_failure(`${error?.message ?? error}`);
  }
};
/** A script was stopped in the middle. */
const stopped = () => { isReporting = false; timerDepth = 0; };

return {
  start, stopped, answered, arriving, sending, hear, heed, modules: checkModules, rejected, problem: makeProblem, failed: (error) => reportError(error, "microtask"),
  next_timer: () => nextTimer()?.time ?? -1, run_timer: runTimer,
};
