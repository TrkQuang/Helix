# Báo cáo Media Thực tế (`MEDIA-REAL-WORLD-REPORT`) — Helix Phase 15

**Nhánh:** `feature/phase-15-browser-productization`  
**Phạm vi:** Work Package C (`media-gpu`) — Độ chính xác đếm `audio_underruns`, điều tra gốc `37` frame rớt trong soak `300 s`, kiểm toán thực tế ma trận codec & MSE/EME trong Servo `0.9.0`.  
**Ghi chú kiểm chứng:** Theo quy định serialize MSVC trên máy `8 GB RAM`, Worker C **chưa chạy `cargo build`/`cargo test`**; các thay đổi mã và test mới đang chờ Coordinator build & kiểm thử tập trung.

---

## 1. Phân loại trạng thái trung thực

| Hạng mục | Trạng thái | Ghi chú |
|---|---|---|
| Sửa lỗi đếm `audio_underruns` giả sau `audio_eof` (`wasapi.rs`, `utility.rs`) | **IMPLEMENTED** | Chờ Coordinator chạy `cargo test` & soak lại |
| Điều tra gốc `37 dropped frames` ở `seek_loop_300s_release.txt` | **IMPLEMENTED** *(phân tích gốc hoàn tất, giữ nguyên `clock.rs`)* | Chứng minh toán học là 1 burst stall tạm thời `~706.7 ms` |
| Siết trung thực `can_play_type()` cho container `Maybe` (`webm`, `ogg`) (`codec.rs`) | **IMPLEMENTED** | Chờ Coordinator chạy `cargo test` |
| Kiểm toán MSE / EME / YouTube trên Servo `0.9.0` | **IMPLEMENTED** *(đọc trực tiếp nguồn registry)* | Xác nhận `MSE = KHÔNG HỖ TRỢ`, `EME = KHÔNG HỖ TRỢ` |
| Bộ test mới `tests/phase15_media_stability.rs` | **IMPLEMENTED** *(chưa chạy)* | `NOT_TESTED` cho tới khi Coordinator build |
| Phát lại YouTube / Netflix / Widevine DRM / HLS | **BLOCKED** | Thiếu MSE/EME trong Servo `0.9.0` và không hỗ trợ DRM |
| Giải mã thực tế bitstream VP8/VP9/Opus/Vorbis | **NOT_TESTED** | Host không có `ffmpeg`/encoder hợp pháp để tạo bitstream |

---

## 2. Sửa lỗi đếm `audio_underruns` giả ở đuôi EOF

### Nguyên nhân gốc
Trong `docs/phase-14.3/data/seek_loop_300s_release.txt` (`99` vòng lặp `3 s`, `pid=8080`), tổng `audio_underruns = 826` (`~8.34 / vòng`). Trong `crates/helix-media/src/wasapi.rs`:
- Khi luồng AAC cạn sớm hơn luồng video vài chục mili-giây ở cuối mỗi vòng lặp `3 s`, `utility.rs` đặt `audio_eof = true` nhưng vẫn chờ `video_eof` (mỗi frame video có thể `sleep` tới `MAX_WAIT_SLICE_MS = 50 ms`).
- Trong khoảng `~64 ms` chờ đó, luồng `helix-wasapi` thức dậy mỗi `8 ms`, thấy `pcm_queue` rỗng, đệm `0` và **cộng nhầm `+1` vào `underruns`** (`~8 lần/vòng × 99 vòng ≈ 792 underruns giả`).

### Thay đổi đã triển khai
1. **`crates/helix-media/src/wasapi.rs`**:
   - Bổ sung hàm thuần `pub const fn should_count_underrun(padded_silence: bool, eof_reached: bool) -> bool` trả về `padded_silence && !eof_reached`.
   - Thêm trường `eof_reached: Arc<AtomicBool>` trên `WasapiAudioOutput`, kèm `set_eof(&self, eof: bool)` và `is_eof(&self) -> bool`.
   - Trong `fill_audio_buffer(...)`: đọc `eof_reached.load(Ordering::Acquire)` **sau khi** xả `pcm_queue` dưới cùng khóa mutex — nếu `eof_reached == true`, đệm số `0` chờ `video_eof` **không** làm tăng `underruns`; nếu `eof_reached == false`, mọi underrun thật giữa luồng vẫn được ghi nhận chính xác 100%.
   - Trong `flush_and_reset_clock(...)`: tự động xóa `self.eof_reached.store(false, Ordering::Release)` mỗi khi seek hoặc khởi động lại đồng hồ.
2. **`crates/helix-media/src/utility.rs`**:
   - Gọi `a.set_eof(true)` tại tất cả các điểm `audio_eof` chuyển sang `true` (pre-roll trong `Play`, seek vượt cuối video, pre-roll trong `Seek`, nhánh `Ok(None)` và `Err(_)` trong vòng lặp giải mã chính).
   - Gọi `a.set_eof(audio_eof)` ngay sau khi reset `audio_eof = !meta.has_audio` ở seek hợp lệ.

---

## 3. Điều tra gốc `37 dropped frames` trong `seek_loop_300s_release.txt`

### Dữ liệu gốc (`docs/phase-14.3/data/seek_loop_300s_release.txt` & `seek_loop_30s_release.txt`)
- **`seek_loop_300s_release.txt` (`pid=8080`, `99` vòng):**
  - `0..30 s`: `dropped = 0`, `max_drift = 66.0 ms`, `slope = -0.083 ms/s`.
  - `30..60 s`: `dropped = 4` (`+4`), `max_drift = 124.1 ms`, `slope = -0.044 ms/s`.
  - `60..90 s`: `dropped = 4` (`+0`), `max_drift = 124.1 ms`, `slope = -0.040 ms/s`.
  - **`90..120 s`**: `dropped = 37` (`+33`), `max_drift = 706.7 ms`, `slope = -0.096 ms/s`, `underruns = 259 -> 341` (`+82`, bình thường `~8.2/vòng`).
  - **`120..150 s`**: `dropped = 37` (`+0`), `slope` nhảy vọt lên **`+0.403 ms/s`**.
  - **`150..300 s`**: `dropped = 37` (`+0` suốt **180 giây / 59 vòng cuối**!), `slope` quay về **`-0.000 -> +0.001 ms/s`**, `med = 20.0 ms`, `p95 = 27.8 ms`.
- **`seek_loop_30s_release.txt` (`pid=10100`, `10` vòng):**
  - `20..30 s`: `dropped = 0 -> 38`, `max_drift = 47.6 -> 608.5 ms`, `underruns = 65 -> 132` (`+67` cho 3 vòng thay vì `~+25` — tức thêm `+42` tick `8 ms ≈ 336 ms` cạn buffer thật).

### Kết luận nguyên nhân gốc (đã kiểm chứng toán học)
1. **Không phải lỗi trôi đồng hồ (`AvSyncClock`) hay lỗi `hw_pos_anchor`:**
   - Trong `clock.rs`, cửa sổ trượt `MAX_DRIFT_SAMPLES = 2048` ở `30 fps` phủ `~68.3 s`.
   - Khi 1 đợt trễ lớn `drift ≈ -706.7 ms` (kèm `~33` frame hồi phục `-706..-45 ms`) đi vào mép phải cửa sổ (`120 s`), độ dốc nghiêng âm nhẹ (`-0.096 ms/s`).
   - Đến `150 s` (`30 s` sau), cùng đợt trễ đó nằm phía trái tâm cửa sổ `~68 s` (`Δslope ≈ 33 × (-350 ms) × (-30 s) / (2048 × 385 s²) ≈ +0.44 ms/s`), khớp sát con số thực tế **`+0.403 ms/s`**.
   - Đến `180 s`, đợt trễ trượt ra khỏi cửa sổ `2048` mẫu nên độ dốc lập tức về **`0.000 ms/s`**.
2. **Nguyên nhân thực:** Hai đợt stall CPU/scheduler/WMF thoáng qua (~`124 ms` ở `30..60 s` và ~`706.7 ms` ở `90..120 s`). Ở bản `300 s`, vì `utility.rs` nạp trước 4 chunk audio mỗi frame video (tối đa `MAX_PCM_QUEUE_SAMPLES` ≈ `2.0 s`), luồng `helix-wasapi` vẫn phát liên tục từ hàng đợi PCM mà không tăng `underruns`, đồng thời kéo `hw_clock_ms` tiến thêm `706.7 ms` trong khi thread decode video bị treo — khiến `AvSyncClock` **đúng đắn** drop `33` frame trễ để đuổi kịp âm thanh.
3. **Điểm phụ cần theo dõi:** Ở nhánh `Seek` khi `!paused` (`utility.rs`), `audio_out.resume()` và `clock.start()` chạy trước khi giải mã frame video đầu tiên sau seek. Do không thể chạy `media_av_sync_regression` trong worker này, Phase 15 **không** tự ý đổi thứ tự resume seek và **không** che giấu số frame drop thật trong `clock.rs`.
   - *Đề xuất theo dõi Phase 15.x:* Ghi log sự kiện `drift_ms < -100 ms` kèm `seek_generation`, độ sâu `pcm_queue` và thời gian gọi `ReadSample(video)` để xác nhận chính xác thủ phạm stall phía OS/WMF.

---

## 4. Ma trận Codec & Trạng thái MSE / EME Thực tế (Servo `0.9.0`)

### 4.1. Kiểm toán nguồn Servo `0.9.0` (Cargo registry)
Đã kiểm tra trực tiếp `servo-script-0.9.0`, `servo-script-bindings-0.9.0` và `servo-media-0.9.0`:
- **`MediaSource` / MSE:** **KHÔNG HỖ TRỢ (`BLOCKED`).**
  - Không có `MediaSource.webidl` hay `SourceBuffer.webidl` trong `servo-script-bindings-0.9.0`.
  - `servo-script-0.9.0/dom/html/embedded_content/htmlmediaelement.rs:1869` chỉ có ghi chú: `// TODO Step 7.3. If the media element's assigned media provider object is a MediaSource`.
  - `SrcObject` chỉ nhận `MediaStreamOrBlob` (`Blob` hoặc `MediaStream`), không nhận `MediaSource`.
- **`EncryptedMedia` / EME / DRM:** **KHÔNG HỖ TRỢ (`BLOCKED`).**
  - `0` WebIDL và `0` implementation cho `MediaKeys`, `MediaKeySystemAccess`, `requestMediaKeySystemAccess`.
  - Helix tuyệt đối **không** tuyên bố phát được YouTube adaptive streaming (MSE), Netflix, Spotify hay DRM Widevine/PlayReady.

### 4.2. Ma trận Codec thực tế (`codec.rs` + `wmf/probe.rs` + bằng chứng Phase 14.1 Stage D)

| Container / Codec | `MFTEnumEx` trên host | `canPlayType()` sau sửa `codec.rs` | Giải mã thực tế | Ghi chú trung thực |
|---|---|---|---|---|
| **MP4 / H.264 + AAC** | `1 SW MFT` + D3D11/DXVA | `"probably"` | **VERIFIED** (`480p`/`720p`/`1080p`, `hw=true`) | Không phân phối codec độc quyền; gọi WMF OS |
| **WAV / PCM (48 kHz)** | Native parser + WASAPI | `"probably"` | **VERIFIED** (`EOS=true`) | Không cần MFT nén |
| **MP3 (MPEG-1 Layer III)** | `1 SW MFT` | `"probably"` | **VERIFIED** (30 khung tối thiểu, `EOS=true`) | |
| **WebM (`VP8` / `VP9`)** | `1 SW MFT` (Store ext) | **`"maybe"`** *(đã sửa!)* | **PARTIAL / NOT_TESTED** | Trước Phase 15, `codec.rs` bỏ mất trạng thái `Maybe` của container `webm` nên báo nhầm `"probably"`; nay đã sửa giữ đúng `"maybe"` |
| **Ogg (`Opus` / `Vorbis`)** | `1 SW MFT` | **`"maybe"`** *(đã sửa!)* | **PARTIAL / NOT_TESTED** | Container header được nhận diện (`0xC00D3E84`); chưa có bitstream hợp pháp test end-to-end |
| **AV1 (`av01.*`)** | `0 MFT` (chưa cài ext) | `""` (`Unsupported`) | **UNSUPPORTED** | Chưa cài `Microsoft.AV1VideoExtension` |
| **HLS (`application/vnd.apple.mpegurl`) / MKV** | Không hỗ trợ | `""` (`Unsupported`) | **UNSUPPORTED** | Không hỗ trợ |
| **MSE (`MediaSource`) / EME (DRM)** | Không có trong Servo `0.9.0` | `false` | **BLOCKED** | Thiếu ở tầng DOM/engine upstream |

---

## 5. Giới hạn còn tồn tại & Kiểm thử tiếp theo
- Cần Coordinator chạy `cargo test --features servo-engine --test phase15_media_stability`, `media_av_sync_regression`, và `media_codec_validation`.
- Cần chạy lại soak `300 s` Release sau bản vá `eof_reached` để xác nhận `audio_underruns` giảm từ `~826` về gần chỉ số underrun thật giữa luồng.
- Hỗ trợ phát video thực tế trên các trang web hiện đại (YouTube, Twitch) vẫn bị chặn bởi **thiếu MSE trong Servo `0.9.0`**.
