//! Independent analytical pixel-diff test suite and WPT paint conformance harness.
//!
//! Reference images are constructed directly from CSS mathematical specifications — NEVER
//! captured from `helix-paint` itself.

use std::fs;
use std::path::PathBuf;

use helix_core::{Color, Size};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::LayoutEngine;
use helix_paint::{
    compare_buffers, decode_png, encode_png, DisplayListBuilder, FixedMetricsBitmapShaper,
    PaintLimits, PixelBuffer, SoftwareRasterizer,
};
use helix_style::{StyleResolver, Viewport};

const WPT_FIXTURES: &[&str] = &[
    "css/CSS2/visuren/emptyspan-1.html",
    "css/CSS2/visuren/percent-height-1.html",
    "css/CSS2/visuren/position-absolute-008a.xht",
    "css/CSS2/visuren/position-absolute-percentage-inherit-001.xht",
    "css/css-backgrounds/background-color-body-propagation-001.html",
    "css/css-backgrounds/background-color-body-propagation-002.html",
    "css/css-color/background-color-hsl-001.html",
    "css/css-color/background-color-rgb-001.html",
    "css/css-color/background-color-rgb-002.html",
    "css/css-color/opacity-overlapping-letters.html",
    "css/css-flexbox/flex-grow-002.html",
    "css/css-flexbox/flex-grow-003.html",
    "css/css-flexbox/justify-content-001.htm",
    "css/css-overflow/clip-001.html",
    "css/css-overflow/clip-002.html",
    "css/css-overflow/overflow-clip-001-crash.html",
];

fn render_html_css(html: &str, css: &str, w: u32, h: u32, clear: Color) -> PixelBuffer {
    let vp = Viewport {
        width: w as f32,
        height: h as f32,
    };
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .with_viewport(vp)
        .compute_document(&doc)
        .unwrap();
    let layout = LayoutEngine::new(vp)
        .layout_document(&doc, &styles)
        .unwrap();
    let dl = DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .build_from_layout(&layout)
        .unwrap()
        .display_list;
    let (fb, _) = SoftwareRasterizer::new()
        .rasterize(
            &dl,
            w,
            h,
            clear,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
        )
        .unwrap();
    fb
}

fn fill_analytical_rect(buf: &mut PixelBuffer, x0: u32, y0: u32, w: u32, h: u32, color: Color) {
    for y in y0..(y0 + h).min(buf.height()) {
        for x in x0..(x0 + w).min(buf.width()) {
            buf.set_pixel(x, y, color);
        }
    }
}

#[test]
fn analytical_solid_box_and_border_exact_pixel_match() {
    let actual = render_html_css(
        r#"<div id="b"></div>"#,
        "body{margin:0;background:#ffffff} #b{width:20px;height:16px;background:#0080ff;border:4px solid #000000;}",
        40,
        40,
        Color::WHITE,
    );
    // Independent analytical oracle: border box is [0..28, 0..24]; content is [4..24, 4..20].
    let mut expected = PixelBuffer::new(40, 40, Color::WHITE, PaintLimits::default()).unwrap();
    fill_analytical_rect(&mut expected, 0, 0, 28, 24, Color::BLACK);
    fill_analytical_rect(&mut expected, 4, 4, 20, 16, Color::rgb(0, 128, 255));

    let png = encode_png(&actual).unwrap();
    let decoded = decode_png(&png, PaintLimits::default()).unwrap();
    let diff = compare_buffers(&decoded, &expected, 0);
    assert!(diff.exact_match, "diff={diff:?}");
}

#[test]
fn analytical_flexbox_bands_exact_pixel_match() {
    let actual = render_html_css(
        r#"<div id="f"><div id="a"></div><div id="b"></div><div id="c"></div></div>"#,
        "body{margin:0;background:#fff} #f{display:flex;width:60px;height:20px} #a{flex:1;background:#ff0000} #b{flex:1;background:#00ff00} #c{flex:1;background:#0000ff}",
        60,
        20,
        Color::WHITE,
    );
    let mut expected = PixelBuffer::new(60, 20, Color::WHITE, PaintLimits::default()).unwrap();
    fill_analytical_rect(&mut expected, 0, 0, 20, 20, Color::rgb(255, 0, 0));
    fill_analytical_rect(&mut expected, 20, 0, 20, 20, Color::rgb(0, 255, 0));
    fill_analytical_rect(&mut expected, 40, 0, 20, 20, Color::rgb(0, 0, 255));

    let diff = compare_buffers(&actual, &expected, 0);
    assert!(diff.exact_match, "diff={diff:?}");
}

#[test]
fn analytical_z_index_isolation_and_overflow_clip_exact_match() {
    let actual = render_html_css(
        r#"<div id="stage"><div id="z1"><div id="z99"></div></div><div id="z2"></div><div id="c"><div id="r"></div></div></div>"#,
        "body{margin:0;background:#fff} #stage{position:relative;width:60px;height:40px} \
         #z1{position:absolute;left:0;top:0;width:20px;height:20px;z-index:1;background:#111} \
         #z99{position:absolute;left:10px;top:0;width:20px;height:20px;z-index:99;background:#ff0000} \
         #z2{position:absolute;left:15px;top:0;width:20px;height:20px;z-index:2;background:#00ff00} \
         #c{position:absolute;left:40px;top:0;width:10px;height:10px;overflow:hidden} \
         #r{position:absolute;left:0;top:0;width:30px;height:30px;background:#0000ff}",
        60,
        40,
        Color::WHITE,
    );
    let mut expected = PixelBuffer::new(60, 40, Color::WHITE, PaintLimits::default()).unwrap();
    fill_analytical_rect(&mut expected, 0, 0, 20, 20, Color::rgb(0x11, 0x11, 0x11));
    fill_analytical_rect(&mut expected, 10, 0, 20, 20, Color::rgb(255, 0, 0));
    // #z2 covers x=15..35, overriding #z99 even though #z99 has z-index:99 inside z:1.
    fill_analytical_rect(&mut expected, 15, 0, 20, 20, Color::rgb(0, 255, 0));
    // #r clipped to #c (40..50, 0..10).
    fill_analytical_rect(&mut expected, 40, 0, 10, 10, Color::rgb(0, 0, 255));

    let diff = compare_buffers(&actual, &expected, 0);
    assert!(diff.exact_match, "diff={diff:?}");
}

#[test]
fn analytical_opacity_half_exact_channel_within_one() {
    let actual = render_html_css(
        r#"<div id="box"></div>"#,
        "body{margin:0;background:#000} #box{width:20px;height:20px;background:#fff;opacity:0.5}",
        20,
        20,
        Color::BLACK,
    );
    let expected =
        PixelBuffer::new(20, 20, Color::rgb(128, 128, 128), PaintLimits::default()).unwrap();
    let diff = compare_buffers(&actual, &expected, 1);
    assert!(diff.exact_match, "diff={diff:?}");
}

#[test]
fn analytical_rounded_rect_mask_matches_center_and_corners() {
    let actual = render_html_css(
        r#"<div id="r"></div>"#,
        "body{margin:0;background:#fff} #r{width:40px;height:40px;background:#000;border-radius:18px}",
        40,
        40,
        Color::WHITE,
    );
    assert_eq!(actual.get_pixel(20, 20), Some(Color::BLACK));
    for (x, y) in [(0, 0), (39, 0), (0, 39), (39, 39)] {
        assert_eq!(actual.get_pixel(x, y), Some(Color::WHITE));
    }
    // Check edge midpoints are filled black.
    for (x, y) in [(20, 1), (20, 38), (1, 20), (38, 20)] {
        assert_eq!(actual.get_pixel(x, y), Some(Color::BLACK));
    }
}

fn fixture_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/wpt-paint")
        .join(rel)
}

fn render_wpt(rel: &str, w: u32, h: u32) -> (PixelBuffer, Vec<u8>) {
    let html = fs::read_to_string(fixture_path(rel)).unwrap();
    let vp = Viewport {
        width: w as f32,
        height: h as f32,
    };
    let doc = Document::parse_html(&html).document;
    let styles = StyleResolver::new()
        .with_viewport(vp)
        .compute_document(&doc)
        .unwrap();
    let layout = LayoutEngine::new(vp)
        .layout_document(&doc, &styles)
        .unwrap();
    let dl = DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .build_from_layout(&layout)
        .unwrap()
        .display_list;
    let (fb, _) = SoftwareRasterizer::new()
        .rasterize(
            &dl,
            w,
            h,
            Color::WHITE,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
        )
        .unwrap();
    let png = encode_png(&fb).unwrap();
    (fb, png)
}

#[test]
fn all_16_vendored_wpt_paint_fixtures_render_valid_png_without_panic() {
    for &rel in WPT_FIXTURES {
        let (_fb, png) = render_wpt(rel, 320, 240);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "bad PNG for {rel}");
        let dec = decode_png(&png, PaintLimits::default()).unwrap();
        assert_eq!((dec.width(), dec.height()), (320, 240));
    }
}

#[test]
fn wpt_body_background_propagation_001_and_002_exact_pixels() {
    // 001: transparent <html> + green <body> => entire viewport green.
    let (fb1, _) = render_wpt(
        "css/css-backgrounds/background-color-body-propagation-001.html",
        200,
        150,
    );
    assert_eq!(fb1.get_pixel(150, 120), Some(Color::rgb(0, 128, 0)));

    // 002: green <html> + red <body> + green <p> => lower viewport must remain green (not red).
    let (fb2, _) = render_wpt(
        "css/css-backgrounds/background-color-body-propagation-002.html",
        200,
        150,
    );
    assert_eq!(fb2.get_pixel(150, 120), Some(Color::rgb(0, 128, 0)));
}

#[test]
fn wpt_overflow_clip_001_clips_tall_child_pixels() {
    let (fb, _) = render_wpt("css/css-overflow/clip-001.html", 200, 200);
    // Inside #target (0..100, 0..100): #fill is blue (0,0,255).
    assert_eq!(fb.get_pixel(50, 50), Some(Color::rgb(0, 0, 255)));
    // Outside #target (y=150): clipped cleanly back to white canvas!
    assert_eq!(fb.get_pixel(50, 150), Some(Color::WHITE));
}
