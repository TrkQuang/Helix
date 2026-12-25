# Kiểm toán phụ thuộc & binary Release Phase 15 (`RELEASE-DEPENDENCY-AUDIT`) — Helix Browser

**Nhánh:** `feature/phase-15-browser-productization`  
**Cổng chất lượng:** `G12` (kiểm toán phụ thuộc & nhị phân) — **PASS**  
**Nguồn bằng chứng gốc:** `docs/phase-15/data/dumpbin_release.txt` (`Microsoft (R) COFF/PE Dumper Version 14.44.35230.0`, profile `release` `thin-LTO`, thời gian build `8m 06s`)

---

## 1. Kích thước binary Release (`thin-LTO`)

| Binary | Phase 14.3 | Phase 15 | Chênh lệch | Vai trò |
|---|---:|---:|---:|---|
| `helix-servo.exe` | `115,312,640 B` | **`115,445,248 B`** (`110.10 MiB`) | **`+132,608 B`** (`+129.5 KiB`, **`+0.11%`**) | Trình duyệt & media utility process |
| `media_benchmark.exe` | `694,784 B` | **`695,808 B`** (`679.5 KiB`) | **`+1,024 B`** (`+1.0 KiB`, **`+0.15%`**) | Binary đo lường media/soak/D3D11 |
| `memory_benchmark.exe` | — *(chưa có)* | **`33,012,224 B`** (`31.48 MiB`) | *Mới trong Phase 15* | Binary đo lường bộ nhớ đa tiến trình `A–L` |

Toàn bộ nâng cấp Phase 15 (module `user_data.rs`, `memory_profiler.rs`, sửa lỗi EOF underrun `WASAPI`, siết timeout GPU `16 ms`, chuẩn hóa `LogonSid`/SDDL và kiểm tra `user_profile_read_blocked`) chỉ tăng dung lượng `helix-servo.exe` đúng **`+129.5 KiB` (`+0.11%`)**.

---

## 2. Kết quả `dumpbin /dependents` — Kiểm tra DLL bị cấm

| Thành phần bị cấm | Pattern quét | `helix-servo.exe` | `media_benchmark.exe` | `memory_benchmark.exe` | Kết luận |
|---|---|---:|---:|---:|---|
| Chromium / CEF | `cef`, `chrome*.dll` | `0` | `0` | `0` | **PASS** |
| Microsoft WebView2 | `webview` | `0` | `0` | `0` | **PASS** |
| GStreamer | `gst` | `0` | `0` | `0` | **PASS** |
| FFmpeg | `avcodec`, `avformat` | `0` | `0` | `0` | **PASS** |
| OpenSSL `1.1.x` | `ssl-1_1`, `crypto-1_1` | `0` | `0` | `0` | **PASS** |
| ANGLE / `mozangle` | `libEGL`, `libGLESv2` | `0` | `0` | `0` | **PASS** |
| Wry | `wry` | `0` | `0` | `0` | **PASS** |

**Tổng số DLL bị cấm (`FORBIDDEN_DLL_HITS`):** **`0`**.

---

## 3. Danh sách DLL phụ thuộc trực tiếp theo binary

### 3.1. `helix-servo.exe` (**41 DLL** hệ thống Windows & runtime MSVC)
- **Đồ họa / Media Windows gốc:** `OPENGL32.dll`, `dxgi.dll`, `d3d11.dll`, `mfplat.dll`, `mfreadwrite.dll`, `dwmapi.dll`, `gdi32.dll`, `user32.dll`, `uxtheme.dll`, `imm32.dll`.
- **Hệ thống / Bảo mật / COM:** `kernel32.dll`, `ntdll.dll`, `advapi32.dll`, `bcrypt.dll`, `bcryptprimitives.dll`, `crypt32.dll`, `combase.dll`, `ole32.dll`, `oleaut32.dll`, `propsys.dll`, `psapi.dll`, `ws2_32.dll`, `shell32.dll`, `userenv.dll`, `dbghelp.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-core-winrt-error-l1-1-0.dll`.
- **MSVC & UCRT Runtime:** `MSVCP140.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, cùng 11 DLL `api-ms-win-crt-*-l1-1-0.dll` (`string`, `math`, `heap`, `utility`, `time`, `runtime`, `stdio`, `convert`, `environment`, `filesystem`, `locale`).
- **Phân vùng PE:** `.text=0x451D000`, `.rdata=0x193F000`, `.rodata=0xC49000`, `.pdata=0x2E3000`, `.reloc=0x5F000`, `.data=0x38000`, `.rsrc=0x8000`.

### 3.2. `media_benchmark.exe` (**23 mục DLL** — lưu ý `dumpbin` liệt kê cả `kernel32.dll` và `KERNEL32.dll`)
- `kernel32.dll`, `KERNEL32.dll`, `oleaut32.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `mfplat.dll`, `mfreadwrite.dll`, `bcrypt.dll`, `propsys.dll`, `ole32.dll`, `psapi.dll`, `bcryptprimitives.dll`, `dxgi.dll`, `d3d11.dll`, `advapi32.dll`, `ntdll.dll`, `combase.dll`, `VCRUNTIME140.dll`, cùng 6 DLL `api-ms-win-crt-*-l1-1-0.dll` (`math`, `string`, `runtime`, `stdio`, `locale`, `heap`).

### 3.3. `memory_benchmark.exe` (**22 DLL**)
- `kernel32.dll`, `ntdll.dll`, `bcryptprimitives.dll`, `advapi32.dll`, `psapi.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `ws2_32.dll`, `dbghelp.dll`, `MSVCP140.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, cùng 11 DLL `api-ms-win-crt-*-l1-1-0.dll`.
- Đáng chú ý: `memory_benchmark.exe` **không** liên kết `mfplat.dll`/`d3d11.dll`/`OPENGL32.dll` (giữ đúng kiến trúc công cụ điều phối nhẹ).

---

## 4. Cảnh báo biên dịch & ghi chú phân phối (`KNOWN LIMITATIONS`)

1. **7 cảnh báo compiler từ patch upstream `patches/servo-net-0.9.0` (không phải lỗi):**
   - `2` cảnh báo deprecated từ `rustls`: `ClientConfig::builder()` (`connector.rs:381`) và `WebPkiServerVerifier::builder()` (`connector.rs:509`).
   - `4` biến không dùng (`request_id`, `devtools_bytes`, `context`, `msg`) và `1` trường `dead_code` (`devtools_sender`).
   - Mã nguồn `helix-servo-shell` và `helix-media` sạch `0` cảnh báo dưới `clippy -D warnings`.
2. **Yêu cầu runtime phân phối:** Các binary phụ thuộc `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, `MSVCP140.dll` (cần Microsoft Visual C++ Redistributable 2015–2022 x64 trên máy người dùng sạch).
3. **Chưa đóng gói installer / code-signing:** Installer MSI/NSIS và ký số EV/Authenticode nằm ngoài phạm vi Phase 15 (`NOT_TESTED`).
