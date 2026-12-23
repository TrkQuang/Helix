//! Milestone 6 tests: CSSOM `element.style`, `getComputedStyle`, and paint-only
//! `StyleAndPaint` invalidation skipping relayout in `BrowserRuntime`.

use std::cell::RefCell;
use std::rc::Rc;

use helix_core::OriginGenerator;
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_js::{JsRuntimeLimits, JsValue};
use helix_js_runtime::DocumentJsRuntime;
use helix_network::{CancellationSource, HelixUrl};

#[test]
fn cssom_style_proxy_and_get_computed_style_use_real_css_engine() {
    let parsed = helix_html::parse_into_sink(
        "<!doctype html><html><body><div id='box' class='card'>Hi</div></body></html>",
        Document::new(),
        helix_html::ParseOptions::default(),
    );
    let doc = Rc::new(RefCell::new(parsed.document));
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://example.test/cssom.html").unwrap();
    let origin = url.origin(&mut gen);
    let cancel = CancellationSource::new();
    let mut rt = DocumentJsRuntime::with_document(
        1,
        Rc::clone(&doc),
        url,
        origin,
        cancel.token(),
        JsRuntimeLimits::default(),
    )
    .expect("runtime");
    rt.set_author_stylesheets(vec![Stylesheet::parse(
        ".card { color: rgb(10, 20, 30); display: block; } .hot { background-color: rgb(255, 0, 0); }",
    )]);

    let out = rt
        .eval_script(
            r##"
            const box = document.getElementById("box");
            const c0 = getComputedStyle(box).color;
            const d0 = getComputedStyle(box).display;

            // Paint-only inline change
            box.style.backgroundColor = "#00ff00";
            const bgAttr = box.getAttribute("style");
            const bgComputed = getComputedStyle(box).backgroundColor;
            const sameProxy = box.style === box.style;

            // Unsupported property returns ""
            const unsup = getComputedStyle(box).getPropertyValue("backdrop-filter");

            // removeProperty & cssText
            box.style.setProperty("opacity", "0.5");
            const op = getComputedStyle(box).opacity;
            const rem = box.style.removeProperty("opacity");

            ({ c0, d0, bgAttr, bgComputed, sameProxy, unsup, op, rem, styleLen: box.style.length })
            "##,
            "cssom.js",
        )
        .expect("cssom");

    let JsValue::Object(entries) = out else {
        panic!("expected object, got {out:?}");
    };
    let get = |k: &str| entries.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(
        get("c0"),
        Some(JsValue::String(String::from("rgb(10, 20, 30)")))
    );
    assert_eq!(get("d0"), Some(JsValue::String(String::from("block"))));
    assert_eq!(
        get("bgComputed"),
        Some(JsValue::String(String::from("rgb(0, 255, 0)")))
    );
    assert_eq!(get("sameProxy"), Some(JsValue::Bool(true)));
    assert_eq!(get("unsup"), Some(JsValue::String(String::new())));
    assert_eq!(get("op"), Some(JsValue::String(String::from("0.5"))));
    assert_eq!(get("rem"), Some(JsValue::String(String::from("0.5"))));
    assert_eq!(get("styleLen"), Some(JsValue::Int(1)));

    // Only paint-only properties were mutated -> layout must be false, style/paint true!
    let flags = rt.take_invalidation();
    assert!(flags.style && flags.paint);
    assert!(
        !flags.layout,
        "paint-only change must not mark layout dirty"
    );

    // Mutating width MUST mark layout dirty.
    rt.eval_script(
        "document.getElementById('box').style.width = '120px';",
        "w.js",
    )
    .expect("width");
    let flags2 = rt.take_invalidation();
    assert!(flags2.layout && flags2.style && flags2.paint);
}
