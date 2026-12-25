# Báo cáo Pipeline `NV12` & Chuyển đổi Màu GPU (Phase 14.2)

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Tệp triển khai:** `crates/helix-media/src/wmf/shared_texture.rs` (`WmfNv12GpuDecoder`, `D3d11Nv12Converter`)

---

## 1. So sánh Định dạng Trung gian `NV12` vs `BGRA8`

| Thuộc tính | `BGRA8` (Phase 14.0–14.1) | `NV12` (PoC Phase 14.2) | Tiết kiệm |
|---|---:|---:|---:|
| Số bit / pixel | `32 bit` | **`12 bit`** (YUV 4:2:0: plane Y `8 bit` + plane UV xen kẽ `4 bit`) | **-62.5%** |
| Kích thước khung `480p` (`854×480`) | `1.56 MiB` | **`0.59 MiB`** | **-0.98 MiB** |
| Kích thước khung `720p` (`1280×720`) | `3.52 MiB` | **`1.32 MiB`** | **-2.20 MiB** |
| Kích thước khung `1080p` (`1920×1080`) | `7.91 MiB` | **`2.97 MiB`** | **-4.94 MiB** |
| Băng thông `1080p @ 30fps` mỗi copy | `237.3 MiB/s` | **`89.0 MiB/s`** | **-148.3 MiB/s** |

---

## 2. Xử lý Không gian Màu Thực tế (`BT.601` / `BT.709` / `Limited` / `Full`)
`WmfNv12GpuDecoder::open()` đọc trực tiếp từ `IMFMediaType` thực tế:
- `MF_MT_YUV_MATRIX` → ánh xạ sang `VideoColorSpace::{Bt601, Bt709, Bt2020}`.
- `MF_MT_VIDEO_NOMINAL_RANGE` → ánh xạ sang `VideoNominalRange::{Limited, Full}`.
- `MF_MT_DEFAULT_STRIDE` → `y_stride` (`854`, `1280`, `1920`).

Khi chuyển màu GPU bằng `ID3D11VideoProcessor`, `D3d11Nv12Converter` gọi **`VideoProcessorSetStreamColorSpace1`** và **`VideoProcessorSetOutputColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709)`**.

### Bằng chứng pixel thực trên RTX 3050 (`Y=128, U=64, V=200` — vùng đỏ-cam nhạy ma trận):
- `bt601_limited`: **`RGB = (245, 97, 1)`**
- `bt709_limited`: **`RGB = (255, 106, 0)`**
- `bt709_full`: **`RGB = (241, 106, 9)`**

Sự khác biệt rõ ràng giữa 3 đầu ra chứng minh driver thực sự áp dụng ma trận không gian màu và dải nominal range chứ không mặc định sai màu.

### Bằng chứng giải mã H.264 thực ra VRAM NV12 (`0` CPU readback):
- `480p` (`854×480`): `via_dxgi_vram=5/5`, `cs=Bt709`, `range=Limited`, `y_stride=854`.
- `720p` (`1280×720`): `via_dxgi_vram=5/5`, `cs=Bt709`, `range=Limited`, `y_stride=1280`.
- `1080p` (`1920×1080`): `via_dxgi_vram=5/5`, `cs=Bt709`, `range=Limited`, `y_stride=1920`.
- Neutral BT.709 cross-process (`Y=180, U=128, V=128`): **`RGB = (191, 191, 191)`** khớp chính xác công thức lý thuyết.

---

## 3. Hạn chế Chưa Hỗ trợ
- Chưa xử lý HDR10/P010 (`10-bit`), rotation metadata (`MF_MT_VIDEO_ROTATION`) và anamorphic PAR (`MF_MT_PIXEL_ASPECT_RATIO != 1:1`).
- Số liệu benchmark tốc độ so sánh 5 đường (A/B/C/D/E) trên Release `thin-LTO` được ghi tại `MEDIA-PERFORMANCE-BENCHMARK.md` (Stage K).
