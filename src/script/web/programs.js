// === Programs ===
// WebAssembly. The programs themselves run in `programs.rs`.

/** What each kind of thing in a machine is for scripts. */
const THINGS = {};
/**
 * Everything in a machine that belongs to scripts. Whatever scripts have of a machine leads here, so
 * that the room lasts as long as there is any of that. The machine does not hold on to it.
 */
class Room {
  /** Functions that programs can call, and values that they hold. */
  imports = [];
  values = [];
  /** What scripts have seen of the machine, by number. */
  things = new Map();
  /** The numbers here of functions that belong to other rooms. */
  adopted = new Map();
  machine = host.machine(new WeakRef(this));
  /** Always gives the same object for the same thing. */
  thing(kind, number, name = number) {
    let made = this.things.get(number)?.deref();
    if (!made) {
      made = kind === "function" ? host.program_function(this.machine, number, name) : Object.create(THINGS[kind].prototype);
      this.settle(made, number);
    }
    return made;
  }
  settle(made, number) {
    hide(made, { [STATE]: { room: this, number } });
    this.things.set(number, new WeakRef(made));
  }
  functionOf(number) { return this.thing("function", number); }
  numberOf(value) {
    const state = typeof value === "function" ? value[STATE] : null;
    if (!(state?.room instanceof Room)) throw new TypeError("This is not a function of a WebAssembly program");
    if (state.room === this) return state.number;
    let number = this.adopted.get(value);
    if (number === undefined) {
      number = host.program_adopt(this.machine, value, state.room.machine, state.number);
      this.adopted.set(value, number);
      this.things.set(number, new WeakRef(value));
    }
    return number;
  }
}
/** Memories and other things that scripts make are for programs that will share them, so they are all in one room. */
let commonRoom = null;
const common = () => {
  let room = commonRoom?.deref();
  if (!room) commonRoom = new WeakRef(room = new Room());
  return room;
};

const problemClass = (name) => {
  const made = { [name]: class extends Error {} }[name];
  hide(made.prototype, { name, message: "" });
  return made;
};
const CompileError = problemClass("CompileError"), LinkError = problemClass("LinkError"), RuntimeError = problemClass("RuntimeError");
/** Makes the error for something that went wrong in a program. */
const makeProblem = (kind, text) => new ({ link: LinkError, range: RangeError, run: RuntimeError }[kind])(text);

const isObject = (value) => (typeof value === "object" && value !== null) || typeof value === "function";
/** Reads how large something should be. */
const countOf = (value, name, most = 0xffffffff) => {
  const size = Number(value);
  if (!Number.isFinite(size) || size < 0 || size > most) throw new TypeError(`${name} must be a number from 0 to ${most}`);
  return Math.trunc(size);
};
/** The least and most that something should have, as a script describes it. */
const limitsOf = (description, most) => {
  if (!isObject(description)) throw new TypeError("This needs an object that describes it");
  const { initial = description.minimum } = description;
  if (initial === undefined) throw new TypeError("The property initial is missing");
  const least = countOf(initial, "initial", most), { maximum } = description, limit = maximum === undefined ? undefined : countOf(maximum, "maximum", most);
  if (limit < least) throw new RangeError("The maximum is less than what it starts with");
  return [least, limit];
};
const stateOf = (value, kind) => {
  const state = value instanceof kind ? value[STATE] : null;
  if (!state) throw new TypeError(`This is not a WebAssembly.${kind.name}`);
  return state;
};

const codeOf = (code) => {
  if (!(code instanceof ArrayBuffer) && !ArrayBuffer.isView(code)) throw new TypeError("The code of a program must be an array of bytes");
  return bytesOf(code);
};
class Module {
  constructor(code) {
    const program = host.compile(codeOf(code));
    if (typeof program === "string") throw new CompileError(`WebAssembly.Module(): ${program}`);
    hide(this, { [STATE]: { program } });
  }
  static imports(module) { return host.program_imports(stateOf(module, Module).program).map(([module, name, kind]) => ({ module, name, kind })); }
  static exports(module) { return host.program_exports(stateOf(module, Module).program).map(([name, kind]) => ({ name, kind })); }
  static customSections(module, name) {
    if (name === undefined) throw new TypeError("The name of the section is missing");
    return host.program_sections(stateOf(module, Module).program, String(name));
  }
}

/** Finds what a program needs in what a script gives it. */
const findImports = (program, given) => {
  const wanted = host.program_imports(program);
  if (given !== undefined && !isObject(given)) throw new TypeError("The imports must be an object");
  if (wanted.length && given === undefined) throw new TypeError("The program needs imports");
  let room = null;
  const found = wanted.map(([from, name, kind]) => {
    const group = given[from];
    if (!isObject(group)) throw new TypeError(`Import "${from}": this is not an object`);
    const value = group[name];
    const refuse = (what) => { throw new LinkError(`Import "${from}" "${name}": ${what}`); };
    if (kind === "function") return typeof value === "function" ? value : refuse("function import requires a callable");
    if (value instanceof THINGS[kind] && value[STATE]) {
      const state = stateOf(value, THINGS[kind]);
      if (room && room !== state.room) refuse("this belongs to another program");
      room = state.room;
      return state.number;
    }
    if (kind !== "global" || (typeof value !== "number" && typeof value !== "bigint")) refuse(`this must be a WebAssembly.${THINGS[kind].name}`);
    return [value];
  });
  room ??= new Room();
  // Programs in the same machine can call each other without asking scripts.
  return [room, found.map((value) => (typeof value === "function" && value[STATE]?.room instanceof Room ? room.numberOf(value) : value))];
};
class Instance {
  constructor(module, imports = undefined) {
    const { program } = stateOf(module, Module);
    const [room, given] = findImports(program, imports);
    const exports = Object.create(null);
    for (const [name, kind, number, at] of host.program_start(room.machine, program, given)) exports[name] = room.thing(kind, number, at);
    hide(this, { [STATE]: { room, exports: Object.freeze(exports) } });
  }
  get exports() { return stateOf(this, Instance).exports; }
}

class Memory {
  constructor(description) {
    const [least, most] = limitsOf(description, 65536);
    // Threads cannot share it here, but some programs only make it to try things out.
    if (description.shared && most === undefined) throw new TypeError("Shared memory needs a maximum");
    const room = common();
    room.settle(this, host.memory_new(room.machine, least, most));
  }
  get buffer() { const { room, number } = stateOf(this, Memory); return host.memory_buffer(room.machine, number); }
  grow(more) { const { room, number } = stateOf(this, Memory); return host.memory_grow(room.machine, number, countOf(more, "The size")); }
}
class Table {
  constructor(description, value = undefined) {
    if (!isObject(description)) throw new TypeError("This needs an object that describes it");
    const element = String(description.element), [least, most] = limitsOf(description), room = common();
    room.settle(this, host.table_new(room.machine, element, least, most, value));
  }
  get length() { const { room, number } = stateOf(this, Table); return host.table_size(room.machine, number); }
  get(at) { const { room, number } = stateOf(this, Table); return host.table_get(room.machine, number, countOf(at, "The place")); }
  set(at, ...given) { const { room, number } = stateOf(this, Table); host.table_set(room.machine, number, countOf(at, "The place"), given[0], given.length > 0); }
  grow(more, value = undefined) { const { room, number } = stateOf(this, Table); return host.table_grow(room.machine, number, countOf(more, "The size"), value); }
}
class Global {
  constructor(description, value = undefined) {
    if (!isObject(description)) throw new TypeError("This needs an object that describes it");
    const canChange = !!description.mutable, kind = String(description.value), room = common();
    room.settle(this, host.global_new(room.machine, kind, canChange, value));
  }
  get value() { const { room, number } = stateOf(this, Global); return host.global_get(room.machine, number); }
  set value(value) { const { room, number } = stateOf(this, Global); host.global_set(room.machine, number, value); }
  valueOf() { const { room, number } = stateOf(this, Global); return host.global_get(room.machine, number); }
}
Object.assign(THINGS, { memory: Memory, table: Table, global: Global });

/** Loads the code of a program that a server sends. */
const codeFrom = async (source) => {
  const answer = await source;
  if (!(answer instanceof Response)) throw new TypeError("This is not an answer of a server");
  if (!answer.ok) throw new TypeError(`The server answered ${answer.status}`);
  const kind = answer.headers.get("content-type") ?? "";
  if (kind.trim().toLowerCase() !== "application/wasm") throw new TypeError(`Incorrect response MIME type. Expected 'application/wasm', but this is '${kind}'`);
  return answer.arrayBuffer();
};
const startCode = async (code, imports) => {
  const module = new Module(code);
  await null;
  return { module, instance: new Instance(module, imports) };
};

const WebAssembly = {
  validate(code) { return typeof host.compile(codeOf(code)) !== "string"; },
  async compile(code) { return new Module(code); },
  async instantiate(source, imports = undefined) { return source instanceof Module ? new Instance(source, imports) : startCode(source, imports); },
  async compileStreaming(source) { return new Module(await codeFrom(source)); },
  async instantiateStreaming(source, imports = undefined) { return startCode(await codeFrom(source), imports); },
};
hide(WebAssembly, { Module, Instance, Memory, Table, Global, CompileError, LinkError, RuntimeError });
const tag = (target, value) => Object.defineProperty(target, Symbol.toStringTag, { value, configurable: true });
tag(WebAssembly, "WebAssembly");
for (const kind of [Module, Instance, Memory, Table, Global]) {
  tag(kind.prototype, `WebAssembly.${kind.name}`);
  hide(kind.prototype, { [STAYS]: true });
  // Unlike most other things, these show up when a script lists them.
  for (const [target, others] of [[kind, ["prototype", "length", "name"]], [kind.prototype, ["constructor"]]]) {
    for (const name of Object.getOwnPropertyNames(target)) if (!others.includes(name)) Object.defineProperty(target, name, { enumerable: true });
  }
}
expose({ WebAssembly });

// A buffer that shows the memory of a program cannot be given away, because the memory can move.
const { apply } = Reflect;
for (const name of ["transfer", "transferToFixedLength", "transferToImmutable"]) {
  const own = ArrayBuffer.prototype[name];
  if (!own) continue;
  hide(ArrayBuffer.prototype, {
    [name](...args) {
      if (host.is_lent(this)) throw new TypeError("The memory of a program cannot be given away");
      return apply(own, this, args);
    },
  });
}
