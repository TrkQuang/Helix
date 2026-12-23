//! Milestone 10 tests for `IncrementalHtmlParser`: pause at `</script>`,
//! exact cursor splicing (`document.write()`), `<template><script>` exclusion,
//! `max_input_bytes` enforcement, and `cancel()`.

use helix_html::{HtmlDocument, IncrementalHtmlParser, ParseOptions, ParseStep, TreeSink};

#[test]
fn pauses_at_script_and_splices_at_exact_cursor() {
    let html = String::from(
        "<!doctype html><html><body><div id='before'>A</div><script>x()</script><div id='after'>B</div></body></html>",
    );
    let mut parser = IncrementalHtmlParser::new(html, HtmlDocument::new(), ParseOptions::default());

    let step = parser.step_until_script();
    assert!(matches!(step, ParseStep::ScriptReady(_)));
    let tree_mid = parser.sink().to_html5lib_tree_string();
    assert!(tree_mid.contains("before"));
    assert!(!tree_mid.contains("after"));

    parser
        .insert_at_insertion_point("<p id='written'>W</p>")
        .expect("splice");

    assert!(matches!(parser.step_until_script(), ParseStep::Finished));
    let res = parser.finish();
    assert!(res.aborted.is_none());
    let tree_end = res.document.to_html5lib_tree_string();
    let idx_before = tree_end.find("before").expect("before");
    let idx_written = tree_end.find("written").expect("written");
    let idx_after = tree_end.find("after").expect("after");
    assert!(idx_before < idx_written && idx_written < idx_after);
}

#[test]
fn template_script_does_not_pause_and_limits_and_cancel_work() {
    let html = String::from(
        "<!doctype html><html><body><template><script>inert()</script></template><p>ok</p></body></html>",
    );
    let mut parser = IncrementalHtmlParser::new(html, HtmlDocument::new(), ParseOptions::default());
    assert!(matches!(parser.step_until_script(), ParseStep::Finished));
    assert!(parser.finish().aborted.is_none());

    let limited_opts = ParseOptions {
        max_input_bytes: 64,
        ..ParseOptions::default()
    };
    let mut limited = IncrementalHtmlParser::new(
        String::from("<html><body><script>1</script><p>end</p></body></html>"),
        HtmlDocument::new(),
        limited_opts,
    );
    assert!(matches!(
        limited.step_until_script(),
        ParseStep::ScriptReady(_)
    ));
    assert!(limited.insert_at_insertion_point(&"x".repeat(40)).is_err());
    limited.cancel();
    assert!(limited.is_finished());
    assert!(matches!(limited.step_until_script(), ParseStep::Aborted(_)));
    let _ = limited.sink().node_count();
}
