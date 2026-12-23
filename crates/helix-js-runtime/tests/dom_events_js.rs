//! Milestone 4 tests: JS DOM Events backed by `helix-events` (capture, target, bubble,
//! `once`, `passive`, `stopPropagation`, `stopImmediatePropagation`, exception isolation,
//! re-entrancy depth limits, and `window` target propagation).

use std::cell::RefCell;
use std::rc::Rc;

use helix_core::OriginGenerator;
use helix_dom::Document;
use helix_js::{JsRuntimeLimits, JsValue};
use helix_js_runtime::{DocumentJsRuntime, NativeEventInit};
use helix_network::{CancellationSource, HelixUrl};

fn make_runtime(html: &str, limits: JsRuntimeLimits) -> (Rc<RefCell<Document>>, DocumentJsRuntime) {
    let parsed =
        helix_html::parse_into_sink(html, Document::new(), helix_html::ParseOptions::default());
    let doc = Rc::new(RefCell::new(parsed.document));
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://example.test/events.html").unwrap();
    let origin = url.origin(&mut gen);
    let cancel = CancellationSource::new();
    let rt =
        DocumentJsRuntime::with_document(1, Rc::clone(&doc), url, origin, cancel.token(), limits)
            .expect("runtime");
    (doc, rt)
}

#[test]
fn capture_target_bubble_once_passive_and_stop_semantics() {
    let (doc, mut rt) = make_runtime(
        "<!doctype html><html><body><div id='outer'><button id='btn'>Go</button></div></body></html>",
        JsRuntimeLimits::default(),
    );
    let out = rt
        .eval_script(
            r#"
            const log = [];
            const outer = document.getElementById("outer");
            const btn = document.getElementById("btn");

            outer.addEventListener("click", (e) => log.push("outer-cap:" + e.eventPhase), true);
            btn.addEventListener("click", (e) => { log.push("btn-target-1:" + e.eventPhase); }, false);
            btn.addEventListener("click", (e) => { log.push("btn-once"); }, { once: true });
            outer.addEventListener("click", (e) => log.push("outer-bub:" + e.eventPhase), false);

            // Deduplication: registering same fn+type+capture twice runs only once.
            const dup = () => log.push("dup");
            btn.addEventListener("click", dup);
            btn.addEventListener("click", dup);

            btn.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, clientX: 12 }));
            btn.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));

            // Passive listener must NOT be able to cancel default.
            const evPassive = new Event("custom", { bubbles: true, cancelable: true });
            btn.addEventListener("custom", (e) => e.preventDefault(), { passive: true });
            const allowedPassive = btn.dispatchEvent(evPassive);

            // stopImmediatePropagation blocks sibling listener.
            const evImm = new Event("imm", { bubbles: true });
            const immLog = [];
            btn.addEventListener("imm", (e) => { immLog.push(1); e.stopImmediatePropagation(); });
            btn.addEventListener("imm", () => immLog.push(2));
            btn.dispatchEvent(evImm);

            // stopPropagation blocks bubbling to outer.
            const evStop = new Event("stoptest", { bubbles: true });
            let outerSawStop = false;
            btn.addEventListener("stoptest", (e) => e.stopPropagation());
            outer.addEventListener("stoptest", () => { outerSawStop = true; });
            btn.dispatchEvent(evStop);

            // Exception inside listener must not prevent sibling listeners from running.
            const errLog = [];
            btn.addEventListener("errtest", () => { throw new Error("boom"); });
            btn.addEventListener("errtest", () => errLog.push("after-boom"));
            btn.dispatchEvent(new Event("errtest"));

            ({
                log: log.join(","),
                allowedPassive,
                immLog: immLog.join(","),
                outerSawStop,
                errLog: errLog.join(","),
            })
            "#,
            "events.js",
        )
        .expect("events js");

    let JsValue::Object(entries) = out else {
        panic!("expected object, got {out:?}");
    };
    let get = |k: &str| entries.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(
        get("log"),
        Some(JsValue::String(String::from(
            "outer-cap:1,btn-target-1:2,btn-once,dup,outer-bub:3,outer-cap:1,btn-target-1:2,dup,outer-bub:3"
        )))
    );
    assert_eq!(get("allowedPassive"), Some(JsValue::Bool(true)));
    assert_eq!(get("immLog"), Some(JsValue::String(String::from("1"))));
    assert_eq!(get("outerSawStop"), Some(JsValue::Bool(false)));
    assert_eq!(
        get("errLog"),
        Some(JsValue::String(String::from("after-boom")))
    );

    // Native event dispatch hitting button invokes JS listeners and honors preventDefault().
    rt.eval_script(
        r#"
        globalThis._clicked = 0;
        document.getElementById("btn").addEventListener("click", (e) => {
            globalThis._clicked++;
            e.preventDefault();
        });
        "#,
        "native_setup.js",
    )
    .expect("setup");
    let btn_id = doc
        .borrow()
        .get_element_by_id(doc.borrow().root(), "btn")
        .unwrap();
    let allow =
        rt.dispatch_native_event(Some(btn_id), &NativeEventInit::simple("click", true, true));
    assert!(!allow, "preventDefault must return allowDefault=false");
    assert_eq!(
        rt.eval_script("globalThis._clicked", "chk.js").unwrap(),
        JsValue::Int(1)
    );
}

#[test]
fn enforces_listener_and_dispatch_depth_limits() {
    let (_doc, mut rt) = make_runtime(
        "<!doctype html><html><body><div id='a'></div></body></html>",
        JsRuntimeLimits {
            max_event_listeners: 3,
            max_event_dispatch_depth: 2,
            ..JsRuntimeLimits::default()
        },
    );
    let res = rt
        .eval_script(
            r#"
            const a = document.getElementById("a");
            let limitErr = false;
            try {
                for (let i = 0; i < 6; i++) a.addEventListener("e", () => {});
            } catch (_) { limitErr = true; }
            limitErr
            "#,
            "limits.js",
        )
        .expect("limits");
    assert_eq!(res, JsValue::Bool(true));

    let (_doc2, mut rt2) = make_runtime(
        "<!doctype html><html><body><div id='d'></div></body></html>",
        JsRuntimeLimits {
            max_event_listeners: 8,
            max_event_dispatch_depth: 2,
            ..JsRuntimeLimits::default()
        },
    );
    let depth_err = rt2
        .eval_script(
            r#"
            const d = document.getElementById("d");
            let hit = false;
            d.addEventListener("loop", () => {
                try { d.dispatchEvent(new Event("loop")); }
                catch (_) { hit = true; }
            });
            d.dispatchEvent(new Event("loop"));
            hit
            "#,
            "depth.js",
        )
        .expect("depth");
    assert_eq!(depth_err, JsValue::Bool(true));
}
