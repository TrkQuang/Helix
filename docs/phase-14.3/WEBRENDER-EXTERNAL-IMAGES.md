# Báo cáo Cầu nối `HelixMediaExternalImages` & Tích hợp WebRender (Stage C — Phase 14.3)

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.3-native-gpu-presentation`
- **Kết luận GATE C:** **`PASS`** — Khung `<video>` H.264+AAC `480p` thực tế đã được WebRender lấy mẫu thẳng từ `D3D11 SHARED_NTHANDLE` thông qua **`WGL_NV_DX_interop`**, **`cpu_readback_frames = 0`**, **`cpu_fallback_frames = 0`**, đúng hướng thẳng đứng và đúng màu SMPTE!

---

## 1. Kiến trúc Đường Ống Hoàn Chỉnh Đã Chạy Thật
```text
Media Utility (Low IL 0x1000, Restricted Token, Job Object 512 MiB)
  └─ WmfSourceDecoder::open_nv12_with_d3d (MFVideoFormat_NV12 + audio float32 + seek)
       └─ IMFDXGIBuffer::GetResource (VRAM, 0 CPU readback)
            └─ CopySubresourceRegion -> 3-slot SharedGpuSurface ring [SHARED_NTHANDLE | SHARED_KEYEDMUTEX]
                 └─ MediaEvent::GpuSurfacePoolReady (CHỈ gửi cho Browser Process, bị chặn trên AppContainer bridge!)
                      └─ Browser Broker: DuplicateHandle + kiểm tra adapter_luid -> GpuFrameRegistry
                           └─ MediaEvent::GpuFrameReady { gpu_token: u32, slot_index, generation, width, height, pts_ms }
                                └─ AppContainer Renderer: VideoFrameData::Texture(gpu_token) [0 byte pixel!]
                                     └─ WebRender Thread: HelixMediaExternalImages::lock(glplayer_id)
                                          ├─ GLPlayerMsg::Lock (timeout 50ms, không bao giờ treo UI!)
                                          ├─ drain_superseded_by_token() (nhả mailbox key 1 -> 0 tức thì)
                                          ├─ IDXGIKeyedMutex::AcquireSync(1, 50ms) [raw vtable HRESULT]
                                          ├─ D3d11Nv12Converter (VideoProcessorBlt NV12 -> BGRA8 GPU)
                                          ├─ IDXGIKeyedMutex::ReleaseSync(0)
                                          └─ wglDXLockObjectsNV -> ExternalImageSource::NativeTexture(gl_tex_id)
                                               └─ HelixTopDownMediaWrapper (swap uv0.y/uv1.y -> đứng thẳng!)
                                                    └─ OffscreenRenderingContext -> glBlitFramebuffer -> HWND SwapBuffers
```

---

## 2. Hai Lỗi Thực Đã Phát Hiện & Sửa Triệt Để Nhờ Chụp Ảnh Thực
1. **Video bị lật ngược trục Y:** `WebRenderExternalImageHandlers::lock` mặc định trả `TexelRect(0, h, w, 0)` (bottom-up OpenGL), trong khi D3D11 texture là top-down. Sửa bằng **`HelixTopDownMediaWrapper`** trong `patches/servo-paint-0.9.0/painter.rs` hoán đổi `img.uv.uv0.y` ↔ `img.uv.uv1.y` cho riêng `WebRenderImageHandlerType::Media` (**0 copy thêm, 0 VRAM thêm**).
2. **`IDXGIKeyedMutex(producer): WAIT_TIMEOUT` khi decode nhanh hơn WebRender:** Với vòng 2 slot, khi trình duyệt bỏ qua slot cũ để lấy slot mới hơn, slot cũ bị kẹt ở `key = 1` và `utility.rs` lầm tưởng EOF. Sửa bằng:
   - Theo dõi `superseded` trong `GpuFrameRegistry` + `release_superseded_slot()` (`acquire_sync(1, 0) → release_sync(0)`).
   - Nâng ring mặc định lên **3 slot** (2 slot trong `low_memory_mode`).
   - Bỏ qua trùng lặp convert khi WebRender repaint cùng `frame_sig = (player_id, slot_index, generation, pts_ms)`.
   - Xoay `cursor` và retry sạch khi gặp `WAIT_TIMEOUT` thay vì kết thúc playback.

---

## 3. Bảo mật & Chống Đụng độ Đa Tiến Trình
- **`gpu_token: u32` toàn cục:** Trong `-M`, `player_id` chứa `(child_pid << 32)` nên **không vừa** `u32`. Broker đóng dấu `gpu_token` 32-bit duy nhất toàn Browser cho từng player trong `GpuFrameRegistry`, loại bỏ hoàn toàn nguy cơ va chạm token giữa nhiều tab `AppContainer`.
- **Không lộ handle ra `AppContainer`:** `broker.rs` chặn tường minh `ConfigureGpuTarget` từ bridge và **không bao giờ** chuyển tiếp `GpuSurfacePoolReady` sang Renderer.

---

## 4. Bằng chứng Đầu ra Thực tế (`gui_480p.png` — Đã Kiểm tra Thị giác)
```text
RENDER_BACKEND=gpu-wgl-d3d11 adapter="NVIDIA GeForce RTX 3050 Laptop GPU" luid=0xfee3 interop=true
WEBRENDER_MEDIA_HANDLER=helix-gpu-wgl-d3d11
GPU_MEDIA_STATS={"active_pools":1,"in_use_slots":0,"gpu_frames_ready":4,"gpu_frames_presented":3,"cpu_fallback_frames":0,"cpu_readback_frames":0}
GUI_480P_EXIT=0
```
- Ảnh `docs/phase-14.3/screenshots/gui_480p.png`: **dải màu SMPTE đúng thứ tự (Trắng, Vàng, Xanh lơ, Xanh lá, Tím, Đỏ, Xanh dương)**, thanh nâu tối nằm đúng phía **dưới**, thanh tiến trình trắng hiển thị rõ bên trái.
