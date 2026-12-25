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

Nguồn dữ liệu thô: `docs/phase-14.2/data/seek_loop_30s_release.txt`, `docs/phase-14.2/data/seek_loop_300s_release.txt`.

### 4.1. `seek_loop_30s_release` (`pid=8716`, `480p H.264+AAC 3s loop`)

| Elapsed (s) | Util Priv (MB) | Util WS (MB) | CPU (%) | Decoded | Dropped | Underruns | Med Drift (ms) | P95 Drift (ms) | Max Drift (ms) | Slope (ms/s) | Loops |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `10` | `116.68` | `100.12` | `11.8` | `270` | **`0`** | `41` | `25.0` | `32.4` | `51.1` | `-0.449` | `4` |
| `20` | `120.79` | `102.46` | `7.2` | `540` | **`0`** | `65` | `24.3` | `31.7` | `52.2` | `-0.121` | `7` |
| `30` | `120.75` | `102.60` | `7.0` | `810` | **`0`** | `90` | **`24.3`** | **`31.7`** | **`52.2`** | **`-0.053`** | `10` |

### 4.2. `seek_loop_300s_release` (5 phút liên tục, `pid=2300`, `100 loops`!)

| Elapsed (s) | Util Priv (MB) | Util WS (MB) | CPU (%) | Decoded | Dropped | Underruns | Med Drift (ms) | P95 Drift (ms) | Max Drift (ms) | Slope (ms/s) | Loops |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `30` | `123.52` | `102.36` | `9.1` | `810` | **`0`** | `90` | `24.6` | `31.6` | `50.6` | `-0.061` | `10` |
| `60` | `123.86` | `102.71` | `8.3` | `1710` | **`0`** | `171` | `24.5` | `31.5` | `51.2` | `-0.016` | `20` |
| `90` | `124.64` | `103.51` | `8.3` | `2610` | **`0`** | `252` | `24.4` | `31.2` | `51.2` | `-0.001` | `30` |
| `120` | `125.15` | `103.82` | `7.7` | `3510` | **`0`** | `332` | `24.3` | `31.5` | `52.3` | `-0.001` | `40` |
| `150` | `125.34` | `104.16` | `7.7` | `4410` | **`0`** | `413` | `24.2` | `31.5` | `52.3` | `-0.003` | `50` |
| `180` | `125.40` | `104.20` | `9.2` | `5310` | **`0`** | `494` | `24.3` | `31.4` | `52.3` | `-0.003` | `60` |
| `210` | `123.83` | `104.20` | `7.7` | `6210` | **`0`** | `574` | `24.3` | `31.5` | `52.3` | `-0.002` | `70` |
| `240` | `125.44` | `104.23` | `9.7` | `7110` | **`0`** | `656` | `24.2` | `31.4` | `52.3` | `-0.004` | `80` |
| `270` | `125.31` | `104.17` | `7.1` | `8010` | **`0`** | `737` | `24.1` | `31.1` | `52.3` | `-0.004` | `90` |
| `300` | **`123.78`** | **`104.40`** | **`6.9`** | **`8910`** | **`0`** | `818` | **`23.9`** | **`31.1`** | **`52.5`** | **`+0.001`** | **`100`** |

### 4.3. So sánh Trực tiếp 300 s Soak: Phase 14.1 (`BUG-14.1-SYNC-01`) vs Phase 14.2 (Đã Sửa)

| Chỉ số (300 s Release) | Phase 14.1 *(TRƯỚC)* | Phase 14.2 *(SAU)* | Cải thiện |
|---|---:|---:|---|
| **Slope drift** | **`-986.639 ms/s`** | **`+0.001 ms/s`** | **Triệt tiêu hoàn toàn** |
| **Max drift** | **`287,461.4 ms`** | **`52.5 ms`** | **Giảm 5.475×** |
| **Dropped frames** | **`147,105`** | **`0`** *(trên `8,910` frame)* | **0% drop** |
| **Util Private Bytes** | `123.80 → 126.08 MB (+2.28 MB)` | **`123.52 → 123.78 MB (+0.26 MB)`** | **Phẳng tuyệt đối** |
| **Ổn định PID** | `15804` không đổi | `2300` không đổi, `SOAK_CLEAN_SHUTDOWN running=false` | **PASS** |

- **Lưu ý trung thực về `underruns = 818` (~8,2 underrun / loop ở cả Debug và Release):** Nguyên nhân là độ trễ `Stop() + Reset()` + giải mã lại keyframe & pre-roll tại mỗi lần `Seek(0.0)` khiến WASAPI ghi nhận ~8 nhịp chờ thiết bị âm thanh mỗi chu kỳ seek; hoàn toàn **không** gây mất đồng bộ (`med=23.9 ms`, `dropped=0`). Tối ưu triệt để bằng pre-buffer trước `Start()` được đề xuất cho Phase 14.3.
- **Soak 30 phút:** **`NOT TESTED`** (ngoài phạm vi thời gian của phiên hiện tại; chỉ báo cáo trung thực kết quả 30 s và 300 s đã đo).
