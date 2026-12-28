# BÁO CÁO HIỆU NĂNG: HELIX VS BRAVE STABLE (A–M), SOAK 5 PHÚT & MEDIA 1080P — PHASE 16.3

- **Binary Helix:** `crates\helix-servo-shell\target\release\helix-servo.exe` (`122,377,728` B ≈ `116.7 MiB`, Release `thin-LTO`, `subsystem = 2 Windows GUI`)
- **Đối thủ so sánh công bằng:** Brave Stable `C:\Users\lamgi\AppData\Local\BraveSoftware\Brave-Browser\Application\brave.exe` (cùng máy, cùng profile tạm cách ly)
- **Dữ liệu gốc:** [`bench_a_to_m.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/bench_a_to_m.txt), [`soak_5min.json`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/soak_5min.json), [`media_bench.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/media_bench.txt)

## 1. Benchmark A–M: Helix Release vs Brave Stable (cùng profile tạm cách ly)

> `priv_end` = Private Bytes cuối phiên; `ws_end` = Working Set cuối phiên; `growth` = Δ Private Bytes trong cửa sổ đo; `LEFTOVER_HELIX = 0`; `BOTTLES_LEAKED = 0`.

| Workload | Helix procs | Helix Priv (MiB) | Helix WS (MiB) | Helix growth (MiB) | Helix CPU% | Brave procs | Brave Priv (MiB) | Brave WS (MiB) | Brave CPU% | Nhận xét công bằng |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `A:1_blank` | 2 | 306.28 | **200.79** | +0.32 | **3.64%** | 7 | 286.59 | 398.37 | 192.82% | WS thấp hơn ~2×, CPU thấp hơn 53×; Priv cao hơn +19.7 MiB. |
| `B:5_blank` | 6 | **362.57** | **356.42** | **-0.74** | **1.56%** | 11 | 382.30 | 593.99 | 42.73% | Helix thắng cả Priv, WS, growth & CPU. |
| `C:10_blank` | 11 | **427.21** | **527.68** | **-1.00** | **0.52%** | 16 | 492.50 | 806.01 | 25.08% | Helix thắng cả Priv (-13%), WS (-35%), CPU (48×). |
| `D:5_real_sites` | 7 | 1,556.62 | 1,497.82 | +271.22 | **185.30%** | 11 | **698.11** | **1,026.45** | 196.22% | **Helix thua RAM:** Priv **2.23×** Brave (SpiderMonkey/WebRender trên 5 trang JS nặng). CPU ngang/thấp hơn chút. |
| `E:10_real_sites` | 13 | 2,398.36 | 2,580.20 | +160.55 | **180.51%** | 17 | **1,265.48** | **1,864.54** | 423.95% | **Helix thua RAM:** Priv **1.90×** Brave; nhưng CPU thấp hơn **2.35×**. |
| `F:js_heavy` | 1 | **242.98** | **145.57** | +0.25 | **1.04%** | 7 | 319.95 | 444.60 | 32.81% | Helix thắng toàn diện. |
| `G:long_scroll` | 1 | **243.48** | **145.41** | +0.08 | **0.00%** | 7 | 318.48 | 436.60 | 37.98% | Helix thắng toàn diện. |
| `H:youtube_720p_local` | 4 | **712.03** | **621.67** | **-16.38** | **6.64%** | 10 | 787.94 | 906.22 | 58.24% | Helix thắng Priv, WS & CPU (8.8×). |
| `I:youtube_1080p_local` | 4 | **675.88** | **591.11** | **-24.37** | **3.90%** | 11 | 758.49 | 886.98 | 267.86% | Helix thắng Priv, WS & CPU (68.7×). |
| `J:5_tabs_plus_video` | 9 | 786.29 | **796.85** | +96.61 | **104.17%** | 15 | **589.42** | 894.56 | 324.43% | Priv cao hơn Brave 1.33×; WS thấp hơn & CPU thấp hơn 3.1×. |
| `K:10_tabs_plus_video` | 14 | **820.72** | **971.51** | **-29.48** | **5.08%** | 20 | 839.15 | 1,228.61 | 20.66% | Helix thắng cả Priv, WS, growth & CPU (4.1×). |
| `L:devtools_open` | — | — | — | — | — | — | — | — | — | `NOT_TESTED` trong script tự động (xác minh unit test `phase16_2_devtools_native` 8/8). |
| `M:vietnamese_ime` | — | — | — | — | — | — | — | — | — | `NOT_TESTED` trong script tự động (xác minh unit test `phase16_2_ime_input` 8/8). |

> Lưu ý phương pháp: Cả hai trình duyệt đều chạy ở chế độ headless/automated cô lập trong cửa sổ ngắn; do đó `Memory Saver` mặc định (`idle = 300 s`) chưa kích hoạt discard trên `D`/`E`. Trong soak 5 phút thực tế bên dưới, RAM giảm ròng `-48.52 MiB`.

## 2. Soak 5 phút (5 trang web thật, GPU `NVIDIA GeForce GTX 1650`)

- `t=0`: `1,023.16 MiB` Private / `1,100.11 MiB` WS (`pids=7`, `CONHOST=0`)
- `t=5`: **`974.64 MiB` Private / `1,090.68 MiB` WS** (`Δ = -48.52 MiB`)
- Idle CPU% (`55 s` nghỉ mỗi phút): **`0.11% – 0.23%`** (12 logical CPUs)
- Active Scroll CPU% (`5 s` cuộn mỗi phút): **`0.03% – 0.15%`**
- `EXITED_EARLY = False`, `CLEAN_EXIT = True`, **`LEFTOVER_PROCESSES = 0`**

## 3. Media 1080p D3D11 Zero-Copy (`media_benchmark.exe --d3d11-bench`)

GPU chính: `NVIDIA GeForce GTX 1650` (`luid=0xf8ad`, `vram=3935MB`):

| Độ phân giải | Pipeline | Median (ms) | P95 (ms) | FPS | CPU Copy BW (MiB/s) |
|---|---|---:|---:|---:|---:|
| 480p | B: NV12 Shared (`30/30` VRAM) | 1.02 | 1.95 | 476.9 | 17.6 |
| 480p | C: NV12+GPU VP (shared) | 1.58 | 3.51 | 334.9 | **0.0** |
| 720p | B: NV12 Shared (`30/30` VRAM) | 0.48 | 1.34 | 1,018.5 | 39.6 |
| 720p | C: NV12+GPU VP (shared) | 0.73 | 5.52 | 777.5 | **0.0** |
| 1080p | A: BGRA8 CPU (HW) | 17.59 | 21.47 | 56.6 | 237.3 |
| 1080p | E: Software CPU | 20.15 | 29.80 | 47.5 | 237.3 |
| **1080p** | **B: NV12 Shared (`30/30` VRAM)** | **0.88** | 12.75 | **430.4** | 89.0 |
| **1080p** | **C: NV12+GPU VP (shared)** | **0.78** | 15.28 | **526.1** | **0.0** |

## 4. Khởi động & bộ nhớ trang đơn (Debug `before` vs Release `after`)

- `google_shields_on`: `init_ms` **`991.13 → 731.66 ms` (-26%)**, `working_set` **`163.7 → 139.5 MiB` (-14.8%)**, `private_bytes` **`276.8 → 271.5 MiB`**.
- `github_shields_on`: `init_ms = 668.19 ms`, `working_set = 233.6 MiB`, `private_bytes = 404.6 MiB`.
- `reddit_shields_on`: `init_ms = 742.31 ms`, `working_set = 180.5 MiB`, `private_bytes = 348.1 MiB`.
