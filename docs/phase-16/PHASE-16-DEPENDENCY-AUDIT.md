# Kiểm toán Phụ thuộc & DLL Phase 16 (`PHASE-16-DEPENDENCY-AUDIT`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`)
- **Ngày tổng hợp:** `2026-12-26`
- **Nguồn dữ liệu gốc:**
  - [dumpbin_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/dumpbin_release.txt) (COFF/PE Dumper `14.44.35230.0`)
  - [packaging_verify.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/packaging_verify.txt)
  - [PHASE-16-ARCHITECTURE.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-ARCHITECTURE.md)
  - [crates/helix-servo-shell/Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/Cargo.toml)

---

## 1. Kết quả kiểm tra phụ thuộc DLL Release (`FORBIDDEN_DLL_HITS=0`)

Mẫu biểu thức kiểm tra DLL cấm: `(?i)(cef|webview|gst|avcodec|avformat|ssl-1_1|crypto-1_1|libEGL|libGLESv2|wry)`.

| Tệp thực thi Release | Kích thước (bytes) | So với Phase 15 (`helix-servo.exe`) | Số lượng DLL import | DLL cấm | Companion DLL rời |
|---|---:|---:|---:|---:|---:|
| **`helix-servo.exe`** | **`115,422,208`** (`110.08 MiB`) | **`-23,040 B`** (`-22.50 KiB`) | `41` | **`0`** | `0` |
| `media_benchmark.exe` | `700,416` (`684.00 KiB`) | `+4,608 B` | `23`\* | **`0`** | `0` |
| `memory_benchmark.exe` | `33,022,976` (`31.49 MiB`) | `+10,752 B` | `22` | **`0`** | `0` |

*\*Ghi chú:* Trong bảng import của `media_benchmark.exe`, `kernel32.dll` và `KERNEL32.dll` đều xuất hiện riêng rẽ do liên kết tĩnh các đối tượng khác nhau (`23` dòng DLL).

### Phân loại 41 DLL hệ thống của `helix-servo.exe`

| Nhóm | Các DLL thực tế trong `dumpbin /dependents` |
|---|---|
| **Hệ điều hành lõi & Security** | `kernel32.dll`, `ntdll.dll`, `advapi32.dll`, `psapi.dll`, `userenv.dll`, `bcrypt.dll`, `bcryptprimitives.dll`, `crypt32.dll`, `ws2_32.dll`, `shell32.dll`, `dbghelp.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-core-winrt-error-l1-1-0.dll` |
| **COM / WinRT / Giao diện** | `ole32.dll`, `oleaut32.dll`, `combase.dll`, `propsys.dll`, `gdi32.dll`, `user32.dll`, `uxtheme.dll`, `imm32.dll`, `dwmapi.dll` |
| **Đồ họa & Media (Windows gốc)** | `OPENGL32.dll`, `dxgi.dll`, `d3d11.dll`, `mfplat.dll`, `mfreadwrite.dll` |
| **MSVC / Universal CRT Runtime** | `MSVCP140.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, `api-ms-win-crt-{string,math,heap,utility,time,runtime,stdio,convert,environment,filesystem,locale}-l1-1-0.dll` (11 DLL) |

**Kết luận DLL:** **Không** phụ thuộc `CEF`, `WebView2`, `Chromium`, `GStreamer`, `FFmpeg` (`avcodec`/`avformat`), `OpenSSL 1.1`, `ANGLE` (`libEGL`/`libGLESv2`), hay `wry`.

*Phân bố section PE (`helix-servo.exe`):* `.text = 0x4517000`, `.rdata = 0x1940000`, `.rodata = 0xC49000`, `.pdata = 0x2E3000`, `.reloc = 0x5E000`, `.data = 0x38000`, `.rsrc = 0x8000`.

---

## 2. Phụ thuộc Cargo & Quyết định `ADR-0049`

- **Không thêm phụ thuộc mới nào trong Phase 16.** Toàn bộ sửa lỗi (`Opts::config_dir`, `duration_ms`, CLI flags, `user_data.rs`, `security.rs`, `pipe.rs`, `broker.rs`, `tabs.rs`) chỉ dùng thư viện chuẩn và các crate đã có sẵn.
- **Động cơ Web:** `servo = "=0.9.0"` (`default-features = false`, features: `["aws-lc-rs", "bundled", "js_jit", "harfrust", "multiprocess"]`).
- **Quyết định `ADR-0049`:** **`KEEP servo = "=0.9.0"`** vì tại ngày `2026-12-26`, `crates.io` và GitHub Releases đều dừng ở `0.9.0` (chưa có `0.9.1`/`0.10.0`). Nhánh `main` chưa phát hành có breaking API (`Opts::config_dir`), kéo `stylo` qua git rev, nhảy `windows-sys 0.61 -> 0.101`, không giải quyết `MSE`/`EME`/`@container`/`gaol` (chi tiết tại [PHASE-16-ARCHITECTURE.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-ARCHITECTURE.md)).
- **Feature chưa bật (có chủ đích):**
  - `servo/subtlecrypto` (~40 crate mật mã thuần Rust) — chưa bật để tránh tăng dung lượng/bề mặt phụ thuộc khi chưa đo trên `8 GB RAM`.
  - `servo/webgl` — chưa bật trong Phase 16.
- **4 local patches (`[patch.crates-io]`):**
  1. `patches/ipc-channel-0.23.2` *(còn open risk MEDIUM trong `#30` — xem [PHASE-16-SECURITY-AUDIT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SECURITY-AUDIT.md))*
  2. `patches/servo-constellation-0.9.0`
  3. `patches/servo-net-0.9.0` *(tạo 7 cảnh báo biên dịch)*
  4. `patches/servo-paint-0.9.0` *(cần đồng bộ lại file `.diff` với mã nguồn thực tế có hook `HelixTopDownMediaWrapper`)*

---

## 3. Lưu ý triển khai & Tương thích máy sạch

- `helix-servo.exe` liên kết động với `MSVCP140.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`. Khi phân phối cho máy Windows 11 sạch chưa cài Visual Studio Build Tools, cần kiểm chứng sự hiện diện của **Microsoft Visual C++ 2015–2022 Redistributable (x64)** (`NOT_TESTED` trên máy sạch trong Phase 16).
- **19 crate gốc của workspace** (`main @ 36a9fd0`) không bị chỉnh sửa trong Phase 16.

---

## 4. Bổ sung Late-Stage: `helix-adblock` & `adblock-rust =0.14.0` (`f300243..edaf1ba`)

> Chi tiết đầy đủ tại [PHASE-16-SHIELDS-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SHIELDS-REPORT.md) và [crates/helix-adblock/THIRD-PARTY-LICENSES.md](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-adblock/THIRD-PARTY-LICENSES.md).

### 4.1. Delta kích thước Release & `dumpbin /dependents` sau Shields

Nguồn: [shields_dumpbin_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_dumpbin_release.txt) vs [dumpbin_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/dumpbin_release.txt).

| Tệp thực thi Release | Trước Shields | Sau Shields | Chênh lệch | `FORBIDDEN_DLL_HITS` |
|---|---:|---:|---:|---:|
| **`helix-servo.exe`** | `115,422,208 B` (`110.08 MiB`) | **`118,417,408 B`** (`112.93 MiB`) | **`+2,995,200 B`** (`+2.86 MiB`) | **`0`** |
| `media_benchmark.exe` | `700,416 B` | `700,416 B` | `0 B` | **`0`** |
| `memory_benchmark.exe` | `33,022,976 B` | `33,022,464 B` | `-512 B` | **`0`** |

*Phân bố section PE `helix-servo.exe` sau Shields:* `.text = 0x4753000` (`+0x23C000`), `.rdata = 0x19C4000` (`+0x84000`), `.pdata = 0x2FE000` (`+0x1B000`), `.rodata = 0xC49000`, `.reloc = 0x5E000`, `.data = 0x38000`, `.rsrc = 0x8000`. Danh sách 41 DLL import giữ nguyên hoàn toàn, `COMPANION_DLL_COUNT=0`.

### 4.2. Gói khóa mới trong `crates/helix-servo-shell/Cargo.lock` (**`+7` packages**)

| # | Package | Version | Ghi chú |
|---:|---|---|---|
| 1 | `adblock` | `0.14.0` | **Brave `adblock-rust` (`MPL-2.0`)**, `default-features = false`, `features = ["embedded-domain-resolver", "full-regex-handling"]` |
| 2 | `addr` | `0.15.6` | Phân giải eTLD+1 (`psl` — `MIT / Apache-2.0`) |
| 3 | `flatbuffers` | `25.12.19` | Tuần tự hóa dữ liệu của `adblock-rust` (`Apache-2.0`) |
| 4 | `helix-adblock` | `0.1.0` | Wrapper nội bộ độc lập (`MIT OR Apache-2.0`, `#![forbid(unsafe_code)]`) |
| 5 | `psl` | `2.1.284` | Public Suffix List |
| 6 | `psl-types` | `2.0.11` | Kiểu nền tảng cho `psl` |
| 7 | `seahash` | `4.1.0` | Băm nhanh (`MIT`) |

*Không thêm TLS/HTTP client crate mới* (để tránh xung đột `aws-lc-rs` vs `ring`; cập nhật trực tuyến dùng hook `ListFetcher` cắm ngoài). Đã tắt `css-validation` và `content-blocking` để không xung đột `cssparser`/`selectors` của Servo.

### 4.3. Tuân thủ giấy phép (`MPL-2.0` & Filter Lists)

- **`helix-adblock`:** `MIT OR Apache-2.0`.
- **`adblock 0.14.0`:** **`MPL-2.0`** (file-level copyleft, sử dụng nguyên bản qua crates.io; cho phép liên kết vào "Larger Work" với mã `MIT OR Apache-2.0`). Nếu sửa đổi hoặc tái phân phối mã nguồn các file MPL-2.0, phải giữ nguyên MPL-2.0 và chỉ dẫn nơi lấy mã nguồn gốc.
- **Filter lists:** `EasyList Core` / `EasyPrivacy Core` tham chiếu chuẩn **CC BY-SA 3.0 / GPLv3+** (gói đóng sẵn là tập rule khởi động nhỏ gọn; khi tải full upstream phải tuân thủ attribution & share-alike); `Hosts Core` tham chiếu `StevenBlack/hosts` (**MIT License**).
