//! Milestone 8 tests: `MutationObserver` (`childList`, `attributes`, `characterData`,
//! `subtree`, `attributeFilter`, `*OldValue`, `takeRecords`, `disconnect`, microtask delivery,
//! nested mutations, and bounded record cap).

use std::cell::RefCell;
use std::rc::Rc;

use helix_core::OriginGenerator;
use helix_dom::Document;
use helix_js::{JsRuntimeLimits, JsValue};
use helix_js_runtime::DocumentJsRuntime;
use helix_network::{CancellationSource, HelixUrl};

fn make_runtime(limits: JsRuntimeLimits) -> DocumentJsRuntime {
    let parsed = helix_html::parse_into_sink(
        "<!doctype html><html><body><div id='root'><span id='leaf'>hi</span></div></body></html>",
        Document::new(),
        helix_html::ParseOptions::default(),
    );
    let doc = Rc::new(RefCell::new(parsed.document));
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://example.test/mo.html").unwrap();
    let origin = url.origin(&mut gen);
    let cancel = CancellationSource::new();
    DocumentJsRuntime::with_document(1, doc, url, origin, cancel.token(), limits).expect("runtime")
}

#[test]
fn mutation_observer_delivers_in_microtask_and_supports_filters_and_take_records() {
    let mut rt = make_runtime(JsRuntimeLimits::default());
    rt.eval_script(
        r#"
        const log = [];
        globalThis._moLog = log;
        const root = document.getElementById("root");
        const leaf = document.getElementById("leaf");

        const obs = new MutationObserver((records) => {
            for (const r of records) {
                log.push(r.type + ":" + (r.attributeName || "") + ":" + (r.oldValue || ""));
            }
        });
        obs.observe(root, {
            childList: true,
            attributes: true,
            characterData: true,
            subtree: true,
            attributeFilter: ["data-k"],
            attributeOldValue: true,
            characterDataOldValue: true,
        });

        leaf.setAttribute("data-k", "v1");
        leaf.setAttribute("data-ignored", "x");
        leaf.setAttribute("data-k", "v2");
        const p = document.createElement("p");
        root.appendChild(p);
        leaf.firstChild.nodeValue = "bye";

        // Must NOT have delivered synchronously yet!
        log.push("sync-end");

        // Separate observer for takeRecords & disconnect
        const taken = [];
        const obs2 = new MutationObserver((recs) => taken.push(recs.length));
        obs2.observe(root, { attributes: true });
        root.setAttribute("data-z", "1");
        globalThis._takenLen = obs2.takeRecords().length;
        obs2.disconnect();
        root.setAttribute("data-z", "2");
        globalThis._obs2Fired = taken.length;
        "#,
        "mo.js",
    )
    .expect("mo eval");

    let joined = rt
        .eval_script("globalThis._moLog.join('|')", "r.js")
        .unwrap();
    assert_eq!(
        joined,
        JsValue::String(String::from(
            "sync-end|attributes:data-k:|attributes:data-k:v1|childList::|characterData::hi"
        ))
    );
    assert_eq!(
        rt.eval_script("globalThis._takenLen", "t.js").unwrap(),
        JsValue::Int(1)
    );
    assert_eq!(
        rt.eval_script("globalThis._obs2Fired", "f.js").unwrap(),
        JsValue::Int(0)
    );
}

#[test]
fn mutation_observer_validates_options_and_caps_records() {
    let mut rt = make_runtime(JsRuntimeLimits {
        max_mutation_records: 2,
        ..JsRuntimeLimits::default()
    });
    let out = rt
        .eval_script(
            r#"
            const root = document.getElementById("root");
            let badOpt = false;
            try { new MutationObserver(() => {}).observe(root, {}); }
            catch (e) { badOpt = e instanceof TypeError; }

            let seen = 0;
            const obs = new MutationObserver((recs) => { seen = recs.length; });
            obs.observe(root, { attributes: true });
            for (let i = 0; i < 10; i++) root.setAttribute("data-i", String(i));
            globalThis._seen = () => seen;
            badOpt
            "#,
            "cap.js",
        )
        .unwrap();
    assert_eq!(out, JsValue::Bool(true));
    assert_eq!(
        rt.eval_script("globalThis._seen()", "seen.js").unwrap(),
        JsValue::Int(2)
    );
}
