# Stage C — Báo cáo Kiểm thử Hồi quy Đồng bộ A/V (Phase 14.2)

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Tệp kiểm thử:** `crates/helix-servo-shell/tests/media_av_sync_regression.rs`
- **Môi trường:** Windows 11 25H2 Pro x64 · i5-12500H · 8 GB DDR4-3200 · Debug MSVC *(kết quả Release `thin-LTO` 30s & 5min được bổ sung ở Stage K)*

---

## 1. Ma trận 11 Kiểm thử Hồi quy

| # | Tên test | Trạng thái | Số liệu thực tế đo được |
|---:|---|---|---|
| 1 | `seek_loop_resync_30s` | **PASS** | `loops=11`, `elapsed=30.9s`, `decoded=900`, **`dropped=0`**, `underruns=98` *(Debug)*, **`med=21.5ms`**, **`p95=29.1ms`**, **`max=41.6ms`**, **`slope=-0.046ms/s`**, `priv=103.19→118.16MB` |
| 2 | `seek_middle_resync` | **PASS** | `seek_pos=Some(1.5)`, `post_frame_pts_ms=Some(2033)` |
| 3 | `seek_end_resync` | **PASS** *(sau fix clamp past-end)* | `seek_done=true`, `eos=true` |
| 4 | `rapid_seek_stress` | **PASS** | `acks=12/12`, cùng PID utility |
| 5 | `seek_while_paused` | **PASS** | `frame=true`, `done=true`, `playing=false` |
| 6 | `seek_after_resume` | **PASS** | `done=true`, `eos=true` |
| 7 | `seek_during_audio_buffering` | **PASS** | `done=true`, `dropped=2`, `underruns=9` *(Debug)* |
| 8 | `seek_after_media_process_restart` | **PASS** | `dead=1592 → new=3816`, `done=true` |
| 9 | `old_frame_generation_rejection` | **PASS** | Frame gen `0`/`1` trả `DropStaleGeneration`, `stale_frames_dropped=2`, `dropped=0`, `max_drift=0.0ms` |
| 10 | `old_audio_sample_rejection` | **PASS** | Sample gen `1`/`2` bị từ chối, gen `3` được chấp nhận (`960` mẫu), `flush_and_reset_clock(500.0, 4)` xóa sạch còn `0` |
| 11 | `repeated_pause_resume_sync` | **PASS** | `decoded=90`, **`dropped=0`**, `underruns=23` *(Debug)*, **`med=24.0ms`**, **`p95=33.0ms`**, **`max=43.0ms`** |

---

## 2. Đánh giá Trung thực Theo Tiêu chí Tham khảo
- **Median drift < 40 ms:** **ĐẠT (`21.5 ms`)** ngay cả ở bản Debug!
- **P95 drift < 80 ms:** **ĐẠT (`29.1 ms`)**.
- **Không drift tăng tuyến tính:** **ĐẠT (`-0.046 ms/s`)** so với `-986.639 ms/s` trước khi sửa!
- **Không frame/audio cũ sau seek:** **ĐẠT** (cả 2 test generation rejection PASS).
- **Không deadlock / process leak:** **ĐẠT** (`rapid_seek_stress 12/12`, `LEFTOVER=0`).
- **Ghi chú trung thực về `underruns=98` (Debug):** Mỗi lần `Seek(0.0)` ở bản Debug mất ~200–300 ms để `IMFSourceReader` decode lại keyframe + pre-roll nên WASAPI đếm ~8 underrun/loop khi ở bản unoptimized Debug. Ở Stage K sẽ kiểm tra lại chỉ số `underruns` trên **Release `thin-LTO`**.

---

## 3. Lỗi Nhỏ Được Phát hiện & Đã Sửa Trong Stage C
Trong lần chạy đầu của `seek_end_resync` (`p.seek(2.5)` trên video dài `2.005 s`), `IMFSourceReader::SetCurrentPosition(2.5s)` thất bại khi vượt quá độ dài file nên `SeekDone` không được phát. Đã sửa trực tiếp trong `utility.rs` bằng cách kiểm tra `requested_ms >= duration_ms` **trước** khi gọi `decoder.seek_to`, tự động clamp về EOF sạch và phát `SeekDone`.

---

## 4. Kết quả Release `thin-LTO` (Stage K — 30 s & 5 min)
*(Sẽ cập nhật ngay sau khi hoàn tất Release build ở Stage K.)*
