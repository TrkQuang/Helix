//! TDD tests for Milestone 5.5: CSS Flexbox Level 1 (§9).

use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::{LayoutEngine, LayoutOutput};
use helix_style::{StyleResolver, Viewport};

fn flex_layout(html: &str, css: &str) -> (Document, LayoutOutput) {
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)
        .unwrap();
    let out = LayoutEngine::new(Viewport {
        width: 800.0,
        height: 600.0,
    })
    .layout_document(&doc, &styles)
    .unwrap();
    (doc, out)
}

fn frag_rect(doc: &Document, out: &LayoutOutput, id: &str) -> helix_core::Rect {
    let target = doc.get_element_by_id(doc.root(), id).unwrap();
    let root = out.fragment_tree.root().unwrap();
    let mut stack = vec![root];
    while let Some(fid) = stack.pop() {
        let f = out.fragment_tree.get(fid).unwrap();
        if f.dom_node == Some(target) {
            return f.geometry.border_rect();
        }
        for c in out.fragment_tree.children(fid) {
            stack.push(c);
        }
    }
    panic!("fragment #{id} not found");
}

#[test]
fn flex_grow_shrink_gap_and_sub_one_factor() {
    let html = r#"<div id="f"><div id="a"></div><div id="b"></div></div>"#;
    let css = r"
        body { margin: 0; }
        #f { display: flex; width: 420px; gap: 20px; }
        #a { flex: 1 0 100px; height: 20px; }
        #b { flex: 3 0 100px; height: 20px; }
    ";
    let (doc, out) = flex_layout(html, css);
    // Free = 420 - 20(gap) - 200 = 200; a gets 50 -> 150, b gets 150 -> 250.
    let ra = frag_rect(&doc, &out, "a");
    let rb = frag_rect(&doc, &out, "b");
    assert!((ra.size.width - 150.0).abs() < 0.01);
    assert!((rb.size.width - 250.0).abs() < 0.01);
    assert!((rb.origin.x - 170.0).abs() < 0.01);

    // Sub-1 flex-grow sum distributes only factor_sum * initial_free.
    let css_sub = r"
        body { margin: 0; }
        #f { display: flex; width: 300px; }
        #a { flex: 0.25 0 100px; height: 20px; }
        #b { flex: 0.25 0 100px; height: 20px; }
    ";
    let (doc2, out2) = flex_layout(html, css_sub);
    // initial_free = 100, factor_sum = 0.5 => distributes 50 => each grows by 25 to 125.
    assert!((frag_rect(&doc2, &out2, "a").size.width - 125.0).abs() < 0.01);
    assert!((frag_rect(&doc2, &out2, "b").size.width - 125.0).abs() < 0.01);
}

#[test]
fn flex_shrink_respects_min_width_auto_and_overflow_hidden() {
    let html =
        r#"<div id="f"><div id="vis">LONGLONGWORD</div><div id="hid">LONGLONGWORD</div></div>"#;
    // 12 chars * (10px * 0.6) = 72px min-content width.
    let css = r"
        body { margin: 0; }
        #f { display: flex; width: 100px; font-size: 10px; }
        #vis { flex: 1 1 80px; }
        #hid { flex: 1 1 80px; overflow: hidden; }
    ";
    let (doc, out) = flex_layout(html, css);
    let r_vis = frag_rect(&doc, &out, "vis");
    let r_hid = frag_rect(&doc, &out, "hid");
    // #vis cannot shrink below 72px (min-width: auto); #hid has overflow: hidden so min-width = 0 => shrinks to 28px.
    assert!(
        (r_vis.size.width - 72.0).abs() < 0.1,
        "vis width={}",
        r_vis.size.width
    );
    assert!(
        (r_hid.size.width - 28.0).abs() < 0.1,
        "hid width={}",
        r_hid.size.width
    );
}

#[test]
fn flex_wrap_order_justify_align_self_and_auto_margins() {
    let html = r#"<div id="f"><div id="a"></div><div id="b"></div><div id="c"></div></div>"#;
    let css = r"
        body { margin: 0; }
        #f { display: flex; flex-wrap: wrap; width: 220px; height: 120px; gap: 10px; align-content: flex-start; }
        #a { order: 2; width: 100px; height: 20px; align-self: flex-end; }
        #b { order: 1; width: 100px; height: 40px; }
        #c { order: 3; width: 100px; height: 20px; }
    ";
    let (doc, out) = flex_layout(html, css);
    let rb = frag_rect(&doc, &out, "b");
    let ra = frag_rect(&doc, &out, "a");
    let rc = frag_rect(&doc, &out, "c");
    // Line 1: #b (order 1, x=0), #a (order 2, x=110, align-self: flex-end -> y=20).
    assert!((rb.origin.x - 0.0).abs() < 0.01);
    assert!((ra.origin.x - 110.0).abs() < 0.01);
    assert!((ra.origin.y - 20.0).abs() < 0.01);
    // Line 2: #c wraps below line 1 (40 + 10 gap = 50).
    assert!((rc.origin.y - 50.0).abs() < 0.01);

    // justify-content: space-between + auto margin
    let html2 = r#"<div id="f"><div id="x"></div><div id="y"></div></div>"#;
    let css2 = r"
        body { margin: 0; }
        #f { display: flex; width: 300px; justify-content: space-between; }
        #x { width: 50px; height: 10px; }
        #y { width: 50px; height: 10px; margin-left: auto; }
    ";
    let (doc2, out2) = flex_layout(html2, css2);
    assert!((frag_rect(&doc2, &out2, "y").origin.x - 250.0).abs() < 0.01);
}

#[test]
fn nested_flex_column_and_percentage_basis() {
    let html =
        r#"<div id="outer"><div id="inner"><div id="c1"></div><div id="c2"></div></div></div>"#;
    let css = r"
        body { margin: 0; }
        #outer { display: flex; width: 400px; height: 200px; }
        #inner { display: flex; flex-direction: column; flex-basis: 50%; }
        #c1 { flex: 1; }
        #c2 { flex: 1; }
    ";
    let (doc, out) = flex_layout(html, css);
    let r_inner = frag_rect(&doc, &out, "inner");
    assert!((r_inner.size.width - 200.0).abs() < 0.01);
    assert!((frag_rect(&doc, &out, "c1").size.height - 100.0).abs() < 0.01);
    assert!((frag_rect(&doc, &out, "c2").origin.y - 100.0).abs() < 0.01);
}
