# Helix Engine — Phase 13.0 True In-Window Multi-Tab POC Results

- **Date:** `2026-12-24`
- **Driver:** [`tools/phase13_multitab_poc.py`](../../tools/phase13_multitab_poc.py)
- **Target:** `servoshell.exe` (`Version: Servo 0.9.0-d3c09dcb1`) driven via W3C WebDriver (`--webdriver=<port>`, `POST /session/{id}/window/new` `{"type":"tab"}`)
- **Fixtures:** [`benchmarks/phase13-fixtures/`](../../benchmarks/phase13-fixtures/) (`index.html`, `light.html`, `js_heavy.html`, `media_heavy.html` + 3 real PNGs)
- **Raw Outputs:** `scratch\phase13.0-servo-gate\servo_1p_mixed.json`, `servo_mp_mixed.json`

---

## 1. Verified Facts — Single-Window Multi-Tab Proof (`1, 2, 5, 10` Tabs)

Both **single-process** and **`-M` multiprocess** Servo `v0.9.0` opened **all 10 independent tabs inside ONE browser window** with **`errors = []`**, distinct DOM titles (`Phase 13.0 Mixed Interactive`, `Light Page`, `JS Heavy`, `Image Heavy`), working tab activation (`2.19–28.53 ms`), working active scroll (`window.scrollTo`), and clean tab closure (`10 → 1` tab)!

### Mixed Scenario Comparison (`1` Shared Window, `1280×720`)

| Stage | Servo `1P` Procs / Threads | Servo `1P` **Private** | Servo `1P` **WS** | Servo `1P` **GPU Ded.** | Servo `-M` Procs / Threads | Servo `-M` **Private** | Servo `-M` **WS** | Servo `-M` **GPU Ded.** |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **Idle `about:blank`** | `1 / 98` | `230.79 MB` | `180.91 MB` | `67.82 MB` | `2 / 114` | `239.43 MB` | `222.96 MB` | `59.38 MB` |
| **1 tab** | `1 / 101` | `278.34 MB` | `197.41 MB` | `107.92 MB` | `3 / 144` | `325.43 MB` | `310.48 MB` | `107.92 MB` |
| **2 tabs** | `1 / 103` | `292.33 MB` | `202.23 MB` | `108.60 MB` | `5 / 198` | `397.96 MB` | `453.45 MB` | `108.10 MB` |
| **5 tabs** | `1 / 109` | `390.04 MB` | `257.95 MB` | `127.53 MB` | `11 / 372` | `683.02 MB` | `962.04 MB` | `125.77 MB` |
| **10 tabs** | **`1 / 119`** | **`517.50 MB`** | **`309.16 MB`** | **`153.71 MB`** | **`21 / 661`** | **`1,080.89 MB`** | **`1,763.80 MB`** | **`119.65 MB`** |
| **After close → 1 tab (imm.)** | `1 / 99` | `378.18 MB` | `240.97 MB` | `127.65 MB` | `3 / 140` | `392.74 MB` | `317.34 MB` | `149.66 MB` |
| **After close → 1 tab (5s)** | `1 / 99` | **`331.33 MB`** | **`235.82 MB`** | `127.77 MB` | **`3 / 140`** | **`374.21 MB`** | **`314.72 MB`** | `149.66 MB` |

- **Tab-switch latency (10 switches):** `1P` = `2.33–28.53 ms` (median `15.8 ms`); `-M` = `2.19–20.11 ms` (median `2.8 ms`!).
- **Active scroll CPU delta (`15` scroll steps):** `1P` = `78.2 ms`; `-M` = `171.9 ms`.
- **WebDriver ready latency:** `1P` = `1,137.3 ms`; `-M` = `1,064.7 ms`.

---

## 2. Experimental Observations — The Root Cause of `-M` RAM Blowup!

1. **Single-Process Architecture A crushes the Phase 12 gap:** Moving from 10 separate windows (`2,814.11 MB` Private / `1,146.91 MB` GPU VRAM in Phase 12) to **1 window with 10 real tabs** cut Private Bytes by **`5.4×`** (`517.50 MB`) and Dedicated GPU VRAM by **`7.5×`** (`153.71 MB`), **beating Brave's Phase 12 `532.93 MB` Private / `1,145.02 MB` WS**.
2. **Why `-M` Multiprocess hit `1,080.89 MB` Private / `21` Processes / `661` Threads:**
   - Every single tab spawned **TWO** `--content-process` children (`~37–51 MB` Private / `~28–30` threads each), yielding **`1` browser + `20` content processes = `21` processes** even though all 10 tabs visited `http://127.0.0.1:18130` (same origin!).
   - Our live DLL audit ([SERVO-WINDOWS-DISTRIBUTION-AUDIT.md](SERVO-WINDOWS-DISTRIBUTION-AUDIT.md)) proved **every `--content-process` eagerly loads ~50 GStreamer/FFmpeg/OpenSSL-1.1.x DLLs** (`avcodec-59.dll` `92.73 MB`, `libcrypto-1_1-x64.dll`, etc.) even on `about:blank` / `example.com`!
3. **Clean Resource Reclamation:** Closing 9 tabs (`10 → 1`) killed **18 of 20** child processes cleanly (`21 → 3` procs) and reclaimed **`706.68 MB` Private** (`1,080.89 → 374.21 MB`) in `-M` mode and **`186.17 MB` Private** in `1P` mode!

## 3. Hypotheses & Unresolved Questions
- **Hypothesis:** Disabling `media-gstreamer` AND pooling/reusing same-origin content processes (plus closing the initial `about:blank` pipeline process on navigation) could drop `-M` 10-tab Private Bytes well below `800 MB`.
- **Unresolved Question:** Whether the extra 10 child processes in `-M` come from initial `about:blank` WebDriver tabs remaining alive (BFCache/history) or from per-pipeline spawning policy in `servo-constellation`.
