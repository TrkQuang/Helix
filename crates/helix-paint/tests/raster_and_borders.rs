//! TDD tests for Milestones 6.3 (Clipping & Transforms), 6.4 (Backgrounds & Borders),
//! and 6.5 (CPU Software Rasterizer & PNG Codec).

use helix_core::{Color, Rect, Size};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::LayoutEngine;
use helix_paint::{
    compare_buffers, decode_png, encode_png, src_over, BorderRadii, ClipRegion, DisplayListBuilder,
    FixedMetricsBitmapShaper, PaintLimits, SoftwareRasterizer, Transform2D,
};
use helix_style::{StyleResolver, Viewport};

fn render_fixed(html: &str, css: &str, w: u32, h: u32) -> helix_paint::PixelBuffer {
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
    let (buf, _) = SoftwareRasterizer::new()
        .rasterize(
            &dl,
            w,
            h,
            Color::WHITE,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
        )
        .unwrap();
    buf
}

#[test]
fn rect_boundaries_have_no_off_by_one_errors() {
    let buf = render_fixed(
        r#"<div id="b"></div>"#,
        "body{margin:0} #b{width:10px;height:10px;background:rgb(255,0,0);}",
        20,
        20,
    );
    assert_eq!(buf.get_pixel(0, 0), Some(Color::rgb(255, 0, 0)));
    assert_eq!(buf.get_pixel(9, 9), Some(Color::rgb(255, 0, 0)));
    assert_eq!(buf.get_pixel(10, 9), Some(Color::WHITE));
    assert_eq!(buf.get_pixel(9, 10), Some(Color::WHITE));
    assert_eq!(buf.get_pixel(10, 10), Some(Color::WHITE));
}

#[test]
fn porter_duff_alpha_blending_and_opacity_layer() {
    let blended = src_over(Color::BLACK, Color::rgba(255, 0, 0, 128));
    assert!((i16::from(blended.r) - 128).abs() <= 1);
    assert_eq!(blended.g, 0);
    assert_eq!(blended.b, 0);
    assert_eq!(blended.a, 255);

    // Group opacity: two overlapping opaque boxes inside an opacity: 0.5 parent must composite
    // as a single 0.5 layer over black — NOT darken twice!
    let buf = render_fixed(
        r#"<div id="g"><div id="a"></div><div id="b"></div></div>"#,
        "body{margin:0;background:#000} #g{opacity:0.5;position:relative;width:20px;height:20px} #a{width:20px;height:20px;background:#fff} #b{position:absolute;top:0;left:0;width:20px;height:20px;background:#f00}",
        20,
        20,
    );
    let px = buf.get_pixel(10, 10).unwrap();
    // Top child (#b red) overwrites #a white inside offscreen layer, then layer blends at 0.5 over black => (128, 0, 0).
    assert!((i16::from(px.r) - 128).abs() <= 1, "px={px:?}");
    assert!(px.g <= 1 && px.b <= 1, "px={px:?}");
}

#[test]
fn nested_clips_and_transforms_compose_accurately() {
    let mut clips = helix_paint::ClipStack::new(100, 100);
    let limits = PaintLimits::default();
    clips
        .push(
            ClipRegion {
                rect: Rect::new(10.0, 10.0, 50.0, 50.0),
                radii: BorderRadii::ZERO,
            },
            limits,
        )
        .unwrap();
    clips
        .push(
            ClipRegion {
                rect: Rect::new(30.0, 20.0, 40.0, 50.0),
                radii: BorderRadii::ZERO,
            },
            limits,
        )
        .unwrap();
    assert_eq!(clips.current_rect(), Rect::new(30.0, 20.0, 30.0, 40.0));

    let tx = Transform2D::translate(10.0, 5.0).then(Transform2D::scale(2.0, 3.0));
    let r = tx.apply_rect(Rect::new(4.0, 2.0, 5.0, 6.0));
    assert_eq!(r, Rect::new(18.0, 11.0, 10.0, 18.0));

    // Overflow clip prevents red child from leaking outside clip rect.
    let buf = render_fixed(
        r#"<div id="c"><div id="r"></div></div>"#,
        "body{margin:0} #c{width:20px;height:20px;overflow:hidden;position:relative} #r{position:absolute;left:0;top:0;width:50px;height:50px;background:#f00}",
        60,
        60,
    );
    assert_eq!(buf.get_pixel(10, 10), Some(Color::rgb(255, 0, 0)));
    assert_eq!(buf.get_pixel(25, 10), Some(Color::WHITE));
    assert_eq!(buf.get_pixel(10, 25), Some(Color::WHITE));
}

#[test]
fn rounded_rect_corners_and_four_color_mitered_borders() {
    let buf = render_fixed(
        r#"<div id="r"></div>"#,
        "body{margin:0} #r{width:40px;height:40px;background:rgb(0,0,255);border-radius:16px;}",
        40,
        40,
    );
    // Exact center is blue; extreme corner pixel (0,0) stays white due to border-radius: 16px.
    assert_eq!(buf.get_pixel(20, 20), Some(Color::rgb(0, 0, 255)));
    assert_eq!(buf.get_pixel(0, 0), Some(Color::WHITE));
    assert_eq!(buf.get_pixel(39, 0), Some(Color::WHITE));
    assert_eq!(buf.get_pixel(0, 39), Some(Color::WHITE));
    assert_eq!(buf.get_pixel(39, 39), Some(Color::WHITE));

    // CSS §5.5 radius normalization shrinks oversized radii proportionally.
    let norm = BorderRadii::uniform(100.0).normalized(40.0, 20.0);
    assert!((norm.top_left[0] - 10.0).abs() < 0.01);

    // 4-color mitered solid border.
    let border_buf = render_fixed(
        r#"<div id="b"></div>"#,
        "body{margin:0} #b{width:20px;height:20px;background:#fff;border-top:10px solid #f00;border-right:10px solid #0f0;border-bottom:10px solid #00f;border-left:10px solid #ff0;}",
        40,
        40,
    );
    assert_eq!(border_buf.get_pixel(20, 2), Some(Color::rgb(255, 0, 0))); // top
    assert_eq!(border_buf.get_pixel(37, 20), Some(Color::rgb(0, 255, 0))); // right
    assert_eq!(border_buf.get_pixel(20, 37), Some(Color::rgb(0, 0, 255))); // bottom
    assert_eq!(border_buf.get_pixel(2, 20), Some(Color::rgb(255, 255, 0))); // left
    assert_eq!(border_buf.get_pixel(20, 20), Some(Color::WHITE)); // content center
}

#[test]
fn png_encode_decode_round_trip_is_lossless() {
    let buf = render_fixed(
        r#"<div id="a"></div>"#,
        "body{margin:0;background:#112233} #a{width:16px;height:16px;background:rgba(56,189,248,0.8);border-radius:4px}",
        32,
        32,
    );
    let png_bytes = encode_png(&buf).unwrap();
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    let decoded = decode_png(&png_bytes, PaintLimits::default()).unwrap();
    let diff = compare_buffers(&decoded, &buf, 0);
    assert!(diff.exact_match, "diff={diff:?}");
}

#[test]
fn begin_layer_preserves_parent_scroll_and_scale_transform() {
    use helix_core::{Rect, Size};
    use helix_paint::{DisplayItem, DisplayList, PaintCommand, Transform2D};

    let items = vec![
        DisplayItem {
            command: PaintCommand::PushTransform(Transform2D {
                scale_x: 2.0,
                scale_y: 2.0,
                translate_x: 10.0,
                translate_y: 20.0,
            }),
            bounds: Rect::ZERO,
        },
        DisplayItem {
            command: PaintCommand::BeginLayer {
                bounds: Rect::new(5.0, 5.0, 20.0, 10.0),
                opacity: 0.5,
            },
            bounds: Rect::new(5.0, 5.0, 20.0, 10.0),
        },
        DisplayItem {
            command: PaintCommand::FillRect {
                rect: Rect::new(7.0, 6.0, 10.0, 5.0),
                color: Color::rgb(255, 0, 0),
            },
            bounds: Rect::new(7.0, 6.0, 10.0, 5.0),
        },
        DisplayItem {
            command: PaintCommand::EndLayer,
            bounds: Rect::ZERO,
        },
        DisplayItem {
            command: PaintCommand::PopTransform,
            bounds: Rect::ZERO,
        },
    ];
    let dl = DisplayList::from_items(items, Size::new(100.0, 100.0), 1);
    let (buf, _) = SoftwareRasterizer::new()
        .rasterize(
            &dl,
            100,
            100,
            Color::WHITE,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
        )
        .unwrap();
    // Canvas rect should be at (10+2*7=24, 20+2*6=32, 20, 10) -> [24..44, 32..42]
    let inside = buf.get_pixel(30, 36).unwrap();
    assert!(
        inside.r > 240 && inside.g < 140 && inside.b < 140,
        "inside={inside:?}"
    );
    // Outside layer (including untransformed coords (7,6)) must remain white
    assert_eq!(buf.get_pixel(10, 10), Some(Color::WHITE));
    assert_eq!(buf.get_pixel(22, 36), Some(Color::WHITE));
    assert_eq!(buf.get_pixel(46, 36), Some(Color::WHITE));
}
