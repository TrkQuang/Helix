# Stage B — Báo cáo Sửa Triệt để Lỗi `BUG-14.1-SYNC-01` (Phase 14.2)

- **Ngày hoàn tất:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Commit sửa lỗi:** `ac7d126` *(+ bổ sung clamp seek vượt cuối video trong `utility.rs`)*
- **Các tệp thay đổi:** `crates/helix-media/src/{wasapi.rs, clock.rs, utility.rs}`

---

## 1. Phân tích Lỗi Gốc (`BUG-14.1-SYNC-01`)
Ở Phase 14.1, khi chạy soak 5 phút lặp `Seek(0.0)` qua `31 loops`:
- `WasapiAudioOutput` chỉ gọi `pcm_queue.clear()` và đặt lại `base_pts_ms = 0.0`, **không gọi `IAudioClient::Stop()` + `Reset()`** để xả ring buffer phần cứng 100 ms và **không lưu mốc neo `hw_pos_anchor`**.
- `IAudioClock::GetPosition()` tiếp tục tăng tích lũy qua các lần lặp (`10 s → 20 s → ... → 300 s`) trong khi `video_pts_ms` reset về `0..10 s`, khiến `AvSyncClock` tưởng mọi khung hình từ loop thứ 2 đều trễ và **drop hàng loạt (`147,105 / 148,500`, slope `-986.639 ms/s`, max drift `287,461.4 ms`)**.
- Tại `EndOfStream`, `utility.rs` không pause `WasapiAudioOutput` và `AvSyncClock`.
- Không có `seek_generation` để từ chối frame hình hoặc mẫu âm thanh thuộc thế hệ cũ.
- `AvSyncClock` dùng `Vec` đóng băng sau `2,048` mẫu đầu tiên và trục X `ref_ms` bị lùi mỗi lần `Seek(0.0)`.

---

## 2. Giải pháp Đã Triển khai

### 2.1. `crates/helix-media/src/wasapi.rs`
- Mở rộng `AudioSharedState`: thêm `seek_generation: u64`, `pending_reset: bool`, `reset_ack: u64`, `hw_pos_anchor: u64`.
- **`flush_and_reset_clock(pos_ms, generation)`:** xóa `pcm_queue`, tăng `seek_generation`, đặt `pending_reset = true`, chờ đồng bộ qua `Condvar` (không dùng sleep cố định, timeout tối đa 500 ms) tới khi luồng WASAPI xác nhận `reset_ack >= generation`.
- **Trong `audio_thread_main`:** khi `pending_reset == true` (kể cả lúc đang pause!), thực thi **`client.Stop()` → `client.Reset()`** để xả sạch buffer phần cứng 100 ms, sau đó đọc **`clock.GetPosition(&mut anchor, None)`** lưu vào `hw_pos_anchor` (phòng trường hợp driver không đưa vị trí về 0 sau `Reset()`).
- Công thức tính `clock_ms()`: `rel_pos = pos.saturating_sub(hw_pos_anchor)` (nếu driver tự reset `pos < anchor` thì tự cập nhật lại neo an toàn); chỉ cập nhật khi `!paused && !pending_reset`.
- **`push_samples_for_generation(samples, generation) -> bool`:** từ chối ngay (và kiểm tra lại sau `Condvar::wait_timeout`) mọi mẫu âm thanh thuộc thế hệ seek cũ.
- Bổ sung `reanchor_base_pts_ms(pos_ms)`, `current_generation()`, `queued_sample_count()`.

### 2.2. `crates/helix-media/src/clock.rs`
- Chuyển `recent_abs_drifts` và `recent_signed_drifts` sang **cửa sổ trượt `VecDeque` (`2,048` mẫu mới nhất)** để Median/P95/slope luôn phản ánh hiện tại.
- Thêm `epoch_start: Instant` làm trục X đơn điệu (*monotonic*) không bao giờ nhảy lùi khi `Seek(0.0)`.
- Thêm `seek_generation`, `discontinuity`, `SyncDecision::DropStaleGeneration`, `begin_seek(pos_ms, generation)`, `evaluate_video_frame_gen(...)`, `stale_frames_dropped()`. Frame sai generation bị loại bỏ mà không làm nhiễu thống kê drift.

### 2.3. `crates/helix-media/src/utility.rs`
- Quản lý `seek_generation: u64` trong `player_worker_main`.
- **Tại `EndOfStream`:** gọi ngay `clock.pause()` và `audio_out.pause()`.
- **Tại `WorkerCtrl::Seek(pos_secs)`:**
  1. Tăng `seek_generation`, pause clock + audio, gọi `flush_and_reset_clock(requested_ms, seek_generation)`.
  2. Nếu `requested_ms >= duration_ms`: xử lý EOF sạch trực tiếp (clamp trước khi gọi `decoder.seek_to`, tránh lỗi WMF khi seek vượt cuối video) và gửi `SeekDone`.
  3. Ngược lại: seek decoder, `reclaim_idle_buffers()`, `clock.begin_seek(...)`, bỏ qua audio trước `requested_ms - 40 ms`, pre-roll 6 chunk audio thế hệ mới, và neo lại `base_pts_ms` nếu WMF nhảy về keyframe lệch `> 60 ms`.
  4. Nếu đang `paused`: giải mã và phát đúng 1 frame mới rồi giữ trạng thái paused (`seek_while_paused`).

---

## 3. So sánh Trước và Sau Khi Sửa (`seek_loop_resync_30s` — `30.9 s`, `11 loops`)

| Chỉ số | Phase 14.1 (TRƯỚC — Release 300 s) | Phase 14.2 (SAU — Debug 30.9 s, `11 loops`) | Mức cải thiện |
|---|---:|---:|---|
| **`dropped_frames`** | `147,105` *(~99%)* | **`0` *(0.00%)*** | **Loại bỏ hoàn toàn drop hàng loạt** |
| **`median_abs_drift_ms`** | `31,055.6 ms` | **`21.5 ms`** | **Giảm 1,444 lần** |
| **`p95_abs_drift_ms`** | `61,755.5 ms` | **`29.1 ms`** | **Giảm 2,122 lần** |
| **`max_abs_drift_ms`** | `287,461.4 ms` | **`41.6 ms`** | **Giảm 6,910 lần** |
| **`drift_slope_ms_per_s`** | **`-986.639 ms/s`** | **`-0.046 ms/s`** | **Giảm 21,448 lần (triệt tiêu trôi tuyến tính)** |

*(Lưu ý: số liệu Release `thin-LTO` 30 s và 300 s sẽ được đo lại độc lập ở Stage K và ghi trong `MEDIA-AV-SYNC-TEST-REPORT.md`.)*
