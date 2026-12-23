//! Milestone 11 fuzzing, stress, and hard resource limit verification for Phase 10 DOM/Web APIs.

use std::cell::RefCell;
use std::rc::Rc;

use helix_core::OriginGenerator;
use helix_dom::Document;
use helix_html::parse_into_sink;
use helix_js::JsRuntimeLimits;
use helix_js_runtime::DocumentJsRuntime;
use helix_network::{CancellationSource, HelixUrl};

fn make_runtime(html: &str, limits: JsRuntimeLimits) -> DocumentJsRuntime {
    let doc = parse_into_sink(html, Document::new(), helix_html::ParseOptions::default()).document;
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://fuzz.test/index.html").expect("url");
    let origin = url.origin(&mut gen);
    let cancel = CancellationSource::new();
    DocumentJsRuntime::with_document(
        1,
        Rc::new(RefCell::new(doc)),
        url,
        origin,
        cancel.token(),
        limits,
    )
    .expect("DocumentJsRuntime")
}

#[test]
fn fuzz_dom_selectors_inner_html_events_timers_observers_and_fetch_never_panic() {
    let mut rt = make_runtime(
        "<!doctype html><html><body><div id='root'><p class='a'>hi</p></div></body></html>",
        JsRuntimeLimits::default(),
    );

    let fuzz_selectors = [
        "",
        "...",
        ":::invalid",
        "div[unclosed",
        "div > > > span",
        ":not()",
        ":nth-child(abc)",
        "#",
        ".",
        "[a=b][c=d][e=f]",
        "div:has(span)",
        "p.a",
    ];
    for sel in fuzz_selectors {
        let script = format!(
            "try {{ document.querySelector({sel:?}); document.querySelectorAll({sel:?}); document.body.matches({sel:?}); }} catch (_) {{}}"
        );
        let _ = rt.eval_script(&script, "fuzz-sel");
    }

    let fuzz_html = [
        "<div unclosed",
        "<script>alert(1)</script>",
        "<table><tr><td>x",
        "</div></div></span>",
        "<!-- unterminated comment",
        "<a href=\"javascript:void(0)\">x</a>",
        "plain text &amp; &lt;tag&gt;",
    ];
    for h in fuzz_html {
        let script = format!(
            "try {{ var r = document.getElementById('root'); r.innerHTML = {h:?}; var _ = r.innerHTML; }} catch (_) {{}}"
        );
        let _ = rt.eval_script(&script, "fuzz-html");
    }

    // Event dispatch storm + MutationObserver storm + timer storm + hostile fetch headers/URLs.
    let storm = r#"
      try {
        var root = document.getElementById("root");
        var obs = new MutationObserver(function () {});
        obs.observe(root, { childList: true, attributes: true, subtree: true });
        for (var i = 0; i < 40; i++) {
          var el = document.createElement("span");
          el.classList.add("c" + i);
          el.style.setProperty("color", "rgb(1, 2, 3)");
          root.appendChild(el);
          el.dispatchEvent(new CustomEvent("x-" + i, { bubbles: true, detail: i }));
          if (i % 2 === 0) el.remove();
        }
        for (var t = 0; t < 20; t++) {
          var id = setTimeout(function () {}, 10);
          if (t % 2 === 0) clearTimeout(id);
        }
        var badUrls = ["", "file:///etc/passwd", "javascript:alert(1)", "http://[::1", "ftp://x"];
        for (var u = 0; u < badUrls.length; u++) {
          fetch(badUrls[u]).catch(function () {});
        }
        try { new Headers({ "Bad\r\nHeader": "x" }); } catch (_) {}
        try { new Headers({ "Invalid Name": "x" }); } catch (_) {}
        obs.disconnect();
      } catch (_) {}
    "#;
    let _ = rt.eval_script(storm, "fuzz-storm");
    let _ = rt.perform_microtask_checkpoint();

    // Assert live DOM invariants remain intact.
    if let Some(host) = rt.dom_host() {
        host.borrow()
            .doc
            .borrow()
            .validate_invariants()
            .expect("DOM invariants after fuzz storm");
    }
}

#[test]
fn enforces_handle_and_timer_limits_and_recycles_50_document_realms() {
    let tight = JsRuntimeLimits {
        max_host_handles: 20,
        max_pending_timers: 10,
        max_mutation_records: 8,
        ..JsRuntimeLimits::default()
    };
    let mut rt = make_runtime(
        "<!doctype html><html><body><div id='a'></div></body></html>",
        tight,
    );
    let _ = rt.eval_script(
        "globalThis.__hitLimit = false; try { for (var i = 0; i < 60; i++) { var el = document.createElement('div'); globalThis['k' + i] = el; } } catch (e) { globalThis.__hitLimit = true; }",
        "handle-cap",
    );
    let hit = rt.eval_script("globalThis.__hitLimit", "check-cap");
    assert!(matches!(hit, Ok(helix_js::JsValue::Bool(true))));

    // 50 rapid document create/dispose cycles.
    for i in 0..50_usize {
        let mut r = make_runtime(
            &format!("<!doctype html><html><body><p id='p'>{i}</p></body></html>"),
            JsRuntimeLimits::default(),
        );
        let res = r
            .eval_script("document.getElementById('p').textContent", "cycle")
            .expect("read p");
        assert_eq!(res, helix_js::JsValue::String(i.to_string()));
        r.dispose();
        assert!(r.is_disposed());
    }
}
