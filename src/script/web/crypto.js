// === Encryption ===
// The calculations are in `src/crypto.rs`. This decides which key can be used for what, and reads and writes
// the keys that are objects (JWK).

/** What each algorithm can use its keys for. */
const ALGORITHMS = {
  "HMAC": { secret: ["sign", "verify"] },
  "AES-CBC": { secret: ["encrypt", "decrypt", "wrapKey", "unwrapKey"] },
  "AES-CTR": { secret: ["encrypt", "decrypt", "wrapKey", "unwrapKey"] },
  "AES-GCM": { secret: ["encrypt", "decrypt", "wrapKey", "unwrapKey"] },
  "AES-KW": { secret: ["wrapKey", "unwrapKey"] },
  "PBKDF2": { secret: ["deriveKey", "deriveBits"] },
  "HKDF": { secret: ["deriveKey", "deriveBits"] },
  "ECDH": { public: [], private: ["deriveKey", "deriveBits"] },
  "X25519": { public: [], private: ["deriveKey", "deriveBits"] },
  "ECDSA": { public: ["verify"], private: ["sign"] },
  "Ed25519": { public: ["verify"], private: ["sign"] },
  "RSASSA-PKCS1-v1_5": { public: ["verify"], private: ["sign"] },
  "RSA-PSS": { public: ["verify"], private: ["sign"] },
  "RSA-OAEP": { public: ["encrypt", "wrapKey"], private: ["decrypt", "unwrapKey"] },
};
/** The bits for what a key can be used for. */
const MAY = { encrypt: 1, decrypt: 2, sign: 4, verify: 8, deriveKey: 16, deriveBits: 32, wrapKey: 64, unwrapKey: 128 };
const USAGES = Object.keys(MAY);
const HASHES = ["SHA-1", "SHA-256", "SHA-384", "SHA-512"];
const CURVES = ["P-256", "P-384", "P-521"];
/** How many bytes a number of a point has. */
const POINT_SIZES = { "P-256": 32, "P-384": 48, "P-521": 66 };
const RSA_PARTS = ["n", "e", "d", "p", "q", "dp", "dq", "qi"];
const algorithmsFor = (usage) => Object.keys(ALGORITHMS).filter((name) => Object.values(ALGORITHMS[name]).some((usages) => usages.includes(usage)));
const isRsa = (name) => name.startsWith("RSA");
/** These only take what others have made up, and never give it back. */
const isForDeriving = (name) => name === "PBKDF2" || name === "HKDF";
const refuse = (name, message) => { throw new DOMException(message, name); };

/** Only known in here, so that scripts have to use the functions below. */
const NEW_KEY = Symbol("new key");
let keyState, isKey;
/**
 * A key. What it is made of (`secret`) stays with `src/script/crypto.rs`, which also knows whether scripts can get it.
 * They can change nearly everything that is used here, but nothing about that.
 */
class CryptoKey {
  #state;
  constructor(proof, state) { if (proof !== NEW_KEY) illegal(); this.#state = state; }
  static { keyState = (key) => key.#state; isKey = (value) => typeof value === "object" && value !== null && #state in value; }
  get type() { return this.#state.type; }
  get extractable() { return host.is_key_open(this.#state.secret); }
  get algorithm() { return this.#state.algorithm ??= algorithmOf(this.#state); }
  get usages() { return this.#state.usages ??= usagesFor(this.#state); }
}
const canUse = ({ secret }, usage) => (host.key_may(secret) & MAY[usage]) !== 0;
const usagesFor = (state) => USAGES.filter((usage) => canUse(state, usage));
const keyWith = (secret) => {
  const about = host.key_about(secret);
  return new CryptoKey(NEW_KEY, { __proto__: null, type: about[0], name: about[1], hash: about[2], curve: about[3], length: Number(about[4]), exponent: Number(about[5]), secret });
};
/**
 * Makes a key: its `type`, the `name` of the algorithm, the names of its `hash` and `curve`, how many bits it has
 * (`length`), whether scripts can get it (`isOpen`), what it `may` do, and its `parts`.
 */
const makeKey = ({ type, name, hash = "", curve = "", length = 0, isOpen, may, parts }) => {
  const bits = may.reduce((bits, usage) => bits | MAY[usage], 0);
  return keyWith(host.new_key([type, name, hash, curve, `${length}`, `${isRsa(name) ? numberIn(parts[1]) : 0}`], isOpen, bits, parts));
};
const copyKey = (key) => keyWith(keyState(key).secret);
const numberIn = (bytes) => bytes.reduce((number, byte) => number * 256 + byte, 0);
const bytesIn = (number) => { const bytes = []; for (; number > 0; number = Math.floor(number / 256)) bytes.unshift(number % 256); return Uint8Array.from(bytes); };
const algorithmOf = ({ name, hash, curve, length, exponent }) => {
  if (curve) return { name, namedCurve: curve };
  if (isRsa(name)) return { name, modulusLength: length, publicExponent: bytesIn(exponent), hash: { name: hash } };
  if (hash) return { name, length, hash: { name: hash } };
  return length ? { name, length } : { name };
};
/** What `src/crypto.rs` calls a kind of key. */
const kindOf = ({ name, curve }) => curve || (isRsa(name) ? "RSA" : name);

// What takes long happens elsewhere, so that the page can go on.
const calculating = new Map();
const calculate = async (task, kind, numbers, ...parts) => {
  let answer = host.crypto(task, kind, numbers, parts);
  if (typeof answer === "number") { const id = answer; answer = await new Promise((resolve) => calculating.set(id, resolve)); }
  if (typeof answer === "string") refuse(...answer.split("\n"));
  return answer;
};
const calculated = (id, answer) => { calculating.get(id)?.(answer); calculating.delete(id); };

// What scripts ask for
const nameAmong = (algorithm, names) => {
  const name = typeof algorithm === "object" && algorithm !== null ? algorithm.name : algorithm;
  if (name === undefined || name === null) throw new TypeError("The algorithm has no name");
  const wanted = String(name).toLowerCase();
  return names.find((known) => known.toLowerCase() === wanted) ?? refuse("NotSupportedError", `${name} is not supported for this`);
};
const hashFor = ({ hash } = {}) => nameAmong(hash, HASHES);
const isBuffer = (data) => data instanceof ArrayBuffer || ArrayBuffer.isView(data);
/** A copy, because the script can change its own at any time. */
const inputOf = (data, what = "The data") => { if (!isBuffer(data)) throw new TypeError(`${what} has to be a buffer`); return bytesOf(data).slice(); };
/** The parameters as they are now, for what has to wait before it uses them. */
const paramsNow = (algorithm) => {
  const params = Object.create(Object(algorithm));
  for (const name of ["iv", "counter", "additionalData", "label"]) if (isBuffer(params[name])) hide(params, { [name]: inputOf(params[name]) });
  return params;
};
const numberOf = (value, what) => {
  const number = Math.trunc(Number(value));
  if (value === undefined || !(number >= 0 && number < 2 ** 32)) throw new TypeError(`${what} is not a valid number`);
  return number;
};
const usagesOf = (usages) => {
  const all = [...usages].map(String), wrong = all.find((usage) => !USAGES.includes(usage));
  if (wrong !== undefined) throw new TypeError(`Keys cannot be used for "${wrong}"`);
  return all;
};
const checkUsages = (name, type, usages) => {
  const wrong = usages.find((usage) => !ALGORITHMS[name][type].includes(usage));
  if (wrong) refuse("SyntaxError", `This key cannot be used for "${wrong}"`);
  if (type !== "public" && !usages.length) refuse("SyntaxError", "The key has to be of some use");
};
/** What is in a key, if it can be used for this. */
const usable = (key, name, usage) => {
  if (!isKey(key)) throw new TypeError("This is not a key");
  const state = keyState(key);
  if (state.name !== name) refuse("InvalidAccessError", `This key is for ${state.name}`);
  if (!canUse(state, usage)) refuse("InvalidAccessError", `This key cannot be used for "${usage}"`);
  return state;
};
/** Nobody needs longer keys, not even longer passwords than 16 times this. */
const MOST_BITS = 1 << 19;
/** How many bits a new secret has. There may be no answer for those that only are for deriving. */
const secretLength = (name, algorithm) => {
  if (isForDeriving(name)) return null;
  if (name === "HMAC") {
    const hash = hashFor(algorithm);
    if (algorithm.length === undefined) return hash === "SHA-1" || hash === "SHA-256" ? 512 : 1024;
    const length = numberOf(algorithm.length, "The length");
    return length > 0 && length <= MOST_BITS ? length : refuse("OperationError", "Keys cannot have this length");
  }
  const length = numberOf(algorithm.length, "The length");
  return [128, 192, 256].includes(length) ? length : refuse("OperationError", "Keys for AES have 128, 192 or 256 bits");
};
/** Leaves only so many bits of what is there. */
const cutBits = (bytes, length) => {
  const cut = bytes.slice(0, Math.ceil(length / 8));
  if (length % 8) cut[cut.length - 1] &= 0xff00 >> length % 8;
  return cut;
};

// Keys as objects (JWK)
const { btoa: toLetters, atob: fromLetters } = g;
const toText = (bytes) => toLetters(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
const fromText = (text, name) => {
  if (typeof text !== "string" || !/^[\w-]*$/.test(text) || text.length % 4 === 1) refuse("DataError", `"${name}" of the key is not valid`);
  return Uint8Array.from(fromLetters(text.replaceAll("-", "+").replaceAll("_", "/")), (letter) => letter.charCodeAt());
};
const jwkNames = ({ name, hash, curve, length }) => {
  const size = hash?.slice(4);
  switch (name) {
    case "HMAC": return [`HS${size}`];
    case "RSASSA-PKCS1-v1_5": return [`RS${size}`];
    case "RSA-PSS": return [`PS${size}`];
    case "RSA-OAEP": return [hash === "SHA-1" ? name : `${name}-${size}`];
    case "ECDSA": return [{ "P-256": "ES256", "P-384": "ES384", "P-521": "ES512" }[curve]];
    case "Ed25519": return ["Ed25519", "EdDSA"];
    case "ECDH": case "X25519": return [];
  }
  return [`A${length}${name.slice(4)}`];
};
const checkJwk = (jwk, type, state) => {
  const wrong = (name) => refuse("DataError", `"${name}" of the key does not fit`);
  if (jwk.kty !== type) wrong("kty");
  const isForSigning = state.may.some((usage) => usage === "sign" || usage === "verify");
  if (state.may.length && jwk.use !== undefined && jwk.use !== (isForSigning ? "sig" : "enc")) wrong("use");
  if (jwk.key_ops !== undefined && !(Array.isArray(jwk.key_ops) && state.may.every((usage) => jwk.key_ops.includes(usage)))) wrong("key_ops");
  if (jwk.ext === false && state.isOpen) wrong("ext");
  const names = jwkNames(state);
  if (jwk.alg !== undefined && names.length && !names.includes(jwk.alg)) wrong("alg");
};
const partsOfJwk = (jwk, { name, curve, type }) => {
  const read = (...names) => names.map((name) => fromText(jwk[name], name));
  if (isRsa(name)) {
    if (jwk.oth !== undefined) refuse("NotSupportedError", "Keys with more than two primes are not supported");
    return read(...type === "private" ? RSA_PARTS : ["n", "e"]);
  }
  if (jwk.crv !== kindOf({ name, curve })) refuse("DataError", "The key is for another curve");
  let [point] = read("x");
  if (curve) {
    const [y] = read("y"), size = POINT_SIZES[curve];
    if (point.length !== size || y.length !== size) refuse("DataError", "The point does not have the right size");
    point = joinBytes([Uint8Array.of(4), point, y]);
  }
  return type === "private" ? [...read("d"), point] : [point];
};
const jwkOf = (state) => {
  const { type, name, curve, secret } = state, parts = host.key_parts(secret);
  const jwk = { key_ops: usagesFor(state), ext: true }, write = (names, parts) => names.forEach((name, index) => { jwk[name] = toText(parts[index]); });
  // There is a name for signatures, but not one for the key itself.
  if (name !== "ECDSA" && name !== "X25519" && name !== "ECDH") [jwk.alg] = jwkNames(state);
  if (type === "secret") { jwk.kty = "oct"; write(["k"], parts); return jwk; }
  if (isRsa(name)) { jwk.kty = "RSA"; write(RSA_PARTS.slice(0, parts.length), parts); return jwk; }
  const point = parts.at(-1), size = POINT_SIZES[curve];
  Object.assign(jwk, { kty: curve ? "EC" : "OKP", crv: kindOf(state) });
  if (curve) write(["x", "y"], [point.slice(1, 1 + size), point.slice(1 + size)]);
  else write(["x"], [point]);
  if (type === "private") write(["d"], parts);
  return jwk;
};

/** Makes a key from data in one of the formats. */
const readKey = async (format, data, algorithm, isOpen, may) => {
  const name = nameAmong(algorithm, Object.keys(ALGORITHMS)), state = { name, isOpen, may };
  const cannot = () => refuse("NotSupportedError", `Keys for ${name} cannot be read as "${format}"`);
  if (isRsa(name) || name === "HMAC") state.hash = hashFor(algorithm);
  if (ALGORITHMS[name].secret) {
    if (format !== "raw" && (format !== "jwk" || isForDeriving(name))) cannot();
    state.type = "secret";
    checkUsages(name, "secret", may);
    const bytes = format === "raw" ? data : fromText(data.k, "k"), bits = bytes.length * 8;
    if (bits > MOST_BITS * 16) refuse("OperationError", "The key is too long");
    if (name === "HMAC") {
      state.length = algorithm.length === undefined ? bits : numberOf(algorithm.length, "The length");
      if (!bits || state.length > bits || state.length <= bits - 8) refuse("DataError", "The key does not have the right length");
    } else if (isForDeriving(name)) {
      if (isOpen) refuse("SyntaxError", "Scripts can never get a key like this back");
    } else {
      if (![128, 192, 256].includes(bits)) refuse("DataError", "Keys for AES have 128, 192 or 256 bits");
      state.length = bits;
    }
    if (format === "jwk") checkJwk(data, "oct", state);
    state.parts = [bytes];
    return makeKey(state);
  }
  if (name === "ECDSA" || name === "ECDH") state.curve = nameAmong(algorithm.namedCurve, CURVES);
  if (format === "raw" && isRsa(name)) cannot();
  state.type = format === "pkcs8" || (format === "jwk" && data.d !== undefined) ? "private" : "public";
  checkUsages(name, state.type, may);
  const kind = kindOf(state);
  if (format === "jwk") {
    checkJwk(data, isRsa(name) ? "RSA" : state.curve ? "EC" : "OKP", state);
    state.parts = await calculate(`${state.type} key`, kind, [], ...partsOfJwk(data, state));
  } else state.parts = await calculate({ raw: "public key", spki: "read public", pkcs8: "read private" }[format], kind, [], data);
  if (isRsa(name)) state.length = state.parts[0].length * 8 - Math.clz32(state.parts[0][0]) + 24;
  return makeKey(state);
};
/** Gives a key in one of the formats: an object, or its bytes. */
const writeKey = async (format, key) => {
  if (!isKey(key)) throw new TypeError("This is not a key");
  const state = keyState(key), { type, name, secret } = state, need = (wanted) => { if (type !== wanted) refuse("InvalidAccessError", `This is not a ${wanted} key`); };
  if (isForDeriving(name)) refuse("NotSupportedError", `Keys for ${name} cannot be written`);
  if (!host.is_key_open(secret)) refuse("InvalidAccessError", "Scripts are not allowed to get this key");
  switch (format) {
    case "jwk": return jwkOf(state);
    case "raw":
      if (type === "private") need("public");
      if (isRsa(name)) refuse("NotSupportedError", `Keys for ${name} cannot be written as "raw"`);
      return host.key_parts(secret)[0];
    case "spki": case "pkcs8":
      if (type === "secret") refuse("NotSupportedError", `Keys for ${name} cannot be written as "${format}"`);
      need(format === "spki" ? "public" : "private");
      return (await calculate(format === "spki" ? "write public" : "write private", kindOf(state), [], secret))[0];
  }
  throw new TypeError(`"${format}" is not a format of keys`);
};
const checkFormat = (format) => { if (!["raw", "spki", "pkcs8", "jwk"].includes(format)) throw new TypeError(`"${format}" is not a format of keys`); };

/** Encrypts data, or gets it back. */
const lockWith = async (state, params, data, isLocking) => {
  const { name, hash, secret } = state, start = (bytes) => (bytes.length === 16 ? bytes : refuse("OperationError", "What it starts with has to have 16 bytes"));
  const run = async (...what) => (await calculate(...what))[0];
  switch (name) {
    case "AES-CBC": return run(isLocking ? "chain" : "unchain", "", [], secret, start(inputOf(params.iv, "iv")), data);
    case "AES-CTR": return run("count", "", [numberOf(params.length, "The length")], secret, start(inputOf(params.counter, "counter")), data);
    case "AES-GCM": {
      const { tagLength = 128, additionalData } = params, tag = numberOf(tagLength, "tagLength");
      if (![32, 64, 96, 104, 112, 120, 128].includes(tag)) refuse("OperationError", "The tag cannot have this length");
      return run(isLocking ? "lock" : "unlock", "", [tag / 8], secret, inputOf(params.iv, "iv"), additionalData === undefined ? new Uint8Array(0) : inputOf(additionalData, "additionalData"), data);
    }
    case "AES-KW": return run(isLocking ? "wrap" : "unwrap", "", [], secret, data);
  }
  return run(isLocking ? "encrypt" : "decrypt", hash, [], data, params.label === undefined ? new Uint8Array(0) : inputOf(params.label, "label"), secret);
};
/** Signs data, or checks a signature. */
const signWith = async (state, params, data, signature) => {
  const { name, hash, secret } = state, given = signature ? [signature] : [];
  if (name === "HMAC") return calculate(signature ? "check with secret" : "sign with secret", hash, [], secret, ...given, data);
  if (isRsa(name)) {
    // No key has room for more salt than that.
    const salt = name === "RSA-PSS" ? [Math.min(numberOf(params.saltLength, "saltLength"), 0xffff)] : [];
    return calculate(signature ? "check with RSA" : "sign with RSA", hash, salt, ...given, data, secret);
  }
  const message = name === "ECDSA" ? (await calculate("hash", hashFor(params), [], data))[0] : data;
  return calculate(signature ? "check" : "sign", kindOf(state), [], secret, ...given, message);
};
const deriveWith = async (state, params, length) => {
  const { name, curve, secret } = state;
  if (!isForDeriving(name)) {
    if (!isKey(params.public)) throw new TypeError("The other key is missing");
    const other = keyState(params.public);
    if (other.type !== "public" || other.name !== name || other.curve !== curve) refuse("InvalidAccessError", "The keys do not fit together");
    const [shared] = await calculate("agree", kindOf(state), [], secret, other.secret);
    if (length === null) return shared;
    return length <= shared.length * 8 ? cutBits(shared, length) : refuse("OperationError", "The keys do not have that many bits in common");
  }
  const hash = hashFor(params), salt = inputOf(params.salt, "salt");
  const more = name === "HKDF" ? inputOf(params.info, "info") : numberOf(params.iterations, "iterations");
  if (length === null || length % 8) refuse("OperationError", "The length has to be whole bytes");
  if (name === "HKDF") return (await calculate("derive", hash, [length / 8], secret, salt, more))[0];
  return (await calculate("derive from password", hash, [more, length / 8], secret, salt))[0];
};

class SubtleCrypto {
  constructor() { illegal(); }
  async digest(algorithm, data) { return (await calculate("hash", nameAmong(algorithm, HASHES), [], inputOf(data)))[0].buffer; }
  async generateKey(algorithm, extractable, usages) {
    const name = nameAmong(algorithm, Object.keys(ALGORITHMS).filter((name) => !isForDeriving(name))), may = usagesOf(usages), can = ALGORITHMS[name], state = { name, isOpen: !!extractable };
    if (isRsa(name) || name === "HMAC") state.hash = hashFor(algorithm);
    if (can.secret) {
      checkUsages(name, "secret", may);
      const length = secretLength(name, algorithm);
      return makeKey({ ...state, type: "secret", length, may, parts: [cutBits(host.random(Math.ceil(length / 8)), length)] });
    }
    const numbers = [], mine = may.filter((usage) => can.private.includes(usage)), theirs = may.filter((usage) => can.public.includes(usage));
    checkUsages(name, "private", may.filter((usage) => !can.public.includes(usage)));
    if (name === "ECDSA" || name === "ECDH") state.curve = nameAmong(algorithm.namedCurve, CURVES);
    if (isRsa(name)) {
      numbers.push(state.length = numberOf(algorithm.modulusLength, "modulusLength"));
      if (numberIn(inputOf(algorithm.publicExponent, "publicExponent")) !== 65537) refuse("NotSupportedError", "Only 65537 is supported as the exponent");
    }
    const parts = await calculate("generate", kindOf(state), numbers);
    return {
      publicKey: makeKey({ ...state, type: "public", isOpen: true, may: theirs, parts: isRsa(name) ? parts.slice(0, 2) : parts.slice(1) }),
      privateKey: makeKey({ ...state, type: "private", may: mine, parts }),
    };
  }
  async importKey(format, data, algorithm, extractable, usages) {
    checkFormat(format);
    const may = usagesOf(usages);
    if (format !== "jwk") return readKey(format, inputOf(data, "The key"), algorithm, !!extractable, may);
    if (typeof data !== "object" || data === null || isBuffer(data)) throw new TypeError("The key has to be an object");
    return readKey(format, data, algorithm, !!extractable, may);
  }
  async exportKey(format, key) {
    checkFormat(format);
    const result = await writeKey(format, key);
    return format === "jwk" ? result : result.buffer;
  }
  async encrypt(algorithm, key, data) { return (await lockWith(usable(key, nameAmong(algorithm, algorithmsFor("encrypt")), "encrypt"), algorithm, inputOf(data), true)).buffer; }
  async decrypt(algorithm, key, data) { return (await lockWith(usable(key, nameAmong(algorithm, algorithmsFor("decrypt")), "decrypt"), algorithm, inputOf(data), false)).buffer; }
  async sign(algorithm, key, data) { return (await signWith(usable(key, nameAmong(algorithm, algorithmsFor("sign")), "sign"), algorithm, inputOf(data)))[0].buffer; }
  async verify(algorithm, key, signature, data) { return (await signWith(usable(key, nameAmong(algorithm, algorithmsFor("verify")), "verify"), algorithm, inputOf(data), inputOf(signature, "The signature"))).length > 0; }
  async deriveBits(algorithm, key, length = null) {
    const state = usable(key, nameAmong(algorithm, algorithmsFor("deriveBits")), "deriveBits");
    return (await deriveWith(state, algorithm, length === null ? null : numberOf(length, "The length"))).buffer;
  }
  async deriveKey(algorithm, key, wanted, extractable, usages) {
    const state = usable(key, nameAmong(algorithm, algorithmsFor("deriveKey")), "deriveKey"), may = usagesOf(usages);
    const name = nameAmong(wanted, Object.keys(ALGORITHMS).filter((name) => ALGORITHMS[name].secret));
    checkUsages(name, "secret", may);
    return readKey("raw", await deriveWith(state, algorithm, secretLength(name, wanted)), wanted, !!extractable, may);
  }
  async wrapKey(format, key, wrapping, algorithm) {
    checkFormat(format);
    const state = usable(wrapping, nameAmong(algorithm, algorithmsFor("wrapKey")), "wrapKey"), params = paramsNow(algorithm), written = await writeKey(format, key);
    return (await lockWith(state, params, format === "jwk" ? host.encode(JSON.stringify(written)) : written, true)).buffer;
  }
  async unwrapKey(format, wrapped, unwrapping, algorithm, wanted, extractable, usages) {
    checkFormat(format);
    const state = usable(unwrapping, nameAmong(algorithm, algorithmsFor("unwrapKey")), "unwrapKey"), may = usagesOf(usages);
    const bytes = await lockWith(state, algorithm, inputOf(wrapped, "The wrapped key"), false);
    if (format !== "jwk") return readKey(format, bytes, wanted, !!extractable, may);
    let jwk;
    try { jwk = JSON.parse(decodeText(bytes)); } catch {}
    if (typeof jwk !== "object" || jwk === null) refuse("DataError", "What was wrapped is not a key");
    return readKey(format, jwk, wanted, !!extractable, may);
  }
}
const subtle = Object.create(SubtleCrypto.prototype);
expose({ CryptoKey, SubtleCrypto });
