// What scripts of pages do a lot: build views, change a few of their parts, and work with texts, lists and objects.
let result = 0;

// A view library with components, attributes and a tree like that of a page.
class Element {
  constructor(name) {
    this.name = name;
    this.children = [];
    this.attributes = new Map();
  }
  set(name, value) {
    if (this.attributes.get(name) !== value) this.attributes.set(name, value);
  }
  append(child) {
    this.children.push(child);
    child.parent = this;
  }
  get text() {
    return this.content ?? this.children.map((child) => child.text).join("");
  }
}
const view = (type, props, ...children) => ({ type, props: props || {}, children: children.flat() });
function draw(node, into) {
  if (node == null || node === false) return;
  if (typeof node !== "object") {
    const text = new Element("#text");
    text.content = String(node);
    return into.append(text);
  }
  const { type, props, children } = node;
  if (typeof type === "function") return draw(type({ ...props, children }), into);
  const element = new Element(type);
  for (const name in props) {
    if (name.startsWith("on")) element[name] = props[name];
    else element.set(name, props[name]);
  }
  into.append(element);
  for (const child of children) draw(child, element);
}
const Row = ({ item, onPick }) =>
  view("li", { class: ["row", item.isDone && "done"].filter(Boolean).join(" "), onclick: () => onPick(item.id) },
    view("b", null, item.name),
    view("span", { title: `number ${item.id}` }, item.tags.map((tag) => view("i", { key: tag }, tag.toUpperCase()))));
for (let round = 0; round < 40; round++) {
  const items = Array.from({ length: 300 }, (_, id) => (
    { id, name: "item " + id, isDone: id % 3 === 0, tags: ["a" + id, "b" + (id % 7)] }));
  const root = new Element("main");
  draw(view("ul", null, items.map((item) => view(Row, { item, onPick: (id) => (result += id) }))), root);
  result += root.text.length;
  const copy = JSON.parse(JSON.stringify(items)).sort((a, b) => (a.name < b.name ? -1 : 1));
  const groups = copy.reduce((groups, item) => {
    (groups[item.tags[1]] ??= []).push(item);
    return groups;
  }, {});
  result += Object.entries(groups).map(([name, { length }]) => name.length * length).reduce((a, b) => a + b, 0);
}

// Texts and patterns.
for (let round = 0; round < 60; round++) {
  const words = "the quick brown fox-jumps over_the lazy dog ".repeat(8).split(/[\s_-]+/g);
  for (const word of words) result += word.replace(/[aeiou]/g, (c) => c.toUpperCase()).length;
  const query = new Map("a=1&b=two&c=%20three&d".split("&").map((part) => part.split("=")));
  for (const [name, value = ""] of query) result += /^[a-c]$/.test(name) ? decodeURIComponent(value).trim().length : 1;
}

// Values that know what depends on them.
let current = null;
function signal(value) {
  const users = new Set();
  const read = () => {
    if (current) users.add(current);
    return value;
  };
  const write = (next) => {
    value = typeof next === "function" ? next(value) : next;
    for (const user of [...users]) user();
  };
  return [read, write];
}
function effect(work) {
  const run = () => {
    const before = current;
    current = run;
    try {
      work();
    } finally {
      current = before;
    }
  };
  run();
}
for (let round = 0; round < 20; round++) {
  const cells = Array.from({ length: 200 }, (_, index) => signal(index));
  cells.forEach(([read], index) => effect(() => (result += read() + (index ? cells[index - 1][0]() : 0))));
  for (let index = 0; index < 200; index += 2) cells[index][1]((value) => value + 1);
}

// State that is copied when it changes.
const reduce = (state, { type, id }) => {
  switch (type) {
    case "add":
      return { ...state, byId: { ...state.byId, [id]: { id, count: 0 } }, order: [...state.order, id] };
    case "count": {
      const item = state.byId[id];
      return { ...state, byId: { ...state.byId, [id]: { ...item, count: item.count + 1 } } };
    }
  }
  return state;
};
let state = { byId: {}, order: [] };
for (let index = 0; index < 100; index++) state = reduce(state, { type: "add", id: "key" + index });
for (let index = 0; index < 600; index++) state = reduce(state, { type: "count", id: "key" + (index % 100) });
result += state.order.length;

// A queue with the most urgent task first, as in libraries that draw in small steps.
const heap = [];
const push = (task) => {
  let at = heap.push(task) - 1;
  for (let up; at > 0 && heap[(up = (at - 1) >>> 1)].due > task.due; at = up) {
    heap[at] = heap[up];
    heap[up] = task;
  }
};
const pop = () => {
  const [first] = heap, last = heap.pop();
  for (let at = 0; heap.length && last !== first; ) {
    heap[at] = last;
    let next = 2 * at + 1;
    if (next + 1 < heap.length && heap[next + 1].due < heap[next].due) next++;
    if (next >= heap.length || heap[next].due >= last.due) break;
    heap[at] = heap[next];
    heap[next] = last;
    at = next;
  }
  return first;
};
for (let index = 0; index < 8000; index++) push({ due: (index * 7919) % 8191, flags: index & 31 });
while (heap.length) result += pop().flags & 5 ? 1 : 2;

// Events, private fields, and functions that do not know how many arguments they get.
class Events {
  #listeners = {};
  on(name, listener) {
    (this.#listeners[name] ??= []).push(listener);
    return () => (this.#listeners[name] = this.#listeners[name].filter((other) => other !== listener));
  }
  emit(name, ...args) {
    for (const listener of this.#listeners[name] || []) listener.apply(this, args);
  }
}
const events = new Events();
for (let index = 0; index < 50; index++) {
  events.on("event" + (index % 5), function (a, b) {
    result += a * b + arguments.length;
  });
}
for (let index = 0; index < 8000; index++) events.emit("event" + (index % 5), index, 2);

// Promises, generators and errors.
function* numbers(count) {
  for (let index = 0; index < count; index++) yield index;
}
const load = async (id) => {
  if (id % 50 === 0) throw new Error("number " + id);
  return { id };
};
(async () => {
  for (const id of numbers(6000)) {
    try {
      result += (await load(id)).id;
    } catch (error) {
      result += error.message.length;
    }
  }
  await Promise.all(Array.from(numbers(3000), (id) => load(id).then(({ id }) => id, () => 0)));
})();
