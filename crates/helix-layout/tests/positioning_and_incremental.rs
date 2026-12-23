//! TDD tests for Milestones 5.6 (Positioning & Overflow) and 5.7 (Incremental Layout).

use helix_core::Rect;
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::{FixedMetricsTextMeasurer, LayoutEngine, LayoutInvalidator};
use helix_style::{StyleResolver, Viewport};

fn run(html: &str, css: &str) -> (Document, helix_layout::LayoutOutput) {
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

fn find_frag<'a>(
    doc: &Document,
    out: &'a helix_layout::LayoutOutput,
    id: &str,
) -> &'a helix_layout::Fragment {
    let target = doc.get_element_by_id(doc.root(), id).unwrap();
    let root = out.fragment_tree.root().unwrap();
    let mut stack = vec![root];
    while let Some(fid) = stack.pop() {
        let f = out.fragment_tree.get(fid).unwrap();
        if f.dom_node == Some(target) {
            return f;
        }
        for c in out.fragment_tree.children(fid) {
            stack.push(c);
        }
    }
    panic!("fragment #{id} not found");
}

#[test]
fn positioning_relative_absolute_fixed_and_z_index() {
    let html = r#"
        <div id="anchor">
          <div id="rel"></div>
          <div id="sib"></div>
          <div id="abs"></div>
        </div>
        <div id="fix"></div>
    "#;
    let css = r"
        body { margin: 0; }
        #anchor { position: relative; width: 300px; height: 200px; padding: 10px; }
        #rel { position: relative; top: 15px; left: 20px; height: 30px; }
        #sib { height: 20px; }
        #abs { position: absolute; left: 20px; right: 20px; top: 10px; height: 40px; z-index: 9; }
        #fix { position: fixed; right: 10px; bottom: 10px; width: 100px; height: 50px; }
    ";
    let (doc, out) = run(html, css);
    let rel = find_frag(&doc, &out, "rel");
    let sib = find_frag(&doc, &out, "sib");
    assert_eq!(rel.geometry.content_rect.origin.x, 20.0);
    assert_eq!(rel.geometry.content_rect.origin.y, 15.0);
    // Sibling unaffected by relative offset of #rel.
    assert_eq!(sib.geometry.content_rect.origin.y, 30.0);

    // #abs stretches inside #anchor's padding box (width = 300 + 20 = 320, left+right = 40 -> 280).
    let abs = find_frag(&doc, &out, "abs");
    assert_eq!(abs.geometry.content_rect.size.width, 280.0);
    assert_eq!(abs.z_index, Some(9));

    // #fix uses viewport ICB (800x600).
    let fix = find_frag(&doc, &out, "fix");
    assert_eq!(fix.geometry.content_rect.origin.x, 690.0);
    assert_eq!(fix.geometry.content_rect.origin.y, 540.0);
}

#[test]
fn overflow_sets_clip_rect_and_scrollable_overflow_bounds() {
    let html = r#"<div id="box"><div id="tall"></div></div>"#;
    let css = r"
        body { margin: 0; }
        #box { width: 100px; height: 50px; overflow: hidden; }
        #tall { width: 200px; height: 150px; }
    ";
    let (doc, out) = run(html, css);
    let box_f = find_frag(&doc, &out, "box");
    assert_eq!(box_f.clip_rect, Some(Rect::new(0.0, 0.0, 100.0, 50.0)));
    assert_eq!(box_f.scrollable_overflow, Rect::new(0.0, 0.0, 200.0, 150.0));
}

#[test]
fn incremental_relayout_reuses_clean_tree_and_tracks_dirty_propagation() {
    let html = r#"<div id="a"><p>Hello</p></div><div id="b"><p>World</p></div>"#;
    let (_doc, mut out) = run(html, "body { margin: 0; }");
    let engine = LayoutEngine::new(Viewport {
        width: 800.0,
        height: 600.0,
    });
    let mut inv = LayoutInvalidator::new();
    let measurer = FixedMetricsTextMeasurer::default();

    // Clean relayout reuses entire previous fragment tree with zero recalculated boxes!
    engine
        .relayout_incremental(&mut out, &mut inv, &measurer)
        .unwrap();
    assert_eq!(out.stats.nodes_recalculated, 0);
    assert!(out.stats.nodes_reused >= out.fragment_tree.node_count());

    // Mark one child dirty -> propagates SUBTREE to root while clean sibling stays clean.
    let root = out.box_tree.root().unwrap();
    let body = out.box_tree.children(root).next().unwrap();
    let mut kids = out.box_tree.children(body);
    let div_a = kids.next().unwrap();
    let div_b = kids.next().unwrap();
    inv.mark_dirty(&out.box_tree, div_a, &mut out.intrinsic_cache);
    assert!(!inv.is_clean(root));
    assert!(!inv.is_clean(div_a));
    assert!(inv.is_clean(div_b));
}
