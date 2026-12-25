# Kiểm toán phụ thuộc & binary Release (`Release Dependency Audit`) — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Cổng chất lượng:** `GATE I / G10` — **PASS**  
**Ngày kiểm chứng:** 2026-12-25  
**Toolchain:** Rust MSVC `1.99.1-x86_64-pc-windows-msvc` · MSVC `14.44.35230.0` · Windows SDK `10.0.22621` · `thin-LTO`  

## 1. Kích thước binary Release (`thin-LTO`)

| Binary | Phase 14.2 | Phase 14.3 | Biến thiên |
|---|---:|---:|---|
| `helix-servo.exe` | `115,098,112 B` | **`115,312,640 B`** | **`+214,528 B` (`+209.5 KiB`, `+0.19%`)** |
| `media_benchmark.exe` | — | **`694,784 B`** (`~678.5 KiB`) | Binary đo lường độc lập |

Toàn bộ phần mở rộng lớn của Phase 14.3 (`WindowRenderingContext`, `GpuWindowPresenter`, C shim `WGL_NV_DX_interop`, `HelixMediaExternalImages`, bản vá vô hiệu hóa tile `external_media_images` trong `painter.rs`, `GpuFrameRegistry`, `LogonSid`, loại bỏ `TokenUser`, `WASAPI` pre-buffer `40 ms`, `idle_ttl` watchdog) chỉ làm tăng dung lượng `helix-servo.exe` thêm **`+209.5 KiB` (`+0.19%`)**.

## 2. Kết quả `dumpbin /dependents` (`docs/phase-14.3/data/dumpbin_release.txt`)

### 2.1. Các phụ thuộc bị cấm (kiểm tra tự động & thủ công)

| Thành phần bị cấm | `helix-servo.exe` | `media_benchmark.exe` | Kết luận |
|---|---:|---:|---|
| Chromium / `libcef.dll` / `chrome*.dll` | `0` | `0` | **PASS** |
| Microsoft `WebView2Loader.dll` | `0` | `0` | **PASS** |
| GStreamer (`gstreamer*.dll` / `gst*.dll`) | `0` | `0` | **PASS** |
| FFmpeg (`avcodec*.dll` / `avformat*.dll`) | `0` | `0` | **PASS** |
| OpenSSL `1.1.x` (`libssl-1_1*.dll` / `libcrypto-1_1*.dll`) | `0` | `0` | **PASS** |
| ANGLE / `mozangle` (`libEGL.dll` / `libGLESv2.dll`) | `0` | `0` | **PASS** |

### 2.2. Danh sách DLL trực tiếp của `helix-servo.exe` (41 DLL hệ thống & runtime)
- **Đồ họa & Media Windows gốc:** `OPENGL32.dll`, `dxgi.dll`, `d3d11.dll`, `mfplat.dll`, `mfreadwrite.dll`, `dwmapi.dll`, `gdi32.dll`, `user32.dll`, `uxtheme.dll`, `imm32.dll`.
- **Hệ thống & Bảo mật Windows gốc:** `kernel32.dll`, `ntdll.dll`, `advapi32.dll`, `bcrypt.dll`, `bcryptprimitives.dll`, `crypt32.dll`, `combase.dll`, `ole32.dll`, `oleaut32.dll`, `propsys.dll`, `psapi.dll`, `ws2_32.dll`, `shell32.dll`, `userenv.dll`, `dbghelp.dll`.
- **MSVC & UCRT Runtime:** `MSVCP140.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-core-winrt-error-l1-1-0.dll`, cùng 11 `api-ms-win-crt-*.dll`.

### 2.3. Danh sách DLL trực tiếp của `media_benchmark.exe` (23 DLL hệ thống & runtime)
`kernel32.dll`, `bcryptprimitives.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `bcrypt.dll`, `psapi.dll`, `mfplat.dll`, `oleaut32.dll`, `ole32.dll`, `advapi32.dll`, `dxgi.dll`, `d3d11.dll`, `mfreadwrite.dll`, `propsys.dll`, `ntdll.dll`, `combase.dll`, `KERNEL32.dll`, `VCRUNTIME140.dll`, cùng 6 `api-ms-win-crt-*.dll`.

## 3. Đánh giá phụ thuộc crate (`Cargo.lock`) & C shim

- **Số crate bên ngoài mới thêm vào `Cargo.lock`:** **`0`** (diff so với `7c47d24` chỉ thêm đúng **6 dòng cạnh phụ thuộc trực tiếp** từ `helix-servo-shell` tới các crate đã có sẵn trong `Cargo.lock` của Phase 14.2: `gleam`, `raw-window-handle`, `servo-media-thread`, `servo-paint`, `servo-paint-api`, `surfman`).
- **Tất cả 19 crate gốc dưới `crates/`** (ngoài `helix-media` và `helix-servo-shell`): **`0` dòng thay đổi** so với `7c47d24`.
- **C shim `WGL_NV_DX_interop`:** `crates/helix-media/src/wmf/wgl_dx_interop_shim.c` (~90 dòng C chuẩn Win32, biên dịch trực tiếp bằng `cl.exe`/`lib.exe` qua `build.rs`, chỉ liên kết `opengl32.lib`), loại bỏ hoàn toàn `std::mem::transmute` trong mã Rust.
- **Bản vá cục bộ `servo-paint-0.9.0`:** chỉ bổ sung `set_custom_media_external_image_handler_factory` và `HelixTopDownMediaWrapper` (đảo `uv0.y` ↔ `uv1.y` cho `WebRenderImageHandlerType::Media`), giữ nguyên `#![deny(unsafe_code)]`, `#![deny(clippy::unwrap_used)]`, `#![deny(clippy::panic)]`.
