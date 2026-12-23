//! Integration tests verifying `helix-html` <-> `helix-dom` direct `TreeSink` parsing,
//! `<template>` inert content semantics, and fragment parsing for future `innerHTML`.

use helix_dom::Document;
use helix_html::Namespace;

#[test]
fn parses_phase2_regression_scenarios_directly_into_dom() {
    let adopt = Document::parse_html("<table><a>1<p>2</a>3</p>");
    adopt.document.validate_invariants().unwrap();
    assert_eq!(
        adopt.document.to_html5lib_tree_string(),
        "| <html>\n|   <head>\n|   <body>\n|     <a>\n|       \"1\"\n|     <p>\n|       <a>\n|         \"2\"\n|       \"3\"\n|     <table>"
    );

    let svg_breakout = Document::parse_html("<svg><font color=red></font></svg>");
    svg_breakout.document.validate_invariants().unwrap();
    assert!(svg_breakout
        .document
        .to_html5lib_tree_string()
        .contains("|     <svg svg>\n|     <font>\n|       color=\"red\""));

    let svg_title = Document::parse_html("<svg><title><![CDATA[x]]>");
    svg_title.document.validate_invariants().unwrap();
    assert_eq!(
        svg_title.document.to_html5lib_tree_string(),
        "| <html>\n|   <head>\n|   <body>\n|     <svg svg>\n|       <svg title>\n|         \"x\""
    );

    let svg_fo = Document::parse_html("<svg><foreignobject><p>hi</p></foreignobject></svg>");
    svg_fo.document.validate_invariants().unwrap();
    assert!(svg_fo
        .document
        .to_html5lib_tree_string()
        .contains("<svg foreignObject>"));
}

#[test]
fn template_content_is_inert_fragment_and_reusable_via_clone_and_adopt() {
    let res = Document::parse_html(
        "<!DOCTYPE html><template id=\"t\"><p class=\"item\">Hello</p></template><div id=\"host\"></div>",
    );
    let mut doc = res.document;
    doc.validate_invariants().unwrap();

    let tmpl = doc.get_element_by_id(doc.root(), "t").unwrap();
    let host = doc.get_element_by_id(doc.root(), "host").unwrap();
    let content = doc.template_contents(tmpl).unwrap();
    assert_eq!(
        doc.owner_document(content),
        Some(doc.inert_template_document_id())
    );
    assert!(doc.has_child_nodes(content));
    assert!(!doc.is_connected(doc.first_child(content).unwrap()));
    // Descendant query on document root does not leak inert template contents.
    assert_eq!(doc.get_elements_by_class_name(doc.root(), "item"), []);

    // Clone content, adopt into live doc, and append to host.
    let cloned_frag = doc.clone_node(content, true).unwrap();
    let adopted = doc.adopt_node(cloned_frag).unwrap();
    doc.append_child(host, adopted).unwrap();
    assert!(!doc.has_child_nodes(adopted));
    assert!(doc.has_child_nodes(content)); // original template preserved!
    let live_items = doc.get_elements_by_class_name(doc.root(), "item");
    assert_eq!(live_items.len(), 1);
    assert!(doc.is_connected(live_items[0]));
    assert_eq!(doc.owner_document(live_items[0]), Some(doc.id()));
    doc.validate_invariants().unwrap();
}

#[test]
fn parse_html_fragment_inserts_into_live_element_and_empties_fragment() {
    let mut doc = Document::parse_html("<!DOCTYPE html><div id=\"c\"></div>").document;
    let div = doc.get_element_by_id(doc.root(), "c").unwrap();
    let frag = doc
        .parse_html_fragment(div, "<p>One</p><span>Two &amp; Three</span>")
        .unwrap();
    assert!(doc.has_child_nodes(frag));
    doc.append_child(div, frag).unwrap();
    assert!(!doc.has_child_nodes(frag));
    assert_eq!(doc.text_content(div), "OneTwo & Three");

    let table = doc.create_element("table").unwrap();
    let tr_frag = doc
        .parse_html_fragment(table, "<tr><td>Cell</td></tr>")
        .unwrap();
    let tbody = doc.first_child(tr_frag).unwrap();
    assert_eq!(doc.element_name(tbody), Some((Namespace::Html, "tbody")));
    doc.validate_invariants().unwrap();
}
