# Phase 10 DOM–JavaScript Release Benchmarks

- **Date:** `2026-12-24`
- **Command:** `cargo run --release -p helix-js-runtime --example dom_js_bench`
- **Hardware / Toolchain:** `12th Gen Intel Core i5-12500H`, `7.63 GB RAM`, `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`), WinLibs `gcc 16.2.0`
- **Build Profile:** `--release` (`rquickjs 0.15.0` / QuickJS-NG, `#![forbid(unsafe_code)]`)

## Measured Results (17 Categories)

| # | Benchmark | Iterations | Total (ms) | Per Op (µs) |
|---:|---|---:|---:|---:|
| 1 | `wrapper_creation` | 200 | 1.028 | 5.14 |
| 2 | `wrapper_identity_cache_hit` | 500 | 0.728 | 1.46 |
| 3 | `getElementById` | 500 | 4.053 | 8.11 |
| 4 | `querySelector` (`#root .item`) | 200 | 1.202 | 6.01 |
| 5 | `querySelectorAll` (`.item`, 100 nodes) | 100 | 12.650 | 126.50 |
| 6 | `createElement` + `appendChild` | 200 | 1.403 | 7.02 |
| 7 | `removeChild` | 200 | 2.064 | 10.32 |
| 8 | `setAttribute` | 500 | 0.694 | 1.39 |
| 9 | `classList.add` + `classList.remove` | 500 | 9.017 | 18.03 |
| 10 | `innerHTML` parse + replace | 50 | 0.452 | 9.04 |
| 11 | `dispatchEvent` bubble chain | 300 | 9.893 | 32.98 |
| 12 | `element.style.setProperty` | 300 | 1.796 | 5.99 |
| 13 | `getComputedStyle` (cached) | 200 | 1.501 | 7.50 |
| 14 | `setTimeout` schedule | 100 | 0.161 | 1.61 |
| 14b | `setTimeout` fire (`poll_due_timers`) | 100 | 0.144 | 1.44 |
| 15 | `MutationObserver` record delivery | 100 | 0.626 | 6.26 |
| 16 | `fetch` `Headers` + `Request` init | 200 | 1.230 | 6.15 |
| 17 | `document` + JS realm create/query/dispose | 20 | 64.355 | 3,217.73 |

## Observations
- **`wrapper_identity_cache_hit` (1.46 µs/op)** vs **`wrapper_creation` (5.14 µs/op)**: the `WeakRef` wrapper cache delivers a **3.5×** speedup while preserving exact JS object identity (`===`).
- **Mutation & scheduling primitives** (`setAttribute` 1.39 µs, `setTimeout` schedule 1.61 µs / fire 1.44 µs) remain in the single-digit microsecond range in pure safe Rust bridge code.
- **Optimization targets for Phase 13**:
  - `querySelectorAll` (126.50 µs/op on 100 elements) currently constructs JS wrapper descriptors for all matches and traverses without an ID/class index on the DOM side.
  - `classList.add + remove` (18.03 µs/op) reparses and reserializes the whitespace token list on each call.
  - `document_create_dispose` (3.22 ms/op) is dominated by evaluating `web_bootstrap.js` (~1,010 lines) per fresh realm; QuickJS bytecode precompilation (`bincode`/bytecode snapshot) can cut realm startup latency substantially.

*No external browser comparison numbers are claimed because no cross-browser benchmark harness was executed on this host.*
