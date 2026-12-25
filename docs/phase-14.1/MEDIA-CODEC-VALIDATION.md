# Stage D — Báo cáo Xác minh Codec Thực tế & Khả năng Chịu lỗi Container (Phase 14.1)

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening`
- **Môi trường:** Windows 11 25H2 Pro x64 · Intel Core i5-12500H · 8 GB DDR4-3200 · NVIDIA RTX 3050 Laptop 4 GB / Intel UHD Graphics
- **Chế độ sandbox:** Media Utility Process chạy thực tế trong **Restricted Token (`DISABLE_MAX_PRIVILEGE | LUA_TOKEN`, `TokenIsRestricted=true`) + Low Integrity Level (`0x1000`) + Windows Job Object (`KILL_ON_JOB_CLOSE`, `ACTIVE_PROCESS_LIMIT=1`, `512 MiB`)**
- **Nguyên tắc kiểm chứng:** Không dựa vào `canPlayType()` đơn lẻ; toàn bộ kết quả `VERIFIED` đều đi qua `MediaBroker` → ống pipe có xác thực → `MemoryByteStream` → `IMFSourceReader` (WMF) giải mã byte thực.
- **Công cụ host:** Không cài `ffmpeg`/`ffprobe`; fixture MP4 (`H.264+AAC`) và WAV (`PCM 48kHz`) sinh bằng mã hợp pháp nội bộ (`generate_test_mp4`, `generate_test_wav`); fixture MP3 sinh khung ISO 11172-3 tối thiểu hợp pháp bằng Rust thuần.

---

## 1. Kết quả Probe `MFTEnumEx` bên trong tiến trình Low-IL (`sandboxed_probe=true`)

Nguồn dữ liệu: `cargo test --features servo-engine --test media_codec_validation -- --nocapture` (`pid=15568`).

| Khóa codec | `support` (`canPlayType`) | MFT phần cứng (`MFTEnumEx`) | Chi tiết MFT Windows |
|---|---|---|---|
| `h264` | `probably` | `false` *(xem ghi chú DXVA dưới)* | `H.264 / AVC: 1 SW MFT (no HW MFT)` |
| `vp8` | `probably` | `false` | `VP8: 1 SW MFT (no HW MFT)` |
| `vp9` | `probably` | `false` | `VP9: 1 SW MFT (no HW MFT)` |
| `av1` | `""` | `false` | `AV1: no MFT registered on host` |
| `aac` | `probably` | `false` | `AAC: 1 SW MFT (no HW MFT)` |
| `mp3` | `probably` | `false` | `MP3: 1 SW MFT (no HW MFT)` |
| `pcm` | `probably` | `false` | `Native PCM/WAV parser + WASAPI` |
| `opus` | `probably` | `false` | `Opus: 1 SW MFT (no HW MFT)` |
| `vorbis` | `probably` | `false` | `Vorbis: 1 SW MFT (no HW MFT)` |
| `mp4` | `probably` | `false` | `WMF MPEG-4 byte stream handler (IMFSourceReader)` |
| `webm` | `maybe` | `false` | `Requires OS WebMediaExtensions/VP9 byte-stream verification` |

> **Ghi chú kỹ thuật về cờ `hw`:** `MFTEnumEx` với cờ `MFT_ENUM_FLAG_HARDWARE` báo `0 HW MFT` vì trên Windows hiện đại, bộ giải mã H.264 phần cứng của trình duyệt hoạt động thông qua **Microsoft D3D11/DXVA Video Accelerator** gắn trực tiếp trên `IMFSourceReader` (`IMFDXGIDeviceManager`). Khi giải mã thực tế ở Mục 2, `hardware_decode = true` đã được xác nhận cả 3 độ phân giải `480p`/`720p`/`1080p` dưới Low IL.

### Gói mở rộng Microsoft Store codec có sẵn trên máy
- **Đã cài:** `Microsoft.MPEG2VideoExtension 1.2.32.0`, `Microsoft.WebMediaExtensions 2.1.51.0`, `Microsoft.VP9VideoExtensions 1.2.48.0`, `Microsoft.RawImageExtension 2.5.49.0`.
- **Chưa cài:** `Microsoft.AV1VideoExtension`, `Microsoft.HEVCVideoExtension`.

---

## 2. Ma trận Xác minh Giải mã Thực tế (Container ≠ Codec)

| Container / Codec | Trạng thái 14.1 | Kích thước fixture | Kết quả giải mã thực tế trong Low-IL WMF |
|---|---|---:|---|
| **MP4 / H.264 + AAC (`480p`, 854×480, 30 fps, 1 s)** | **VERIFIED** | `31,870 B` | `decoded=30`, `dropped=0`, `hw=true`, `dur=1002 ms`, `init=283.3 ms`, `first_frame=556.8 ms`, `EOS=true` |
| **MP4 / H.264 + AAC (`720p`, 1280×720, 30 fps, 1 s)** | **VERIFIED** | `44,978 B` | `decoded=30`, `dropped=0`, `hw=true`, `dur=1002 ms`, `init=206.4 ms`, `first_frame=386.8 ms`, `EOS=true` |
| **MP4 / H.264 + AAC (`1080p`, 1920×1080, 30 fps, 1 s)** | **VERIFIED** | `64,530 B` | `decoded=30`, `dropped=0`, `hw=true`, `dur=1002 ms`, `init=225.3 ms`, `first_frame=324.0 ms`, `EOS=true` |
| **WAV / PCM (48 kHz, stereo, 16-bit, 0.5 s)** | **VERIFIED** | `96,044 B` | `has_audio=true`, `has_video=false`, `rate=48000`, `ch=2`, `dur=500 ms`, `EOS=true` |
| **MP3 (MPEG-1 Layer III, 128 kbps, 44.1 kHz, stereo, 30 khung)** | **VERIFIED** | `12,510 B` | `has_audio=true`, `rate=44100`, `ch=2`, `EOS=true`, `err=None` |
| **WebM (container EBML header-only)** | **PARTIALLY VERIFIED** *(chỉ xác minh nhận diện container)* | `36 B` | WMF trả `0xC00D3E8C` (*"The Media format is recognized but is invalid."*): chứng minh byte-stream handler WebM có sẵn trong Low IL, nhưng chưa có encoder hợp pháp trên máy để giải mã full stream |
| **Ogg / Opus (container header-only)** | **PARTIALLY VERIFIED** *(chỉ xác minh nhận diện container)* | `47 B` | WMF trả `0xC00D3E84` (*"there are no more samples in the stream"*): chứng minh handler Ogg/Opus hoạt động trong Low IL, chưa giải mã audio sample thực |
| **VP8 / VP9 (bitstream thực)** | **NOT TESTED** | — | OS có sẵn `1 SW MFT` (nhờ `Microsoft.VP9VideoExtensions` / `WebMediaExtensions`), nhưng host không có `ffmpeg`/encoder VPx để sinh bitstream hợp pháp nội bộ |
| **Vorbis (bitstream thực)** | **NOT TESTED** | — | OS có sẵn `1 SW MFT`, chưa có bitstream Ogg Vorbis hợp pháp cục bộ |
| **AV1** | **NOT INSTALLED** | — | `MFTEnumEx` trả `0 MFT`; chưa cài `Microsoft.AV1VideoExtension` trên Windows host; `canPlayType('video/mp4; codecs="av01.0.04M.08"')` trả `""` trung thực |

> **Khác biệt quan trọng:** `canPlayType()` của Helix chỉ trả `"probably"` khi MFT thực sự tồn tại trên OS, và tuyệt đối **không** tuyên bố `VP8`/`VP9`/`Vorbis` là `VERIFIED` nếu chưa giải mã được bitstream thực tế.

---

## 3. Kiểm thử Chống lỗi Container Hỏng / Cắt cụt (`5/5 PASS`)

Tất cả 5 trường hợp đều gửi trực tiếp vào cùng một Media Utility Process Low-IL (`pid=15568`). Yêu cầu: trả `MediaEvent::Error` rõ ràng kèm HRESULT, **không** panic, **không** crash, **không** đổi PID.

| Trường hợp lỗi | Mã lỗi WMF thực tế | PID giữ nguyên (`15568`) | Kết quả |
|---|---|---|---|
| `empty_stream` (0 byte) | `0xC00D36C4` (*byte stream type unsupported*) | Có | **PASS** |
| `truncated_mp4_256b` (cắt còn 256 byte đầu) | `0xC00D36E5` (*operation on current offset not permitted*) | Có | **PASS** |
| `corrupt_moov_mp4` (phá chữ ký atom `moov` → `xxxx`) | `0xC00D36C4` (*byte stream type unsupported*) | Có | **PASS** |
| `truncated_wav_20b` (cắt còn 20 byte header WAV) | `0xC00D36C4` (*byte stream type unsupported*) | Có | **PASS** |
| `random_garbage` (byte rác ngẫu nhiên + `ftypGARBAGE`) | `0xC00D36C4` (*byte stream type unsupported*) | Có | **PASS** |

---

## 4. Hạn chế còn tồn tại & Khuyến nghị Phase 14.2
1. **Không có `ffmpeg` / encoder VP8, VP9, Opus, Vorbis** trên máy phát triển nên chưa xác minh end-to-end giải mã các bitstream này (chỉ xác nhận nhận diện container WebM/Ogg và hiện diện MFT).
2. **AV1** chưa được cài gói mở rộng `Microsoft.AV1VideoExtension` trên Windows host; muốn hỗ trợ độc lập không phụ thuộc Store extension có thể cân nhắc `rav1d`/`dav1d` ở phase tương lai kèm đánh giá license và binary size.
3. **DRM / EME / MSE:** Vẫn chưa hỗ trợ (`mse=false`, `eme=false`) và không bao giờ bypass DRM.
4. **H.264/AAC bản quyền:** Helix không phân phối lại binary codec độc quyền mà gọi trực tiếp MFT/DXVA có sẵn của Windows OS.
