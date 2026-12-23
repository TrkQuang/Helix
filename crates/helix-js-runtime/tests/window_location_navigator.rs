//! Milestone 5 tests: `window`, `self`, `globalThis`, `Location`, `Navigator`, and viewport metrics.

use std::cell::RefCell;
use std::rc::Rc;

use helix_core::OriginGenerator;
use helix_dom::Document;
use helix_js::{JsRuntimeLimits, JsValue};
use helix_js_runtime::{DocumentJsRuntime, PendingNavigationCommand};
use helix_network::{CancellationSource, HelixUrl};

#[test]
fn window_location_navigator_and_navigation_guards() {
    let parsed = helix_html::parse_into_sink(
        "<!doctype html><html><body></body></html>",
        Document::new(),
        helix_html::ParseOptions::default(),
    );
    let doc = Rc::new(RefCell::new(parsed.document));
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://example.test:8080/dir/page.html?a=1#sec").unwrap();
    let origin = url.origin(&mut gen);
    let cancel = CancellationSource::new();
    let mut rt = DocumentJsRuntime::with_document(
        1,
        doc,
        url,
        origin,
        cancel.token(),
        JsRuntimeLimits::default(),
    )
    .expect("runtime");
    rt.set_viewport_metrics(1024.0, 640.0, 1.5);

    let out = rt
        .eval_script(
            r#"
            const res = {
                winEqSelf: window === self,
                winEqGlobal: window === globalThis,
                docEq: window.document === document,
                winIsTarget: window instanceof EventTarget,
                proto: location.protocol,
                hostname: location.hostname,
                port: location.port,
                pathname: location.pathname,
                search: location.search,
                hash: location.hash,
                ua: navigator.userAgent,
                cookieEnabled: navigator.cookieEnabled,
                iw: innerWidth,
                ih: innerHeight,
                dpr: devicePixelRatio,
            };
            let blockedJs = false;
            try { location.assign("javascript:alert(1)"); } catch (e) { blockedJs = e.name === "SecurityError"; }
            let blockedFile = false;
            try { location.href = "file:///C:/secret.txt"; } catch (e) { blockedFile = e.name === "SecurityError"; }
            res.blockedJs = blockedJs;
            res.blockedFile = blockedFile;
            location.assign("/next.html");
            res
            "#,
            "win.js",
        )
        .expect("win eval");

    let JsValue::Object(entries) = out else {
        panic!("expected object, got {out:?}");
    };
    let get = |k: &str| entries.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(get("winEqSelf"), Some(JsValue::Bool(true)));
    assert_eq!(get("winEqGlobal"), Some(JsValue::Bool(true)));
    assert_eq!(get("docEq"), Some(JsValue::Bool(true)));
    assert_eq!(get("winIsTarget"), Some(JsValue::Bool(true)));
    assert_eq!(get("proto"), Some(JsValue::String(String::from("http:"))));
    assert_eq!(
        get("hostname"),
        Some(JsValue::String(String::from("example.test")))
    );
    assert_eq!(get("port"), Some(JsValue::String(String::from("8080"))));
    assert_eq!(
        get("pathname"),
        Some(JsValue::String(String::from("/dir/page.html")))
    );
    assert_eq!(get("search"), Some(JsValue::String(String::from("?a=1"))));
    assert_eq!(get("hash"), Some(JsValue::String(String::from("#sec"))));
    assert_eq!(get("ua"), Some(JsValue::String(String::from("Helix/0.1"))));
    assert_eq!(get("cookieEnabled"), Some(JsValue::Bool(false)));
    assert_eq!(get("iw"), Some(JsValue::Int(1024)));
    assert_eq!(get("ih"), Some(JsValue::Int(640)));
    assert_eq!(get("dpr"), Some(JsValue::Float(1.5)));
    assert_eq!(get("blockedJs"), Some(JsValue::Bool(true)));
    assert_eq!(get("blockedFile"), Some(JsValue::Bool(true)));

    assert_eq!(
        rt.take_pending_navigation(),
        Some(PendingNavigationCommand::Assign(String::from(
            "http://example.test:8080/next.html"
        )))
    );
}
