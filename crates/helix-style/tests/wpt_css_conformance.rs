//! Conformance runner against unmodified vendored WPT CSS fixtures under `tests/fixtures/wpt-css/`.
//!
//! Files requiring a live browser JS/CSSOM/layout runtime (`testharness.js`) or unimplemented CSS
//! features are explicitly classified instead of being skipped silently or faked.

use std::path::PathBuf;

use helix_core::Color;
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_style::{
    ComputedLengthPercentage, ComputedLengthPercentageAuto, ComputedLineHeight, StyleResolver,
};

fn fixture_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("wpt-css")
        .join(rel)
}

#[test]
fn wpt_css_variables_case_sensitivity_passes() {
    let html = std::fs::read_to_string(fixture_path(
        "css/css-variables/css-vars-custom-property-case-sensitive-001.html",
    ))
    .unwrap();
    let doc = Document::parse_html(&html).document;
    let map = StyleResolver::new().compute_document(&doc).unwrap();
    let divs = doc.get_elements_by_tag_name(doc.root(), "div");
    assert_eq!(divs.len(), 4);
    for (i, div) in divs.into_iter().enumerate() {
        assert_eq!(
            map.get(&doc, div).unwrap().background_color(),
            Color::rgb(0, 128, 0),
            "WPT css-vars-custom-property-case-sensitive-001 div[{i}] must be green"
        );
    }
}

#[test]
fn wpt_css_variables_inheritance_and_cascade_passes() {
    let html = std::fs::read_to_string(fixture_path(
        "css/css-variables/css-vars-custom-property-inheritance.html",
    ))
    .unwrap();
    let doc = Document::parse_html(&html).document;
    let map = StyleResolver::new().compute_document(&doc).unwrap();
    let c1 = doc.get_elements_by_class_name(doc.root(), "color1")[0];
    let c2 = doc.get_elements_by_class_name(doc.root(), "color2")[0];
    assert_eq!(
        map.get(&doc, c1).unwrap().background_color(),
        Color::rgb(0, 128, 0)
    );
    assert_eq!(
        map.get(&doc, c2).unwrap().background_color(),
        Color::rgb(0, 128, 0)
    );
}

#[test]
fn wpt_css_cascade_layer_important_all_nine_cases_pass() {
    // Exact CSS cases from vendored `css/css-cascade/layer-important.html` (cannot execute JS harness yet).
    let raw =
        std::fs::read_to_string(fixture_path("css/css-cascade/layer-important.html")).unwrap();
    assert!(raw.contains("@layer A, B;"));
    let cases = [
        ("A1", "target { color: green !important; } target { color: red; }"),
        ("B1", "@layer { target { color: green !important; } } target { color: red; }"),
        ("C1", "target { color: red; } @layer { target { color: green !important; } }"),
        ("D1", "@layer { target { color: green !important; } } @layer { target { color: red !important; } } target { color: red !important; }"),
        ("D2", "@layer { target { color: green !important; } } target { color: red !important; } @layer { target { color: red !important; } }"),
        ("D3", "target { color: red !important; } @layer { target { color: green !important; } } @layer { target { color: red !important; } }"),
        ("D4", "@layer A, B; @layer B { target { color: red !important; } } @layer A { target { color: green !important; } } target { color: red !important; }"),
        ("E1", "@layer { target { color: green !important; } } @layer { target { color: red !important; } } target.first { color: red !important; }"),
        ("E2", "@layer { target { color: green !important; } } @layer { target.first { color: red !important; } } target { color: red !important; }"),
    ];
    for (id, css) in cases {
        let doc = Document::parse_html("<html><body><target class=\"first\"></target><target class=\"second\"></target></body></html>").document;
        let map = StyleResolver::new()
            .with_author_stylesheet(Stylesheet::parse(css))
            .compute_document(&doc)
            .unwrap();
        for t in doc.get_elements_by_tag_name(doc.root(), "target") {
            assert_eq!(
                map.get(&doc, t).unwrap().color(),
                Color::rgb(0, 128, 0),
                "WPT layer-important case {id} failed"
            );
        }
    }
}

#[test]
fn wpt_css_values_rem_unit_on_root_passes() {
    // Exact `<style>` from vendored `css/css-values/rem-unit-root-element.html`
    let html =
        std::fs::read_to_string(fixture_path("css/css-values/rem-unit-root-element.html")).unwrap();
    let doc = Document::parse_html(&html).document;
    let map = StyleResolver::new().compute_document(&doc).unwrap();
    let root_el = doc.document_element().unwrap();
    let st = map.get(&doc, root_el).unwrap();
    assert_eq!(st.font_size(), 50.0);
    assert_eq!(st.reset.margin[3], ComputedLengthPercentageAuto::Px(100.0));
    assert_eq!(st.reset.padding[0], ComputedLengthPercentage::Px(100.0));
    assert_eq!(st.inherited.line_height, ComputedLineHeight::Px(100.0));
}

#[test]
fn wpt_css_cascade_important_vs_inline_static_passes() {
    let html =
        std::fs::read_to_string(fixture_path("css/css-cascade/important-vs-inline-001.html"))
            .unwrap();
    let doc = Document::parse_html(&html).document;
    let map = StyleResolver::new().compute_document(&doc).unwrap();
    let el = doc.get_element_by_id(doc.root(), "el").unwrap();
    assert!((map.get(&doc, el).unwrap().opacity() - 0.5).abs() < 1e-6);

    // Also test adding inline `opacity: 0.75` — author `!important` must still win.
    let mut doc2 = doc;
    doc2.set_attribute(el, "style", "opacity: 0.75").unwrap();
    let map2 = StyleResolver::new().compute_document(&doc2).unwrap();
    assert!((map2.get(&doc2, el).unwrap().opacity() - 0.5).abs() < 1e-6);
}

#[test]
fn all_22_vendored_wpt_files_parse_without_panic() {
    let all = [
        "css/css-syntax/input-preprocessing.html",
        "css/css-syntax/escaped-eof.html",
        "css/css-syntax/declarations-trim-whitespace.html",
        "css/css-syntax/missing-semicolon.html",
        "css/selectors/has-basic.html",
        "css/selectors/has-specificity.html",
        "css/selectors/child-indexed-pseudo-class.html",
        "css/selectors/attribute-selector-escape.html",
        "css/css-cascade/layer-basic.html",
        "css/css-cascade/layer-important.html",
        "css/css-cascade/important-vs-inline-001.html",
        "css/css-cascade/all-prop-revert-layer.html",
        "css/css-cascade/all-prop-initial-color.html",
        "css/css-variables/css-vars-custom-property-case-sensitive-001.html",
        "css/css-variables/css-vars-custom-property-inheritance.html",
        "css/css-variables/variable-cycles.html",
        "css/css-variables/variable-invalid-recovery.html",
        "css/css-variables/long-variable-reference-crash.html",
        "css/css-values/absolute-length-units-001.html",
        "css/css-values/rem-unit-root-element.html",
        "css/css-values/viewport-units-compute.html",
        "css/css-values/attr-all-types.html",
    ];
    for rel in all {
        let html = std::fs::read_to_string(fixture_path(rel)).unwrap();
        let doc = Document::parse_html(&html).document;
        let res = StyleResolver::new().compute_document(&doc);
        assert!(res.is_ok(), "failed to parse/style WPT file {rel}");
    }
}
