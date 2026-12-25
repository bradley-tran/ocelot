//! Tests of WebAssembly.

use std::time::Instant;

use super::*;

/// What the scripts of a page log that run the program in `program.wat`.
fn log_of(script: &str) -> Vec<String> {
    logged(&page_with(script))
}

fn page_with(script: &str) -> String {
    let code = include_bytes!("program.wasm");
    format!(
        "<p id=p>Text</p><script>
            const code = new Uint8Array({code:?});
            const module = new WebAssembly.Module(code);
            const start = (more = {{}}) => new WebAssembly.Instance(module, {{ script: {{ base: 40, call() {{}}, take() {{}}, ...more }} }}).exports;
            const attempt = (work) => {{ try {{ return work() }} catch (e) {{ return `${{e.name}}: ${{e.message}}` }} }};
            const say = (...things) => console.log(...things);
            (async () => {{ {script} }})().catch((e) => say('failed', e.name, e.message, e.stack));
        </script>"
    )
}

#[test]
fn programs_and_scripts_call_each_other() {
    let log = log_of(
        "const thing = {}, x = start({
            call: (n) => n > 0 ? x.ask(n - 1) : '0x10',
            take: (it) => { say(it === thing); return new Set([3.7, 2n ** 64n - 1n]); },
        });
        say(x.add(2), x.add('2.9'), x.add(), x.add(2 ** 32 + 1), x.add.name, x.add.length);
        say(x.ask(100));
        say(x.give(thing).join(), typeof x.give(thing)[1]);
        const same = x.same(-5n, 0.1, 0.1, thing);
        say(same.slice(0, 3).join(), same[3] === thing, x.same(2n ** 63n, 0, 0, undefined).join());
        say(attempt(() => x.same(5, 0, 0)), attempt(() => new x.add(1)));
        say(Object.isFrozen(x), x.count === x.calls.get(0), x.calls.get(1), x.calls.length);
        const y = start({ call: x.count });
        say(y.ask(7));
        x.calls.set(1, y.count); say(x.calls.get(1) === y.count, attempt(() => x.calls.set(1, () => 1)), attempt(() => x.calls.get(3)));",
    );
    assert_eq!(
        log,
        [
            "42 42 40 41 2 1",
            "117",
            "true",
            "true",
            "3,-1 bigint",
            "-5,0.10000000149011612,0.1 true -9223372036854775808,0,0,",
            "TypeError: cannot convert to bigint TypeError: not a constructor",
            "true true null 3",
            "8",
            "true TypeError: This is not a function of a WebAssembly program RangeError: The table has no such entry",
        ]
    );
}

#[test]
fn scripts_can_look_at_programs() {
    let log = log_of(
        "say(JSON.stringify(WebAssembly.Module.imports(module)));
        say(WebAssembly.Module.exports(module).map((it) => it.name).join());
        say(Object.keys(start()).join());
        say(WebAssembly.validate(code), WebAssembly.validate(new Uint8Array(8)), WebAssembly.Module.customSections(module, 'name').length);
        say(String(WebAssembly), String(module), module instanceof WebAssembly.Module, attempt(() => WebAssembly.Module()).split(':')[0]);
        const both = await WebAssembly.instantiate(code.buffer, { script: { base: new WebAssembly.Global({ value: 'i32' }, 1), call() {}, take() {} } });
        say(Object.keys(both).join(), both.instance.exports.add(1), (await WebAssembly.instantiate(both.module, { script: { base: 2, call() {}, take() {} } })).exports.add(1));
        const answer = (type) => new Response(code, { headers: { 'content-type': type } });
        say(String(await WebAssembly.compileStreaming(answer('application/wasm'))), await WebAssembly.compileStreaming(Promise.resolve(answer('text/plain'))).catch((e) => e.name));",
    );
    let names = "memory,calls,values,last,add,same,ask,give,keep,read,write,grow,fail,divide,start,count,spin";
    assert_eq!(
        log,
        [
            r#"[{"module":"script","name":"base","kind":"global"},{"module":"script","name":"call","kind":"function"},{"module":"script","name":"take","kind":"function"}]"#,
            names,
            names,
            "true false 1",
            "[object WebAssembly] [object WebAssembly.Module] true TypeError",
            "module,instance 2 3",
            "[object WebAssembly.Module] TypeError",
        ]
    );
}

#[test]
fn problems_go_through_programs() {
    let log = log_of(
        "const mine = { mine: true }, x = start({ call(n) { if (n === 0) throw mine; if (n < 0) return x.divide(1, 0); return x.ask(n - 1); } });
        try { x.ask(5) } catch (e) { say(e === mine); }
        for (const work of [() => x.ask(-1), () => x.fail(), () => x.divide(-(2 ** 31), -1), () => x.read(-1), () => x.start(0), () => x.start(1), () => x.start(9), () => x.count(1e7)]) say(attempt(work));
        const deep = start({ call: (n) => deep.ask(n) });
        say(attempt(() => deep.ask(1)), x.count(5000));
        try { x.fail() } catch (e) { say(e instanceof WebAssembly.RuntimeError, e instanceof Error, Object.prototype.toString.call(e)); }
        say(attempt(() => new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0]))).split(':')[0], attempt(() => start({ call: 1 })), attempt(() => start({ base: 1n })).split(':')[0]);
        say(attempt(() => new WebAssembly.Instance(module)), await WebAssembly.instantiate(code, { script: {} }).catch((e) => e instanceof WebAssembly.LinkError));",
    );
    assert_eq!(
        log,
        [
            "true",
            "RuntimeError: divide by zero",
            "RuntimeError: unreachable",
            "RuntimeError: divide result unrepresentable",
            "RuntimeError: memory access out of bounds",
            "RuntimeError: null function or function signature mismatch",
            "RuntimeError: null function or function signature mismatch",
            "RuntimeError: table index is out of bounds",
            "RangeError: Maximum call stack size exceeded",
            "RangeError: Maximum call stack size exceeded 5000",
            "true true [object Error]",
            "CompileError LinkError: Import \"script\" \"call\": function import requires a callable LinkError",
            "TypeError: The program needs imports true",
        ]
    );
}

#[test]
fn scripts_see_the_memory_of_programs() {
    let log = log_of(
        "const x = start({ call(n) { inside = new Uint8Array(x.memory.buffer); x.grow(n); return inside.length; } });
        let inside, bytes = new Uint8Array(x.memory.buffer);
        x.write(3, 77); bytes[4] = 78;
        say(bytes.length, bytes[3], x.read(4), x.memory.buffer === bytes.buffer);
        for (const give of [() => bytes.buffer.transfer(), () => structuredClone(bytes, { transfer: [bytes.buffer] }), () => new MessageChannel().port1.postMessage(0, [bytes.buffer])]) say(attempt(give).split(':')[0], bytes.length);
        say(structuredClone(bytes)[3], x.memory.grow(1), bytes.length, bytes.buffer.detached, x.memory.buffer.byteLength, new Uint8Array(x.memory.buffer)[3]);
        // It can also grow while a script is waiting for the program.
        say(x.ask(2), x.memory.buffer.byteLength / 65536, x.read(3));
        say(x.grow(1e6), attempt(() => x.memory.grow(65536)), x.read(3));
        // A memory of a script.
        const own = new WebAssembly.Memory({ initial: 1, maximum: 2 }), before = own.buffer;
        say(own.grow(1), before.byteLength, own.buffer.byteLength, attempt(() => own.grow(1)), attempt(() => new WebAssembly.Memory({ initial: 2, maximum: 1 })));",
    );
    assert_eq!(
        log,
        [
            "16777216 77 78 true",
            "TypeError 16777216",
            "DataCloneError 16777216",
            "DataCloneError 16777216",
            "77 256 0 true 16842752 77",
            "1 259 77",
            "-1 RangeError: The memory cannot grow this much 77",
            "1 0 131072 RangeError: The memory cannot grow this much RangeError: The maximum is less than what it starts with",
        ]
    );
}

#[test]
fn programs_hold_on_to_values_of_scripts() {
    let log = log_of(
        "const x = start({ take: (it) => [it.n, 0n] }), first = { n: 'first' };
        x.keep(2, first); x.values.set(3, 'text');
        let good = 0;
        for (let n = 0; n < 30000; n++) { good += x.give({ n })[0] === n; if (n % 1000 === 0) x.keep(4, { n }); }
        say(good, x.values.get(2) === first, x.values.get(3), x.values.get(4).n, x.last.value.n, x.values.get(5));
        x.last.value = undefined; x.values.set(4);
        say(x.last.value, x.values.get(4), x.values.grow(2, first), x.values.get(11) === first);",
    );
    assert_eq!(
        log,
        [
            "30000 true text 29000 29000 null",
            "undefined undefined 10 true",
        ]
    );
}

#[test]
fn programs_that_nobody_needs_are_dropped() {
    // Each of them has 16 MB, and there can be 1 GB.
    let log = log_of(
        "let done = 0;
        for (; done < 150; done++) { const x = start({ take: () => x }); new Uint8Array(x.memory.buffer)[5] = 1; x.keep(0, x); x.calls.set(1, x.add); }
        say(done);
        const all = [];
        say(attempt(() => { for (;;) all.push(start()); }), all.length > 50, all[0].add(1));
        all.length = 0;
        say(start().add(2));",
    );
    assert_eq!(
        log,
        [
            "150",
            "RangeError: There is not enough memory true 41",
            "42"
        ]
    );
}

#[test]
fn a_program_that_never_ends_is_stopped() {
    let page = Running::start(&page_with(
        "setTimeout(() => say('next')); try { start().spin() } catch { say('caught') } finally { say('finally') }",
    ));
    let is_stopped = |line: &String| line.contains("ran for too long");
    assert!(page.log.iter().any(is_stopped), "{:?}", page.log);
    assert!(page.log.contains(&"log: next".into()), "{:?}", page.log);
    assert!(!page.log.iter().any(|line| line.contains("ally")));
    assert!(page.text().contains("Text"));
}

#[test]
fn workers_can_run_programs() {
    let begin = Instant::now();
    let log = log_of(
        "const work = `onmessage = async ({ data }) => {
            const { instance } = await WebAssembly.instantiate(data, { script: { base: 1, call: (n) => n * 2, take() {} } });
            const x = instance.exports; postMessage([x.add(1), x.ask(4)].join()); x.spin();
        }`;
        const worker = new Worker(URL.createObjectURL(new Blob([work])));
        worker.onmessage = ({ data }) => { say(data); worker.terminate(); say(start().add(1)); };
        say(attempt(() => worker.postMessage(module)).split(':')[0]);
        worker.postMessage(code);",
    );
    assert_eq!(log, ["DataCloneError", "2,9", "41"]);
    assert!(begin.elapsed() < Duration::from_secs(20));
}
