# Helix Engine — Phase 12 Memory Architecture Analysis

- **Date:** `2026-12-24`
- **Target Hardware:** Windows 11, Intel Core i5-12500H, `8 GB` DDR4-3200 single-channel (`7,812.9 MB` visible)
- **Empirical Sources:** Phase 9 (`js_bench`), Phase 10 (`dom_js_bench`), Phase 11 (`security_perf_bench`), Phase 12 ([BENCHMARK-RESULTS.md](BENCHMARK-RESULTS.md))

> [!IMPORTANT]
> **Key Empirical Finding:** Language choice alone does **not** guarantee lower RAM than C++/Chromium. On `about:blank`, **Helix (Rust)**, **Servo `v0.9.0` (Rust)**, and **Brave `159.1.101.67` (C++/Chromium)** all consumed **`224.82–228.46 MB` Private Commit**. The dominant multi-tab RAM lever is **sharing one GPU/compositor/browser process across tabs** (`Brave`: `+29.3 MB` private per extra tab across 10 tabs vs **`~2.4–2.8 GB`** across 10 separate `helix`/`servoshell` windows).

---

## 1. Fifteen-Dimension Memory Audit

| # | Dimension | Helix (`0fbe421`) | Servo `v0.9.0` | Brave / Chromium (`159`) | Architectural Implication |
|---:|---|---|---|---|---|
| 1 | **Process / thread model** | Interactive `helix open` is single-process (`2` OS procs incl. child helper/conhost); `helix renderer-worker` is opt-in IPC subprocess | Single-process default (`1` proc) or `-M` Constellation multiprocess (`2` procs idle) | Multi-process: Browser + GPU + Network + Utility + site-isolated Renderers (`7` procs idle, `21` @ 10 tabs) | Keep 1 Browser/GPU/Net process tree; isolate untrusted *sites* in worker procs |
| 2 | **Renderer process count** | `0` separate renderers in `helix open`; `1` per `renderer-worker` (`2.79 MB` idle / `3.39 MB` DOM+JS private) | `1` content proc per pipeline/site group in `-M` mode | Site-isolated renderer pool (process limit scales with RAM) | On `8 GB` RAM, cap concurrent active renderer processes and pool same-site tabs |
| 3 | **Document lifecycle** | `DocumentSession` + `NavigationId` + full drop on nav | Pipeline/Document managed by Constellation | `RenderFrameHost` + BFCache (capped) | Destroy JS Realm, DOM, caches, and timers deterministically on nav/close |
| 4 | **DOM memory** | `144 B/node` intrusive arena (`helix-dom`); zero per-node child `Vec` | Rust `DomRef` + SpiderMonkey traced GC wrappers | Oilpan GC (`cppgc`) + DOM nodes | Intrusive arena or compact Servo DOM avoids fragmentation; avoid duplicate DOM trees |
| 5 | **JS heap** | QuickJS-NG: `99 KiB` idle JS (`js_bench`), `286 KiB` DOM+JS (`dom_js_bench`), `11.13 MB` @ 60k-obj `js_heavy` | SpiderMonkey (`js_jit`): higher baseline + JIT code cache; faster execution (`19–27 ms`) | V8 (TurboFan/Ignition): higher baseline + isolate sharing | JIT code pages add RAM, so aggressive idle GC & tab discarding matter more than micro-heap size |
| 6 | **Layout tree** | `BoxTree` (`312 B/box`) + `FragmentTree` (`232 B/frag`) ≈ `842 KiB` / 1,243 boxes | `servo-layout` + `taffy 0.16.1` (`grid`/`calc`) | LayoutNG | Rebuild/drop inactive tab fragment trees first when under memory pressure |
| 7 | **Paint / display list** | `DisplayItem` `128 B` (`78 KiB` for Phase 8 showcase) | WebRender retained display lists (`webrender 0.70.1`) | Blink cc display lists + raster tiles | Retain display list for active tab; evict inactive tab tile/display caches |
| 8 | **GPU resource allocation** | Idle `wgpu`/DX12 swapchain: **`27.89 MB` dedicated GPU** (`+200 MB` process driver commit) | Idle ANGLE/WebRender: **`67.70 MB` GPU** (`1-proc`), **`59.38 MB`** (`-M`); **`1,146.91 MB` across 10 separate windows** | Idle **`69.89 MB` GPU**; **`60.50 MB` total @ 10 tabs** (shared GPU proc!) | **Critical:** Never spawn 1 GPU context per tab. Share **1** `RenderingContext`/compositor across all tabs |
| 9 | **Image cache** | None (missing image decoding) | `image 0.25` + `quick_cache 0.7` decoded image cache | Bounded decoded image cache + discardable memory | Enforce strict byte budget (e.g., `128–192 MB` total on 8 GB host); decode off-main-thread; purge hidden tabs |
| 10 | **Font cache** | `parley`/`fontique` system DB + `ParleyTextShaper` glyph cache | `servo-fonts` + `harfrust 0.15` + WebRender glyph atlas | Shared font cache / DirectWrite | Share 1 font collection across tabs instead of loading per window |
| 11 | **Networking cache** | Bounded in-memory/worker pool (`helix-network`), no disk HTTP cache | `servo-net` HTTP cache + `rusqlite` storage | Shared Network Service disk + small in-memory cache | Keep HTTP cache primarily on NVMe disk; cap in-memory hot cache at `32–64 MB` |
| 12 | **Memory reclamation** | OS reclaimed `+2,168 MB` within 1.5s of closing 10 windows | OS reclaimed `+1,268 MB` within 2s of closing 10 windows | OS reclaimed `+298 MB` (`1,503 -> 1,801 MB`) | Trigger GC + cache trim immediately on tab hide/close, not only on process exit |
| 13 | **Tab suspension** | Not implemented | Not exposed natively as automatic tab discarder | Built-in Memory Saver / Tab Discarding | **Must implement in Helix Shell:** suspend inactive tabs after configurable timeout or RAM pressure |
| 14 | **Resource disposal** | Deterministic drop on `DocumentSession::dispose()`; `0 B` delta across 20× nav in `js_bench` | `WebView` drop releases pipeline & content-process resources | Frame/process teardown on tab close | Wrap every tab `WebView` with explicit teardown verification tests |
| 15 | **Shared memory & IPC** | `HLXI` v1 binary pipe (`64 KiB` enc+dec `95.35 us/op`); no shared-mem frames yet | `ipc-channel 0.23` (`serde`) | Mojo + shared memory buffers | Avoid copying pixel frames over byte pipes; share GPU textures/surfaces or compositor handles |

---

## 2. Why `225–228 MB` Idle Private Commit Happens Everywhere on Windows 11

Even a tiny Rust binary (`helix-browser` headless broker) measured only **`2.25 MB` private commit** in `security_perf_bench` (`3.39 MB` for an active DOM+JS `renderer-worker`). Once a real GPU-accelerated browser window starts on Windows 11:
- **DX12 / ANGLE / WebGL driver user-mode heaps & shader compilers** allocate ~`100–160 MB` private commit.
- **System font enumeration (`DirectWrite` / `fontique`), TLS root stores, and windowing/IME runtimes** add ~`40–60 MB`.
- **Single-process JS runtime + DOM/style tables** add ~`20–40 MB`.

Therefore, on an `8 GB` single-channel laptop, **per-window duplication** is catastrophic (`10` Helix windows pushed free OS RAM down to **`268.1 MB`**), whereas **1 shared GPU/compositor + 1 shell + pooled site-isolated content processes** keeps memory flat and predictable.

---

## 3. Proposed Low-RAM Architecture for `8 GB` Windows Machines

1. **Single Shared Compositor / GPU Context:** Host exactly **one** `Servo` / `RenderingContext` per browser instance (all tabs become `WebView`s attached to the shared shell window — **zero** per-tab GPU contexts).
2. **Explicit Subsystem Memory Budgets (Default Profile for `<= 8 GB` RAM):**
   - Decoded image cache: **`128 MB`** hard cap (evict hidden tabs first via LRU).
   - Font/glyph atlas: **`32 MB`** shared GPU atlas (reset on pressure).
   - In-memory HTTP cache: **`32 MB`** (overflow to disk).
   - Per-tab JS GC soft threshold: trigger compacting GC on background tabs after `15 s` hidden.
3. **Three-State Tab Lifecycle in Helix Shell:**
   - **Active** → Full `WebView`, live compositor surface, full timers.
   - **Throttled Background** (`> 30 s` hidden) → Pause non-audio animations, drop decoded image surfaces, compact JS GC, throttle timers.
   - **Suspended / Discarded** (`> 10 min` idle or OS low-memory event) → Persist `{ url, title, scroll_y, history_stack, form_draft_if_safe }`, destroy `WebView` (releasing content-process RAM back to OS), reload seamlessly on click.
4. **Windows Memory Pressure Integration:** Monitor `CreateMemoryResourceNotification(LowMemoryResourceNotification)` + periodic `GlobalMemoryStatusEx` polling (e.g., if `FreePhysicalMemory < 800 MB`, escalate background eviction → discard oldest non-pinned tab).
5. **Security-Preserving Process Pooling:** Never weaken Same-Origin/Site Isolation to save RAM. Instead, limit concurrent *live* renderer processes (e.g., `4–6` active site processes on 8 GB hosts) by suspending idle cross-site tabs rather than merging cross-site origins into one process.
