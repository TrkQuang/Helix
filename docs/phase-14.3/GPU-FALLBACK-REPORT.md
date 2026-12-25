# Báo cáo Cơ chế Fallback GPU → CPU & Đa Adapter (Phase 14.3)

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.3-native-gpu-presentation`

---

## 1. Ma trận Chế độ Render & Chính sách Fallback Tường minh

| Chế độ | Điều kiện kích hoạt | Log quan sát được | Đường Render |
|---|---|---|---|
| **GPU Native Window** | Mặc định khi mở cửa sổ GUI | `RENDER_BACKEND=gpu-wgl-d3d11 adapter="..." luid=0x... interop=true` | `WindowRenderingContext` + `OffscreenRenderingContext` (`surfman::wgl`) |
| **CPU Explicit** | `--headless` hoặc `--cpu-render` | `RENDER_BACKEND=cpu-software reason=explicit` | `SoftwareRenderingContext` + `softbuffer` |
| **CPU Auto-Fallback** | `WindowRenderingContext::new` thất bại | `RENDER_BACKEND=cpu-software-fallback reason=<chi tiết>` | `SoftwareRenderingContext` + `softbuffer` |
| **Media GPU → CPU Fallback** | Lệch `adapter_luid`, mất `ID3D11Device`, `wglDXRegisterObjectNV` lỗi, hoặc `WAIT_TIMEOUT`/`WAIT_ABANDONED` | Đếm vào `cpu_fallback_frames` + log stderr rõ ràng | `WmfSourceDecoder` (`BGRA8`) |

---

## 2. Nguyên tắc Quan trọng
1. **Không bao giờ âm thầm báo CPU fallback là GPU thành công.**
2. **Adapter LUID động:** Đọc LUID thực tế từ `surfman::wgl::Device` (do Windows thay đổi LUID mỗi lần boot, ví dụ `0x10040` ở phiên trước và `0xfee3` ở phiên hiện tại).
3. **Chặn chia sẻ chéo RTX 3050 / Intel UHD:** Broker kiểm tra khớp `adapter_luid` trước khi gọi `DuplicateHandle` và `OpenSharedResource1`.
4. **Phát hiện mất thiết bị (`DXGI_ERROR_DEVICE_REMOVED`):** `GpuWindowPresenter::check_device_ok()` kiểm tra `GetDeviceRemovedReason()` và ghi `RENDER_GPU_DEVICE_REMOVED` ngay khi phát hiện.
