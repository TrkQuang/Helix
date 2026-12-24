# Phase 13.3 — Memory Architecture Audit (Milestone 13.3.0)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.3-memory-engineering` (from verified Phase 13.2 HEAD `7768aca`)  
**Engine:** Servo `=0.9.0` (multiprocess `-M`, zero-capability Windows `AppContainer`)  
**Host Hardware (Verified):**
- CPU: `12th Gen Intel(R) Core(TM) i5-12500H`
- Physical RAM: `7.63 GB` (8 GB DDR4 class)
- OS: `Microsoft Windows 11 Home Single Language Build 26300`
- GPUs: `NVIDIA GeForce RTX 3050 Laptop GPU | Intel(R) UHD Graphics`
- Reference Browser: `C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe`

---

## 1. Architecture Diagram

```mermaid
flowchart TD
    subgraph Browser["Browser Process (Medium IL 0x2000, No AppContainer)"]
        UI["Helix Chrome UI (softbuffer, last_rgba/last_composite)"]
        Tabs["TabRegistry & DelegateState"]
        Const["Servo Constellation (ProcessManager, EventLoop registry)"]
        Net["Servo Net ResourceThreads (in-memory HTTP cache: 5000 entries)"]
        Fonts["SystemFontService"]
        RC["Shared Rc<SoftwareRenderingContext> (1 context, CPU GL readback)"]
    end

    subgraph Child1["Content Process #1 (AppContainer Low IL 0x1000, 0 Caps)"]
        ST1["ScriptThread + SpiderMonkey JS Heap"]
        L1["Layout (3 threads default) + Style Cache"]
        I1["Per-Process ImageCache + Font Cache"]
    end

    subgraph ChildN["Content Process #N (AppContainer Low IL 0x1000, 0 Caps)"]
        STN["ScriptThread + SpiderMonkey JS Heap"]
        LN["Layout (3 threads default) + Style Cache"]
        IN["Per-Process ImageCache + Font Cache"]
    end

    Tabs --> Const
    Const -->|"Exact-SID Named Pipe + Broker-Pull IPC"| Child1
    Const -->|"Exact-SID Named Pipe + Broker-Pull IPC"| ChildN
    Net -->|"Serialized ResourceThreads sender"| Child1
    Net -->|"Serialized ResourceThreads sender"| ChildN
    Fonts --> Child1
    Fonts --> ChildN
    Child1 -->|"DisplayList / WebRender"| RC
    ChildN -->|"DisplayList / WebRender"| RC
    RC --> UI
```

---

## 2. Memory Ownership Matrix

| Category | Subsystem / Allocation | Owner | Notes / Reclamation Path |
|---|---|---|---|
| **Helix-owned** | `TabRegistry`, `ServoNavigationState`, history entries (`Vec<String>`) | `helix-servo-shell` | Dropped on `close_tab`; history capped by Servo `session_history_max_length`. |
| **Helix-owned** | `DelegateState` (`webview_to_tab`, `destroyed_tabs`, `pending_events`, `first_render_at`) | `helix-servo-shell` | **Audit finding:** `destroyed_tabs` grows monotonically; `pending_events` unbounded. |
| **Helix-owned** | `last_rgba` + `last_composite` framebuffers in `window.rs` | `helix-servo-shell` | At 1280×760 RGBA8, ~3.89 MB each (~7.78 MB total). Retained even when minimized or showing `helix://newtab`. |
| **Helix-owned** | `SpawnedChildrenTracker` (`live_pids`, `appcontainer_sid`) | `helix-servo-shell` | Tiny (`< 1 KB`). |
| **Servo-owned (Browser)** | `Constellation`, `ConstellationWebView`, `BrowsingContextGroup`, `JointSessionHistory` | `servo-constellation` | Freed on `close_browsing_context` / `handle_pipeline_exited`. |
| **Servo-owned (Browser)** | In-memory HTTP cache (`public_resource_threads` / `private_resource_threads`) | `servo-net` | Default `network_http_cache_size = 5000`. Clearable via `Servo::network_manager().clear_cache()`. |
| **Servo-owned (Browser)** | Shared `SoftwareRenderingContext` + WebRender instance | `servo` / `webrender` | Exactly `1` context shared across all tabs. |
| **Servo-owned (Renderer)** | `ScriptThread`, DOM arena, `SpiderMonkey` JS heap & JIT code | `servo-script` / `mozjs` | **Per-process.** Default GC limits allow high heap growth (`low=100 MB`, `high=500 MB`, `empty_chunk_count_min=1`, `incremental=false`, `per_zone=false`). |
| **Servo-owned (Renderer)** | Style sharing cache, Layout thread pool (`layout_threads = 3`) | `servo-layout` / `stylo` | **Per-process.** Spawned inside every content process. |
| **Servo-owned (Renderer)** | Decoded image cache & per-process `ImageCacheFactoryImpl` | `servo-net` / `servo` | **Per-process** under `-M`. Dropped when process exits. |
| **Servo-owned (Renderer)** | Font shaping (`harfrust`) & glyph cache | `servo-fonts` | Per-process glyph/metrics caches backed by Browser `SystemFontService`. |
| **Shared Image/DLL Pages** | `helix-servo.exe` (`175.77 MB` dev `debug=0`) + 35 OS/CRT DLLs | Windows OS | Mapped read-only across all processes. Naive `SUM(WorkingSet64)` multiplies them by `N+1` processes! Must measure `PrivateWorkingSetSize` (`PROCESS_MEMORY_COUNTERS_EX2`). |
| **IPC / Shmem** | Named pipes (`\\.\pipe\LOCAL\` inside AppContainer) + `OsIpcSharedMemory` | `ipc-channel` / OS | Nonpaged kernel pipe buffers (`68 KB` each); shmem freed when last handle closes. |
| **GPU / Software GL** | `SoftwareRenderingContext` uses CPU rasterization + `read_to_image` | OS / RAM | No dedicated VRAM allocation exposed (`gpu_memory_bytes = null`). |

---

## 3. Source-Confirmed Memory Bottlenecks (No Speculation)

1. **`BrowsingContextGroup`-scoped `EventLoop` reuse (`servo-constellation-0.9.0/constellation.rs:885-990`):**
   - Each top-level `WebView` gets its own `BrowsingContextGroup`.
   - `event_loops` is keyed by `Host` (eTLD+1) **inside** `BrowsingContextGroup`.
   - Result: opening 10 tabs on `example.com` spawns **10 separate AppContainer processes**, duplicating 10 `SpiderMonkey` VMs, 10 layout thread pools, 10 image caches, and 10 font caches.
   - Same-site (`(is_private, Host)`) process reuse across tabs **without merging unrelated origins** can collapse same-site tabs while keeping strict cross-origin Site Isolation intact.
2. **Background tabs are NOT hidden at creation (`crates/helix-servo-shell/src/engine.rs::open_tab`):**
   - `if activate { self.sync_active_webview_visibility(); }` skips hiding the new `WebView` when `activate == false`!
   - Result: tabs opened in the background stay unthrottled until the user switches tabs.
3. **Aggressive desktop defaults in `servo-config-0.9.0/prefs.rs`:**
   - `network_http_cache_size = 5000` (in-memory!).
   - `session_history_max_length = 20`.
   - `layout_threads = 3`, `thread_pool_workers_max = 4`, `thread_pool_async_runtime_workers_max = 6`, `thread_pool_webrender_workers_max = 4`, `thread_pool_canvas_workers = 3`.
   - `SpiderMonkey`: `js_mem_gc_empty_chunk_count_min = 1`, `js_mem_gc_malloc_threshold_base_mb = 38`, `js_mem_gc_high_frequency_low_limit_mb = 100`, `js_mem_gc_high_frequency_high_limit_mb = 500`, `js_mem_gc_high_frequency_heap_growth_max = 300`, `js_mem_gc_low_frequency_heap_growth = 150`, `js_mem_gc_urgent_threshold_mb = 16`, `js_mem_gc_incremental_enabled = false`, `js_mem_gc_per_zone_enabled = false`.
   - Note: `js_mem_gc_compacting_enabled` MUST stay `false` (Servo upstream issue `#47577`).
   - WebXR enabled by default (`dom_webxr_enabled = true`).
4. **Unoptimized `dev` (`debug=0`) executable size:**
   - `helix-servo.exe` is `~175 MB` unoptimized, bloating code pages, memory overhead, and startup latency across every process.
5. **Helix-side retention in `helix-servo-shell`:**
   - `last_rgba` + `last_composite` retained when minimized or on `helix://newtab`.
   - `destroyed_tabs` never pruned.
   - `pending_events` unbounded.
   - `close_tab` drops `WebView` without spinning the event loop to trigger prompt pipeline/process teardown or reclaiming cache when idle.

---

## 4. Existing Reclamation Hooks Verified in Servo `0.9.0`

- `Servo::network_manager().clear_cache()` — clears in-memory HTTP cache (public & private).
- `Servo::create_memory_report(GenericCallback<MemoryReportResult>)` — internal memory breakdown.
- `WebView::hide()` / `WebView::show()` — invokes `ConstellationWebView::set_hidden()` → `pipeline.send_throttle_messages(hidden)`.
- `EventLoop::drop()` — sends `ScriptThreadMessage::ExitScriptThread` and BHM `Exit` automatically once last `Rc<EventLoop>` drops.
- No public `trigger_memory_pressure()` or `force_gc()` method exists in `servo 0.9.0` public API (only `expose_servointernals_globally` for JS tests, which we will NOT enable in production for security).
