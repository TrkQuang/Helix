# Phase 13.3 — Memory Reclamation & Background Tab Report (Milestone 13.3.5)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.3-memory-engineering`  
**Raw Data:** `docs/phase-13.3/data/opt-abc-dev.json`, `.csv`, `opt-abc-lifecycle.txt`

---

## 1. Changes Implemented (`crates/helix-servo-shell/src/engine.rs`)

1. **8GB-tuned Servo `Preferences` (keeping `js_mem_gc_compacting_enabled = false` per Servo `#47577`):**
   - Thread pools: `layout_threads: 3 → 2`, `thread_pool_workers_max: 4 → 2`, `thread_pool_async_runtime_workers_max: 6 → 3`, `thread_pool_webrender_workers_max: 4 → 2`, `thread_pool_canvas_workers: 3 → 1`.
   - `SpiderMonkey` GC: `empty_chunk_count_min: 1 → 0`, `malloc_threshold_base_mb: 38 → 16`, `high_frequency_low_limit_mb: 100 → 32`, `high_frequency_high_limit_mb: 500 → 128`, `high_frequency_heap_growth_max: 300 → 150`, `low_frequency_heap_growth: 150 → 125`, `urgent_threshold_mb: 16 → 8`, `incremental_enabled: false → true`, `per_zone_enabled: false → true`.
   - Caches & history: `network_http_cache_size: 5000 → 500`, `session_history_max_length: 20 → 10`.
   - Unused subsystem disabled: `dom_webxr_enabled`, `dom_webxr_glwindow_enabled`, `dom_webxr_hands_enabled`, `dom_webxr_openxr_enabled` → `false`.
2. **Immediate background tab throttling:** `open_tab(raw_url, false)` now immediately calls `wv.hide()` and `wv.set_focused(false)` so background tabs start in Servo's throttled state (timers/network remain functional).
3. **Explicit reclamation path:** `close_tab` spins `servo.spin_event_loop()` immediately after dropping the `WebView`, and when `self.webviews.is_empty()` invokes `ServoShell::reclaim_memory()` (which calls `servo.network_manager().clear_cache()` and shrinks empty shell maps).

---

## 2. Measured Impact (Opt-A+B+C vs Opt-A vs Baseline)

| Metric | Phase 13.2 Baseline | Opt-A Only | **Opt-A+B+C (Dev)** |
|---|---:|---:|---:|
| `A_cold_blank` `Private` / `WS Private` | 115.29 / 50.33 MB | 115.71 / 49.43 MB | **104.52 / 41.82 MB** |
| `F_images_20png_local` `Private` / `WS Private` | 231.00 / 85.68 MB | 281.49 / 140.44 MB | **212.11 / 64.96 MB** |
| `lifecycle_open_all` (10 tabs) `Private` / `WS Private` | 408.21 / 161.59 MB | 281.40 / 86.12 MB | **277.28 / 83.63 MB** |
| `lifecycle_open_all` OS Threads | 293 | 93 | **83 (−71.7%)** |
| `lifecycle_closed_all_15s` OS Threads / Handles | 52 / 860 | 52 / 861 | **47 / 840** |
| `lifecycle_closed_all_15s` Browser `Private` | 178.07 MB | 186.37 MB | 186.89 MB |
| **Scenario G (10 tabs, 9 bg, 60s idle CPU)** | — | — | **`0.03%` CPU (`0.016s / 52s`), `287.53 MB` Private, `4` procs** |

### Honest Limitation
Servo `0.9.0` does not expose a public `force_gc()` or `trigger_memory_pressure()` API to the embedder, and `jemalloc`/SpiderMonkey retains committed arena pages in the Browser process after heavy allocations (~186.89 MB vs 104.52 MB cold blank). We did **not** enable `expose_servointernals_globally` in production for security reasons.
