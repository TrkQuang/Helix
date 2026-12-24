# Phase 13.3 — Memory Bottleneck Analysis (Milestone 13.3.3)

**Date:** 2026-12-24  
**Evidence Basis:** `docs/phase-13.3/BASELINE-BENCHMARK-REPORT.md`, `docs/phase-13.3/MEMORY-ARCHITECTURE-AUDIT.md`, `baseline-phase13.2.json`, `baseline-lifecycle.txt`, `baseline-scenario-d.json`

---

## Ranked Bottlenecks

### B1 — No Same-Site (`eTLD+1`) Process Reuse Across Tabs (CRITICAL)
- **Evidence:** `C_10tab_same_site` spawns **11 processes** (`10` separate `AppContainer` renderers, `3,647` handles, `293` threads, `358.27 MB` Private / `157.05 MB` Private WS) even though **all 10 tabs belong to `example.com`**. `C_10tab_3origins` likewise spawns `11` processes instead of `4` (`1` Browser + `3` origins).
- **Root Cause:** `servo-constellation-0.9.0/constellation.rs:885-990` stores `event_loops: HashMap<Host, Weak<EventLoop>>` per `BrowsingContextGroup` (one group per top-level `WebView`).
- **Estimated Impact:** **−40% to −55% total renderer processes & −25% to −40% Private Bytes / Private WS** on same-site and 3-origin workloads (`11 → 2` procs on same-site, `11 → 4` procs on 3-origin).
- **Proposed Fix:** Add `site_event_loops: HashMap<(bool, Host), Weak<EventLoop>>` scoped strictly by `(is_private, eTLD+1 Host)`. **Never** merge unrelated origins or private/public sessions.
- **Security Impact:** **NONE** (cross-origin Site Isolation and AppContainer boundaries stay 100% intact).
- **Compatibility Impact:** Low (same-eTLD+1 scripts already share event loops inside a `BrowsingContextGroup` per HTML spec).
- **Implementation Cost:** Low (~30 lines in `servo-constellation-0.9.0` patch).

### B2 — Unoptimized `dev` (`debug=0`) 176.61 MB Executable (HIGH)
- **Evidence:** `helix-servo.exe` is **`185,191,936` bytes (`176.61 MB`)** unoptimized dev build, mapped into Browser + every renderer process, inflating `max_ws_shared_bytes` (`~65 MB`), cold startup (`~782–835 ms`), and code/data overhead.
- **Root Cause:** No `[profile.release]` optimization build benchmarked yet in Phase 13.2.
- **Estimated Impact:** **−60% to −75% executable size**, faster startup/navigation, lower resident shared & private pages.
- **Security Impact:** None (keeps `panic = "unwind"` for Servo panic hooks, all runtime mitigations unchanged).
- **Compatibility Impact:** None.
- **Implementation Cost:** Low.

### B3 — Un-tuned Desktop Servo `Preferences` (HIGH)
- **Evidence:** `servo-config-0.9.0/prefs.rs` defaults to `network_http_cache_size = 5000`, `session_history_max_length = 20`, `layout_threads = 3`, `thread_pool_workers_max = 4`, `thread_pool_async_runtime_workers_max = 6`, `thread_pool_webrender_workers_max = 4`, `thread_pool_canvas_workers = 3`, `SpiderMonkey` `js_mem_gc_high_frequency_high_limit_mb = 500`, `empty_chunk_count_min = 1`, `incremental = false`, `per_zone = false`, and WebXR enabled. Scenario H shows `+62.78 MB` Browser Private retention after closing all 10 tabs.
- **Estimated Impact:** Lower thread stack overhead per process (`293` threads at 10 tabs!), tighter JS heap ceilings, smaller in-memory HTTP cache.
- **Security Impact:** None.
- **Compatibility Impact:** Low (keep `js_mem_gc_compacting_enabled = false` per Servo `#47577`; test `incremental` & `per_zone` carefully!).
- **Implementation Cost:** Low.

### B4 — Background Tabs Opened Unthrottled + Delayed Idle Reclamation (MEDIUM)
- **Evidence:** `engine.rs::open_tab(url, false)` only calls `sync_active_webview_visibility()` when `activate == true`, leaving newly opened background tabs unthrottled. `close_tab` drops `WebView` without spinning the event loop or clearing HTTP cache when idle.
- **Estimated Impact:** Lower background CPU/paint churn and faster memory drop on Scenario H (`lifecycle_closed_all_15s`).
- **Security Impact:** None.
- **Compatibility Impact:** None (standard `WebView::hide()` throttling; timers/network keep working).
- **Implementation Cost:** Low.

### B5 — Helix Shell Retention (`last_rgba`/`last_composite`, `destroyed_tabs`, `pending_events`) (LOW–MEDIUM)
- **Evidence:** `window.rs` retains ~7.8 MB of RGBA framebuffers at 1280×760 even when minimized or showing `helix://newtab`. `DelegateState::destroyed_tabs` grows unbounded over long sessions; `pending_events` is uncapped.
- **Estimated Impact:** **~4–8 MB** saved when idle/minimized/newtab; prevents unbounded leak in multi-hour sessions.
- **Security Impact:** None.
- **Compatibility Impact:** None.
- **Implementation Cost:** Low.

### B6 — Heavy Website `256 MB` Job Limit Spike (OBSERVED, DO NOT WEAKEN)
- **Evidence:** Scenario D logged `image-0.25.10` `TryReserveError { size: 2718720 }` inside 1 renderer during `wikipedia`/`github`/`discord` load; Browser survived and respawned (`sandbox_verified_count=6`, all 5 sites loaded).
- **Decision:** **Do NOT raise or remove the `256 MB` Job Object limit arbitrarily** on an 8 GB host; keep strict per-renderer bounds and report honestly. Re-evaluate only after release-mode + GC optimizations lower baseline renderer footprint.
