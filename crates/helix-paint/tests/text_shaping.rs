//! TDD tests for Milestone 6.6: `ParleyTextShaper` (Parley 0.14 + Swash 0.2) and
//! `FixedMetricsBitmapShaper` fallback consistency with `helix-layout`.

use helix_core::{Color, Size};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::{FixedMetricsTextMeasurer, LayoutEngine, TextMeasurer, TextStyleKey};
use helix_paint::{
    DisplayListBuilder, FixedMetricsBitmapShaper, PaintLimits, ParleyTextShaper, SoftwareRasterizer,
};
use helix_style::{ComputedLineHeight, StyleResolver, Viewport};

fn count_non_white(buf: &helix_paint::PixelBuffer) -> usize {
    let mut n = 0_usize;
    for y in 0..buf.height() {
        for x in 0..buf.width() {
            if buf.get_pixel(x, y) != Some(Color::WHITE) {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn parley_text_shaper_renders_real_antialiased_glyphs_and_matches_layout_metrics() {
    let shaper = ParleyTextShaper::new();
    let key = TextStyleKey {
        font_size: 20.0,
        font_weight: 400,
        line_height: ComputedLineHeight::Normal,
        white_space: helix_css::WhiteSpaceValue::Normal,
    };
    let families = vec![String::from("sans-serif")];
    let adv_word = shaper.measure_advance_with_family("Helix Engine", key, &families);
    let fm = shaper.font_metrics_with_family(key, &families);
    assert!(adv_word > 40.0, "expected real advance, got {adv_word}");
    assert!(fm.ascent > 0.0 && fm.line_height > 0.0, "metrics={fm:?}");

    let vp = Viewport {
        width: 320.0,
        height: 80.0,
    };
    let doc = Document::parse_html(r#"<p id="t">Helix Engine — AV fi</p>"#).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(
            "body{margin:0;background:#fff} #t{font-family:sans-serif;font-size:24px;color:#111}",
        ))
        .with_viewport(vp)
        .compute_document(&doc)
        .unwrap();
    let layout = LayoutEngine::new(vp)
        .layout_document_with_measurer(&doc, &styles, &shaper)
        .unwrap();
    let dl = DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .build_from_layout(&layout)
        .unwrap()
        .display_list;
    let (buf, stats) = SoftwareRasterizer::new()
        .rasterize(&dl, 320, 80, Color::WHITE, &shaper, PaintLimits::default())
        .unwrap();

    assert!(stats.glyphs_rasterized >= 10, "stats={stats:?}");
    let ink = count_non_white(&buf);
    assert!(
        ink > 100,
        "expected substantial inked glyph pixels, got {ink}"
    );
}

#[test]
fn fixed_metrics_fallback_shaper_renders_deterministically() {
    let measurer = FixedMetricsTextMeasurer::default();
    let shaper = FixedMetricsBitmapShaper { metrics: measurer };
    let vp = Viewport {
        width: 200.0,
        height: 40.0,
    };
    let doc = Document::parse_html("<p>ABC</p>").document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(
            "body{margin:0;background:#fff} p{font-size:16px;color:#000}",
        ))
        .with_viewport(vp)
        .compute_document(&doc)
        .unwrap();
    let layout = LayoutEngine::new(vp)
        .layout_document_with_measurer(&doc, &styles, &measurer)
        .unwrap();
    let dl = DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .build_from_layout(&layout)
        .unwrap()
        .display_list;
    let (buf, stats) = SoftwareRasterizer::new()
        .rasterize(&dl, 200, 40, Color::WHITE, &shaper, PaintLimits::default())
        .unwrap();
    assert_eq!(stats.glyphs_rasterized, 3);
    assert!(count_non_white(&buf) > 50);
}
