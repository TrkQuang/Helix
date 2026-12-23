//! Milestone 2 tests: live shared `helix-dom` wrappers, Web IDL prototype chain,
//! `WeakRef` wrapper identity, disposal invalidation, and GC stress.

use std::cell::RefCell;
use std::rc::Rc;

use helix_core::OriginGenerator;
use helix_dom::Document;
use helix_js::{JsRuntimeLimits, JsValue};
use helix_js_runtime::DocumentJsRuntime;
use helix_network::{CancellationSource, HelixUrl};

fn make_runtime(html: &str) -> (Rc<RefCell<Document>>, DocumentJsRuntime, CancellationSource) {
    let parsed =
        helix_html::parse_into_sink(html, Document::new(), helix_html::ParseOptions::default());
    let doc = Rc::new(RefCell::new(parsed.document));
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://example.test/page.html").unwrap();
    let origin = url.origin(&mut gen);
    let cancel = CancellationSource::new();
    let rt = DocumentJsRuntime::with_document(
        1,
        Rc::clone(&doc),
        url,
        origin,
        cancel.token(),
        JsRuntimeLimits::default(),
    )
    .expect("DocumentJsRuntime::with_document");
    (doc, rt, cancel)
}

#[test]
fn wrapper_identity_prototype_chain_and_real_dom_backing() {
    let (doc, mut rt, _cancel) = make_runtime(
        "<!doctype html><html><head><title>Helix M2</title></head><body><p id='p1' class='lead'>Hello</p></body></html>",
    );

    let same = rt
        .eval_script(
            r#"
            const b1 = document.body;
            const b2 = document.body;
            b1._expando = "kept";
            const headOk = document.documentElement.firstChild === document.head;
            const bodyOk = document.documentElement.lastChild === document.body;
            const p = document.body.firstChild;
            const protoOk =
                (b1 instanceof HTMLElement) &&
                (b1 instanceof Element) &&
                (b1 instanceof Node) &&
                (b1 instanceof EventTarget) &&
                (document instanceof Document) &&
                (document instanceof Node) &&
                (p.firstChild instanceof Text) &&
                (p.firstChild instanceof CharacterData);
            const bridgeHidden = typeof __helix_bridge === "undefined";
            ({
                same: b1 === b2,
                expando: b2._expando,
                headOk,
                bodyOk,
                protoOk,
                bridgeHidden,
                title: document.title,
                url: document.URL,
                pTag: p.tagName,
                pLocal: p.localName,
                pId: p.id,
                pClass: p.className,
                pText: p.textContent,
                pParentIsBody: p.parentElement === b1,
                kidsLen: b1.childNodes.length,
                ownerDoc: b1.ownerDocument === document,
                connected: p.isConnected,
            })
            "#,
            "identity.js",
        )
        .expect("eval identity");

    let JsValue::Object(entries) = same else {
        panic!("expected object, got {same:?}");
    };
    let get = |k: &str| entries.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(get("same"), Some(JsValue::Bool(true)));
    assert_eq!(get("expando"), Some(JsValue::String(String::from("kept"))));
    assert_eq!(get("headOk"), Some(JsValue::Bool(true)));
    assert_eq!(get("bodyOk"), Some(JsValue::Bool(true)));
    assert_eq!(get("protoOk"), Some(JsValue::Bool(true)));
    assert_eq!(get("bridgeHidden"), Some(JsValue::Bool(true)));
    assert_eq!(
        get("title"),
        Some(JsValue::String(String::from("Helix M2")))
    );
    assert_eq!(get("pTag"), Some(JsValue::String(String::from("P"))));
    assert_eq!(get("pLocal"), Some(JsValue::String(String::from("p"))));
    assert_eq!(get("pId"), Some(JsValue::String(String::from("p1"))));
    assert_eq!(get("pClass"), Some(JsValue::String(String::from("lead"))));
    assert_eq!(get("pText"), Some(JsValue::String(String::from("Hello"))));
    assert_eq!(get("pParentIsBody"), Some(JsValue::Bool(true)));
    assert_eq!(get("kidsLen"), Some(JsValue::Int(1)));
    assert_eq!(get("ownerDoc"), Some(JsValue::Bool(true)));
    assert_eq!(get("connected"), Some(JsValue::Bool(true)));

    // Mutate title, id, className, textContent from JS and verify real Rust DOM changed!
    let before_count = doc.borrow().node_count();
    rt.eval_script(
        r#"
        document.title = "Updated Title";
        const pEl = document.body.firstChild;
        pEl.id = "p2";
        pEl.className = "hero active";
        pEl.textContent = "Updated from JS";
        const extra = document.createElement("div");
        const txt = document.createTextNode("detached");
        const cmt = document.createComment("note");
        const frag = document.createDocumentFragment();
        globalThis._extra = extra;
        "#,
        "mutate.js",
    )
    .expect("mutate");

    assert_eq!(doc.borrow().title(), "Updated Title");
    assert!(doc.borrow().node_count() >= before_count + 4);
    let body = doc.borrow().body_element().unwrap();
    let p = doc.borrow().first_child(body).unwrap();
    assert_eq!(doc.borrow().element_id(p), Some("p2"));
    assert_eq!(doc.borrow().get_attribute(p, "class"), Some("hero active"));
    assert_eq!(doc.borrow().text_content(p), "Updated from JS");
    assert!(rt.take_invalidation().any_render_dirty());
}

#[test]
fn disposed_handles_and_gc_recreation_stress() {
    let (_doc, mut rt, _cancel) = make_runtime("<!doctype html><html><body></body></html>");
    rt.eval_script("globalThis._saved = document.body;", "save.js")
        .expect("save");
    rt.dispose();
    assert!(rt
        .eval_script("globalThis._saved.tagName", "after.js")
        .is_err());

    for i in 0..20 {
        let (d, mut r, _c) =
            make_runtime("<!doctype html><html><body><span>hi</span></body></html>");
        r.eval_script(
            r#"
            for (let k = 0; k < 25; k++) {
                const el = document.createElement("div");
                el.id = "n" + k;
            }
            "#,
            "stress.js",
        )
        .expect("stress");
        assert!(d.borrow().node_count() > 25, "iter {i}");
        r.run_gc();
        r.dispose();
    }
}
