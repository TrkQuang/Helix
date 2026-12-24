# Helix Engine — Phase 13.0 Memory & Performance Benchmark Report

- **Date:** `2026-12-24`
- **Harnesses:** [`tools/phase13_bench.ps1`](../../tools/phase13_bench.ps1) + [`tools/phase13_multitab_poc.py`](../../tools/phase13_multitab_poc.py)
- **Fixtures:** [`benchmarks/phase13-fixtures/`](../../benchmarks/phase13-fixtures/) (`light.html`, `index.html`, `js_heavy.html`, `media_heavy.html` + 3 real PNGs: `img_a.png` 90 KB, `img_b.png` 151 KB, `img_c.png` 206 KB)
- **Raw Data:** `scratch\phase13.0-servo-gate\{phase13_summary.json,servo_*.json}`
- **Target Hardware (Exact Match):** Windows 11 Build `26300`, i5-12500H (`12C/16T`), `8 GB` DDR4-3200 single-channel (`7,812.9 MB` visible), RTX 3050 Laptop (`4,095 MB`) + Intel UHD (`2,048 MB`)
- **Versions:** Servo `v0.9.0-d3c09dcb1`, Brave `159.1.101.67` (temp isolated profile, extensions disabled), Helix `0fbe421` (Phase 11 release)

---

## 1. Verified Facts — Startup Latency (`N = 5` Warm Runs)

| Browser | Cold (`N=1`) | Warm Samples (`ms`) | Warm Median | Warm P95 |
|---|---:|---|---:|---:|
| **Servo `v0.9.0` headless (`-z -x`)** | **`256.3 ms`** | `[207.2, 219.0, 219.2, 229.5, 235.1]` | **`219.2 ms`** | **`235.1 ms`** |
| **Helix `0fbe421` window (`open` est.)** | `2,124.1 ms` | `[1585.4, 1595.5, 1598.5, 1611.4, 1644.4]` | `1,598.5 ms` | `1,644.4 ms` |

---

## 2. Verified Facts — True In-Window Multi-Tab Scaling (`1` Browser Window)

### Brave `159.1.101.67` (Shared GPU/Browser + Site Renderers, Extensions Disabled)

| Scenario | Procs / Threads | **Private MB** | **WS MB** | Peak WS MB | GPU Ded. MB | GPU Shared MB | CPU ms | OS Free MB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `idle_blank` | `7 / 180` | `232.53` | `385.60` | `393.21` | `67.95` | `2.62` | `3,765.6` | `1,925.8` |
| `tabs_1_mixed` | `7 / 180` | `233.25` | `391.50` | `400.33` | `74.72` | `3.16` | `3,187.5` | `1,914.9` |
| `tabs_2_mixed` | `8 / 194` | `257.09` | `451.31` | `466.66` | `74.85` | `3.17` | `4,281.2` | `1,890.9` |
| `tabs_5_mixed` | `11 / 232` | `333.25` | `620.14` | `640.66` | `76.97` | `3.29` | `5,203.1` | `1,842.2` |
| **`tabs_10_mixed`** | `16 / 295` | **`458.42`** | `904.10` | `934.71` | `77.47` | `3.29` | `6,578.1` | `1,749.0` |
| **`tabs_10_light`** | `16 / 291` | **`427.42`** | `867.38` | `903.27` | `70.96` | `2.98` | `6,359.4` | `1,749.9` |
| **`tabs_10_js`** | `16 / 304` | **`519.64`** | `979.91` | `1,007.11` | `74.22` | `3.34` | `7,406.2` | `1,672.9` |
| **`tabs_10_media`** | `16 / 302` | **`509.54`** | `939.80` | `970.80` | `105.33` | `18.15` | `7,328.1` | `1,702.3` |

### Servo `v0.9.0` True In-Window 10-Tab Comparison (`tabs_10` Stage)

| Scenario | Mode | Procs / Thr | **Private MB** | **WS MB** | Peak WS | GPU Ded. | GPU Shr. | Tab Switch Med / P95 | Close→1tab 5s Priv | `<= 800 MB`? |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **`10× light`** | **1P** | `1 / 159` | **`541.04`** | **`326.63`** | `326.77` | `154.01` | `8.41` | `12.78 / 20.42 ms` | `338.20` (`-202.84`) | **PASS** |
| **`10× light`** | **`-M`** | `22 / 725` | `1,160.23` | `1,773.72` | `1,775.93` | `154.64` | `7.77` | `15.18 / 16.00 ms` | `322.67` (`-837.56`) | **FAIL** |
| **`10× mixed`** | **1P** | `1 / 119` | **`517.50`** | **`309.16`** | `309.79` | `153.71` | `3.12` | `15.81 / 23.21 ms` | `331.33` (`-186.17`) | **PASS** |
| **`10× mixed`** | **`-M`** | `21 / 661` | `1,080.89` | `1,763.80` | `1,775.32` | `119.65` | `4.30` | `2.82 / 19.71 ms` | `374.21` (`-706.68`) | **FAIL** |
| **`10× js`** | **1P** | `1 / 159` | **`576.54`** | **`376.58`** | `377.00` | `154.51` | `7.41` | `11.82 / 16.97 ms` | `329.23` (`-247.31`) | **PASS** |
| **`10× js`** | **`-M`** | `22 / 725` | `1,192.32` | `1,873.25` | `1,876.30` | `154.64` | `7.89` | `13.66 / 16.06 ms` | `319.45` (`-872.87`) | **FAIL** |
| **`10× media`** | **1P** | `1 / 159` | **`805.46`** | **`478.80`** | `479.41` | `259.21` | `19.22` | `15.38 / 18.73 ms` | `443.77` (`-361.69`) | **OVER (+5.5 MB)** |
| **`10× media`** | **`-M`** | `22 / 727` | `1,524.89` | `2,061.04` | `2,066.64` | `259.58` | `14.98` | `15.38 / 20.30 ms` | `435.71` (`-1,089.18`) | **FAIL** |

- **JS Execution (`js_heavy.html`, 60k obj + sort + bucket):** Servo 1P = **`40 ms`** | Servo `-M` = **`33 ms`** (Phase 12 Helix QuickJS-NG baseline = `149 ms`).
- **Active Scrolling (`mixed`, 15 scroll steps):** Servo 1P CPU delta = **`78.2 ms`** | Servo `-M` CPU delta = **`171.9 ms`**.
- **Note on handle count:** `light`/`js`/`media` WebDriver logs reported `tab_handles_count=11` after opening 9 extra tabs because `servoshell` kept 1 initial extra handle; the `tabs_10` stage numbers strictly reflect 10 opened tabs.

---

## 3. Verified Facts — Controlled Live HTTPS Websites (`Servo 1P`, 5s Hydration)

| Website | Procs / Threads | **Private MB** | **WS MB** | Peak WS MB | GPU Ded. MB | GPU Shr. MB | CPU ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| `https://www.google.com` | `1 / 101` | `371.02` | `274.58` | `274.58` | `134.79` | `3.61` | `6,734.4` |
| `https://www.facebook.com` | `1 / 101` | `443.20` | `311.66` | `311.66` | `227.93` | `4.38` | `7,203.1` |
| `https://www.youtube.com` | `1 / 113` | `461.79` | `387.41` | `390.19` | `150.54` | `4.59` | `7,531.2` |
| **`https://github.com`** | `1 / 174` | **`823.48`** | `723.21` | `723.21` | `125.54` | `4.36` | `9,765.6` |

*Confounding factors:* Live websites depend on network latency, CDN routing, ads/telemetry, A/B experiments, and background hydration. A single `github.com` tab reached **`823.48 MB` Private** on its own — an important warning against assuming `10 real-world tabs <= 800 MB`.

---

## 4. Assessment of the Provisional `10 Tabs <= 800 MB` Target
1. **Is it achievable?** **YES for Servo `1P` on lightweight/mixed/JS-heavy local pages (`517–577 MB` Private, `309–377 MB` WS — half Brave's WS!).** **NOT YET for Servo `-M` multiprocess (`1,081–1,525 MB`) or 10 image-heavy/GitHub-class real-world tabs without cache budgets and tab suspension.**
2. **Sustainable on `8 GB` RAM?** Only with: (a) removing `media-gstreamer`/OpenSSL 1.1.x from content processes, (b) same-origin process pooling / closing idle `about:blank` processes (eliminating 2-proc-per-tab bloat), (c) decoded image cache cap (`128 MB`), and (d) background tab suspension.
3. **Comparison to Brave `159.1.101.67`:** Brave wins on **Private Bytes** (`427–520 MB` vs Servo `1P` `518–805 MB` and Servo `-M` `1,081–1,525 MB`) and **GPU Dedicated VRAM** (`71–105 MB` vs Servo `154–260 MB`), while Servo `1P` wins on **Working Set** (`309–479 MB` vs Brave `867–980 MB`).
4. **Gate `G5` Verdict:** **`CONDITIONAL`** (clear path once GStreamer bloat & 2-proc/tab duplication are addressed, NOT passed today for `-M` or heavy real sites).

## 5. Methodology Notes & Unresolved Questions
- Memory metrics sum strictly across each browser's unique parent-PID tree (`PrivateMemorySize64`, `WorkingSet64`, `PeakWorkingSet64`, `\GPU Process Memory(*)\Dedicated Usage` and `Shared Usage`). Note `WorkingSet64` counts shared DLL pages per process, which inflates `-M` Working Set (`1.76–2.06 GB`) compared to true Private Bytes (`1.08–1.52 GB`).
- Unresolved: exact `Servo 1P` vs `-M` Private Bytes on `github.com` once `media-gstreamer` is compiled out and `about:blank` process churn is fixed.
