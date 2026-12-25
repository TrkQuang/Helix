# Báo cáo Phân bổ Bộ nhớ (`MEMORY-ATTRIBUTION-REPORT`) — Helix Browser Phase 15

**Phạm vi:** Work Package A (`memory-eng`) — phân tách trách nhiệm tiêu thụ RAM theo vai trò tiến trình trên Windows 11 (`PROCESS_MEMORY_COUNTERS_EX2`), dựa trên baseline thực tế của Phase 14.3 và nâng cấp công cụ đo của Phase 15.  
**Nhánh làm việc:** `feature/phase-15-browser-productization`  
**Phần cứng tham chiếu:** Intel Core i5-12500H · `8 GB DDR4-3200` single-channel · RTX 3050 Laptop `4 GB` + Intel UHD · Windows 11 25H2 Pro x64 · Brave Stable `159.1.101.68`.

---

## 1. Phân loại trạng thái bằng chứng

| Hạng mục | Trạng thái | Ghi chú |
|---|---|---|
| Dữ liệu baseline GUI-vs-GUI Phase 14.3 (`docs/phase-14.3/data/gui_vs_brave_comparison.txt`) | **TESTED (Baseline 14.3)** | Đo thực tế trên bản Release MSVC `1280x760` GPU native (`gpu-wgl-d3d11`) |
| Nâng cấp `memory_profiler.rs` tách vai trò `Browser / Renderer / MediaUtility / Gpu / OtherChild` | **IMPLEMENTED** | `#![forbid(unsafe_code)]`, `0` `.unwrap()`, `0` `transmute` |
| Cấu trúc GPU memory (`gpu_dedicated_bytes`, `gpu_shared_bytes`, cờ `gpu_counters_queried`) | **IMPLEMENTED** | Trung thực: trả `"N/A"` / `false` khi chưa truy vấn PDH/DXGI |
| Bộ đếm `after_close_delta_bytes` (idle-recovery delta) & `BoundedSampleLog` | **IMPLEMENTED** | Tính bằng `i128` clamp sang `i64`, không tràn số |
| Nâng cấp `memory_benchmark.rs` hỗ trợ kịch bản A–L + xuất JSON/CSV/Markdown | **IMPLEMENTED** | Dùng `Win32_Process` cache theo PID ở ranh giới checkpoint |
| Unit/integration tests `crates/helix-servo-shell/tests/phase15_memory_attribution.rs` | **IMPLEMENTED / NOT_TESTED** | Đã viết xong; chờ Coordinator chạy `cargo test` tuần tự (quy tắc 8 GB RAM) |
| Chạy lại benchmark A–L + đo VRAM live PDH/DXGI trong Phase 15 | **NOT_TESTED** | Sẽ thực hiện bởi Coordinator / `qa-release` (Wave 2) sau khi build Release |

---

## 2. Phân tích dữ liệu baseline thực tế Phase 14.3 (`gui_vs_brave_comparison.txt`)

Tất cả số liệu dưới đây trích nguyên bản từ [`gui_vs_brave_comparison.txt`](../phase-14.3/data/gui_vs_brave_comparison.txt) và [`release_gpu_gui_stats.txt`](../phase-14.3/data/release_gpu_gui_stats.txt).

### 2.1. Tổng quan Helix vs Brave Stable `159.1.101.68`

| Kịch bản | Helix Procs | Helix Priv (MB) | Helix WS Sum (MB) | Helix Threads | Helix Handles | Brave Procs | Brave Priv (MB) | Brave WS Sum (MB) | Chênh lệch Priv (Helix − Brave) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `about:blank` (idle) | 3 | **238.23** | **162.10** | 83 | 1 317 | 7 | 221.54 | 376.37 | +16.69 MB (+7.5%) |
| `1 tab idle` | 3 | 240.79 | 162.32 | 83 | 1 317 | — | — | — | — |
| `5 tabs idle` | 7 | **297.19** | **305.53** | 163 | 2 569 | 11 | 299.55 | 544.84 | **−2.36 MB (−0.8%)** |
| `10 tabs idle` | 12 | **360.52** | **479.79** | 263 | 4 134 | 16 | 397.98 | 750.47 | **−37.46 MB (−9.4%)** |
| `480p` H.264+AAC loop | 4 | 367.78 | 276.29 | 123 | 2 074 | 8 | 315.75 | 502.38 | +52.03 MB (+16.5%) |
| `720p` H.264+AAC loop | 4 | 380.54 | 276.04 | 122 | 2 065 | 8 | 314.65 | 506.93 | +65.89 MB (+20.9%) |
| `1080p` H.264+AAC loop | 4 | **414.55** | **291.01** | 122 | 2 065 | 8 | 364.54 | 521.83 | +50.01 MB (+13.7%) |
| `10 tabs + 1 video (480p)` | 14 | **493.99** | **617.79** | 322 | 5 197 | 17 | 403.14 | 799.41 | +90.85 MB (+22.5%) |

> **Lưu ý về Working Set (`WS Sum`):** Tổng `WorkingSetSize` cộng trùng các trang DLL/EXE chia sẻ giữa nhiều tiến trình (ví dụ ở kịch bản 10 tabs, 10 tiến trình renderer cộng thêm ~20–22 MB trang chia sẻ mỗi tiến trình). Chỉ số phản ánh đúng áp lực commit thực tế là **Private Bytes**, và trên Windows 11 cần bổ sung **PrivateWorkingSetSize** (`PROCESS_MEMORY_COUNTERS_EX2`) để loại bỏ double-counting.

### 2.2. Bóc tách chi tiết theo vai trò tiến trình (Process Role Attribution)

Trong script PowerShell Phase 14.3 (`tools/phase14_3_bench.ps1`), mọi tiến trình không mang cờ `--media-process` hoặc `--content-process` bị gom thành nhãn `browser`. Thực tế mỗi mẫu Helix có **1 tiến trình chính** (~222.7–260.7 MB Priv) và **1 tiến trình phụ nhỏ không mang cờ** (~2.7–2.8 MB Priv / ~14.5–14.6 MB WS, khả năng cao là `conhost.exe` hoặc helper shell). Bảng dưới đây tách đúng theo bản chất:

| Kịch bản Helix (Phase 14.3) | Browser Chính Priv / WS (MB) | Tiến trình phụ nhỏ* Priv / WS (MB) | Renderers (số lượng) — Tổng Priv / TB mỗi tab (MB) | Media Utility Priv / WS (MB) | Tổng Priv (MB) | Tỷ trọng Browser / Renderer / Media |
|---|---:|---:|---:|---:|---:|---|
| `about:blank` | 222.7 / 114.1 | 2.7 / 14.5 | (1) 12.8 / 12.8 | 0 / 0 | 238.23 | **93.5%** / 5.4% / 0% *(phụ 1.1%)* |
| `1 tab idle` | 225.5 / 114.5 | 2.7 / 14.5 | (1) 12.6 / 12.6 | 0 / 0 | 240.79 | 93.6% / 5.2% / 0% *(phụ 1.1%)* |
| `5 tabs idle` | 230.9 / 119.8 | 2.7 / 14.5 | (5) 63.7 / **12.74** | 0 / 0 | 297.19 | 77.7% / 21.4% / 0% *(phụ 0.9%)* |
| `10 tabs idle` | 230.6 / 121.4 | 2.7 / 14.5 | (10) 127.2 / **12.72** | 0 / 0 | 360.52 | 64.0% / 35.3% / 0% *(phụ 0.7%)* |
| `480p` video | 256.0 / 129.2 | 2.7 / 14.5 | (1) 13.6 / 13.6 | **95.5 / 96.2** | 367.78 | 69.6% / 3.7% / **26.0%** *(phụ 0.7%)* |
| `720p` video | 259.8 / 126.4 | 2.7 / 14.5 | (1) 13.7 / 13.7 | **104.3 / 98.3** | 380.54 | 68.3% / 3.6% / **27.4%** *(phụ 0.7%)* |
| `1080p` video | 260.0 / 127.1 | 2.7 / 14.5 | (1) 13.8 / 13.8 | **138.0 / 113.0** | 414.55 | 62.7% / 3.3% / **33.3%** *(phụ 0.7%)* |
| `10 tabs + 1 video` | 260.7 / 129.4 | 2.8 / 14.6 | (11) 140.2 / **12.75** | **90.4 / 92.7** | 493.99 | 52.8% / 28.4% / **18.3%** *(phụ 0.6%)* |

*\*Ở Phase 15, `ProcessRole::from_cmdline` đã sửa lỗi phân loại: tiến trình con không mang cờ `--media-process` / `--content-process` / `--type=gpu` sẽ vào `ProcessRole::OtherChild`, không bao giờ bị tính nhầm vào `Browser Process`.*

### 2.3. Chi phí GPU VRAM tham chiếu (từ `media_benchmark_release.txt`)

Dù `gui_vs_brave_comparison.txt` chưa gắn bộ đếm DXGI/PDH theo từng PID GUI, số đo từ `media_benchmark_release.txt` (Phase 14.3, bản Release D3D11 RTX 3050) cho biết chi phí VRAM của Media Utility Process:

| Độ phân giải | Media Utility Priv (MB) | Media Utility WS (MB) | GPU Dedicated VRAM (MB) | GPU Shared RAM (MB) |
|---|---:|---:|---:|---:|
| `480p` | 109.05 | 107.68 | **19.79** | 26.31 |
| `720p` | 138.39 | 102.37 | **33.94** | 34.09 |
| `1080p` | 198.61 | 131.12 | **64.54** | 58.39 |

Trong `release_gpu_gui_stats.txt`, cả 4 kịch bản GUI (`480p`, `720p`, `1080p`, `10+1`) đều báo `cpu_fallback_frames=0`, `cpu_readback_frames=0`, `active_pools=0`, `in_use_slots=0` khi đóng cửa sổ.

---

## 3. Nhận định kỹ thuật cốt lõi (Key Attribution Findings)

1. **Đòn bẩy lớn nhất khi idle là `Browser Process` (~222.7 MB Private Bytes ở `about:blank`):**  
   Brave chỉ dùng `44.4 MB` cho Browser process (nhưng tách GPU process riêng `113.6 MB` + utility `26.5 MB` → tổng phần nền `187.7 MB`). Ngược lại, Helix gộp **Browser + WebRender + OpenGL/Surfman + WGL-D3D11 Interop + Network + Constellation + SpiderMonkey Host** vào một tiến trình duy nhất (`222.7 MB` idle, tăng lên `~260 MB` khi kích hoạt đường GPU video). Đây là nguyên nhân chính khiến Helix cao hơn Brave `+16.69 MB` ở `about:blank`.
2. **Chi phí mỗi tab renderer idle của Helix đang RẤT cạnh tranh (`~12.7 MB` Priv/tab):**  
   Từ 1 tab → 5 tabs → 10 tabs idle, Helix chỉ tăng tuyến tính **~12.7 MB Private Bytes/tab** (thấp hơn Brave ~16.3–20.1 MB/tab ở `10 tabs`). Nhờ đó ở 5 tabs Helix đã **ngang Brave** (`−2.36 MB`) và ở 10 tabs **thấp hơn Brave `37.46 MB` (`−9.4%`)**.
3. **Chênh lệch ở kịch bản video (`+50–66 MB`) chủ yếu đến từ `Media Utility Process` + runtime WMF/D3D11 riêng:**  
   - Brave tái sử dụng GPU process có sẵn để giải mã video (480p: `gpu` tăng từ `113.6` lên `202.1 MB`, thêm `utility` `8.9 MB` → chênh lệch video chỉ `~94 MB` trên nền idle).
   - Helix cô lập hoàn toàn **Media Utility Process (`AppContainer`, `Caps=0`, `Job=512 MiB`)**, nên mang thêm một bản sao runtime **WMF (`mfplat`/`mfreadwrite`), D3D11 device riêng, WASAPI, và IPC shared texture pool** (`95.5 MB` ở 480p, `104.3 MB` ở 720p, `138.0 MB` ở 1080p), đồng thời Browser process tăng thêm `~33–37 MB` (`222.7 → 260.0 MB`) cho GL/WGL context & interop. Đây là **đánh đổi có chủ đích giữa bảo mật cách ly media và ~50 MB Private Bytes**.
4. **Hạn chế quan sát được ở `engine.rs`:**  
   `ServoShell::snapshot_metrics()` hiện đặt `gpu_memory_bytes: None` và `image_cache_bytes: None`, đồng thời chưa gọi `servo::Servo::create_memory_report(&self, GenericCallback<MemoryReportResult>)` (API có sẵn trong `servo-0.9.0/servo.rs:1193`). Do đó, phần `222.7 MB` trong Browser Process hiện mới nhìn thấy ở mức OS (`Private Bytes` / `WorkingSetSize`), chưa tách được sâu thành **WebRender / Texture Cache / Font Cache / SpiderMonkey / Network / Shader Driver**.

---

## 4. Các nâng cấp công cụ đã triển khai trong Phase 15

### 4.1. `crates/helix-servo-shell/src/memory_profiler.rs` (**IMPLEMENTED**)
- Thêm `ProcessRole` (`Browser`, `Renderer`, `MediaUtility`, `Gpu`, `OtherChild`) và hàm `ProcessRole::from_cmdline(&str)`.
- Thêm `GpuMemoryCounters` với cờ `queried: bool` (không bao giờ đánh đồng "chưa đo" thành `0 MB VRAM`).
- Thêm `ChildProcessHint`, `RoleMemoryTotals`, `MemoryAttributionBreakdown`, và `BoundedSampleLog`.
- Mở rộng `ProcessMemoryRow` và `BrowserMemorySample`:
  - Giữ nguyên 100% chữ ký `MemoryProfiler::sample_tree` và `MemoryProfiler::write_csv` để tương thích ngược với `window.rs`.
  - Thêm `sample_tree_with_hints`, `apply_row`, `recompute_attribution`, `set_idle_recovery_baseline`, `compute_idle_recovery_delta`, `to_markdown_table`, `to_per_process_markdown_table`, `write_json`, `write_markdown_report`.
  - Giữ nguyên 13 cột CSV cũ ở đầu và nối thêm 10 cột attribution (`media_count..after_close_delta_mb`).
  - JSON giữ nguyên mọi khóa cũ và bổ sung `attribution` + `processes` + `after_close_delta_bytes`.
- Bổ sung `truncate_bounded` an toàn UTF-8 (`MAX_LABEL_CHARS = 96`) và mở rộng `json_escape` (`\"`, `\\`, `\n`, `\r`, `\t`, ký tự điều khiển).

### 4.2. `crates/helix-servo-shell/src/bin/memory_benchmark.rs` (**IMPLEMENTED**)
- Hỗ trợ đầy đủ danh mục kịch bản **A–L** (lưu ý trung thực: `A_startup_0_tabs` hiện chạy `helix://newtab` do `main.rs:259` chưa có cờ mở 0 tab).
- Tách vai trò tiến trình bằng `Win32_Process` có cache theo PID chỉ tại ranh giới checkpoint (không spawn PowerShell trong vòng poll 500 ms).
- Kịch bản `I`/`J` kiểm tra `--video-mp4 <path>` và báo `SKIPPED (BLOCKED: missing --video-mp4 <path>)` trung thực nếu thiếu tệp MP4 thay vì giả lập.
- Kịch bản `K` dùng cờ `--lifecycle-test` có sẵn để đọc `LIFECYCLE_JSON=` và tính đúng `after_close_delta_bytes = closed_all_15s - open_all`.
- Kịch bản `L` chạy lặp nhiều đợt mở/đóng (mặc định `100` tabs hoặc `--cycles N`, `--quick` = `10` tabs).
- Loại bỏ toàn bộ `.unwrap()` / `.expect()` runtime trong runner và xuất đồng thời `.json`, `.csv`, `.md`.

---

## 5. Giới hạn đã biết (Known Limitations)

- `crates/helix-servo-shell` áp `#![forbid(unsafe_code)]`, nên chưa gọi trực tiếp DXGI `QueryVideoMemoryInfo` / PDH GPU counters hoặc `NtQueryInformationProcess` từ Rust trong crate này. Nếu muốn lấy VRAM live theo PID trong `sample_tree`, cần bổ sung hàm an toàn đã kiểm toán bên `helix-sandbox` (chỉ crate được phép `unsafe`).
- Chưa đo được heap nội bộ bên trong `Browser Process` (WebRender, font cache, GL driver, SpiderMonkey) cho tới khi `engine.rs` nối `Servo::create_memory_report`.
- Số đo Phase 15 A–L chưa được chạy trên bản Release mới (`NOT_TESTED`); báo cáo này dùng baseline thực đã xác minh của Phase 14.3.
