//! TDD tests for Milestones 5.2 (BFC/margin collapsing), 5.3 (IFC/text), and 5.4 (intrinsic sizing).

use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::{
    FixedMetricsTextMeasurer, FragmentKind, IntrinsicCache, LayoutEngine, LayoutLimits, LayoutStats,
};
use helix_style::{StyleResolver, Viewport};

fn run_layout(
    html: &str,
    css: &str,
    vw: f32,
    vh: f32,
) -> (helix_dom::Document, helix_layout::LayoutOutput) {
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)
        .unwrap();
    let out = LayoutEngine::new(Viewport {
        width: vw,
        height: vh,
    })
    .layout_document(&doc, &styles)
    .unwrap();
    (doc, out)
}

fn find_frag_by_id(
    doc: &Document,
    out: &helix_layout::LayoutOutput,
    elem_id: &str,
) -> helix_layout::FragmentId {
    let target = doc.get_element_by_id(doc.root(), elem_id).unwrap();
    let root = out.fragment_tree.root().unwrap();
    let mut stack = vec![root];
    while let Some(fid) = stack.pop() {
        let f = out.fragment_tree.get(fid).unwrap();
        if f.dom_node == Some(target) {
            return fid;
        }
        for c in out.fragment_tree.children(fid) {
            stack.push(c);
        }
    }
    panic!("fragment for #{elem_id} not found");
}

#[test]
fn bfc_collapses_sibling_parent_child_and_empty_margins() {
    let html = r#"
        <div id="parent">
          <div id="a"></div>
          <div id="empty"></div>
          <div id="b"></div>
        </div>
        <div id="bfc">
          <div id="inner"></div>
        </div>
    "#;
    let css = r"
        body { margin: 0; }
        #parent { margin: 0; }
        #a { height: 20px; margin-top: 10px; margin-bottom: 30px; }
        #empty { height: 0; margin-top: 40px; margin-bottom: 15px; }
        #b { height: 20px; margin-top: 25px; margin-bottom: 0; }
        #bfc { overflow: hidden; margin-top: 0; }
        #inner { height: 20px; margin-top: 15px; }
    ";
    let (doc, out) = run_layout(html, css, 800.0, 600.0);
    let fa = out
        .fragment_tree
        .get(find_frag_by_id(&doc, &out, "a"))
        .unwrap();
    let fb = out
        .fragment_tree
        .get(find_frag_by_id(&doc, &out, "b"))
        .unwrap();
    // Collapsed gap across #a.bottom(30), #empty(40/15), #b.top(25) = max(30,40,15,25) = 40px.
    assert_eq!(
        fb.geometry.content_rect.origin.y - fa.geometry.border_rect().bottom(),
        40.0
    );

    // #bfc establishes a new BFC so #inner's top margin stays INSIDE #bfc.
    let inner = out
        .fragment_tree
        .get(find_frag_by_id(&doc, &out, "inner"))
        .unwrap();
    assert_eq!(inner.geometry.content_rect.origin.y, 15.0);
}

#[test]
fn ifc_wraps_text_and_splits_inline_span_across_multiple_fragments() {
    let html = r#"<div id="wrap"><span id="hi">alpha beta gamma delta</span></div>"#;
    // Font size 10px, advance ratio 0.6 => char = 6px, space = 3px.
    // "alpha beta" = 30 + 3 + 24 = 57px; "alpha beta gamma" = 90px > 70px => wraps!
    let css = r"body { margin: 0; } #wrap { width: 70px; font-size: 10px; }";
    let (doc, out) = run_layout(html, css, 800.0, 600.0);
    assert!(
        out.stats.line_boxes >= 2,
        "expected wrapping into >=2 lines, got {}",
        out.stats.line_boxes
    );

    // Find #hi's BoxId and confirm it produced multiple Text fragments across lines.
    let span_dom = doc.get_element_by_id(doc.root(), "hi").unwrap();
    let root_box = out.box_tree.root().unwrap();
    let mut stack = vec![root_box];
    let mut span_box_id = None;
    while let Some(bid) = stack.pop() {
        let b = out.box_tree.get(bid).unwrap();
        if b.dom_node == Some(span_dom) {
            span_box_id = Some(bid);
            break;
        }
        for c in out.box_tree.children(bid) {
            stack.push(c);
        }
    }
    let frags = out.fragment_tree.fragments_for_box(span_box_id.unwrap());
    assert!(
        frags.len() >= 2,
        "expected split inline fragments >= 2, got {}",
        frags.len()
    );
}

#[test]
fn ifc_applies_text_align_center_and_intrinsic_sizing_cache() {
    let html = r#"<div id="c">Hi</div>"#;
    let css = "body { margin: 0; } #c { width: 100px; font-size: 10px; text-align: center; }";
    let (_doc, out) = run_layout(html, css, 800.0, 600.0);
    let root = out.fragment_tree.root().unwrap();
    let mut text_x = None;
    let mut stack = vec![root];
    while let Some(fid) = stack.pop() {
        let f = out.fragment_tree.get(fid).unwrap();
        if matches!(f.kind, FragmentKind::Text { .. }) {
            text_x = Some(f.geometry.content_rect.origin.x);
            break;
        }
        for c in out.fragment_tree.children(fid) {
            stack.push(c);
        }
    }
    // "Hi" = 2 * 6px = 12px inside 100px => center x = 44px.
    assert!((text_x.unwrap() - 44.0).abs() < 0.01);

    // Intrinsic cache hits on repeated queries.
    let mut cache = IntrinsicCache::new();
    let mut stats = LayoutStats::default();
    let measurer = FixedMetricsTextMeasurer::default();
    let rbox = out.box_tree.root().unwrap();
    let first = cache
        .compute_for_box(
            &out.box_tree,
            rbox,
            &measurer,
            LayoutLimits::default(),
            &mut stats,
        )
        .unwrap();
    let second = cache
        .compute_for_box(
            &out.box_tree,
            rbox,
            &measurer,
            LayoutLimits::default(),
            &mut stats,
        )
        .unwrap();
    assert_eq!(first, second);
    assert!(stats.intrinsic_cache_hits >= 1);
}
