//! Minimal regression tests for real bugs caught during Phase 3 testing and fuzzing.

use helix_dom::Document;

#[test]
fn regression_insert_before_self_does_not_corrupt_sibling_links() {
    let mut doc = Document::new();
    let div = doc.create_element("div").unwrap();
    let a = doc.create_element("a").unwrap();
    let b = doc.create_element("b").unwrap();
    doc.append_child(div, a).unwrap();
    doc.append_child(div, b).unwrap();
    // Inserting `a` before itself must be a no-op keeping [a, b] intact.
    doc.insert_before(div, a, Some(a)).unwrap();
    doc.validate_invariants().unwrap();
    assert_eq!(doc.children(div).collect::<Vec<_>>(), vec![a, b]);
}

#[test]
fn regression_template_inside_table_stays_in_table_not_foster_parented() {
    let res = Document::parse_html("<table><template></template></table>");
    res.document.validate_invariants().unwrap();
    assert_eq!(
        res.document.to_html5lib_tree_string(),
        "| <html>\n|   <head>\n|   <body>\n|     <table>\n|       <template>\n|         content"
    );
}
