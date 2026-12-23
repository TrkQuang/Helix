# Helix Engine Performance Log

## Philosophy

1. **Measure before optimizing**: Every performance claim must be backed by reproducible command output recorded in this document.
2. **No fabricated numbers**: Targets and projections are labeled explicitly as *Targets*, never as measurements.
3. **Safety first**: Do not introduce `unsafe` optimizations unless profiling demonstrates a genuine bottleneck and safety invariants are documented and tested.

## Development Host Environment

Measured on `2026-12-23`:
- **OS**: Windows (PowerShell 5.1)
- **CPU**: 12th Gen Intel(R) Core(TM) i5-12500H (12 cores / 16 logical processors)
- **RAM**: 7.63 GB total visible (~0.72 GB free at initial audit)
- **Disk**: 253.57 GB free on `C:`
- **C Compiler**: MinGW-W64 GCC 16.2.0 (`x86_64-w64-mingw32`, Brecht Sanders WinLibs UCRT)
- **Cargo Build Parallelism**: `[build] jobs = 2` (`.cargo/config.toml`)
- **Rust Toolchain**:
  - `rustc 1.100.1 (20ddd0171 2026-11-25)` (`stable-x86_64-pc-windows-gnu`)
  - `cargo 1.100.1 (3acc79c0c 2026-11-05)`
  - `rustfmt 1.11.0-stable (20ddd01716 2026-11-25)`
  - `clippy 0.1.100 (20ddd01716 2026-11-25)`

## Future Phase Performance Targets (Not Measurements)

These are engineering aspirations to guide benchmarking once the respective subsystems exist:
- **HTML parsing (`helix-html`)**: > 50 MB/s single-threaded on typical documents (Phase 2+).
- **CSS selector matching (`helix-style`)**: < 2 ms for 1,000 nodes / 500 rules (Phase 4+).
- **Layout (`helix-layout`)**: < 4 ms full pass for 1,000-box document (Phase 5+).
- **Frame pacing (`helix-gpu`)**: < 16.6 ms (60 fps) on representative static/scroll scenes (Phase 7+).

## How to Run the Phase 1 Benchmark

```powershell
cargo run --release --example core_bench -p helix-core
```

Future phases (starting Phase 2) will evaluate `criterion` for statistical regression benchmarks in `benchmarks/`.

## Measured Phase 1 Baseline

Executed on `2026-12-23` via `cargo run --release --example core_bench -p helix-core` (compile time: `1.90s`):

```text
Helix Engine Phase 1 Core Microbenchmark
========================================
arena insert+get+remove (each)           |    100000 ops |    1.310 ms |   13.10 ns/op |     76324225 ops/s
interner intern_ascii_lowercase          |    100000 ops |    6.199 ms |   61.99 ns/op |     16132675 ops/s
rect intersection                        |   1000000 ops |    2.307 ms |    2.31 ns/op |    433407013 ops/s
color from_hex                           |    100000 ops |    0.596 ms |    5.96 ns/op |    167841558 ops/s
```

*Notes:* Single-run `std::time::Instant` microbenchmark baseline without statistical outlier filtering; Phase 2 will introduce `criterion` for repeatable regression analysis. Notice `interner intern_ascii_lowercase` allocates a lowercase `String` on every mixed-case hit in the cycle—an obvious future candidate for a stack-buffered fast path if profiling in Phase 2 shows it on the HTML tokenizer hot path.

## Measured Phase 2 Baseline (`helix-html`)

Executed on `2026-12-23` via `cargo run --release --example html_bench -p helix-html` (compile time: `7.87s`):

```text
Helix Engine Phase 2 HTML Parser Benchmark (release)
====================================================
small_semantic         |     535 B x 5000 | tok:   18.1 MB/s | parse:   10.1 MB/s (  50.36 us/doc) | toks=60 nodes=39 atoms=19 diags=0
large_structured       |   98645 B x  100 | tok:   13.7 MB/s | parse:    8.2 MB/s (11505.02 us/doc) | toks=13033 nodes=8020 atoms=13 diags=0
entity_heavy           |   50041 B x  200 | tok:    5.7 MB/s | parse:    5.8 MB/s (8237.81 us/doc) | toks=1506 nodes=1005 atoms=4 diags=500
malformed_recovery     |   33000 B x  200 | tok:   11.0 MB/s | parse:    4.1 MB/s (7686.37 us/doc) | toks=9001 nodes=8004 atoms=11 diags=501
```

*Notes:* Honest first-pass baseline (prioritizing correctness, safety, and readability over premature tuning). Gap to the 50 MB/s future target is expected and traceable to char-by-char state dispatch, per-token `String` allocations, and binary-search entity scanning without a first-byte jump table. Profile-guided optimization is scheduled for Phase 13.
