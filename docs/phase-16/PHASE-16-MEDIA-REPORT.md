# Báo cáo Media & Đường Trình Diễn GPU Phase 16 (`PHASE-16-MEDIA-REPORT`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`)
- **Ngày tổng hợp:** `2026-12-26`
- **Nguồn dữ liệu gốc:**
  - [media_probe_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/media_probe_release.txt)
  - [media_benchmark_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/media_benchmark_release.txt)
  - [release_gpu_gui_p16.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/release_gpu_gui_p16.txt)
  - [soak_media_1080p_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_media_1080p_180s.txt)
  - [full_test_summary.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/full_test_summary.txt) (`phase16_media_mse`, `media_codec_validation`, `media_d3d11_shared_texture`, `media_gpu_sync_and_recovery_p14_3`)
  - Ảnh kiểm chứng trực quan: `docs/phase-16/screenshots/gui_p16_1080p.png` (theo `#45`: thanh màu SMPTE sắc nét + thanh trắng chuyển động + chrome tối Helix)

---

## 1. Ma trận Năng lực Codec thực tế (`--probe-media`, WMF Sandboxed)

Kết quả trực tiếp từ `helix-servo.exe --probe-media` (`EXIT_CODE=0`, **`sandboxed_probe=true`**):

| Codec / Container | `support` | `hw` (MFT probe) | Chi tiết từ WMF |
|---|---|---|---|
| `h264` | `Probably` | `false` | `H.264 / AVC: 1 SW MFT (no HW MFT)` *(giải mã thực `hw=true` qua DXVA khi mở `IMFSourceReader`)* |
| `vp8` | `Probably` | `false` | `VP8: 1 SW MFT (no HW MFT)` |
| `vp9` | `Probably` | `false` | `VP9: 1 SW MFT (no HW MFT)` |
| **`av1`** | **`Unsupported`** | `false` | **`AV1: no MFT registered on host`** |
| `aac` | `Probably` | `false` | `AAC: 1 SW MFT (no HW MFT)` |
| `mp3` | `Probably` | `false` | `MP3: 1 SW MFT (no HW MFT)` |
| `pcm` | `Probably` | `false` | `Native PCM/WAV parser + WASAPI` |
| `opus` | `Probably` | `false` | `Opus: 1 SW MFT (no HW MFT)` |
| `vorbis` | `Probably` | `false` | `Vorbis: 1 SW MFT (no HW MFT)` |
| `mp4` | `Probably` | `false` | `WMF MPEG-4 byte stream handler (IMFSourceReader)` |
| `webm` | `Maybe` | `false` | `Requires OS WebMediaExtensions/VP9 byte-stream verification` |

**Kết quả `canPlayType()` xác nhận qua CLI & `phase16_media_mse` (`4/4 PASS`):**
- `video/mp4; codecs="avc1.42E01E, mp4a.40.2"` → `"probably"`
- `audio/mp4; codecs="mp4a.40.2"` → `"probably"`
- `audio/mpeg` → `"probably"`
- `audio/wav` → `"probably"`
- `video/webm`, `video/webm; codecs="vp8, vorbis"`, `video/webm; codecs="vp9, opus"`, `audio/ogg; codecs="opus"` → `"maybe"`
- `video/mp4; codecs="av01.0.04M.08"` → **`""`** (trung thực `Unsupported`)
- **MSE / EME / DRM:** **`BLOCKED` (upstream `servo = "=0.9.0"`)** — `mediaSource: false`, `eme: false` (`web_platform_apis`). Không giả mạo hỗ trợ YouTube adaptive hay Widevine.

---

## 2. Sửa lỗi kỹ thuật trong Phase 16 (`e1ef184`)

- **Sửa lỗi `duration_ms` trong `crates/helix-servo-shell/src/media_backend.rs`:** `HelixServoPlayer::ensure_session()` trước đây tạo biến tạm `dur_slot_is_zero = Arc::new(...)` thay vì clone `self.duration_ms`, khiến `MediaEvent::Metadata` không cập nhật độ dài video và `seekable()`/`buffered()` luôn rỗng. Đã đổi sang `duration_ms: Arc<AtomicU64>` và clone đúng vào luồng pump.
- **Gia cố `crates/helix-media/src/broker.rs` & `pipe.rs`:** Giới hạn `MAX_RENDERER_BRIDGE_PLAYERS = 16`, kiểm tra quyền sở hữu `player_id` theo từng phiên renderer bridge, và siết chặt `is_valid_sddl_sid()`.

---

## 3. Benchmark Media Release (`media_benchmark.exe`)

Chế độ sandbox thực: `pid=20088 il=0x1000 restricted=true in_job=true enabled_privs=["SeChangeNotifyPrivilege"]`.

| Độ phân giải | Size KB | Init ms | 1st Frame ms | Audio ms | Decoded | Dropped | Underruns | Avg / Med / P95 / Max ms | CPU % | HW | Util Priv MB | Util WS MB | GPU Ded / Shr MB | Clean ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|
| **`480p`** | 85 | 88.4 | 137.5 | 13.4 | 90 | **26** | 6 | 120.1 / 26.5 / 561.4 / 666.3 | 25.9 | `true` | 110.75 | 93.70 | 21.48 / 27.90 | 150.6 |
| **`720p`** | 118 | 87.6 | 154.2 | 21.2 | 90 | **0** | 7 | 21.6 / 20.9 / 30.0 / 66.0 | 33.0 | `true` | 137.20 | 102.79 | 33.94 / 34.09 | 150.9 |
| **`1080p`** | 152 | 99.8 | 185.3 | 18.1 | 90 | **0** | 7 | 17.3 / 16.5 / 24.5 / 66.0 | 40.1 | `true` | 199.12 | 134.13 | 64.54 / 58.39 | 150.8 |

**Các workload đồng thời & vòng đời (`media_benchmark_release.txt`):**
- `WORKLOAD_PAUSE_RESUME_SEEK`: `pause_cmd=0.01ms`, `seek_ack=20.8ms`.
- `WORKLOAD_3_CONCURRENT_480P`: `frames=228`, `peak_priv=207.65MB`, `peak_ws=151.40MB`, `after_close_priv=139.92MB`, `cpu_pct=41.6%`.
- `WORKLOAD_5_MIXED`: `frames=450`, **`peak_priv=420.26MB < 512 MiB` (trần Job Object)**, `peak_ws=264.41MB`, `after_close_priv=318.88MB`, `cpu_pct=76.6%`.
- `WORKLOAD_10_CYCLES`: `before_priv=318.88MB` → `after_priv=237.48MB` (**`delta_priv=-81.40MB`**), cùng `pid=20088`.
- `BENCH_CLEAN_SHUTDOWN running=false`.

*Lưu ý trung thực:* Lần chạy `480p` đầu tiên gặp gai trễ (`dropped=26`, `max=666.3ms`) trong lúc khởi động pipeline lạnh; `720p` và `1080p` tiếp theo đều `dropped=0`.

---

## 4. Đường trình diễn Zero-Copy GPU GUI (`WGL_NV_DX_interop`)

Nguồn: [release_gpu_gui_p16.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/release_gpu_gui_p16.txt) (`NVIDIA GeForce RTX 3050 Laptop GPU`, `luid=0xfee3`, `interop=true`).

| Kịch bản GUI | `gpu_frames_ready` | `gpu_frames_presented` | `cpu_fallback_frames` | `cpu_readback_frames` | `active_pools` / `in_use_slots` (shutdown) | Kết luận |
|---|---:|---:|---:|---:|---:|---|
| **`HELIX_F_1080P_VIDEO`** | **112** | **115** | **`0`** | **`0`** | `0 / 0` | **Zero-copy GPU hoàn toàn** (`1080p` SMPTE rõ nét ở `gui_p16_1080p.png`). |
| **`HELIX_G_10_TABS_PLUS_VIDEO`** | **91** | **92** | **`0`** | **`0`** | `0 / 0` | **Zero-copy GPU hoàn toàn** khi mở kèm 10 tab. |

Kiểm thử GPU sâu (`media_d3d11_shared_texture` `9/9 PASS`, `media_gpu_sync_and_recovery_p14_3` `4/4 PASS`):
- Chuyển giao `SHARED_NTHANDLE` từ Low IL (`0x1000`) sang browser thành công.
- Từ chối sai adapter (`RTX 3050` vs `Intel UHD`) và handle không hợp lệ.
- `TEXTURE_LIFECYCLE_1000_OK vram_delta=+0.02MB`.
- `STAGE_E_DEVICE_RECREATION_10_OK`, `STAGE_E_CRASH_RECOVERY_20_OK bridge_rejected=true`.
- `STAGE_E_HANDOFF_1000_RESIZE_50_OK elapsed_ms=421.8 vram_delta_mb=32.21`.

---

## 5. Soak `1080p` Seek-Loop 180 giây — Phân tích Nút thắt Trung thực

Nguồn: [soak_media_1080p_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_media_1080p_180s.txt) (`sample_1080p.mp4` `1920x1080` H.264+AAC, `36` vòng seek-loop 5 giây, `elapsed_s=180.1`, `EXIT_CODE=0`, `SOAK_CLEAN_SHUTDOWN running=false`).

- **Ổn định tài nguyên (Tốt):**
  - `Util Priv` ổn định hoàn toàn từ `T=30s` đến `T=180s`: `229.44 → 229.86 → 230.64 → 223.22 → 223.67 → 223.73 MB` (`peak=230.64 MB`, **không rò rỉ tăng dần**). *(Ghi chú: `start_priv_mb=4.02 MB` là lúc `T=0s` chưa nạp decoder).*
  - `GPU Ded` cố định **`72.97 MB`** suốt `30s..180s`; `GPU Shr` `81.40 → 81.15 MB`.
  - `Threads` ổn định `28–33`; `Handles` ổn định `713–721`; **`underruns=8` đi ngang 100% suốt 150s**; **`errors=0`**, `hw_decode=true`, cùng `pid=8608`.
- **Nút thắt trung thực (`media_benchmark`):**
  - **`decoded=5250`, `dropped=3369 (64.2%)`, `p95_drift=956.1ms`, `max_drift=1037.3ms`.**
  - **Nguyên nhân:** công cụ CLI `media_benchmark.exe` đọc khung hình bằng **CPU BGRA8 readback qua Named Pipe** kết hợp với vòng lặp **seek cưỡng bức liên tục mỗi 5 giây (`36` lần trong `180s`)**. Điều này khác hẳn đường trình diễn GUI thật (`WGL_NV_DX_interop`, **`cpu_readback_frames=0`**, `cpu_fallback_frames=0`). Tuy vậy, việc `dropped` cao dưới seek churn `1080p` readback được ghi nhận thẳng thắn là giới hạn cần lưu ý và không được che giấu.

---

## 6. Giới hạn đã biết

- **AV1:** `Unsupported` (không có MFT trên máy chủ thử nghiệm).
- **WebM / OGG:** `Maybe`; probe header-only trả lỗi WMF an toàn (`0xC00D3E8C` / `0xC00D3E84`).
- **MSE / EME / DRM:** `BLOCKED` upstream (`servo 0.9.0`).
- **Độ bền media >180 giây:** `NOT_TESTED`.
