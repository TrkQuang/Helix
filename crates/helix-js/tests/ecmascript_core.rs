//! Core ECMAScript language, built-in, limit, and interrupt tests for `helix-js`.

use std::thread;
use std::time::Duration;

use helix_js::{JsErrorKind, JsRealm, JsRuntimeLimits, JsValue, ScriptKind};

#[test]
fn executes_core_ecmascript_language_and_builtins() {
    let mut realm = JsRealm::new(JsRuntimeLimits::default()).expect("realm");

    let script = r"
        'use strict';
        var hoisted = 1;
        let x = 10;
        const y = 32;
        const add = (a, b) => a + b;
        function makeCounter(start) {
            let n = start;
            return () => ++n;
        }
        const c = makeCounter(5);
        class Animal {
            constructor(name) { this.name = name; }
            speak() { return `${this.name}!`; }
        }
        const [first, ...rest] = [1, 2, 3];
        const merged = { ...{ a: 1 }, b: 2 };
        function* gen() { yield 10; yield 20; }
        const gsum = [...gen()].reduce((acc, v) => acc + v, 0);
        const sym = Symbol('id');
        const map = new Map([['k', 7]]);
        const set = new Set([1, 1, 2]);
        const wm = new WeakMap();
        const ws = new WeakSet();
        const obj = {};
        Object.defineProperty(obj, 'ro', { value: 9, writable: false });
        wm.set(obj, 'ok');
        ws.add(obj);
        const big = 100000000000000000000n + 23n;
        const re = /^hel(ix)$/i.test('HELIX');
        const json = JSON.parse(JSON.stringify({ ok: true })).ok;
        const u8 = new Uint8Array(new ArrayBuffer(4));
        u8[0] = 42;
        let caught = false;
        try { throw new TypeError('boom'); } catch (e) { caught = e instanceof TypeError; }
        const protoOk = Object.getPrototypeOf(new Animal('cat')) === Animal.prototype;
        [
            hoisted, add(x, y), c(), c(), new Animal('dog').speak(),
            first, rest.length, merged.a + merged.b, gsum, typeof sym,
            map.get('k'), set.size, wm.get(obj), ws.has(obj), obj.ro,
            big.toString(), Math.max(3, 8), re, json, u8[0], caught, protoOk,
            Number.isInteger(4), Boolean('hi'), 'abc'.toUpperCase(), new Date(0).getUTCFullYear()
        ].join('|');
    ";

    let out = realm
        .eval_script(script, "core.js", ScriptKind::Classic)
        .expect("core script ok");
    assert_eq!(
        out,
        JsValue::String(String::from(
            "1|42|6|7|dog!|1|2|3|30|symbol|7|2|ok|true|9|100000000000000000023|8|true|true|42|true|true|true|true|ABC|1970"
        ))
    );
    assert!(realm.memory_usage().memory_used_size > 0);
}

#[test]
fn enforces_infinite_loop_timeout_even_inside_try_catch() {
    let limits = JsRuntimeLimits {
        max_execution_ms: 40,
        ..JsRuntimeLimits::default()
    };
    let mut realm = JsRealm::new(limits).expect("realm");

    for src in [
        "while (true) {}",
        "for (;;) {}",
        "try { while (true) {} } catch (e) {}",
    ] {
        let err = realm
            .eval_script(src, "loop.js", ScriptKind::Classic)
            .expect_err("must timeout");
        assert_eq!(err.kind, JsErrorKind::Timeout, "src={src} err={err}");
    }
}

#[test]
fn enforces_cross_thread_cancellation_and_disposal() {
    let mut realm = JsRealm::new(JsRuntimeLimits {
        max_execution_ms: 2_000,
        ..JsRuntimeLimits::default()
    })
    .expect("realm");
    let cancel = realm.cancel_handle();
    let handle = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        cancel.cancel();
    });
    let err = realm
        .eval_script("while (true) {}", "cancel.js", ScriptKind::Classic)
        .expect_err("must cancel");
    handle.join().unwrap();
    assert_eq!(err.kind, JsErrorKind::Cancelled);

    realm.dispose();
    assert!(realm.is_disposed());
    let disp_err = realm
        .eval_script("1 + 1", "after.js", ScriptKind::Classic)
        .expect_err("must reject disposed realm");
    assert_eq!(disp_err.kind, JsErrorKind::Disposed);
}

#[test]
fn enforces_heap_memory_limit_and_stack_overflow() {
    let mut realm = JsRealm::new(JsRuntimeLimits {
        max_heap_bytes: 2 * 1024 * 1024,
        max_stack_bytes: 128 * 1024,
        max_execution_ms: 500,
        ..JsRuntimeLimits::default()
    })
    .expect("realm");

    let oom = realm
        .eval_script(
            "const big = []; while (true) { big.push('x'.repeat(16384)); }",
            "oom.js",
            ScriptKind::Classic,
        )
        .expect_err("must hit OOM or timeout");
    assert!(
        matches!(
            oom.kind,
            JsErrorKind::MemoryLimitExceeded | JsErrorKind::Timeout
        ),
        "unexpected error: {oom}"
    );

    realm.run_gc();
    let stack = realm
        .eval_script(
            "function recurse(n) { return recurse(n + 1) + 1; } recurse(0);",
            "stack.js",
            ScriptKind::Classic,
        )
        .expect_err("must hit stack overflow");
    assert_eq!(stack.kind, JsErrorKind::StackOverflow, "stack={stack}");
}

#[test]
fn rejects_module_script_executed_as_classic_and_tracks_promises() {
    let mut realm = JsRealm::new(JsRuntimeLimits::default()).expect("realm");
    let mod_err = realm
        .eval_script("export const a = 1;", "mod.mjs", ScriptKind::Module)
        .expect_err("module must not run as classic");
    assert_eq!(mod_err.kind, JsErrorKind::LimitExceeded);

    realm
        .eval_script(
            "globalThis.order = []; Promise.resolve().then(() => { order.push('p1'); return 2; }).then(v => order.push('p' + v)); order.push('sync');",
            "promise.js",
            ScriptKind::Classic,
        )
        .expect("promise script");
    assert!(realm.is_job_pending());
    realm.drain_microtasks(100).expect("drain ok");
    let order = realm
        .eval_script("order.join(',')", "check.js", ScriptKind::Classic)
        .expect("check");
    assert_eq!(order, JsValue::String(String::from("sync,p1,p2")));

    realm
        .eval_script(
            "Promise.reject(new Error('unhandled boom'));",
            "rej.js",
            ScriptKind::Classic,
        )
        .expect("reject script");
    let _ = realm.drain_microtasks(100);
    let rej = realm.take_unhandled_rejections();
    assert!(!rej.is_empty(), "expected unhandled rejection report");
}
