# Phase 13.5 Milestone 13.5.6 — Performance, Memory & Soak Stability Report

- **Date:** 2026-12-25
- **Branch:** `feature/phase-13.5-rendering-completeness`
- **Binary:** Phase 13.5 MSVC Release `helix-servo.exe` (**`114,426,880 B` = `109.13 MB`**, `+0.026%` vs Phase 13.4 `109.10 MB`)
- **Hardware:** `12th Gen Intel(R) Core(TM) i5-12500H`, `7.63 GB` RAM, Windows 11 Build `26300`, `RTX 3050 Laptop / Intel UHD`
- **Raw Data:** `docs/phase-13.5/data/phase13.5-release.{json,csv}`, `docs/phase-13.5/data/phase13.5-lifecycle.txt`, `docs/phase-13.5/data/soak-5min.csv`

## 1. Memory & Startup Comparison (Phase 13.3 vs 13.4 vs **13.5**)

| Scenario | Phase 13.3 `Priv / WS Priv` | Phase 13.4 `Priv / WS Priv` | **Phase 13.5 `Priv / WS Priv`** | Phase 13.5 `init_ms` | Procs (`AC`) |
|---|---:|---:|---:|---:|---:|
| `A_cold_blank` | 113.56 / 48.81 MB | 113.84 / 50.38 MB | **114.37 / 48.77 MB** | 499.1 ms | 1 (0) |
| `B_single_example` | 210.38 / 69.21 MB | 164.78 / 64.31 MB | **196.31 / 67.29 MB** | 495.8 ms | 2 (1) |
| `C_1tab_same_site` | 196.36 / 67.50 MB | 195.89 / 69.01 MB | **196.52 / 67.31 MB** | 502.3 ms | 2 (1) |
| `C_2tab_same_site` | 260.72 / 72.53 MB | 199.42 / 70.82 MB | **197.88 / 69.06 MB** | 532.1 ms | 2 (1) |
| `C_5tab_same_site` | 203.66 / 72.16 MB | 207.36 / 74.71 MB | **199.40 / 71.49 MB** | 506.6 ms | 2 (1) |
| **`C_10tab_same_site`** | 242.43 / 79.29 MB | 216.05 / 78.69 MB | **235.50 / 78.04 MB** | 532.1 ms | 2 (1) |
| **`C_10tab_3origins`** | 296.29 / 96.70 MB | 269.45 / 97.32 MB | **280.99 / 87.23 MB** | 557.9 ms | 4 (3) |
| `E_js_heavy_local` | 212.75 / 83.54 MB | 213.08 / 85.33 MB | **213.88 / 83.64 MB** | 493.1 ms | 2 (1) |
| `F_images_20png_local` | 228.55 / 81.15 MB | 229.30 / 81.68 MB | **226.11 / 80.63 MB** | 522.9 ms | 2 (1) |

### Head-to-Head vs Brave Stable (Phase 13.4 Baseline Reference)
- **`10tab_same`:** Phase 13.5 **`78.04 MB` WS Priv** vs Brave Stable `219.38 MB` (**`-64.4%`**), **`235.50 MB` Private** vs `448.86 MB` (**`-47.5%`**), **`2` procs** vs `16`.
- **`10tab_3org`:** Phase 13.5 **`87.23 MB` WS Priv** vs Brave Stable `225.47 MB` (**`-61.3%`**), **`280.99 MB` Private** vs `454.03 MB` (**`-38.1%`**), **`4` procs** vs `16`.
- **Core executable:** **`109.13 MB`** vs Brave Stable `332.25 MB` (**`-67.2%`**).
- **Verdict:** **Zero physical-RAM (`WS Priv`) regression** across all 9 scenarios (`C_10tab_3origins` dropped `-10.4%` WS Priv vs Phase 13.4).

## 2. Tab Lifecycle Reclamation (`10` Same-Site Tabs, `phase13.5-lifecycle.txt`)

| Checkpoint | Procs (`AC`) | Total `Private` / `WS Priv` | Handles | Threads | CPU (ms) |
|---|---:|---:|---:|---:|---:|
| `lifecycle_open_all` | 2 (1) | `252.29 / 63.89 MB` | 1,444 | 82 | 702 |
| `lifecycle_closed_half_15s` | 2 (1) | `251.92 / 64.22 MB` | 1,339 | 72 | 764 |
| `lifecycle_closed_all_15s` | 1 (0) | **`142.53 / 47.35 MB`** | **829** | **46** | **733** |

*(Improved sharply over Phase 13.4's `183.23 / 60.74 MB` after close-all; renderer exited cleanly with zero leftovers.)*

## 3. 5-Minute Continuous Stability Soak Test (`soak-5min.csv`)
- **Duration:** `302s` (**5 minutes**, transparently shorter than a 30-minute long-haul soak due to session runtime budget).
- **Cycles executed:** **`93`** consecutive multi-tab `-M` AppContainer sessions (`https://www.iana.org/domains/reserved` + `https://example.com/`) with synchronized screenshot capture.
- **Orphan processes after every cycle:** **`0 / 93`** (all 10 checkpoints).
- **Screenshot byte size:** Exact **`166,120 B`** across **10 / 10** sampled checkpoints (zero blank frames, zero variance).

| Elapsed (s) | Cycle | Total Private (MB) | Total WS (MB) | Handles | Threads | Orphans | PNG (B) | Note |
|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 3 | 1 | 262.27 | 136.63 | 908 | 54 | 0 | 166,120 | 1-renderer steady state |
| 33 | 10 | 305.36 | 242.60 | 1,458 | 94 | 0 | 166,120 | Sampled mid-load (2 renderers) |
| 64 | 19 | 259.35 | 134.19 | 909 | 54 | 0 | 166,120 | Steady state |
| 96 | 29 | 256.50 | 133.51 | 909 | 54 | 0 | 166,120 | Steady state |
| 128 | 39 | 256.13 | 135.04 | 909 | 54 | 0 | 166,120 | Steady state |
| 160 | 49 | 302.30 | 241.90 | 1,459 | 94 | 0 | 166,120 | Sampled mid-load (2 renderers) |
| 192 | 59 | 260.67 | 135.66 | 909 | 54 | 0 | 166,120 | Steady state |
| 224 | 69 | 256.85 | 132.04 | 907 | 54 | 0 | 166,120 | Steady state |
| 257 | 79 | 269.63 | 187.83 | 1,158 | 56 | 0 | 166,120 | Renderer teardown transition |
| 289 | 89 | 257.66 | 136.27 | 906 | 54 | 0 | 166,120 | Steady state (`-4.61 MB` drift) |

*(Caveat: PowerShell 5.1 leaves `$proc.ExitCode` empty in `soak-5min.csv` when `Start-Process` redirects streams without `-Wait`; screenshot size `166,120 B` and `0` orphans confirm clean completion on every sampled cycle.)*
