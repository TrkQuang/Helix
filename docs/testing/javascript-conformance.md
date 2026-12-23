# JavaScript Conformance, Security & Fuzzing Report (Phase 9)

- **Date**: `2026-12-23`
- **Engine**: QuickJS-NG via `rquickjs = "0.15.0"` (strictly isolated in `crates/helix-js`)
- **Unsafe Code Policy**: `#![forbid(unsafe_code)]` across all Helix crates
- **Toolchain**: `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`), WinLibs `gcc 16.2.0`

## 1. Vendored Official TC39 Test262 Subset

- **Upstream**: `https://github.com/tc39/test262`
- **Commit**: `3bdf15a6e251c469fea90cc613486b84272785a7`
- **License**: BSD-3-Clause
- **Access Date**: `2026-12-23`
- **Fixtures**: `45` unmodified `.js` files across `language/statements/{let,const,class}`, `language/expressions/{arrow-function,template-literal}`, and `built-ins/{Promise/resolve,Array/prototype/map,Object/defineProperty,JSON/parse,Map/prototype/set,Set/prototype/add,Symbol,BigInt,RegExp/prototype/test,TypedArray}`.
- **Harness**: `crates/helix-js/tests/test262_conformance.rs`

| Total | Pass | Fail | Skip |
| ---: | ---: | ---: | ---: |
| **45** | **42** | **0** | **3** |

### Skipped Tests (Never Counted as Pass)
- `test/built-ins/TypedArray/invoked.js` — harness include `testTypedArray.js` unavailable
- `test/built-ins/TypedArray/length.js` — harness include `testTypedArray.js` unavailable
- `test/built-ins/TypedArray/name.js` — harness include `testTypedArray.js` unavailable

### Real Bug Caught by Test262 & Fixed
- On the first run, `test/built-ins/Symbol/auto-boxing-non-strict.js` failed with `TypeError: not an object` because `rquickjs::EvalOptions::default()` defaults to **`strict: true`**, whereas HTML classic `<script>` elements default to non-strict (sloppy) mode unless `"use strict";` is declared.
- Fixed in `crates/helix-js/src/engine.rs` by explicitly setting `opts.strict = false;` for classic scripts. All 42 runnable Test262 tests immediately passed (`0` failures, `0.05 s`).

Helix does **not** claim full ECMAScript / full Test262 conformance from this 45-file subset.

## 2. Resource Limits (`JsRuntimeLimits`)

All **10/10** limits verified in `crates/helix-js-runtime/tests/fuzz_and_security.rs`:
- **Hard**: `max_heap_bytes`, `max_stack_bytes`, `max_script_bytes`, `max_pending_jobs`, `max_host_handles`, `max_scripts_per_document`, `max_execution_nesting`, `max_output_bytes`.
- **Soft (preemptive checkpoint)**: `max_execution_ms`, `max_microtask_queue_size`.
- **Telemetry-only**: `memory_usage()` exact QuickJS allocator counters.

## 3. Security & Fuzzing Results

- **Infinite loops**: `while (true) {}`, `for (;;) {}`, and `try { while (true) {} } catch (e) {}` — all preempted cleanly with `JsErrorKind::Timeout`.
- **Unbounded Promise microtask chain** (`function spin() { Promise.resolve().then(spin); } spin();`) — preempted cleanly without hanging the host thread.
- **Heap OOM** (`'z'.repeat(1024)` loop under 2 MiB heap) — stopped cleanly with `MemoryLimitExceeded` (or `Timeout`).
- **Deep recursion** (`f(n+1)+1` under 128 KiB stack) — stopped cleanly with `StackOverflow`.
- **Cross-thread cancellation** (`AtomicBool` from watchdog thread) — stopped cleanly with `Cancelled`.
- **220 deterministic malformed JS fuzz cases** (unclosed delimiters, invalid escapes, circular `console.log`, broken `JSON.parse`, revoked `Proxy`, `new Array(1e12)`, `BigInt` mix error) — **220/220** zero panics.
- **50× repeated `DocumentJsRuntime` create/dispose cycles** — zero leaks, stale `HostHandle` lookups rejected cleanly with `Disposed`.
- **Script loading race & navigation isolation** (`crates/helix-runtime/tests/js_integration.rs`) — stale slow script discarded after 10 sequential navigations, `type="module"` never executed as classic, remote → `file://` script blocked.
