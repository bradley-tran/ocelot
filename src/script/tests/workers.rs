//! Tests of scripts that run in the background.

use std::time::Instant;

use super::*;

/// What a page logs that has these scripts, given by their names.
fn with_scripts(page: &str, scripts: &[(&str, &str)]) -> Running {
    let urls: Vec<_> = scripts
        .iter()
        .map(|(name, _)| format!("https://a.test/dir/{name}"))
        .collect();
    let files: Vec<_> = urls
        .iter()
        .zip(scripts)
        .map(|(url, (_, code))| (url.as_str(), "text/javascript", *code))
        .collect();
    let html = format!(
        "<p id=p></p><script>
            const next = (target) => new Promise((resolve) => target.addEventListener('message', (e) => resolve(e.data), {{ once: true }}));
            const inline = (code, options) => new Worker(URL.createObjectURL(new Blob([code])), options);
            const run = (work) => work().catch((e) => console.log('failed', e.name, e.message, e.stack));
            {page}
        </script>"
    );
    Running::with_files(&html, &files)
}

fn log_of(page: &str, scripts: &[(&str, &str)]) -> Vec<String> {
    let running = with_scripts(page, scripts);
    let log = running.log.iter();
    log.map(|line| line.strip_prefix("log: ").unwrap_or(line).to_owned())
        .collect()
}

#[test]
fn workers_answer_messages() {
    let log = log_of(
        "run(async () => {
            const w = new Worker('w.js?x=1#y', { name: 'adder' });
            console.log(w instanceof EventTarget, String(w));
            w.postMessage([1, 2]); w.postMessage([3, 4]);
            w.onmessage = (e) => { console.log(e.data, e.origin === '', e.ports.length); if (e.data === 7) { p.textContent = 'Done'; w.postMessage('who'); } };
        })",
        &[(
            "w.js?x=1",
            "onmessage = ({ data, isTrusted }) => {
                if (data !== 'who') return postMessage(data[0] + data[1]);
                postMessage(`${name} ${self === globalThis} ${self instanceof DedicatedWorkerGlobalScope} ${location} ${origin} ${navigator.userAgent}`);
                postMessage([typeof window, typeof document, typeof localStorage, typeof MouseEvent, typeof Worker, typeof indexedDB, typeof importScripts].join());
            }",
        )],
    );
    assert_eq!(
        log,
        [
            "true [object Worker]",
            "3 true 0",
            "7 true 0",
            "adder true true https://a.test/dir/w.js?x=1#y https://a.test Test true 0",
            "undefined,undefined,undefined,undefined,function,object,function true 0",
        ]
    );
}

#[test]
fn messages_between_threads_are_copies() {
    let log = log_of(
        r"run(async () => {
            const w = inline(`onmessage = (e) => { const d = e.data; if (d?.list) d.list.push(4); if (d?.buffer) new Uint8Array(d.buffer)[0]++; postMessage(d, d?.buffer ? [d.buffer] : []); }`);
            const back = (data, moved) => { w.postMessage(data, moved); return next(w); };
            const list = [1, , 3], all = { list, again: list, text: 'ä\ud800', none: undefined, big: 5n, zero: -0, date: new Date(5), map: new Map([[{ a: 1 }, new Set(['s'])]]), words: /a\/b/gi, error: new RangeError('no'), stopped: new DOMException('m', 'AbortError'), view: new Uint16Array([1, 2, 3]).subarray(1) };
            all.self = all;
            const got = await back(all);
            console.log(got !== all, got.self === got, got.list === got.again, got.list.join(), 1 in got.list, list.length, got.text === all.text, 'none' in got, got.big === 5n, Object.is(got.zero, -0));
            console.log(got.date.getTime(), [...got.map.keys()][0].a, got.map.values().next().value.has('s'), String(got.words), got.error instanceof RangeError, got.error.message, got.stopped.name, got.view.constructor.name, got.view.join(), got.view.byteOffset);
            const buffer = new Uint8Array([7, 8]).buffer, bytes = new Uint8Array(buffer);
            const moved = await back({ buffer, bytes }, [buffer]);
            console.log(buffer.byteLength, bytes.length, [...moved.bytes].join(), moved.bytes.buffer === moved.buffer);
            const file = await back(new File(['hi'], 'a.txt', { type: 'text/plain' }));
            console.log(file instanceof File, file.name, file.type, await file.text());
            console.log(typeof SharedArrayBuffer, typeof Atomics);
            for (const bad of [() => {}, Symbol(), document.body, { deep: [new WeakMap()] }, new MessageChannel().port1]) try { w.postMessage(bad); console.log('sent'); } catch (e) { console.log(e.name); }
            for (const moved of [[buffer], [new Blob([])], [new ArrayBuffer(1), 5]]) try { w.postMessage(1, { transfer: moved }); console.log('sent'); } catch (e) { console.log(e.name); }
        })",
        &[],
    );
    assert_eq!(
        log,
        [
            "true true true 1,,3,4 false 3 true true true true",
            "5 1 true /a\\/b/gi true no AbortError Uint16Array 2,3 2",
            "0 0 8,8 true",
            "true a.txt text/plain hi",
            "undefined object",
            "DataCloneError",
            "DataCloneError",
            "DataCloneError",
            "DataCloneError",
            "DataCloneError",
            "DataCloneError",
            "DataCloneError",
            "DataCloneError",
        ]
    );
}

#[test]
fn workers_load_scripts_and_data() {
    let log = log_of(
        "const w = new Worker('w.js'); w.onmessage = (e) => console.log(e.data);
        const url = URL.createObjectURL(new Blob(['var fromBlob = \"blob\"']));
        const local = inline(`importScripts('lib.js', ${JSON.stringify(url)}); postMessage([lib, fromBlob, location.protocol, new URL('x', location.origin).href]); close(); postMessage('last')`);
        local.onmessage = (e) => console.log(e.data);
        const m = new Worker(new URL('m.js', location), { type: 'module' }); m.onmessage = (e) => console.log(e.data);
        const inner = inline(`import { deep } from 'https://a.test/dir/deep.js'; postMessage(['inline', deep, typeof importScripts])`, { type: 'module' }); inner.onmessage = (e) => console.log(e.data);",
        &[
            (
                "w.js",
                "importScripts('/dir/lib.js');
                const tell = async () => {
                    const text = await (await fetch('data.txt')).text();
                    const xhr = new XMLHttpRequest(); xhr.open('GET', 'data.txt', false); xhr.send();
                    await new Promise((resolve) => setTimeout(resolve, 5));
                    postMessage([lib, text, xhr.responseText, new FileReaderSync().readAsText(new Blob(['sync'])), await new Response(new Blob(['b'])).text(), crypto.randomUUID().length]);
                    try { importScripts('none.js') } catch (e) { postMessage(e.name) }
                };
                tell();",
            ),
            ("lib.js", "var lib = 'lib';"),
            ("data.txt", "data"),
            (
                "m.js",
                "import { deep } from './deep.js'; const more = await import('./more.js'); postMessage([deep, more.default, import.meta.url, this === undefined]);",
            ),
            ("deep.js", "export const deep = 'deep';"),
            ("more.js", "export default 'more';"),
        ],
    );
    let has = |line: &str| assert!(log.contains(&line.to_owned()), "no {line} in {log:#?}");
    has(r#"["lib","data","data","sync","b",36]"#);
    has("NetworkError");
    has(r#"["lib","blob","blob:","https://a.test/x"]"#);
    has("last");
    has(r#"["deep","more","https://a.test/dir/m.js",true]"#);
    has(r#"["inline","deep","function"]"#);
    assert_eq!(log.len(), 6, "{log:#?}");
}

#[test]
fn pages_hear_of_problems_in_workers() {
    let log = log_of(
        "onerror = (message) => { console.log('page', message); return true; };
        const watch = (name, w) => { w.onerror = (e) => { console.log(name, e.constructor.name, e.message); if (name !== 'loud') e.preventDefault(); }; w.onmessage = (e) => console.log(name, e.data); return w; };
        run(async () => {
            const w = watch('late', inline('postMessage(\"first\"); onmessage = (e) => { if (e.data) throw new TypeError(e.data); postMessage(\"alive\"); }; missing();'));
            await next(w); await new Promise((resolve) => setTimeout(resolve, 50));
            w.postMessage('bad'); w.postMessage(''); await next(w);
            const own = watch('own', inline('onerror = (message) => { postMessage(message); return true; }; oops();')); await next(own);
            watch('loud', inline('throw 5')); await new Promise((resolve) => setTimeout(resolve, 100));
            for (const url of ['none.js', 'bad.js', 'blob:none']) { const w = watch(url, new Worker(url)); await new Promise((resolve) => w.addEventListener('error', resolve)); }
            for (const url of ['https://b.test/w.js', 'https://:x']) try { new Worker(url) } catch (e) { console.log(e.name) }
            try { new Worker() } catch (e) { console.log(e.name) }
        })",
        &[("bad.js", "this is not a script")],
    );
    let log: Vec<_> = log
        .iter()
        .filter(|line| !line.contains(" < ") && !line.contains("(at "))
        .map(String::as_str)
        .collect();
    let expected = [
        "late first",
        "late ErrorEvent Uncaught ReferenceError: missing is not defined",
        "late ErrorEvent Uncaught TypeError: bad",
        "late alive",
        "own Uncaught ReferenceError: oops is not defined",
        "worker: number: 5",
        "loud ErrorEvent Uncaught 5",
        "page Uncaught 5",
    ];
    assert_eq!(&log[..expected.len()], expected);
    let rest = &log[expected.len()..];
    let has = |line: &str| assert!(rest.contains(&line), "no {line} in {rest:#?}");
    has("none.js Event undefined");
    has("blob:none Event undefined");
    assert!(
        rest.iter()
            .any(|line| line.starts_with("bad.js ErrorEvent Uncaught SyntaxError"))
    );
    assert_eq!(
        &rest[rest.len() - 3..],
        ["SecurityError", "SyntaxError", "TypeError"]
    );
}

#[test]
fn busy_workers_do_not_hold_up_the_page() {
    let mut page = with_scripts(
        "const busy = inline('postMessage(\"on\"); for (;;);');
        const other = inline('let n = 0; setInterval(() => n++, 1); onmessage = () => postMessage(n > 0)');
        document.write('<button onclick=ask()>Ask</button><button onclick=end()>End</button>');
        busy.onmessage = () => { p.textContent = 'Busy'; };
        const ask = () => { other.postMessage(0); next(other).then((it) => { p.textContent = `Other ${it}`; }); };
        const end = () => { busy.terminate(); busy.postMessage('nobody hears this'); p.textContent = 'Ended'; };",
        &[],
    );
    assert!(page.text().contains("Busy"));
    page.click("Ask");
    while !page.text().contains("Other true") {
        page.next();
    }
    page.click("End");
    assert!(page.text().contains("Ended"));
    assert_eq!(page.log, [""; 0]);
    // The worker's place is free again.
    while !page
        .said
        .iter()
        .any(|said| matches!(said, FromPage::Gone(1)))
    {
        page.next();
    }
}

#[test]
fn ports_connect_threads() {
    let log = log_of(
        "run(async () => {
            const code = `onmessage = ({ data, ports: [port] }) => {
                if (data.port !== port) postMessage('another port');
                port.onmessage = (e) => { if (e.data === 'close') { port.postMessage('closing'); port.close(); } else port.postMessage([data.name, e.data, e.ports.length]); for (const p of e.ports) p.postMessage('through ' + data.name); };
            }`;
            const [a, b] = [inline(code), inline(code)], one = new MessageChannel(), two = new MessageChannel();
            // What was sent before a port has left goes along.
            one.port1.postMessage('early');
            a.postMessage({ name: 'a', port: one.port2 }, [one.port2]);
            one.port1.start();
            console.log(await next(one.port1));
            one.port1.postMessage('hello'); console.log(await next(one.port1));
            try { one.port2.postMessage(1); a.postMessage(1, [one.port2]); } catch (e) { console.log(e.name); }
            // The two workers talk to each other.
            b.postMessage({ name: 'b', port: two.port2 }, [two.port2]);
            const three = new MessageChannel();
            two.port1.start(); two.port1.postMessage('take', [three.port2]);
            console.log(await next(two.port1)); three.port1.start(); console.log(await next(three.port1));
            const direct = new MessageChannel();
            const c = inline(`onmessage = ({ ports: [port] }) => { port.onmessage = (e) => postMessage(e.data); port.postMessage('from c'); }`);
            b.postMessage({ name: 'b2', port: direct.port1 }, [direct.port1]); c.postMessage('', [direct.port2]);
            console.log(await next(c));
            one.port1.postMessage('close'); console.log(await next(one.port1));
            one.port1.postMessage('nobody'); one.port1.close();
            // In the same thread, ports stay what they are.
            const here = new MessageChannel(), carried = new MessageChannel();
            here.port1.postMessage({ port: carried.port1 }, [carried.port1]); here.port2.start();
            console.log((await next(here.port2)).port === carried.port1);
        })",
        &[],
    );
    assert_eq!(
        log,
        [
            r#"["a","early",0]"#,
            r#"["a","hello",0]"#,
            "DataCloneError",
            r#"["b","take",1]"#,
            "through b",
            r#"["b2","from c",0]"#,
            "closing",
            "true",
        ]
    );
}

#[test]
fn messages_wait_for_ports_that_are_on_their_way() {
    let mut page = with_scripts(
        "run(async () => {
            const wait = () => { const end = performance.now() + 150; while (performance.now() < end); };
            const talk = inline(`onmessage = ({ ports: [port] }) => {
                const inner = new MessageChannel(); inner.port1.postMessage('inside');
                port.postMessage('one'); port.postMessage('two', [inner.port2]); port.postMessage('three');
                port.onmessage = (e) => port.postMessage(e.data);
            }`);
            const back = inline('onmessage = ({ ports }) => postMessage(0, ports)');
            const { port1, port2 } = new MessageChannel();
            talk.postMessage(0, [port1]); wait();
            // The messages are here now, but the port goes away and comes back before anyone looks at them.
            back.postMessage(0, [port2]); wait();
            const returned = () => new Promise((resolve) => { back.onmessage = (e) => resolve(e.ports[0]); });
            // The second time, they go along.
            back.postMessage(0, [await returned()]);
            const port = await returned();
            port.postMessage('four'); wait();
            const said = [];
            await new Promise((resolve) => { port.onmessage = (e) => {
                said.push(e.data);
                for (const inner of e.ports) inner.onmessage = (e) => { said.push(e.data); if (said.length === 5) resolve(); };
                if (said.length === 5) resolve();
            }; });
            // Those that take the way through the other worker can come later.
            console.log(said.sort().join());

            // What a port has not told anyone yet goes along, even when it is about to.
            const here = new MessageChannel(), echo = inline('onmessage = ({ ports: [port] }) => { port.onmessage = (e) => postMessage(e.data); }');
            here.port1.postMessage('first'); here.port1.postMessage('second');
            here.port2.start(); here.port2.start(); here.port1.postMessage('third');
            const heard = [], all = new Promise((resolve) => { echo.onmessage = (e) => { if (heard.push(e.data) === 3) resolve(); }; });
            echo.postMessage(0, [here.port2]); await all;
            console.log(heard.join());
        })",
        &[],
    );
    // On a busy computer, the workers can take longer than the page waits for them.
    while page.log.len() < 2 {
        page.next();
    }
    let wanted = ["log: four,inside,one,three,two", "log: first,second,third"];
    assert_eq!(page.log, wanted);
}

#[test]
fn workers_can_have_workers_and_channels() {
    let mut page = with_scripts(
        "const channel = new BroadcastChannel('all'); channel.onmessage = (e) => console.log('page', e.data, e.origin);
        const outer = inline(`
            const channel = new BroadcastChannel('all'); channel.onmessage = (e) => { if (e.data === 'end') { inner.terminate(); close(); } };
            const inner = new Worker(URL.createObjectURL(new Blob([\"const c = new BroadcastChannel('all'); c.postMessage({ from: 'inner' }); onmessage = (e) => { postMessage(e.data * 2); setInterval(() => {}, 100) }\"])));
            inner.onmessage = (e) => postMessage('outer ' + e.data);
            inner.postMessage(21);`);
        outer.onmessage = (e) => { console.log(e.data); };
        const other = new BroadcastChannel('all');
        document.write('<button onclick=\"channel.postMessage(`end`)\">End</button> <button onclick=\"other.close(); try { other.postMessage(1); } catch (e) { console.log(e.name); }\">Close</button>');",
        &[],
    );
    page.log.sort();
    assert_eq!(
        page.log,
        [
            "log: outer 42",
            r#"log: page {"from":"inner"} https://a.test"#
        ]
    );
    page.log.clear();
    page.click("Close");
    assert_eq!(page.log, ["log: InvalidStateError"]);
    page.click("End");
    let mut gone = Vec::new();
    loop {
        gone.extend(page.said.drain(..).filter_map(|said| match said {
            FromPage::Gone(worker) => Some(worker),
            _ => None,
        }));
        if gone.len() == 2 {
            break;
        }
        page.next();
    }
    gone.sort_unstable();
    assert_eq!(gone, [1, 2]);
}

#[test]
fn workers_stand_still_while_the_page_is_hidden() {
    let mut page = with_scripts(
        "const count = inline('let n = 0; setInterval(() => n++, 60); onmessage = () => postMessage(n)');
        const ask = async () => { count.postMessage(0); console.log(await next(count)); };
        document.write('<button onclick=ask()>Ask</button>');",
        &[],
    );
    let ask = |page: &mut Running| -> u32 {
        page.log.clear();
        page.click("Ask");
        while page.log.is_empty() {
            page.next();
        }
        page.log[0].strip_prefix("log: ").unwrap().parse().unwrap()
    };
    let start = Instant::now();
    let first = ask(&mut page);
    page.tell(ToPage::Shown(false));
    // This is how a worker says that it stands still.
    while !page
        .said
        .iter()
        .any(|said| matches!(said, FromPage::LeaveDatabases(1)))
    {
        page.next();
    }
    let before_hiding = start.elapsed();
    thread::sleep(Duration::from_millis(600));
    page.tell(ToPage::Shown(true));
    let start = Instant::now();
    ask(&mut page);
    let last = ask(&mut page);
    // It would be 10 more if it had gone on.
    let most = first + ((before_hiding + start.elapsed()).as_millis() / 60) as u32 + 2;
    assert!(first < last && last <= most, "{first} {last} {most}");
}

#[test]
fn a_page_cannot_have_too_many_workers() {
    let log = log_of(
        "run(async () => {
            let failed = 0;
            const all = Array.from({ length: 70 }, () => { const w = inline('postMessage(1)'); w.onerror = () => failed++; return w; });
            await next(all[0]); await new Promise((resolve) => setTimeout(resolve, 100));
            console.log(failed);
            // Workers that have ended make room for others.
            for (const w of all) w.terminate();
            for (let i = 0; i < 100; i++) { const w = inline('postMessage(2)'); await next(w); w.terminate(); }
            console.log('fine');
        })",
        &[],
    );
    let log: Vec<_> = log
        .iter()
        .filter(|line| !line.contains("too many"))
        .collect();
    assert_eq!(log, ["6", "fine"]);
}
