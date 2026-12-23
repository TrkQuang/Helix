//! Hardware GPU integration tests, multi-frame reuse, and explicit fallback contract tests.
//!
//! If a CI host exposes no compatible adapter, GPU tests print an explicit `[SKIPPED]` notice
//! and return without claiming hardware verification.

use helix_core::{Color, Rect, Size};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_gpu::{
    enumerate_adapters, ActiveBackend, AdapterPreference, BackendPreference, GpuContextConfig,
    GpuLimits, GpuRenderer, PaintBackendEngine, RenderBackendChoice,
};
use helix_layout::LayoutEngine;
use helix_paint::{
    decode_png, encode_png, DisplayItem, DisplayList, DisplayListBuilder, FixedMetricsBitmapShaper,
    PaintCommand, PaintLimits, ParleyTextShaper,
};
use helix_style::{StyleResolver, Viewport};

fn try_create_renderer(pref: AdapterPreference) -> Option<GpuRenderer> {
    let cfg = GpuContextConfig {
        adapter_preference: pref,
        backend_preference: BackendPreference::All,
        limits: GpuLimits::default(),
        enable_timestamps: true,
    };
    match GpuRenderer::new(cfg) {
        Ok(r) => Some(r),
        Err(err) => {
            println!("[SKIPPED: no usable GPU adapter for {pref:?}: {err}]");
            None
        }
    }
}

fn build_sample_dl(
    width: u32,
    height: u32,
    html: &str,
    css: &str,
) -> (DisplayList, ParleyTextShaper) {
    let vp = Viewport {
        width: width as f32,
        height: height as f32,
    };
    let shaper = ParleyTextShaper::new();
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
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
    (dl, shaper)
}

#[test]
fn adapter_enumeration_and_device_init() {
    let adapters = enumerate_adapters(BackendPreference::All);
    println!("Discovered {} GPU adapter(s):", adapters.len());
    for (i, a) in adapters.iter().enumerate() {
        println!(
            "  [{i}] '{}' type={:?} backend={:?} max_tex={} ts={} rgba8={}",
            a.name,
            a.device_type,
            a.backend,
            a.capabilities.max_texture_dimension_2d,
            a.capabilities.timestamp_queries,
            a.capabilities.rgba8_unorm_renderable
        );
    }
    let Some(renderer) = try_create_renderer(AdapterPreference::Auto) else {
        return;
    };
    let info = renderer.context().adapter_info();
    assert!(info.capabilities.rgba8_unorm_renderable);
    assert!(!renderer.context().is_device_lost());
    assert!(renderer.memory_accounting().live_textures >= 1);
}

#[test]
fn offscreen_render_readback_and_png_roundtrip() {
    let Some(mut renderer) = try_create_renderer(AdapterPreference::Auto) else {
        return;
    };
    let (dl, shaper) = build_sample_dl(
        240,
        120,
        r#"<div class="box"><h1>Helix</h1><p>GPU render</p></div>"#,
        "body{margin:0;background:#0f172a;font-family:sans-serif}.box{margin:12px;padding:12px;background:#1e293b;border:2px solid #38bdf8;border-radius:8px;color:#f8fafc}h1{margin:0 0 4px 0;font-size:18px}p{margin:0;font-size:12px}",
    );
    let out = renderer
        .render_display_list(&dl, 240, 120, Color::WHITE, &shaper, PaintLimits::default())
        .expect("GPU render must succeed");
    assert_eq!((out.buffer.width(), out.buffer.height()), (240, 120));
    assert!(out.stats.rect_instances > 0);
    assert!(out.stats.border_instances > 0);
    assert!(out.stats.glyph_instances > 0);
    assert!(out.stats.draw_calls > 0);
    assert_eq!(out.stats.driver_reported_memory_bytes, None);

    let png = encode_png(&out.buffer).expect("PNG encode");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let decoded = decode_png(&png, PaintLimits::default()).expect("PNG decode");
    assert_eq!(decoded.data(), out.buffer.data());
}

#[test]
fn multi_frame_reuse_keeps_gpu_memory_bounded_and_hits_caches() {
    let Some(mut renderer) = try_create_renderer(AdapterPreference::Auto) else {
        return;
    };
    let (dl, shaper) = build_sample_dl(
        200,
        100,
        r#"<div class="c">Cache test</div>"#,
        "body{margin:0;background:#fff;font-family:sans-serif}.c{padding:10px;background:#38bdf8;border:2px solid #0284c7;border-radius:6px;color:#0f172a}",
    );

    let mut tracked_after_warmup = 0_usize;
    let mut last_stats = None;
    for frame in 0..10 {
        let out = renderer
            .render_display_list(&dl, 200, 100, Color::WHITE, &shaper, PaintLimits::default())
            .expect("frame render");
        if frame == 1 {
            tracked_after_warmup = out.stats.tracked_gpu_bytes;
        } else if frame > 1 {
            assert_eq!(
                out.stats.tracked_gpu_bytes, tracked_after_warmup,
                "tracked GPU bytes must not grow across identical frames (frame {frame})"
            );
        }
        last_stats = Some(out.stats);
    }
    let stats = last_stats.unwrap();
    assert!(stats.pipeline_cache_hits > 0, "pipeline cache must be hit");
    assert!(stats.glyph_atlas_hits > 0, "glyph atlas must be hit");
}

#[test]
fn cpu_backend_never_touches_gpu_and_gpu_never_silently_falls_back() {
    let dl = DisplayList::from_items(
        vec![DisplayItem {
            command: PaintCommand::FillRect {
                rect: Rect::new(0.0, 0.0, 32.0, 32.0),
                color: Color::rgb(12, 34, 56),
            },
            bounds: Rect::new(0.0, 0.0, 32.0, 32.0),
        }],
        Size::new(32.0, 32.0),
        1,
    );
    let shaper = FixedMetricsBitmapShaper::default();

    // 1. CPU mode succeeds even with impossible GPU limits (never initializes wgpu).
    let impossible_gpu = GpuContextConfig {
        limits: GpuLimits {
            max_texture_dimension: 1,
            max_gpu_memory_bytes: 1,
            ..GpuLimits::default()
        },
        ..GpuContextConfig::default()
    };
    let mut engine = PaintBackendEngine::new(impossible_gpu);
    let cpu_out = engine
        .render(
            RenderBackendChoice::Cpu,
            &dl,
            32,
            32,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
        )
        .expect("CPU backend must ignore GPU limits");
    assert_eq!(cpu_out.active_backend, ActiveBackend::Cpu);
    assert!(cpu_out.fallback_reason.is_none());
    assert!(engine.gpu_renderer().is_none());
    assert_eq!(
        cpu_out.buffer.get_pixel(10, 10),
        Some(Color::rgb(12, 34, 56))
    );

    // 2. Explicit GPU mode must FAIL loudly (never silently fall back to CPU).
    let gpu_res = engine.render(
        RenderBackendChoice::Gpu,
        &dl,
        32,
        32,
        Color::WHITE,
        &shaper,
        PaintLimits::default(),
    );
    assert!(
        gpu_res.is_err(),
        "--backend gpu must never silently fall back to CPU"
    );

    // 3. Auto mode falls back gracefully to CPU and populates fallback_reason.
    let auto_out = engine
        .render(
            RenderBackendChoice::Auto,
            &dl,
            32,
            32,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
        )
        .expect("Auto mode must fall back cleanly to CPU");
    assert_eq!(auto_out.active_backend, ActiveBackend::Cpu);
    assert!(auto_out.fallback_reason.is_some());
    assert_eq!(
        auto_out.buffer.get_pixel(10, 10),
        Some(Color::rgb(12, 34, 56))
    );
}
