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

## Measured Phase 3 Baseline (`helix-dom` & `helix-events`)

Executed on `2026-12-23` via `cargo run --release --example dom_bench -p helix-dom` (compile time: `6.73s`):

```text
Helix Engine Phase 3 DOM & Events Benchmark (release)
=====================================================
dom_create_append        |  100000 nodes |  19.985 ms | 199.86 ns/node | node_size=144 B
dom_preorder_traversal   |  100001 nodes |   2.464 ms |  24.64 ns/node | O(1) extra space
dom_mutation_cycle       |   20000 cycles|   8.242 ms | 412.08 ns/cycle (create+insert+clone+replace+remove)
event_dispatch_10deep    |   50000 evts  | 531.392 ms | 10627.85 ns/evt  | fired=1000000
dom_parse_html_large     |   98645 B x 100 |   13.1 MB/s | 7178.04 us/doc | nodes/doc=8020
```

*Architectural comparison:* Parsing the identical 98,645 B structured HTML document (8,020 nodes) directly into `helix_dom::Document` (intrusive sibling links, zero per-node child `Vec`) achieved **13.1 MB/s (7,178.04 us/doc)** vs **8.2 MB/s (11,505.02 us/doc)** with Phase 2 `HtmlDocument` (`Vec<NodeId>` per node) — a **+59.8% throughput gain** from eliminating per-node child allocations.

## Measured Phase 4 Baseline (`helix-css` & `helix-style`)

Executed on `2026-12-23` in `--release` profile (same host: 12th Gen Intel Core i5-12500H, 7.63 GB RAM, Windows PowerShell 5.1, `rustc 1.100.1` `stable-x86_64-pc-windows-gnu`).

### `helix-css` Parser Benchmark (`cargo run --release --example css_bench -p helix-css`)

```text
Helix Engine Phase 4 CSS Parser Benchmark (release)
===================================================
1_small_stylesheet         |    104 B x 5000 |  13.57 MB/s |     7.31 us/op |       7310 ns/op | rules=2 diags=0
2_large_stylesheet         |  66180 B x  100 |   8.73 MB/s |  7231.86 us/op |    7231865 ns/op | rules=400 diags=0
3_selector_heavy           |  29280 B x  150 |   6.28 MB/s |  4449.95 us/op |    4449952 ns/op | rules=250 diags=0
4_declaration_heavy        |  20402 B x  300 |  10.59 MB/s |  1837.71 us/op |    1837712 ns/op | rules=1 diags=0
5_deeply_nested_css        |    191 B x 2000 |  13.18 MB/s |    13.82 us/op |      13824 ns/op | rules=1 diags=0
10_malformed_recovery      |   4560 B x  500 |  22.85 MB/s |   190.28 us/op |     190280 ns/op | rules=1 diags=3

Struct footprints (std::mem::size_of):
  Token           : 80 B
  ComponentValue  : 80 B
  ComplexSelector : 48 B
  Declaration     : 72 B
```

### `helix-style` Style Computation Benchmark (`cargo run --release --example style_bench -p helix-style`)

```text
Helix Engine Phase 4 Style Computation Benchmark (release)
==========================================================
6_custom_properties          |   30 iters |  3750.02 us/doc |     3456 ns/elem | elems=1085 cands=3170 bloom_rej=0 matched=2086 rc_share=52.0%
7a_matching_bloom_OFF        |   25 iters | 42089.60 us/doc |    38792 ns/elem | elems=1085 cands=63171 bloom_rej=0 matched=2327 rc_share=96.1%
7b_matching_bloom_ON         |   25 iters |  5727.50 us/doc |     5279 ns/elem | elems=1085 cands=63171 bloom_rej=59202 matched=2327 rc_share=96.1%
8_full_doc_style             |   25 iters |  5874.81 us/doc |     5415 ns/elem | elems=1085 cands=63171 bloom_rej=59202 matched=2327 rc_share=96.1%
9_repeated_style_100x        |  100 iters |  5687.66 us/doc |     5242 ns/elem | elems=1085 cands=63171 bloom_rej=59202 matched=2327 rc_share=96.1%

Struct footprints (std::mem::size_of):
  ComputedStyle   : 176 B
  InheritedStyle  : 56 B
  ResetStyle      : 164 B
```

*Key measured findings:*
- **Ancestor Bloom Filter impact**: On the 1,085-element document with 153 selector rules, enabling the 64-slot counting `AncestorBloomFilter` rejected **59,202 / 63,171 (93.7%)** descendant candidate rules in O(1), cutting document style time from **42.09 ms → 5.73 ms (7.35× faster)**.
- **`Rc<InheritedStyle>` sharing**: **96.1%** of elements reused their parent's immutable 56-byte `InheritedStyle` struct with zero allocation (52.0% on the variable-heavy workload).
- **Memory instrumentation limit**: Exact heap allocation hook counting requires an `unsafe GlobalAlloc` wrapper, which is disallowed by `#![forbid(unsafe_code)]`. No allocation counts are fabricated.

## Measured Phase 5 Baseline (`helix-layout`)

Executed on `2026-12-23` via `cargo run --release --example layout_bench -p helix-layout` (same host: 12th Gen Intel Core i5-12500H, 7.63 GB RAM, Windows PowerShell 5.1, `rustc 1.100.1` `stable-x86_64-pc-windows-gnu`, compile time `17.73s`):

```text
=== Helix Engine Phase 5 Layout Benchmark (release) ===
Viewport: 1280x720
size_of: LayoutBox=312 B, Fragment=232 B, BoxGeometry=64 B, IntrinsicSizes=8 B
Note: GlobalAlloc heap hook omitted (#![forbid(unsafe_code)]).

1. small_block_page          avg=    33.9 us | boxes=  18 ( 530297/s) | frags=  36 (1060594/s) | lines=  6 runs= 18 | btree=  5616 B ftree=  8352 B peak_tmp=     0 B | intr=0/0
2. nested_1000_box_doc       avg=  2330.4 us | boxes=1243 ( 533383/s) | frags=2043 ( 876670/s) | lines=400 runs=1200 | btree=387816 B ftree=473976 B peak_tmp=     0 B | intr=0/0
3. text_wrapping_paragraphs  avg=  1793.8 us | boxes= 123 (  68568/s) | frags=1707 ( 951587/s) | lines=144 runs=1536 | btree= 38376 B ftree=396024 B peak_tmp=     0 B | intr=0/0
4. flex_dashboard            avg=  1223.8 us | boxes= 375 ( 306430/s) | frags= 663 ( 541767/s) | lines=144 runs=288 | btree=117000 B ftree=153816 B peak_tmp= 11904 B | intr=216/372
5. positioned_and_overflow   avg=   396.4 us | boxes= 205 ( 517146/s) | frags= 366 ( 923294/s) | lines= 81 runs=161 | btree= 63960 B ftree= 84912 B peak_tmp=  2624 B | intr=0/82

6. incremental_relayout (clean) avg=  528.4 us | recalc=0 reused=2043 | ftree=473976 B
6. incremental_relayout (dirty) avg= 1664.9 us | recalc=443 reused=0 | peak_tmp=0 B
```

*Key measured findings:*
- **1,000-box target exceeded**: Full layout of `nested_1000_box_doc` (1,243 boxes / 2,043 fragments) completed in **2.33 ms**, well under the `< 4 ms` future target recorded above.
- **Clean incremental reuse**: `relayout_incremental` on an unchanged viewport reused all 2,043 fragments with `recalc=0` in **528.4 us** (**4.41× faster** than full `layout_document`).
- **Intrinsic cache effectiveness**: On the wrapping nested `flex_dashboard`, `IntrinsicCache` achieved **216 hits / 372 misses** within `11,904 B` tracked peak temporary memory.
- **Memory footprint**: Arena-backed `BoxTree` + `FragmentTree` for 1,243 boxes / 2,043 fragments occupy **~842 KiB** combined (`387,816 B + 473,976 B`, contiguous arrays without per-node child `Vec` or `Rc<RefCell>` scatter). Exact heap allocation counts are omitted under `#![forbid(unsafe_code)]`.

## Measured Phase 6 Baseline (`helix-paint`)

Executed on `2026-12-23` via `cargo run --release --example paint_bench -p helix-paint` (same host: 12th Gen Intel Core i5-12500H, 7.63 GB RAM, Windows PowerShell 5.1, `rustc 1.100.1` `stable-x86_64-pc-windows-gnu`, compile time `17.53s`):

```text
=== Helix Engine Phase 6 Paint & Rasterization Benchmark (release) ===
size_of: DisplayItem=128 B, PixelBuffer=32 B, TextPaintRun=88 B
Note: GlobalAlloc heap hook omitted (#![forbid(unsafe_code)]).

stage_stacking_tree        :     1.15 us/op
stage_display_list_build   :     2.86 us/op
stage_clip_processing_8x   :     0.34 us/op
stage_alpha_blend_1m       :    40.82 ms
stage_raster_rect_round    :  1888.77 us/op (400x300 fixed)
stage_text_parley_swash    :    99.84 us/op (warm glyph cache)
stage_png_encode_400x300   :  1376.61 us/op (2020 B)

--- Full HTML -> DOM -> Style -> Layout -> Paint -> Raster -> PNG ---
1_small_page                6.52 ms |   18.4 Mpx/s | items=  7 | dl=  1053 B fb= 480000 B tmp=     0 B png=  5218 B
2_nested_blocks            29.71 ms |   10.3 Mpx/s | items=401 | dl= 60038 B fb=1228800 B tmp=     0 B png= 14952 B
3_text_heavy               70.00 ms |    4.4 Mpx/s | items=721 | dl=119658 B fb=1228800 B tmp=     0 B png= 65073 B
4_flex_dashboard           37.58 ms |   10.2 Mpx/s | items=193 | dl= 29957 B fb=1536000 B tmp=     0 B png= 29772 B
5_positioning_heavy         5.85 ms |   26.3 Mpx/s | items= 61 | dl=  7808 B fb= 614400 B tmp=     0 B png=  3418 B
6_large_surface_720p       57.50 ms |   16.0 Mpx/s | items=  3 | dl=   384 B fb=3686400 B tmp=     0 B png=  6492 B
7_nested_clipping          32.13 ms |    3.7 Mpx/s | items=626 | dl= 80128 B fb= 480000 B tmp=     0 B png=  1745 B
8_mixed_bg_and_borders     36.12 ms |    6.4 Mpx/s | items= 61 | dl=  7808 B fb= 921600 B tmp=     0 B png=  8332 B
```

*Notes:* First-pass correctness-focused CPU software baseline (zero SIMD, single-threaded). `tmp` reflects peak per-frame offscreen opacity layer scratch bytes; persistent glyph-cache memory is tracked on `ParleyTextShaper::cached_glyph_bytes()`. Heap allocation counts are omitted under `#![forbid(unsafe_code)]`.
