//! Milestone 3 tests: DOM manipulation, attributes, `classList`, `innerHTML`,
//! real `helix-css`/`helix-style` selector queries, and structural invariant checks.

use std::cell::RefCell;
use std::rc::Rc;

use helix_core::OriginGenerator;
use helix_dom::Document;
use helix_js::{JsRuntimeLimits, JsValue};
use helix_js_runtime::DocumentJsRuntime;
use helix_network::{CancellationSource, HelixUrl};

fn make_runtime(html: &str) -> (Rc<RefCell<Document>>, DocumentJsRuntime) {
    let parsed =
        helix_html::parse_into_sink(html, Document::new(), helix_html::ParseOptions::default());
    let doc = Rc::new(RefCell::new(parsed.document));
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://example.test/index.html").unwrap();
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
    .expect("runtime");
    (doc, rt)
}

#[test]
#[allow(clippy::too_many_lines)]
fn manipulation_attributes_classlist_and_inner_html_mutate_real_dom() {
    let (doc, mut rt) = make_runtime(
        "<!doctype html><html><body><div id='app'><span id='old'>x</span></div></body></html>",
    );

    let out = rt
        .eval_script(
            r##"
            const app = document.getElementById("app");
            const old = document.getElementById("old");

            // appendChild, insertBefore, replaceChild, removeChild
            const p = document.createElement("p");
            p.setAttribute("data-role", "lead");
            p.textContent = "hello";
            app.appendChild(p);

            const h = document.createElement("h2");
            h.textContent = "title";
            app.insertBefore(h, old);

            const repl = document.createElement("b");
            repl.textContent = "bold";
            app.replaceChild(repl, old);

            // DocumentFragment transparent insertion
            const frag = document.createDocumentFragment();
            const c1 = document.createElement("i"); c1.textContent = "1";
            const c2 = document.createElement("i"); c2.textContent = "2";
            frag.appendChild(c1);
            frag.appendChild(c2);
            app.append(frag, " tail");

            // cloneNode & normalize & contains
            const cloned = p.cloneNode(true);
            cloned.textContent = "cloned";
            app.prepend(cloned);
            const hasC1 = app.contains(c1);
            app.normalize();

            // remove & replaceWith
            const tmp = document.createElement("em");
            repl.replaceWith(tmp);
            tmp.remove();

            // Attributes & classList
            p.classList.add("alpha", "beta");
            const clSame = p.classList === p.classList;
            const toggledOff = p.classList.toggle("beta");
            const replaced = p.classList.replace("alpha", "gamma");
            const hasAttr = p.hasAttribute("data-role");
            const roleVal = p.getAttribute("data-role");
            p.removeAttribute("data-role");
            let badTokenErr = "";
            try { p.classList.add("bad token"); } catch (e) { badTokenErr = e.name; }

            // Hierarchy error must throw DOMException HierarchyRequestError
            let hierErr = "";
            try { p.appendChild(app); } catch (e) { hierErr = e.name; }

            // innerHTML round-trip via real HTML fragment parser
            const box = document.createElement("div");
            box.innerHTML = '<span class="k">A</span><span class="k">B</span>';
            app.appendChild(box);

            ({
                hasC1,
                clSame,
                toggledOff,
                replaced,
                cls: p.className,
                hasAttr,
                roleVal,
                removed: !p.hasAttribute("data-role"),
                badTokenErr,
                hierErr,
                boxChildren: box.children.length,
                boxHtml: box.innerHTML,
                bodyQueryEq: document.body === document.querySelector("body"),
                idQueryEq: app === document.querySelector("#app"),
                matchOk: p.matches("div#app > p.gamma"),
                closestOk: c1.closest("#app") === app,
                qAllLen: app.querySelectorAll("i, span.k").length,
                byTagLen: app.getElementsByTagName("i").length,
                byClsLen: app.getElementsByClassName("k").length,
                firstElTag: app.firstElementChild.tagName,
            })
            "##,
            "m3.js",
        )
        .expect("m3 eval");

    let JsValue::Object(entries) = out else {
        panic!("expected object, got {out:?}");
    };
    let get = |k: &str| entries.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(get("hasC1"), Some(JsValue::Bool(true)));
    assert_eq!(get("clSame"), Some(JsValue::Bool(true)));
    assert_eq!(get("toggledOff"), Some(JsValue::Bool(false)));
    assert_eq!(get("replaced"), Some(JsValue::Bool(true)));
    assert_eq!(get("cls"), Some(JsValue::String(String::from("gamma"))));
    assert_eq!(get("hasAttr"), Some(JsValue::Bool(true)));
    assert_eq!(get("roleVal"), Some(JsValue::String(String::from("lead"))));
    assert_eq!(get("removed"), Some(JsValue::Bool(true)));
    assert_eq!(
        get("badTokenErr"),
        Some(JsValue::String(String::from("InvalidCharacterError")))
    );
    assert_eq!(
        get("hierErr"),
        Some(JsValue::String(String::from("HierarchyRequestError")))
    );
    assert_eq!(get("boxChildren"), Some(JsValue::Int(2)));
    assert_eq!(
        get("boxHtml"),
        Some(JsValue::String(String::from(
            "<span class=\"k\">A</span><span class=\"k\">B</span>"
        )))
    );
    assert_eq!(get("bodyQueryEq"), Some(JsValue::Bool(true)));
    assert_eq!(get("idQueryEq"), Some(JsValue::Bool(true)));
    assert_eq!(get("matchOk"), Some(JsValue::Bool(true)));
    assert_eq!(get("closestOk"), Some(JsValue::Bool(true)));
    assert_eq!(get("qAllLen"), Some(JsValue::Int(4)));
    assert_eq!(get("byTagLen"), Some(JsValue::Int(2)));
    assert_eq!(get("byClsLen"), Some(JsValue::Int(2)));
    assert_eq!(get("firstElTag"), Some(JsValue::String(String::from("P"))));

    // Invalid CSS selector throws SyntaxError.
    let bad_sel = rt
        .eval_script(
            "(() => { try { document.querySelector('div[['); return ''; } catch (e) { return e.name; } })()",
            "badsel.js",
        )
        .expect("bad sel");
    assert_eq!(bad_sel, JsValue::String(String::from("SyntaxError")));

    // Real DOM structural invariants must hold after all mutations.
    doc.borrow().validate_invariants().expect("DOM invariants");
}

#[test]
fn continuous_mutation_stress_keeps_dom_invariants() {
    let (doc, mut rt) =
        make_runtime("<!doctype html><html><body><ul id='list'></ul></body></html>");
    rt.eval_script(
        r#"
        const list = document.getElementById("list");
        for (let i = 0; i < 150; i++) {
            const li = document.createElement("li");
            li.classList.add("item", i % 2 === 0 ? "even" : "odd");
            li.textContent = "Row " + i;
            list.appendChild(li);
            if (i % 5 === 0 && list.firstElementChild) {
                list.removeChild(list.firstElementChild);
            }
        }
        "#,
        "stress_m3.js",
    )
    .expect("stress m3");
    doc.borrow().validate_invariants().expect("invariants");
    let count = doc
        .borrow()
        .get_elements_by_tag_name(doc.borrow().root(), "li")
        .len();
    assert_eq!(count, 120);
}
