# Báo cáo Đa GPU Adapter & Fallback An toàn (Phase 14.2)

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Tệp triển khai:** `crates/helix-media/src/wmf/d3d11.rs`

---

## 1. Danh sách Adapter DXGI Thực tế trên Máy Kiểm thử
Nguồn: `media_d3d11_shared_texture::adapter_mismatch_and_multi_adapter_rtx3050_intel_uhd` (`CreateDXGIFactory1::<IDXGIFactory4>()` + `EnumAdapters1`):

| Index | Tên GPU Adapter | `adapter_luid` | Dedicated VRAM | `is_software` |
|---:|---|---|---:|---|
| `0` | **`NVIDIA GeForce RTX 3050 Laptop GPU`** | `0x10040` | `3,962 MB` | `false` |
| `1` | **`Intel(R) UHD Graphics`** | `0x11298` | `128 MB` | `false` |
| `2` | `Microsoft Basic Render Driver` | `0x11242` | `0 MB` | `true` |

---

## 2. Cơ chế Chọn Adapter, Kiểm tra LUID & Fallback Đã Triển khai
- **Không hardcode adapter index:** `D3d11VideoContext::try_create_for_luid(target_luid: Option<i64>)` chọn adapter theo đúng **`adapter_luid`** hoặc mặc định hệ thống.
- **Phát hiện sai lệch liên adapter (`RTX 3050` ≠ `Intel UHD`):**
  - Kết quả test thực tế: **`ADAPTER_MISMATCH_REJECTED_OK "NVIDIA GeForce RTX 3050 Laptop GPU" (0x10040) != "Intel(R) UHD Graphics" (0x11298)`**.
  - `DuplicateHandle` và `OpenSharedResource1` đều từ chối sớm khi LUID không khớp thay vì crash driver.
- **LUID không tồn tại (`0x7FFF_0000_1234`):** Trả `Err` sạch (`requested DXGI adapter LUID ... not found`).
- **Kiểm tra `DXGI_ERROR_DEVICE_REMOVED`:** `D3d11VideoContext::check_device_removed()` gọi `GetDeviceRemovedReason()` và cho phép tái tạo hoặc fallback sang software decoder.
- **Fallback CPU an toàn:** `WmfSourceDecoder::open()` tự động thử lại không gắn `IMFDXGIDeviceManager` (`MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING`) khi hardware decode lỗi.
- **Rủi ro / Hạn chế:** Chưa có đường kiểm thử tự động `DXGI_ERROR_DEVICE_REMOVED` giả lập (ví dụ `TDR` thật làm reset driver GPU người dùng — không được kích hoạt trên máy thật!). Chỉ kiểm chứng đường healthy check + nhánh tái tạo device.
