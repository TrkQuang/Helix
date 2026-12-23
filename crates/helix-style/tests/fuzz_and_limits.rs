//! Adversarial style, custom-property, pathological-selector, and depth-limit tests.

use std::fmt::Write as _;

use helix_css::Stylesheet;
use helix_dom::Document;
use helix_style::{CustomPropertyValue, StyleResolver};

#[test]
fn handles_recursive_and_billion_laughs_variables_without_panic() {
    let mut css = String::from(
        ":root { --self: var(--self); --c1: var(--c2); --c2: var(--c3); --c3: var(--c1); ",
    );
    for i in 0..25 {
        if i == 0 {
            css.push_str("--b0: x; ");
        } else {
            let _ = write!(css, "--b{i}: var(--b{}) var(--b{}); ", i - 1, i - 1);
        }
    }
    css.push_str("} div { color: var(--c1, red); background-color: var(--b24, blue); }");

    let doc = Document::parse_html("<html><body><div>Hi</div></body></html>").document;
    let map = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(&css))
        .compute_document(&doc)
        .unwrap();
    let div = doc.get_elements_by_tag_name(doc.root(), "div")[0];
    let style = map.get(&doc, div).unwrap();
    assert_eq!(
        style.custom_property("--self"),
        Some(&CustomPropertyValue::GuaranteedInvalid)
    );
    assert_eq!(
        style.custom_property("--c1"),
        Some(&CustomPropertyValue::GuaranteedInvalid)
    );
    assert_eq!(
        style.custom_property("--b24"),
        Some(&CustomPropertyValue::GuaranteedInvalid)
    );
}

#[test]
fn handles_pathological_selectors_and_deep_dom_limit() {
    let html_deep = format!(
        "{}<span>leaf</span>{}",
        "<div>".repeat(80),
        "</div>".repeat(80)
    );
    let doc = Document::parse_html(&html_deep).document;
    let err = StyleResolver::new()
        .with_max_dom_depth(30)
        .compute_document(&doc);
    assert!(err.is_err());

    let pathological_css = "div div div div div div span { color: green; }";
    let ok = StyleResolver::new()
        .with_max_dom_depth(200)
        .with_author_stylesheet(Stylesheet::parse(pathological_css))
        .compute_document(&doc);
    assert!(ok.is_ok());
}

#[test]
fn handles_malformed_style_tags_and_inline_attributes() {
    let html = r#"
        <html><head>
          <style>/* unclosed { color: red; @bad {{</style>
          <style>p { color: var(--missing, ); background-color: rgb(999, -5, 10); }</style>
        </head><body>
          <p style=";;; color: : : ;;; margin: var(;;">ok</p>
        </body></html>
    "#;
    let doc = Document::parse_html(html).document;
    let res = StyleResolver::new().compute_document(&doc);
    assert!(res.is_ok());
}
