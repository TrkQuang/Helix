//! Security, resource limit (all 10 `PaintLimits`), malformed geometry, and deterministic
//! HTML+CSS-to-PNG fuzz tests for `helix-paint`.

use std::fmt::Write as _;

use helix_core::{Color, HelixError, Rect, Size};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::LayoutEngine;
use helix_paint::{
    build_stacking_tree, decode_png, encode_png, BorderRadii, ClipRegion, ClipStack,
    DisplayListBuilder, FixedMetricsBitmapShaper, PaintLimits, PixelBuffer, SoftwareRasterizer,
    Transform2D, TransformStack,
};
use helix_style::{StyleResolver, Viewport};

fn assert_limit(res: Result<(), HelixError>, expected: &str) {
    match res {
        Err(HelixError::LimitExceeded { resource, .. }) => {
            assert_eq!(resource, expected, "expected {expected}, got {resource}");
        }
        other => panic!("expected LimitExceeded('{expected}'), got {other:?}"),
    }
}

fn pipeline(
    html: &str,
    css: &str,
    w: u32,
    h: u32,
    limits: PaintLimits,
) -> Result<(PixelBuffer, Vec<u8>), HelixError> {
    let vp = Viewport {
        width: w as f32,
        height: h as f32,
    };
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .with_viewport(vp)
        .compute_document(&doc)?;
    let layout = LayoutEngine::new(vp).layout_document(&doc, &styles)?;
    let dl = DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .with_limits(limits)
        .build_from_layout(&layout)?
        .display_list;
    let (fb, _) = SoftwareRasterizer::new().rasterize(
        &dl,
        w,
        h,
        Color::WHITE,
        &FixedMetricsBitmapShaper::default(),
        limits,
    )?;
    let png = encode_png(&fb)?;
    Ok((fb, png))
}

#[test]
#[allow(clippy::too_many_lines)]
fn enforces_all_ten_paint_limits() {
    // 1. max_display_items
    let r = pipeline(
        "<div><p>A</p><p>B</p><p>C</p><p>D</p></div>",
        "p{background:#f00;border:1px solid #000}",
        100,
        100,
        PaintLimits {
            max_display_items: 2,
            ..PaintLimits::default()
        },
    )
    .map(|_| ());
    assert_limit(r, "paint_display_items");

    // 2. max_stacking_depth
    let mut nested = String::new();
    for _ in 0..8 {
        nested.push_str(r#"<div style="position:relative;z-index:1">"#);
    }
    for _ in 0..8 {
        nested.push_str("</div>");
    }
    let r = pipeline(
        &nested,
        "",
        100,
        100,
        PaintLimits {
            max_stacking_depth: 3,
            ..PaintLimits::default()
        },
    )
    .map(|_| ());
    assert_limit(r, "paint_stacking_depth");

    // 3. max_clip_depth
    let mut clips = ClipStack::new(100, 100);
    let clip_lim = PaintLimits {
        max_clip_depth: 2,
        ..PaintLimits::default()
    };
    let cr = ClipRegion {
        rect: Rect::new(0.0, 0.0, 50.0, 50.0),
        radii: BorderRadii::ZERO,
    };
    clips.push(cr, clip_lim).unwrap();
    clips.push(cr, clip_lim).unwrap();
    assert_limit(clips.push(cr, clip_lim), "paint_clip_depth");

    // 4. max_transform_depth
    let mut txs = TransformStack::new();
    let tx_lim = PaintLimits {
        max_transform_depth: 2,
        ..PaintLimits::default()
    };
    txs.push(Transform2D::translate(1.0, 1.0), tx_lim).unwrap();
    txs.push(Transform2D::scale(2.0, 2.0), tx_lim).unwrap();
    assert_limit(
        txs.push(Transform2D::translate(3.0, 3.0), tx_lim),
        "paint_transform_depth",
    );

    // 5. max_image_width
    assert_limit(
        PixelBuffer::new(
            200,
            10,
            Color::WHITE,
            PaintLimits {
                max_image_width: 100,
                ..PaintLimits::default()
            },
        )
        .map(|_| ()),
        "paint_image_width",
    );

    // 6. max_image_height
    assert_limit(
        PixelBuffer::new(
            10,
            200,
            Color::WHITE,
            PaintLimits {
                max_image_height: 100,
                ..PaintLimits::default()
            },
        )
        .map(|_| ()),
        "paint_image_height",
    );

    // 7. max_pixels
    assert_limit(
        PixelBuffer::new(
            20,
            20,
            Color::WHITE,
            PaintLimits {
                max_pixels: 100,
                ..PaintLimits::default()
            },
        )
        .map(|_| ()),
        "paint_pixels",
    );

    // 8. max_pixel_buffer_bytes
    assert_limit(
        PixelBuffer::new(
            10,
            10,
            Color::WHITE,
            PaintLimits {
                max_pixel_buffer_bytes: 100,
                ..PaintLimits::default()
            },
        )
        .map(|_| ()),
        "paint_pixel_buffer_bytes",
    );

    // 9. max_temporary_bytes (opacity offscreen layer)
    let r = pipeline(
        r#"<div style="opacity:0.5;width:50px;height:50px;background:#f00"></div>"#,
        "body{margin:0}",
        100,
        100,
        PaintLimits {
            max_temporary_bytes: 100,
            ..PaintLimits::default()
        },
    )
    .map(|_| ());
    assert_limit(r, "paint_temporary_bytes");

    // 10. max_raster_ops
    let r = pipeline(
        r#"<div style="width:100px;height:100px;background:#f00"></div>"#,
        "body{margin:0}",
        100,
        100,
        PaintLimits {
            max_raster_ops: 10,
            ..PaintLimits::default()
        },
    )
    .map(|_| ());
    assert_limit(r, "paint_raster_ops");
}

#[test]
fn handles_nan_infinity_negative_huge_coords_and_u32_overflow_safely() {
    let limits = PaintLimits::default();
    assert!(PixelBuffer::new(u32::MAX, u32::MAX, Color::WHITE, limits).is_err());

    let clip = ClipStack::new(100, 100);
    assert!(clip
        .clip_pixel_bounds(Rect::new(f32::NAN, 0.0, 10.0, 10.0))
        .is_none());
    assert!(clip
        .clip_pixel_bounds(Rect::new(f32::INFINITY, 0.0, 10.0, 10.0))
        .is_none());
    assert!(clip
        .clip_pixel_bounds(Rect::new(0.0, 0.0, -50.0, 10.0))
        .is_none());
    assert_eq!(
        clip.clip_pixel_bounds(Rect::new(-1e9, -1e9, 2e9, 2e9)),
        Some((0, 0, 100, 100))
    );

    let r_norm = BorderRadii::uniform(f32::NAN).normalized(f32::INFINITY, -10.0);
    assert!(r_norm.is_zero());

    let doc = Document::parse_html("<div></div>").document;
    let styles = StyleResolver::new().compute_document(&doc).unwrap();
    let layout = LayoutEngine::new(Viewport {
        width: 100.0,
        height: 100.0,
    })
    .layout_document(&doc, &styles)
    .unwrap();
    assert!(
        build_stacking_tree(&layout.box_tree, &layout.fragment_tree, limits)
            .unwrap()
            .is_some()
    );
}

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn pick<'a>(&mut self, items: &'a [&str]) -> &'a str {
        let idx = usize::try_from(self.next() % items.len() as u64).unwrap_or(0);
        items[idx]
    }
}

#[test]
fn deterministic_200_case_paint_fuzz_suite_emits_valid_pngs_without_panic() {
    let bgs = [
        "transparent",
        "#0f172a",
        "#38bdf8",
        "rgba(255,0,0,0.4)",
        "rgba(0,255,0,0.7)",
    ];
    let bstyles = ["none", "solid", "dashed", "dotted", "double", "groove"];
    let overflows = ["visible", "hidden", "clip"];
    let positions = ["static", "relative", "absolute"];
    let displays = ["block", "flex", "inline-block", "none"];
    let opacities = ["1", "0.5", "0.0", "0.85"];
    let radii = ["0", "4px", "50%", "12px 24px / 6px 12px"];
    let visibilities = ["visible", "hidden"];
    let z_vals = ["auto", "-1", "0", "2", "10"];

    let mut rng = XorShift64(0x9E37_79B9_7F4A_7C15u64);
    let limits = PaintLimits {
        max_display_items: 2_000,
        max_stacking_depth: 32,
        max_clip_depth: 32,
        max_transform_depth: 16,
        max_image_width: 128,
        max_image_height: 128,
        max_pixels: 128 * 128,
        max_pixel_buffer_bytes: 128 * 128 * 4,
        max_temporary_bytes: 4 * 1024 * 1024,
        max_raster_ops: 2_000_000,
    };

    for case in 0..200 {
        let mut html = String::new();
        let mut css = String::from("body{margin:0;background:#fff}");
        let mut open = 0_usize;
        let elems = 3 + usize::try_from(rng.next() % 10).unwrap_or(0);
        for i in 0..elems {
            let _ = write!(html, "<div id=\"n{i}\">");
            open += 1;
            if rng.next().is_multiple_of(3) {
                html.push_str("Hi");
            }
            let _ = write!(
                css,
                "#n{i}{{display:{};position:{};overflow:{};background:{};border:{}px {} {};border-radius:{};opacity:{};visibility:{};z-index:{};width:{}px;height:{}px;left:{}px;top:{}px;padding:{}px}}",
                rng.pick(&displays),
                rng.pick(&positions),
                rng.pick(&overflows),
                rng.pick(&bgs),
                rng.next() % 6,
                rng.pick(&bstyles),
                rng.pick(&bgs),
                rng.pick(&radii),
                rng.pick(&opacities),
                rng.pick(&visibilities),
                rng.pick(&z_vals),
                10 + (rng.next() % 120),
                10 + (rng.next() % 90),
                (i32::try_from(rng.next() % 80).unwrap_or(0)) - 20,
                (i32::try_from(rng.next() % 80).unwrap_or(0)) - 20,
                rng.next() % 8,
            );
            if rng.next().is_multiple_of(2) && open > 0 {
                html.push_str("</div>");
                open -= 1;
            }
        }
        while open > 0 {
            html.push_str("</div>");
            open -= 1;
        }

        match pipeline(&html, &css, 96, 64, limits) {
            Ok((_fb, png)) => {
                assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "case {case}");
                let decoded = decode_png(&png, limits).expect("valid decoded fuzz PNG");
                assert_eq!((decoded.width(), decoded.height()), (96, 64));
            }
            Err(HelixError::LimitExceeded { .. }) => {
                // Expected safe limit rejection on extreme randomized cases.
            }
            Err(other) => panic!("fuzz case {case} unexpected error: {other:?}"),
        }
    }
}
