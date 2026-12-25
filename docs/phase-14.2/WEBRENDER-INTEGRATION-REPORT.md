# Stage G — Đánh giá Khả năng Tích hợp D3D11 Shared Texture vào Servo 0.9.0 / WebRender

- **Ngày kiểm toán:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Trạng thái Gate G6 (WebRender Integration):** **`BLOCKED`** *(bị chặn bởi kiến trúc hiện tại của `Servo 0.9.0` và `SoftwareRenderingContext` — tuyệt đối không giả lập zero-copy!)*

---

## 1. Bằng chứng Kiểm toán Trực tiếp Từ Mã nguồn

### 1.1. `crates/helix-servo-shell/src/engine.rs` (dòng 26, 581, 634)
```rust
let rc = Rc::new(SoftwareRenderingContext::new(safe_size)...);
```
- Helix Shell hiện chạy **1 `SoftwareRenderingContext`** dùng chung cho tất cả tab (`WebView`).
- `SoftwareRenderingContext` rasterize qua CPU (`swgl`) và xuất framebuffer sang cửa sổ qua `softbuffer`. **Không** tồn tại `ID3D11Device` / swapchain phần cứng của WebRender để import trực tiếp `DXGI SHARED_NTHANDLE`.

### 1.2. `servo-media-player-0.9.0/src/video.rs` (Cargo registry upstream)
```rust
pub enum VideoFrameData {
    Raw(#[conditional_malloc_size_of] Arc<Vec<u8>>),
    Texture(u32),
    OESTexture(u32),
}
```
- `VideoFrameData` **chỉ** hỗ trợ:
  1. `Raw(Arc<Vec<u8>>)` — pixel CPU `BGRA8`.
  2. `Texture(u32)` — OpenGL texture ID cục bộ trong cùng GL context.
  3. `OESTexture(u32)` — Android `EGLImage` / `GL_TEXTURE_EXTERNAL_OES`.
- **Không** có biến thể nào chấp nhận **Windows `HANDLE` (DXGI NT handle)**, `ID3D11Texture2D`, hay `IDXGIKeyedMutex`.

### 1.3. `crates/helix-servo-shell/patches/servo-paint-0.9.0/webrender_external_images.rs` (dòng 17–91)
- Hiện chỉ có `WebGLExternalImages` (khóa `surfman::chains::SwapChains<WebGLContextId, Device>` trả về `ExternalImageSource::NativeTexture(gl_texture_id)`) và `WebGpuExternalImages`.
- `render_use_gl()` trong `crates/helix-servo-shell/src/media_backend.rs:674` trả `false` để đi qua nhánh `ImageFormat::BGRA8` `GenericSharedMemory` ổn định của WebRender.

---

## 2. Tại sao Không Ép Patch Upstream Trong Phase 14.2?
1. Muốn nối trực tiếp **`D3D11 NV12 Shared NT Handle`** từ Media Utility Process tới WebRender mà **không** copy qua CPU, bắt buộc phải:
   - Chuyển `engine.rs` từ `SoftwareRenderingContext` sang **hardware GPU `WindowRenderingContext` / ANGLE D3D11** (lưu ý: cần kiểm chứng lại ổn định với **RTX 3050 + Intel UHD** và **10-tab memory budget** trên laptop 8 GB RAM!).
   - Bổ sung nhánh **`ExternalImageSource` / ANGLE `EGL_D3D_TEXTURE_2D_SHARE_HANDLE_ANGLE` (hoặc `EGL_ANGLE_d3d_share_handle_client_buffer`)** trong `servo-paint`, `servo-media-player`, và `servo-script`.
   - Bổ sung cơ chế truyền NT handle an toàn qua `Browser Broker` vào GPU/Compositor thread (KHÔNG cho Renderer `AppContainer` tự giữ handle đặc quyền tùy tiện).
2. Nếu cố tình đọc ngược texture GPU về CPU rồi đưa vào `VideoFrameData::Raw` thì đó **không phải zero-copy** (thậm chí chậm hơn và làm xấu thêm RAM). Helix chọn **báo cáo `G6 = BLOCKED` trung thực**.

---

## 3. Lộ trình Tích hợp Đề xuất cho Phase 14.3
1. **PoC `WindowRenderingContext` (ANGLE D3D11):** Chuyển riêng chế độ cửa sổ GUI sang ANGLE D3D11 (giữ `SoftwareRenderingContext` làm fallback cho `--headless` và máy không hỗ trợ GPU).
2. **External Image Broker Registry:** Mở rộng `webrender_external_images.rs` bằng `HelixMediaExternalImages` nhận `(frame_id, width, height, pts_ms, format)` — WebRender thread lấy `ImportedSharedTexture` từ Broker, khóa `IDXGIKeyedMutex::AcquireSync(1)` trong `lock()`, bind sang ANGLE EGL texture (`NV12` shader hoặc `BGRA8` từ `ID3D11VideoProcessor`), và nhả `ReleaseSync(0)` trong `unlock()`.
3. **Bảo mật `AppContainer`:** Renderer `AppContainer` **không** bao giờ chạm tới `HANDLE` DXGI — chỉ gửi `frame_id` / `player_id` để compositor trong Browser Process kết xuất thẳng vào layer video.
