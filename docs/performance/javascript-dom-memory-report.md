# Phase 10 JavaScript–DOM Memory Report

- **Date:** `2026-12-24`
- **Source:** `cargo run --release -p helix-js-runtime --example dom_js_bench`
- **Measurement Safety:** `#![forbid(unsafe_code)]` — zero custom `unsafe GlobalAlloc`. Measurements come directly from `JsRealm::memory_usage()` (QuickJS-NG `JS_ComputeMemoryUsage`) and `std::mem::size_of`.

## QuickJS-NG Heap Footprint (with Full Phase 10 Web IDL Bootstrap)

| Metric | Value | Notes |
|---|---:|---|
| `memory_used_size` (idle, after `web_bootstrap.js` + 100-node DOM) | **283,901 bytes** (~277.2 KiB) | Includes `Node`/`Element`/`Document`/`Event`/`Window`/`Location`/`Navigator`/`CSSStyleDeclaration`/`MutationObserver`/`Headers`/`Request`/`Response`/`AbortController` prototypes and private bridge |
| `memory_used_size` (after 17 benchmark suites) | **292,453 bytes** (~285.6 KiB) | Only +8.4 KiB net growth after creating/removing hundreds of nodes, events, timers, observers, and requests |
| `malloc_size` (after 17 benchmark suites) | **341,517 bytes** (~333.5 KiB) | Includes QuickJS allocator overhead |
| `obj_count` (after benchmarks) | **582** | Live JS objects (incl. built-ins & prototypes) |
| `str_count` (after benchmarks) | **80** | Interned JS strings |

## Comparison vs Phase 9 Minimal Realm
- Phase 9 minimal realm (`MinimalHostEnv` only): `idle_js_heap_bytes = 99,212 B` (~96.9 KiB).
- Phase 10 full DOM/Web API realm (`web_bootstrap.js`): `memory_used_size = 283,901 B` (~277.2 KiB).
- Incremental cost of the complete Phase 10 Web API surface: **+184,689 B (~180.4 KiB)** per document tab/realm — still roughly a third of a megabyte!

## Rust Host Struct Sizes (`std::mem::size_of`)

| Type | Size (bytes) |
|---|---:|
| `DomHostState` | **976 B** |
| `DocumentJsRuntime` | **584 B** |

## Lifetime & Leak Protection
- **Wrapper Caching:** JS `WeakRef` + `FinalizationRegistry` releases generational keys in `DomHostState::handles` when wrappers become unreachable — never pins dead DOM nodes indefinitely.
- **Document Disposal:** `DocumentJsRuntime::dispose()` clears `key_to_node`, `window_listeners`, `pending_navigation`, `computed_cache`, `author_stylesheets`, `timers`, `mutation_observers`, `fetches`, `pending_doc_writes`, and invalidates every handle in `HostObjectRegistry`.
- **Recycled Realms:** 50× rapid document create/query/dispose cycles pass cleanly in `phase10_fuzz_and_limits.rs`.
- **Note on RSS:** Process-wide OS RSS is not attributed solely to JS/DOM because `helix-runtime`/`helix-gpu`/`parley` share the same process in single-process mode (multi-process isolation is planned for Phase 11+).
