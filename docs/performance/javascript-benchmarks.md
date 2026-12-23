# JavaScript Performance Benchmarks (Phase 9)

- **Date**: `2026-12-23`
- **Engine**: QuickJS-NG (`rquickjs 0.15.0`, `default-features = false, features = ["std", "array-buffer"]`, **no `rust-alloc`**)
- **Host**: `12th Gen Intel Core i5-12500H`, `7.63 GB RAM`, Windows (`stable-x86_64-pc-windows-gnu`, `rustc 1.100.1`, WinLibs `gcc 16.2.0`)
- **Command**: `cargo run --release -p helix-js-runtime --example js_bench`
- **Profile**: `--release`

## Exact Measured Results

| # | Workload | Measured Result | Notes |
| -: | --- | ---: | --- |
| 01 | `engine_init` (cold `JsRealm::new` + `dispose`, avg 20) | **`239.44 µs`** | Sub-millisecond cold startup |
| 02 | `first_script` (`1 + 2 * 3`) | **`137.30 µs`** | First compile + eval on fresh realm |
| 03 | `repeated_short_script` (avg 500) | **`5.66 µs`** | Arrow function eval in global scope |
| 04 | `long_script_3kb` (`3,636 B`, avg 50) | **`141.77 µs`** | ~25.6 MB/s compile+exec |
| 05 | `compile_syntax_check` (`3,636 B`, avg 100) | **`206.07 µs`** | `new Function(...)` syntax validation |
| 06 | `host_fn_10k_calls` (JS → Rust → JS) | **`2.59 ms`** (`0.26 µs/call`) | 10,000 crossed host calls |
| 07 | `alloc_5k_objects` (`{ id, name }`) | **`2.15 ms`** | Peak JS heap `940,308 B`, `objs=5,196` |
| 08 | `gc_reclaim` (`run_gc()` after drop) | **`14.30 µs`** | Reclaimed to `111,199 B`, `objs=195` |
| 09 | `promise_enqueue_2k` | **`2.26 ms`** | 2,000 `Promise.resolve().then(...)` |
| 10 | `microtask_drain_2k` | **`0.46 ms`** | Full checkpoint drain of 2,000 jobs |
| 11 | `doc_context_create` (avg 25, w/ `MinimalHostEnv`) | **`136.59 µs`** | Per-navigation realm creation |
| 12 | `doc_context_dispose` (avg 25) | **`37.74 µs`** | Handle invalidation + teardown |
| 13 | `repeated_nav_20x_heap_delta` | **`0 bytes`** | Zero JS heap leak across 20 cycles |
| 14 | `idle_js_heap_bytes` | **`99,212 B`** | `malloc=110,440 B`, `objs=193`, `strs=1` |

*Notes:* QuickJS-NG is a compact bytecode interpreter (no optimizing JIT). Numbers measure single-threaded Phase 9 baseline execution on the host above and are **not** claimed to beat JIT engines like V8 on long-running compute loops.
