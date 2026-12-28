//! Integration tests for Phase 16.2 Workstreams B & D:
//! - Mouse wheel delta conversion (`LineDelta` -> `DeltaPixel`, `SPI_GETWHEELSCROLLLINES`,
//!   `WHEEL_PAGESCROLL`, touchpad `PixelDelta`, DPI scaling).
//! - Overlay scrollbar metrics parsing, visibility, drag/track-click math, hover expansion,
//!   DPI hit-testing, and `tiny_skia` overlay rendering.
//! - Typography clarity: sRGB gamma-aware blending, integer baseline snapping, combining
//!   diacritical marks (`U+0300..=U+036F`), and Vietnamese NFC/NFD rasterization at
//!   100%, 125%, 150%, and 200% DPI in Light and Dark themes.

use helix_core::Color;
use helix_servo_shell::chrome::scrollbar::{
    compute_wheel_delta_from_lines, compute_wheel_delta_px, scroll_target_js, ScrollbarAxis,
    ScrollbarHit, ScrollbarMetrics, ScrollbarState, DEFAULT_WHEEL_SCROLL_LINES, HOVER_THUMB_CSS,
    MIN_THUMB_CSS, PAGE_SCROLL_FACTOR, RESTING_THUMB_CSS, SCROLLBAR_QUERY_JS,
    WHEEL_CSS_PX_PER_LINE, WHEEL_PAGESCROLL,
};
use helix_servo_shell::chrome::{
    blend_srgb_gamma, is_combining_mark, linear_to_srgb, render_text_sample_rgba, snap_baseline_px,
    srgb_to_linear,
};

fn approx(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

#[test]
fn wheel_delta_default_3_lines_across_dpi_scales() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let (dx, dy) =
            compute_wheel_delta_px(0.0, -1.0, None, None, scale, DEFAULT_WHEEL_SCROLL_LINES, 720.0);
        let expected = -3.0 * WHEEL_CSS_PX_PER_LINE * scale;
        assert!(approx(dx, 0.0, 1e-6));
        assert!(
            approx(dy, expected, 1e-6),
            "scale={scale}: got {dy}, expected {expected}"
        );

        let (ux, uy) =
            compute_wheel_delta_px(0.0, 1.0, None, None, scale, DEFAULT_WHEEL_SCROLL_LINES, 720.0);
        assert!(approx(ux, 0.0, 1e-6));
        assert!(approx(uy, -expected, 1e-6));

        let (hx, hy) =
            compute_wheel_delta_from_lines(-1.0, 0.0, scale, DEFAULT_WHEEL_SCROLL_LINES, 720.0);
        assert!(approx(hx, expected, 1e-6));
        assert!(approx(hy, 0.0, 1e-6));
    }
}

#[test]
fn wheel_delta_custom_lines_zero_and_pagescroll() {
    let (dx, dy) = compute_wheel_delta_px(0.0, -2.0, None, None, 1.5, 5, 800.0);
    assert!(approx(dx, 0.0, 1e-6));
    assert!(approx(dy, -2.0 * 5.0 * WHEEL_CSS_PX_PER_LINE * 1.5, 1e-6));

    let (zx, zy) = compute_wheel_delta_px(1.0, -1.0, None, None, 2.0, 0, 800.0);
    assert!(approx(zx, 0.0, 1e-6));
    assert!(approx(zy, 0.0, 1e-6));

    let (_, py) = compute_wheel_delta_px(0.0, -1.0, None, None, 1.25, WHEEL_PAGESCROLL, 800.0);
    let expected_page = -800.0 * PAGE_SCROLL_FACTOR * 1.25;
    assert!(approx(py, expected_page, 1e-6));
}

#[test]
fn wheel_delta_touchpad_pixel_delta_passes_through() {
    let (dx, dy) = compute_wheel_delta_px(0.0, -1.0, Some(12.5), Some(-42.25), 2.0, 3, 720.0);
    assert!(approx(dx, 12.5, 1e-6));
    assert!(approx(dy, -42.25, 1e-6));

    let (nx, ny) = compute_wheel_delta_px(0.0, 0.0, Some(f64::NAN), Some(15.0), 1.0, 3, 720.0);
    assert!(approx(nx, 0.0, 1e-6));
    assert!(approx(ny, 15.0, 1e-6));
}

#[test]
fn scrollbar_query_and_scroll_target_js_are_safe() {
    assert!(SCROLLBAR_QUERY_JS.contains("scrollHeight"));
    assert!(SCROLLBAR_QUERY_JS.contains("JSON.stringify"));
    assert!(!SCROLLBAR_QUERY_JS.contains("appendChild"));
    assert!(!SCROLLBAR_QUERY_JS.contains("innerHTML"));

    let js = scroll_target_js(120.5, 987.25);
    assert_eq!(js, "window.scrollTo({left:120.50,top:987.25,behavior:'instant'});");
    assert_eq!(
        scroll_target_js(f64::NAN, -50.0),
        "window.scrollTo({left:0.00,top:0.00,behavior:'instant'});"
    );
}

#[test]
fn scrollbar_metrics_from_json_valid_and_edge_cases() {
    let m = ScrollbarMetrics::from_json(r#"{"sw":1200,"sh":3000,"cw":800,"ch":600,"sx":100,"sy":450}"#)
        .expect("valid metrics json");
    assert!(approx(m.scroll_width, 1200.0, 1e-6));
    assert!(approx(m.scroll_height, 3000.0, 1e-6));
    assert!(approx(m.scroll_left, 100.0, 1e-6));
    assert!(approx(m.scroll_top, 450.0, 1e-6));
    assert!(m.has_vertical_overflow());
    assert!(m.has_horizontal_overflow());

    // Quoted JSON string from evaluate_javascript
    let quoted = r#""{\"sw\":800,\"sh\":600,\"cw\":800,\"ch\":600,\"sx\":0,\"sy\":0}""#;
    let mq = ScrollbarMetrics::from_json(quoted).expect("quoted metrics json");
    assert!(!mq.has_vertical_overflow());
    assert!(!mq.has_horizontal_overflow());

    // Clamping out-of-range scroll offsets & negative sizes
    let clamped =
        ScrollbarMetrics::from_json(r#"{"sw":1e6,"sh":5e6,"cw":1000,"ch":800,"sx":9e9,"sy":-25}"#)
            .expect("clamped metrics");
    assert!(approx(clamped.scroll_left, 1e6 - 1000.0, 1e-6));
    assert!(approx(clamped.scroll_top, 0.0, 1e-6));

    // Malformed / non-finite rejected
    assert!(ScrollbarMetrics::from_json("").is_none());
    assert!(ScrollbarMetrics::from_json("not json").is_none());
    assert!(ScrollbarMetrics::from_json(r#"{"sw":100,"sh":200}"#).is_none());
    assert!(ScrollbarMetrics::from_json(r#"{"sw":NaN,"sh":200,"cw":100,"ch":100,"sx":0,"sy":0}"#).is_none());
    assert!(ScrollbarMetrics::from_json(r#"{"sw":Infinity,"sh":200,"cw":100,"ch":100,"sx":0,"sy":0}"#).is_none());
}

#[test]
fn scrollbar_visibility_min_thumb_and_hover_expansion() {
    let mut state = ScrollbarState::new();
    state.update_metrics(ScrollbarMetrics {
        scroll_width: 800.0,
        scroll_height: 600.5,
        client_width: 800.0,
        client_height: 600.0,
        scroll_left: 0.0,
        scroll_top: 0.0,
    });
    assert!(!state.is_visible(ScrollbarAxis::Vertical));
    assert!(!state.is_visible(ScrollbarAxis::Horizontal));

    // Extreme height triggers minimum thumb clamp.
    state.update_metrics(ScrollbarMetrics {
        scroll_width: 800.0,
        scroll_height: 100_000.0,
        client_width: 800.0,
        client_height: 600.0,
        scroll_left: 0.0,
        scroll_top: 0.0,
    });
    assert!(state.is_visible(ScrollbarAxis::Vertical));
    let resting = state
        .vertical_thumb_rect(800.0, 600.0)
        .expect("vertical thumb visible");
    assert!(resting.h >= MIN_THUMB_CSS - 0.01);
    assert!((resting.w - RESTING_THUMB_CSS).abs() < 0.01);

    // Hover expands thumb width.
    assert!(state.on_pointer_move(800.0, 600.0, 795.0, 10.0).is_none());
    assert_eq!(state.hovered(), Some(ScrollbarHit::VerticalThumb));
    let hovered = state
        .vertical_thumb_rect(800.0, 600.0)
        .expect("hovered vertical thumb");
    assert!((hovered.w - HOVER_THUMB_CSS).abs() < 0.01);
}

#[test]
fn scrollbar_drag_math_track_page_step_and_dpi_hit_test() {
    let mut state = ScrollbarState::new();
    state.update_metrics(ScrollbarMetrics {
        scroll_width: 1600.0,
        scroll_height: 2400.0,
        client_width: 800.0,
        client_height: 600.0,
        scroll_left: 0.0,
        scroll_top: 0.0,
    });

    // At 150% DPI, viewport is 1200x900 physical px = 800x600 CSS px.
    assert_eq!(
        state.hit_test_physical(1200, 900, 1192.0, 892.0, 1.5),
        Some(ScrollbarHit::Corner)
    );
    assert_eq!(
        state.hit_test_physical(1200, 900, 1192.0, 45.0, 1.5),
        Some(ScrollbarHit::VerticalThumb)
    );

    // Track click below thumb steps by 87.5% of client height.
    let target = state
        .on_pointer_down(800.0, 600.0, 795.0, 400.0)
        .expect("track click scrolls down");
    assert!(approx(target.0, 0.0, 1e-6));
    assert!(approx(target.1, 600.0 * PAGE_SCROLL_FACTOR, 1e-3));

    // Thumb drag maps interior midpoint AND end to exact proportional scroll offsets.
    state.update_metrics(ScrollbarMetrics {
        scroll_top: 0.0,
        ..state.metrics()
    });
    let track = state
        .vertical_track_rect(800.0, 600.0)
        .expect("vertical track");
    let thumb = state
        .vertical_thumb_rect(800.0, 600.0)
        .expect("vertical thumb");
    let grab_offset = 10.0_f32;
    assert!(state
        .on_pointer_down(800.0, 600.0, 795.0, thumb.y + grab_offset)
        .is_none());
    assert!(state.is_dragging());
    let half_travel = (track.h - thumb.h) * 0.5;
    let mid = state
        .on_pointer_move(800.0, 600.0, 795.0, thumb.y + grab_offset + half_travel)
        .expect("mid drag emits target");
    assert!(approx(mid.1, 900.0, 1e-2));
    let moved = state
        .on_pointer_move(800.0, 600.0, 795.0, 580.0)
        .expect("end drag emits target");
    assert!(approx(moved.1, 1800.0, 1e-3));
    state.on_pointer_up();
    assert!(!state.is_dragging());

    // Render overlay and thin strips cleanly in both themes.
    for light in [false, true] {
        let mut full = vec![0_u8; 400 * 300 * 4];
        state.paint_overlay(&mut full, 400, 300, 1.5, light);
        assert!(full.iter().any(|&v| v > 0));

        let mut vstrip = vec![0_u8; 21 * 300 * 4];
        assert!(state.paint_vertical_strip(&mut vstrip, 21, 300, 1.5, light));
        assert!(vstrip.iter().any(|&v| v > 0));

        let mut hstrip = vec![0_u8; 400 * 21 * 4];
        assert!(state.paint_horizontal_strip(&mut hstrip, 400, 21, 1.5, light));
        assert!(hstrip.iter().any(|&v| v > 0));
    }
}

#[test]
fn typography_srgb_gamma_blend_and_baseline_snapping() {
    assert!((srgb_to_linear(0) - 0.0).abs() < 1e-6);
    assert!((srgb_to_linear(255) - 1.0).abs() < 1e-6);
    assert_eq!(linear_to_srgb(0.0), 0);
    assert_eq!(linear_to_srgb(1.0), 255);
    assert_eq!(linear_to_srgb(srgb_to_linear(128)), 128);

    // Mid-coverage linear blend of white over dark background is brighter than naive sRGB (128).
    let dark_bg = Color::rgb(0x25, 0x24, 0x2d);
    let dark_fg = Color::rgb(0xf6, 0xf5, 0xfb);
    let blended_dark = blend_srgb_gamma(dark_bg, dark_fg, 128);
    let naive_dark = ((u32::from(dark_fg.g) * 128 + u32::from(dark_bg.g) * 127 + 127) / 255) as u8;
    assert_eq!(blended_dark.a, 255);
    assert!(
        blended_dark.g > naive_dark + 25,
        "expected gamma-lifted dark blend: got {}, naive={naive_dark}",
        blended_dark.g
    );

    // Light theme opaque blend remains opaque and between fg and bg.
    let light_bg = Color::WHITE;
    let light_fg = Color::rgb(0x21, 0x1e, 0x30);
    let blended_light = blend_srgb_gamma(light_bg, light_fg, 128);
    assert_eq!(blended_light.a, 255);
    assert!(blended_light.r > light_fg.r && blended_light.r < light_bg.r);

    // Baseline snaps strictly to integer physical pixels.
    assert_eq!(snap_baseline_px(10.0, 28.0, 1.25, 6.4), 36);
    assert_eq!(snap_baseline_px(10.0, 28.0, 1.25, 6.6), 37);

    // Combining diacritic detection.
    assert!(is_combining_mark('\u{0300}'));
    assert!(is_combining_mark('\u{0302}'));
    assert!(is_combining_mark('\u{036f}'));
    assert!(!is_combining_mark('ế'));
    assert!(!is_combining_mark('A'));
}

#[cfg(windows)]
#[test]
fn typography_vietnamese_nfc_and_nfd_render_across_dpi_and_themes() {
    let samples = [
        "xin chào",
        "tiếng Việt",
        "trường học",
        "Nguyễn Văn A",
        "đường phố",
        "người dùng",
        "nước Việt Nam",
        // NFD decomposed Vietnamese ("tiếng Việt")
        "tie\u{0302}\u{0301}ng Vie\u{0323}\u{0302}t",
    ];
    for scale in [1.0_f32, 1.25, 1.5, 2.0] {
        for light in [false, true] {
            let w = (220.0 * scale).ceil() as u32;
            let h = (32.0 * scale).ceil() as u32;
            for text in samples {
                let rgba = render_text_sample_rgba(text, w, h, scale, 14.0, 400, light);
                let bg = &rgba[0..4];
                let changed = rgba
                    .chunks_exact(4)
                    .filter(|px| *px != bg)
                    .count();
                assert!(
                    changed > 30,
                    "expected visible glyph coverage for '{text}' at scale={scale} light={light}, got {changed} px"
                );
            }
        }
    }
}
