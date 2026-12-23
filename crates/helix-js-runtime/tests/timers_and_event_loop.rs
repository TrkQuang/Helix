//! Milestone 7 tests: `setTimeout`, `clearTimeout`, `setInterval`, `clearInterval`,
//! `queueMicrotask` vs `Promise.then` ordering, timer limits, exception isolation, and disposal.

use std::cell::RefCell;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use helix_core::OriginGenerator;
use helix_dom::Document;
use helix_js::{JsRuntimeLimits, JsValue};
use helix_js_runtime::DocumentJsRuntime;
use helix_network::{CancellationSource, HelixUrl};

fn make_runtime(limits: JsRuntimeLimits) -> DocumentJsRuntime {
    let parsed = helix_html::parse_into_sink(
        "<!doctype html><html><body></body></html>",
        Document::new(),
        helix_html::ParseOptions::default(),
    );
    let doc = Rc::new(RefCell::new(parsed.document));
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://example.test/timers.html").unwrap();
    let origin = url.origin(&mut gen);
    let cancel = CancellationSource::new();
    DocumentJsRuntime::with_document(1, doc, url, origin, cancel.token(), limits).expect("runtime")
}

#[test]
fn ordering_clear_interval_promise_in_timer_and_exception_isolation() {
    let mut rt = make_runtime(JsRuntimeLimits::default());
    rt.eval_script(
        r#"
        const log = [];
        globalThis._log = log;
        log.push("sync");
        queueMicrotask(() => log.push("micro-1"));
        Promise.resolve().then(() => log.push("promise-1"));
        const cancelled = setTimeout(() => log.push("NOPE"), 0);
        clearTimeout(cancelled);
        setTimeout(() => {
            log.push("timer-1");
            Promise.resolve().then(() => log.push("timer-promise"));
        }, 0);
        setTimeout(() => { throw new Error("timer-boom"); }, 0);
        setTimeout(() => log.push("timer-after-boom"), 0);
        let ticks = 0;
        const iv = setInterval(() => {
            ticks++;
            log.push("iv-" + ticks);
            if (ticks >= 2) clearInterval(iv);
        }, 5);
        "#,
        "t.js",
    )
    .expect("eval");

    assert!(rt.next_timer_deadline().is_some());
    let ran1 = rt.poll_due_timers(Instant::now() + Duration::from_millis(1));
    assert_eq!(ran1, 3);
    thread::sleep(Duration::from_millis(10));
    assert_eq!(rt.poll_due_timers(Instant::now()), 1);
    thread::sleep(Duration::from_millis(10));
    assert_eq!(rt.poll_due_timers(Instant::now()), 1);
    assert!(rt.next_timer_deadline().is_none());

    let joined = rt
        .eval_script("globalThis._log.join(',')", "chk.js")
        .unwrap();
    assert_eq!(
        joined,
        JsValue::String(String::from(
            "sync,micro-1,promise-1,timer-1,timer-promise,timer-after-boom,iv-1,iv-2"
        ))
    );
    assert!(
        !rt.diagnostics().is_empty(),
        "timer-boom should record diagnostic"
    );
}

#[test]
fn enforces_max_pending_timers_and_disposal_clears_timers() {
    let mut rt = make_runtime(JsRuntimeLimits {
        max_pending_timers: 3,
        ..JsRuntimeLimits::default()
    });
    let capped = rt
        .eval_script(
            r"
            let hit = false;
            try {
                for (let i = 0; i < 10; i++) setTimeout(() => {}, 100);
            } catch (_) { hit = true; }
            hit
            ",
            "cap.js",
        )
        .unwrap();
    assert_eq!(capped, JsValue::Bool(true));
    rt.dispose();
    assert!(rt.next_timer_deadline().is_none());
    assert_eq!(
        rt.poll_due_timers(Instant::now() + Duration::from_secs(10)),
        0
    );
}
