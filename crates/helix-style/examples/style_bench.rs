//! Release benchmark for `helix-style` (workloads 6–9, Bloom OFF vs ON, `Rc` share ratio, `size_of`).

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::hint::black_box;
use std::mem::size_of;
use std::time::Instant;

use helix_css::Stylesheet;
use helix_dom::Document;
use helix_style::{ComputedStyle, InheritedStyle, ResetStyle, StyleResolver};

fn build_doc(sections: usize, items_per_section: usize) -> Document {
    let mut html = String::from(
        "<!doctype html><html><head><title>Bench</title></head><body><main class=\"app\">",
    );
    for s in 0..sections {
        let _ = write!(
            html,
            "<section id=\"s{s}\" class=\"sec grp-{}\"><h2>Title {s}</h2><ul class=\"list\">",
            s % 4
        );
        for i in 0..items_per_section {
            let _ = write!(
                html,
                "<li class=\"item row-{}\"><span class=\"label\">Item {i}</span></li>",
                i % 5
            );
        }
        html.push_str("</ul></section>");
    }
    html.push_str("</main></body></html>");
    Document::parse_html(&html).document
}

fn build_stylesheet() -> Stylesheet {
    let mut css = String::from(
        ":root { --fg: #0f172a; --accent: #38bdf8; --pad: 8px; } \
         .app { color: var(--fg); font-size: 16px; } \
         .item { padding: var(--pad); display: block; }",
    );
    for i in 0..120 {
        let _ = writeln!(
            css,
            ".never-present-{i} .absent-parent-{i} span.label {{ color: red; }}"
        );
    }
    for i in 0..30 {
        let _ = writeln!(
            css,
            ".grp-{} .row-{} {{ background-color: #f1f5f9; }}",
            i % 4,
            i % 5
        );
    }
    Stylesheet::parse(&css)
}

fn build_var_stylesheet() -> Stylesheet {
    let mut css = String::from(":root { --c0: #111; ");
    for i in 1..40 {
        let _ = write!(css, "--c{i}: var(--c{}); ", i - 1);
    }
    css.push_str("} span.label { color: var(--c20, red); } .item { background-color: var(--missing, #eee); }");
    Stylesheet::parse(&css)
}

fn run_pass(name: &str, doc: &Document, resolver: &StyleResolver, iters: usize) {
    let start = Instant::now();
    let mut last_stats = helix_style::StyleStats::default();
    for _ in 0..iters {
        let map = resolver.compute_document(black_box(doc)).unwrap();
        last_stats = map.stats;
    }
    let elapsed = start.elapsed();
    let us_per_doc = elapsed.as_secs_f64() * 1_000_000.0 / iters as f64;
    let ns_per_elem = elapsed.as_secs_f64() * 1_000_000_000.0
        / (iters * last_stats.elements_styled.max(1)) as f64;
    let share_pct = if last_stats.elements_styled > 0 {
        (last_stats.inherited_style_shares as f64 / last_stats.elements_styled as f64) * 100.0
    } else {
        0.0
    };
    println!(
        "{name:<28} | {:>4} iters | {:>8.2} us/doc | {:>8.0} ns/elem | elems={} cands={} bloom_rej={} matched={} rc_share={:.1}%",
        iters,
        us_per_doc,
        ns_per_elem,
        last_stats.elements_styled,
        last_stats.candidate_rules_examined,
        last_stats.bloom_rejections,
        last_stats.rules_matched,
        share_pct
    );
}

fn main() {
    let doc = build_doc(40, 12); // ~1,000+ elements
    let sheet_bloom_off = build_stylesheet();
    let sheet_bloom_on = build_stylesheet();
    let sheet_full = build_stylesheet();
    let sheet_vars = build_var_stylesheet();

    let res_vars = StyleResolver::new().with_author_stylesheet(sheet_vars);
    let res_bloom_off = StyleResolver::new()
        .with_bloom_filter(false)
        .with_author_stylesheet(sheet_bloom_off);
    let res_bloom_on = StyleResolver::new()
        .with_bloom_filter(true)
        .with_author_stylesheet(sheet_bloom_on);
    let res_full = StyleResolver::new().with_author_stylesheet(sheet_full);

    println!("Helix Engine Phase 4 Style Computation Benchmark (release)");
    println!("==========================================================");
    run_pass("6_custom_properties", &doc, &res_vars, 30);
    run_pass("7a_matching_bloom_OFF", &doc, &res_bloom_off, 25);
    run_pass("7b_matching_bloom_ON", &doc, &res_bloom_on, 25);
    run_pass("8_full_doc_style", &doc, &res_full, 25);
    run_pass("9_repeated_style_100x", &doc, &res_full, 100);
    println!();
    println!("Struct footprints (std::mem::size_of):");
    println!("  ComputedStyle   : {} B", size_of::<ComputedStyle>());
    println!("  InheritedStyle  : {} B", size_of::<InheritedStyle>());
    println!("  ResetStyle      : {} B", size_of::<ResetStyle>());
    println!("  (Note: exact heap allocation hook counting requires unsafe GlobalAlloc, disallowed by #![forbid(unsafe_code)].)");
}
