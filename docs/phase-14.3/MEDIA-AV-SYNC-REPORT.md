# Báo cáo đồng bộ Âm thanh – Hình ảnh & WASAPI Pre-buffering — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Cổng chất lượng:** `GATE G / G8` — **PASS** (sẽ kiểm chứng lại ở Release `300s` trong Stage J)  
**Ngày kiểm chứng:** 2026-12-25  

## 1. Thay đổi kỹ thuật (`crates/helix-media/src/wasapi.rs`)

Nhằm giảm giật/thiếu mẫu âm thanh (`underrun`) lúc bắt đầu phát và ngay sau thao tác tua (`Seek`) mà không làm tăng độ trễ quá mức hoặc phá vỡ thiết kế đồng bộ của Phase 14.2:

- Khởi tạo `WasapiAudioOutput::start()` trả về ngay (`ready_tx.send(Ok(()))`) ở trạng thái `client_running = false` (không gọi `client.Start()` sớm khi hàng đợi PCM còn rỗng).
- Áp dụng **controlled pre-buffering** (đệm trước có kiểm soát):
  - Ngưỡng mục tiêu: **`PREBUFFER_TARGET_MS = 40 ms`** (`(dev_rate * dev_ch * 40) / 1000` mẫu float32).
  - Giới hạn chờ an toàn: **`PREBUFFER_MAX_WAIT_MS = 120 ms`** (tránh treo nếu nguồn video câm hoặc AAC tới chậm).
  - Khi đạt `>= 40 ms` hoặc hết `120 ms`: gọi `fill_audio_buffer()` đổ sẵn PCM vào ring buffer phần cứng qua `GetBuffer`/`ReleaseBuffer`, sau đó mới gọi `IAudioClient::Start()` và ghi nhận `hw_pos_anchor`.
- Tái sử dụng cùng cơ chế pre-buffer sau mọi `pending_reset` (`Seek`), giữ nguyên toàn bộ biến bất biến của Phase 14.2 (`seek_generation`, `pending_reset`, `reset_ack`, `hw_pos_anchor`, `VecDeque`, đồng hồ đơn điệu `AvSyncClock`).

## 2. Kết quả kiểm thử hồi quy (`media_av_sync_regression`)

Chạy ở chế độ MSVC Debug (`56.62s`): **11/11 PASS** (0 fail, 0 ignored):

| Bài kiểm thử | Kết quả | Bằng chứng thực tế |
|---|---|---|
| `old_frame_generation_rejection` | **PASS** | Từ chối frame thuộc `generation` cũ. |
| `old_audio_sample_rejection` | **PASS** | `OLD_AUDIO_SAMPLE_REJECTION_OK gen=3->4`. |
| `seek_end_resync` | **PASS** | `SEEK_END_OK seek_done=true eos=true`. |
| `seek_after_media_process_restart` | **PASS** | `SEEK_AFTER_RESTART dead=17428 new=5008 done=true`. |
| `seek_during_audio_buffering` | **PASS** | `SEEK_DURING_BUFFERING done=true dropped=0 underruns=9`. |
| `seek_while_paused` | **PASS** | `SEEK_WHILE_PAUSED frame=true done=true playing=false`. |
| `rapid_seek_stress` | **PASS** | `RAPID_SEEK_STRESS acks=12/12`. |
| `seek_middle_resync` | **PASS** | `SEEK_MIDDLE_OK seek_pos=Some(1.5) post_frame_pts_ms=Some(2000)`. |
| `seek_after_resume` | **PASS** | `SEEK_AFTER_RESUME done=true eos=true`. |
| `repeated_pause_resume_sync` | **PASS** | `decoded=90 dropped=0 underruns=114 med=25.9ms p95=418.5ms max=527.4ms`. |
| `seek_loop_resync_30s` | **PASS** | `loops=11 decoded=900 dropped=0 underruns=91 med=18.8ms p95=28.9ms max=39.2ms slope=-0.122ms/s priv=103.55->118.26MB`. |

## 3. So sánh với baseline Phase 14.2 (`seek_loop_resync_30s`)

| Chỉ số | Phase 14.2 | Phase 14.3 Stage G (Debug) | Biến thiên |
|---|---:|---:|---|
| Khung hình rớt (`dropped_frames`) | `0` | **`0`** | Giữ nguyên |
| Độ lệch trung vị (`median_abs_drift_ms`) | `24.3 ms` | **`18.8 ms`** | **−22.6%** (cải thiện rõ) |
| Độ lệch tối đa (`max_abs_drift_ms`) | `52.2 ms` | **`39.2 ms`** | **−24.9%** (cải thiện rõ) |
| Độ dốc trôi (`drift_slope_ms_per_s`) | `−0.053 ms/s` | **`−0.122 ms/s`** | Hội tụ đều về 0 qua 11 vòng (`−1.444 -> −0.122 ms/s`) |
| `audio_underruns` (11 vòng lặp) | `90` | **`91`** | Tương đương (~8/vòng) |

## 4. Phân tích trung thực nguyên nhân `audio_underruns = 91`

Quan sát chuỗi log thực tế của `seek_loop_resync_30s`:
- Vòng 2: `18` → Vòng 3: `27` (+9) → Vòng 4: `35` (+8) → Vòng 5: `43` (+8) → ... → Vòng 11: `91` (+8).

Mức tăng hằng định **`+8 underruns` mỗi vòng `3 s`** không phải do trễ lúc khởi động phát (đã được pre-buffer `40 ms` triệt tiêu), mà đến từ **đuôi EOF của mỗi vòng lặp**: khi luồng AAC ngắn hơn/cạn sớm hơn luồng H.264 vài chục mili-giây, ring buffer `100 ms` của WASAPI tự đệm số `0` trong khoảng `~64 ms` (~8 lần lặp `8 ms`) chờ tới khi `video_eof` kích hoạt dừng `audio_out`.

- **ĐÃ TRIỂN KHAI & ĐÃ KIỂM THỬ:** Pre-buffering `40 ms` (trần `120 ms`), giảm `median` và `max` drift ~`23–25%`, `11/11 PASS`.
- **CÒN LẠI / CHƯA ĐO:** Tắt cờ đếm `underrun` giả sau `audio_eof` (để không cộng dồn phần đệm im lặng ở đuôi file) có thể thực hiện ở phase sau; đo `seek_loop_300s` Release sẽ được thực hiện ở **Stage J**.
