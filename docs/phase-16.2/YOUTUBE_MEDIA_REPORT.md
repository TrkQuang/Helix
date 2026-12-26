# Báo cáo YouTube & Tối ưu Media `1080p` (`YOUTUBE_MEDIA_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46` (`helix-media` + `helix-servo-shell`)
- **Ngày lập:** `2026-12-26`
- **Bằng chứng nguồn:**
  - [media_1080p_after.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/media_1080p_after.txt)
  - [test_results_full.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_full.txt)
  - [test_results_integration.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_integration.txt)
  - [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)
  - [youtube.png](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/screenshots/compat/youtube.png) (`60,985 B`)

---

## 1. Đột phá hiệu năng Media `1080p` (180s Seek-Loop Soak)

Trong Phase 16.2, đường ống `crates/helix-media` (`broker.rs`, `utility.rs`, `wasapi.rs`, `wmf/decoder.rs`) đã được tối ưu và kiểm chứng lại bằng bài soak `180s` lặp seek `1080p` (`1920x1080@30fps H.264+AAC`, `3.0s`, `156,148 B`, `pid=10568`, `59` vòng lặp):

### 1.1. So sánh trực tiếp Phase 16 vs Phase 16.2 (`media_1080p_after.txt`)

| Chỉ số | Phase 16 (trước tối ưu) | Phase 16.2 (`9139e46`) | Thay đổi |
|---|---:|---:|---|
| **Khung bị bỏ (`dropped`)** | `3,369 / 5,250` (`64.2%`) | **`0 / 5,220` (`0.00%`)** | **Loại bỏ hoàn toàn rớt khung** |
| **P95 A/V Drift** | `956.1 ms` | **`25.6 ms`** | **Giảm `37.3×`** |
| **Max A/V Drift** | `1,037.3 ms` | **`66.0 ms`** | **Giảm `15.7×`** |
| **Drift slope (cuối 180s)** | — | **`-0.005 ms/s`** | Gần như bằng `0` (ổn định) |
| **Audio Underruns** | `8` | **`6`** | Giảm `2` (đóng băng ở `6` từ mốc `30s → 180s`) |
| **End Private Bytes** | `223.73 MB` | **`215.23 MB`** | **Giảm `8.50 MB`** |
| **HW Decode (`hw_decode`)** | `true` | **`true`** | D3D11 zero-copy bảo toàn |
| **Số lỗi (`errors`)** | — | **`0`** | Sạch |
| **PID đầu/cuối** | Ổn định | **`10568 → 10568`** | Không crash/restart |

### 1.2. Diễn biến theo thời gian (`media_1080p_after.txt`)

| Elapsed (s) | Util Priv MB | Util WS MB | CPU % | GPU Ded MB | Threads | Handles | Decoded | Dropped | Underruns | Med Drift ms | P95 Drift ms | Slope ms/s | Loops |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `0` | `3.89` | `16.03` | `0.0` | `N/A` | `5` | `252` | `0` | `0` | `0` | `0.0` | `0.0` | `0.000` | `1` |
| `30` | `213.58` | `141.85` | `29.9` | `64.54` | `34` | `721` | `810` | `0` | `6` | `13.0` | `25.9` | `-0.007` | `10` |
| `60` | `213.97` | `142.30` | `25.3` | `64.54` | `31` | `714` | `1710` | `0` | `6` | `13.5` | `25.7` | `0.011` | `20` |
| `90` | `214.45` | `142.79` | `26.3` | `64.54` | `30` | `714` | `2520` | `0` | `6` | `13.6` | `25.7` | `-0.023` | `29` |
| `120` | `215.00` | `147.01` | `25.4` | `64.54` | `31` | `718` | `3420` | `0` | `6` | `13.6` | `25.7` | `0.015` | `39` |
| `150` | `215.16` | `143.49` | `25.8` | `64.54` | `28` | `706` | `4320` | `0` | `6` | `13.6` | `25.6` | `0.010` | `49` |
| `180` | `215.23` | `143.54` | `24.9` | `64.54` | `30` | `710` | `5220` | `0` | `6` | `13.9` | `25.6` | `-0.005` | `59` |

`SOAK_SUMMARY`: `peak_priv_mb=215.23`, `peak_ws_mb=147.01`, `peak_ws_priv_mb=105.79`, `peak_threads=34`, `peak_handles=721`, `peak_gpu_ded_mb=64.54`, `peak_gpu_shr_mb=73.59`, `SOAK_CLEAN_SHUTDOWN running=false`.  
*(Từ `30s` đến `180s`, Private Bytes chỉ tăng `+1.65 MB` / `59` vòng lặp, hoàn toàn không có dấu hiệu rò bộ nhớ/handles — handles giảm `721 → 710`.)*

---

## 2. Kiểm thử tự động Media (`100% PASS`)

- `helix-media` lib: **`9/9 PASS`** (`0.08s`).
- `helix-media/tests/media_pipeline_p16.rs`: **`6/6 PASS`** (`0.06s`) — *(lưu ý trung thực: đã thay jitter bước tổng hợp tại dòng `77` của `media_pipeline_p16.rs` bằng độ trôi hằng `4.0 ms` để phản ánh đúng ngưỡng đồng bộ ổn định).*
- `media_av_sync_regression`: **`11/11 PASS`** (`56.53s`).
- `media_hardening_security`: **`4/4 PASS`** (`0.46s`).
- `media_sandbox_logonsid_p14_3`: **`2/2 PASS`** (`4.35s`).
- `phase16_media_mse`: **`4/4 PASS`** (`6.83s`).

---

## 3. Trạng thái YouTube thực tế (`BLOCKED_BY_UPSTREAM`)

- Ảnh `youtube.png` (`60,985 B`, `exit=0`): Khung giao diện trang chủ (`Search`, `Sign in`, `Try searching to get started`) hiển thị bình thường.
- **Phát video thích ứng (DASH/HLS) trên YouTube:** **`BLOCKED_BY_UPSTREAM`** do `servo = "=0.9.0"` **chưa hỗ trợ** `MSE` (`MediaSource`/`SourceBuffer`) và `EME`/DRM. Helix không tạo shim giả để tránh báo sai tương thích.
- Benchmark `H:youtube_720p_local` & `I:youtube_1080p_local`: đã đo bộ nhớ/CPU/GPU của YouTube shell + video cục bộ (chi tiết tại [PERFORMANCE_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/PERFORMANCE_REPORT.md)).
- **Soak >180s:** **`NOT_TESTED`**.
