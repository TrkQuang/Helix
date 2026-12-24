# Phase 13.3 — Final Report: Advanced Memory Engineering & Resource Optimization

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.3-memory-engineering`  
**Base Commit:** `7768aca` (`feature/phase-13.2-windows-appcontainer` — untouched)  
**Target Hardware:** `12th Gen Intel(R) Core(TM) i5-12500H`, `7.63 GB` RAM, `Windows 11 Home Single Language Build 26300`, `NVIDIA GeForce RTX 3050 Laptop GPU | Intel(R) UHD Graphics`  
**Reference Browser:** `Brave Stable 159.1.101.68` (disposable `--user-data-dir`, user profile untouched)  
**Engine & Sandbox:** Servo `=0.9.0` (`-M` multi-process), zero-capability Windows `AppContainer` (`Low IL 0x1000`, `Caps=0`, `Job=256 MB/renderer`)  
**Git Policy:** Local commits only — **NO push, NO merge, NO PR**.

---

## 1. Commit History (`feature/phase-13.3-memory-engineering`)

| Commit | Milestones | Summary |
|---|---|---|
| `60d8905` | `13.3.0` | Memory architecture audit (`MEMORY-ARCHITECTURE-AUDIT.md`) |
| `9700370` | `13.3.1` | Win32 `PROCESS_MEMORY_COUNTERS_EX2` profiler in `helix-sandbox`, safe `memory_profiler.rs`, `memory_benchmark` harness, `--lifecycle-test`, `MEMORY-METRICS.md` |
| `d26cefb` | `13.3.2–13.3.3` | Baseline benchmarks (Scenarios A–H) & bottleneck analysis (`BASELINE-BENCHMARK-REPORT.md`, `MEMORY-BOTTLENECK-ANALYSIS.md`, raw data) |
| `c3e2c81` | `13.3.4–13.3.6` | Opt-A same-site `(is_private, eTLD+1 Host)` process reuse, Opt-B 8GB Servo `Preferences` + background tab throttling + explicit `reclaim_memory()`, Opt-C bounded queues & framebuffer release |
| *(this commit)* | `13.3.7–13.3.9` | `[profile.release]` thin-LTO stripped build, `window.rs` helper extraction (`too_many_lines`), `tools/phase13_3_bench.ps1`, release/final comparison reports, and `PHASE-13.3-REPORT.md` |

---

## 2. All Phase 13.3 Deliverables (11 Documents + Raw Data)

1. [MEMORY-ARCHITECTURE-AUDIT.md](MEMORY-ARCHITECTURE-AUDIT.md)
2. [MEMORY-METRICS.md](MEMORY-METRICS.md)
3. [BASELINE-BENCHMARK-REPORT.md](BASELINE-BENCHMARK-REPORT.md)
4. [MEMORY-BOTTLENECK-ANALYSIS.md](MEMORY-BOTTLENECK-ANALYSIS.md)
5. [PROCESS-ARCHITECTURE-DECISION.md](PROCESS-ARCHITECTURE-DECISION.md)
6. [MEMORY-RECLAMATION-REPORT.md](MEMORY-RECLAMATION-REPORT.md)
7. [RUST-MEMORY-OPTIMIZATION.md](RUST-MEMORY-OPTIMIZATION.md)
8. [RELEASE-BUILD-ANALYSIS.md](RELEASE-BUILD-ANALYSIS.md)
9. [RELEASE-BUILD-BENCHMARK.md](RELEASE-BUILD-BENCHMARK.md)
10. [FINAL-BENCHMARK-REPORT.md](FINAL-BENCHMARK-REPORT.md)
11. [PHASE-13.3-REPORT.md](PHASE-13.3-REPORT.md) *(this report)*

Raw datasets are preserved under `docs/phase-13.3/data/` (`baseline-*`, `opt-a-*`, `opt-abc-*`, `opt-release-phase13.3.*`, `release-lifecycle.txt`, `release-scenario-d.json`, `final-comparison.*`).

---

## 3. Summary of Implemented Optimizations

- **Accurate Windows Physical RAM Profiling (`13.3.1`):** Added `DetailedProcessMemory`, `enumerate_child_pids`, and `query_process_memory_detailed` using Win32 `PROCESS_MEMORY_COUNTERS_EX2` (`PrivateWorkingSetSize`, `PrivateUsage`, `SharedCommitUsage`) with fallback to `EX`, handle/thread/CPU counts, proving naive `SUM(WorkingSet64)` overstated 10-tab baseline RAM by **5.36×** (`842.70 MB` vs `157.05 MB` true `WS Private`).
- **Opt-A — Same-Site Process Reuse (`13.3.4`):** Patched `servo-constellation-0.9.0` to reuse `EventLoop` / `AppContainer` renderers strictly per `(is_private, eTLD+1 Host)`. Cross-origin, sandboxed, opaque, `about:blank`/`about:srcdoc`, and public vs private tabs are **never** merged. Exposed `set_same_site_process_reuse(bool)` / `is_same_site_process_reuse_enabled()`.
- **Opt-B — 8GB Servo Tuning, Background Throttling & Reclamation (`13.3.5`):** Reduced thread pools (`layout_threads: 3→2`, `thread_pool_workers_max: 4→2`, `async_runtime: 6→3`, `webrender: 4→2`, `canvas: 3→1`), tuned `SpiderMonkey` GC (`empty_chunk_count_min: 1→0`, `malloc_threshold_base_mb: 38→16`, `low: 100→32`, `high: 500→128`, `incremental: true`, `per_zone: true`, keeping `compacting: false` per Servo `#47577`), capped `network_http_cache_size: 5000→500` and `session_history_max_length: 20→10`, disabled WebXR, immediately called `wv.hide()`/`wv.set_focused(false)` on background tabs, and added `ServoShell::reclaim_memory()` + event-loop spin on `close_tab`.
- **Opt-C — Safe Helix-Side Memory Caps (`13.3.6`):** Released `last_rgba`/`last_composite` on minimize and `last_composite` on `helix://newtab`; bounded `destroyed_tabs` (`MAX_DESTROYED_TRACKED = 512`) and `pending_events` (`MAX_PENDING_EVENTS = 4096`); cleaned `first_render_at` on `close_tab`. Rejected custom global allocator overrides (unnecessary given `servo-allocator` and `< 10 MB` shell overhead).
- **Release Profile (`13.3.7`):** Added `[profile.release]` (`opt-level = 3`, `debug = false`, `strip = "symbols"`, `lto = "thin"`, `codegen-units = 4`, `panic = "unwind"`) in `crates/helix-servo-shell/Cargo.toml`. Cold release build succeeded in `44m 09s` with zero OOM on 7.63 GB RAM.

---

## 4. Key Benchmark Results

### 4.1 Binary Size (Verified on Disk)

| Binary | Size (Bytes) | Size (MB) | Delta vs 13.2 Dev | Delta vs Brave |
|---|---:|---:|---:|---:|
| Phase 13.2 Dev `helix-servo.exe` | `185,191,936` | `176.61 MB` | — | −46.8% |
| **Phase 13.3 Release `helix-servo.exe`** | **`114,387,456`** | **`109.09 MB`** | **−38.2%** | **−67.2%** |
| Brave Stable (`brave.exe` + `chrome.dll`) | `348,388,000` | `332.25 MB` | — | — |

`.text` dropped from `122.95 MB` to `68.33 MB` (−44.4%). Imports: `35` OS/CRT DLLs, **0 forbidden DLLs** (no Chromium/GStreamer/FFmpeg/OpenSSL 1.1.x).

### 4.2 Head-to-Head vs Phase 13.2 Dev & Brave Stable (`final-comparison.json` + Exact Rust Bench)

| Scenario | Metric | Phase 13.2 Dev | **Phase 13.3 Release** | Brave Stable | vs 13.2 | vs Brave |
|---|---|---:|---:|---:|---:|---:|
| `1tab_light` | `Private` / `WS Private` (procs) | 234.73 / 90.36 MB (2) | **196.82 / 68.56 MB (2)** | 264.03 / 127.46 MB (7) | −16.2% / −24.1% | −25.5% / −46.2% |
| `5tab_same` | `Private` / `WS Private` (procs) | 270.30 / 108.99 MB (6) | **203.31 / 73.27 MB (2)** | 355.29 / 172.17 MB (12) | −24.8% / −32.8% | −42.8% / −57.4% |
| `10tab_same` | `Private` / `WS Private` (procs) | 411.69 / 160.68 MB (11) | **268.98 / 81.28 MB (2)** *(exact med: `242.43 / 79.29`)* | 453.12 / 228.59 MB (16) | −34.7% / −49.4% | −40.6% / −64.4% |
| `10tab_3org` | `Private` / `WS Private` (procs) | 359.16 / 158.04 MB (11) | **305.17 / 98.43 MB (4)** *(exact med: `296.29 / 96.70`)* | 440.60 / 215.68 MB (16) | −15.0% / −37.7% | −30.7% / −54.4% |
| `10tab_same` | Naive `WS Sum` | 843.75 MB | **164.61 MB** | 911.52 MB | −80.5% | −81.9% |
| `10tab_3org` | Naive `WS Sum` | 843.60 MB | **247.99 MB** | 895.93 MB | −70.6% | −72.3% |
| `init_ms` | Cold Rust `memory_benchmark` | 773.7–845.7 ms | **482.5–527.3 ms** | N/A | **−35% to −43%** | — |

### 4.3 Tab Lifecycle Reclamation (`baseline-lifecycle.txt` vs `release-lifecycle.txt`, 10 Same-Site Tabs)

| Checkpoint | Phase 13.2 Dev `Private` / `WS Priv` | **Phase 13.3 Release `Private` / `WS Priv`** | Dev Handles / Threads / CPU | **Release Handles / Threads / CPU** |
|---|---:|---:|---:|---:|
| `lifecycle_open_all` | 408.21 / 161.59 MB | **195.45 / 58.99 MB (−52.1% / −63.5%)** | 3,647 / 293 / 4,286 ms | **1,460 / 82 / 904 ms** |
| `lifecycle_closed_half_15s` | 331.62 / 116.35 MB | **198.41 / 61.62 MB (−40.2% / −47.0%)** | 2,234 / 175 / 3,230 ms | **1,336 / 72 / 951 ms** |
| `lifecycle_closed_all_15s` | 178.07 / 66.36 MB | **150.12 / 44.19 MB (−15.7% / −33.4%)** | 860 / 52 / 2,030 ms | **827 / 46 / 843 ms** |

*(Opt-ABC Scenario G — 10 tabs, 9 background, 60s window / 52s steady: **`0.03%` idle CPU** [`0.016s / 52s`], `287.53 MB` Private, `4` procs.)*

---

## 5. Security, Safety & Regression Verification

- **AppContainer Release Token Audit (`tools/verify_appcontainer_token.ps1`, 10 tabs / 3 origins):** Browser `PID=20924` (`IsAppContainer=False`, `Medium 0x2000`, `Handles=938`). All 3 renderers (`PID=4976, 6180, 21352`): **`IsAppContainer=True`**, exact SID `S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158`, `Integrity=Low (0x1000)`, `Caps=0`, `EnabledPrivs=[SeChangeNotifyPrivilege]`, `InJob=True`, `StrictHandle=True`, `NoChildProc=True`, **`LEFTOVER=0`**.
- **Unsafe Code Boundary:** `#![forbid(unsafe_code)]` preserved in `crates/helix-servo-shell/src/{lib,main}.rs` and all 18 safe crates; Win32 FFI remains isolated inside `crates/helix-sandbox` (`unsafe_code = "deny"`, ADR-0040).
- **Formatting & Tests:**
  - `cargo fmt --all -- --check`: **PASS** (`exit 0`).
  - Root GNU 19 crates: `clippy --workspace --all-targets -- -D warnings` **0 warnings**; `cargo test --workspace` **325/325 PASS**; `helix self-check` **28/28 PASS**.
  - `helix-servo-shell` GNU: `clippy --all-targets -- -D warnings` **0 warnings**; `cargo test` **13/13 PASS** (total GNU: **338/338 PASS**).
  - `helix-servo-shell` MSVC `1.99.1`: `clippy --features servo-engine --target x86_64-pc-windows-msvc --all-targets -- -D warnings` **0 warnings**; `cargo test --features servo-engine --target x86_64-pc-windows-msvc -- --test-threads=1` **15/15 PASS** (including `sandbox_crash_recovery` killing PID `16844` cleanly and `live_servo_stress`).

---

## 6. Web Compatibility & Honest Limitations

1. **Scenario D (Release, 5 real sites, 25s timeout):** `google.com`, `wikipedia.org`, `discord.com`, and `workspace.google.com/intl/en-US/gmail/` reached **`complete`**; **`github.com`** reached `head_parsed` at the 25s timeout. `google.com` + `workspace.google.com` shared 1 `AppContainer` renderer (`4` renderers for `5` tabs, `sandbox_verified_count=5`, `LEFTOVER=0`).
2. **256 MB Per-Renderer Job Cap on Shared Sites:** One `4.78 MB` allocation inside the shared `google.com` renderer hit the `256 MB` Job Object cap and respawned cleanly without affecting the Browser or sibling tabs (baseline also hit a `2.72 MB` `image-0.25.10` `TryReserveError`).
3. **Missing Web APIs in Servo `0.9.0`:** `IntersectionObserver` (`dom_intersection_observer_enabled = false`), `e.checkVisibility`, and ICU4X `th`/`ja` segmentation models.
4. **Upstream Hang:** Servo `0.9.0 -M` hangs on `https://www.iana.org/domains/reserved` (even with `--no-sandbox-dev-only`).
5. **No Public Embedder `force_gc()` / Memory-Pressure Hook:** Servo `0.9.0` retains arena pages in the Browser process after heavy allocations (`150.12 MB` Release closed-all vs `113.56 MB` cold blank); `expose_servointernals_globally` remains `false` for security.
6. **Measurement Caveats:**
   - `final-comparison.json` used PowerShell banker's rounding (`[int](3/2)=2`), making those 3-repeat medians conservative upper-bound/p95 values; `tools/phase13_3_bench.ps1` has since been patched to `[Math]::Floor($n / 2.0)`.
   - Brave `idleCpu` (`29.69%–36.46%`) reflects cold first-launch background telemetry/updates 9s after creating a fresh temp profile, **not** Brave's steady-state idle CPU.
   - Scenario G measured `60s` (`52s` steady window), not 10 minutes.
   - Baseline `E_js_heavy_local` recorded `ok=2/3` (reported honestly without cherry-picking).
7. **Media Codecs (`G6`) & GPU Compositing:** Deferred to Phase 13.4+; `SoftwareRenderingContext` runs CPU rasterization (`gpu_memory_bytes = null`).
8. **Comparison Scope:** Brave ships a full Chromium platform (extensions, PDF, codecs, DevTools, GPU compositor, shields); parity must continue to be tracked as Helix grows.

---

## 7. Phase 13.3 Gate Results (`G1`–`G7`)

| Gate | Criterion | Result | Evidence |
|---|---|---|---|
| **G1** | Trustworthy physical RAM & multi-process profiler | **GO** | `PROCESS_MEMORY_COUNTERS_EX2` + `PrivateWorkingSetSize`, handle/thread/CPU, reproducible Rust + PS harnesses |
| **G2** | ≥10% real RAM reduction without breaking isolation | **GO** | `10tab_same`: **−34.7%** Private / **−49.4%** WS Private; `10tab_3org`: **−15.0%** / **−37.7%**; `lifecycle_open_all`: **−52.1%** / **−63.5%** |
| **G3** | Phase 13.2 security guarantees preserved | **GO** | 3/3 release renderers: `AppContainer`, `Low 0x1000`, `Caps=0`, `InJob=True`, `StrictHandle=True`, `NoChildProc=True`, `LEFTOVER=0` |
| **G4** | Real-world web compatibility preserved | **CONDITIONAL GO** | 4/5 real sites `complete`; `github.com` `head_parsed` (25s); missing `IntersectionObserver`; `iana.org` upstream hang; 1 shared-site Job-cap respawn |
| **G5** | Startup & background idle CPU | **GO** | `init_ms` **−35% to −43%** (`482–527 ms` Rust bench); Scenario G bg idle CPU **`0.03%`** |
| **G6** | Release binary size & clean dependencies | **GO** | `109.09 MB` (**−38.2%** vs dev, **−67.2%** vs Brave `332.25 MB`); 35 OS/CRT DLLs, 0 forbidden DLLs |
| **G7** | Full regression, safety & lint cleanliness | **GO** | `cargo fmt` PASS; 0 clippy warnings; GNU `338/338` + MSVC `15/15` + self-check `28/28` PASS; `#![forbid(unsafe_code)]` intact |

---

## 8. Final Verdict

**Overall Phase 13.3 Verdict: `CONDITIONAL GO`**

All memory engineering, process reuse, background throttling, release optimization, binary footprint, and AppContainer security objectives passed with large margins. The sole `CONDITIONAL GO` qualification stems from Gate **G4** (upstream Servo `0.9.0` compatibility gaps: `github.com` timeout, `IntersectionObserver`, `iana.org` hang, media codecs deferred, and shared-site `256 MB` Job cap tuning to revisit in Phase 13.4).
