//! Minimal regression tests for every bug caught by `html5lib-tests` and fuzzing.

use helix_html::parse_document;

#[test]
fn regression_adoption_agency_with_table_common_ancestor() {
    // Previously detached <p> without re-attaching it to <body> when common ancestor was <table>.
    let res = parse_document("<table><a>1<p>2</a>3</p>");
    res.document.validate_invariants().unwrap();
    assert_eq!(
        res.document.to_html5lib_tree_string(),
        "| <html>\n|   <head>\n|   <body>\n|     <a>\n|       \"1\"\n|     <p>\n|       <a>\n|         \"2\"\n|       \"3\"\n|     <table>"
    );
}

#[test]
fn regression_svg_font_namespace_and_breakout_attrs() {
    // <svg><font> stays in SVG namespace unless color/face/size attribute triggers breakout.
    let plain = parse_document("<svg><font id=foo></font></svg>");
    plain.document.validate_invariants().unwrap();
    assert!(plain
        .document
        .to_html5lib_tree_string()
        .contains("<svg font>"));

    let breakout = parse_document("<svg><font color=red></font></svg>");
    breakout.document.validate_invariants().unwrap();
    let tree = breakout.document.to_html5lib_tree_string();
    assert!(tree.contains("|     <svg svg>\n|     <font>\n|       color=\"red\""));
}

#[test]
fn regression_svg_title_stays_in_data_state_not_rcdata() {
    // Inside <svg>, <title> must not switch tokenizer to HTML RCDATA state.
    let res = parse_document("<svg><title><![CDATA[x]]>");
    res.document.validate_invariants().unwrap();
    assert_eq!(
        res.document.to_html5lib_tree_string(),
        "| <html>\n|   <head>\n|   <body>\n|     <svg svg>\n|       <svg title>\n|         \"x\""
    );
}

#[test]
fn regression_svg_foreign_object_case_adjustment() {
    let res = parse_document("<svg><foreignobject><p>hi</p></foreignobject></svg>");
    res.document.validate_invariants().unwrap();
    assert!(res
        .document
        .to_html5lib_tree_string()
        .contains("<svg foreignObject>"));
}

#[test]
fn regression_token_limit_sets_aborted_error() {
    use helix_core::HelixError;
    use helix_html::{parse_document_with_options, ParseOptions};
    let opts = ParseOptions {
        max_tokens: 2,
        ..ParseOptions::default()
    };
    let res = parse_document_with_options("<a></a><b></b><c></c>", opts);
    assert!(matches!(
        res.aborted,
        Some(HelixError::LimitExceeded {
            resource: "html_tokens",
            ..
        })
    ));
}

#[test]
fn regression_diagnostic_dropped_count_preserved_across_merge() {
    use helix_core::ResourceLimits;
    use helix_html::{parse_document_with_options, ParseOptions};
    let opts = ParseOptions {
        limits: ResourceLimits {
            max_diagnostics: 2,
            ..ResourceLimits::default()
        },
        ..ParseOptions::default()
    };
    let res = parse_document_with_options("</br></br></br></br></br>", opts);
    // 1 missing-doctype + 5 unexpected-br-end-tag = 6 total diagnostics.
    assert_eq!(res.diagnostics.entries().len(), 2);
    assert_eq!(res.diagnostics.dropped_count(), 4);
    assert_eq!(res.diagnostics.total_count(), 6);
}
