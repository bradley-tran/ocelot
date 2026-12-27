// === Messages to other scripts ===
// The page and each of its workers run in threads of their own, other pages in other processes, and nothing
// can be in two of them. So messages from one to another travel as text and bytes, see `jsonOf`.

/** What a message takes along, so that the sender no longer has it. */
const movedOf = (options) => {
  if (options === undefined || options === null) return [];
  const moved = [...(typeof options[Symbol.iterator] === "function" ? options : options.transfer ?? [])];
  const canMove = (item) => (item instanceof ArrayBuffer ? !item.detached && !host.is_lent(item) : item instanceof MessagePort && !item[STATE].hasLeft);
  if (new Set(moved).size < moved.length || !moved.every(canMove)) throw new DOMException("The message cannot take this along", "DataCloneError");
  return moved;
};
const portsIn = (moved) => moved.filter((item) => item instanceof MessagePort);
const emptyBuffers = (moved) => { for (const item of moved) if (item instanceof ArrayBuffer) item.transfer(); };
/** A copy of a message for a script in the same thread. */
const copyMessage = (data, moved) => {
  const copy = copyValue(data, new Map(portsIn(moved).map((port) => [port, port])));
  emptyBuffers(moved);
  return copy;
};
/** Sends a message to another thread with a function that takes the parts it is made of. */
const ship = (data, moved, send) => {
  const buffers = [], leaving = portsIn(moved), text = jsonOf(data, buffers, leaving);
  const waiting = leaving.map((port) => port[STATE].waiting), numbers = leaving.map(sendOff);
  send([text, buffers, numbers]);
  emptyBuffers(moved);
  // What a port has not told anyone yet follows it.
  numbers.forEach((number, index) => { for (const { data, ports } of waiting[index]) ship(data, ports, (parcel) => host.tell_port(number, parcel)); });
};
/** The content of a message from another thread. */
const unship = (text, buffer, numbers) => {
  const ports = numbers.map((number) => makePort({ number, waiting: ahead.get(number) ?? [] }));
  numbers.forEach((number, index) => { ahead.delete(number); numbered.set(number, ports[index]); });
  return { data: valueOfJson(text, new Uint8Array(buffer), ports), ports };
};

/** The ports that have a number, because the one at the other end is or was in another thread. */
const numbered = new Map();
/** Messages that have overtaken the port that they are for, by its number. */
const ahead = new Map();
/** Gives scripts the first message that waits for a port. */
const deliver = (port) => { const event = port[STATE].waiting.shift(); if (event) dispatch(port, event); };
class MessagePort extends EventTarget {
  constructor() { illegal(); }
  postMessage(data, options) {
    const { other, number } = this[STATE], moved = movedOf(options);
    if (moved.includes(this)) throw new DOMException("A port cannot send itself", "DataCloneError");
    // The numbers of the two ends only differ in the last bit.
    if (number !== null) ship(data, moved, (parcel) => host.tell_port(number ^ 1, parcel));
    else if (other) {
      other[STATE].waiting.push(new MessageEvent("message", { data: copyMessage(data, moved), ports: portsIn(moved) }));
      if (other[STATE].isStarted) later(() => deliver(other));
    }
  }
  start() { const state = this[STATE]; state.isStarted = true; state.waiting.forEach(() => later(() => deliver(this))); }
  close() {
    const state = this[STATE];
    if (state.other) state.other[STATE].other = null;
    if (numbered.delete(state.number)) host.close_port(state.number);
    Object.assign(state, { other: null, number: null });
  }
  get onmessage() { return handlerOf(this, "message"); }
  set onmessage(run) { startHandler.call(this, run); this.start(); }
}
handlers(MessagePort.prototype, ["messageerror"]);
const startHandler = (() => { const holder = {}; handlers(holder, ["message"]); return Object.getOwnPropertyDescriptor(holder, "onmessage").set; })();
const makePort = (state) => hide(Object.create(MessagePort.prototype), { [STATE]: { other: null, number: null, isStarted: false, hasLeft: false, waiting: [], ...state } });
/** Takes a port out of this thread, and gives the number that others know it by. */
const sendOff = (port) => {
  const state = port[STATE], { other } = state;
  let { number } = state;
  if (number === null) {
    number = host.new_ports();
    if (other) { Object.assign(other[STATE], { other: null, number: number ^ 1 }); numbered.set(number ^ 1, other); }
  }
  numbered.delete(number);
  Object.assign(state, { other: null, number: null, hasLeft: true, waiting: [] });
  return number;
};
/** Closes ports that nobody gets, by their numbers. Otherwise, messages would wait for them. */
const closeAll = (numbers) => { for (const number of numbers) host.close_port(number); };
class MessageChannel {
  constructor() {
    const [port1, port2] = [makePort(), makePort()];
    port1[STATE].other = port2;
    port2[STATE].other = port1;
    Object.assign(this, { port1, port2 });
  }
}
const channels = new Set();
class BroadcastChannel extends EventTarget {
  constructor(name) { super(); this.name = String(name); channels.add(this); }
  postMessage(data) {
    if (!channels.has(this)) throw new DOMException("The channel is closed", "InvalidStateError");
    for (const other of channels) if (other !== this && other.name === this.name) { const copy = copyValue(data); later(() => tellMessage(other, { data: copy })); }
    // This goes to the workers of the page, and to the other pages of the site with theirs.
    ship(data, [], (parcel) => host.tell_channel(this.name, parcel));
  }
  close() { channels.delete(this); }
}
handlers(BroadcastChannel.prototype, ["message", "messageerror"]);
const tellMessage = (target, { data, ports = [] }) => dispatch(target, new MessageEvent("message", { data, ports, origin: target instanceof BroadcastChannel ? g.origin : "" }));
expose({ MessagePort, MessageChannel, BroadcastChannel });

// === Workers ===
/** The workers that this thread has started, by their numbers. */
const workers = new Map();
class Worker extends EventTarget {
  constructor(url, options) {
    super();
    if (arguments.length === 0) throw new TypeError("A worker needs an address");
    const full = host.parse_link(String(url), baseUrl())?.[0];
    if (!full) throw new DOMException(`Invalid URL for a worker: ${url}`, "SyntaxError");
    const isLocal = /^(blob|data):/.test(full), file = isLocal ? localFile(full) : null;
    if (!isLocal && new URL(full).origin !== g.origin) throw new DOMException(`A worker cannot come from another site: ${full.slice(0, 200)}`, "SecurityError");
    // The page may take back the address of its own file right after this, so the content goes along.
    const code = file ? host.read_text(file[BYTES], file.type, "utf-8") : undefined;
    const number = isLocal && !file ? null : host.hire(full, isLocal ? baseUrl() : full, String(options?.name ?? ""), options?.type === "module", code) ?? null;
    hide(this, { [STATE]: { number } });
    if (number !== null) workers.set(number, this);
    else later(() => workerFailed(this, file ? "there are too many workers" : "there is no such file"));
  }
  postMessage(data, options) {
    const { number } = this[STATE];
    ship(data, movedOf(options), (parcel) => { if (number === null) closeAll(parcel[2]); else host.tell_worker(number, parcel); });
  }
  terminate() { const state = this[STATE]; if (workers.delete(state.number)) host.dismiss(state.number); state.number = null; }
}
handlers(Worker.prototype, ["message", "messageerror", "error"]);
const workerFailed = (worker, problem) => {
  host.report(`worker: ${problem}`);
  dispatch(worker, new Event("error", { cancelable: true }));
};
expose({ Worker });

/** What a worker does with a message from whoever has started it. */
let hearBoss = () => {};
/** Called with what other threads say. The kind says who that is, or what has become of a worker. */
const heed = (kind, who, ...content) => {
  if (kind === "calculated") { calculated(who, ...content); return; }
  if (kind === "channel") {
    for (const channel of [...channels]) if (channel.name === who) tellMessage(channel, unship(...content));
    return;
  }
  if (kind === "port") {
    const port = numbered.get(who);
    if (!port && !host.has_port(who)) {
      // It has gone somewhere else before this was here.
      const [text, buffer, numbers] = content;
      host.tell_port(who, [text, [new Uint8Array(buffer)], numbers]);
      return;
    }
    const waiting = port ? port[STATE].waiting : ahead.get(who) ?? [];
    waiting.push(new MessageEvent("message", unship(...content)));
    if (!port) ahead.set(who, waiting);
    // Those from before come first. The state changes when one of them makes the port go away.
    else if (port[STATE].isStarted) while (port[STATE].waiting.length) deliver(port);
    return;
  }
  if (kind === "boss") { hearBoss(unship(...content)); return; }
  const worker = workers.get(who);
  if (!worker) { if (kind === "worker") closeAll(content[2]); return; }
  if (kind === "worker") tellMessage(worker, unship(...content));
  else if (kind === "failed") workerFailed(worker, content[0]);
  else if (kind === "problem") {
    const [message] = content;
    if (dispatch(worker, new ErrorEvent("error", { cancelable: true, message }))) tellError(message);
  } else if (kind === "over") workers.delete(who);
};
