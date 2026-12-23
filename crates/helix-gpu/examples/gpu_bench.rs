//! Release benchmark comparing CPU (`SoftwareRasterizer`) vs GPU (`GpuRenderer`) on
//! identical `DisplayList`s across cold-start, warm-up, steady-state, and 13 workloads.
//!
//! NOTE: Driver-reported physical VRAM is `None` unless the active backend exposes it.
//! Heap allocation hook counts are omitted under `#![forbid(unsafe_code)]`.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

use helix_core::{Color, Rect, Size};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_gpu::{
    enumerate_adapters, AdapterPreference, BackendPreference, GpuContextConfig, GpuLimits,
    GpuRenderer,
};
use helix_layout::LayoutEngine;
use helix_paint::{
    encode_png, BorderRadii, ClipRegion, DisplayItem, DisplayList, DisplayListBuilder,
    PaintCommand, PaintLimits, ParleyTextShaper, SoftwareRasterizer,
};
use helix_style::{StyleResolver, Viewport};

struct BenchScene {
    name: &'static str,
    width: u32,
    height: u32,
    iters: u32,
    dl: DisplayList,
}

fn html_scene(
    name: &'static str,
    width: u32,
    height: u32,
    iters: u32,
    html: &str,
    css: &str,
    shaper: &ParleyTextShaper,
) -> BenchScene {
    let vp = Viewport {
        width: width as f32,
        height: height as f32,
    };
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .with_viewport(vp)
        .compute_document(&doc)
        .unwrap();
    let layout = LayoutEngine::new(vp)
        .layout_document_with_measurer(&doc, &styles, shaper)
        .unwrap();
    let dl = DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .build_from_layout(&layout)
        .unwrap()
        .display_list;
    BenchScene {
        name,
        width,
        height,
        iters,
        dl,
    }
}

#[allow(clippy::too_many_lines)]
fn build_scenes(shaper: &ParleyTextShaper) -> Vec<BenchScene> {
    let mut nested = String::from("<main>");
    for i in 0..80 {
        let _ = write!(
            nested,
            "<div class=\"box\"><span class=\"lbl\">Node {i}</span></div>"
        );
    }
    nested.push_str("</main>");

    let mut text_heavy = String::from("<article>");
    for i in 0..20 {
        let _ = write!(
            text_heavy,
            "<p>Paragraph {i}: Independent Rust browser pipelines shape Unicode glyphs \
             with Parley and Swash and batch them on GPU via wgpu.</p>"
        );
    }
    text_heavy.push_str("</article>");

    let mut flex = String::from("<div class=\"grid\">");
    for i in 0..24 {
        let _ = write!(
            flex,
            "<div class=\"tile\"><h3>Card {i}</h3><p>Value {}</p></div>",
            i * 7
        );
    }
    flex.push_str("</div>");

    let mut pos = String::from("<div class=\"stage\">");
    for i in 0..30 {
        let _ = write!(
            pos,
            "<div class=\"p\" style=\"left:{}px;top:{}px;z-index:{}\"></div>",
            (i * 17) % 360,
            (i * 13) % 240,
            (i % 7) - 2
        );
    }
    pos.push_str("</div>");

    // 9. Many sharp rectangles (1,200 instanced rects)
    let mut many_rects = Vec::with_capacity(1200);
    for i in 0..1200_u32 {
        let x = ((i % 40) * 16) as f32;
        let y = ((i / 40) * 14) as f32;
        let r = Rect::new(x, y, 14.0, 12.0);
        many_rects.push(DisplayItem {
            command: PaintCommand::FillRect {
                rect: r,
                color: Color::rgba(((i * 37) % 255) as u8, ((i * 71) % 255) as u8, 220, 210),
            },
            bounds: r,
        });
    }

    // 10. Many rounded rectangles (600 SDF rounded rects)
    let mut many_rounded = Vec::with_capacity(600);
    for i in 0..600_u32 {
        let x = ((i % 30) * 21) as f32;
        let y = ((i / 30) * 21) as f32;
        let r = Rect::new(x, y, 18.0, 18.0);
        many_rounded.push(DisplayItem {
            command: PaintCommand::FillRoundedRect {
                rect: r,
                radii: BorderRadii::uniform(6.0),
                color: Color::rgba(56, ((i * 29) % 255) as u8, 248, 200),
            },
            bounds: r,
        });
    }

    // 11. Nested clipping (24 levels)
    let mut clip_items = Vec::new();
    for d in 0..24 {
        let rect = Rect::new(
            d as f32 * 4.0,
            d as f32 * 4.0,
            400.0 - d as f32 * 8.0,
            300.0 - d as f32 * 8.0,
        );
        clip_items.push(DisplayItem {
            command: PaintCommand::PushClip(ClipRegion {
                rect,
                radii: BorderRadii::ZERO,
            }),
            bounds: rect,
        });
        clip_items.push(DisplayItem {
            command: PaintCommand::FillRect {
                rect,
                color: Color::rgba(56, 189, 248, 40),
            },
            bounds: rect,
        });
    }
    for _ in 0..24 {
        clip_items.push(DisplayItem {
            command: PaintCommand::PopClip,
            bounds: Rect::ZERO,
        });
    }

    // 12. Many glyphs
    let mut many_glyphs = String::from("<div class=\"g\">");
    for i in 0..60 {
        let _ = write!(many_glyphs, "<span>GlyphBench{i} </span>");
    }
    many_glyphs.push_str("</div>");

    // 13. Multiple compositing opacity layers (12 layers)
    let mut layer_items = Vec::new();
    for i in 0..12_u32 {
        let b = Rect::new((i * 24) as f32, (i * 14) as f32, 220.0, 140.0);
        layer_items.push(DisplayItem {
            command: PaintCommand::BeginLayer {
                bounds: b,
                opacity: 0.72,
            },
            bounds: b,
        });
        layer_items.push(DisplayItem {
            command: PaintCommand::FillRoundedRect {
                rect: b,
                radii: BorderRadii::uniform(12.0),
                color: Color::rgb(((i * 45) % 255) as u8, 160, 240),
            },
            bounds: b,
        });
        layer_items.push(DisplayItem {
            command: PaintCommand::EndLayer,
            bounds: Rect::ZERO,
        });
    }

    vec![
        html_scene(
            "1_small_page",
            400,
            300,
            20,
            "<div class=\"card\"><h1>Helix</h1><p>GPU bench.</p></div>",
            "body{margin:0;background:#0f172a;font-family:sans-serif}.card{margin:16px;padding:16px;background:#1e293b;border:2px solid #38bdf8;border-radius:10px;color:#f8fafc}",
            shaper,
        ),
        html_scene(
            "2_nested_blocks",
            640,
            480,
            8,
            &nested,
            "body{margin:0;background:#fff;font-family:sans-serif}main{padding:8px}.box{padding:4px 8px;margin-bottom:2px;background:#f1f5f9;border:1px solid #cbd5e1}.lbl{color:#0f172a;font-size:12px}",
            shaper,
        ),
        html_scene(
            "3_text_heavy",
            640,
            480,
            5,
            &text_heavy,
            "body{margin:0;background:#fff;font-family:sans-serif;font-size:13px}article{padding:12px}p{margin-bottom:8px;color:#111}",
            shaper,
        ),
        html_scene(
            "4_flex_dashboard",
            800,
            480,
            8,
            &flex,
            "body{margin:0;background:#0f172a;font-family:sans-serif}.grid{display:flex;flex-wrap:wrap;gap:10px;padding:12px}.tile{flex:1 1 110px;padding:10px;background:#1e293b;border:1px solid #334155;border-radius:8px;color:#e2e8f0}h3{margin:0 0 4px 0;font-size:13px;color:#38bdf8}p{margin:0;font-size:12px}",
            shaper,
        ),
        html_scene(
            "5_positioning_heavy",
            480,
            320,
            10,
            &pos,
            "body{margin:0;background:#fff}.stage{position:relative;width:480px;height:320px}.p{position:absolute;width:60px;height:40px;background:rgba(56,189,248,0.5);border:1px solid #0284c7}",
            shaper,
        ),
        html_scene(
            "6_surface_720p",
            1280,
            720,
            5,
            "<div class=\"bg\"><div class=\"card\"></div></div>",
            "body{margin:0;background:#0f172a}.bg{width:1280px;height:720px;padding:40px}.card{width:1200px;height:640px;background:#1e293b;border:3px solid #38bdf8;border-radius:16px}",
            shaper,
        ),
        html_scene(
            "7_surface_1080p",
            1920,
            1080,
            3,
            "<div class=\"bg\"><div class=\"card\"></div></div>",
            "body{margin:0;background:#0f172a}.bg{width:1920px;height:1080px;padding:60px}.card{width:1800px;height:960px;background:#1e293b;border:4px solid #38bdf8;border-radius:20px}",
            shaper,
        ),
        html_scene(
            "8_large_surface_1440p",
            2560,
            1440,
            2,
            "<div class=\"bg\"><div class=\"card\"></div></div>",
            "body{margin:0;background:#0f172a}.bg{width:2560px;height:1440px;padding:80px}.card{width:2400px;height:1280px;background:#1e293b;border:4px solid #38bdf8;border-radius:24px}",
            shaper,
        ),
        BenchScene {
            name: "9_many_rectangles",
            width: 640,
            height: 440,
            iters: 10,
            dl: DisplayList::from_items(many_rects, Size::new(640.0, 440.0), 1),
        },
        BenchScene {
            name: "10_many_rounded_rects",
            width: 640,
            height: 440,
            iters: 8,
            dl: DisplayList::from_items(many_rounded, Size::new(640.0, 440.0), 1),
        },
        BenchScene {
            name: "11_nested_clipping",
            width: 400,
            height: 300,
            iters: 12,
            dl: DisplayList::from_items(clip_items, Size::new(400.0, 300.0), 1),
        },
        html_scene(
            "12_many_glyphs",
            800,
            480,
            5,
            &many_glyphs,
            "body{margin:0;background:#0f172a;color:#e2e8f0;font-family:sans-serif;font-size:14px}.g{padding:12px}",
            shaper,
        ),
        BenchScene {
            name: "13_multiple_layers",
            width: 640,
            height: 360,
            iters: 8,
            dl: DisplayList::from_items(layer_items, Size::new(640.0, 360.0), 12),
        },
    ]
}

#[allow(clippy::too_many_lines)]
fn main() {
    let pref = std::env::args()
        .nth(1)
        .as_deref()
        .and_then(AdapterPreference::parse_name)
        .unwrap_or(AdapterPreference::Auto);

    println!("=== Helix Engine Phase 7 CPU vs GPU Benchmark (release) ===");
    println!("Adapter preference: {pref:?}");
    println!("Note: GlobalAlloc heap counts omitted (#![forbid(unsafe_code)]); VRAM driver_reported=None on standard WebGPU.\n");

    let t_enum = Instant::now();
    let adapters = enumerate_adapters(BackendPreference::All);
    let enum_ms = t_enum.elapsed().as_secs_f64() * 1e3;
    println!(
        "Cold adapter discovery: {enum_ms:.2} ms ({} adapter(s))",
        adapters.len()
    );
    for (i, a) in adapters.iter().enumerate() {
        println!(
            "  [{i}] {} ({:?}, {:?}, max_tex={}, ts={})",
            a.name,
            a.device_type,
            a.backend,
            a.capabilities.max_texture_dimension_2d,
            a.capabilities.timestamp_queries
        );
    }

    let t_init = Instant::now();
    let cfg = GpuContextConfig {
        adapter_preference: pref,
        backend_preference: BackendPreference::All,
        limits: GpuLimits::default(),
        enable_timestamps: true,
    };
    let mut gpu = match GpuRenderer::new(cfg) {
        Ok(g) => g,
        Err(err) => {
            println!("GPU unavailable: {err}");
            return;
        }
    };
    let init_ms = t_init.elapsed().as_secs_f64() * 1e3;
    let info = gpu.context().adapter_info().clone();
    println!(
        "\nActive GPU: '{}' ({:?}, {:?}, ts_queries={})",
        info.name, info.device_type, info.backend, info.capabilities.timestamp_queries
    );
    println!("Cold device+atlas init: {init_ms:.2} ms\n");

    let shaper = ParleyTextShaper::new();
    let cpu = SoftwareRasterizer::new();
    let limits = PaintLimits::default();
    let scenes = build_scenes(&shaper);

    // Cold-start first frame (includes pipeline compilation + initial glyph uploads).
    let cold_t = Instant::now();
    let cold_out = gpu
        .render_display_list(
            &scenes[0].dl,
            scenes[0].width,
            scenes[0].height,
            Color::WHITE,
            &shaper,
            limits,
        )
        .unwrap();
    let cold_ms = cold_t.elapsed().as_secs_f64() * 1e3;
    println!(
        "Cold first frame (pipeline compile + upload + submit + readback): {cold_ms:.2} ms (pipe_misses={})\n",
        cold_out.stats.pipeline_cache_misses
    );

    println!(
        "{:<22} | {:>7} | {:>7} | {:>7} | {:>6} | {:>6} | {:>6} | {:>6} | {:>6} | {:>5} | {:>7} | {:>7} | {:>7}",
        "Workload",
        "CPU ms",
        "GPU ms",
        "GPU/noRB",
        "enc",
        "upl",
        "sub",
        "rb",
        "ts",
        "draws",
        "trk B",
        "est B",
        "png ms"
    );
    println!("{}", "-".repeat(134));

    for s in &scenes {
        // Warm-up both backends once.
        let _ = cpu
            .rasterize(&s.dl, s.width, s.height, Color::WHITE, &shaper, limits)
            .unwrap();
        let warm_gpu = gpu
            .render_display_list(&s.dl, s.width, s.height, Color::WHITE, &shaper, limits)
            .unwrap();

        let t_cpu = Instant::now();
        for _ in 0..s.iters {
            let (fb, _) = cpu
                .rasterize(&s.dl, s.width, s.height, Color::WHITE, &shaper, limits)
                .unwrap();
            black_box(fb);
        }
        let cpu_ms = t_cpu.elapsed().as_secs_f64() * 1e3 / f64::from(s.iters);

        let mut enc_sum = 0.0;
        let mut upl_sum = 0.0;
        let mut sub_sum = 0.0;
        let mut rb_sum = 0.0;
        let mut ts_sum = 0.0;
        let mut ts_cnt = 0_u32;
        let mut last_stats = warm_gpu.stats;
        let gpu_start = Instant::now();
        for _ in 0..s.iters {
            let out = gpu
                .render_display_list(&s.dl, s.width, s.height, Color::WHITE, &shaper, limits)
                .unwrap();
            enc_sum += out.stats.encode_ns as f64 / 1e6;
            upl_sum += out.stats.upload_ns as f64 / 1e6;
            sub_sum += out.stats.submit_wait_ns as f64 / 1e6;
            rb_sum += out.stats.readback_ns as f64 / 1e6;
            if let Some(ts) = out.stats.gpu_timestamp_ns {
                ts_sum += ts as f64 / 1e6;
                ts_cnt += 1;
            }
            last_stats = out.stats;
            black_box(out.buffer);
        }
        let gpu_ms = gpu_start.elapsed().as_secs_f64() * 1e3 / f64::from(s.iters);
        let n = f64::from(s.iters);
        let enc_ms = enc_sum / n;
        let upl_ms = upl_sum / n;
        let sub_ms = sub_sum / n;
        let rb_ms = rb_sum / n;
        let no_rb_ms = (gpu_ms - rb_ms).max(0.0);
        let ts_str = if ts_cnt > 0 {
            format!("{:>6.2}", ts_sum / f64::from(ts_cnt))
        } else {
            String::from("   n/a")
        };

        let t_png = Instant::now();
        let png = encode_png(&warm_gpu.buffer).unwrap();
        let png_ms = t_png.elapsed().as_secs_f64() * 1e3;
        black_box(png);

        println!(
            "{:<22} | {:>7.2} | {:>7.2} | {:>7.2} | {:>6.2} | {:>6.2} | {:>6.2} | {:>6.2} | {} | {:>5} | {:>7} | {:>7} | {:>7.2}",
            s.name,
            cpu_ms,
            gpu_ms,
            no_rb_ms,
            enc_ms,
            upl_ms,
            sub_ms,
            rb_ms,
            ts_str,
            last_stats.draw_calls,
            last_stats.tracked_gpu_bytes,
            last_stats.estimated_gpu_bytes,
            png_ms
        );
    }

    let acct = gpu.memory_accounting();
    let atlas = gpu.glyph_atlas_stats();
    println!(
        "\nPipeline cache: hit_rate={:.2}%",
        gpu.pipeline_cache_hit_rate() * 100.0
    );
    println!(
        "Glyph atlas: hits={} misses={} resets={} cached={} uploaded={} B atlas_gpu={} B",
        atlas.hits,
        atlas.misses,
        atlas.atlas_resets,
        atlas.cached_glyphs,
        atlas.uploaded_bytes,
        atlas.atlas_gpu_bytes
    );
    println!(
        "Memory accounting: live_tex={} live_buf={} peak_tracked={} B peak_staging={} B evictions={} driver_reported={:?}",
        acct.live_textures,
        acct.live_buffers,
        acct.peak_tracked_gpu_bytes,
        acct.peak_staging_bytes,
        acct.evictions,
        acct.driver_reported_memory_bytes
    );
}
