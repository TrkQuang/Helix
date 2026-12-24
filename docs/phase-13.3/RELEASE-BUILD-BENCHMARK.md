# Phase 13.3 — Release Build Benchmark (Milestone 13.3.7)

**Date:** 2026-12-24  
**Raw Data:** `docs/phase-13.3/data/opt-release-phase13.3.json`, `.csv`, `release-lifecycle.txt`, `release-scenario-d.json`

---

## 1. Release vs Dev Baseline (`memory_benchmark.exe` — Identical Harness)

| Scenario | Phase 13.2 Dev `Private` (MB) | **Phase 13.3 Release `Private` (MB)** | Phase 13.2 Dev `WS Private` (MB) | **Phase 13.3 Release `WS Private` (MB)** | Dev `init_ms` | **Release `init_ms`** |
|---|---:|---:|---:|---:|---:|---:|
| `A_cold_blank` | 115.29 | **113.56** (−1.5%) | 50.33 | **48.81** (−3.0%) | 782.4 ms | **495.3 ms (−36.7%)** |
| `B_single_example` | 200.62 | 210.38 (+4.9%) | 70.84 | **69.21** (−2.3%) | 834.6 ms | **527.3 ms (−36.8%)** |
| `C_1tab_same_site` | 200.11 | **196.36** (−1.9%) | 71.45 | **67.50** (−5.5%) | 773.7 ms | **502.9 ms (−35.0%)** |
| `C_5tab_same_site` | 324.42 | **203.66** (−37.2%) | 114.00 | **72.16** (−36.7%) | 809.3 ms | **518.1 ms (−36.0%)** |
| **`C_10tab_same_site`** | 358.27 | **242.43** (−32.3%) | 157.05 | **79.29** (−49.5%) | 835.5 ms | **500.1 ms (−40.1%)** |
| **`C_10tab_3origins`** | 360.03 | **296.29** (−17.7%) | 157.72 | **96.70** (−38.7%) | 835.5 ms | **496.9 ms (−40.5%)** |
| `E_js_heavy_local` | 216.63 | **212.75** (−1.8%) | 85.87 | **83.54** (−2.7%) | 844.6 ms | **482.5 ms (−42.9%)** |
| `F_images_20png_local` | 231.00 | **228.55** (−1.1%) | 85.68 | **81.15** (−5.3%) | 845.7 ms | **509.5 ms (−39.8%)** |

---

## 2. Tab Lifecycle Reclamation (`--lifecycle-test`, 10 Same-Site Tabs)

| Checkpoint | Phase 13.2 Dev `Private` / `WS Priv` | **Phase 13.3 Release `Private` / `WS Priv`** | Dev Handles / Threads / CPU | **Release Handles / Threads / CPU** |
|---|---|---|---|---|
| `lifecycle_open_all` | 408.21 / 161.59 MB | **195.45 / 58.99 MB (−52.1% / −63.5%)** | 3,647 / 293 / 4,286 ms | **1,460 / 82 / 904 ms** |
| `lifecycle_closed_half_15s` | 331.62 / 116.35 MB | **198.41 / 61.62 MB (−40.2% / −47.0%)** | 2,234 / 175 / 3,230 ms | **1,336 / 72 / 951 ms** |
| `lifecycle_closed_all_15s` | 178.07 / 66.36 MB | **150.12 / 44.19 MB (−15.7% / −33.4%)** | 860 / 47* / 2,030 ms | **827 / 46 / 843 ms** |

*(Dev baseline closed-all had `52` threads; `46` in release.)*

---

## 3. Real Mixed Websites (Scenario D — Release Binary)

- **Google** (`complete`, `"Google"`), **Wikipedia** (`complete`, `"Wikipedia"`), **Discord** (`complete`, `"Discord - Group Chat That’s All Fun & Games"`), **Gmail** (`complete`, redirected to `workspace.google.com/intl/en-US/gmail/`), **GitHub** (`head_parsed` at 25s timeout).
- `google.com` and `workspace.google.com` automatically shared **1** `AppContainer` renderer (**4** renderers for **5** tabs, `sandbox_verified_count=5`, `init_ms=542.77`, `LEFTOVER=0`).
- **Honest note:** one `4.78 MB` allocation inside the shared `google.com` renderer hit the `256 MB` Job Object limit and respawned cleanly without affecting other tabs or the Browser.
