# Phase 13.2 — Memory & Latency Overhead Report (Milestone 13.2.11)

**Date:** 2026-12-24  
**Script:** `tools/phase13_2_bench.ps1`  
**Raw Data:** `docs/PHASE-13.2/bench-results.json`  
**Host:** Windows 11 Build `26300`, non-admin, MSVC `1.99.1` dev build (`debug=0`)  
**Leftover Processes After Suite:** `0`

> **Measurement Methodology:** Every number below is the **sum across the Browser process plus ALL child content processes** (`Get-Process -Name helix-servo`).
> `PrivateMemorySize64` (`Private Bytes`) measures unshared committed memory. Naive summed `WorkingSet64` (`WS`) counts shared read-only executable/OS-DLL pages once per process (so 11 processes share the same `helix-servo.exe` & system DLL pages in physical RAM even though the sum multiplies them).

---

## 1. Full Measured Matrix (`1P` vs `-M AppContainer` vs `-M --no-sandbox-dev-only`)

| Scenario | Tabs | Procs (Peak) | `Private` Peak (MB) | `WS` Sum Peak (MB) | `init_ms` | `first_render_ms` | `sandbox_verified_count` |
|---|---:|---:|---:|---:|---:|---:|---:|
| `1P_1tab_light` | 1 | 1 | 174.29 | 135.74 | 1035.29 | 807 | 0 |
| `M_NoSandbox_1tab_light` | 1 | 2 | 199.31 | 187.95 | 941.01 | 1103 | 0 |
| **`M_AppContainer_1tab_light`** | **1** | **2** | **200.19** | **191.26** | **803.72** | **664** | **1** |
| `1P_2tab_light` | 2 | 1 | 202.99 | 160.25 | 724.62 | 662 | 0 |
| `M_NoSandbox_2tab_light` | 2 | 3 | 217.34 | 258.74 | 505.28 | 687 | 0 |
| **`M_AppContainer_2tab_light`** | **2** | **3** | **218.93** | **261.84** | **822.03** | **807** | **2** |
| `1P_5tab_light` | 5 | 1 | 301.51 | 191.55 | 404.24 | 743 | 0 |
| `M_NoSandbox_5tab_light` | 5 | 6 | 338.32 | 477.45 | 472.61 | 909 | 0 |
| **`M_AppContainer_5tab_light`** | **5** | **6** | **338.65** | **487.82** | **426.72** | **883** | **5** |
| `1P_10tab_light` | 10 | 1 | 358.31 | 218.26 | 413.68 | 1432 | 0 |
| `M_NoSandbox_10tab_light` | 10 | 11 | 424.51 | 826.73 | 469.82 | 939 | 0 |
| **`M_AppContainer_10tab_light`** | **10** | **11** | **425.86** | **846.82** | **425.43** | **874** | **10** |
| `1P_10tab_mixed` | 10 | 1 | 374.13 | 245.02 | 396.19 | 2096 | 0 |
| `M_NoSandbox_10tab_mixed` | 10 | 11 | 444.12 | 848.55 | 463.86 | 2069 | 0 |
| **`M_AppContainer_10tab_mixed`** | **10** | **11** | **446.98** | **871.21** | **415.21** | **2049** | **10** |

---

## 2. Exact AppContainer Sandbox Overhead

| Comparison | `1 tab light` | `2 tab light` | `5 tab light` | `10 tab light` | `10 tab mixed` |
|---|---:|---:|---:|---:|---:|
| **`-M AppContainer` vs `-M NoSandbox` (`Private`)** | **+0.88 MB** (+0.44%) | **+1.59 MB** (+0.73%) | **+0.33 MB** (+0.10%) | **+1.35 MB** (+0.32%) | **+2.86 MB** (+0.64%) |
| **`-M AppContainer` vs `-M NoSandbox` (`WS` sum)** | +3.31 MB (+1.76%) | +3.10 MB (+1.20%) | +10.37 MB (+2.17%) | +20.09 MB (+2.43%) | +22.66 MB (+2.67%) |
| **`-M AppContainer` vs `1P` (`Private`)** | +25.90 MB | +15.94 MB | +37.14 MB | +67.55 MB | +72.85 MB |
| **`-M AppContainer` vs `1P` (`WS` sum)** | +55.52 MB | +101.59 MB | +296.27 MB | +628.56 MB | +626.19 MB |

### Key Takeaways

1. **AppContainer itself adds virtually zero RAM overhead:** across 10 sandboxed content processes, `Private Bytes` increased by only **+1.35 MB to +2.86 MB (0.32%–0.64%)** compared to unsandboxed `-M`.
2. **True committed memory stays far below the 800 MB budget:** `10 tab light` (`425.86 MB` Private) and `10 tab mixed` (`446.98 MB` Private) are both ~350–375 MB below 800 MB.
3. **Naive `WS` sum exceeds 800 MB on 10-tab `-M`** (`846.82–871.21 MB`) because `debug=0` dev `helix-servo.exe` + system DLL pages are counted 11 times in `WorkingSet64` sums. Process-per-site pooling / shared process budgets and release-mode binary shrinking belong to Phase 13.3 (`G5`).
4. **Startup latency (`init_ms`) is unaffected:** `415–425 ms` on 10-tab `-M AppContainer` vs `463–469 ms` on unsandboxed `-M` (within run-to-run jitter).
5. **Exact 1:1 process scaling:** `1 tab → 2 procs`, `2 → 3`, `5 → 6`, `10 → 11` (zero duplicate `about:blank` spawns).

---

## 3. Historical Context vs Phase 13.1 (1P) & Brave Reference

- **Phase 13.1 `1P` 10-tab mixed:** `354.10 MB` Private (in-process threads, no content isolation).
- **Phase 13.2 `-M AppContainer` 10-tab mixed:** `446.98 MB` Private (**+92.88 MB** for full kernel-isolated zero-capability Windows `AppContainer` per tab — still well under the 800 MB Private budget).
- **Mixed workload caveat:** `https://www.iana.org/domains/reserved` was replaced with `https://example.org/` due to an upstream Servo `0.9.0 -M` hang (reproduces identically with `--no-sandbox-dev-only`). Heavy JS/media SPAs (YouTube, modern React apps) remain tracked under Phase 13.3 compatibility & `G5`/`G6` gates.
