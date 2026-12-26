# Benchmark Bộ nhớ Phase 16 & So sánh Công bằng với Brave (`PHASE-16-MEMORY-BENCHMARK`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`)
- **Ngày tổng hợp:** `2026-12-26`
- **Cấu hình máy đo:** Windows 11 Pro x64, Core i5-12500H, `8 GB DDR4-3200`, NVIDIA GeForce RTX 3050 Laptop `4 GB` (`luid=0xfee3`).
- **Đối chứng:** Brave Stable **`159.1.101.68`** (chạy profile tạm độc lập, tuyệt đối không chạm profile cá nhân của người dùng).
- **Nguồn dữ liệu gốc:**
  - [mem_bench_release.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/mem_bench/mem_bench_release.md) (kèm `.json`, `.csv`)
  - [gui_vs_brave_p16.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/gui_vs_brave_p16.txt)
  - [release_gpu_gui_p16.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/release_gpu_gui_p16.txt)
- **Tài liệu liên quan:** [PHASE-16-STABILITY-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-STABILITY-REPORT.md), [PHASE-16-MEDIA-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-MEDIA-REPORT.md)

> **Nguyên tắc đo lường:** Tách bạch rõ `Private Bytes`, `Working Set (WS) Total`, `WS Private`, và `GPU Dedicated/Shared`. Giá trị không truy vấn được được ghi trung thực là `N/A`.

---

## 1. Benchmark Bộ nhớ Tự động Headless (`A–L`, `memory_benchmark.exe`)

Chế độ: `headless`, `multiprocess = true`, `Actual churn tabs (L): 10 (requested 10)` — đã sửa nhãn kịch bản `L` phản ánh đúng số tab thực tế (`364143f`).

| Kịch bản | Procs | Browser MB | Renderer MB | Media MB | Total Priv MB (med/p95) | WS Total MB (med) | WS Priv MB (med) | Threads | Handles | Recovery Delta | Ghi chú |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `A_startup_0_tabs` | 1 | 113.30 | 0.00 | 0.00 | 113.30 / 113.30 | 93.64 | 50.29 | 44 | 714 | `N/A` | Mặc định mở `helix://newtab` khi không có `--tab` (chưa có cờ 0-tab). |
| `B_1_blank_tab` | 2 | 121.41 | 12.61 | 0.00 | 134.02 / 134.02 | 132.28 | 59.11 | 69 | 1,056 | `N/A` | 1 tab `about:blank` nền. |
| `C_5_blank_tabs` | 6 | 179.94 | 63.42 | 0.00 | 243.36 / 243.36 | 275.31 | 91.79 | 149 | 2,302 | `N/A` | 5 tab `about:blank` nhàn rỗi (~12.68 MB Priv/renderer). |
| `D_10_blank_tabs` | 11 | 182.91 | 126.38 | 0.00 | 309.29 / 309.29 | 444.66 | 124.91 | 249 | 3,849 | `N/A` | 10 tab `about:blank` nhàn rỗi (~12.64 MB Priv/renderer). |
| `E_5_ordinary_sites_local` | 2 | 242.88 | 14.82 | 0.00 | 257.71 / 257.71 | 155.36 | 73.64 | 71 | 1,176 | `N/A` | 5 trang HTML/CSS cục bộ cùng origin (tái sử dụng renderer). |
| `F_10_ordinary_sites_local` | 2 | 246.88 | 19.06 | 0.00 | 265.95 / 265.95 | 158.89 | 77.38 | 71 | 1,272 | `N/A` | 10 trang cục bộ cùng origin. |
| `G_js_heavy_local` | 2 | 180.28 | 33.17 | 0.00 | 213.45 / 213.45 | 167.53 | 85.47 | 71 | 1,091 | `N/A` | `16 MiB Uint8Array` + 600 DOM nodes; `Growth = +0.00 MB/min`. |
| `H_images_20png_local` | 2 | 207.12 | 20.29 | 0.00 | 227.41 / 227.41 | 163.17 | 81.71 | 71 | 1,089 | `N/A` | 20 ảnh PNG `256x256`; `Growth = +0.00 MB/min`. |
| `I_video_playback_local` | 3 | 181.58 | 15.39 | 111.38 | 308.35 / 308.35 | 260.90 | 122.78 | 109 | 2,083 | `N/A` | Phát MP4 H.264/AAC cục bộ (headless). |
| `J_10_tabs_plus_video_local` | 13 | 187.20 | 142.04 | 107.95 | 437.19 / 437.19 | 601.65 | 186.85 | 309 | 5,195 | `N/A` | 10 tab `about:blank` + 1 tab video MP4 cục bộ. |
| `K_close_all_recovery` | 2 | 183.00 | 15.17 | 0.00 | 198.16 / 198.16 | 150.10 | 69.92 | 71 | 1,172 | **`-17.68 MB`** | Mở 5 site, đóng nửa (15s), đóng hết (15s). |
| `L_open_close_10_tabs` | 2 | 248.63 | 18.89 | 0.00 | 267.52 / 267.52 | 159.16 | 77.44 | 71 | 1,267 | **`-26.95 MB`** | `1 wave x 10 tabs = 10 actual tabs`. |

*Lưu ý:* Trong chế độ `headless` (`SoftwareRenderingContext`), cột `GPU Ded MB` là `N/A` ở cả 12 kịch bản.

---

## 2. So sánh Công bằng GUI-vs-GUI (`A–J`): Helix Release vs Brave Stable `159.1.101.68`

Cả hai đều chạy cửa sổ GUI gốc (`1280x760`, GPU hardware, **không** `--headless`). Helix chạy trên `RENDER_BACKEND=gpu-wgl-d3d11 adapter="NVIDIA GeForce RTX 3050 Laptop GPU" luid=0xfee3 interop=true`.

| Kịch bản | Helix Procs | Helix Priv MB | Helix WS MB | Helix WS Priv MB | Helix GPU Ded/Shr MB | Brave Procs | Brave Priv MB | Brave WS MB | Brave WS Priv MB | Brave GPU Ded/Shr MB | Chênh lệch Priv (Helix − Brave) | Chênh lệch WS (Helix − Brave) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `A_EMPTY_BROWSER`\* | **2**\* | **236.70**\* | **146.01**\* | `N/A`\* | `N/A`\* | 7 | 216.55 | 372.83 | 88.17 | 64.33 / 2.75 | **+20.15 MB** | **−226.82 MB** |
| `B_5_BLANK_TABS` | 6 | **292.17** | **292.24** | **103.52** | 96.33 / 24.62 | 11 | 293.72 | 546.08 | 130.19 | 64.83 / 2.92 | **−1.55 MB** | **−253.84 MB** |
| `C_10_BLANK_TABS` | 11 | **356.27** | **466.69** | **137.32** | 96.33 / 24.62 | 16 | 395.29 | 757.51 | 183.57 | 72.71 / 3.13 | **−39.02 MB** | **−290.82 MB** |
| `D_5_LOCAL_SITES` | 2 | 315.61 | **170.98** | **86.26** | 144.89 / 27.62 | 11 | 312.55 | 595.74 | 141.14 | 72.48 / 3.03 | +3.06 MB | **−424.76 MB** |
| `E_JS_HEAVY` | 2 | 279.93 | **185.24** | **98.68** | 114.38 / 25.62 | 7 | 247.86 | 417.57 | 114.79 | 68.80 / 2.94 | +32.07 MB | **−232.33 MB** |
| `F_1080P_VIDEO` | 3 | 456.31 | **316.93** | **174.06** | 193.42 / 97.78 | 8 | 339.10 | 524.55 | 175.91 | 79.62 / 26.07 | +117.21 MB | **−207.62 MB** |
| `G_10_TABS_PLUS_VIDEO` | 13 | 492.46 | **619.86** | 194.89 | 132.40 / 51.35 | 17 | 410.84 | 804.46 | 190.25 | 71.96 / 2.94 | +81.62 MB | **−184.60 MB** |
| `H_BACKGROUND_IDLE` | 2 | **308.62** | **165.39** | **80.88** | 148.39 / 22.62 | 11 | 329.25 | 606.81 | 157.97 | 72.48 / 3.03 | **−20.63 MB** | **−441.42 MB** |
| `I_MULTI_ORIGIN` | 6 | 373.91 | **328.32** | **113.49** | 148.39 / 25.62 | 11 | 339.29 | 619.20 | 165.50 | 72.48 / 3.39 | +34.62 MB | **−290.88 MB** |
| `J_CLOSE_TABS_CLEANUP` | 2 | 307.86 | 166.12 | 81.55 | 148.39 / 22.62 | 11 | 310.29 (before) | 593.36 (before) | 137.81 | 72.54 / 3.03 | `N/A`\*\* | `N/A`\*\* |

### Ghi chú trung thực cho hai điểm bất thường đo lường
- **\*`HELIX_A_EMPTY_BROWSER`:** Lần đo gốc trong batch `A–J` ghi nhận `procs=0` do đua thời gian `6.5s` lúc đóng cửa sổ (log `release_gpu_gui_p16.txt` xác nhận tiến trình thực tế chạy sạch: `exit=0, elapsed_ms=7023.83, private_B=232,878,080 (222.09 MiB), ws_B=119,271,424 (113.75 MiB)`). Phép đo kiểm chứng lại **`HELIX_A_EMPTY_BROWSER_REVERIFY`** (`auto_close=10s`, `--private`) thu được mẫu tiến trình thực: `procs=2, priv=236.70 MB, ws=146.01 MB, threads=74, handles=1098` (`browser=223.9 MB`, `renderer=12.8 MB`).
- **\*\*`BRAVE_J_CLOSE_TABS_CLEANUP`:** `after_close_delta=N/A` vì Brave CLI không hỗ trợ đóng từng tab tự động mà không chiếm focus bàn phím toàn hệ thống (tuân thủ nguyên tắc an toàn không cướp focus); để tham chiếu có thể so `BRAVE_J_BEFORE_CLOSE_5_SITES` (`310.29 MB Priv / 593.36 MB WS`) với nền `BRAVE_A_EMPTY_BROWSER` (`216.55 MB Priv / 372.83 MB WS`).

---

## 3. Phân tích Attribution theo vai trò tiến trình

- **Chi phí tiến trình Browser gốc (GPU + Servo Constellation + WebRender):** `~224–305 MB Private` trên GUI (Brave tách thành `browser ~45–74 MB` + `gpu ~115–217 MB` + `utility ~22–33 MB` + `child ~3.2 MB` = `~185–327 MB`, rất tương đương!).
- **Chi phí mỗi Renderer (`about:blank`):**
  - Helix: **`~12.6–13.0 MB Private` / `~34–35 MB WS` / `~6.6 MB WS Priv`** (mức tăng `5 → 10` tab trống chỉ là **`+64.10 MB Priv`**, tức `~12.8 MB/tab`!).
  - Brave: **`~16.3–19.0 MB Private` / `~39–43 MB WS` / `~8.2–10.9 MB WS Priv`** (`5 → 10` tab trống tăng **`+101.57 MB Priv`**).
- **Lý do Helix cao hơn Brave ở `1080p` (`+117.21 MB Priv`):** tiến trình Media Utility riêng của Helix (`media(n=1): priv=163.4 MB, ws=136.7 MB, ws_priv=77.9 MB`) cộng `GPU Ded=193.42 MB` (`cpu_fallback=0, cpu_readback=0`). Đây là điểm cần tối ưu nhất trong các phase tiếp theo.
- **Số luồng & handle:** Ở mọi kịch bản `A–I`, Helix dùng **ít tiến trình, ít thread và ít handle hơn Brave đáng kể** (ví dụ `C_10_BLANK_TABS`: `11 procs / 254 threads / 3,925 handles` so với `16 procs / 289 threads / 6,168 handles`).

---

## 4. Điểm cần lưu ý & Giới hạn

- Các kịch bản `A–J` trên web nội bộ (`127.0.0.1` / `localhost`) không đại diện cho các SPA mạng xã hội nặng (`discord` marketing trên web thật đạt `684.48 MiB Priv` trong `web_compat_results.txt`).
- `GPU Ded/Shr` của Helix ở `F_1080P_VIDEO` (`193.42 / 97.78 MB`) cao hơn Brave (`79.62 / 26.07 MB`) do WMF + pool D3D11 shared texture chưa tinh gọn thêm.
- Kết quả soak dài hạn xem tại [PHASE-16-STABILITY-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-STABILITY-REPORT.md).

---

## 5. Benchmark A/B Helix Native Shields (`A–I`) & Soak `2×180s` với Shields

Nguồn: [shields_ab_bench.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_ab_bench.txt), [soak_idle_shields_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_idle_shields_180s.txt), [soak_mixed_shields_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_mixed_shields_180s.txt). Chi tiết đầy đủ tại [PHASE-16-SHIELDS-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SHIELDS-REPORT.md).

### 5.1. Overhead Shields (`A–I`, `-M --headless --private`, `BOTTLES_LEAKED_SCENARIOS=0`)

| Kịch bản | `priv_B` (`MB`) | `ws_B` (`MB`) | `cpu%` | `rules` | `load_ms` | `eval` / `blk` / `cos` | `med` / `p95` (µs) | `srv_hits` |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `A_DISABLED_AD_HEAVY` | `228,581,376` (`217.99`) | `119,898,112` (`114.34`) | `N/A` | 0 | 0 | 27 / 0 / 0 | 0.9 / 21.5 | `23 (ads=11,trk=5,pg=2,as=1,tp=4)` |
| `B_DEFAULT_BUNDLED_AD_HEAVY` | `223,223,808` (`212.88`) | `104,800,256` (`99.95`) | `1.6%` | 112 | 2 | 26 / 5 / 1 | 7.6 / 133.6 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` |
| `C_MULTI_LIST_AD_HEAVY` | `226,050,048` (`215.58`) | `120,918,016` (`115.32`) | `0%` | 2,681 | 7 | 26 / 5 / 1 | 12.7 / 128.9 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` |
| `D_5TABS_AD_HEAVY_OFF` | `231,768,064` (`221.03`) | `122,781,696` (`117.09`) | `0%` | 0 | 0 | 135 / 0 / 0 | 1.0 / 13.5 | `112 (ads=53,trk=25,pg=9,as=5,tp=20)` |
| `D_5TABS_AD_HEAVY_ON` | `226,770,944` (`216.27`) | `122,458,112` (`116.79`) | `1.6%` | 123 | 1 | 130 / 25 / 5 | 9.1 / 47.2 | `90 (ads=45,trk=25,pg=0,as=0,tp=20)` |
| `E_JS_HEAVY_OFF` | `207,855,616` (`198.23`) | `116,580,352` (`111.18`) | `0%` | 0 | 0 | 16 / 0 / 0 | 1.5 / 22.1 | `15 (ads=6,trk=8,pg=1,as=0,tp=0)` |
| `E_JS_HEAVY_ON` | `208,261,120` (`198.61`) | `117,485,568` (`112.04`) | `1.6%` | 123 | 0 | 16 / 1 / 1 | 7.6 / 86.8 | `14 (ads=6,trk=8,pg=0,as=0,tp=0)` |
| `F_IMAGE_GRID_OFF` | `248,213,504` (`236.71`) | `123,457,536` (`117.74`) | `1.6%` | 0 | 0 | 35 / 0 / 0 | 1.5 / 12.5 | `8 (ads=4,trk=2,pg=0,as=0,tp=2)` |
| `F_IMAGE_GRID_ON` | `249,286,656` (`237.74`) | `123,768,832` (`118.04`) | `1.6%` | 123 | 1 | 35 / 2 / 1 | 3.7 / 24.7 | `6 (ads=2,trk=2,pg=0,as=0,tp=2)` |
| `G_YOUTUBE_OFF` | `281,690,112` (`268.64`) | `147,927,040` (`141.07`) | `148.4%` | 0 | 0 | 56 / 0 / 0 | 2.0 / 13.5 | `N/A` |
| `G_YOUTUBE_ON` | `254,717,952` (`242.92`) | `143,306,752` (`136.67`) | `81.2%` | 112 | 0 | 51 / 1 / 1 | 9.8 / 343.8 | `N/A` |
| `H_LIST_OVERHEAD_DEFAULT` | `222,973,952` (`212.64`) | `119,771,136` (`114.22`) | `1.6%` | 112 | 0 | 26 / 5 / 1 | 8.5 / 131.3 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` |
| `H_LIST_OVERHEAD_AB_SMALL` | `225,148,928` (`214.72`) | `122,884,096` (`117.19`) | `0%` | 123 | 1 | 26 / 5 / 1 | 6.4 / 65.0 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` |
| `H_LIST_OVERHEAD_MULTI_2K` | `225,742,848` (`215.29`) | `122,269,696` (`116.61`) | `0%` | 2,681 | 3 | 26 / 5 / 1 | 7.4 / 83.5 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` |
| `I_IDLE_15S_AFTER_FILTER_OFF` | `230,309,888` (`219.64`) | `121,143,296` (`115.53`) | `1.6%` | 0 | 0 | 27 / 0 / 0 | 1.8 / 26.5 | `23 (ads=11,trk=5,pg=2,as=1,tp=4)` |
| `I_IDLE_15S_AFTER_FILTER_ON` | `225,447,936` (`215.00`) | `120,668,160` (`115.08`) | `0%` | 123 | 1 | 26 / 5 / 1 | 8.9 / 77.4 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` |

*Tóm tắt:* Nạp `112 → 2,681` rule chỉ tốn `+2.65 MB Priv` (`H_DEFAULT 212.64 → H_MULTI_2K 215.29 MB`) và `3–7 ms`.

### 5.2. `2×180s` Soak với Shields (`--private`, `GPU WGL-D3D11`, `>180s: NOT_TESTED`)

| Kịch bản | `T=0s → T=180s` Priv | Delta / Slope | `T=0s → T=180s` WS | `SHIELDS_STATS` | `GPU_MEDIA_STATS` / Thoát |
|---|---:|---:|---:|---|---|
| `BROWSER_IDLE_SHIELDS_180S` (`5` procs) | `322.9 → 260.93 MB` | **`-61.97 MB`** (`-20.66 MB/min`) | `293.36 → 194.15 MB` (`-99.21 MB`) | `rules=112, eval=10, blk=0, cos=5, med=47.4, p95=96.1 µs` | `EXIT_CODE=0`, `BOTTLES_LEAKED=False` |
| `MIXED_WORKLOAD_SHIELDS_180S` (`6` procs) | `407.25 → 374.36 MB` | **`-32.89 MB`** (`-10.96 MB/min`) | `399.45 → 273.51 MB` (`-125.94 MB`) | `rules=112, eval=12, blk=0, cos=6, med=39.3, p95=62.5 µs` | `gpu_frames_ready=91, presented=93, cpu_fallback=0, cpu_readback=0`, `EXIT_CODE=0`, `BOTTLES_LEAKED=False` |
