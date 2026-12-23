//! Integration tests for `helix-js-runtime` script discovery, microtasks, and lifecycle disposal.

use helix_core::OriginGenerator;
use helix_dom::Document;
use helix_js::{JsRuntimeLimits, JsValue};
use helix_js_runtime::{
    discover_scripts, DocumentJsRuntime, JsDiagnosticKind, ScriptExecutionMode,
};
use helix_network::{CancellationSource, HelixUrl};

#[test]
fn discovers_and_classifies_scripts_per_html_rules() {
    let html = r#"<html><head>
        <script>window.a = 1;</script>
        <script src="/sync.js"></script>
        <script src="/defer.js" defer></script>
        <script src="/async.js" async></script>
        <script type="module" src="/mod.mjs"></script>
        <script type="application/json">{"ignored":true}</script>
        <script type="text/javascript">window.b = 2;</script>
    </head></html>"#;
    let doc = Document::parse_html(html).document;
    let base = HelixUrl::parse("https://helix.test/dir/index.html").unwrap();
    let (scripts, diags) = discover_scripts(&doc, &base, 16);
    assert_eq!(diags, []);
    assert_eq!(scripts.len(), 6);
    assert_eq!(scripts[0].mode, ScriptExecutionMode::ClassicInline);
    assert_eq!(scripts[1].mode, ScriptExecutionMode::ClassicExternal);
    assert_eq!(
        scripts[1].src_url.as_ref().unwrap().as_str(),
        "https://helix.test/sync.js"
    );
    assert_eq!(scripts[2].mode, ScriptExecutionMode::ClassicDefer);
    assert_eq!(scripts[3].mode, ScriptExecutionMode::ClassicAsync);
    assert_eq!(scripts[4].mode, ScriptExecutionMode::Module);
    assert_eq!(scripts[5].mode, ScriptExecutionMode::ClassicInline);
}

#[test]
fn schedules_nested_microtasks_unhandled_rejections_and_callback_errors() {
    let mut gen = OriginGenerator::new();
    let cancel = CancellationSource::new();
    let mut rt = DocumentJsRuntime::new(
        1,
        None,
        gen.new_opaque(),
        cancel.token(),
        JsRuntimeLimits::default(),
    )
    .unwrap();

    rt.eval_script(
        r"
        globalThis.seq = [];
        Promise.resolve().then(() => {
            seq.push('a');
            Promise.resolve().then(() => seq.push('c'));
        }).then(() => seq.push('b'));
        seq.push('sync');
        ",
        "microtask.js",
    )
    .unwrap();
    let seq = rt.eval_script("seq.join(',')", "verify.js").unwrap();
    assert_eq!(seq, JsValue::String(String::from("sync,a,c,b")));

    // Exception inside Promise callback is captured as unhandled rejection.
    rt.eval_script(
        "Promise.resolve().then(() => { throw new Error('cb fail'); });",
        "cb_err.js",
    )
    .unwrap();
    assert!(
        rt.diagnostics()
            .iter()
            .any(|d| d.kind == JsDiagnosticKind::UnhandledRejection),
        "diags={:?}",
        rt.diagnostics()
    );
}

#[test]
fn module_boundary_never_executes_as_classic_and_dispose_clears_state() {
    let mut gen = OriginGenerator::new();
    let cancel = CancellationSource::new();
    let mut rt = DocumentJsRuntime::new(
        2,
        None,
        gen.new_opaque(),
        cancel.token(),
        JsRuntimeLimits::default(),
    )
    .unwrap();
    let doc =
        Document::parse_html(r#"<script type="module">globalThis.ranModule = true;</script>"#)
            .document;
    let (scripts, _) = discover_scripts(&doc, &HelixUrl::about_blank(), 8);
    rt.handle_module_script(&scripts[0]);
    assert_eq!(
        rt.eval_script("typeof ranModule", "check.js").unwrap(),
        JsValue::String(String::from("undefined"))
    );
    assert!(rt
        .diagnostics()
        .iter()
        .any(|d| d.kind == JsDiagnosticKind::UnsupportedFeature));

    cancel.cancel();
    let err = rt.eval_script("1 + 1", "cancelled.js").unwrap_err();
    assert_eq!(err.kind, JsDiagnosticKind::Cancelled);

    rt.dispose();
    assert!(rt.is_disposed());
    assert!(rt.handles().is_disposed());
}
