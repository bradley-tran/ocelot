// === Places and matrices ===
class DOMPointReadOnly {
  constructor(x = 0, y = 0, z = 0, w = 1) { Object.assign(this, { x: +x, y: +y, z: +z, w: +w }); }
  matrixTransform(matrix) { return DOMMatrix.fromMatrix(matrix).transformPoint(this); }
  toJSON() { const { x, y, z, w } = this; return { x, y, z, w }; }
  static fromPoint({ x, y, z, w } = {}) { return new this(x, y, z, w); }
}
class DOMPoint extends DOMPointReadOnly {}

const MATRIX = Symbol("matrix");
const SAME = Object.freeze([1, 0, 0, 1, 0, 0]);
/** What the second matrix does, and then the first one. */
const joined = ([a, b, c, d, e, f], [g, h, i, j, k, l]) => [a * g + c * h, b * g + d * h, a * i + c * j, b * i + d * j, a * k + c * l + e, b * k + d * l + f];
const inverseOf = ([a, b, c, d, e, f]) => {
  const size = a * d - b * c;
  return size ? [d / size, -b / size, -c / size, a / size, (c * f - d * e) / size, (b * e - a * f) / size] : null;
};
const turnBy = (angle) => [Math.cos(angle), Math.sin(angle), -Math.sin(angle), Math.cos(angle), 0, 0];
/** Everything that can stand for a matrix. All of them are flat here. */
const readMatrix = (value) => {
  if (value === undefined || value === null || value === "" || value === "none") return [...SAME];
  if (typeof value === "string") {
    const [, name, numbers] = /^\s*(matrix|matrix3d)\(([^)]*)\)\s*$/.exec(value) ?? [];
    if (!name) throw new DOMException("This is not a matrix", "SyntaxError");
    return readMatrix(numbers.split(",").map(Number));
  }
  if (value[MATRIX]) return [...value[MATRIX]];
  const list = typeof value[Symbol.iterator] === "function" ? [...value].map(Number) : null;
  if (list?.length === 6) return list;
  if (list?.length === 16) return [0, 1, 4, 5, 12, 13].map((index) => list[index]);
  if (list) throw new TypeError("A matrix has 6 or 16 numbers");
  return [["a", "m11", 1], ["b", "m12", 0], ["c", "m21", 0], ["d", "m22", 1], ["e", "m41", 0], ["f", "m42", 0]].map(([short, long, usual]) => Number(value[short] ?? value[long] ?? usual));
};
class DOMMatrixReadOnly {
  constructor(init) { hide(this, { [MATRIX]: readMatrix(init) }); }
  static fromMatrix(other) { return new this(readMatrix(other)); }
  static fromFloat32Array(numbers) { return new this(numbers); }
  static fromFloat64Array(numbers) { return new this(numbers); }
  get is2D() { return true; }
  get isIdentity() { return this[MATRIX].every((number, index) => number === SAME[index]); }
  multiply(other) { return new DOMMatrix(joined(this[MATRIX], readMatrix(other))); }
  translate(x = 0, y = 0) { return this.multiply([1, 0, 0, 1, +x, +y]); }
  scale(x = 1, y = x, z = 1, fromX = 0, fromY = 0) { return this.multiply([+x, 0, 0, +y, fromX - x * fromX, fromY - y * fromY]); }
  scaleNonUniform(x = 1, y = 1) { return this.multiply([+x, 0, 0, +y, 0, 0]); }
  scale3d(size = 1) { return this.scale(size); }
  /** One number turns it flat. Of three, only the last one does. */
  rotate(x = 0, y, z) { return this.multiply(turnBy(((y === undefined && z === undefined ? x : z ?? 0) * Math.PI) / 180)); }
  rotateFromVector(x = 0, y = 0) { return this.multiply(turnBy(Math.atan2(y, x))); }
  rotateAxisAngle(x = 0, y = 0, z = 0, angle = 0) { return this.rotate(z > 0 ? angle : z < 0 ? -angle : 0); }
  skewX(angle = 0) { return this.multiply([1, 0, Math.tan((angle * Math.PI) / 180), 1, 0, 0]); }
  skewY(angle = 0) { return this.multiply([1, Math.tan((angle * Math.PI) / 180), 0, 1, 0, 0]); }
  flipX() { return this.multiply([-1, 0, 0, 1, 0, 0]); }
  flipY() { return this.multiply([1, 0, 0, -1, 0, 0]); }
  inverse() { return new DOMMatrix(inverseOf(this[MATRIX]) ?? Array(6).fill(NaN)); }
  transformPoint({ x = 0, y = 0, z = 0, w = 1 } = {}) { const [a, b, c, d, e, f] = this[MATRIX]; return new DOMPoint(a * x + c * y + e * w, b * x + d * y + f * w, z, w); }
  toFloat32Array() { return Float32Array.from(this.toFloat64Array()); }
  toFloat64Array() { const [a, b, c, d, e, f] = this[MATRIX]; return Float64Array.of(a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1); }
  toString() { return `matrix(${this[MATRIX].join(", ")})`; }
  toJSON() { const all = {}; for (const name of MATRIX_PARTS.keys()) all[name] = this[name]; return { ...all, is2D: true, isIdentity: this.isIdentity }; }
}
class DOMMatrix extends DOMMatrixReadOnly {
  multiplySelf(other) { this[MATRIX] = joined(this[MATRIX], readMatrix(other)); return this; }
  preMultiplySelf(other) { this[MATRIX] = joined(readMatrix(other), this[MATRIX]); return this; }
  setMatrixValue(text) { this[MATRIX] = readMatrix(String(text)); return this; }
  invertSelf() { this[MATRIX] = this.inverse()[MATRIX]; return this; }
}
for (const name of ["translate", "scale", "scale3d", "rotate", "rotateFromVector", "rotateAxisAngle", "skewX", "skewY"]) {
  hide(DOMMatrix.prototype, { [`${name}Self`](...args) { this[MATRIX] = this[name](...args)[MATRIX]; return this; } });
}
/** The numbers of a matrix by name, with their place in the flat one or what they always are. */
const MATRIX_PARTS = new Map([["a", 0], ["b", 1], ["c", 2], ["d", 3], ["e", 4], ["f", 5], ["m11", 0], ["m12", 1], ["m21", 2], ["m22", 3], ["m41", 4], ["m42", 5]]);
for (const name of ["m13", "m14", "m23", "m24", "m31", "m32", "m33", "m34", "m43", "m44"]) MATRIX_PARTS.set(name, name === "m33" || name === "m44" ? "1" : "0");
for (const [name, place] of MATRIX_PARTS) {
  const get = typeof place === "string" ? () => Number(place) : function () { return this[MATRIX][place]; };
  Object.defineProperty(DOMMatrixReadOnly.prototype, name, { get, configurable: true, enumerable: true });
  Object.defineProperty(DOMMatrix.prototype, name, { get, set(value) { if (typeof place === "number") this[MATRIX][place] = Number(value); }, configurable: true, enumerable: true });
}
expose({ DOMPointReadOnly, DOMPoint, DOMMatrixReadOnly, DOMMatrix });

// === Canvases ===
//
// What draws is in `canvas.rs`: a pen, which knows how to draw now, and the sheet that it draws on.
const SHEET = Symbol("sheet"), PEN = Symbol("pen"), TRACK = Symbol("track"), INK = Symbol("ink"), TEXTS = Symbol("texts"), LOOK = Symbol("look");
const notReadable = () => new DOMException("The canvas shows something from another site", "SecurityError");

class ImageData {
  constructor(first, second, third) {
    const isMade = typeof first === "number";
    const width = isMade ? first : second >>> 0, data = isMade ? null : first;
    const height = isMade ? second : typeof third === "number" ? third : Math.floor(data.length / 4 / width);
    if (data && (!data.length || data.length % 4)) throw new DOMException("These are not whole pixels", "InvalidStateError");
    if (!(width >= 1) || !(height >= 1)) throw new DOMException("There is no picture without pixels", "IndexSizeError");
    if (data && data.length !== width * height * 4) throw new DOMException("The number of pixels is wrong", "IndexSizeError");
    this.width = Math.trunc(width);
    this.height = Math.trunc(height);
    this.data = data ?? new Uint8ClampedArray(this.width * this.height * 4);
    this.colorSpace = "srgb";
  }
}
hide(ImageData.prototype, {
  get [SHEET]() {
    const sheet = host.sheet(this.width, this.height, false);
    host.write_pixels(sheet, bytesOf(this.data), [this.width, 0, 0, 0, 0, this.width, this.height], null);
    return sheet;
  },
});

/** What both paths and pens can do to a path. */
const steps = {
  moveTo(x, y) { host.move_to(this[TRACK], +x, +y); },
  lineTo(x, y) { host.line_to(this[TRACK], +x, +y); },
  quadraticCurveTo(a, b, x, y) { host.quad_to(this[TRACK], +a, +b, +x, +y); },
  bezierCurveTo(a, b, c, d, x, y) { host.curve_to(this[TRACK], [+a, +b, +c, +d, +x, +y]); },
  arc(x, y, radius, start, end, isBack) { ellipse(this, x, y, radius, radius, 0, start, end, isBack); },
  ellipse(x, y, across, down, turn, start, end, isBack) { ellipse(this, x, y, across, down, turn, start, end, isBack); },
  arcTo(a, b, x, y, radius) {
    if (radius < 0) throw new DOMException("A radius cannot be negative", "IndexSizeError");
    host.arc_to(this[TRACK], +a, +b, +x, +y, +radius);
  },
  rect(x, y, width, height) { host.rect_to(this[TRACK], +x, +y, +width, +height); },
  roundRect(x, y, width, height, radii = 0) {
    const given = typeof radii === "object" && radii !== null && typeof radii[Symbol.iterator] === "function" ? [...radii] : [radii];
    if (given.length < 1 || given.length > 4) throw new RangeError("There are four corners");
    const [a, b = a, c = a, d = b] = given.map((radius) => (typeof radius === "object" && radius !== null ? [+(radius.x ?? 0), +(radius.y ?? 0)] : [+radius, +radius]));
    if ([a, b, c, d].flat().some((radius) => radius < 0)) throw new RangeError("A radius cannot be negative");
    host.round_rect(this[TRACK], [+x, +y, +width, +height, ...a, ...b, ...c, ...d]);
  },
  closePath() { host.close(this[TRACK]); },
};
const ellipse = (path, x, y, across, down, turn, start, end, isBack) => {
  if (across < 0 || down < 0) throw new DOMException("A radius cannot be negative", "IndexSizeError");
  const whole = 2 * Math.PI, way = isBack ? start - end : end - start;
  // Going all the way around once is enough. If the end is behind, it is reached from the other side.
  const sweep = way >= whole ? whole : way >= 0 ? way : whole - (-way % whole);
  host.ellipse(path[TRACK], [+x, +y, +across, +down, +turn, +start, isBack ? -sweep : sweep]);
};
class Path2D {
  constructor(from) {
    const track = typeof from === "string" ? host.read_track(from) : host.track();
    if (from instanceof Path2D) host.add_track(track, from[TRACK], [...SAME]);
    hide(this, { [TRACK]: track });
  }
  addPath(path, matrix) { host.add_track(this[TRACK], path[TRACK], readMatrix(matrix)); }
}
hide(Path2D.prototype, steps);

class CanvasGradient {
  constructor() { illegal(); }
  addColorStop(offset, color) {
    offset = Number(offset);
    if (!(offset >= 0 && offset <= 1)) throw new DOMException("This place is not between 0 and 1", "IndexSizeError");
    if (!host.add_stop(this[INK], offset, String(color))) throw new DOMException(`${color} is not a color`, "SyntaxError");
  }
}
class CanvasPattern {
  constructor() { illegal(); }
  setTransform(matrix) { host.move_pattern(this[INK], readMatrix(matrix)); }
}
const makeInk = (made, ink) => hide(Object.create(made.prototype), { [INK]: ink });
const gradientOf = (kind, numbers) => {
  numbers = numbers.map(Number);
  if (!numbers.every(Number.isFinite)) throw new TypeError("These numbers make no sense");
  return makeInk(CanvasGradient, host.gradient(kind, numbers));
};

/** Colors by the text that a script used for them, because most use the same ones all the time. */
const colors = new Map();
const colorOf = (text) => {
  let known = colors.get(text);
  if (known === undefined) {
    const name = host.color_name(text) ?? null;
    known = name === null ? null : { name, ink: host.color(text) };
    if (colors.size > 1000) colors.clear();
    colors.set(text, known);
  }
  return known;
};

const FONT_SIZES = { "xx-small": 9, "x-small": 10, small: 13, medium: 16, large: 18, "x-large": 24, "xx-large": 32, "xxx-large": 48, smaller: 13, larger: 19 };
const FONT_UNITS = { px: 1, pt: 4 / 3, pc: 16, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, q: 96 / 101.6, em: 16, rem: 16, "%": 0.16, ex: 8, ch: 8, vw: 0, vh: 0 };
/** Reads a font the way in which styles write it. Gives nothing for one that is wrong. */
const readFont = (text) => {
  const found = /^\s*((?:[a-z0-9-]+\s+)*?)(?:([\d.]+)(px|pt|pc|in|cm|mm|q|r?em|%|ex|ch|v[wh])|(xx-small|x-small|small|medium|large|x-large|xx-large|xxx-large|smaller|larger))(?:\s*\/\s*[\w.%]+)?\s+(\S.*?)\s*$/i.exec(text);
  if (!found) return null;
  const [, before, number, unit, name, family] = found;
  const size = name ? FONT_SIZES[name.toLowerCase()] : Number(number) * (FONT_UNITS[unit.toLowerCase()] || 16);
  const words = before.toLowerCase().split(/\s+/).filter((word) => word && word !== "normal" && word !== "400");
  if (!Number.isFinite(size)) return null;
  const isBold = words.some((word) => word === "bold" || word === "bolder" || Number(word) >= 600);
  return { size, isBold, isItalic: words.includes("italic") || words.includes("oblique"), text: [...words.map((word) => (word === "700" ? "bold" : word)), `${Number(size.toFixed(4))}px`, family].join(" ") };
};

/** How much of a text is before the point where it is drawn. */
const alignOf = ({ textAlign, direction }) => {
  const isBack = direction === "rtl";
  return { left: 0, center: 0.5, right: 1, start: isBack ? 1 : 0, end: isBack ? 0 : 1 }[textAlign];
};
/** How far the middle of the letters is below the point where they are drawn, for letters of size 1. */
const LIFTS = { top: 0.5, hanging: 0.4, middle: 0, alphabetic: -0.3, ideographic: -0.45, bottom: -0.5 };

const oneOf = (...words) => (value) => (words.includes(String(value)) ? String(value) : undefined);
const numberIf = (isGood) => (value) => { value = Number(value); return Number.isFinite(value) && isGood(value) ? value : undefined; };
const wordIf = (name) => (value, pen) => (host.set_word(pen, name, String(value)) ? String(value) : undefined);
const anyText = (value) => String(value);
/**
 * What scripts can set, with what it is at first. The function gives what it becomes, or nothing if
 * that makes no sense, which scripts count on. The last one tells the pen about it.
 */
const LOOKS = {
  globalAlpha: [1, numberIf((value) => value >= 0 && value <= 1), (pen, value) => host.set_number(pen, "alpha", value)],
  globalCompositeOperation: ["source-over", wordIf("mix")],
  imageSmoothingEnabled: [true, Boolean, (pen, value) => host.set_number(pen, "smooth", value ? 1 : 0)],
  imageSmoothingQuality: ["low", oneOf("low", "medium", "high")],
  lineWidth: [1, numberIf((value) => value > 0), (pen, value) => host.set_number(pen, "width", value)],
  lineCap: ["butt", wordIf("cap")],
  lineJoin: ["miter", wordIf("join")],
  miterLimit: [10, numberIf((value) => value > 0), (pen, value) => host.set_number(pen, "miter", value)],
  lineDashOffset: [0, numberIf(() => true), (pen, value) => host.set_number(pen, "offset", value)],
  textAlign: ["start", oneOf("start", "end", "left", "right", "center"), (pen, value, look) => host.set_number(pen, "align", alignOf(look))],
  direction: ["ltr", oneOf("ltr", "rtl", "inherit"), (pen, value, look) => host.set_number(pen, "align", alignOf(look))],
  textBaseline: ["alphabetic", oneOf(...Object.keys(LIFTS)), (pen, value) => host.set_number(pen, "lift", LIFTS[value])],
  // Shadows and the like would hardly show in blocks.
  shadowBlur: [0, numberIf((value) => value >= 0)], shadowOffsetX: [0, numberIf(() => true)], shadowOffsetY: [0, numberIf(() => true)],
  shadowColor: ["rgba(0, 0, 0, 0)", (value) => colorOf(String(value))?.name],
  filter: ["none", anyText], letterSpacing: ["0px", anyText], wordSpacing: ["0px", anyText], lang: ["inherit", anyText],
  fontKerning: ["auto", oneOf("auto", "normal", "none")], fontStretch: ["normal", anyText], fontVariantCaps: ["normal", anyText], textRendering: ["auto", anyText],
};
const FIRST_LOOK = { fillStyle: "#000000", strokeStyle: "#000000", font: "10px sans-serif", dashes: [], matrix: SAME };
for (const [name, [value]] of Object.entries(LOOKS)) FIRST_LOOK[name] = value;

/** What the pens of canvases on a page and of others have in common. */
const penMembers = {};
for (const [name, [, read, tell]] of Object.entries(LOOKS)) {
  Object.defineProperty(penMembers, name, {
    configurable: true, enumerable: true,
    get() { return this[LOOK][name]; },
    set(value) {
      const look = this[LOOK];
      if (look[name] === value) return;
      const read_value = read(value, this[PEN]);
      if (read_value === undefined) return;
      look[name] = read_value;
      tell?.(this[PEN], read_value, look);
    },
  });
}
for (const name of ["fillStyle", "strokeStyle"]) {
  const isStroke = name === "strokeStyle";
  Object.defineProperty(penMembers, name, {
    configurable: true, enumerable: true,
    get() { return this[LOOK][name]; },
    set(value) {
      if (this[LOOK][name] === value) return;
      const isInk = typeof value === "object" && value !== null && value[INK] !== undefined;
      const found = isInk ? { name: value, ink: value[INK] } : colorOf(String(value));
      if (!found) return;
      this[LOOK][name] = found.name;
      host.set_ink(this[PEN], isStroke, found.ink);
    },
  });
}
Object.defineProperty(penMembers, "font", {
  configurable: true, enumerable: true,
  get() { return this[LOOK].font; },
  set(value) {
    if (this[LOOK].font === value) return;
    const font = readFont(String(value)), pen = this[PEN];
    if (!font) return;
    this[LOOK].font = font.text;
    host.set_number(pen, "size", font.size);
    host.set_number(pen, "bold", font.isBold ? 1 : 0);
    host.set_number(pen, "italic", font.isItalic ? 1 : 0);
  },
});

const move = (pen, matrix) => { pen[LOOK].matrix = matrix; host.move_pen(pen[PEN], matrix); };
/** Moves what a pen draws from now on, unless a number makes no sense. */
const moveBy = (pen, matrix) => { if (matrix.every(Number.isFinite)) move(pen, joined(pen[LOOK].matrix, matrix)); };
/** Scripts can leave out the path, and then the rule comes first. */
const trackAndRule = (first, second) => (first instanceof Path2D ? [first[TRACK], second === "evenodd"] : [null, first === "evenodd"]);
/** Something that can be drawn, or nothing if it has nothing to show yet. */
const sheetIn = (source) => {
  if (typeof source !== "object" || source === null || !(SHEET in source)) throw new TypeError("This cannot be drawn");
  return source[SHEET] ?? null;
};
const wholeNumbers = (numbers) => numbers.map((number) => { number = Math.trunc(Number(number)); return Number.isFinite(number) ? number : 0; });

Object.defineProperties(penMembers, Object.getOwnPropertyDescriptors({
  getContextAttributes() { return { alpha: !this[LOOK].isSolid, colorSpace: "srgb", desynchronized: false, willReadFrequently: false }; },
  isContextLost() { return false; },
  save() { host.save_pen(this[PEN]); this[LOOK] = Object.create(this[LOOK]); },
  restore() { const before = getPrototypeOf(this[LOOK]); if (before !== LOOK_BASE) { this[LOOK] = before; host.restore_pen(this[PEN]); } },
  reset() { const [width, height] = host.sheet_size(this[SHEET]); host.resize_sheet(this[SHEET], width, height); startPen(this); },

  scale(x, y) { moveBy(this, [+x, 0, 0, +y, 0, 0]); },
  rotate(angle) { moveBy(this, turnBy(+angle)); },
  translate(x, y) { moveBy(this, [1, 0, 0, 1, +x, +y]); },
  transform(a, b, c, d, e, f) { moveBy(this, [+a, +b, +c, +d, +e, +f]); },
  setTransform(a, b, c, d, e, f) {
    const matrix = typeof a === "object" || a === undefined ? readMatrix(a) : [+a, +b, +c, +d, +e, +f];
    if (matrix.every(Number.isFinite)) move(this, matrix);
  },
  resetTransform() { move(this, SAME); },
  getTransform() { return new DOMMatrix(this[LOOK].matrix); },

  setLineDash(dashes) {
    dashes = [...dashes].map(Number);
    if (dashes.some((dash) => !(dash >= 0 && dash < Infinity))) return;
    // It goes on with the first one after the last.
    this[LOOK].dashes = dashes.length % 2 ? [...dashes, ...dashes] : dashes;
    host.set_dashes(this[PEN], this[LOOK].dashes);
  },
  getLineDash() { return [...this[LOOK].dashes]; },

  beginPath() { host.begin(this[PEN]); },
  fill(first, second) { host.fill(this[PEN], ...trackAndRule(first, second)); },
  stroke(path) { host.stroke(this[PEN], path instanceof Path2D ? path[TRACK] : null); },
  clip(first, second) { host.clip(this[PEN], ...trackAndRule(first, second)); },
  isPointInPath(...args) {
    const path = args[0] instanceof Path2D ? args.shift()[TRACK] : null, [x, y, rule] = args;
    return host.is_in_track(this[PEN], path, +x, +y, rule === "evenodd");
  },
  isPointInStroke(...args) {
    const path = args[0] instanceof Path2D ? args.shift()[TRACK] : null;
    return host.is_on_track(this[PEN], path, +args[0], +args[1]);
  },
  drawFocusIfNeeded() {}, scrollPathIntoView() {},

  fillRect(x, y, width, height) { host.fill_rect(this[PEN], +x, +y, +width, +height); },
  strokeRect(x, y, width, height) { host.stroke_rect(this[PEN], +x, +y, +width, +height); },
  clearRect(x, y, width, height) { host.clear_rect(this[PEN], +x, +y, +width, +height); },

  createLinearGradient(...numbers) { return gradientOf("linear", numbers.slice(0, 4)); },
  createRadialGradient(...numbers) {
    if (numbers[2] < 0 || numbers[5] < 0) throw new DOMException("A radius cannot be negative", "IndexSizeError");
    return gradientOf("radial", numbers.slice(0, 6));
  },
  createConicGradient(...numbers) { return gradientOf("conic", numbers.slice(0, 3)); },
  createPattern(source, repetition) {
    const kind = repetition || "repeat", sheet = sheetIn(source);
    if (!["repeat", "repeat-x", "repeat-y", "no-repeat"].includes(kind)) throw new DOMException(`${kind} is not a way to repeat`, "SyntaxError");
    return sheet && makeInk(CanvasPattern, host.pattern(sheet, kind === "repeat" || kind === "repeat-x", kind === "repeat" || kind === "repeat-y"));
  },

  drawImage(source, ...places) {
    if (![2, 4, 8].includes(places.length)) throw new TypeError("This is not enough to know where to draw");
    const sheet = sheetIn(source);
    if (!sheet) return;
    const [width, height] = host.sheet_size(sheet);
    places = places.map(Number);
    if (places.length === 2) places.push(width, height);
    host.paste(this[PEN], sheet, places.length === 8 ? places : [0, 0, width, height, ...places]);
  },

  createImageData(width, height) {
    if (typeof width === "object") return new ImageData(width.width, width.height);
    return new ImageData(Math.abs(Math.trunc(width)), Math.abs(Math.trunc(height)));
  },
  getImageData(...area) {
    let [x, y, width, height] = wholeNumbers(area.slice(0, 4));
    if (!width || !height) throw new DOMException("There is no picture without pixels", "IndexSizeError");
    if (width < 0) { x += width; width = -width; }
    if (height < 0) { y += height; height = -height; }
    if (host.is_foreign(this[SHEET])) throw notReadable();
    const pixels = host.read_pixels(this[SHEET], x, y, width, height);
    if (!pixels) throw new RangeError("This is too large");
    const image = new ImageData(new Uint8ClampedArray(pixels.buffer), width, height);
    // Its texts are not among the pixels, but they have to be there again if a script puts these back.
    const texts = host.texts_of(this[SHEET]);
    if (texts) hide(image, { [TEXTS]: { texts, x, y } });
    return image;
  },
  putImageData(image, ...places) {
    const [x, y, left, top, across, down] = wholeNumbers([...places, ...[0, 0, 0, 0, image.width, image.height].slice(places.length)]);
    const right = Math.max(left, left + across), bottom = Math.max(top, top + down);
    const part = [Math.max(0, Math.min(left, left + across)), Math.max(0, Math.min(top, top + down)), Math.min(right, image.width), Math.min(bottom, image.height)];
    const kept = image[TEXTS], isHere = kept && kept.x === x && kept.y === y;
    host.write_pixels(this[SHEET], bytesOf(image.data), [image.width, x, y, ...part], isHere ? kept.texts : null);
  },

  fillText(text, x, y) { host.write(this[PEN], String(text), +x, +y, false); },
  strokeText(text, x, y) { host.write(this[PEN], String(text), +x, +y, true); },
  measureText(text) {
    if (!host.has_scale(this[PEN])) this.canvas?.[FIND_SCALE]?.();
    const [width, height] = host.measure(this[PEN], String(text));
    const { textBaseline } = this[LOOK], align = alignOf(this[LOOK]);
    // Letters are a little lower than their row, and this is where they begin above the point.
    const above = { top: 0, hanging: 0.1, middle: 0.5, alphabetic: 0.75, ideographic: 0.95, bottom: 1 }[textBaseline];
    return Object.assign(Object.create(TextMetrics.prototype), {
      width, actualBoundingBoxLeft: align * width, actualBoundingBoxRight: (1 - align) * width,
      actualBoundingBoxAscent: (above - 0.15) * height, actualBoundingBoxDescent: (0.9 - above) * height,
      fontBoundingBoxAscent: above * height, fontBoundingBoxDescent: (1 - above) * height,
      emHeightAscent: above * height, emHeightDescent: (1 - above) * height,
      hangingBaseline: (above - 0.1) * height, alphabeticBaseline: (above - 0.75) * height, ideographicBaseline: (above - 0.95) * height,
    });
  },
}));
class TextMetrics { constructor() { illegal(); } }
/** Lets the page find out how large a canvas is shown, because letters always have the same size. */
const FIND_SCALE = Symbol("find scale");

const LOOK_BASE = Object.freeze({});
/** Makes a pen draw as if it was new. */
const startPen = (pen) => {
  pen[LOOK] = Object.assign(Object.create(LOOK_BASE), FIRST_LOOK, { isSolid: pen[LOOK]?.isSolid });
  host.reset_pen(pen[PEN]);
  host.set_number(pen[PEN], "lift", LIFTS.alphabetic);
};
const makePen = (made, canvas, isSolid) => {
  const pen = Object.create(made.prototype), sheet = canvas[SHEET], tool = host.pen(sheet);
  Object.defineProperty(pen, "canvas", { value: canvas, enumerable: true, configurable: true });
  hide(pen, { [SHEET]: sheet, [PEN]: tool, [TRACK]: tool, [LOOK]: { isSolid } });
  startPen(pen);
  return pen;
};
class OffscreenCanvasRenderingContext2D { constructor() { illegal(); } }

/** A picture as a file, or nothing if it has no pixels. */
const fileOf = (canvas, kind, quality) => {
  const sheet = canvas[SHEET];
  if (host.is_foreign(sheet)) throw notReadable();
  const file = host.encode_sheet(sheet, String(kind ?? "image/png").toLowerCase(), typeof quality === "number" ? quality : -1);
  return file ? new Blob([file[1]], { type: file[0] }) : null;
};

class ImageBitmap {
  constructor() { illegal(); }
  get width() { return this[SHEET] ? host.sheet_size(this[SHEET])[0] : 0; }
  get height() { return this[SHEET] ? host.sheet_size(this[SHEET])[1] : 0; }
  close() { this[SHEET] = null; }
}
const makeBitmap = (sheet) => hide(Object.create(ImageBitmap.prototype), { [SHEET]: sheet, [STAYS]: true });
/** Shows whole pictures that were made somewhere else, for example by a worker. */
class ImageBitmapRenderingContext {
  constructor() { illegal(); }
  transferFromImageBitmap(bitmap) {
    const to = this.canvas[SHEET], [width, height] = host.sheet_size(to);
    host.resize_sheet(to, width, height);
    if (!bitmap) return;
    const from = bitmap[SHEET];
    if (!from) throw new DOMException("This picture is gone", "InvalidStateError");
    host.paste(host.pen(to), from, [0, 0, ...host.sheet_size(from), 0, 0, width, height]);
    bitmap.close();
  }
}
const makeBitmapRenderer = (canvas) => Object.assign(Object.create(ImageBitmapRenderingContext.prototype), { canvas });
/** A copy of a part of a sheet, in the wanted size. */
const cutSheet = (sheet, [x, y, width, height], [newWidth, newHeight], isUpsideDown) => {
  const made = host.sheet(newWidth, newHeight, false), pen = host.pen(made);
  if (isUpsideDown) host.move_pen(pen, [1, 0, 0, -1, 0, newHeight]);
  host.paste(pen, sheet, [x, y, width, height, 0, 0, newWidth, newHeight]);
  return made;
};
const createImageBitmap = async (source, ...args) => {
  const options = typeof args.at(-1) === "object" ? args.pop() ?? {} : {};
  const sheet = source instanceof Blob ? host.read_picture(source[BYTES], "") ?? null : sheetIn(source);
  if (!sheet) throw new DOMException("This is not a picture", "InvalidStateError");
  const [width, height] = host.sheet_size(sheet);
  let [x, y, across, down] = args.length >= 4 ? wholeNumbers(args) : [0, 0, width, height];
  if (!across || !down) throw new RangeError("There is no picture without pixels");
  if (across < 0) { x += across; across = -across; }
  if (down < 0) { y += down; down = -down; }
  const { resizeWidth, resizeHeight } = options;
  const size = [resizeWidth ?? (resizeHeight ? Math.ceil((across * resizeHeight) / down) : across), resizeHeight ?? (resizeWidth ? Math.ceil((down * resizeWidth) / across) : down)];
  return makeBitmap(cutSheet(sheet, [x, y, across, down], size, options.imageOrientation === "flipY"));
};

class OffscreenCanvas extends EventTarget {
  #width;
  #height;
  #pen = null;
  #bitmaps = null;
  constructor(width, height) {
    super();
    [this.#width, this.#height] = wholeNumbers([width, height]).map((size) => Math.max(0, size));
    hide(this, { [SHEET]: host.sheet(this.#width, this.#height, false) });
  }
  #resize() {
    host.resize_sheet(this[SHEET], this.#width, this.#height);
    if (this.#pen) startPen(this.#pen);
  }
  get width() { return this.#width; }
  set width(value) { this.#width = Math.max(0, wholeNumbers([value])[0]); this.#resize(); }
  get height() { return this.#height; }
  set height(value) { this.#height = Math.max(0, wholeNumbers([value])[0]); this.#resize(); }
  getContext(kind, options) {
    if (kind === "bitmaprenderer") return this.#pen ? null : (this.#bitmaps ??= makeBitmapRenderer(this));
    if (kind !== "2d" || this.#bitmaps) return null;
    if (!this.#pen && options?.alpha === false) this[SHEET] = host.sheet(this.#width, this.#height, true);
    return (this.#pen ??= makePen(OffscreenCanvasRenderingContext2D, this, options?.alpha === false));
  }
  async convertToBlob({ type, quality } = {}) {
    const file = fileOf(this, type, quality);
    if (!file) throw new DOMException("There is no picture without pixels", "IndexSizeError");
    return file;
  }
  transferToImageBitmap() {
    const { width, height } = this, bitmap = makeBitmap(cutSheet(this[SHEET], [0, 0, width, height], [width, height]));
    host.resize_sheet(this[SHEET], width, height);
    return bitmap;
  }
}
handlers(OffscreenCanvas.prototype, ["contextlost", "contextrestored"]);
const canDraw = (made) => {
  for (const name of Object.keys(penMembers)) Object.defineProperty(made.prototype, name, Object.getOwnPropertyDescriptor(penMembers, name));
  hide(made.prototype, steps);
};
canDraw(OffscreenCanvasRenderingContext2D);
expose({
  ImageData, Path2D, CanvasGradient, CanvasPattern, TextMetrics, ImageBitmap, ImageBitmapRenderingContext, OffscreenCanvas, OffscreenCanvasRenderingContext2D,
  createImageBitmap: function (source, ...args) { return createImageBitmap(source, ...args); },
});

