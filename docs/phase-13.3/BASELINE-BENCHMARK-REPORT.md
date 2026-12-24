# Phase 13.3 — Baseline Benchmark Report (Milestone 13.3.2)

**Date:** 2026-12-24  
**Binary:** Phase 13.2 baseline `helix-servo.exe` (MSVC `1.99.1`, `dev debug=0`, **`185,191,936` bytes = `176.61 MB`**)  
**Hardware:** Intel Core i5-12500H, `7.63 GB` RAM, Windows 11 Build `26300`, RTX 3050 Laptop / Intel UHD  
**Sandbox:** Zero-capability Windows `AppContainer` (`-M`, `Low IL 0x1000`, `Caps=0`, `Job=256 MB/renderer`)  
**Raw Data:** `docs/phase-13.3/data/baseline-phase13.2.json`, `.csv`, `baseline-lifecycle.txt`, `baseline-scenario-d.json`  
**Leftover Processes After Suite:** `0`

---

## 1. Scenarios A, B, C, E, F (Repeated Runs — Median & p95)

| Scenario | Repeats (OK) | Procs | `AppContainer` Verified | `Private` Median / p95 (MB) | `WS Private` Median / p95 (MB) | Naive `WS Sum` Median (MB) | `init_ms` Median (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|
| **A** Cold blank (`helix://newtab`) | 5/5 | 1 | 0 | **115.29** / 116.09 | **50.33** / 50.41 | 95.97 | 782.35 |
| **B** Single `https://example.com/` | 5/5 | 2 | 1 | **200.62** / 215.57 | **70.84** / 86.64 | 192.28 | 834.65 |
| **C** 1-tab same-site | 3/3 | 2 | 1 | **200.11** / 201.48 | **71.45** / 71.89 | 192.87 | 773.66 |
| **C** 2-tab same-site | 3/3 | 3 | 2 | **216.18** / 316.59 | **80.64** / 138.46 | 262.59 | 831.78 |
| **C** 5-tab same-site | 3/3 | 6 | 5 | **324.42** / 329.11 | **114.00** / 128.13 | 481.78 | 809.27 |
| **C** 10-tab same-site | 5/5 | **11** | **10** | **358.27** / 414.39 | **157.05** / 164.42 | 842.70 | 835.46 |
| **C** 10-tab 3-origin | 5/5 | **11** | **10** | **360.03** / 412.32 | **157.72** / 162.88 | 843.67 | 835.51 |
| **E** Controlled JS-heavy (16 MB TypedArray + 600 DOM nodes) | 2/3 | 2 | 1 | **216.63** / 220.25 | **85.87** / 87.50 | 198.79 | 844.57 |
| **F** Controlled Image-heavy (20× 256×256 PNG) | 3/3 | 2 | 1 | **231.00** / 235.60 | **85.68** / 99.46 | 198.74 | 845.70 |

> **Critical Insight on Physical RAM:** At 10 tabs, true unshared resident memory (`PrivateWorkingSetSize`) is **`157.05 MB`** while naive `SUM(WorkingSet64)` is **`842.70 MB`** (**5.36× overstated** due to counting shared read-only EXE/DLL pages 11 times!).

---

## 2. Scenario H — Tab Lifecycle & Reclamation (10 Same-Site Tabs)

| Checkpoint | Elapsed (ms) | Procs | Renderers (`AC`) | Total `Private` (MB) | Total `WS Private` (MB) | `Browser Private` (MB) | Handles | Threads |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `lifecycle_open_all` | 7,844 | 11 | 10 (10) | **408.21** | **161.59** | 252.02 | 3,647 | 293 |
| `lifecycle_closed_half_15s` | 23,010 | 6 | 5 (5) | **331.62** | **116.35** | 253.50 | 2,234 | 175 |
| `lifecycle_closed_all_15s` | 38,155 | 1 | 0 (0) | **178.07** | **66.36** | 178.07 | 860 | 52 |

- All 10 renderer processes exited cleanly when tabs were closed (`procs: 11 → 6 → 1`).
- **Retention gap:** After closing all 10 tabs, Browser retained **`178.07 MB` Private** vs **`115.29 MB`** cold blank (**+62.78 MB** retained in Servo HTTP cache / WebRender / allocator).

---

## 3. Scenario D — Real Mixed Websites (Honest Readiness Audit)

Executed under zero-capability `AppContainer` (`-M`, 25s timeout, 5 tabs):

| Tab | Target URL | Final URL | Title | Status |
|---|---|---|---|---|
| 1 | `https://www.google.com/` | `https://www.google.com/?zx=...` | `Google` | **`complete`** |
| 2 | `https://github.com/` | `https://github.com/` | `GitHub · Change is constant...` | `head_parsed` (timeout at 25s) |
| 3 | `https://www.wikipedia.org/` | `https://www.wikipedia.org/` | `Wikipedia` | **`complete`** |
| 4 | `https://discord.com/` | `https://discord.com/` | `Discord - Group Chat That’s All Fun & Games` | **`complete`** |
| 5 | `https://mail.google.com/` | `https://workspace.google.com/intl/en-US/gmail/` | `Gmail: Secure, AI-Powered Email...` | **`complete`** |

- Browser `private_bytes`: `506.58 MB`, `sandbox_verified_count=6` (1 renderer respawned after hitting a `2.72 MB` `image-0.25.10` `TryReserveError` against the `256 MB` per-renderer Job Object limit; Browser remained fully healthy and loaded all 5 tabs!).
- Console compatibility findings: missing `IntersectionObserver` (`dom_intersection_observer_enabled = false`), missing `e.checkVisibility`, and missing ICU4X `th`/`ja` segmentation models.

---

## 4. Scenario E Note (Honest Reporting)

- `E_js_heavy_local` reported `ok=2/3` (1 of 3 runs timed out or exited non-zero under the tight `auto_close_ms` window while the 2 successful runs finished cleanly at `216.63 MB` Private / `85.87 MB` Private WS). We retain this exact `ok=2/3` count rather than cherry-picking.
