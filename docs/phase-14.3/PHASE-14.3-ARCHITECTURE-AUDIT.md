# Stage A — Kiểm toán Kiến trúc & Đánh giá Khả thi GPU Presentation (Phase 14.3)

- **Ngày kiểm toán:** 2026-12-25
- **Nhánh mới:** `feature/phase-14.3-native-gpu-presentation` *(tách trực tiếp từ `feature/phase-14.2-zero-copy-media` @ `7c47d24`)*
- **Kết luận GATE A:** **`GO`** — `Servo 0.9.0` + `surfman 0.14.0` (`wgl`) **đã sẵn có** `WindowRenderingContext`, `OffscreenRenderingContext`, `ID3D11Device` và **`WGL_NV_DX_interop`** (không cần Chromium ANGLE hay thêm dependency mới!).

---

## 1. Phân tách 5 Hệ thống Độc lập

| Thành phần | Trách nhiệm | Công nghệ hiện tại (Phase 14.2) | Mục tiêu Phase 14.3 |
|---|---|---|---|
| **A. Browser native UI rendering** | Tab bar, omnibox, buttons, overlays | `chrome.rs` → `softbuffer` CPU | Upload dải texture GL (`gleam::gl::Gl`) → `glBlitFramebuffer` (Y-flip) vào FBO 0 |
| **B. Servo web-content rendering** | DOM/CSS/Layout/Canvas/WebGL | `SoftwareRenderingContext` (CPU `swgl`) | **`WindowRenderingContext`** + **`OffscreenRenderingContext`** (`surfman::wgl`, GPU) |
| **C. Video decoding** | Giải mã H.264/AAC/MP3/WAV | `WmfSourceDecoder` (`BGRA8` CPU readback) | **`WmfNv12GpuDecoder`** (`IMFDXGIBuffer`, `NV12` VRAM) trong Media Utility Low-IL |
| **D. GPU texture sharing** | Chuyển frame an toàn liên tiến trình | PoC riêng (`ExportSharedTestFrame`) | **`GpuFrameRegistry`** + `SHARED_NTHANDLE | SHARED_KEYEDMUTEX` + `DuplicateHandle` (chỉ trong Browser Process) |
| **E. WebRender compositing** | Ghép layer video vào trang web | `ImageFormat::BGRA8` `GenericSharedMemory` | **`HelixMediaExternalImages`** (`WebRenderImageHandlerType::Media` + `WGL_NV_DX_interop`) |

---

## 2. Kiến trúc Hiện tại vs Kiến trúc Mục tiêu

### Hiện tại (Phase 14.2 — Production Path)
```text
WMF DXVA -> BGRA8 CPU readback -> Named Pipe -> Browser Broker -> SoftwareRenderingContext -> softbuffer (CPU)
```

### Mục tiêu (Phase 14.3 — Native GPU GUI Path)
```text
Media Utility Process (Restricted Token + Low IL 0x1000 + Job Object 512 MiB)
  └─ WMF DXVA -> IMFDXGIBuffer (NV12 VRAM)
       └─ CopySubresourceRegion -> SharedGpuSurface [SHARED_NTHANDLE | SHARED_KEYEDMUTEX] (ring 2 slot)
            └─ Browser Broker (DuplicateHandle + kiểm tra adapter_luid + GpuFrameRegistry)
                 └─ WebRender Thread: HelixMediaExternalImages::lock()
                      ├─ IDXGIKeyedMutex::AcquireSync(1, 50ms) [kiểm tra raw HRESULT]
                      ├─ ID3D11VideoProcessor (NV12 -> RGBA8/BGRA8 trên GPU)
                      ├─ IDXGIKeyedMutex::ReleaseSync(0)
                      └─ wglDXLockObjectsNV -> ExternalImageSource::NativeTexture(gl_tex_id)
                           └─ WebRender GPU Composite -> OffscreenRenderingContext FBO
                                └─ glBlitFramebuffer -> WindowRenderingContext (HWND FBO 0) -> SwapBuffers
```
**Headless / Unsupported GPU fallback:** giữ nguyên `SoftwareRenderingContext` + `BGRA8` CPU pipeline, ghi log rõ ràng `RENDER_BACKEND=cpu-software-fallback reason=...`.

---

## 3. Phân tích Tương thích API Thực tế (Xác minh từ Mã nguồn)

### 3.1. `servo 0.9.0` & `surfman 0.14.0` (`wgl` vs `mozangle`)
- Kiểm tra `Cargo.lock` và `servo-0.9.0/Cargo.toml`: `servo = "=0.9.0"` mặc định dùng **`surfman = "0.14.0"` backend `wgl`**, **không** kích hoạt feature `no-wgl` (`mozangle` / ANGLE C++).
- `surfman::wgl::Device` (`surfman-0.14.0/src/wgl/device.rs`):
  - Tự tạo `ID3D11Device` phần cứng (`D3D_DRIVER_TYPE_HARDWARE`).
  - Tự mở **`WGL_NV_DX_interop`** (`wglDXOpenDeviceNV`).
  - Công khai qua `WindowRenderingContext::surfman_details()` → `device.native_device()` trả về `NativeDevice { d3d11_device: *mut ID3D11Device, gl_dx_interop_device: HANDLE }`.
- `servo-paint-api-0.9.0/rendering_context.rs`:
  - `WindowRenderingContext::new(display_handle, window_handle, size)` tạo GL context gắn `HWND`.
  - `window_rc.offscreen_context(content_size)` tạo `OffscreenRenderingContext`.
  - `offscreen_rc.render_to_parent_callback()` blit FBO nội dung web sang FBO 0 cửa sổ bằng `glBlitFramebuffer` (0 CPU readback).
- **Lợi thế vượt trội so với `mozangle` (ANGLE):** Không kéo mã nguồn/DLL C++ ANGLE của Chromium vào build MSVC, không tăng dung lượng binary, không thêm third-party crate mới vào `Cargo.lock`.

### 3.2. `WebRender` External Image API & `servo-media-player-0.9.0`
- `servo-paint-api-0.9.0/lib.rs`:
  - `WebRenderExternalImageHandlers` có sẵn 3 khe: `WebGl`, **`Media`**, `WebGpu`.
  - `ExternalImageHandler::lock` trả `ExternalImage { uv: TexelRect::new(0.0, size.height as f32, size.width as f32, 0.0), source: ExternalImageSource::NativeTexture(texture_id) }`.
- `crates/helix-servo-shell/patches/servo-paint-0.9.0/painter.rs:182`: đã gọi `WindowGLContext::initialize_image_handler(&mut external_image_handlers)`.
- `servo-script-0.9.0/.../media_frame_renderer.rs`: khi `frame.is_gl_texture()` (`VideoFrameData::Texture(token_u32)`), tự động:
  1. Gửi `GLPlayerMsg::RegisterPlayer` lấy `ExternalImageId` thuộc `WebRenderImageHandlerType::Media`.
  2. Gửi `SerializableImageData::External(ExternalImageData { id, image_type: ExternalImageType::TextureHandle(ImageBufferKind::Texture2D), normalized_uvs: false })`.
  3. Khi `PlayerEvent::VideoFrameUpdated` tới, `HTMLMediaElement` gọi `node.dirty(NodeDamage::Other)` kích hoạt repaint WebRender!
- **Lỗi tiềm ẩn của `GLPlayerExternalImages` upstream:** `.recv().unwrap()` có thể treo vô hạn nếu Renderer `AppContainer` bị treo/crash.
- **Patch tối thiểu trong `patches/servo-paint-0.9.0/{lib.rs, painter.rs}` (~25 dòng):** cho phép `helix-servo-shell` đăng ký factory `HelixMediaExternalImages` ghi đè khe `WebRenderImageHandlerType::Media` với timeout giới hạn `50 ms`, không đụng bất kỳ crate nào khác.

### 3.3. Hạn chế `surfman::wgl::Device::create_surface_texture`
- `surfman-0.14.0/src/wgl/device.rs:1045` dùng API cũ `OpenSharedResource` (không mở được `SHARED_NTHANDLE` modern NT handle).
- Do đó `helix-media::wmf::wgl_interop` phải tự gọi `wglDXRegisterObjectNV`, `wglDXLockObjectsNV`, `wglDXUnlockObjectsNV`, `wglDXUnregisterObjectNV` trực tiếp trên `gl_dx_interop_device` của `surfman` và `ID3D11Texture2D` local đã chuyển màu GPU (sử dụng C shim nhỏ `wgl_dx_interop_shim.c` biên dịch bằng MSVC `cl.exe` để giữ **`0` `std::mem::transmute`** trong Rust!).

---

## 4. Phân tích Dependency (`Cargo.lock`)
- Các crate cần expose trong `crates/helix-servo-shell/Cargo.toml` dưới feature `servo-engine`: `gleam = "0.15"`, `raw-window-handle = "0.6"`, `servo-paint = "=0.9.0"`, `servo-paint-api = "=0.9.0"`, `surfman = "0.14.0"`.
- **Tất cả đều ĐÃ có sẵn trong `Cargo.lock`** (dependency bắc cầu của `servo = "=0.9.0"`).
- **Zero** dependency Chromium / WebView2 / ANGLE / GStreamer / FFmpeg / OpenSSL mới.

---

## 5. Mô hình Sở hữu GPU, Threading, COM & KeyedMutex
- **Adapter LUID:** Đọc trực tiếp `adapter_luid` từ `ID3D11Device` do `surfman::wgl` tạo (`IDXGIDevice::GetAdapter → GetDesc`). Truyền `ConfigureGpuTarget { adapter_luid, enabled: true }` xuống Media Utility để ép `WmfNv12GpuDecoder` giải mã trên **cùng GPU** (chặn triệt để chia sẻ chéo `RTX 3050 0x10040` ≠ `Intel UHD 0x11298`).
- **Threading & COM:**
  - Browser UI / WebRender thread: sở hữu `WindowRenderingContext`, `OffscreenRenderingContext`, `HelixMediaExternalImages` và `wgl_interop` (WGL context chỉ current trên luồng này).
  - Media Utility worker threads: `COINIT_MULTITHREADED` + `ID3D10Multithread::SetMultithreadProtected(true)` dùng chung `Arc<D3d11VideoContext>`.
  - Đồng bộ liên tiến trình: `IDXGIKeyedMutex` (Producer key `0 → 1`, Consumer key `1 → 0`, timeout `50 ms`, kiểm tra **raw `HRESULT`** chống bẫy `WAIT_TIMEOUT = 0x102`).
- **Vòng đời slot:** Browser `GpuFrameRegistry` theo dõi `FrameSlotRing`; không ghi đè slot khi `InUse`, không giải phóng handle khi WebRender chưa gọi `unlock()`.

---

## 6. Ranh giới Bảo mật
- **Renderer `AppContainer` (`Caps=0`, `Low IL 0x1000`):** **KHÔNG bao giờ** nhận hay chạm vào `HANDLE` DXGI; chỉ nhận metadata `GpuFrameReady { player_id, slot_index, generation, width, height, pts_ms }`.
- **Browser Broker:** tự gọi `DuplicateHandle` trên `process_handle` của Media Utility do chính Broker sở hữu (`bInheritHandle = FALSE`), kiểm tra khớp `adapter_luid` và handle hợp lệ.
- **Media Utility:** tiến tới loại bỏ `OW` trên Named Pipe SDDL bằng `LogonSid` và đánh giá bỏ `TokenUser` khỏi `RestrictedSids` (Stage F), giữ nguyên trần cứng `512 MiB` Job Object.

---

## 7. Rủi ro Tích hợp Đã Xác định & Biện pháp Kiểm soát
1. **Lật trục Y (`UV` top-down vs bottom-up):** `WebRenderExternalImageHandlers` đặt `TexelRect(0, h, w, 0)`. Bắt buộc kiểm thử bằng fixture 2 màu trên-đỏ/dưới-xanh qua ảnh chụp GUI thực ở Stage C/D và xử lý flip chính xác trên GPU nếu cần.
2. **Đảo kênh màu `R/B` (`RGBA8` vs `BGRA8`):** Xác minh giá trị pixel thực qua `wglDXRegisterObjectNV` (chọn `DXGI_FORMAT_R8G8B8A8_UNORM` hoặc `B8G8R8A8_UNORM` khớp chính xác kênh RGB OpenGL).
3. **Không dùng `transmute` cho `wglGetProcAddress`:** Dùng C shim chuẩn biên dịch cùng MSVC (không dùng `std::mem::transmute` trong Rust).
4. **Driver laptop hai GPU (`RTX 3050` + `Intel UHD`):** Xác minh thực tế LUID được `surfman` chọn; luôn kiểm tra `adapter_luid` và fallback CPU an toàn khi lệch adapter hoặc mất device (`DXGI_ERROR_DEVICE_REMOVED`).
