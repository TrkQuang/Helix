# Báo cáo Đánh giá Đồng bộ Âm thanh – Hình ảnh (A/V Sync) — Phase 14.1

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening`
- **Nguồn dữ liệu:** `docs/phase-14.1/data/media_benchmark_release.txt`, `docs/phase-14.1/data/media_soak_300s_release.txt`

---

## 1. Phương pháp đo mới ở Phase 14.1 (`clock.rs`)
Đã thay thế phép đo trung bình đơn giản ở Phase 14.0 bằng bộ thu mẫu giới hạn (`MAX_DRIFT_SAMPLES = 2048`) tính:
- **`avg_abs_drift_ms`**: trung bình độ lệch tuyệt đối `|video_pts - audio_master|` (ms).
- **`median_abs_drift_ms`**: trung vị độ lệch tuyệt đối (ms).
- **`p95_abs_drift_ms`**: phân vị thứ 95 (ms).
- **`max_abs_drift_ms`**: độ lệch đỉnh (ms).
- **`drift_slope_ms_per_s`**: hệ số góc hồi quy tuyến tính theo thời gian (ms/s).

---

## 2. Kết quả Phát Một Lượt (Release `thin-LTO`, Low-IL, `hw=true`)

| Độ phân giải | Decoded | Dropped | Underruns | Avg (ms) | Median (ms) | P95 (ms) | Max (ms) | Slope (ms/s) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **`480p` (3 s)** | `90 / 90` | **`0`** | `9` | `25.1` | **`24.8`** | `30.7` | `46.6` | `-1.190` |
| **`720p` (3 s)** | `90 / 90` | **`0`** | `1` | `22.2` | **`22.0`** | `29.3` | `32.0` | `-1.814` |
| **`1080p` (3 s)** | `90 / 90` | **`0`** | `1` | `15.8` | **`16.2`** | `25.5` | `27.0` | `-1.116` |

- **Nhận xét tích cực:** Cả 3 độ phân giải đều đạt **`0` frame bị drop** và độ lệch trung vị **`16.2–24.8 ms`** (dưới ngưỡng cảm nhận lip-sync tiêu chuẩn `~40–45 ms`).
- **Điểm cần cải thiện:** `480p` (lần phát đầu ngay sau khởi động cold utility) có **`9` underrun** âm thanh WASAPI; `720p`/`1080p` giảm còn **`1`**.

---

## 3. Phát hiện Bug Thật Khi Loop Bằng `Seek(0.0)` (`BUG-14.1-SYNC-01`)

Soak liên tục 5 phút (`300 s`, `31 loops` của file `480p 10 s`) đã phát hiện một lỗi đồng bộ **rất quan trọng**:

| Elapsed (s) | Decoded *(cộng dồn)* | Dropped *(cộng dồn)* | Underruns | Med Drift (ms) | P95 Drift (ms) | Max Drift (ms) | Slope (ms/s) | Loops |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `30` | `1,500` | `1,365` | `3` | `9,400.6` | `13,639.1` | `14,103.7` | `-761.998` | `3` |
| `60` | `6,300` | `6,030` | `13` | `29,135.8` | `52,072.5` | `53,529.8` | `-971.677` | `6` |
| `90` | `16,200` | `15,750` | `25` | `31,055.6` | `61,755.5` | `83,123.5` | `-986.639` | `10` |
| `180` | `56,700` | `55,845` | `64` | `31,055.6` | `61,755.5` | `171,296.0` | `-986.639` | `19` |
| `300` | `148,500` | `147,105` | `124` | `31,055.6` | `61,755.5` | **`287,461.4`** | **`-986.639`** | `31` |

### Nguyên nhân gốc (Root Cause)
- `Max Drift ms` tăng đều đúng **`~29,000 ms` mỗi `30 s`** (slope ≈ **`-986.6 ms/s`** ≈ `-1 s / 1 s`!).
- Khi `media_benchmark` gọi `Seek(0.0)` để lặp lại từ đầu ở `EndOfStream`, `AvSyncClock::reset_to_ms(0.0)` reset đồng hồ nội bộ nhưng **`WasapiAudioOutput` vẫn giữ bộ đếm `played_frames` / `IAudioClock` tích lũy** (`10 s → 20 s → ... → 300 s`).
- Kết quả: từ loop thứ 2 trở đi, `video_pts_ms` (`0..10,000 ms`) bị so với `audio_master_ms` (`10,000..300,000 ms`), khiến `AvSyncClock` tưởng mọi frame hình đều trễ và **drop hàng loạt (`DropLate`)**. Ngoài ra bộ đếm `decoded_frames` / `dropped_frames` trong báo cáo soak bị cộng dồn lặp mỗi lần `EndOfStream`.

### Đánh giá & Kế hoạch Sửa (Phase 14.2)
- **Trạng thái G9 (A/V Sync):** **`CONDITIONAL GO`** (tốt cho phát 1 lượt `16.2–24.8 ms` / `0` drop, **chưa đạt** cho looped/repeated `Seek(0.0)`).
- **Cách sửa triệt để ở Phase 14.2:**
  1. Bổ sung `WasapiAudioOutput::reset_position_anchor(target_ms)` (flush ring buffer + ghi nhận `position_offset = current_hw_frames`).
  2. Gọi `reset_position_anchor` mỗi khi xử lý `MediaCommand::Seek` và `EndOfStream` → `Play` lại.
  3. Viết regression test `seek_loop_resync_30s` kiểm chứng `abs(drift) < 50 ms` và `dropped == 0` sau ít nhất 3 vòng `Seek(0.0)`.
