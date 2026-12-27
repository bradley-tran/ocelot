//! Tests of what scripts can have encrypted, signed and derived.

use super::*;

#[test]
fn scripts_encrypt_and_sign_like_elsewhere() {
    // This is what Node says to the same script.
    let wanted: Vec<_> = include_str!("crypto.txt").lines().collect();
    let log = js(include_str!("crypto.js"));
    let log: Vec<_> = log.lines().collect();
    for (number, (line, wanted)) in log.iter().zip(&wanted).enumerate() {
        assert_eq!(line, wanted, "in line {}", number + 1);
    }
    assert_eq!(log.len(), wanted.len());
}

#[test]
fn keys_can_be_sent_and_kept() {
    let log = js("(async () => {
        const { subtle } = crypto, alg = { name: 'ECDSA', hash: 'SHA-256' }, data = new Uint8Array(3);
        const { publicKey, privateKey } = await subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign', 'verify']);
        const ask = (request) => new Promise((resolve) => { request.onsuccess = () => resolve(request.result); });
        const open = indexedDB.open('keys'); open.onupgradeneeded = () => open.result.createObjectStore('all');
        const db = await ask(open);
        await ask(db.transaction('all', 'readwrite').objectStore('all').put([privateKey, { again: privateKey, publicKey }, 'end'], 'mine'));
        const [key, more, end] = await ask(db.transaction('all').objectStore('all').get('mine'));
        console.log(key instanceof CryptoKey, key === privateKey, more.again === key, key.extractable, key.type, key.usages.join(), JSON.stringify(key.algorithm), end);
        console.log(await subtle.verify(alg, publicKey, await subtle.sign(alg, key, data), data), await subtle.verify(alg, more.publicKey, await subtle.sign(alg, privateKey, data), data));
        const worker = new Worker(URL.createObjectURL(new Blob([`onmessage = async ({ data: [key, alg, data] }) => postMessage([await crypto.subtle.sign(alg, key, data), key]);`])));
        worker.postMessage([key, alg, data]);
        worker.onmessage = async (e) => { console.log(await subtle.verify(alg, publicKey, e.data[0], data), e.data[1].type); worker.terminate(); };
    })().catch((e) => console.log(e.name, e.message))");
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            r#"true false true false private sign {"name":"ECDSA","namedCurve":"P-256"} end"#,
            "true true",
            "true private",
        ]
    );
}

#[test]
fn what_keys_are_made_of_stays_secret() {
    let log = js("(async () => {
        const { subtle } = crypto, key = await subtle.importKey('raw', new Uint8Array(32).fill(7), 'AES-GCM', false, ['encrypt']), iv = new Uint8Array(12);
        const names = []; for (let at = key; at && at !== Object.prototype; at = Object.getPrototypeOf(at)) names.push(...Reflect.ownKeys(at).map(String));
        console.log(names.sort().join(), JSON.stringify(key), Object.keys(key).length);
        const all = [key.type, key.extractable, key.algorithm, key.usages]; console.log(JSON.stringify(all), JSON.stringify(all).includes('7,7'));
        // Scripts can change what they are told, but that changes nothing about the key.
        key.algorithm.name = 'AES-CBC'; key.usages.push('decrypt'); key.extractable = true;
        for (const run of [() => subtle.exportKey('raw', key), () => subtle.exportKey('jwk', key), () => subtle.decrypt({ name: 'AES-GCM', iv }, key, new Uint8Array(20)), () => subtle.encrypt({ name: 'AES-CBC', iv: new Uint8Array(16) }, key, iv), () => subtle.encrypt({ name: 'AES-GCM', iv }, key, iv), async () => new CryptoKey(Symbol('new key'), { type: 'secret' })])
            await run().then((result) => console.log(result.byteLength), (e) => console.log(e.name));
        const copy = structuredClone(key); console.log(copy.extractable, copy.usages.join(), copy.algorithm.name);
    })().catch((e) => console.log(e.name, e.message))");
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "Symbol(Symbol.toStringTag),algorithm,constructor,extractable,type,usages {} 0",
            r#"["secret",false,{"name":"AES-GCM","length":256},["encrypt"]] false"#,
            "InvalidAccessError",
            "InvalidAccessError",
            "InvalidAccessError",
            "InvalidAccessError",
            "28",
            "TypeError",
            "false encrypt AES-GCM",
        ]
    );
}

#[test]
fn pages_go_on_during_long_calculations() {
    let log = js("(async () => {
        const { subtle } = crypto, order = [];
        const password = await subtle.importKey('raw', new Uint8Array(4), 'PBKDF2', false, ['deriveBits']);
        const derive = (iterations) => subtle.deriveBits({ name: 'PBKDF2', hash: 'SHA-256', salt: new Uint8Array(8), iterations }, password, 128);
        const long = derive(2000000).then((bits) => order.push('long ' + bits.byteLength));
        const wrong = subtle.generateKey({ name: 'RSA-PSS', hash: 'SHA-256', modulusLength: 1000, publicExponent: new Uint8Array([1, 0, 1]) }, true, ['sign']).catch((e) => order.push(e.name));
        await derive(10); order.push('short');
        await new Promise((resolve) => setTimeout(resolve, 5)); order.push('timer');
        await Promise.all([long, wrong]); console.log(order.join());
    })().catch((e) => console.log(e.name, e.message))");
    assert_eq!(log, "short,timer,long 16,NotSupportedError");
}

#[test]
fn scripts_cannot_get_at_locked_keys() {
    let log = js("(async () => {
        const { subtle } = crypto, iv = new Uint8Array(12), make = (isOpen) => subtle.importKey('raw', Uint8Array.from({ length: 32 }, (_, i) => i + 7), 'AES-GCM', isOpen, ['encrypt']);
        const locked = await make(false), open = await make(true), ask = (request) => new Promise((resolve) => { request.onsuccess = () => resolve(request.result); });
        const opening = indexedDB.open('keys'); opening.onupgradeneeded = () => opening.result.createObjectStore('all');
        const db = await ask(opening), store = () => db.transaction('all', 'readwrite').objectStore('all');
        // All that the page can put into the way of Ocelot's own scripts.
        const found = new Set(), iterate = Array.prototype[Symbol.iterator];
        const look = (how, value) => {
            if (value instanceof Uint8Array ? value.length === 32 && value[0] === 7 && value[31] === 38 : typeof value === 'string' && value.length < 9999 && /7,8,9,10|BwgJCgsM/.test(value)) found.add(how);
            if (typeof value === 'object' && value !== null && !(value instanceof CryptoKey)) for (const name of ['secret', 'isOpen', 'parts']) if (Object.hasOwn(value, name)) found.add(`${how} ${name}`);
        };
        Array.prototype[Symbol.iterator] = function () { for (let i = 0; i < this.length; i++) look('lists', this[i]); return iterate.call(this); };
        for (const [owner, names] of [[Array.prototype, 'map filter join forEach push reduce concat slice flatMap'], [Map.prototype, 'get set'], [String.prototype, 'split replace'], [JSON, 'parse stringify'], [Uint8Array.prototype, 'set'], [Reflect, 'apply'], [Object, 'assign keys entries']]) for (const name of names.split(' ')) {
            const old = owner[name];
            owner[name] = function (...all) { for (let i = 0; i < all.length; i++) look(name, all[i]); if (Array.isArray(this)) for (let i = 0; i < this.length; i++) look(name, this[i]); const result = old.apply(this, all); look(name, result); return result; };
        }
        for (const name of ['then', 'toJSON']) Object.defineProperty(Object.prototype, name, { configurable: true, get() { look(name, this); if (Array.isArray(this)) for (let i = 0; i < this.length; i++) look(name, this[i]); } });
        for (const name of ['secret', 'isOpen', 'parts', 'may', 'type', 'name']) Object.defineProperty(Object.prototype, name, { configurable: true, set(value) { look(`set ${name}`, this); Object.defineProperty(this, name, { value, writable: true, enumerable: true, configurable: true }); } });
        const use = async (key) => {
            found.clear();
            await subtle.encrypt({ name: 'AES-GCM', iv }, key, iv);
            await ask(store().put([structuredClone(key)], 1));
            const [again] = await ask(store().get(1));
            const { port1, port2 } = new MessageChannel(), arrival = new Promise((resolve) => { port2.onmessage = (e) => resolve(e.data); }); port1.postMessage(again);
            const sent = await arrival, { includes } = Array.prototype;
            Array.prototype.includes = () => true;
            for (const run of [() => subtle.decrypt({ name: 'AES-GCM', iv }, sent, new Uint8Array(20)), () => subtle.exportKey('raw', sent), () => subtle.exportKey('jwk', sent)]) await run().catch((e) => { log += ` ${e.name}`; });
            Array.prototype.includes = includes;
        };
        let log = '';
        await use(locked); log += `, found ${found.size}: ${Array.from(found).join()}; `; await use(open); log += `, found some ${found.size > 0}`;
        console.log(log);
    })().catch((e) => console.log(e.name, e.message, e.stack))");
    assert_eq!(
        log,
        " InvalidAccessError InvalidAccessError InvalidAccessError, found 0: ;  InvalidAccessError, found some true"
    );
}

#[test]
fn kept_keys_can_only_be_used_with_the_secret() {
    let dir = Temp::new("kept-keys");
    let keep = "start(async () => {
        const db = await open(1, (db) => db.createObjectStore('all')), tx = db.transaction('all', 'readwrite');
        const key = await crypto.subtle.importKey('raw', new TextEncoder().encode('sixteen letters!'), 'AES-CBC', false, ['encrypt']);
        db.transaction('all', 'readwrite').objectStore('all').put({ key }, 1).onsuccess = () => console.log('kept');
    });";
    let read = "start(async () => {
        const db = await open(1, () => {}), { key } = await wait(db.transaction('all').objectStore('all').get(1));
        const data = await crypto.subtle.encrypt({ name: 'AES-CBC', iv: new Uint8Array(16) }, key, new Uint8Array(3));
        console.log(key.extractable, key.usages.join(), new Uint8Array(data).toHex());
    });";
    assert_eq!(Running::with_databases(keep, &dir).log, ["log: kept"]);
    let wanted = ["log: false encrypt 3d999ad8fb509e218a3f25c147ecf2fd"];
    assert_eq!(Running::with_databases(read, &dir).log, wanted);

    let mut files = Vec::new();
    let mut dirs = vec![dir.0.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let list = if path.is_dir() { &mut dirs } else { &mut files };
            list.push(path);
        }
    }
    let has = |text: &[u8]| {
        let mut files = files.iter().map(|path| std::fs::read(path).unwrap());
        files.any(|content| content.windows(text.len()).any(|part| part == text))
    };
    assert!(has(b"[\"k\"") && !has(b"sixteen letters!") && !has(b"c2l4dGVlbiBs"));

    // Without the secret, it is just some data that says nothing.
    std::fs::remove_file(dir.0.join("secret")).unwrap();
    let log = Running::with_databases(read, &dir).log;
    assert!(
        log[0].starts_with("log: failed DataError") && log.len() == 1,
        "{log:?}"
    );
}
