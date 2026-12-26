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
