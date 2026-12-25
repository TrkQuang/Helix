# ADR-0047 — Chọn Kiến trúc Trình diễn GPU `surfman::wgl` + `WGL_NV_DX_interop` (Không Dùng ANGLE/WebView2)

- **Trạng thái:** ĐÃ CHẤP NHẬN (Phase 14.3)
- **Ngày:** 2026-12-25
- **Nhánh:** `feature/phase-14.3-native-gpu-presentation`

---

## 1. Bối cảnh
Ở Phase 14.2, PoC `D3D11 SHARED_NTHANDLE` + `NV12` đạt `1.15 ms` @ `1080p` (`0.0 MiB/s` CPU copy), nhưng đường Production vẫn bị chặn ở **`G6 = BLOCKED`** vì `engine.rs` sử dụng `SoftwareRenderingContext` và `softbuffer`. Để đưa khung hình GPU thực vào cửa sổ Helix GUI cần lựa chọn giữa 3 phương án:

1. **Phương án A — Chuyển sang `servo/no-wgl` (`mozangle` / Chromium ANGLE):** Kéo toàn bộ mã nguồn C++ ANGLE + `libEGL.dll` / `libGLESv2.dll` (Chromium-derived), tăng lớn dung lượng binary, thời gian biên dịch MSVC và bề mặt tấn công.
2. **Phương án B — Dùng `servo::WindowRenderingContext` sẵn có (`surfman::wgl` + `WGL_NV_DX_interop`):** `surfman 0.14.0` trên Windows đã tự tạo `ID3D11Device` và `wglDXOpenDeviceNV`. Chỉ cần thêm một cầu nối FFI nhỏ (`helix-media::wmf::wgl_interop`) dùng `OpenSharedResource1` + `wglDXRegisterObjectNV` để đăng ký texture từ Media Utility vào `ExternalImageSource::NativeTexture` của WebRender.
3. **Phương án C — Tự viết compositor D3D11/DirectComposition tách rời Servo:** Phải viết lại toàn bộ WebView layering, text/DOM integration và phá vỡ `Servo 0.9.0`.

## 2. Quyết định
Chọn **Phương án B (`surfman::wgl` + `WGL_NV_DX_interop` + `HelixMediaExternalImages`)** cho chế độ GUI mặc định, và **giữ nguyên `SoftwareRenderingContext` (`BGRA8` CPU)** cho `--headless`, `--cpu-render` và fallback tự động khi GPU/interop lỗi.

### Nguyên tắc thực thi
- Không thêm bất kỳ dependency bên thứ ba mới nào vào `Cargo.lock` (chỉ expose các crate đã có sẵn dưới `servo-engine`).
- Không dùng `std::mem::transmute` trong Rust (nạp hàm mở rộng `WGL_NV_DX_interop` qua C shim tối giản nếu cần hoặc API chuẩn đã kiểm chứng).
- Patch tối thiểu `patches/servo-paint-0.9.0/{lib.rs, painter.rs}` (~25 dòng) để gắn `HelixMediaExternalImages` vào khe `WebRenderImageHandlerType::Media`.
- Giữ nguyên `#![forbid(unsafe_code)]` trên `helix-servo-shell`.

## 3. Hệ quả & Đánh đổi
- **Ưu điểm:** `0` DLL Chromium/ANGLE/GStreamer/FFmpeg; `0` CPU readback trên đường GPU thành công; tận dụng nguyên vẹn `WindowRenderingContext::surfman_details()`, `OffscreenRenderingContext` và `HTMLMediaElement` của `Servo 0.9.0`.
- **Rủi ro & Biện pháp:** `WGL_NV_DX_interop` là extension phụ thuộc driver (hỗ trợ rộng rãi trên NVIDIA/Intel/AMD Windows). Nếu máy người dùng hoặc driver từ chối, Helix **ghi log rõ ràng** và tự fallback sang `SoftwareRenderingContext` thay vì crash.
