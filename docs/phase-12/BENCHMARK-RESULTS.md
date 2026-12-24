# Helix Engine — Phase 12 Reproducible Benchmark Results

- **Timestamp:** `2026-12-24T11:46:16+07:00`
- **Harness:** [`tools/phase12_bench.ps1`](../../tools/phase12_bench.ps1) + [`benchmarks/phase12-fixtures/`](../../benchmarks/phase12-fixtures/)
- **Raw Output:** `scratch/phase12-poc/bench_results.json` (outside Git repo)
- **Safety:** Every spawned process was tracked by parent-PID tree and terminated strictly by PID; user's existing Brave browser/profile was never touched; Windows Defender, pagefile, and OS mitigations remained untouched.

## 1. Test Environment & Software Versions

| Item | Value |
|---|---|
| **OS** | Microsoft Windows 11 Home Single Language `10.0.26300` Build `26300` |
| **CPU** | 12th Gen Intel(R) Core(TM) i5-12500H (`12C / 16T`) |
| **RAM** | `8 GB` DDR4-3200 single-channel Samsung (`7,812.9 MB` visible; `1,223.0 MB` free before run; `1,805.5 MB` free after run) |
| **GPUs** | NVIDIA GeForce RTX 3050 Laptop (`4,095 MB`) + Intel(R) UHD Graphics (`2,048 MB`) |
| **Helix Engine** | `target\release\helix.exe` (`0fbe421`, Phase 11, `32.86 MB`, QuickJS-NG, `wgpu 31` DX12) |
| **Servo** | `servoshell.exe` (`v0.9.0-d3c09dcb1`, `105.41 MB` exe / `275.88 MB` extracted, SpiderMonkey JIT, WebRender/ANGLE) |
| **Brave** | `brave.exe` `159.1.101.67` (isolated temp `--user-data-dir`, `--no-first-run --disable-sync --disable-background-networking`) |

> [!WARNING]
> **Critical Confounding Factor (Multi-Tab vs Multi-Window):**
> Brave opened **5 and 10 tabs inside 1 shared browser/GPU/network process tree**. Neither `helix.exe open` nor `servoshell.exe` exposes a CLI flag to open multiple URLs as tabs inside one shared window, so their 5- and 10-URL measurements launched **5 and 10 separate OS windows** (each with its own GPU context, font DB, and runtime). Those numbers **must NOT** be interpreted as 10-tab-in-1-window parity — instead they expose the **exact cost of not sharing a single GPU/compositor process**.

---

## 2. Startup & Single-Window / Single-Tab Footprint

| Metric | Helix (`0fbe421`) | Servo `v0.9.0` (1-proc) | Servo `v0.9.0` (`-M` 2-proc) | Brave `159.1.101.67` |
|---|---:|---:|---:|---:|
| **Cold startup** (`N=1`) | `1,632.8 ms` *(window est.)* | `299.6 ms` *(headless `-z -x`)* | — | — *(5s settle used)* |
| **Warm startup** (`N=2`, median) | `1,286.4 ms` (`1239.3, 1333.5`) | `195.8 ms` (`203.5, 188.1`) | — | — |
| **Idle `about:blank` WS** | `232.30 MB` (`2` procs) | **`183.54 MB`** (`1` proc) | `222.18 MB` (`2` procs) | `379.96 MB` (`7` procs) |
| **Idle `about:blank` Private** | `228.16 MB` | **`224.82 MB`** | `228.06 MB` | `228.46 MB` |
| **Idle `about:blank` GPU Ded.** | **`27.89 MB`** | `67.70 MB` | `59.38 MB` | `69.89 MB` |
| **1 Tab `index.html` WS** | `255.91 MB` | **`200.80 MB`** | — | `451.46 MB` (`8` procs) |
| **1 Tab `index.html` Private** | **`243.48 MB`** | `277.39 MB` | — | `269.36 MB` |
| **1 Tab `index.html` GPU Ded.** | **`27.93 MB`** | `108.91 MB` | — | `89.36 MB` |
| **1 Tab `js_heavy.html` WS / Priv** | `265.79 / 249.42 MB` | **`202.40` / `278.15 MB`** | — | `539.42 / 316.57 MB` |
| **1 Tab `media_heavy.html` WS / Priv** | `269.75 / 253.05 MB` | **`214.87` / `312.93 MB`** | — | `581.47 / 333.69 MB` |
| **1 Tab `media_heavy.html` GPU Ded.** | **`27.92 MB`** *(no SVG)* | `125.54 MB` *(full SVG)* | — | `57.69 MB` |

*Key insight:* All three browsers have **nearly identical idle Private Commit (~225–228 MB)** on Windows 11! (By contrast, Phase 11's headless `renderer-worker` without a `wgpu`/DX12 swapchain or system font DB used only **`2.79 MB` idle / `3.39 MB` active private commit**.)

---

## 3. CPU, JavaScript & Navigation Latency

| Metric | Helix (`0fbe421`) | Servo `v0.9.0` | Brave `159.1.101.67` |
|---|---:|---:|---:|
| **JS `js_heavy.html` internal timer** (60k obj + sort) | `149 ms` *(QuickJS-NG)* | **`19–27 ms`** *(SpiderMonkey JIT)* | — *(no console capture)* |
| **Process CPU `total` @ `index.html` settle** | `2,312.5 ms` | `2,953.1 ms` | `3,375.0 ms` |
| **Process CPU `total` @ `js_heavy.html` settle** | `1,921.9 ms` | `2,937.5 ms` | `4,343.8 ms` |
| **Process CPU `total` @ `media_heavy.html` settle** | `1,781.2 ms` | `3,031.2 ms` | `3,875.0 ms` |
| **Nav median: local `index.html`** (`N=2`) | **`183.9 ms`** *(CLI, no img/Grid)* | `508.75 ms` *(headless PNG)* | `TIMEOUT 20s` *(`--headless=new`)* |
| **Nav median: local `js_heavy.html`** (`N=2`) | **`296.55 ms`** | `525.65 ms` | `1,273.4 ms` (`N=1`) |
| **Nav median: local `media_heavy.html`** (`N=2`) | **`111.4 ms`** *(no SVG)* | `628.35 ms` *(full SVG)* | `773.9 ms` (`N=1`) |
| **Nav median: `https://github.com`** (`N=2`) | `4,649.8 ms` *(no img/JS)* | **`2,800.4 ms`** *(HTTP/2)* | — |
| **Nav median: `https://www.google.com`** (`N=2`) | **`786.8 ms`** *(no img/fonts)* | `1,798.75 ms` *(pixel-perfect)* | — |
| **Nav median: `https://www.youtube.com`** (`N=2`) | `6,128.75 ms` | **`3,595.7 ms`** | — |
| **Nav median: `https://www.facebook.com`** (`N=2`) | **`2,064.9 ms`** *(48 CSP/JS errs)* | `4,580.1 ms` *(full JPEG/UI)* | — |

---

## 4. Multi-Tab / Multi-Window Scaling, Memory Pressure & Reclamation (`8 GB` Single-Channel RAM)

| Scenario | Browser / Mode | Procs | WS (MB) | Private (MB) | GPU Ded. (MB) | CPU Total (ms) | OS Free RAM (MB) | Free After Close (MB) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| **5 tabs** | Brave (1 window, shared) | 15 | **`852.61`** | **`441.46`** | **`41.17`** | **`5,281.2`** | `1,851.1` | — |
| **5 windows** | Servo `v0.9.0` (separate) | 5 | `1,029.44` | `1,432.45` | `581.23` | `19,812.5` | `1,424.0` | `2,070.6` |
| **5 windows** | Helix `0fbe421` (separate) | 10 | `1,289.66` | `1,251.13` | `139.43` | `13,234.4` | `734.3` | `1,721.6` |
| **10 tabs** | Brave (1 window, shared) | 21 | **`1,145.02`** | **`532.93`** | **`60.50`** | **`7,203.1`** | `1,503.1` | `1,800.9` |
| **10 windows** | Servo `v0.9.0` (separate) | 10 | `2,035.78` | `2,814.11` | `1,146.91` | `45,453.1` | `869.9` | `2,138.1` |
| **10 windows** | Helix `0fbe421` (separate) | 20 | `2,489.31` | `2,439.01` | `210.09` | `27,156.2` | **`268.1`** *(heavy pressure)* | `2,436.1` |

### Critical Engineering Takeaways
1. **Shared GPU/Browser Process Beats Language Choice:** Adding 9 extra tabs in Brave added only **`+263.57 MB` private commit** (`+29.3 MB/tab`) and **`-28.86 MB` GPU delta** (shared GPU/compositor!). Launching 10 isolated windows multiplied Private Commit and GPU VRAM by **`~10×`** on both Servo and Helix.
2. **SpiderMonkey JIT Is `5.5×–7.8×` Faster than QuickJS-NG:** `19–27 ms` vs `149 ms` on the identical `js_heavy.html` workload.
3. **Clean OS Reclamation:** All three engines released memory cleanly within 1.5–2 s of termination (`Helix` 10-window close reclaimed `+2,168 MB`, `Servo` `+1,268 MB`, `Brave` `+298 MB`).
4. **Honest Sample-Size & Coverage Gaps:** Sample counts were `N=2–3` (no P95 computed since `N<20` would just repeat max). Dedicated scroll CPU delta and interactive click-to-paint latency were not automated in `phase12_bench.ps1` (Helix/Servo lack a unified remote-control automation protocol like CDP without enabling `--webdriver` on Servo). `brave --headless=new` hung 20s on `index.html` due to temp-profile initialization/GPU interaction (`done: false`).
