# JavaScript Engine Comparison (Phase 9 Selection)

- **Access Date**: `2026-12-23`
- **Sources**:
  - `crates.io` metadata (`cargo info`) for `boa_engine 0.22.0`, `rquickjs 0.15.0` / `rquickjs-sys 0.15.0`, and `v8 158.1.0`
  - Boa docs (`https://boajs.dev/`, `https://docs.rs/boa_engine/`), `rquickjs` docs (`https://docs.rs/rquickjs/`), `rquickjs-sys` docs (`https://docs.rs/rquickjs-sys/`), `rusty_v8` (`https://github.com/denoland/rusty_v8`)
  - QuickJS-NG (`https://github.com/quickjs-ng/quickjs`)

## 20-Criteria Evaluation Matrix

| # | Criterion | QuickJS-NG (`rquickjs 0.15.0`) | Boa (`boa_engine 0.22.0`) | V8 (`v8 158.1.0`) |
|---|---|---|---|---|
| 1 | **ECMAScript Compatibility** | Very high (~98% core Test262; ES2023/ES2024+, BigInt, Promise, Proxy, Modules, TypedArray) | High (~94–96.6% Test262; Temporal, strong spec focus) | Industry reference (~100% Test262) |
| 2 | **Rust Interoperability** | High-level safe Rust wrapper (`rquickjs`), `Function`, `Object`, `FromJs`/`IntoJs` | Pure Rust native types & traits | Safe wrappers over complex C++ handles/scopes (`HandleScope`) |
| 3 | **Memory Consumption** | **Tiny** (~200–500 KB baseline per realm; predictable refcount + cycle collector) | Moderate (tracing GC `boa_gc` + ICU/Temporal data tables) | **Heavy** (tens of MB RSS per Isolate) |
| 4 | **Startup Latency** | **Sub-millisecond** (~200–300 µs cold context init) | Fast–moderate (bytecode compiler + tracing GC init) | Slow (tens–hundreds ms cold Isolate without snapshots) |
| 5 | **Execution Performance** | Fast bytecode interpreter (strong for typical DOM/UI scripts, no JIT) | Slower-to-moderate register VM (no JIT, improving) | **Fastest** (multi-tier Ignition/Maglev/TurboFan JIT) |
| 6 | **Garbage Collection** | Deterministic reference counting + cycle collector | Tracing mark-sweep GC (`boa_gc`) | Generational, concurrent, moving GC + `cppgc` |
| 7 | **Promise Support** | Native built-in Promise + job queue (`is_job_pending`, `execute_pending_job`) | Native Promise + `JobExecutor` trait | Native Promise + Microtask queue |
| 8 | **Microtask Support** | Explicit drain control & unhandled rejection tracker | Explicit `JobExecutor::run_jobs` | Explicit `perform_microtask_checkpoint` |
| 9 | **Module Support** | Native ES modules (resolver/loader hooks available) | Native module loader hooks | Native ES modules |
| 10 | **Interruptibility** | **True periodic VM callback (`set_interrupt_handler`)** — supports timeout & cross-thread `AtomicBool` cancel, uncatchable | **Limited**: `set_loop_iteration_limit` counter only (no wall-clock or external cancel callback) | `V8::TerminateExecution` from watchdog thread |
| 11 | **Execution Limits** | **Hard** `set_memory_limit` (libc alloc) + **hard** `set_max_stack_size` + exact `memory_usage()` | Loop/recursion caps; **no hard JS heap memory cap** in `boa_gc` | `ResourceConstraints` heap limits |
| 12 | **Embedding Complexity** | Low (single crate `rquickjs` + tiny C core compiled by `cc`) | Low (pure Cargo) | Very high (prebuilt static blob or GN/Ninja + libcxx) |
| 13 | **Security Posture** | C core (memory-safety caveat vs Rust), offset by **hard heap/stack/interrupt caps** + strict Helix host boundary | Pure Rust memory safety, weaker DoS heap/time containment | Battle-tested C++ sandbox, huge attack surface (~600k+ LOC) |
| 14 | **Cross-Platform** | Linux, macOS, Windows MSVC & **Windows GNU (prebuilt bindings)** | Linux, macOS, Windows MSVC & GNU | Linux, macOS, Windows MSVC (**no official GNU**) |
| 15 | **License** | `MIT` (`rquickjs`, `rquickjs-sys`, QuickJS-NG) | `Unlicense OR MIT` | `MIT` (`v8` crate) / BSD-3 (`libv8`) |
| 16 | **Maintenance** | Active (`v0.15.0`, late Nov 2026, active QuickJS-NG fork) | Active (`v0.22.0`) | Active (`v158.1.0`, Deno) |
| 17 | **Dependency Footprint** | Very small (`rquickjs-core`, `rquickjs-sys`, zero extra async/ICU bloat) | Large (`temporal_rs`, `icu_calendar`, `timezone_provider`, `float16`, `xsum`) | Huge (30–50+ MB static V8 blob) |
| 18 | **Build Complexity** | Fast C compile via WinLibs `gcc 16.2.0`; no `bindgen`/`clang` needed | Heavy Rust compile (many crates) | Fails on `x86_64-pc-windows-gnu` |
| 19 | **Windows GNU (`rustc 1.100.1` / GCC 16.2)** | **Prebuilt bindings for `x86_64-pc-windows-gnu`** | Supported | **Blocked / unsupported** |
| 20 | **Long-Term Maintainability** | Isolated behind `helix-js` so Helix can swap engines or grow its own VM later | Clean Rust codebase; easy to revisit if heap limits & interrupts land | High upgrade churn (major version every 4 weeks) |

## Decision

**Selected Engine**: **QuickJS-NG via `rquickjs = "0.15"`** (`default-features = false, features = ["std", "array-buffer"]`, **without** `rust-alloc`), strictly isolated inside `crates/helix-js`.

### Why Chosen
- Meets Helix's core memory efficiency goal (KB-scale per document realm vs tens of MB for V8).
- Provides **real hard execution limits**: `set_memory_limit`, `set_max_stack_size`, exact `memory_usage()`, and a **true preemptive VM interrupt callback** (`set_interrupt_handler`) for both wall-clock timeout and cross-thread navigation cancellation.
- First-class `x86_64-pc-windows-gnu` support with prebuilt bindings (zero `clang`/`bindgen` required).
- Native ES2023+ built-ins, Promise job queue, unhandled rejection tracking, and tiny MIT-licensed footprint.

### Why Others Rejected (for Phase 9)
- **`boa_engine 0.22.0`**: Missing hard JS heap ceiling in `boa_gc` and missing wall-clock / external `AtomicBool` interrupt callback, plus heavy default ICU/Temporal dependency graph. Note: Boa remains a strong future pure-Rust alternative once those hard limits exist — `helix-js` abstracts the engine so swapping remains possible.
- **`v8 158.1.0`**: Does not officially build on `x86_64-pc-windows-gnu` (MSVC-only), adds 30–50+ MB binary weight, and conflicts with Helix's low-RAM browser target.
