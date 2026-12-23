//! Release benchmark for `helix-layout` (6 realistic workloads + memory footprints).
//!
//! NOTE: Heap allocation counts are not instrumented via `GlobalAlloc` because Helix Engine
//! enforces `#![forbid(unsafe_code)]` workspace-wide.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::hint::black_box;
use std::mem::size_of;
use std::time::Instant;

use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::{
    BoxGeometry, FixedMetricsTextMeasurer, Fragment, IntrinsicSizes, LayoutBox, LayoutEngine,
    LayoutInvalidator, LayoutOutput,
};
use helix_style::{StyleResolver, Viewport};

const VIEWPORT: Viewport = Viewport {
    width: 1280.0,
    height: 720.0,
};

struct Workload {
    name: &'static str,
    iters: u32,
    doc: Document,
    styles: helix_style::ComputedStyleMap,
}

fn prepare(name: &'static str, iters: u32, html: &str, css: &str) -> Workload {
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .with_viewport(VIEWPORT)
        .compute_document(&doc)
        .expect("style computation succeeds");
    Workload {
        name,
        iters,
        doc,
        styles,
    }
}

fn small_block_workload() -> Workload {
    let html = r#"
        <div class="page">
          <header><h1>Helix</h1></header>
          <main>
            <p>Independent Rust browser engine layout benchmark.</p>
            <div class="box">Alpha</div>
            <div class="box">Beta</div>
            <div class="box">Gamma</div>
          </main>
          <footer><p>Footer line</p></footer>
        </div>
    "#;
    let css = r"
        body { margin: 0; font-size: 16px; }
        .page { width: 960px; margin: 0 auto; padding: 16px; }
        .box { margin: 12px 0; padding: 8px; border: 1px solid #333; }
    ";
    prepare("1. small_block_page", 400, html, css)
}

fn nested_1000_box_workload() -> Workload {
    let mut html = String::from("<main>");
    for s in 0..40 {
        let _ = write!(html, "<section class=\"sec\">");
        for i in 0..10 {
            let _ = write!(
                html,
                "<div class=\"card\"><span class=\"lbl\">Item {s}-{i}</span></div>"
            );
        }
        html.push_str("</section>");
    }
    html.push_str("</main>");
    let css = r"
        body { margin: 0; font-size: 14px; }
        .sec { padding: 8px; margin-bottom: 6px; border: 1px solid #ccc; }
        .card { padding: 4px 8px; margin-bottom: 4px; }
        .lbl { color: #111; }
    ";
    prepare("2. nested_1000_box_doc", 40, &html, css)
}

fn text_wrapping_workload() -> Workload {
    let mut html = String::from("<article>");
    for p in 0..24 {
        let _ = write!(
            html,
            "<p class=\"para\">Paragraph {p}: Independent standards-oriented layout engines \
             must collapse whitespace accurately, wrap long sequences of inline words cleanly \
             across line boxes, and split styled <span class=\"em\">inline elements across \
             multiple fragments</span> while respecting text alignment and vertical metrics.</p>"
        );
    }
    html.push_str("</article>");
    let css = r"
        body { margin: 0; font-size: 14px; }
        article { width: 420px; padding: 12px; }
        .para { margin-bottom: 10px; text-align: left; }
        .em { color: #0284c7; }
    ";
    prepare("3. text_wrapping_paragraphs", 40, &html, css)
}

fn flex_dashboard_workload() -> Workload {
    let mut html = String::from("<div class=\"dash\">");
    for g in 0..12 {
        let _ = write!(html, "<div class=\"panel\">");
        for k in 0..6 {
            let _ = write!(
                html,
                "<div class=\"tile\"><div class=\"k\">Metric {g}.{k}</div><div class=\"v\">42</div></div>"
            );
        }
        html.push_str("</div>");
    }
    html.push_str("</div>");
    let css = r"
        body { margin: 0; font-size: 13px; }
        .dash { display: flex; flex-wrap: wrap; gap: 12px; width: 1200px; }
        .panel { display: flex; flex-wrap: wrap; gap: 8px; flex: 1 1 360px; padding: 8px; border: 1px solid #999; }
        .tile { display: flex; flex-direction: column; flex: 1 1 100px; padding: 6px; border: 1px solid #ddd; }
        .k { font-size: 12px; }
        .v { font-size: 18px; }
    ";
    prepare("4. flex_dashboard", 40, &html, css)
}

fn positioned_overflow_workload() -> Workload {
    let mut html = String::from("<div class=\"stage\">");
    for i in 0..40 {
        let _ = write!(
            html,
            "<div class=\"clip\"><div class=\"rel\">Item {i}</div><div class=\"badge\">#{i}</div></div>"
        );
    }
    html.push_str("<div class=\"hud\">HUD</div></div>");
    let css = r"
        body { margin: 0; font-size: 12px; }
        .stage { position: relative; width: 1200px; }
        .clip { position: relative; width: 280px; height: 60px; overflow: hidden; margin-bottom: 8px; border: 1px solid #666; }
        .rel { position: relative; top: 6px; left: 8px; width: 400px; height: 80px; }
        .badge { position: absolute; right: 4px; top: 4px; width: 32px; height: 18px; z-index: 2; }
        .hud { position: fixed; right: 16px; bottom: 16px; width: 120px; height: 40px; z-index: 10; }
    ";
    prepare("5. positioned_and_overflow", 60, &html, css)
}

fn bench_full(engine: &LayoutEngine, w: &Workload) -> LayoutOutput {
    // Warmup
    let mut last = engine
        .layout_document(&w.doc, &w.styles)
        .expect("warmup layout");
    let start = Instant::now();
    for _ in 0..w.iters {
        last = black_box(
            engine
                .layout_document(black_box(&w.doc), black_box(&w.styles))
                .expect("timed layout"),
        );
    }
    let elapsed = start.elapsed();
    let avg_us = elapsed.as_secs_f64() * 1_000_000.0 / f64::from(w.iters);
    let boxes_per_s = last.stats.layout_boxes as f64 / (avg_us / 1_000_000.0);
    let frags_per_s = last.stats.fragments as f64 / (avg_us / 1_000_000.0);
    println!(
        "{:<28} avg={:>8.1} us | boxes={:>4} ({:>7.0}/s) | frags={:>4} ({:>7.0}/s) | lines={:>3} runs={:>3} | btree={:>6} B ftree={:>6} B peak_tmp={:>6} B | intr={}/{}",
        w.name,
        avg_us,
        last.stats.layout_boxes,
        boxes_per_s,
        last.stats.fragments,
        frags_per_s,
        last.stats.line_boxes,
        last.stats.text_runs,
        last.box_tree.memory_bytes(),
        last.fragment_tree.memory_bytes(),
        last.stats.peak_temporary_bytes,
        last.stats.intrinsic_cache_hits,
        last.stats.intrinsic_cache_misses,
    );
    last
}

fn main() {
    println!("=== Helix Engine Phase 5 Layout Benchmark (release) ===");
    println!("Viewport: {}x{}", VIEWPORT.width, VIEWPORT.height);
    println!(
        "size_of: LayoutBox={} B, Fragment={} B, BoxGeometry={} B, IntrinsicSizes={} B",
        size_of::<LayoutBox>(),
        size_of::<Fragment>(),
        size_of::<BoxGeometry>(),
        size_of::<IntrinsicSizes>()
    );
    println!("Note: GlobalAlloc heap hook omitted (#![forbid(unsafe_code)]).\n");

    let engine = LayoutEngine::new(VIEWPORT);
    let w1 = small_block_workload();
    let w2 = nested_1000_box_workload();
    let w3 = text_wrapping_workload();
    let w4 = flex_dashboard_workload();
    let w5 = positioned_overflow_workload();

    let _ = bench_full(&engine, &w1);
    let mut out_1000 = bench_full(&engine, &w2);
    let _ = bench_full(&engine, &w3);
    let _ = bench_full(&engine, &w4);
    let _ = bench_full(&engine, &w5);

    // 6. Incremental relayout comparison on nested_1000_box_doc
    let mut inv = LayoutInvalidator::new();
    let measurer = FixedMetricsTextMeasurer::default();
    let inc_iters = 200_u32;
    let start_clean = Instant::now();
    for _ in 0..inc_iters {
        engine
            .relayout_incremental(&mut out_1000, &mut inv, &measurer)
            .expect("clean incremental relayout");
    }
    let clean_us = start_clean.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(inc_iters);
    let clean_stats = out_1000.stats;

    let root = out_1000.box_tree.root().expect("root box");
    let body = out_1000.box_tree.children(root).next().expect("body");
    let main = out_1000.box_tree.children(body).next().expect("main");
    let first_sec = out_1000
        .box_tree
        .children(main)
        .next()
        .expect("first section");
    let start_dirty = Instant::now();
    for _ in 0..40_u32 {
        inv.mark_dirty(&out_1000.box_tree, first_sec, &mut out_1000.intrinsic_cache);
        engine
            .relayout_incremental(&mut out_1000, &mut inv, &measurer)
            .expect("dirty incremental relayout");
    }
    let dirty_us = start_dirty.elapsed().as_secs_f64() * 1_000_000.0 / 40.0;
    let dirty_stats = out_1000.stats;

    println!(
        "\n6. incremental_relayout (clean) avg={clean_us:>7.1} us | recalc={} reused={} | ftree={} B",
        clean_stats.nodes_recalculated,
        clean_stats.nodes_reused,
        out_1000.fragment_tree.memory_bytes()
    );
    println!(
        "6. incremental_relayout (dirty) avg={dirty_us:>7.1} us | recalc={} reused={} | peak_tmp={} B",
        dirty_stats.nodes_recalculated,
        dirty_stats.nodes_reused,
        dirty_stats.peak_temporary_bytes
    );
}
