//! Release benchmark for `helix-paint` (9 stage microbenchmarks + 8 full HTML-to-PNG workloads).
//!
//! NOTE: Heap allocation hook counts are omitted because Helix Engine enforces
//! `#![forbid(unsafe_code)]` workspace-wide.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::hint::black_box;
use std::mem::size_of;
use std::time::Instant;

use helix_core::{Color, Rect, Size};
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::LayoutEngine;
use helix_paint::{
    build_stacking_tree, encode_png, src_over, BorderRadii, ClipRegion, ClipStack, DisplayItem,
    DisplayListBuilder, FixedMetricsBitmapShaper, PaintLimits, ParleyTextShaper, PixelBuffer,
    SoftwareRasterizer, TextPaintRun, TextShaper,
};
use helix_style::{StyleResolver, Viewport};

struct Scene {
    name: &'static str,
    width: u32,
    height: u32,
    iters: u32,
    html: String,
    css: String,
}

#[allow(clippy::too_many_lines)]
fn build_scenes() -> Vec<Scene> {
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
            "<p>Paragraph {i}: Independent pure-Rust rendering pipelines shape Unicode glyphs \
             through Parley and Swash and rasterize them deterministically on CPU.</p>"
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

    let mut clip = String::new();
    for _ in 0..24 {
        clip.push_str("<div class=\"c\">");
    }
    clip.push_str("<div class=\"fill\"></div>");
    for _ in 0..24 {
        clip.push_str("</div>");
    }

    let mut mixed = String::from("<div class=\"wrap\">");
    for i in 0..30 {
        let _ = write!(
            mixed,
            "<div class=\"m {}\"></div>",
            if i % 2 == 0 { "round" } else { "dashed" }
        );
    }
    mixed.push_str("</div>");

    vec![
        Scene {
            name: "1_small_page",
            width: 400,
            height: 300,
            iters: 40,
            html: String::from("<div class=\"card\"><h1>Helix</h1><p>Software raster.</p></div>"),
            css: String::from("body{margin:0;background:#0f172a;font-family:sans-serif}.card{margin:16px;padding:16px;background:#1e293b;border:2px solid #38bdf8;border-radius:10px;color:#f8fafc}"),
        },
        Scene {
            name: "2_nested_blocks",
            width: 640,
            height: 480,
            iters: 10,
            html: nested,
            css: String::from("body{margin:0;background:#fff;font-family:sans-serif}main{padding:8px}.box{padding:4px 8px;margin-bottom:2px;background:#f1f5f9;border:1px solid #cbd5e1}.lbl{color:#0f172a;font-size:12px}"),
        },
        Scene {
            name: "3_text_heavy",
            width: 640,
            height: 480,
            iters: 5,
            html: text_heavy,
            css: String::from("body{margin:0;background:#fff;font-family:sans-serif;font-size:13px}article{padding:12px}p{margin-bottom:8px;color:#111}"),
        },
        Scene {
            name: "4_flex_dashboard",
            width: 800,
            height: 480,
            iters: 10,
            html: flex,
            css: String::from("body{margin:0;background:#0f172a;font-family:sans-serif}.grid{display:flex;flex-wrap:wrap;gap:10px;padding:12px}.tile{flex:1 1 110px;padding:10px;background:#1e293b;border:1px solid #334155;border-radius:8px;color:#e2e8f0}h3{margin:0 0 4px 0;font-size:13px;color:#38bdf8}p{margin:0;font-size:12px}"),
        },
        Scene {
            name: "5_positioning_heavy",
            width: 480,
            height: 320,
            iters: 15,
            html: pos,
            css: String::from("body{margin:0;background:#fff}.stage{position:relative;width:480px;height:320px}.p{position:absolute;width:60px;height:40px;background:rgba(56,189,248,0.5);border:1px solid #0284c7}"),
        },
        Scene {
            name: "6_large_surface_720p",
            width: 1280,
            height: 720,
            iters: 5,
            html: String::from("<div class=\"bg\"><div class=\"card\"></div></div>"),
            css: String::from("body{margin:0;background:#0f172a}.bg{width:1280px;height:720px;padding:40px}.card{width:1200px;height:640px;background:#1e293b;border:3px solid #38bdf8;border-radius:16px}"),
        },
        Scene {
            name: "7_nested_clipping",
            width: 400,
            height: 300,
            iters: 20,
            html: clip,
            css: String::from("body{margin:0;background:#fff}.c{overflow:hidden;padding:3px;border:1px solid #94a3b8}.fill{height:80px;background:#38bdf8}"),
        },
        Scene {
            name: "8_mixed_bg_and_borders",
            width: 640,
            height: 360,
            iters: 12,
            html: mixed,
            css: String::from("body{margin:0;background:#fff}.wrap{display:flex;flex-wrap:wrap;gap:8px;padding:10px}.m{width:80px;height:60px;background:rgba(14,165,233,0.4)}.round{border:3px solid #0284c7;border-radius:14px}.dashed{border-top:4px dashed #ef4444;border-right:4px dotted #22c55e;border-bottom:4px double #3b82f6;border-left:4px solid #f59e0b}"),
        },
    ]
}

#[allow(clippy::too_many_lines)]
fn main() {
    let limits = PaintLimits::default();
    let parley = ParleyTextShaper::new();
    let fixed = FixedMetricsBitmapShaper::default();
    let rasterizer = SoftwareRasterizer::new();

    println!("=== Helix Engine Phase 6 Paint & Rasterization Benchmark (release) ===");
    println!(
        "size_of: DisplayItem={} B, PixelBuffer={} B, TextPaintRun={} B",
        size_of::<DisplayItem>(),
        size_of::<PixelBuffer>(),
        size_of::<TextPaintRun>()
    );
    println!("Note: GlobalAlloc heap hook omitted (#![forbid(unsafe_code)]).\n");

    // Stage microbenchmarks (isolated)
    let sample_html = "<div class=\"a\"><div class=\"b\" style=\"overflow:hidden;border-radius:12px;border:4px solid #38bdf8;background:#1e293b;width:200px;height:120px\"><p style=\"color:#fff;font-family:sans-serif;font-size:16px\">Bench text shaping</p></div></div>";
    let sample_doc = Document::parse_html(sample_html).document;
    let sample_vp = Viewport {
        width: 400.0,
        height: 300.0,
    };
    let sample_styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(
            "body{margin:0;background:#0f172a}.a{position:relative;z-index:1;padding:12px}",
        ))
        .with_viewport(sample_vp)
        .compute_document(&sample_doc)
        .unwrap();
    let sample_layout = LayoutEngine::new(sample_vp)
        .layout_document_with_measurer(&sample_doc, &sample_styles, &parley)
        .unwrap();

    let t = Instant::now();
    for _ in 0..2000 {
        black_box(
            build_stacking_tree(
                &sample_layout.box_tree,
                &sample_layout.fragment_tree,
                limits,
            )
            .unwrap(),
        );
    }
    println!(
        "stage_stacking_tree        : {:>8.2} us/op",
        t.elapsed().as_secs_f64() * 1e6 / 2000.0
    );

    let builder = DisplayListBuilder::new(Size::new(400.0, 300.0));
    let t = Instant::now();
    for _ in 0..2000 {
        black_box(builder.build_from_layout(&sample_layout).unwrap());
    }
    println!(
        "stage_display_list_build   : {:>8.2} us/op",
        t.elapsed().as_secs_f64() * 1e6 / 2000.0
    );

    let t = Instant::now();
    for _ in 0..10_000 {
        let mut cs = ClipStack::new(400, 300);
        for d in 0..8 {
            cs.push(
                ClipRegion {
                    rect: Rect::new(d as f32, d as f32, 300.0, 200.0),
                    radii: BorderRadii::ZERO,
                },
                limits,
            )
            .unwrap();
        }
        black_box(cs.clip_pixel_bounds(Rect::new(0.0, 0.0, 400.0, 300.0)));
    }
    println!(
        "stage_clip_processing_8x   : {:>8.2} us/op",
        t.elapsed().as_secs_f64() * 1e6 / 10_000.0
    );

    let mut acc = Color::BLACK;
    let t = Instant::now();
    for _ in 0..1_000_000 {
        acc = src_over(acc, Color::rgba(56, 189, 248, 128));
    }
    black_box(acc);
    println!(
        "stage_alpha_blend_1m       : {:>8.2} ms",
        t.elapsed().as_secs_f64() * 1e3
    );

    let rect_dl = DisplayListBuilder::new(Size::new(400.0, 300.0))
        .build_from_layout(&sample_layout)
        .unwrap()
        .display_list;
    let t = Instant::now();
    let (sample_fb, _) = rasterizer
        .rasterize(&rect_dl, 400, 300, Color::WHITE, &fixed, limits)
        .unwrap();
    for _ in 0..200 {
        black_box(
            rasterizer
                .rasterize(&rect_dl, 400, 300, Color::WHITE, &fixed, limits)
                .unwrap(),
        );
    }
    println!(
        "stage_raster_rect_round    : {:>8.2} us/op (400x300 fixed)",
        t.elapsed().as_secs_f64() * 1e6 / 200.0
    );

    let run = TextPaintRun {
        origin: helix_core::Point::new(10.0, 10.0),
        baseline: 16.0,
        bounds: Rect::new(10.0, 10.0, 200.0, 24.0),
        text: String::from("Helix Engine Parley Shaper Benchmark"),
        color: Color::BLACK,
        font_size: 16.0,
        font_weight: 400,
        font_family: vec![String::from("sans-serif")],
    };
    let t = Instant::now();
    let mut tb = 0_usize;
    for _ in 0..200 {
        black_box(parley.shape_and_rasterize(&run, limits, &mut tb).unwrap());
    }
    println!(
        "stage_text_parley_swash    : {:>8.2} us/op (warm glyph cache)",
        t.elapsed().as_secs_f64() * 1e6 / 200.0
    );

    let t = Instant::now();
    let mut png_len = 0_usize;
    for _ in 0..50 {
        png_len = black_box(encode_png(&sample_fb).unwrap()).len();
    }
    println!(
        "stage_png_encode_400x300   : {:>8.2} us/op ({png_len} B)",
        t.elapsed().as_secs_f64() * 1e6 / 50.0
    );

    // Full HTML-to-PNG pipeline across all 8 required workloads
    println!("\n--- Full HTML -> DOM -> Style -> Layout -> Paint -> Raster -> PNG ---");
    for s in build_scenes() {
        let vp = Viewport {
            width: s.width as f32,
            height: s.height as f32,
        };
        let mut last_items = 0_usize;
        let mut last_dl_bytes = 0_usize;
        let mut last_fb_bytes = 0_usize;
        let mut last_tmp = 0_usize;
        let mut last_png = 0_usize;

        let t = Instant::now();
        for _ in 0..s.iters {
            let doc = Document::parse_html(&s.html).document;
            let styles = StyleResolver::new()
                .with_author_stylesheet(Stylesheet::parse(&s.css))
                .with_viewport(vp)
                .compute_document(&doc)
                .unwrap();
            let layout = LayoutEngine::new(vp)
                .layout_document_with_measurer(&doc, &styles, &parley)
                .unwrap();
            let dl_out = DisplayListBuilder::new(Size::new(vp.width, vp.height))
                .with_limits(limits)
                .build_from_layout(&layout)
                .unwrap();
            let (fb, stats) = rasterizer
                .rasterize(
                    &dl_out.display_list,
                    s.width,
                    s.height,
                    Color::WHITE,
                    &parley,
                    limits,
                )
                .unwrap();
            let png = encode_png(&fb).unwrap();
            last_items = dl_out.stats.display_items;
            last_dl_bytes = dl_out.stats.display_list_bytes;
            last_fb_bytes = stats.pixel_buffer_bytes;
            last_tmp = stats.peak_temporary_bytes;
            last_png = png.len();
            black_box(png);
        }
        let avg_ms = t.elapsed().as_secs_f64() * 1e3 / f64::from(s.iters);
        let mpx_s = (f64::from(s.width) * f64::from(s.height) / 1e6) / (avg_ms / 1e3);
        println!(
            "{:<24} {:>7.2} ms | {:>6.1} Mpx/s | items={:>3} | dl={:>6} B fb={:>7} B tmp={:>6} B png={:>6} B",
            s.name, avg_ms, mpx_s, last_items, last_dl_bytes, last_fb_bytes, last_tmp, last_png
        );
    }
}
