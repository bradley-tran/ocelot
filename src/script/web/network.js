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
  readAsDataURL(blob) { finishReading(this, () => dataUrlOf(blob)); }
}
const dataUrlOf = (blob) => `data:${blob.type || "application/octet-stream"};base64,${g.btoa(host.decode(blob[BYTES], "latin1"))}`;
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
    const state = { source, queue: [], readers: [], isClosed: false, failure: null, isPulling: false, pullsAgain: false, wasRead: false, reader: null, limit: strategy.highWaterMark ?? 1 };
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
    const { signal } = options, reader = this.getReader(), writer = target.getWriter();
    let problem = null;
    // This also ends a wait for the next part.
    const stop = (error) => {
      problem ??= { error };
      if (!options.preventCancel) reader.cancel(error).catch(() => {});
    };
    const stopAsked = () => stop(signal.reason);
    writer.closed.catch(stop);
    signal?.addEventListener("abort", stopAsked, { once: true });
    try {
      signal?.throwIfAborted();
      for (;;) {
        const { value, done } = await reader.read();
        if (problem) throw problem.error;
        if (done) break;
        await writer.write(value);
      }
      if (!options.preventClose) await writer.close();
    } catch (error) {
      stop(error);
      if (!options.preventAbort) await writer.abort(problem.error).catch(() => {});
      throw problem.error;
    } finally {
      signal?.removeEventListener("abort", stopAsked);
      reader.releaseLock();
      writer.releaseLock();
    }
  }
  tee() {
    const reader = this.getReader(), controllers = [];
    let reading = null, left = 2;
    const share = ({ value, done }) => {
      reading = null;
      for (const controller of controllers) {
        const { isClosed, failure } = controller[STATE][STATE];
        if (isClosed || failure) continue;
        if (done) controller.close();
        else controller.enqueue(value);
      }
    };
    const pull = () => (reading ??= reader.read().then(share));
    const cancel = (reason) => { left -= 1; if (left === 0) return reader.cancel(reason); };
    return [0, 1].map(() => new ReadableStream({ start(controller) { controllers.push(controller); }, pull, cancel }, { highWaterMark: 0 }));
  }
  values(options) { return partsOf(this, options); }
  [Symbol.asyncIterator]() { return partsOf(this); }
  static from(list) {
    const items = list[Symbol.asyncIterator]?.() ?? list[Symbol.iterator]();
    return new ReadableStream({ async pull(controller) { const { value, done } = await items.next(); if (done) controller.close(); else controller.enqueue(value); } });
  }
}
const partsOf = async function* (stream, options) {
  const reader = stream.getReader();
  let isOver = false;
  try {
    for (;;) {
      isOver = true;
      const { value, done } = await reader.read();
      if (done) return;
      isOver = false;
      yield value;
    }
  } finally {
    // Whoever leaves the loop early does not want the rest.
    if (!isOver && !options?.preventCancel) reader.cancel().catch(() => {});
    reader.releaseLock();
  }
};
/** Whether a stream has less than it should have ready. */
const wantsMore = ({ isClosed, failure, queue, readers, limit }) => !isClosed && !failure && (readers.length > 0 || queue.length < limit);
/** Asks the source for more if there is a need. The source can also answer that later. */
const pull = (stream) => {
  const state = stream[STATE];
  if (!state.source.pull || !wantsMore(state)) return;
  if (state.isPulling) { state.pullsAgain = true; return; }
  state.isPulling = true;
  Promise.resolve().then(() => state.source.pull(state.controller)).then(
    () => { state.isPulling = false; if (state.pullsAgain) { state.pullsAgain = false; pull(stream); } },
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
  state.wasRead = true;
  if (state.failure) throw state.failure.error;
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
    pull(this[STATE]);
  }
  close() { this[STATE][STATE].isClosed = true; serve(this[STATE]); }
  error(error) {
    const state = this[STATE][STATE];
    if (state.isClosed && !state.queue.length) return;
    state.failure ??= { error };
    state.queue.length = 0;
    serve(this[STATE]);
  }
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
    stream[STATE].wasRead = true;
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
  state.last = done.catch((error) => failWriting(stream, error));
  return done;
};
const failWriting = (stream, error) => { stream[STATE].failure ??= { error }; stream[STATE].ended.reject(error); };
const finishWriting = (stream, how, reason) => {
  const state = stream[STATE];
  if (how === "abort") state.failure = null;
  const done = writeTo(stream, () => state.sink[how]?.(how === "abort" ? reason : undefined));
  done.then(() => { if (how === "abort") failWriting(stream, reason); else state.ended.resolve(); }, (error) => state.ended.reject(error));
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
/** Waits until readers have taken what a `TransformStream` made. */
const WANTED = Symbol("wanted");
class TransformStream {
  constructor(transformer = {}, _, strategy = {}) {
    let controller, demand = Promise.withResolvers(), ending = null;
    /** Calls the last function of the transformer. There is only one, however many sides want to end. */
    const end = (name, value) => {
      if (ending) return ending;
      const over = Promise.withResolvers();
      ending = over.promise;
      over.resolve((async () => transformer[name]?.(value))());
      return ending;
    };
    /** Waits until someone has read what is there, so that writers are not faster than readers. */
    const wanted = async () => {
      for (;;) {
        const state = controller[STATE][STATE];
        if (state.isClosed || state.failure || wantsMore(state)) return;
        demand = Promise.withResolvers();
        await demand.promise;
      }
    };
    this.readable = new ReadableStream({
      start(made) { controller = made; },
      pull() { demand.resolve(); },
      cancel: (reason) => { failWriting(this.writable, reason); demand.resolve(); return end("cancel", reason); },
    }, { highWaterMark: strategy?.highWaterMark ?? 0 });
    const fail = controller.error.bind(controller);
    /** Lets readers know when something goes wrong, too. */
    const attempt = async (work) => {
      try {
        await work();
      } catch (error) {
        controller.error(error);
        throw error;
      }
    };
    hide(controller, {
      [WANTED]: wanted,
      terminate: () => { controller.close(); failWriting(this.writable, new TypeError("The stream has ended")); demand.resolve(); },
      error: (error) => { fail(error); failWriting(this.writable, error); demand.resolve(); },
    });
    this.writable = new WritableStream({
      start: () => attempt(() => transformer.start?.(controller)),
      async write(chunk) {
        await wanted();
        await attempt(() => (transformer.transform ? transformer.transform(chunk, controller) : controller.enqueue(chunk)));
      },
      async close() { await attempt(() => end("flush", controller)); if (!controller[STATE][STATE].isClosed) controller.close(); },
      async abort(reason) { try { await end("cancel", reason); } finally { fail(reason); } },
    });
  }
}
/** How many bytes go into packing at once, and how many may wait for readers before it goes on. */
const PACKING_STEP = 1 << 16, MOST_PACKED = 1 << 24;
/** `CompressionStream` or `DecompressionStream`. */
const packingClass = (name, isPacking) => ({ [name]: class {
  #stream;
  constructor(format) {
    const work = host.packing(String(format), isPacking);
    if (!work) throw new TypeError(`The format ${format} is not supported`);
    this.#stream = new TransformStream({
      async transform(chunk, controller) {
        if (!(chunk instanceof ArrayBuffer) && !ArrayBuffer.isView(chunk)) throw new TypeError("This is not an array of bytes");
        // Scripts can change the chunk in the meantime.
        const bytes = bytesOf(chunk).slice();
        let at = 0, done, piece, waiting = 0;
        do {
          [done, piece] = work(bytes.subarray(at, at + PACKING_STEP));
          at += done;
          if (piece.length) controller.enqueue(piece);
          waiting += piece.length;
          // Little data can become very much.
          if (waiting > MOST_PACKED) { await controller[WANTED](); waiting = 0; }
        } while (at < bytes.length || piece.length);
      },
      flush(controller) { const [, rest] = work(); if (rest.length) controller.enqueue(rest); },
      // This gives back its memory.
      cancel() { try { work(); } catch { /* Nobody wants the data any more. */ } },
    });
  }
  get readable() { return this.#stream.readable; }
  get writable() { return this.#stream.writable; }
} })[name];
const streamOf = (bytes) => new ReadableStream({ start(controller) { if (bytes.length) controller.enqueue(bytes.slice()); controller.close(); } });
expose({
  Blob, File, FileReader, ReadableStream, ReadableStreamDefaultController, ReadableByteStreamController, ReadableStreamDefaultReader, WritableStream, WritableStreamDefaultWriter, TransformStream,
  CompressionStream: packingClass("CompressionStream", true), DecompressionStream: packingClass("DecompressionStream", false),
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
/** What the user has entered in a form, before the page can change it. */
const entriesOf = (form, submitter, charset) => {
  const list = [], add = (name, value) => list.push([name, formValue(value)]);
  for (const el of wrapAll(host.controls(form[ID], true))) {
    const kind = el[NAME], name = host.attr(el[ID], "name");
    const type = kind === "input" || kind === "button" ? el.type : kind;
    if (host.is_disabled(el[ID]) || el.closest("datalist")) continue;
    if (isField(el)) {
      const value = el[INTERNALS]?.[STATE].value ?? null;
      if (Array.isArray(value)) for (const [name, part] of value) add(name, part);
      else if (value !== null && name) add(name, value);
    } else if (type === "image") {
      // It sends where it was clicked, whether it has a name or not.
      if (el === submitter) for (const side of ["x", "y"]) add(name ? `${name}.${side}` : side, "0");
    } else if (!name || ["fieldset", "output", "object", "reset", "button"].includes(type)) continue;
    else if (type === "submit") { if (el === submitter) add(name, el.value); }
    else if (type === "checkbox" || type === "radio") { if (el.checked) add(name, el.value); }
    else if (type === "select") {
      const isChoosable = ({ disabled, parentNode }) => !disabled && !(parentNode?.[NAME] === "optgroup" && parentNode.disabled);
      for (const option of el.selectedOptions) if (isChoosable(option)) add(name, option.value);
    } else if (type === "file") {
      const none = [new File([], "", { type: "application/octet-stream" })];
      for (const file of el.files.length ? el.files : none) add(name, file);
    } else add(name, type === "hidden" && name.toLowerCase() === "_charset_" ? charset : el.value);
  }
  return list;
};
/** The forms whose content is being put together. */
const gathering = new Set();
let gather;
class FormData {
  #list = [];
  constructor(form, submitter = null) {
    if (form === undefined || form === null) return;
    if (!(form instanceof HTMLFormElement)) throw new TypeError("This is not a form");
    if (submitter && !/^(submit|image)$/.test(submitter.type)) throw new TypeError("This is not a button that sends a form");
    if (submitter && submitter.form !== form) throw new DOMException("This button belongs to another form", "NotFoundError");
    if (gathering.has(form)) throw new DOMException("This form is already being read", "InvalidStateError");
    this.#list = gather(form, submitter);
  }
  static {
    /** What a form sends with one of its buttons or without one. Nothing if the page is about to find out. */
    gather = (form, submitter, charset = "UTF-8") => {
      if (gathering.has(form)) return null;
      const data = new FormData();
      gathering.add(form);
      try {
        data.#list = entriesOf(form, submitter, charset);
        dispatch(form, new g.FormDataEvent("formdata", { bubbles: true, formData: data }));
      } finally {
        gathering.delete(form);
      }
      return data.#list;
    };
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

/** How large an answer can be if a script wants it in one piece. */
const MOST_BODY = 64 << 20;
class Body {
  get bodyUsed() { const { isUsed, stream } = this[STATE]; return isUsed || !!stream?.[STATE].wasRead; }
  get body() {
    const state = this[STATE];
    if (!state.stream && state.bytes) state.stream = streamOf(state.bytes);
    return state.stream ?? null;
  }
  async bytes() {
    const state = this[STATE];
    if (this.bodyUsed || state.stream?.locked) throw new TypeError("The body was already read");
    state.isUsed = state.bytes !== null || !!state.stream;
    if (state.stream) {
      const parts = [];
      let size = 0;
      for await (const part of state.stream) {
        parts.push(typeof part === "string" ? host.encode(part) : bytesOf(part));
        size += parts.at(-1).length;
        if (size > state.most) throw new TypeError("The answer is too large");
      }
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
  const state = { bytes: null, stream: null, isUsed: false, most: Infinity };
  hide(target, { [STATE]: { ...target[STATE], ...state } });
  if (body === null || body === undefined) return;
  if (body instanceof ReadableStream) { target[STATE].stream = body; return; }
  const [bytes, type] = encodeBody(body);
  target[STATE].bytes = bytes;
  if (type && !target.headers.has("content-type")) target.headers.set("content-type", type);
};
const copyBody = (from, to) => {
  const state = from[STATE];
  if (from.bodyUsed) throw new TypeError("The body was already read");
  let { stream } = state;
  if (stream) [state.stream, stream] = stream.tee();
  hide(to, { [STATE]: { ...to[STATE], bytes: state.bytes, stream, isUsed: false, most: state.most } });
  return to;
};
const VALUES = Symbol("values");
/** Sets values of a request or an answer. Scripts read them through its class, and cannot change them. */
const setValues = (target, values) => hide(target, { [VALUES]: { ...target[VALUES], ...values } });
const readable = (kind, names) => {
  for (const name of names.split(" ")) Object.defineProperty(kind.prototype, name, { configurable: true, enumerable: true, get() { return this[VALUES][name]; } });
};
const STATUS_TEXTS = { 200: "OK", 201: "Created", 202: "Accepted", 204: "No Content", 206: "Partial Content", 301: "Moved Permanently", 302: "Found", 304: "Not Modified", 400: "Bad Request", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 409: "Conflict", 410: "Gone", 422: "Unprocessable Content", 429: "Too Many Requests", 500: "Internal Server Error", 502: "Bad Gateway", 503: "Service Unavailable", 504: "Gateway Timeout" };
class Response extends Body {
  constructor(body = null, init = {}) {
    super();
    const status = init.status ?? 200;
    if (status !== 0 && (status < 200 || status > 599)) throw new RangeError("This is not a valid status");
    setValues(this, { status, statusText: String(init.statusText ?? ""), headers: new Headers(init.headers), type: "default", url: "", redirected: false });
    setBody(this, body);
  }
  get ok() { return this.status >= 200 && this.status < 300; }
  clone() {
    const { url, type, redirected } = this;
    const copy = new Response(null, { status: this.status || 200, statusText: this.statusText, headers: this.headers });
    return copyBody(this, setValues(copy, { url, type, redirected, status: this.status }));
  }
  static json(value, init = {}) { const headers = new Headers(init.headers); if (!headers.has("content-type")) headers.set("content-type", "application/json"); return new Response(JSON.stringify(value), { ...init, headers }); }
  static error() { return setValues(new Response(), { status: 0, type: "error" }); }
  static redirect(url, status = 302) { return new Response(null, { status, headers: { location: new URL(url, baseUrl()).href } }); }
}
readable(Response, "status statusText headers type url redirected");
class Request extends Body {
  constructor(input, init = {}) {
    super();
    const from = input instanceof Request ? input : null;
    const url = from ? from.url : host.parse_url(String(input), baseUrl())?.[0];
    if (!url) throw new TypeError(`Invalid URL: ${input}`);
    const method = String(init.method ?? from?.method ?? "GET");
    const values = {
      url, method: /^(get|post|put|delete|head|options|patch)$/i.test(method) ? method.toUpperCase() : method,
      headers: new Headers(init.headers ?? from?.headers), signal: init.signal ?? from?.signal ?? new AbortController().signal, referrer: "about:client",
    };
    for (const [name, value] of Object.entries({ mode: "cors", credentials: "same-origin", cache: "default", redirect: "follow", referrerPolicy: "", integrity: "", keepalive: false, destination: "", duplex: "half", priority: "auto" })) values[name] = init[name] ?? from?.[name] ?? value;
    setValues(this, values);
    if ((init.body ?? null) !== null && (this.method === "GET" || this.method === "HEAD")) throw new TypeError(`${this.method} requests cannot have a body`);
    setBody(this, init.body ?? null);
    if (from && init.body === undefined) copyBody(from, this);
  }
  clone() { return new Request(this); }
}
readable(Request, "url method headers signal referrer mode credentials cache redirect referrerPolicy integrity keepalive destination duplex priority");
expose({ Headers, FormData, Response, Request });

// === Requests ===
const requests = new Map();
/**
 * With `sending`, the page is told how many bytes have been sent. With `arriving`, it does not have to
 * wait for the whole answer: this gets each part of the rest, and in the end nothing or an error.
 */
const startRequest = (method, url, headers, body, purpose, credentials, cache, answered, { sending = null, arriving = null } = {}) => {
  const id = host.fetch(method, url, headers, body, purpose, credentials, cache, sending !== null, arriving !== null);
  requests.set(id, { answered, sending, arriving });
  return id;
};
const forgetRequest = (id) => { if (requests.delete(id)) host.cancel(id); };
/** Called with what a server has answered, or an error. */
const answered = (id, error, status, url, headers, buffer, isWhole) => {
  const request = requests.get(id);
  if (!request) return;
  const tell = request.answered;
  // The answer can be let go when nobody but this holds it.
  request.answered = null;
  if (error || isWhole) requests.delete(id);
  tell(error, { status, url, headers, bytes: buffer ? new Uint8Array(buffer) : new Uint8Array(0), isWhole });
};
/** Called with the next part of an answer, or with nothing at the end, or an error. */
const arriving = (id, buffer, error) => {
  const request = requests.get(id);
  if (!buffer) requests.delete(id);
  request?.arriving(buffer && new Uint8Array(buffer), error);
};
/** The numbers of requests whose answers nobody can read any more. */
const unreadable = new FinalizationRegistry((id) => { if (requests.delete(id)) host.let_go(id); });
/** The content of an answer that is still arriving. The server has to wait if nobody reads it. */
const arrivingBody = (id) => {
  const parts = [];
  let end = null, reading = null;
  const give = () => {
    if (!parts.length && !end) return;
    const controller = reading ?? stream.deref()?.[STATE].controller;
    if (!parts.length) {
      if (end.error) controller?.error(end.error);
      else controller?.close();
    } else if (reading) {
      const part = parts.length > 1 ? joinBytes(parts) : parts[0];
      parts.length = 0;
      host.taken(id, part.length);
      controller.enqueue(part);
    } else return;
    reading = null;
  };
  const made = new ReadableStream({
    type: "bytes",
    pull(controller) { reading = controller; give(); },
    cancel() { parts.length = 0; reading = null; forgetRequest(id); },
  }, { highWaterMark: 0 });
  // Requests do not hold on to it unless someone is reading.
  const stream = new WeakRef(made);
  unreadable.register(made, id);
  return {
    stream: made,
    take(part, error) { if (part) parts.push(part); else end = { error }; give(); },
    fail(error) { parts.length = 0; end = { error }; give(); },
  };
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
  const file = url.startsWith("blob:") ? host.file(url.split("#")[0]) : host.data_url(url);
  return file ? new Blob([file[1]], { type: file[0] }) : null;
};
const fetch = async (input, init) => {
  const request = new Request(input, init), { signal, url, method } = request;
  signal.throwIfAborted();
  if (/^(blob|data):/.test(url)) {
    const file = localFile(url);
    if (!file) throw new TypeError(`Could not load ${url.slice(0, 100)}`);
    return setValues(new Response(file, { headers: { "content-type": file.type, "content-length": file.size } }), { url, type: "basic" });
  }
  const hasBody = request[STATE].bytes !== null || request[STATE].stream !== null;
  const body = hasBody ? await request.bytes() : null;
  signal.throwIfAborted();
  return new Promise((resolve, reject) => {
    const headers = [...request.headers].flat(), problem = (error) => new TypeError(`Could not load ${url.slice(0, 200)}: ${error}`);
    let take = null, fail = null;
    const id = startRequest(method, url, headers, body, request.mode === "no-cors" ? "notice" : "data", request.credentials, String(request.cache), (error, answer) => {
      if (error) return reject(problem(error));
      const isOpaque = request.mode === "no-cors" && answer.status === 0;
      const isRedirect = !isOpaque && answer.url !== url.split("#")[0];
      if (isRedirect && request.redirect === "error") return reject(new TypeError("The server sent the request elsewhere"));
      const isEmpty = [0, 101, 103, 204, 205, 304].includes(answer.status);
      let content = isEmpty ? null : answer.bytes;
      if (!isEmpty && !answer.isWhole) ({ stream: content, take, fail } = arrivingBody(id));
      const response = new Response(content, { status: answer.status || 200, statusText: STATUS_TEXTS[answer.status] ?? "", headers: headersOf(answer.headers) });
      response[STATE].most = MOST_BODY;
      resolve(setValues(response, { url: isOpaque ? "" : answer.url, type: isOpaque ? "opaque" : new URL(answer.url).origin === g.origin ? "basic" : "cors", redirected: isRedirect, status: answer.status }));
    }, { arriving: (part, error) => take?.(part, error && problem(error)) });
    signal.addEventListener("abort", () => { forgetRequest(id); reject(signal.reason); fail?.(signal.reason); }, { once: true });
  });
};
expose({ fetch: function (input, init) { return fetch(input, init); } });

class XMLHttpRequestEventTarget extends EventTarget {}
handlers(XMLHttpRequestEventTarget.prototype, ["loadstart", "progress", "abort", "error", "load", "timeout", "loadend"]);
class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
const REQUEST = Symbol("request");
const textOf = ({ bytes, mime, got }) => host.read_text(bytes, mime ?? got.get("content-type") ?? "", "utf-8");
/** The text of what has arrived so far. */
const textSoFar = ({ arrival, mime, got }) => {
  if (!arrival) return "";
  const charset = /charset\s*=\s*["']?([^\s"';]+)/i.exec(mime ?? got.get("content-type") ?? "")?.[1] ?? "utf-8";
  arrival.read ??= (host.decoder(charset, false, false) ?? host.decoder("utf-8", false, false))[1];
  for (; arrival.countRead < arrival.parts.length; arrival.countRead++) arrival.text += arrival.read(arrival.parts[arrival.countRead], false);
  return arrival.text;
};
class XMLHttpRequest extends XMLHttpRequestEventTarget {
  constructor() {
    super();
    hide(this, { [REQUEST]: { state: 0, id: 0, type: "", bytes: null, response: undefined, status: 0, url: "", got: new Headers(), arrival: null, upload: new XMLHttpRequestUpload(), unsent: null, timeout: 0, withCredentials: false, mime: null } });
  }
  get timeout() { return this[REQUEST].timeout; }
  set timeout(time) { this[REQUEST].timeout = Math.max(0, +time || 0); }
  get withCredentials() { return this[REQUEST].withCredentials; }
  set withCredentials(isWanted) { this[REQUEST].withCredentials = !!isWanted; }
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
    return bytes ? (this[REQUEST].text ??= textOf(this[REQUEST])) : textSoFar(this[REQUEST]);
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
    const full = host.parse_link(String(url), baseUrl())?.[0];
    if (!full) throw new DOMException(`Invalid URL: ${url}`, "SyntaxError");
    forgetRequest(this[REQUEST].id);
    Object.assign(this[REQUEST], { method: String(method).toUpperCase(), full, isAsync, headers: new Headers(), got: new Headers(), arrival: null, bytes: null, text: undefined, response: undefined, status: 0, isSent: false, unsent: null });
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
      const answer = () => receive(this, file ? null : "there is no such file", { status: 200, url: request.full, headers: ["content-type", file?.type ?? ""], bytes: file?.[BYTES], isWhole: true });
      if (request.isAsync) later(answer);
      else answer();
    } else if (!request.isAsync) {
      const answer = host.fetch_now(...args);
      const [error, status, url, headers, buffer] = answer;
      if (error) { finishRequest(this, null); throw new DOMException(error, "NetworkError"); }
      receive(this, null, { status, url, headers, bytes: new Uint8Array(buffer), isWhole: true });
    } else {
      const isWatched = bytes !== null && hasListeners(request.upload);
      request.unsent = bytes?.length ?? null;
      dispatch(this, new ProgressEvent("loadstart"));
      if (bytes) tellUpload(this, "loadstart", 0, bytes.length);
      // The page may have changed its mind by now.
      if (request.state !== 1 || !request.isSent) return;
      request.id = startRequest(...args, (error, answer) => receive(this, error, answer), {
        sending: isWatched ? (sent) => uploaded(this, sent) : null,
        arriving: (part, error) => { if (part) { host.taken(request.id, part.length); receivePart(this, part); } else receiveEnd(this, error); },
      });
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
  Object.assign(xhr[REQUEST], { isSent: false, arrival: null, bytes: null, status: 0, unsent: null });
  changeState(xhr, 4);
  if (!event) return;
  for (const target of targets) for (const type of [event, "loadend"]) dispatch(target, new ProgressEvent(type));
};
const receive = (xhr, error, answer) => {
  const request = xhr[REQUEST];
  if (error) return finishRequest(xhr, "error");
  uploaded(xhr, Infinity);
  if (!request.isSent) return;
  const got = headersOf(answer.headers), total = answer.isWhole ? answer.bytes.length : Number(got.get("content-length")) || 0;
  const arrival = { parts: [], loaded: 0, total, told: -1, last: -Infinity, timer: 0, read: null, countRead: 0, text: "" };
  Object.assign(request, { status: answer.status, url: answer.url, got, arrival });
  changeState(xhr, 2);
  // The page may have started something else with it by now.
  if (request.arrival !== arrival || !answer.isWhole) return;
  if (total) receivePart(xhr, answer.bytes);
  if (request.arrival === arrival) receiveEnd(xhr, null);
};
const tellArrival = (xhr, type, { loaded, total }) => {
  const isKnown = total > 0 && loaded <= total;
  dispatch(xhr, new ProgressEvent(type, { lengthComputable: isKnown, loaded, total: isKnown ? total : 0 }));
};
/** Tells the page about the parts that have arrived. That does not have to happen for each of them. */
const tellParts = (xhr, arrival) => {
  if (xhr[REQUEST].arrival !== arrival) return;
  timers.delete(arrival.timer);
  Object.assign(arrival, { timer: 0, last: host.now(), told: arrival.loaded });
  if (arrival.loaded) changeState(xhr, 3);
  if (xhr[REQUEST].arrival === arrival) tellArrival(xhr, "progress", arrival);
};
const receivePart = (xhr, part) => {
  const { arrival, id } = xhr[REQUEST];
  if (!arrival) return;
  arrival.parts.push(part);
  arrival.loaded += part.length;
  if (arrival.loaded > MOST_BODY) { forgetRequest(id); finishRequest(xhr, "error"); return; }
  const wait = arrival.last + 50 - host.now();
  if (wait <= 0) tellParts(xhr, arrival);
  else arrival.timer ||= setTimer(() => tellParts(xhr, arrival), wait, false, []);
};
const receiveEnd = (xhr, error) => {
  const request = xhr[REQUEST], { arrival } = request;
  if (!arrival) return;
  timers.delete(arrival.timer);
  if (error) return finishRequest(xhr, "error");
  if (arrival.told !== arrival.loaded) tellParts(xhr, arrival);
  if (request.arrival !== arrival) return;
  Object.assign(request, { bytes: joinBytes(arrival.parts), arrival: null, isSent: false });
  changeState(xhr, 4);
  for (const type of ["load", "loadend"]) if (request.state === 4) tellArrival(xhr, type, arrival);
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
    const full = host.parse_url(String(url), baseUrl())?.[0].replace(/^http/, "ws");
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
    const full = host.parse_link(String(url), baseUrl())?.[0];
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

// === Code ===
/** Waits until the engine has nothing else to do. Each script gets its own turn, and its own time. */
const nextTurn = () => new Promise((resolve) => later(resolve));
const load = (url, charset) =>
  new Promise((resolve, reject) => {
    if (/^(blob|data):/.test(url)) {
      const file = localFile(url);
      if (file) resolve(host.read_text(file[BYTES], file.type, charset));
      else reject(new Error("there is no such file"));
      return;
    }
    startRequest("GET", url, [], null, "script", "include", "default", (error, answer) => {
      if (error || answer.status >= 400) reject(new Error(error ?? `the server answered ${answer.status}`));
      else resolve(host.read_text(answer.bytes, headersOf(answer.headers).get("content-type") ?? "", charset));
    });
  });

/** Modules that wait for what they import. */
let moduleWaiters = [];
const checkModules = () => {
  const all = moduleWaiters;
  moduleWaiters = [];
  for (const waiter of all) {
    if (waiter.urls.every((url) => host.is_ready(url))) waiter.resolve();
    else moduleWaiters.push(waiter);
  }
};
const modulesReady = (urls) => new Promise((resolve) => { moduleWaiters.push({ urls, resolve }); later(checkModules); });
