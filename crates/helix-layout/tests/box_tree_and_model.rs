//! TDD tests for Milestone 5.1: `BoxTree`, `FragmentTree`, `BoxGeometry`, and box model solver.

use helix_core::{EdgeSizes, Rect};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::layout::box_model::{
    resolve_border, resolve_definite_content_height, resolve_padding, solve_block_horizontal,
};
use helix_layout::{BoxGeometry, BoxKind, BoxTree, LayoutLimits};
use helix_style::StyleResolver;

#[test]
fn box_tree_skips_display_none_and_wraps_mixed_inlines_in_anonymous_block() {
    let html = r#"<div>Hello <p>Block</p> <span class="hidden">Gone</span> tail</div>"#;
    let css = ".hidden { display: none; }";
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)
        .unwrap();

    let tree = BoxTree::build(&doc, &styles, LayoutLimits::default()).unwrap();
    let root = tree.root().unwrap();
    let body = tree.children(root).next().unwrap();
    let div = tree.children(body).next().unwrap();
    let kids: Vec<BoxKind> = tree
        .children(div)
        .map(|id| tree.get(id).unwrap().kind.clone())
        .collect();
    assert!(matches!(kids[0], BoxKind::AnonymousBlock));
    assert!(matches!(kids[1], BoxKind::BlockContainer));
    assert!(matches!(kids[2], BoxKind::AnonymousBlock));
    assert_eq!(kids.len(), 3);
}

#[test]
fn box_tree_blockifies_flex_items_and_marks_out_of_flow() {
    let html =
        r#"<section class="row"><span class="a">One</span><div class="abs">Abs</div></section>"#;
    let css = ".row { display: flex; } .a { display: inline; } .abs { position: absolute; }";
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)
        .unwrap();

    let tree = BoxTree::build(&doc, &styles, LayoutLimits::default()).unwrap();
    let root = tree.root().unwrap();
    let body = tree.children(root).next().unwrap();
    let sec = tree.children(body).next().unwrap();
    let items: Vec<_> = tree.children(sec).map(|id| tree.get(id).unwrap()).collect();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].kind, BoxKind::BlockContainer);
    assert!(!items[0].is_out_of_flow);
    assert!(items[1].is_out_of_flow);
}

#[test]
fn box_model_handles_border_box_auto_margins_and_indefinite_heights() {
    let doc = Document::parse_html(r#"<div id="a"></div><div id="b"></div>"#).document;
    let css = r"
        #a { box-sizing: border-box; width: 200px; padding: 10px 20px; border: 5px solid black; margin: 0 auto; height: 50%; }
        #b { width: auto; margin-left: 10px; margin-right: 30px; min-width: 120px; max-width: 100px; }
    ";
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)
        .unwrap();

    let a_st = styles
        .get(&doc, doc.get_element_by_id(doc.root(), "a").unwrap())
        .unwrap();
    let pad = resolve_padding(a_st, Some(400.0));
    let brd = resolve_border(a_st);
    let sol = solve_block_horizontal(a_st, 400.0, pad, brd);
    assert_eq!(sol.content_width, 150.0); // 200 - (20+20) - (5+5)
    assert_eq!(sol.margin_left, 100.0);
    assert_eq!(sol.margin_right, 100.0);
    // Percentage height inside indefinite CB resolves to None (auto).
    assert_eq!(resolve_definite_content_height(a_st, None, pad, brd), None);
    assert_eq!(
        resolve_definite_content_height(a_st, Some(300.0), pad, brd),
        Some(120.0)
    );

    let b_st = styles
        .get(&doc, doc.get_element_by_id(doc.root(), "b").unwrap())
        .unwrap();
    let b_sol = solve_block_horizontal(b_st, 100.0, EdgeSizes::ZERO, EdgeSizes::ZERO);
    assert_eq!(b_sol.content_width, 120.0); // min-width wins over max-width
}

#[test]
fn box_geometry_computes_padding_border_and_margin_rects() {
    let geo = BoxGeometry {
        content_rect: Rect::new(10.0, 20.0, 100.0, 40.0),
        padding: EdgeSizes::uniform(5.0),
        border: EdgeSizes::uniform(2.0),
        margin: EdgeSizes::uniform(8.0),
    };
    assert_eq!(geo.padding_rect(), Rect::new(5.0, 15.0, 110.0, 50.0));
    assert_eq!(geo.border_rect(), Rect::new(3.0, 13.0, 114.0, 54.0));
    assert_eq!(geo.margin_rect(), Rect::new(-5.0, 5.0, 130.0, 70.0));
}
