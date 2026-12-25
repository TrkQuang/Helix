# Báo cáo Tích hợp Ngữ cảnh Đồ họa Native `surfman::wgl` + `D3D11` (Stage B — Phase 14.3)

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.3-native-gpu-presentation`
- **Kết luận GATE B:** **`PASS`** *(chạy thật trên `NVIDIA GeForce RTX 3050 Laptop GPU`, `interop=true`, `0` dependency bên thứ ba mới, `0` `std::mem::transmute` trong Rust, `#![forbid(unsafe_code)]` giữ nguyên trên `helix-servo-shell`)*

---

## 1. Tại sao Dùng `surfman::wgl` + `WGL_NV_DX_interop` Thay Vì ANGLE (`mozangle`)?
- `servo = "=0.9.0"` trên Windows mặc định biên dịch `surfman = "0.14.0"` backend `wgl` (không bật `no-wgl` / `mozangle`).
- `surfman::wgl::Device` tự khởi tạo **`ID3D11Device` phần cứng** và mở **`WGL_NV_DX_interop`** (`wglDXOpenDeviceNV`), công khai qua `WindowRenderingContext::surfman_details().0.native_device()`.
- Tránh hoàn toàn việc kéo mã nguồn C++ ANGLE của Chromium, `libEGL.dll` / `libGLESv2.dll` vào build MSVC.
- Chỉ expose các crate **đã có sẵn trong `Cargo.lock`** dưới feature `servo-engine`: `gleam 0.15.1`, `raw-window-handle 0.6.2`, `servo-paint 0.9.0`, `servo-paint-api 0.9.0`, `surfman 0.14.0`.

---

## 2. Triển khai Cụ thể
1. **`crates/helix-media/src/wmf/wgl_dx_interop_shim.c` + `build.rs`:**
   - Shim C thuần biên dịch bằng MSVC `cl.exe` + `lib.exe` (không thêm crate `cc`), liên kết tĩnh vào `helix-media` và `opengl32.lib`.
   - Loại bỏ hoàn toàn nhu cầu dùng `std::mem::transmute` khi nạp hàm mở rộng `wglGetProcAddress` trong Rust.
2. **`crates/helix-media/src/wmf/wgl_interop.rs`:**
   - Bao bọc RAII (`WglInteropTexture`: `register_read_only`, `lock`, `unlock`, `unregister`/`Drop`) với chú thích `// SAFETY:` đầy đủ.
3. **`crates/helix-media/src/wmf/d3d11.rs`:**
   - Thêm `D3d11VideoContext::from_owned_raw_device_ptr()` tiếp nhận COM ref từ `surfman::wgl::Device::native_device()` (tránh rò rỉ refcount), bật `SetMultithreadProtected(true)`, truy vấn **`adapter_luid`** động (vì LUID thay đổi sau mỗi lần khởi động lại Windows!).
   - Thêm `recreate_if_removed()`.
4. **`crates/helix-servo-shell/src/{types.rs, main.rs, engine.rs, window.rs}`:**
   - Tổng quát hóa `ServoShell` từ `Rc<SoftwareRenderingContext>` sang `Rc<dyn RenderingContext>`.
   - Thêm `RenderingMode::{GpuNativeWindow, CpuSoftware}` và cờ CLI `--cpu-render`.
   - Trong `window.rs` (`#![forbid(unsafe_code)]`): tạo `winit::Window` → `WindowRenderingContext::new` → `OffscreenRenderingContext`. Chrome UI upload sang GL texture (`gleam::gl::Gl`) và blit lật trục Y vào dải trên FBO 0; WebView blit trực tiếp bằng `offscreen_rc.render_to_parent_callback()` (`glBlitFramebuffer`, **0 CPU readback**!).
   - Đảm bảo thứ tự shutdown an toàn: `shell.shutdown()` trước khi hủy `GpuWindowPresenter`.

---

## 3. Bằng chứng Chạy Thực tế Trên RTX 3050 Laptop
```text
RENDER_BACKEND=gpu-wgl-d3d11 adapter="NVIDIA GeForce RTX 3050 Laptop GPU" luid=0xfee3 interop=true
GUI_SCREENSHOT_META={"backend":"gpu-wgl-d3d11","width":1200,"height":750,"path":".../helix-p14-3-stageb-http.png"}
Closed Helix Servo shell: tabs=1 webviews=1 contexts=1 frames=12 init_ms=685.43 elapsed_ms=5779.10 private_B=268120064 ws_B=145698816
GUI_HTTP_EXIT=0
```
- Ảnh chụp cửa sổ GUI thực xác nhận: thanh tab/omnibox tối của Helix phía trên và nội dung HTTP (`#183060` + `#e04020` + chữ trắng sắc nét) phía dưới hiển thị **đúng hướng, đúng màu**.
- Chế độ `--headless` vẫn giữ nguyên `SoftwareRenderingContext` 100%.
- Lưu ý: cảnh báo `surfman: Could not find the NVIDIA and/or AMD GPU selection symbols` chỉ do binary chưa export `NvOptimusEnablement`; trên thực tế `surfman` vẫn chọn đúng **NVIDIA GeForce RTX 3050 Laptop GPU**.
