# Stage A — Kiểm toán Toàn bộ Media Pipeline Hiện tại (Phase 14.2)

- **Ngày kiểm toán:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Baseline xuất phát:** `feature/phase-14.1-media-hardening` @ `2bdf534` (`036f6c6 → 9e16d75 → 7e16f37 → 2bdf534`)
- **Trạng thái `main`:** `91a7a5e` *(không sửa đổi)*
- **Trạng thái `feature/phase-14.0-media-foundation`:** `3db8e9e` *(không sửa đổi)*
- **Working tree lúc audit:** Sạch (`nothing to commit, working tree clean`)

---

## 1. Sơ đồ Media Pipeline Thực tế (Xác minh từ Mã nguồn)

```text
Browser / Renderer AppContainer (helix-servo.exe -M)
  │  (bytes nén qua Named Pipe \\.\pipe\LOCAL\helix-media-ac-*, SDDL exact-SID)
  ▼
Media Utility Process (Restricted Token + Low IL 0x1000 + Job Object 512 MiB)
  ├─ MemoryByteStream (crates/helix-media/src/wmf/memory_stream.rs, MAX_PENDING_READS=64)
  ├─ WmfSourceDecoder (crates/helix-media/src/wmf/decoder.rs)
  │    ├─ D3d11VideoContext (crates/helix-media/src/wmf/d3d11.rs) -> 1 ID3D11Device / player (!)
  │    ├─ IMFSourceReader yêu cầu output subtype: MFVideoFormat_RGB32 (thay vì NV12!)
  │    └─ extract_bgra_frame(): ConvertToContiguousBuffer -> Lock -> COPY #1 (GPU->CPU readback)
  │                                                               + COPY #2 (stride -> Vec<u8> + alpha=0xFF)
  ├─ utility.rs (player_worker_main)
  │    ├─ AvSyncClock (clock.rs) + WasapiAudioOutput (wasapi.rs)
  │    │    └─ BUG-14.1-SYNC-01: IAudioClock::GetPosition không reset/anchor sau Seek(0.0)
  │    ├─ send_event(MediaEvent::VideoFrame { bgra: Vec<u8> }) -> COPY #3 (Named Pipe user->kernel->user)
  │    └─ KHÔNG recycle frame.bgra về FrameBufferPool sau khi gửi (!)
  ▼
Browser Process (broker.rs) -> AppContainer Bridge Pipe -> COPY #4 (chỉ trong chế độ -M)
  ▼
Renderer Process (crates/helix-servo-shell/src/media_backend.rs)
  ├─ RawBgraBuffer(Arc<Vec<u8>>) -> VideoFrameData::Raw (servo-media-player 0.9.0)
  ├─ render_use_gl() -> false
  ├─ servo-script -> IPC GenericSharedMemory -> COPY #5 (CPU upload sang Servo Paint)
  ▼
SoftwareRenderingContext (crates/helix-servo-shell/src/engine.rs)
  └─ WebRender (software rasterizer) -> softbuffer -> cửa sổ hệ điều hành
```

---

## 2. Trả lời 13 Câu hỏi Kiểm toán Bắt buộc

| # | Câu hỏi | Kết quả xác minh trực tiếp từ mã nguồn |
|---:|---|---|
| 1 | Frame được decode ở đâu? | Trong tiến trình `--media-process` (`Low IL 0x1000`), qua `IMFSourceReader` gắn `IMFDXGIDeviceManager` (`d3d11.rs`, `hw=true`). |
| 2 | Frame thực tế nằm trong RAM hay VRAM? | Lúc giải mã DXVA nằm trong **VRAM** (`ID3D11Texture2D`), nhưng vì `configure_video()` (`decoder.rs:342`) yêu cầu `MFVideoFormat_RGB32` rồi gọi `ConvertToContiguousBuffer()` + `Lock()`, frame ngay lập tức bị đọc về **System RAM**. |
| 3 | Pixel format trước và sau decode? | Trong H.264/DXVA nội bộ là `NV12` (YUV 4:2:0 semi-planar), sau đó WMF chuyển màu sang `RGB32` (`BGRA8` đóng gói 32-bit, alpha không xác định nên Helix phải gán `px[3] = 255`). |
| 4 | Có bao nhiêu CPU memory copy? | **4 lần trong chế độ trực tiếp** và **5 lần trong chế độ `-M` (`AppContainer`)**: (1) readback `IMFMediaBuffer`, (2) `copy_from_slice` theo stride vào `Vec<u8>`, (3) ghi/đọc Named Pipe Browser↔Utility, (4) bridge pipe Browser↔Renderer (`-M`), (5) upload vào `GenericSharedMemory` của Servo/WebRender. |
| 5 | Có GPU copy hay không? | Có nội bộ trong driver DXVA khi chuyển `NV12 → RGB32` sang staging buffer để phục vụ `IMFMediaBuffer::Lock`. |
| 6 | Có CPU readback hay không? | **Có — bắt buộc** tại `decoder.rs:248` (`IMFMediaBuffer::Lock`). |
| 7 | Có GPU upload lại hay không? | Trong chế độ `SoftwareRenderingContext` hiện tại (`engine.rs:634`), không có GPU swapchain trực tiếp từ WebRender; frame đi qua software compositor (`softbuffer`). Khi bật GPU context trong tương lai, bản sao CPU sẽ phải upload lại lên GPU. |
| 8 | `FrameBufferPool` đang giữ bao nhiêu frame? | `MAX_FRAME_POOL_SLOTS = 4` (`limits.rs:15`). Tuy nhiên tại `utility.rs:636-658`, `decoder.recycle_frame_buffer(frame.bgra)` **chỉ** được gọi ở nhánh `SyncDecision::DropLate`! Nhánh `PresentNow` và `Wait` move `frame.bgra` vào `MediaEvent::VideoFrame` rồi drop luôn → mất tác dụng tái sử dụng pool, gây heap churn `~240 MiB/s` ở 1080p 30fps! |
| 9 | Khi frame cũ không còn cần thiết thì được giải phóng lúc nào? | Ngay sau khi `write_event` serialize xong trong `utility.rs` (drop `Vec<u8>`), phía Renderer giữ `Arc<Vec<u8>>` trong `RawBgraBuffer` đến khi `servo-script` hoàn tất render. |
| 10 | IPC có đang truyền nguyên frame `BGRA8` không? | **Có.** `protocol.rs` gửi toàn bộ `width * height * 4` byte (`1.56 MiB` @ 480p, `3.52 MiB` @ 720p, `7.91 MiB` @ 1080p). |
| 11 | Có thể truyền shared GPU resource thay vì raw pixel buffer không? | **Có ở tầng OS/Helix (`D3D11 + DXGI SHARED_NTHANDLE + IDXGIKeyedMutex + DuplicateHandle`)** — `windows 0.62.2` trên host đã có đủ `IDXGIResource1`, `ID3D11Device1`, `IDXGIKeyedMutex`, `IDXGIFactory4`, `ID3D11VideoDevice`, `ID3D11VideoContext`, `IMFDXGIBuffer`, `MFVideoFormat_NV12`, `DuplicateHandle`. |
| 12 | WebRender hiện có khả năng import external GPU texture không? | **Chưa ở kiến trúc hiện tại.** `engine.rs:634` dùng `SoftwareRenderingContext` (không có GPU device D3D11 chia sẻ). Hơn nữa, `servo-media-player-0.9.0/src/video.rs` chỉ định nghĩa `VideoFrameData::{Raw(Arc<Vec<u8>>), Texture(u32), OESTexture(u32)}` (chỉ OpenGL texture ID, **không** có NT handle DXGI/D3D11). `patches/servo-paint-0.9.0/webrender_external_images.rs` hiện chỉ đăng ký `WebGLExternalImages` (`surfman` swapchain) và `WebGpuExternalImages`. |
| 13 | Có cần thay đổi Servo integration hay không? | **Có**, nếu muốn zero-copy end-to-end tới màn hình: cần chuyển `SoftwareRenderingContext` sang hardware GPU context, mở rộng `VideoFrameData` (hoặc external image registry) nhận D3D11/ANGLE shared texture, và quản lý lifetime liên tiến trình. |

---

## 3. Phân biệt Chính xác Các Khái niệm Zero-Copy

| Thuật ngữ | Ý nghĩa kỹ thuật | Trạng thái tại Helix |
|---|---|---|
| **Zero CPU copy** | Không chép pixel qua CPU/System RAM (`IMFMediaBuffer::Lock` bị loại bỏ giữa Producer và Consumer). | PoC Stage E đạt được giữa `WmfNv12GpuDecoder` → `SharedGpuSurface` → `ImportedSharedTexture`. |
| **Zero GPU copy** | Không sao chép texture giữa các vùng nhớ VRAM (thậm chí không `CopySubresourceRegion`). | **Chưa đạt** (cần ring texture surface trực tiếp từ DXVA decoder array). |
| **GPU resource sharing** | Chia sẻ cùng một `ID3D11Texture2D` giữa 2 `ID3D11Device` / 2 tiến trình qua `DXGI SHARED_NTHANDLE` + `DuplicateHandle`. | Mục tiêu triển khai & kiểm chứng thực nghiệm ở Stage E. |
| **GPU format conversion** | Dùng `ID3D11VideoProcessor` chuyển `NV12 → BGRA8` ngay trên GPU theo ma trận màu BT.601/BT.709 và nominal range. | Mục tiêu triển khai & kiểm chứng ở Stage F. |
| **Zero-copy end-to-end** | Từ decode phần cứng → compositor → trình chiếu màn hình không có bất kỳ bản sao CPU nào và không copy dư thừa. | **BLOCKED bởi `SoftwareRenderingContext` và `servo-media-player-0.9.0`** (báo cáo trung thực ở Stage G). |

---

## 4. Ba Nguyên nhân Gốc Đã Xác định Cho Phase 14.2

1. **`BUG-14.1-SYNC-01` (A/V drift `-986.6 ms/s` khi lặp `Seek(0.0)`):**
   - `wasapi.rs:357-366` đọc `clock.GetPosition(&mut pos, None)` và cộng thẳng vào `base_pts_ms` **mà không gọi `client.Stop()` + `client.Reset()` và không lưu mốc neo phần cứng (`hw_pos_anchor`)**.
   - `utility.rs:556` tại `EndOfStream` không pause `WasapiAudioOutput` và `AvSyncClock`.
   - Không có `seek_generation` để từ chối frame hình/mẫu âm thanh cũ sau seek.
   - `clock.rs:116` dùng `Vec` bị đóng băng sau `2048` mẫu đầu tiên và trục X `ref_ms` bị lùi khi `Seek(0.0)`.
2. **Nút thắt bộ nhớ `5 mixed` chạm trần cứng `512 MiB`:**
   - `WmfSourceDecoder::open()` (`decoder.rs:53`) tạo **1 `ID3D11Device` riêng biệt cho mỗi player** → 5 player = 5 thiết bị D3D11 + 5 driver heap + 5 bộ surface DXVA riêng biệt!
   - `utility.rs` không trả `frame.bgra` lại `FrameBufferPool` ở nhánh `PresentNow`/`Wait`, và `MAX_FRAME_POOL_SLOTS = 4` hơi lớn khi nhiều player chạy đồng thời.
3. **Phần cứng GPU kép trên host:**
   - `NVIDIA GeForce RTX 3050 Laptop GPU` (driver `32.0.16.1091`, ~4 GB VRAM)
   - `Intel(R) UHD Graphics` (driver `32.0.101.6790`, ~2 GB)
   - Bắt buộc kiểm tra `adapter LUID` trước khi mở `OpenSharedResource1` và có fallback sạch khi sai lệch adapter.
