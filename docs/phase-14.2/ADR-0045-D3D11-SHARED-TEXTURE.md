# ADR-0045 — Chia sẻ GPU Texture Bằng `DXGI SHARED_NTHANDLE` & `IDXGIKeyedMutex`

- **Trạng thái:** ĐÃ CHẤP NHẬN CHO POC (Phase 14.2); **chưa tích hợp WebRender (`G6 = BLOCKED`)**
- **Ngày:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Tệp triển khai:** `crates/helix-media/src/wmf/{d3d11.rs, shared_texture.rs}`

---

## 1. Bối cảnh
Ở Phase 14.1, pipeline media chép 4–5 lần qua CPU (`IMFSourceReader RGB32` → `Vec<u8>` → `Named Pipe` → `AppContainer bridge` → `GenericSharedMemory`), gây tốn băng thông RAM (`237.3 MiB/s` mỗi copy ở `1080p 30fps`) và góp phần làm `5 mixed` chạm trần cứng `512 MiB`.

## 2. Quyết định Thiết kế
1. **Dùng NT Handle hiện đại thay vì legacy `D3D11_RESOURCE_MISC_SHARED`:**
   - Tạo `ID3D11Texture2D` với cờ **`D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX`**.
   - Xuất handle ẩn danh (`lpname = None`) bằng `IDXGIResource1::CreateSharedHandle(None, DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE, PCWSTR::null())` và bọc ngay vào `OwnedHandle` (RAII `CloseHandle`).
2. **Đồng bộ producer/consumer qua `IDXGIKeyedMutex` + Kiểm tra raw `HRESULT`:**
   - Producer giữ key `0`, ghi/copy GPU xong gọi `ReleaseSync(1)`. Consumer gọi `AcquireSync(1, timeout_ms)`, đọc xong gọi `ReleaseSync(0)`.
   - **Phát hiện quan trọng ở Phase 14.2:** `windows 0.62.2` coi `WAIT_TIMEOUT (0x0000_0102)` và `WAIT_ABANDONED (0x0000_0080)` là `Ok(())` vì là `HRESULT` dương! Do đó `keyed_mutex_acquire()` gọi trực tiếp qua vtable để bắt chính xác `0x102` và `0x80`.
3. **Brokered Handle Transfer:**
   - Tuyệt đối không tin handle do Renderer `AppContainer` gửi lên (`broker.rs` chặn tường minh `ExportSharedTestFrame` từ bridge).
   - Browser Broker dùng `DuplicateHandle` trực tiếp trên `process_handle` của tiến trình Media Utility do chính Broker sở hữu (`bInheritHandle = FALSE`), kiểm tra `raw_handle != 0 && != INVALID_HANDLE_VALUE`, và kiểm tra khớp **`adapter_luid`** trước khi mở `OpenSharedResource1`.
4. **Định dạng trung gian `DXGI_FORMAT_NV12` + `ID3D11VideoProcessor`:**
   - Giải mã WMF thẳng ra `MFVideoFormat_NV12` qua `IMFDXGIBuffer` (0 CPU readback).
   - Chuyển đổi `NV12 → BGRA8` 100% trên GPU qua `ID3D11VideoProcessor` với `VideoProcessorSetStreamColorSpace1` thiết lập tường minh BT.601 / BT.709 / Limited / Full.
5. **Fallback an toàn:** Giữ nguyên CPU pipeline (`WmfSourceDecoder`) cho môi trường `SoftwareRenderingContext`, adapter mismatch, hoặc device removed.

## 3. Đánh đổi & Giới hạn
- Vẫn còn 1 GPU→GPU copy (`CopySubresourceRegion` từ mảng texture nội bộ của DXVA sang `SharedGpuSurface`).
- Chưa thể nối trực tiếp vào màn hình `WebRender` khi `engine.rs` còn dùng `SoftwareRenderingContext` (xem `WEBRENDER-INTEGRATION-REPORT.md`).
