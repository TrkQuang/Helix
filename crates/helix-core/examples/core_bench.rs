//! Reproducible Phase 1 pure-`std` microbenchmark for `helix-core`.
//!
//! Run in release mode:
//! `cargo run --release --example core_bench -p helix-core`

#![forbid(unsafe_code)]

use std::hint::black_box;
use std::time::{Duration, Instant};

use helix_core::{Arena, Color, Rect, StringInterner};

const ARENA_OPS: usize = 100_000;
const INTERN_OPS: usize = 100_000;
const GEOM_OPS: usize = 1_000_000;
const COLOR_OPS: usize = 100_000;

fn report(name: &str, ops: usize, elapsed: Duration) {
    let nanos = elapsed.as_secs_f64() * 1e9;
    let ns_per_op = nanos / (ops as f64);
    let ops_per_sec = (ops as f64) / elapsed.as_secs_f64();
    println!(
        "{name:<40} | {ops:>9} ops | {:>8.3} ms | {:>7.2} ns/op | {:>12.0} ops/s",
        elapsed.as_secs_f64() * 1e3,
        ns_per_op,
        ops_per_sec
    );
}

fn bench_arena() {
    let mut arena = Arena::with_capacity(ARENA_OPS);
    let mut indices = Vec::with_capacity(ARENA_OPS);

    let start = Instant::now();
    for i in 0..ARENA_OPS {
        let idx = arena.insert(black_box(i)).expect("arena capacity");
        indices.push(idx);
    }
    let mut sum = 0_usize;
    for &idx in &indices {
        if let Some(val) = arena.get(idx) {
            sum = sum.wrapping_add(*val);
        }
    }
    for idx in indices {
        black_box(arena.remove(idx));
    }
    let elapsed = start.elapsed();
    black_box(sum);
    report("arena insert+get+remove (each)", ARENA_OPS, elapsed);
}

fn bench_interner() {
    let tags = [
        "div", "DIV", "span", "SPAN", "section", "Article", "Header", "Footer", "Main", "Nav",
        "Button", "Input", "Label", "Table", "TBody", "Tr", "Td", "Script", "Style", "Meta",
    ];
    let mut interner = StringInterner::new();
    let start = Instant::now();
    let mut last = None;
    for i in 0..INTERN_OPS {
        let tag = tags[i % tags.len()];
        last = Some(interner.intern_ascii_lowercase(black_box(tag)));
    }
    let elapsed = start.elapsed();
    black_box(last);
    report("interner intern_ascii_lowercase", INTERN_OPS, elapsed);
}

fn bench_geometry() {
    let a = Rect::new(0.0, 0.0, 800.0, 600.0);
    let start = Instant::now();
    let mut hits = 0_usize;
    for i in 0..GEOM_OPS {
        let offset = (i % 1000) as f32;
        let b = Rect::new(offset, offset * 0.5, 200.0, 150.0);
        if black_box(a.intersection(b)).is_some() {
            hits += 1;
        }
    }
    let elapsed = start.elapsed();
    black_box(hits);
    report("rect intersection", GEOM_OPS, elapsed);
}

fn bench_color() {
    let samples = [
        "#f0a",
        "#f0a8",
        "#FF00AA",
        "#FF00AA80",
        "#1e293b",
        "#0f172a",
    ];
    let start = Instant::now();
    let mut acc = 0_u32;
    for i in 0..COLOR_OPS {
        let s = samples[i % samples.len()];
        let c = Color::from_hex(black_box(s)).expect("valid color");
        acc = acc.wrapping_add(u32::from(c.r));
    }
    let elapsed = start.elapsed();
    black_box(acc);
    report("color from_hex", COLOR_OPS, elapsed);
}

fn main() {
    println!("Helix Engine Phase 1 Core Microbenchmark");
    println!("========================================");
    bench_arena();
    bench_interner();
    bench_geometry();
    bench_color();
}
