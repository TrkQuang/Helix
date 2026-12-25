# Phase 13.4 — Final Report: Web Compatibility, Origin Isolation & Renderer Stability

**Date:** 2026-12-25  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Base Commit:** `2e5fb89` (`feature/phase-13.3-memory-engineering` — untouched)  
**Target Hardware:** `12th Gen Intel(R) Core(TM) i5-12500H`, `7.63 GB` RAM, `Windows 11 Home Single Language Build 26300`, `NVIDIA GeForce RTX 3050 Laptop GPU | Intel(R) UHD Graphics`  
**Engine & Sandbox:** Servo `=0.9.0` (`-M` multi-process), zero-capability Windows `AppContainer` (`Low IL 0x1000`, `Caps=0`, `512 MiB` Job Object ceiling for shared renderers)  
**Git Policy:** Local commits only — **NO push, NO merge, NO PR**.

---

## 1. Commit History (`feature/phase-13.4-web-compatibility`)

| Commit | Milestones | Summary |
|---|---|---|
| `a9b534c` | `13.4.0–13.4.1` | Compatibility audit, strict schemeful+port `ProcessSiteKey` fix in `servo-constellation-0.9.0` (`.diff`), `--probe-js` / `--trace-resources` diagnostic flags, live `origin_isolation_sop.rs` & `wpt_compat.rs` suites, `phase13_4_compat.ps1` |
| `039cda1` | `13.4.2–13.4.5` | `512 MiB` Job Object ceiling for shared renderers, enabled upstream `IntersectionObserver` + `adoptedStyleSheets` + `FontFace` + `visualViewport` + `IndexedDB` + CSS `aspect-ratio`/`container-queries`/`backdrop-filter`, `settle_and_probe` timing, reports `13.4.2–13.4.5` |
| *(this commit)* | `13.4.6–13.4.10` | `ipc-channel-0.23.2` stale-IOCP notification fix (`.diff`), zero-warning `constellation.rs` `#[cfg(feature = "webgpu")]` import fix, pedantic clippy cleanup (`build_servo_preferences`, `settle_and_probe`, test lints), `.gitignore` `bottles/`, Release build & benchmarks, 7-site real-world suite, WPT/security/perf reports, and `PHASE-13.4-REPORT.md` |

---

## 2. All 11 Required Deliverables (`docs/phase-13.4/`)

1. [WEB-COMPATIBILITY-AUDIT.md](WEB-COMPATIBILITY-AUDIT.md)
2. [PROCESS-REUSE-SECURITY-AUDIT.md](PROCESS-REUSE-SECURITY-AUDIT.md)
3. [RENDERER-MEMORY-STABILITY.md](RENDERER-MEMORY-STABILITY.md)
4. [NAVIGATION-NETWORK-INVESTIGATION.md](NAVIGATION-NETWORK-INVESTIGATION.md)
5. [INTERSECTION-OBSERVER-REPORT.md](INTERSECTION-OBSERVER-REPORT.md)
6. [WEB-API-COMPATIBILITY.md](WEB-API-COMPATIBILITY.md)
7. [REAL-WORLD-COMPATIBILITY-REPORT.md](REAL-WORLD-COMPATIBILITY-REPORT.md)
8. [WPT-RESULTS.md](WPT-RESULTS.md)
9. [PERFORMANCE-REGRESSION-REPORT.md](PERFORMANCE-REGRESSION-REPORT.md)
10. [SECURITY-REGRESSION-REPORT.md](SECURITY-REGRESSION-REPORT.md)
11. [PHASE-13.4-REPORT.md](PHASE-13.4-REPORT.md) *(this report)*

Raw datasets & screenshots are preserved under `docs/phase-13.4/data/`.

---

## 3. Executive Summary of Engineering Fixes

- **P0 Security Fix — Opt-A `ProcessSiteKey` (`13.4.1`):** Phase 13.3's `(is_private, Host)` key dropped `scheme` and `port` and unwrapped `blob:` URLs. Replaced with `ProcessSiteKey { scheme, site_host, port }` strictly limited to `http`/`https` tuple origins across both `Constellation::site_event_loops` and `BrowsingContextGroup::event_loops`. Verified **4/4 live `-M` AppContainer tests** (same-origin reuses 1 proc; cross-port/localhost = 3 procs; `http://` vs `https://` = 2 procs; full behavioral SOP pass).
- **Job Object Stability (`13.4.2`):** Measured `google.com` + `workspace.google.com/gmail` peaking at `249.75 MB` and aborting on a `16.17 MB` alloc against the `256 MiB` cap. Raised shared renderer ceiling in `HelixAppContainerSpawner::spawn` to **`512 MiB`** (leaving `helix-security` default `256 MiB` and all kernel restrictions intact). Verified `6_heavy_google_pair`: `0` OOM, `0` respawns, `4/4 complete`, `peak_child_priv=166.12 MB`. Verified runaway `576 MiB` JS `Uint8Array` alloc is hard-stopped (`out of memory`), keeping Browser and sibling `SIBLING_OK` tab healthy (`LEFTOVER=0`).
- **Stale IOCP Double-Panic Fix (`ipc-channel-0.23.2`):** Fixed `router-proxy` panic at `patches/ipc-channel-0.23.2/src/platform/windows/mod.rs:1996` (skip stale completion packets for removed pipe handles cleanly with `self.readers.is_empty()` guard).
- **Navigation Root Causes (`13.4.3`):**
  - `https://github.com/`: Fixed from `head_parsed` (>28s, 3× `IntersectionObserver is not defined`) to **`complete` in `2,272 ms`** (`0` console errors) by enabling Servo's real `IntersectionObserver`.
  - `https://www.iana.org/domains/reserved`: **18/18 clean completions** (`5/5` p13.3 `-M`, `5/5` in-proc, `5/5` p13.2 baseline `-M`, 5-tab AppContainer, `--no-sandbox-dev-only`, redirect `/domains/example`). Identified latent fragility in `connector.rs:56` (`set_happy_eyeballs_timeout(None)`).
- **Web APIs Enabled (`13.4.4–13.4.5`):** Activated Servo `0.9.0`'s real implementations for `dom_intersection_observer_enabled`, `dom_adoptedstylesheet_enabled`, `dom_fontface_enabled`, `dom_visual_viewport_enabled`, `dom_indexeddb_enabled` (works cleanly inside zero-cap `AppContainer` via brokered Browser storage thread!), `layout_css_aspect_ratio_enabled`, `layout_css_container_queries_enabled`, and `layout_css_backdrop_filter_enabled`. Kept `js_mem_gc_compacting_enabled = false` (`#47577`). Honestly reported `Element.checkVisibility()` and `requestIdleCallback` as `UNSUPPORTED` (zero fake shims).

---

## 4. Key Benchmarks (`109.10 MB` Release, `0` Forbidden DLLs)

- **Binary size:** `114,396,672 B` (`109.10 MB`, `+9,216 B` / `+0.008%` vs Phase 13.3 `109.09 MB`, **−67.2%** vs Brave `332.25 MB`). `35` OS/CRT DLLs, **`0` forbidden DLLs**.
- **Phase 13.4 vs Phase 13.3 (`memory_benchmark.exe --quick`):** `C_10tab_same_site` `216.05 / 78.69 MB` (`−10.9% / −0.8%` vs 13.3); `C_10tab_3origins` `269.45 / 97.32 MB` (`−9.1% / +0.6%` vs 13.3); `init_ms` `470–527 ms`.
- **Phase 13.4 vs Brave Stable (exact median, 3 repeats):**
  - `1tab_light`: `195.67 / 68.87 MB` (2 procs) vs `265.29 / 118.44 MB` (7 procs) → **−26.2% / −41.9%**
  - `5tab_same`: `202.69 / 73.34 MB` (2 procs) vs `331.59 / 143.84 MB` (11 procs) → **−38.9% / −49.0%**
  - `10tab_same`: `214.28 / 78.46 MB` (2 procs) vs `448.86 / 219.38 MB` (16 procs) → **−52.3% / −64.2%**
  - `10tab_3org`: `294.92 / 98.17 MB` (4 procs) vs `454.03 / 225.47 MB` (16 procs) → **−35.0% / −56.5%**
  - `idleCpu` (10t 3-origin): **`0%`** (Brave `7.81%` cold temp profile).

---

## 5. Quality Gates & Post-Release Note

- `cargo fmt --all -- --check`: **PASS** (`exit 0`).
- Root GNU 19 crates: `clippy --workspace --all-targets -- -D warnings` **0 warnings**; `test --workspace` **325/325 PASS** (incl. `appcontainer_negative` 2/2, `appcontainer_profile_and_token` 4/4, `detailed_memory_profiler` 1/1, `windows_sandbox_enforcement` 1/1); `helix self-check` **28/28 PASS**.
- `helix-servo-shell` GNU: `clippy --all-targets -- -D warnings` **0 warnings**; `test` **13/13 PASS** (total GNU: **338/338 PASS**).
- `helix-servo-shell` MSVC `1.99.1`: `clippy --features servo-engine --target x86_64-pc-windows-msvc --all-targets -- -D warnings` **0 warnings**; **23/23 PASS** (`11/11` unit, `3/3` `lifecycle_stress`, `1/1` `sandbox_crash_recovery`, `4/4` `origin_isolation_sop`, `4/4` `wpt_compat`), **`HELIX_LEFTOVER=0`**.
- **Safety boundary:** `#![forbid(unsafe_code)]` intact in `helix-servo-shell` and all 18 safe crates; Win32 FFI isolated inside `helix-sandbox` (`unsafe_code = "deny"`).
- **Post-Release Refactor Note:** Only pure helper extractions (`build_servo_preferences`, `settle_and_probe`) and test lint cleanups ran after linking Release `114,396,672 B` (zero behavioral change).

---

## 6. Gate Results (`G1`–`G8`)

| Gate | Criterion | Result | Evidence |
|---|---|---|---|
| **G1** | Process reuse security | **GO** | `ProcessSiteKey { scheme, site_host, port }` fixed; `origin_isolation_sop` **4/4 PASS**; Release AppContainer **3/3 verified** |
| **G2** | Renderer stability & Job cap | **GO** | `512 MiB` ceiling eliminates `google.com` OOM; runaway `576 MiB` stopped cleanly; `ipc-channel` stale-IOCP fixed; crash recovery PASS |
| **G3** | Navigation reliability | **GO** | GitHub `complete` in `2.27s` (`0` errors); IANA **18/18 `complete`** |
| **G4** | `IntersectionObserver` | **GO** | Real upstream Servo impl enabled; full core WPT PASS; zero shims |
| **G5** | Essential Web APIs | **GO** | `wpt_compat` **4/4 PASS** incl. `IndexedDB` under AppContainer; honest `UNSUPPORTED` for `checkVisibility` / `requestIdleCallback` |
| **G6** | Real-world compatibility (7 sites) | **CONDITIONAL GO** | **7/7 `complete`, `0` errors, `0` OOM**; visual audit: `1/7 PASS` (Wikipedia), `5/7 PARTIAL` (instant `paint_active_to_rgba()` headless capture gap on Google/GitHub/Discord/Gmail-landing/IANA), `1/7 BLOCKED BY AUTHENTICATION` (Facebook login UI crisp, blank QR box) |
| **G7** | Performance & memory | **GO** | Zero regression vs 13.3; **35%–64% lower RAM vs Brave**; `0%` idle CPU |
| **G8** | Engineering quality | **GO** | `cargo fmt` PASS; 0 clippy warnings (GNU+MSVC); **338/338 GNU + 23/23 MSVC + 28/28 self-check**; `#![forbid(unsafe_code)]` intact |

---

## 7. Final Verdict

**Overall Phase 13.4 Verdict: `CONDITIONAL GO`**

All security (`G1`, `AppContainer`), renderer stability (`G2`), navigation (`G3`), `IntersectionObserver` (`G4`), Web APIs (`G5`), performance (`G7`), and engineering quality (`G8`) gates achieved **GO**. The `CONDITIONAL GO` qualification reflects **Gate G6** honestly: instant headless screenshot capture (`paint_active_to_rgba()`) misses deferred frames on complex SPAs/pages, Facebook/Gmail require authentication, and Servo `0.9.0` still lacks `Element.checkVisibility()`, `requestIdleCallback`, COOP/`Origin-Agent-Cluster`, media codecs, and `trackVisibility` visibility calculation.
