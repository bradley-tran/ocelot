// === Data ===
const BYTES = Symbol("bytes");
const joinBytes = (parts) => {
  const all = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let at = 0;
  for (const part of parts) { all.set(part, at); at += part.length; }
  return all;
};
class Blob {
  constructor(parts = [], options = {}) {
    const bytes = [...parts].map((part) => (part instanceof Blob ? part[BYTES] : part instanceof ArrayBuffer || ArrayBuffer.isView(part) ? bytesOf(part) : host.encode(String(part))));
    hide(this, { [BYTES]: joinBytes(bytes), [STATE]: { type: String(options.type ?? "").toLowerCase() } });
  }
  get size() { return this[BYTES].length; }
  get type() { return this[STATE].type; }
  async text() { return decodeText(this[BYTES]); }
  async arrayBuffer() { return this[BYTES].slice().buffer; }
  async bytes() { return this[BYTES].slice(); }
  slice(from, to, type) { return new Blob([this[BYTES].slice(from, to)], { type }); }
  stream() { return streamOf(this[BYTES]); }
}
class File extends Blob {
  constructor(parts, name, options = {}) {
    super(parts, options);
    this.name = String(name);
    this.lastModified = options.lastModified ?? Date.now();
    this.webkitRelativePath = "";
  }
}
class FileReader extends EventTarget {
  constructor() { super(); Object.assign(this, { result: null, error: null, readyState: 0 }); }
  abort() { this.readyState = 2; }
  readAsText(blob, label) { finishReading(this, () => host.read_text(blob[BYTES], label === undefined ? blob.type : `;charset=${label}`, "utf-8")); }
  readAsArrayBuffer(blob) { finishReading(this, () => blob[BYTES].slice().buffer); }
  readAsBinaryString(blob) { finishReading(this, () => host.decode(blob[BYTES], "latin1")); }
  readAsDataURL(blob) { finishReading(this, () => `data:${blob.type || "application/octet-stream"};base64,${g.btoa(host.decode(blob[BYTES], "latin1"))}`); }
}
const finishReading = (reader, read) => {
  reader.readyState = 1;
  later(() => {
    if (reader.readyState !== 1) return;
    Object.assign(reader, { result: read(), readyState: 2 });
    for (const type of ["progress", "load", "loadend"]) dispatch(reader, new ProgressEvent(type));
  });
};
handlers(FileReader.prototype, ["loadstart", "progress", "load", "abort", "error", "loadend"]);
hide(FileReader, { EMPTY: 0, LOADING: 1, DONE: 2 });

// === Streams ===
class ReadableStream {
  constructor(source = {}, strategy = {}) {
    const state = { source, queue: [], readers: [], isClosed: false, failure: null, isPulling: false, reader: null, limit: strategy.highWaterMark ?? 1 };
    hide(this, { [STATE]: state });
    state.controller = hide(Object.create((source.type === "bytes" ? ReadableByteStreamController : ReadableStreamDefaultController).prototype), { [STATE]: this });
    state.isPulling = true;
    Promise.resolve(source.start?.(state.controller)).then(() => { state.isPulling = false; pull(this); }, (error) => state.controller.error(error));
  }
  get locked() { return this[STATE].reader !== null; }
  getReader() { return new ReadableStreamDefaultReader(this); }
  cancel(reason) { return this.locked ? Promise.reject(new TypeError("The stream is being read")) : cancelStream(this, reason); }
  pipeThrough({ readable, writable }, options) { this.pipeTo(writable, options).catch(() => {}); return readable; }
  async pipeTo(target, options = {}) {
    const reader = this.getReader(), writer = target.getWriter();
    try {
      for (;;) {
        options.signal?.throwIfAborted();
        const { value, done } = await reader.read();
        if (done) break;
        await writer.write(value);
      }
      if (!options.preventClose) await writer.close();
    } catch (error) {
      if (!options.preventAbort) await writer.abort(error);
      throw error;
    } finally {
      reader.releaseLock();
      writer.releaseLock();
    }
  }
  tee() {
    const reader = this.getReader(), controllers = [];
    const parts = [0, 1].map(() => new ReadableStream({ start(controller) { controllers.push(controller); } }));
    (async () => {
      try {
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          for (const controller of controllers) controller.enqueue(value);
        }
        for (const controller of controllers) controller.close();
      } catch (error) {
        for (const controller of controllers) controller.error(error);
      }
    })();
    return parts;
  }
  values() { return this[Symbol.asyncIterator](); }
  async *[Symbol.asyncIterator]() {
    const reader = this.getReader();
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return;
        yield value;
      }
    } finally {
      reader.releaseLock();
    }
  }
  static from(list) {
    const items = list[Symbol.asyncIterator]?.() ?? list[Symbol.iterator]();
    return new ReadableStream({ async pull(controller) { const { value, done } = await items.next(); if (done) controller.close(); else controller.enqueue(value); } });
  }
}
const pull = (stream) => {
  const state = stream[STATE];
  if (state.isPulling || state.isClosed || state.failure || !state.source.pull || (state.queue.length >= state.limit && !state.readers.length)) return;
  state.isPulling = true;
  Promise.resolve().then(() => state.source.pull(state.controller)).then(
    () => { state.isPulling = false; if (state.readers.length) pull(stream); },
    (error) => state.controller.error(error),
  );
};
const serve = (stream) => {
  const state = stream[STATE];
  while (state.readers.length) {
    if (state.queue.length) state.readers.shift().resolve({ value: state.queue.shift(), done: false });
    else if (state.failure) state.readers.shift().reject(state.failure.error);
    else if (state.isClosed) state.readers.shift().resolve({ value: undefined, done: true });
    else break;
  }
  if (state.failure) state.reader?.[STATE].ended.reject(state.failure.error);
  else if (state.isClosed && !state.queue.length) state.reader?.[STATE].ended.resolve();
};
const cancelStream = async (stream, reason) => {
  const state = stream[STATE];
  if (state.isClosed) return;
  state.isClosed = true;
  state.queue.length = 0;
  serve(stream);
  await state.source.cancel?.(reason);
};
class ReadableStreamDefaultController {
  constructor() { illegal(); }
  get desiredSize() { const state = this[STATE][STATE]; return state.failure ? null : state.isClosed ? 0 : state.limit - state.queue.length; }
  enqueue(chunk) {
    const state = this[STATE][STATE];
    if (state.isClosed || state.failure) throw new TypeError("The stream has ended");
    state.queue.push(chunk);
    serve(this[STATE]);
  }
  close() { this[STATE][STATE].isClosed = true; serve(this[STATE]); }
  error(error) { this[STATE][STATE].failure ??= { error }; this[STATE][STATE].queue.length = 0; serve(this[STATE]); }
}
class ReadableByteStreamController extends ReadableStreamDefaultController { get byobRequest() { return null; } }
class ReadableStreamDefaultReader {
  constructor(stream) {
    if (stream.locked) throw new TypeError("The stream is already being read");
    const ended = Promise.withResolvers();
    ended.promise.catch(() => {});
    hide(this, { [STATE]: { stream, ended } });
    stream[STATE].reader = this;
    serve(stream);
  }
  get closed() { return this[STATE].ended.promise; }
  read() {
    const { stream } = this[STATE];
    if (!stream) return Promise.reject(new TypeError("The reader was released"));
    const reader = Promise.withResolvers();
    stream[STATE].readers.push(reader);
    serve(stream);
    pull(stream);
    return reader.promise;
  }
  cancel(reason) { return cancelStream(this[STATE].stream, reason); }
  releaseLock() { const { stream } = this[STATE]; if (stream) stream[STATE].reader = null; this[STATE].stream = null; }
}
class WritableStream {
  constructor(sink = {}) {
    const controller = { signal: new AbortController().signal, error: (error) => { this[STATE].failure ??= { error }; } };
    hide(this, { [STATE]: { sink, controller, failure: null, isLocked: false, last: null, ended: Promise.withResolvers() } });
    this[STATE].ended.promise.catch(() => {});
    this[STATE].last = Promise.resolve(sink.start?.(controller));
  }
  get locked() { return this[STATE].isLocked; }
  getWriter() { return new WritableStreamDefaultWriter(this); }
  close() { return finishWriting(this, "close"); }
  abort(reason) { return finishWriting(this, "abort", reason); }
}
const writeTo = (stream, work) => {
  const state = stream[STATE];
  const done = state.last.then(() => { if (state.failure) throw state.failure.error; return work(); });
  state.last = done.catch((error) => { state.failure ??= { error }; });
  return done;
};
const finishWriting = (stream, how, reason) => {
  const state = stream[STATE];
  if (how === "abort") state.failure = null;
  const done = writeTo(stream, () => state.sink[how]?.(how === "abort" ? reason : undefined));
  done.then(() => { if (how === "abort") state.failure = { error: reason }; state.ended.resolve(); }, (error) => state.ended.reject(error));
  return done;
};
class WritableStreamDefaultWriter {
  constructor(stream) { if (stream.locked) throw new TypeError("The stream is already being written"); stream[STATE].isLocked = true; hide(this, { [STATE]: stream }); }
  get closed() { return this[STATE][STATE].ended.promise; }
  get ready() { return Promise.resolve(); }
  get desiredSize() { return 1; }
  write(chunk) { const stream = this[STATE]; return writeTo(stream, () => stream[STATE].sink.write?.(chunk, stream[STATE].controller)); }
  close() { return finishWriting(this[STATE], "close"); }
  abort(reason) { return finishWriting(this[STATE], "abort", reason); }
  releaseLock() { this[STATE][STATE].isLocked = false; }
}
class TransformStream {
  constructor(transformer = {}) {
    let controller;
    this.readable = new ReadableStream({ start(made) { controller = made; }, cancel: (reason) => transformer.cancel?.(reason) }, { highWaterMark: 0 });
    hide(controller, { terminate() { controller.close(); } });
    this.writable = new WritableStream({
      start: () => transformer.start?.(controller),
      async write(chunk) { if (transformer.transform) await transformer.transform(chunk, controller); else controller.enqueue(chunk); },
      async close() { await transformer.flush?.(controller); if (!controller[STATE][STATE].isClosed) controller.close(); },
      abort(reason) { controller.error(reason); },
    });
  }
}
const streamOf = (bytes) => new ReadableStream({ start(controller) { if (bytes.length) controller.enqueue(bytes.slice()); controller.close(); } });
expose({
  Blob, File, FileReader, ReadableStream, ReadableStreamDefaultController, ReadableByteStreamController, ReadableStreamDefaultReader, WritableStream, WritableStreamDefaultWriter, TransformStream,
  TextDecoderStream: class TextDecoderStream extends TransformStream {
    constructor(label, options) {
      const decoder = new TextDecoder(label, options);
      super({
        transform(chunk, controller) { const text = decoder.decode(chunk, { stream: true }); if (text) controller.enqueue(text); },
        flush(controller) { const text = decoder.decode(); if (text) controller.enqueue(text); },
      });
    }
  },
  TextEncoderStream: class TextEncoderStream extends TransformStream {
    constructor() { super({ transform(chunk, controller) { controller.enqueue(host.encode(String(chunk))); } }); }
  },
  ByteLengthQueuingStrategy: class ByteLengthQueuingStrategy { constructor({ highWaterMark }) { this.highWaterMark = highWaterMark; } size(chunk) { return chunk.byteLength; } },
  CountQueuingStrategy: class CountQueuingStrategy { constructor({ highWaterMark }) { this.highWaterMark = highWaterMark; } size() { return 1; } },
});

// === What requests carry ===
class Headers {
  #map = new Map();
  constructor(init) {
    if (init === null || init === undefined) return;
    if (typeof init[Symbol.iterator] === "function") for (const [name, value] of init) this.append(name, value);
    else for (const name of Object.keys(init)) this.append(name, init[name]);
  }
  append(name, value) {
    name = headerName(name);
    value = headerValue(value);
    this.#map.set(name, this.#map.has(name) ? `${this.#map.get(name)}, ${value}` : value);
  }
  set(name, value) { this.#map.set(headerName(name), headerValue(value)); }
  get(name) { return this.#map.get(headerName(name)) ?? null; }
  has(name) { return this.#map.has(headerName(name)); }
  delete(name) { this.#map.delete(headerName(name)); }
  getSetCookie() { return []; }
  forEach(callback, self) { for (const [name, value] of this) callback.call(self, value, name, this); }
  entries() { return [...this.#map].sort(([a], [b]) => (a < b ? -1 : 1))[Symbol.iterator](); }
  *keys() { for (const [name] of this.entries()) yield name; }
  *values() { for (const [, value] of this.entries()) yield value; }
  [Symbol.iterator]() { return this.entries(); }
}
const TOKEN = /^[!#$%&'*+\-.^_`|~\w]+$/;
const headerName = (name) => {
  name = String(name).toLowerCase();
  if (!TOKEN.test(name)) throw new TypeError(`"${name}" is not a valid name for a header`);
  return name;
};
const headerValue = (value) => {
  value = String(value).trim();
  if (/[\0\r\n]/.test(value)) throw new TypeError("This is not a valid value for a header");
  return value;
};
class FormData {
  #list = [];
  constructor(form, submitter = null) {
    if (form === undefined || form === null) return;
    for (const el of controlsOf(form)) {
      const type = el[NAME] === "input" ? el.type : el[NAME], name = el.getAttribute("name");
      if (!name || host.is_disabled(el[ID]) || ["fieldset", "output", "object", "reset", "image"].includes(type) || el.closest("datalist")) continue;
      if ((["submit", "button"].includes(type) && el !== submitter) || ((type === "checkbox" || type === "radio") && !el.checked)) continue;
      if (type === "select") for (const option of el.selectedOptions) this.append(name, option.value);
      else if (type === "file") {
        const none = [new File([], "", { type: "application/octet-stream" })];
        for (const file of el.files.length ? el.files : none) this.append(name, file);
      }
      else this.append(name, el.value);
    }
    dispatch(form, new g.FormDataEvent("formdata", { bubbles: true, formData: this }));
  }
  append(name, value, file) { this.#list.push([String(name), formValue(value, file)]); }
  set(name, value, file) {
    name = String(name);
    const at = this.#list.findIndex(([key]) => key === name);
    this.delete(name);
    this.#list.splice(at < 0 ? this.#list.length : at, 0, [name, formValue(value, file)]);
  }
  get(name) { return this.#list.find(([key]) => key === String(name))?.[1] ?? null; }
  getAll(name) { return this.#list.filter(([key]) => key === String(name)).map(([, value]) => value); }
  has(name) { return this.#list.some(([key]) => key === String(name)); }
  delete(name) { this.#list = this.#list.filter(([key]) => key !== String(name)); }
  forEach(callback, self) { for (const [name, value] of this) callback.call(self, value, name, this); }
  *entries() { for (const pair of this.#list) yield [...pair]; }
  *keys() { for (const [name] of this.#list) yield name; }
  *values() { for (const [, value] of this.#list) yield value; }
  [Symbol.iterator]() { return this.entries(); }
}
const formValue = (value, name) => (!(value instanceof Blob) ? String(value) : value instanceof File && name === undefined ? value : new File([value], name ?? "blob", { type: value.type }));
/** Turns a body into bytes, and says what they are. */
const encodeBody = (body) => {
  if (body instanceof URLSearchParams) return [host.encode(body.toString()), "application/x-www-form-urlencoded;charset=UTF-8"];
  if (body instanceof Blob) return [body[BYTES], body.type || null];
  if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return [bytesOf(body).slice(), null];
  if (!(body instanceof FormData)) return [host.encode(String(body)), "text/plain;charset=UTF-8"];
  const boundary = `----OcelotForm${crypto.randomUUID().replace(/-/g, "")}`;
  const quote = (text) => text.replace(/\r\n?|\n/g, "%0D%0A").replace(/"/g, "%22");
  const parts = [];
  for (const [name, value] of body) {
    const isFile = value instanceof Blob;
    parts.push(host.encode(`--${boundary}\r\nContent-Disposition: form-data; name="${quote(name)}"${isFile ? `; filename="${quote(value.name)}"\r\nContent-Type: ${value.type || "application/octet-stream"}` : ""}\r\n\r\n`));
    parts.push(isFile ? value[BYTES] : host.encode(value.replace(/\r\n?|\n/g, "\r\n")), host.encode("\r\n"));
  }
  return [joinBytes([...parts, host.encode(`--${boundary}--\r\n`)]), `multipart/form-data; boundary=${boundary}`];
};
const readForm = (bytes, type) => {
  const form = new FormData(), boundary = /boundary="?([^";]+)/.exec(type)?.[1];
  if (!boundary) {
    for (const [name, value] of new URLSearchParams(decodeText(bytes))) form.append(name, value);
    return form;
  }
  for (const part of decodeText(bytes).split(`--${boundary}`).slice(1, -1)) {
    const at = part.indexOf("\r\n\r\n"), name = /name="([^"]*)"/.exec(part)?.[1], file = /filename="([^"]*)"/.exec(part)?.[1];
    const value = part.slice(at + 4, -2);
    if (name !== undefined) form.append(name, file === undefined ? value : new File([value], file));
  }
  return form;
};

class Body {
  get bodyUsed() { return this[STATE].isUsed; }
  get body() {
    const state = this[STATE];
    if (!state.stream && state.bytes) state.stream = streamOf(state.bytes);
    return state.stream ?? null;
  }
  async bytes() {
    const state = this[STATE];
    if (state.isUsed || state.stream?.locked) throw new TypeError("The body was already read");
    state.isUsed = state.bytes !== null || !!state.stream;
    if (state.stream) {
      const parts = [];
      for await (const part of state.stream) parts.push(typeof part === "string" ? host.encode(part) : bytesOf(part));
      return joinBytes(parts);
    }
    return state.bytes ?? new Uint8Array(0);
  }
  async text() { const text = decodeText(await this.bytes()); return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text; }
  async json() { return JSON.parse(await this.text()); }
  async arrayBuffer() { return (await this.bytes()).slice().buffer; }
  async blob() { return new Blob([await this.bytes()], { type: this.headers.get("content-type") ?? "" }); }
  async formData() { return readForm(await this.bytes(), this.headers.get("content-type") ?? ""); }
}
const setBody = (target, body) => {
  const state = { bytes: null, stream: null, isUsed: false };
  hide(target, { [STATE]: { ...target[STATE], ...state } });
  if (body === null || body === undefined) return;
  if (body instanceof ReadableStream) { target[STATE].stream = body; return; }
  const [bytes, type] = encodeBody(body);
  target[STATE].bytes = bytes;
  if (type && !target.headers.has("content-type")) target.headers.set("content-type", type);
};
const copyBody = (from, to) => {
  const state = from[STATE];
  if (state.isUsed) throw new TypeError("The body was already read");
  let { stream } = state;
  if (stream) [state.stream, stream] = stream.tee();
  hide(to, { [STATE]: { ...to[STATE], bytes: state.bytes, stream, isUsed: false } });
  return to;
};
const STATUS_TEXTS = { 200: "OK", 201: "Created", 202: "Accepted", 204: "No Content", 206: "Partial Content", 301: "Moved Permanently", 302: "Found", 304: "Not Modified", 400: "Bad Request", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 409: "Conflict", 410: "Gone", 422: "Unprocessable Content", 429: "Too Many Requests", 500: "Internal Server Error", 502: "Bad Gateway", 503: "Service Unavailable", 504: "Gateway Timeout" };
class Response extends Body {
  constructor(body = null, init = {}) {
    super();
    const status = init.status ?? 200;
    if (status !== 0 && (status < 200 || status > 599)) throw new RangeError("This is not a valid status");
    Object.defineProperties(this, Object.fromEntries(Object.entries({ status, statusText: init.statusText ?? "", headers: new Headers(init.headers), type: "default", url: "", redirected: false }).map(([name, value]) => [name, { value, configurable: true, enumerable: true }])));
    setBody(this, body);
  }
  get ok() { return this.status >= 200 && this.status < 300; }
  clone() {
    const { url, type, redirected } = this;
    const copy = new Response(null, { status: this.status || 200, statusText: this.statusText, headers: this.headers });
    return copyBody(this, describeResponse(copy, { url, type, redirected, status: this.status }));
  }
  static json(value, init = {}) { const headers = new Headers(init.headers); if (!headers.has("content-type")) headers.set("content-type", "application/json"); return new Response(JSON.stringify(value), { ...init, headers }); }
  static error() { return describeResponse(new Response(), { status: 0, type: "error" }); }
  static redirect(url, status = 302) { return new Response(null, { status, headers: { location: new URL(url, document.baseURI).href } }); }
}
const describeResponse = (response, values) => {
  for (const [name, value] of Object.entries(values)) Object.defineProperty(response, name, { value, configurable: true, enumerable: true });
  return response;
};
class Request extends Body {
  constructor(input, init = {}) {
    super();
    const from = input instanceof Request ? input : null;
    const url = from ? from.url : host.parse_url(String(input), document.baseURI)?.[0];
    if (!url) throw new TypeError(`Invalid URL: ${input}`);
    const method = String(init.method ?? from?.method ?? "GET");
    const values = {
      url, method: /^(get|post|put|delete|head|options|patch)$/i.test(method) ? method.toUpperCase() : method,
      headers: new Headers(init.headers ?? from?.headers), signal: init.signal ?? from?.signal ?? new AbortController().signal, referrer: "about:client",
    };
    for (const [name, value] of Object.entries({ mode: "cors", credentials: "same-origin", cache: "default", redirect: "follow", referrerPolicy: "", integrity: "", keepalive: false, destination: "", duplex: "half", priority: "auto" })) values[name] = init[name] ?? from?.[name] ?? value;
    describeResponse(this, values);
    if ((init.body ?? null) !== null && (this.method === "GET" || this.method === "HEAD")) throw new TypeError(`${this.method} requests cannot have a body`);
    setBody(this, init.body ?? null);
    if (from && init.body === undefined) copyBody(from, this);
  }
  clone() { return new Request(this); }
}
expose({ Headers, FormData, Response, Request });

// === Requests ===
const requests = new Map();
/** With `sending`, the page is told how many bytes have been sent. */
const startRequest = (method, url, headers, body, purpose, credentials, cache, answered, sending = null) => {
  const id = host.fetch(method, url, headers, body, purpose, credentials, cache, sending !== null);
  requests.set(id, { answered, sending });
  return id;
};
const forgetRequest = (id) => { if (requests.delete(id)) host.cancel(id); };
/** Called with what a server has answered, or an error. */
const answered = (id, error, status, url, headers, buffer) => {
  const request = requests.get(id);
  requests.delete(id);
  request?.answered(error, { status, url, headers, bytes: buffer ? new Uint8Array(buffer) : new Uint8Array(0) });
};
const sending = (id, bytes) => requests.get(id)?.sending?.(bytes);
const headersOf = (list) => {
  const headers = new Headers();
  for (let i = 0; i < list.length; i += 2) {
    try { headers.append(list[i], list[i + 1]); } catch { /* Servers send all kinds of things. */ }
  }
  return headers;
};
/** Files that the page has made itself, or that are part of an address. */
const localFile = (url) => {
  if (url.startsWith("blob:")) return blobs.get(url.split("#")[0]) ?? null;
  const data = host.data_url(url);
  return data ? new Blob([data[1]], { type: data[0] }) : null;
};
const fetch = async (input, init) => {
  const request = new Request(input, init), { signal, url, method } = request;
  signal.throwIfAborted();
  if (/^(blob|data):/.test(url)) {
    const file = localFile(url);
    if (!file) throw new TypeError(`Could not load ${url.slice(0, 100)}`);
    return describeResponse(new Response(file, { headers: { "content-type": file.type, "content-length": file.size } }), { url, type: "basic" });
  }
  const hasBody = request[STATE].bytes !== null || request[STATE].stream !== null;
  const body = hasBody ? await request.bytes() : null;
  signal.throwIfAborted();
  return new Promise((resolve, reject) => {
    const headers = [...request.headers].flat();
    const id = startRequest(method, url, headers, body, request.mode === "no-cors" ? "notice" : "data", request.credentials, String(request.cache), (error, answer) => {
      if (error) return reject(new TypeError(`Could not load ${url.slice(0, 200)}: ${error}`));
      const isOpaque = request.mode === "no-cors" && answer.status === 0;
      const isRedirect = !isOpaque && answer.url !== url.split("#")[0];
      if (isRedirect && request.redirect === "error") return reject(new TypeError("The server sent the request elsewhere"));
      const isEmpty = [0, 101, 103, 204, 205, 304].includes(answer.status);
      const response = new Response(isEmpty ? null : answer.bytes, { status: answer.status || 200, statusText: STATUS_TEXTS[answer.status] ?? "", headers: headersOf(answer.headers) });
      resolve(describeResponse(response, { url: isOpaque ? "" : answer.url, type: isOpaque ? "opaque" : new URL(answer.url).origin === g.origin ? "basic" : "cors", redirected: isRedirect, status: answer.status }));
    });
    signal.addEventListener("abort", () => { forgetRequest(id); reject(signal.reason); }, { once: true });
  });
};
expose({ fetch: function (input, init) { return fetch(input, init); } });

class XMLHttpRequestEventTarget extends EventTarget {}
handlers(XMLHttpRequestEventTarget.prototype, ["loadstart", "progress", "abort", "error", "load", "timeout", "loadend"]);
class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
const REQUEST = Symbol("request");
const textOf = ({ bytes, mime, got }) => host.read_text(bytes, mime ?? got.get("content-type") ?? "", "utf-8");
class XMLHttpRequest extends XMLHttpRequestEventTarget {
  constructor() {
    super();
    hide(this, { [REQUEST]: { state: 0, id: 0, type: "", bytes: null, response: undefined, status: 0, url: "", got: new Headers(), upload: new XMLHttpRequestUpload(), unsent: null, mime: null } });
    this.timeout = 0;
    this.withCredentials = false;
  }
  get readyState() { return this[REQUEST].state; }
  get status() { return this[REQUEST].status; }
  get statusText() { return STATUS_TEXTS[this.status] ?? ""; }
  get responseURL() { return this[REQUEST].url; }
  get upload() { return this[REQUEST].upload; }
  get responseType() { return this[REQUEST].type; }
  set responseType(type) { this[REQUEST].type = String(type); }
  get responseText() {
    const { type, bytes } = this[REQUEST];
    if (type !== "" && type !== "text") throw new DOMException("The answer is not text", "InvalidStateError");
    return bytes ? (this[REQUEST].text ??= textOf(this[REQUEST])) : "";
  }
  get responseXML() { const { bytes, got, type } = this[REQUEST]; return bytes && (type === "document" || /xml/.test(got.get("content-type") ?? "")) ? new DOMParser().parseFromString(textOf(this[REQUEST]), "text/xml") : null; }
  get response() {
    const request = this[REQUEST], { type, bytes } = request;
    if (type === "" || type === "text") return this.responseText;
    if (!bytes || request.state !== 4) return null;
    if (request.response === undefined) {
      if (type === "json") { try { request.response = JSON.parse(decodeText(bytes)); } catch { request.response = null; } }
      else if (type === "arraybuffer") request.response = bytes.slice().buffer;
      else if (type === "blob") request.response = new Blob([bytes], { type: request.mime ?? request.got.get("content-type") ?? "" });
      else if (type === "document") request.response = new DOMParser().parseFromString(textOf(request), "text/html");
      else request.response = null;
    }
    return request.response;
  }
  open(method, url, isAsync = true) {
    const full = host.parse_link(String(url), document.baseURI)?.[0];
    if (!full) throw new DOMException(`Invalid URL: ${url}`, "SyntaxError");
    forgetRequest(this[REQUEST].id);
    Object.assign(this[REQUEST], { method: String(method).toUpperCase(), full, isAsync, headers: new Headers(), got: new Headers(), bytes: null, text: undefined, response: undefined, status: 0, isSent: false, unsent: null });
    changeState(this, 1);
  }
  setRequestHeader(name, value) { if (this.readyState !== 1) throw new DOMException("The request is not open", "InvalidStateError"); this[REQUEST].headers.append(name, value); }
  getResponseHeader(name) { return this[REQUEST].got.get(name); }
  getAllResponseHeaders() { return [...this[REQUEST].got].map(([name, value]) => `${name}: ${value}\r\n`).join(""); }
  overrideMimeType(type) { this[REQUEST].mime = String(type); }
  abort() {
    const request = this[REQUEST];
    forgetRequest(request.id);
    if (request.isSent && request.state !== 4) finishRequest(this, "abort");
    request.state = 0;
  }
  send(body = null) {
    const request = this[REQUEST];
    if (request.state !== 1 || request.isSent) throw new DOMException("The request is not open", "InvalidStateError");
    request.isSent = true;
    let bytes = null;
    if (body !== null && body !== undefined && request.method !== "GET" && request.method !== "HEAD") {
      const [content, type] = isNode(body) ? [host.encode(new XMLSerializer().serializeToString(body)), "text/html;charset=UTF-8"] : encodeBody(body);
      if (type && !request.headers.has("content-type")) request.headers.set("content-type", type);
      bytes = content;
    }
    const args = [request.method, request.full, [...request.headers].flat(), bytes, "data", this.withCredentials ? "include" : "same-origin", "default"];
    if (/^(blob|data):/.test(request.full)) {
      const file = localFile(request.full);
      const answer = () => receive(this, file ? null : "there is no such file", { status: 200, url: request.full, headers: ["content-type", file?.type ?? ""], bytes: file?.[BYTES] });
      if (request.isAsync) later(answer);
      else answer();
    } else if (!request.isAsync) {
      const answer = host.fetch_now(...args);
      const [error, status, url, headers, buffer] = answer;
      if (error) { finishRequest(this, null); throw new DOMException(error, "NetworkError"); }
      receive(this, null, { status, url, headers, bytes: new Uint8Array(buffer) });
    } else {
      const isWatched = bytes !== null && hasListeners(request.upload);
      request.unsent = bytes?.length ?? null;
      dispatch(this, new ProgressEvent("loadstart"));
      if (bytes) tellUpload(this, "loadstart", 0, bytes.length);
      // The page may have changed its mind by now.
      if (request.state !== 1 || !request.isSent) return;
      request.id = startRequest(...args, (error, answer) => receive(this, error, answer), isWatched ? (sent) => uploaded(this, sent) : null);
      if (this.timeout > 0) setTimer((id) => { if (request.id === id && requests.has(id)) { forgetRequest(id); finishRequest(this, "timeout"); } }, this.timeout, false, [request.id]);
    }
  }
}
const changeState = (xhr, state) => { xhr[REQUEST].state = state; dispatch(xhr, new Event("readystatechange")); };
const tellUpload = (xhr, type, loaded, total) => dispatch(xhr.upload, new ProgressEvent(type, { lengthComputable: total > 0, loaded, total }));
/** Tells a page how much of what it uploads has been sent. */
const uploaded = (xhr, sent) => {
  const request = xhr[REQUEST], total = request.unsent;
  if (total === null) return;
  if (sent < total) return tellUpload(xhr, "progress", sent, total);
  request.unsent = null;
  for (const type of ["progress", "load", "loadend"]) tellUpload(xhr, type, total, total);
};
const finishRequest = (xhr, event) => {
  const targets = xhr[REQUEST].unsent === null ? [xhr] : [xhr.upload, xhr];
  Object.assign(xhr[REQUEST], { isSent: false, bytes: null, status: 0, unsent: null });
  changeState(xhr, 4);
  if (!event) return;
  for (const target of targets) for (const type of [event, "loadend"]) dispatch(target, new ProgressEvent(type));
};
const receive = (xhr, error, answer) => {
  const request = xhr[REQUEST];
  if (error) return finishRequest(xhr, "error");
  uploaded(xhr, Infinity);
  if (!request.isSent) return;
  Object.assign(request, { status: answer.status, url: answer.url, got: headersOf(answer.headers) });
  changeState(xhr, 2);
  request.bytes = answer.bytes;
  changeState(xhr, 3);
  request.isSent = false;
  changeState(xhr, 4);
  const size = { lengthComputable: true, loaded: answer.bytes.length, total: answer.bytes.length };
  for (const type of ["progress", "load", "loadend"]) dispatch(xhr, new ProgressEvent(type, size));
};
handlers(XMLHttpRequest.prototype, ["readystatechange"]);
["UNSENT", "OPENED", "HEADERS_RECEIVED", "LOADING", "DONE"].forEach((name, value) => { hide(XMLHttpRequest, { [name]: value }); hide(XMLHttpRequest.prototype, { [name]: value }); });
expose({ XMLHttpRequest, XMLHttpRequestEventTarget, XMLHttpRequestUpload });

// === Connections that stay open ===
const SOCKET = Symbol("socket");
/** What to do with the news of each connection, by its number. */
const sockets = new Map();
/** Called with what has happened to a connection. */
const hear = (id, what, ...news) => sockets.get(id)?.(what, news);
class WebSocket extends EventTarget {
  constructor(url, protocols = []) {
    super();
    if (arguments.length === 0) throw new TypeError("A WebSocket needs an address");
    const full = host.parse_url(String(url), document.baseURI)?.[0].replace(/^http/, "ws");
    if (!full || !/^wss?:/.test(full) || full.includes("#")) throw new DOMException(`Invalid URL for a WebSocket: ${url}`, "SyntaxError");
    protocols = typeof protocols === "object" && protocols?.[Symbol.iterator] ? [...protocols].map(String) : [String(protocols)];
    if (new Set(protocols).size < protocols.length || !protocols.every((protocol) => TOKEN.test(protocol))) throw new DOMException(`Invalid protocols for a WebSocket: ${protocols}`, "SyntaxError");
    const id = host.connect(full, protocols);
    hide(this, { [SOCKET]: { id, url: full, state: 0, unsent: 0, protocol: "", type: "blob" } });
    sockets.set(id, (what, news) => hearSocket(this, what, news));
  }
  get url() { return this[SOCKET].url; }
  get readyState() { return this[SOCKET].state; }
  get bufferedAmount() { return this[SOCKET].unsent; }
  get extensions() { return ""; }
  get protocol() { return this[SOCKET].protocol; }
  get binaryType() { return this[SOCKET].type; }
  set binaryType(type) { if (type === "blob" || type === "arraybuffer") this[SOCKET].type = type; }
  send(data) {
    if (arguments.length === 0) throw new TypeError("There is nothing to send");
    const socket = this[SOCKET];
    if (socket.state === 0) throw new DOMException("There is no connection yet", "InvalidStateError");
    data = data instanceof Blob ? data[BYTES] : data instanceof ArrayBuffer || ArrayBuffer.isView(data) ? bytesOf(data) : String(data);
    if (socket.state > 1) { socket.unsent += typeof data === "string" ? host.encode(data).length : data.length; return; }
    const size = host.transmit(socket.id, data, socket.unsent);
    if (size === undefined || size === null) giveUp(this, "too much is waiting to be sent");
    else socket.unsent += size;
  }
  close(code, reason) {
    if (code !== undefined) {
      code = Math.round(Math.min(Math.max(Number(code) || 0, 0), 65535));
      if (code !== 1000 && (code < 3000 || code > 4999)) throw new DOMException(`${code} is not a code that pages can use`, "InvalidAccessError");
    }
    reason = reason === undefined ? "" : String(reason);
    if (host.encode(reason).length > 123) throw new DOMException("The reason is too long", "SyntaxError");
    const socket = this[SOCKET];
    if (socket.state > 1) return;
    if (socket.state === 0) return giveUp(this, "the page has closed it before there was a connection");
    socket.state = 2;
    host.hang_up(socket.id, true, code ?? (reason ? 1000 : null), reason);
  }
}
handlers(WebSocket.prototype, ["open", "message", "error", "close"]);
for (const target of [WebSocket, WebSocket.prototype]) hide(target, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
/** Ends a connection at once. The page only hears of that after what it is doing now. */
const giveUp = (it, problem) => {
  it[SOCKET].state = 2;
  host.hang_up(it[SOCKET].id, false, null, "");
  later(() => hear(it[SOCKET].id, "lost", problem));
};
const hearSocket = (it, what, news) => {
  const socket = it[SOCKET];
  if (what === "sent") { socket.unsent -= news[0]; return; }
  if (what === "open") {
    if (socket.state !== 0) return;
    Object.assign(socket, { state: 1, protocol: news[0] });
    dispatch(it, new Event("open"));
    return;
  }
  if (what === "message") {
    if (socket.state !== 1) return;
    const data = typeof news[0] !== "string" && socket.type === "blob" ? new Blob([news[0]]) : news[0];
    dispatch(it, new MessageEvent("message", { data, origin: new URL(socket.url).origin }));
    return;
  }
  sockets.delete(socket.id);
  socket.state = 3;
  if (what === "closed") {
    const [code, reason] = news;
    dispatch(it, new CloseEvent("close", { code: code ?? 1005, reason, wasClean: true }));
    return;
  }
  host.report(`WebSocket ${socket.url.slice(0, 200)}: ${news[0]}`);
  dispatch(it, new Event("error"));
  dispatch(it, new CloseEvent("close", { code: 1006 }));
};
expose({ WebSocket });

/** Connections on which only the server can talk. */
const SOURCE = Symbol("source");
class EventSource extends EventTarget {
  constructor(url, options) {
    super();
    if (arguments.length === 0) throw new TypeError("An EventSource needs an address");
    const full = host.parse_link(String(url), document.baseURI)?.[0];
    if (!full) throw new DOMException(`Invalid URL for an EventSource: ${url}`, "SyntaxError");
    hide(this, { [SOURCE]: { id: 0, url: full, origin: "", state: 0, withCredentials: !!options?.withCredentials, last: "", delay: 3000, failures: 0 } });
    tuneIn(this);
  }
  get url() { return this[SOURCE].url; }
  get readyState() { return this[SOURCE].state; }
  get withCredentials() { return this[SOURCE].withCredentials; }
  close() {
    const source = this[SOURCE];
    source.state = 2;
    if (sockets.delete(source.id)) host.hang_up(source.id, false, null, "");
  }
}
handlers(EventSource.prototype, ["open", "message", "error"]);
for (const target of [EventSource, EventSource.prototype]) hide(target, { CONNECTING: 0, OPEN: 1, CLOSED: 2 });
const tuneIn = (it) => {
  const source = it[SOURCE];
  if (source.state === 2) return;
  source.id = host.tune_in(source.url, source.withCredentials, source.last);
  sockets.set(source.id, (what, news) => hearSource(it, what, news));
};
const hearSource = (it, what, news) => {
  const source = it[SOURCE];
  if (what === "retry") { source.delay = Math.max(news[0], 100); return; }
  if (what === "id" || what === "event") {
    const [last, type, data] = news;
    source.last = last;
    if (what === "event") dispatch(it, new MessageEvent(type || "message", { data, origin: source.origin, lastEventId: last }));
    return;
  }
  if (what === "open") {
    Object.assign(source, { state: 1, failures: 0, origin: new URL(news[0]).origin });
    dispatch(it, new Event("open"));
    return;
  }
  sockets.delete(source.id);
  if (what !== "closed") host.report(`EventSource ${source.url.slice(0, 200)}: ${news[0]}`);
  const isRefused = what === "refused", wasOpen = source.state === 1;
  source.state = isRefused ? 2 : 0;
  // Servers that are in trouble get more and more time to recover.
  const delay = Math.min(source.delay * 2 ** source.failures, Math.max(source.delay, 30000));
  if (!wasOpen) source.failures++;
  if (!isRefused) setTimer(() => tuneIn(it), delay, false, []);
  dispatch(it, new Event("error"));
};
expose({ EventSource });
