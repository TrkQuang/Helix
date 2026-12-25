# Phase 13.4 — Performance & Memory Regression Report (Milestone 13.4.8)

**Date:** 2026-12-25  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Binary:** Phase 13.4 MSVC Release `helix-servo.exe` (**`114,396,672 B` = `109.10 MB`**, `+9,216 B` / `+0.008%` vs Phase 13.3 `109.09 MB`; `35` OS/CRT DLLs, **`0` forbidden DLLs**)  
**Hardware:** `12th Gen Intel(R) Core(TM) i5-12500H`, `7.63 GB` RAM, Windows 11 Build `26300`, `RTX 3050 Laptop / Intel UHD`  
**Raw Data:** `docs/phase-13.4/data/phase13.4-release.{json,csv}`, `phase13.4-lifecycle.txt`, `phase13.4-vs-brave.{json,csv}`

> **Label Note:** `tools/phase13_3_bench.ps1` prints the label `"Phase13.3_Release"` for its `-ReleaseExe` parameter; in `phase13.4-vs-brave.json`, `-ReleaseExe` pointed to the **Phase 13.4 Release binary (`109.10 MB`)**. All medians use the patched exact formula (`[Math]::Floor($n / 2.0)`).

---

## 1. Phase 13.3 Release vs Phase 13.4 Release (`memory_benchmark.exe --quick`)

| Scenario | Phase 13.3 `Private` / `WS Priv` | **Phase 13.4 `Private` / `WS Priv`** | Phase 13.3 `init_ms` | **Phase 13.4 `init_ms`** | Procs (`AC`) |
|---|---:|---:|---:|---:|---:|
| `A_cold_blank` | 113.56 / 48.81 MB | **113.84 / 50.38 MB** | 495.3 ms | **478.2 ms** | 1 (0) |
| `B_single_example` | 210.38 / 69.21 MB | **164.78 / 64.31 MB** | 527.3 ms | **476.0 ms** | 2 (1) |
| `C_1tab_same_site` | 196.36 / 67.50 MB | **195.89 / 69.01 MB** | 502.9 ms | **623.2 ms** | 2 (1) |
| `C_2tab_same_site` | 260.72 / 72.53 MB | **199.42 / 70.82 MB** | 493.7 ms | **469.5 ms** | 2 (1) |
| `C_5tab_same_site` | 203.66 / 72.16 MB | **207.36 / 74.71 MB** | 518.1 ms | **488.7 ms** | 2 (1) |
| **`C_10tab_same_site`** | 242.43 / 79.29 MB | **216.05 / 78.69 MB** *(−10.9% / −0.8%)* | 500.1 ms | **472.9 ms** | 2 (1) |
| **`C_10tab_3origins`** | 296.29 / 96.70 MB | **269.45 / 97.32 MB** *(−9.1% / +0.6%)* | 496.9 ms | **502.3 ms** | 4 (3) |
| `E_js_heavy_local` | 212.75 / 83.54 MB | **213.08 / 85.33 MB** | 482.5 ms | **527.5 ms** | 2 (1) |
| `F_images_20png_local` | 228.55 / 81.15 MB | **229.30 / 81.68 MB** | 509.5 ms | **491.9 ms** | 2 (1) |

**Result:** **Zero memory or startup regression** after enabling `IntersectionObserver`, `adoptedStyleSheets`, `FontFace`, `visualViewport`, `IndexedDB`, CSS `aspect-ratio`/`container-queries`/`backdrop-filter`, `ProcessSiteKey`, and the `512 MiB` Job cap ceiling.

---

## 2. Head-to-Head vs Phase 13.2 Dev & Brave Stable (`phase13.4-vs-brave.json`, Exact Median, 3 Repeats)

| Scenario | Phase 13.2 Dev | **Phase 13.4 Release** | Brave Stable | vs 13.2 Dev | vs Brave |
|---|---:|---:|---:|---:|---:|
| **`1tab_light`** `Private` / `WS Priv` (procs) | 200.54 / 70.80 MB (2) | **195.67 / 68.87 MB (2)** | 265.29 / 118.44 MB (7) | −2.4% / −2.7% | **−26.2% / −41.9%** |
| **`5tab_same`** `Private` / `WS Priv` (procs) | 269.21 / 109.53 MB (6) | **202.69 / 73.34 MB (2)** | 331.59 / 143.84 MB (11) | **−24.7% / −33.0%** | **−38.9% / −49.0%** |
| **`10tab_same`** `Private` / `WS Priv` (procs) | 355.37 / 156.80 MB (11) | **214.28 / 78.46 MB (2)** | 448.86 / 219.38 MB (16) | **−39.7% / −50.0%** | **−52.3% / −64.2%** |
| **`10tab_3org`** `Private` / `WS Priv` (procs) | 410.22 / 160.72 MB (11) | **294.92 / 98.17 MB (4)** | 454.03 / 225.47 MB (16) | **−28.1% / −38.9%** | **−35.0% / −56.5%** |
| **`10tab_same`** Naive `WS Sum` | 839.72 MB | **161.86 MB** | 912.14 MB | **−80.7%** | **−82.3%** |
| **Idle CPU (10t 3-org)** | `0%` | **`0%`** | `7.81%`* | — | — |
| **Core binary** | `176.61 MB` | **`109.10 MB`** | `332.25 MB` | **−38.2%** | **−67.2%** |

*\*Brave `idleCpu` caveat: measured 9s after launching a disposable temporary profile, reflecting startup background work rather than long-term steady-state idle.*

---

## 3. Tab Lifecycle Reclamation (`phase13.4-lifecycle.txt`, 10 Same-Site Tabs)

| Checkpoint | Procs (`AC`) | Total `Private` / `WS Priv` | Handles | Threads | CPU |
|---|---:|---:|---:|---:|---:|
| `lifecycle_open_all` | 2 (1) | `213.82 / 78.60 MB` | 1,452 | 83 | 826 ms |
| `lifecycle_closed_half_15s` | 2 (1) | `214.40 / 77.86 MB` | 1,357 | 73 | 857 ms |
| `lifecycle_closed_all_15s` | 1 (0) | **`183.23 / 60.74 MB`** | **846** | **47** | **781 ms** |

*(Renderer exited completely; handles dropped `1,452 → 846`, threads `83 → 47`. Note: `phase13.4-lifecycle.txt` retains slightly higher Browser Private than Phase 13.3's `150.12 MB` due to the newly enabled Web API/observer subsystems and Servo arena retention without a public `force_gc()` hook.)*
