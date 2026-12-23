//! Release microbenchmark for `helix-css` (workloads 1–5 & 10 + struct sizes).

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::hint::black_box;
use std::mem::size_of;
use std::time::Instant;

use helix_css::{ComplexSelector, ComponentValue, Declaration, Stylesheet, Token};

fn bench(name: &str, css: &str, iters: usize) {
    let start = Instant::now();
    let mut rules_total = 0_usize;
    let mut diags_total = 0_usize;
    for _ in 0..iters {
        let sheet = Stylesheet::parse(black_box(css));
        rules_total += sheet.rules.len();
        diags_total += sheet.diagnostics.total_count();
    }
    let elapsed = start.elapsed();
    let bytes = css.len() * iters;
    let mb_s = (bytes as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64();
    let us_per_op = elapsed.as_secs_f64() * 1_000_000.0 / iters as f64;
    let ns_per_op = elapsed.as_secs_f64() * 1_000_000_000.0 / iters as f64;
    println!(
        "{name:<26} | {:>6} B x {:>4} | {:>6.2} MB/s | {:>8.2} us/op | {:>10.0} ns/op | rules={} diags={}",
        css.len(),
        iters,
        mb_s,
        us_per_op,
        ns_per_op,
        rules_total / iters,
        diags_total / iters
    );
}

fn main() {
    let small = "body { color: #222; margin: 0; font-size: 16px; }\n.btn { padding: 8px 16px; background-color: #38bdf8; }";

    let mut large = String::new();
    for i in 0..400 {
        let _ = writeln!(
            large,
            ".section-{i} > div.card-{i} {{ display: block; width: 100%; padding: 12px 16px; margin: 8px 0; color: #1e293b; background-color: #f8fafc; border: 1px solid #cbd5e1; }}"
        );
    }

    let mut selector_heavy = String::new();
    for i in 0..250 {
        let _ = writeln!(
            selector_heavy,
            "main section#s{i} ul.list > li:nth-child(2n+1):not(.disabled):where(.a, .b), .alt-{i}[data-k^=\"v\" i] {{ color: blue; }}"
        );
    }

    let mut decl_heavy = String::from(".mega { ");
    for i in 0..300 {
        let _ = write!(
            decl_heavy,
            "margin: {}px; padding: {}px; color: rgb({}, {}, 128); opacity: 0.9; ",
            i % 32,
            i % 16,
            i % 255,
            (i * 3) % 255
        );
    }
    decl_heavy.push('}');

    let nested = format!(
        "{} .leaf {{ color: red; }} {}",
        "@media all { ".repeat(12),
        "}".repeat(12)
    );

    let malformed = "a { color: ; : 123; bad: rgb(1 2); } @broken {{ unclosed ".repeat(80);

    println!("Helix Engine Phase 4 CSS Parser Benchmark (release)");
    println!("===================================================");
    bench("1_small_stylesheet", small, 5_000);
    bench("2_large_stylesheet", &large, 100);
    bench("3_selector_heavy", &selector_heavy, 150);
    bench("4_declaration_heavy", &decl_heavy, 300);
    bench("5_deeply_nested_css", &nested, 2_000);
    bench("10_malformed_recovery", &malformed, 500);
    println!();
    println!("Struct footprints (std::mem::size_of):");
    println!("  Token           : {} B", size_of::<Token>());
    println!("  ComponentValue  : {} B", size_of::<ComponentValue>());
    println!("  ComplexSelector : {} B", size_of::<ComplexSelector>());
    println!("  Declaration     : {} B", size_of::<Declaration>());
    println!("  (Note: exact heap allocation hook counting requires unsafe GlobalAlloc, disallowed by #![forbid(unsafe_code)].)");
}
