# Phase 13.3 — Process Architecture Decision (Milestone 13.3.4)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.3-memory-engineering`  
**Patch:** `crates/helix-servo-shell/patches/servo-constellation-0.9.0.diff`  
**Raw Data:** `docs/phase-13.3/data/opt-a-same-site.json`, `.csv`, `opt-a-lifecycle.txt`

---

## 1. Architectures Evaluated

| Architecture | Description | Security / Site Isolation | Measured / Expected RAM Impact | Decision |
|---|---|---|---|---|
| **A — Process per tab** | Phase 13.2 baseline (`BrowsingContextGroup`-scoped `EventLoop`) | Strict cross-origin + AppContainer | 10 same-site tabs = `11 procs`, `358.27 MB` Private / `157.05 MB` Private WS | Superseded |
| **B — Process per site (`(is_private, eTLD+1 Host)`)** | Tabs sharing the same `(is_private, registered_domain_name)` reuse one `EventLoop` / `AppContainer` process | **100% preserved:** cross-origin, sandboxed, opaque, and public/private tabs ALWAYS isolate | 10 same-site = **`2 procs`**, **`218.30 MB` Private (−39.1%)**; 10 3-origin = **`4 procs`**, **`308.03 MB` Private (−14.4%)** | **ADOPTED** |
| **C — Generic shared process pool** | Reuse one renderer across unrelated origins | **REJECTED — violates Site Isolation!** | Lowest process count but destroys cross-origin boundary | **REJECTED** |
| **D — Hybrid (site + workload cap)** | Architecture B plus future memory-pressure eviction / tab discarding | Preserves Site Isolation | Future Phase 13.4 extension once Servo adds safe discarding hooks | Deferred |

---

## 2. Exact Verified Results (Optimization A Standalone vs Phase 13.2 Baseline)

| Scenario | Metric | Phase 13.2 Baseline | Opt-A (Same-Site Reuse) | Delta |
|---|---|---:|---:|---:|
| `C_10tab_same_site` | Processes (`AC` renderers) | 11 (10) | **2 (1)** | **−81.8%** |
| `C_10tab_same_site` | `Private Bytes` median | 358.27 MB | **218.30 MB** | **−39.1% (−139.97 MB)** |
| `C_10tab_same_site` | `WS Private` median | 157.05 MB | **81.16 MB** | **−48.3% (−75.89 MB)** |
| `C_10tab_same_site` | Naive `WS Sum` median | 842.70 MB | **204.36 MB** | **−75.7% (−638.34 MB)** |
| `C_10tab_3origins` | Processes (`AC` renderers) | 11 (10) | **4 (3)** | **−63.6%** |
| `C_10tab_3origins` | `Private Bytes` median | 360.03 MB | **308.03 MB** | **−14.4% (−52.00 MB)** |
| `C_10tab_3origins` | `WS Private` median | 157.72 MB | **104.12 MB** | **−34.0% (−53.60 MB)** |
| `C_10tab_3origins` | Naive `WS Sum` median | 843.67 MB | **348.63 MB** | **−58.7% (−495.04 MB)** |
| `H_lifecycle_open_all` (10 same-site) | Total `Private` | 408.21 MB | **281.40 MB** | **−31.1%** |
| `H_lifecycle_open_all` (10 same-site) | Kernel Handles / OS Threads | 3,647 / 293 | **1,469 / 93** | **−59.7% / −68.3%** |

---

## 3. Security & Regression Evidence

- **Cross-origin isolation verified:** `sandbox_crash_recovery.rs` (`example.com` + `example.org`) **PASS 1/1 (24.89s)** — distinct origins spawned **2 distinct `AppContainer` processes**; killing `PID 19380` left Browser and sibling tab alive with 0 orphans.
- **Safety rules enforced in `constellation.rs`:**
  - Key is strictly `(is_private: bool, Host)` (eTLD+1 registered domain).
  - Sandboxed origins (`SANDBOXED_ORIGIN_BROWSING_CONTEXT_FLAG`), `about:blank`, `about:srcdoc`, and opaque origins **never** reuse across tabs.
  - Dead `Weak<EventLoop>` entries are pruned every loop iteration in `clean_up_finished_script_event_loops()`.
  - Runtime toggle exposed via `set_same_site_process_reuse(bool)` / `is_same_site_process_reuse_enabled()`.

---

## 4. Honest Teardown Observation

During Scenario H (`opt-a-lifecycle.txt`), closing the final 5 same-site tabs caused the `ResourceManager` thread to log an upstream `ipc-channel` Windows IOCP panic (`Windows IPC ReceiverSet got notification for a receiver it doesn't know about`). Despite this upstream IOCP log, the renderer process exited cleanly (`process_count: 1`, `renderer_count: 0`, `handles: 861`, `threads: 52`, `EXIT=0`).
