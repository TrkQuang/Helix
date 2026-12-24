# Phase 13.4 — Job Object Memory Limit & Renderer Stability (Milestone 13.4.2)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Hardware:** `12th Gen Intel(R) Core(TM) i5-12500H`, `7.63 GB` RAM, Windows 11 Build `26300`  
**Raw Data:** `docs/phase-13.4/data/job-limit-256mb.txt`

---

## 1. Before: `256 MiB` Job Object Peak Audit (8 Workloads)

| # | Workload | Procs Seen | Live / Verified | Respawns (`diff`) | Peak Browser `Private` | Peak Child `Private` | OOM Hits | Result |
|---|---|---:|---:|---:|---:|---:|---:|---|
| 1 | 1 light site (`example.com`) | 1 | 1 / 1 | 0 | 181.75 MB | 14.12 MB | 0 | `complete` |
| 2 | 1 JS-heavy (`github.com`) | 1 | 1 / 1 | 0 | 268.66 MB | **169.12 MB** *(66% of cap)* | 0 | `head_parsed` *(pre-IO)* |
| 3 | 5 same-site tabs (`example.com`) | 2 | 1 / 1 | 0 | 314.59 MB | 124.14 MB | 0* | 5/5 `complete` |
| 4 | 10 same-site tabs (`example.com`) | 1 | 1 / 1 | 0 | 126.89 MB | 16.95 MB | 0 | 10/10 `complete` |
| 5 | 10 tabs across 3 sites | 3 | 3 / 3 | 0 | 254.27 MB | 38.67 MB | 0 | 10/10 `complete` |
| 6 | **Shared heavy (`google.com` + `workspace.google.com/gmail` + `discord` + `wikipedia`)** | **4** | **2 / 3** | **1** | **453.20 MB** | **249.75 MB** | **1** | `memory allocation of 16169920 bytes failed` (respawned cleanly) |
| 7 | Tab closure under memory pressure (`release-lifecycle.txt`) | 2→1 | 1→0 | 0 | 184→157 MB | freed on exit | 0 | Clean teardown (`46` threads) |
| 8 | `taskkill /F` during active navigation (`github.com` + `example.com`) | 2→1 | 1 / 2 | 1 killed | 226.48 MB | — | 0 | Browser + sibling `16220` survived, `LEFTOVER=0` |

*\*Note: Workload #3 and #6 also exposed an upstream Windows `ipc-channel-0.23.2` panic in `router-proxy` at `src/platform/windows/mod.rs:1996` (`Windows IPC ReceiverSet got notification for a receiver it doesn't know about`), followed by a double-panic drop assertion at line `925` (`self.entry_id.is_none()`). Patched minimally before the Phase 13.4 release build.*

---

## 2. Decision: `512 MiB` Job Object Ceiling for Shared Renderers

- **Change:** Set `sb_cfg.max_memory_bytes = 512 * 1024 * 1024;` inside `HelixAppContainerSpawner::spawn` (`crates/helix-servo-shell/src/engine.rs`).
- **Unchanged guarantees:**
  - `helix-security` default `RendererCapabilities::web_renderer` remains **`256 MiB`**.
  - `ActiveProcessLimit = 1`, `KILL_ON_JOB_CLOSE`, UI restrictions (`clipboard`/`handles`/`desktop`/`display`), `AppContainer`, `Low IL (0x1000)`, `Caps = 0`, `StrictHandle`, `NoChildProc` remain **100% unchanged**.
  - Zero unsandboxed fallback.
- **Why safe on `7.63 GB` RAM:** Windows `ProcessMemoryLimit` is an upper **ceiling**, not pre-allocated memory. Light/10-tab same-site renderers still consume only `14–39 MB` Private while shared heavy origins (`google.com` + `workspace.google.com`) avoid hitting a false `256 MiB` commit cliff.

---

## 3. After: Verification Under `512 MiB` Cap

1. **Workload #6 (`6_heavy_google_pair` — with `IntersectionObserver` + `512 MiB`):**
   - `procs_seen=3 live_cc=3 verified=3 diff=0 peak_child_priv=166.12MB oom_hits=0 statuses=[complete,complete,complete,complete] LEFTOVER=0`.
   - Zero OOMs, zero respawns!
2. **Runaway `576 MiB` JS Allocation (`36 × 16 MiB` `Uint8Array` in `localhost` tab alongside `127.0.0.1` `SIBLING_OK` tab):**
   - Job Object stopped allocation at the `512 MiB` ceiling.
   - `SpiderMonkey` reported `[tab-2 console.error] Error at :0:1 uncaught exception: out of memory` without killing the renderer.
   - Browser and sibling tab (`SIBLING_OK`) remained alive and completed cleanly; **`sandbox_verified_count=2`, `LEFTOVER=0`**.
3. **Graceful Reclamation / `force_gc()`:** Confirmed Servo `0.9.0` exposes **no public** `force_gc()` or `trigger_memory_pressure()` API; `expose_servointernals_globally` remains `false` for security.
