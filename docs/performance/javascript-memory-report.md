# JavaScript Memory Report (Phase 9)

- **Date**: `2026-12-23`
- **Engine**: QuickJS-NG (`rquickjs 0.15.0`, libc allocator — `rust-alloc` disabled)
- **Host**: `12th Gen Intel Core i5-12500H`, `7.63 GB RAM`, Windows (`stable-x86_64-pc-windows-gnu`, `rustc 1.100.1`, WinLibs `gcc 16.2.0`)
- **Command**: `cargo run --release -p helix-js-runtime --example js_bench`

## 1. Memory Domain Separation

Helix strictly separates five distinct memory domains and never conflates them:

| Domain | How Measured in Helix | Notes |
|---|---|---|
| **JavaScript VM Heap** | Exact `JsRealm::memory_usage()` (`JSMemoryUsage` from QuickJS-NG) | Tracks live JS objects, strings, atoms, bytecode, arrays |
| **Native Rust Heap** | Compile-time `size_of` + bounded arena/buffer tracking (`ConsoleBuffer::used_bytes`, `HostObjectRegistry::live_count`) | Custom `GlobalAlloc` counting omitted under `#![forbid(unsafe_code)]` |
| **Browser Runtime Memory** | `BoxTree`, `FragmentTree`, `DisplayList`, `SessionHistory`, `NetworkLimits` | Tracked independently in Phases 4–8 |
| **Shared Memory** | None introduced in Phase 9 | Multi-process IPC awaits Phase 11+ |
| **GPU Memory** | `GpuMemoryBudget` in `helix-gpu` (`driver_reported_memory_bytes == None`) | Separate from JS realms |

## 2. Exact Measured QuickJS-NG Heap Profile (`--release`)

| State | `memory_used_size` | `malloc_size` | Live `objs` | Live `strs` |
| --- | ---: | ---: | ---: | ---: |
| Idle realm (with `MinimalHostEnv` + `console`) | **`99,212 B` (~96.9 KiB)** | `110,440 B` | `193` | `1` |
| Peak after allocating 5,000 `{ id, name }` objects | `940,308 B` (~918.3 KiB) | — | `5,196` | — |
| Post-drop + `run_gc()` (`14.30 µs`) | `111,199 B` (~108.6 KiB) | — | `195` | — |
| Delta across 20× `DocumentJsRuntime` create/exec/dispose | **`0 B`** | — | — | — |

- `std::mem::size_of::<JsValue>()` = **`32 B`**
- `std::mem::size_of::<JsMemoryUsage>()` = **`72 B`**

## 3. Honest Comparison Caveat

Helix does **not** claim lower total browser RAM than Chromium from isolated JS-realm microbenchmarks. Full multi-tab real-world web comparisons require DOM/Web APIs (Phase 10+), HTTP/2/caching/image decoding, and identical live-site workloads.
