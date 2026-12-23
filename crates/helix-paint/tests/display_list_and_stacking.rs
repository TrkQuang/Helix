//! TDD tests for Milestones 6.1 (`DisplayList`) and 6.2 (Stacking Contexts & Paint Order).

use helix_core::{Color, Size};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::LayoutEngine;
use helix_paint::{DisplayListBuilder, PaintCommand};
use helix_style::{StyleResolver, Viewport};

fn build_dl(html: &str, css: &str) -> helix_paint::DisplayListOutput {
    let doc = Document::parse_html(html).document;
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
    };
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .with_viewport(vp)
        .compute_document(&doc)
        .unwrap();
    let layout = LayoutEngine::new(vp)
        .layout_document(&doc, &styles)
        .unwrap();
    DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .build_from_layout(&layout)
        .unwrap()
}

fn fill_colors(out: &helix_paint::DisplayListOutput) -> Vec<Color> {
    out.display_list
        .items()
        .iter()
        .filter_map(|it| match it.command {
            PaintCommand::FillRect { color, .. } | PaintCommand::FillRoundedRect { color, .. } => {
                Some(color)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn appendix_e_paint_order_and_stacking_context_isolation() {
    let html = r#"
        <div id="neg"></div>
        <div id="blk"></div>
        <div id="pos_auto"></div>
        <div id="z1"><div id="z999"></div></div>
        <div id="z2"></div>
    "#;
    let css = r"
        body { margin: 0; }
        #neg { position: relative; z-index: -1; width: 50px; height: 50px; background: rgb(1,0,0); }
        #blk { width: 50px; height: 50px; background: rgb(2,0,0); }
        #pos_auto { position: relative; width: 50px; height: 50px; background: rgb(3,0,0); }
        #z1 { position: relative; z-index: 1; width: 50px; height: 50px; background: rgb(4,0,0); }
        #z999 { position: relative; z-index: 999; width: 20px; height: 20px; background: rgb(5,0,0); }
        #z2 { position: relative; z-index: 2; width: 50px; height: 50px; background: rgb(6,0,0); }
    ";
    let out = build_dl(html, css);
    let colors = fill_colors(&out);
    // Expected Appendix E order:
    // z:-1 (1) -> block (2) -> positioned auto (3) -> z:1 (4) -> child z:999 inside z:1 (5) -> z:2 (6)
    assert_eq!(
        colors,
        vec![
            Color::rgb(1, 0, 0),
            Color::rgb(2, 0, 0),
            Color::rgb(3, 0, 0),
            Color::rgb(4, 0, 0),
            Color::rgb(5, 0, 0),
            Color::rgb(6, 0, 0),
        ]
    );
    assert!(out.display_list.stacking_context_count() >= 5);
}

#[test]
fn opacity_emits_layer_and_visibility_hidden_allows_visible_descendant() {
    let html = r#"
        <div id="fade"><div id="inner"></div></div>
        <div id="hid"><div id="vis"></div></div>
    "#;
    let css = r"
        body { margin: 0; }
        #fade { opacity: 0.5; width: 40px; height: 40px; background: rgb(10,20,30); }
        #inner { width: 20px; height: 20px; background: rgb(40,50,60); }
        #hid { visibility: hidden; width: 40px; height: 40px; background: rgb(200,0,0); }
        #vis { visibility: visible; width: 20px; height: 20px; background: rgb(0,200,0); }
    ";
    let out = build_dl(html, css);
    let has_begin = out
        .display_list
        .items()
        .iter()
        .any(|it| matches!(it.command, PaintCommand::BeginLayer { opacity, .. } if (opacity - 0.5).abs() < 1e-4));
    let has_end = out
        .display_list
        .items()
        .iter()
        .any(|it| matches!(it.command, PaintCommand::EndLayer));
    assert!(has_begin && has_end);
    assert_eq!(out.stats.layers_pushed, 1);

    let colors = fill_colors(&out);
    assert!(!colors.contains(&Color::rgb(200, 0, 0)));
    assert!(colors.contains(&Color::rgb(0, 200, 0)));
}

#[test]
fn overflow_clip_emits_clip_and_culls_disjoint_child() {
    let html = r#"
        <div id="clip">
          <div id="inside"></div>
          <div id="outside"></div>
        </div>
    "#;
    let css = r"
        body { margin: 0; }
        #clip { overflow: hidden; width: 100px; height: 100px; position: relative; }
        #inside { width: 50px; height: 50px; background: rgb(0,128,0); }
        #outside { position: absolute; left: 200px; top: 200px; width: 50px; height: 50px; background: rgb(255,0,0); }
    ";
    let out = build_dl(html, css);
    assert!(out.stats.clips_pushed >= 1);
    assert!(out.stats.clips_culled >= 1);
    let colors = fill_colors(&out);
    assert!(colors.contains(&Color::rgb(0, 128, 0)));
    assert!(!colors.contains(&Color::rgb(255, 0, 0)));
}

#[test]
fn border_radius_emits_rounded_rect_and_canvas_bg_propagates() {
    let html = r#"<div id="card"></div>"#;
    let css = r"
        body { margin: 0; background: rgb(240,245,250); }
        #card { width: 120px; height: 60px; background: rgb(56,189,248); border-radius: 12px; }
    ";
    let out = build_dl(html, css);
    assert!(out.display_list.items().iter().any(|it| matches!(
        it.command,
        PaintCommand::SolidColor { color } if color == Color::rgb(240, 245, 250)
    )));
    assert!(out.display_list.items().iter().any(|it| matches!(
        it.command,
        PaintCommand::FillRoundedRect { color, .. } if color == Color::rgb(56, 189, 248)
    )));
}
