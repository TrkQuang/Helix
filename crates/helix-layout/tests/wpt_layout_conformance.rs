//! WPT Layout Conformance Suite (unmodified upstream fixtures from commit
//! `7ac20d36f2ea5ee9eecc9c6d3f8232bf57b4d191`).
//!
//! Two layers:
//! 1. Stability pass across all 24 vendored fixtures: HTML parse + style + layout must not panic
//!    and must emit finite geometry within resource limits.
//! 2. Direct Rust geometry assertions on static, computable fixtures whose features are
//!    implemented in Phase 5.

use std::fs;
use std::path::PathBuf;

use helix_dom::Document;
use helix_layout::{LayoutEngine, LayoutOutput};
use helix_style::{StyleResolver, Viewport};

const WPT_FIXTURES: &[&str] = &[
    // css/CSS2/box (3)
    "css/CSS2/box/ltr-basic.xht",
    "css/CSS2/box/negative-margin-inline-001.html",
    "css/CSS2/box/negative-margin-end-inline-block-no-wrap.html",
    // css/CSS2/visuren (4)
    "css/CSS2/visuren/emptyspan-1.html",
    "css/CSS2/visuren/percent-height-1.html",
    "css/CSS2/visuren/position-absolute-008a.xht",
    "css/CSS2/visuren/position-absolute-percentage-inherit-001.xht",
    // css/css-flexbox (4)
    "css/css-flexbox/flex-grow-001.xht",
    "css/css-flexbox/flex-grow-002.html",
    "css/css-flexbox/flex-wrap-002.html",
    "css/css-flexbox/justify-content-001.htm",
    // css/css-inline (3)
    "css/css-inline/atomic-inline-intrinsic-size-001.html",
    "css/css-inline/empty-span-size-001.html",
    "css/css-inline/empty-text-node-001.html",
    // css/css-sizing (4)
    "css/css-sizing/box-sizing-border-box-001.xht",
    "css/css-sizing/box-sizing-content-box-001.xht",
    "css/css-sizing/min-content-min-width-000.html",
    "css/css-sizing/min-content-negative-margin-crash.html",
    // css/css-text (3)
    "css/css-text/inheritance.html",
    "css/css-text/removing-collapsible-crash.html",
    "css/css-text/white-space/break-spaces-001.html",
    // css/css-overflow (3)
    "css/css-overflow/clip-001.html",
    "css/css-overflow/overflow-clip-001-crash.html",
    "css/css-overflow/overflow-clip-content-visual-overflow.html",
];

fn fixture_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/wpt-layout")
        .join(rel)
}

fn layout_fixture(rel: &str) -> (Document, LayoutOutput) {
    let html = fs::read_to_string(fixture_path(rel))
        .unwrap_or_else(|e| panic!("failed to read fixture {rel}: {e}"));
    let doc = Document::parse_html(&html).document;
    let styles = StyleResolver::new()
        .with_viewport(Viewport {
            width: 800.0,
            height: 600.0,
        })
        .compute_document(&doc)
        .unwrap_or_else(|e| panic!("style failed on {rel}: {e}"));
    let out = LayoutEngine::new(Viewport {
        width: 800.0,
        height: 600.0,
    })
    .layout_document(&doc, &styles)
    .unwrap_or_else(|e| panic!("layout failed on {rel}: {e}"));
    (doc, out)
}

fn find_frag<'a>(
    doc: &Document,
    out: &'a LayoutOutput,
    id: &str,
) -> Option<&'a helix_layout::Fragment> {
    let target = doc.get_element_by_id(doc.root(), id)?;
    let root = out.fragment_tree.root()?;
    let mut stack = vec![root];
    while let Some(fid) = stack.pop() {
        let f = out.fragment_tree.get(fid)?;
        if f.dom_node == Some(target) {
            return Some(f);
        }
        for c in out.fragment_tree.children(fid) {
            stack.push(c);
        }
    }
    None
}

fn assert_finite_tree(rel: &str, out: &LayoutOutput) {
    let Some(root) = out.fragment_tree.root() else {
        return;
    };
    let mut stack = vec![root];
    while let Some(fid) = stack.pop() {
        let f = out.fragment_tree.get(fid).unwrap();
        let c = f.geometry.content_rect;
        assert!(
            c.origin.x.is_finite()
                && c.origin.y.is_finite()
                && c.size.width.is_finite()
                && c.size.height.is_finite(),
            "non-finite geometry in {rel}: {c:?}"
        );
        for child in out.fragment_tree.children(fid) {
            stack.push(child);
        }
    }
}

#[test]
fn all_vendored_wpt_fixtures_parse_style_and_layout_without_panic() {
    for &rel in WPT_FIXTURES {
        let (_doc, out) = layout_fixture(rel);
        assert_finite_tree(rel, &out);
    }
}

#[test]
fn wpt_flexbox_flex_grow_002_initial_value_and_growth() {
    let (doc, out) = layout_fixture("css/css-flexbox/flex-grow-002.html");
    let c = find_frag(&doc, &out, "container").expect("#container");
    let t1 = find_frag(&doc, &out, "test1").expect("#test1");
    let t2 = find_frag(&doc, &out, "test2").expect("#test2");
    let t3 = find_frag(&doc, &out, "test3").expect("#test3");
    // 100px container with 3x20px children => 40px free space goes to #test1 (flex-grow: 1).
    // Both #test2 (explicit 0) and #test3 (initial 0) keep 20px.
    assert!(
        (c.geometry.border_box_size().width - 100.0).abs() < 0.01,
        "container={:?}",
        c.geometry.border_box_size()
    );
    assert!(
        (t1.geometry.border_box_size().width - 60.0).abs() < 0.01,
        "t1={:?}",
        t1.geometry.border_box_size()
    );
    assert!(
        (t2.geometry.border_box_size().width - 20.0).abs() < 0.01,
        "t2={:?}",
        t2.geometry.border_box_size()
    );
    assert!(
        (t2.geometry.content_rect.origin.x - 60.0).abs() < 0.01,
        "t2.origin.x={}",
        t2.geometry.content_rect.origin.x
    );
    assert!(
        (t3.geometry.border_box_size().width - 20.0).abs() < 0.01,
        "t3={:?}",
        t3.geometry.border_box_size()
    );
    assert!(
        (t3.geometry.content_rect.origin.x - 80.0).abs() < 0.01,
        "t3.origin.x={}",
        t3.geometry.content_rect.origin.x
    );
}

#[test]
fn wpt_flexbox_justify_content_001_center_alignment() {
    let (doc, out) = layout_fixture("css/css-flexbox/justify-content-001.htm");
    let fb = find_frag(&doc, &out, "flexbox").expect("#flexbox");
    assert!((fb.geometry.border_box_size().width - 300.0).abs() < 0.01);
    let fb_id = doc.get_element_by_id(doc.root(), "flexbox").unwrap();
    let root = out.fragment_tree.root().unwrap();
    let mut stack = vec![root];
    let mut container_frag = None;
    while let Some(fid) = stack.pop() {
        let f = out.fragment_tree.get(fid).unwrap();
        if f.dom_node == Some(fb_id) {
            container_frag = Some(fid);
            break;
        }
        for c in out.fragment_tree.children(fid) {
            stack.push(c);
        }
    }
    let kids: Vec<_> = out
        .fragment_tree
        .children(container_frag.unwrap())
        .map(|fid| out.fragment_tree.get(fid).unwrap())
        .collect();
    assert_eq!(kids.len(), 2);
    // Container width 300, two 76px children => total 152px, free 148px => centered at x=74 and x=150.
    assert!(
        (kids[0].geometry.content_rect.origin.x - 74.0).abs() < 0.1,
        "first child x={}",
        kids[0].geometry.content_rect.origin.x
    );
    assert!(
        (kids[1].geometry.content_rect.origin.x - 150.0).abs() < 0.1,
        "second child x={}",
        kids[1].geometry.content_rect.origin.x
    );
    assert!(
        (kids[0].geometry.content_rect.size.height - 100.0).abs() < 0.1,
        "stretched height={}",
        kids[0].geometry.content_rect.size.height
    );
}

#[test]
fn wpt_overflow_clip_001_sets_clip_rect_without_crashing() {
    let (doc, out) = layout_fixture("css/css-overflow/clip-001.html");
    let target = find_frag(&doc, &out, "target").expect("#target");
    let fill = find_frag(&doc, &out, "fill").expect("#fill");
    assert_eq!(target.geometry.content_rect.size.width, 100.0);
    assert_eq!(target.geometry.content_rect.size.height, 100.0);
    assert!(target.clip_rect.is_some());
    assert_eq!(fill.geometry.content_rect.size.height, 5000.0);
}

#[test]
fn wpt_crash_fixtures_complete_safely() {
    for rel in [
        "css/css-sizing/min-content-negative-margin-crash.html",
        "css/css-text/removing-collapsible-crash.html",
        "css/css-overflow/overflow-clip-001-crash.html",
    ] {
        let (_doc, out) = layout_fixture(rel);
        assert_finite_tree(rel, &out);
    }
}

#[test]
fn wpt_flexbox_flex_grow_001_diagnostic() {
    // Check whether HTML5 parser + style resolver parses XHTML CDATA stylesheet.
    let (doc, out) = layout_fixture("css/css-flexbox/flex-grow-001.xht");
    let c = find_frag(&doc, &out, "container").expect("#container");
    let c1 = find_frag(&doc, &out, "child_1").expect("#child_1");
    let c2 = find_frag(&doc, &out, "child_2").expect("#child_2");
    let c3 = find_frag(&doc, &out, "child_3").expect("#child_3");
    println!(
        "flex-grow-001.xht: container={:?} c1={:?} c2={:?} c3={:?}",
        c.geometry.content_rect,
        c1.geometry.content_rect,
        c2.geometry.content_rect,
        c3.geometry.content_rect
    );
    // Note: intentionally printed without asserting CDATA until we observe real parser output.
}
