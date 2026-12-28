# BÁO CÁO TỔNG KẾT PHASE 17 — HELIX BROWSER `0.17.0-beta`
## Windows Product Packaging, OS Integration, Single-Instance IPC, Crash Recovery & Release Distribution

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Baseline đầu Phase 17:** `358dbd0` (Phase 16.5 Public Beta Hardening)
- **Kiến trúc bất biến:** Helix Purple UI, Rust-first, Servo `0.9.0` Chromium-free (0 Chromium / WebView2 / CEF / Electron / Wry / FFmpeg / GStreamer / OpenSSL 1.1.x), `#![forbid(unsafe_code)]` tại `helix-servo-shell`, `helix-adblock`, và `helix-installer`, toàn bộ FFI `unsafe` mới cô lập trong `crates/helix-sandbox/` (ADR-0040), **0 crate bên thứ ba mới**, AppContainer (`Caps=0`, Low IL, Job `512 MiB`, exact-SID ACL), WMF + D3D11 zero-copy.
- **An toàn Git:** Chỉ commit cục bộ trên `feature/phase-16-compatibility-release`. **KHÔNG** push, merge, PR hay tạo GitHub Release. `main` giữ nguyên tại **`36a9fd0`**, `bottles/` không bị chạm (`dist/` nằm trong `.gitignore`).

---

## 1. Bảng Cổng Phát hành (Release Readiness Gate)

| Hạng mục | Bằng chứng gốc | Kết quả thực tế | Trạng thái |
|---|---|---|---|
| **Icon 7 kích cỡ + `VERSIONINFO` + Manifest** | [`OS_INTEGRATION_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/OS_INTEGRATION_REPORT.md) | `helix.ico` (`39,824 B`, **7 PNG RGBA: `16/24/32/48/64/128/256 px`**); cả `helix-servo.exe` & `HelixSetup-x64.exe` đạt `RT_ICON=7 RT_GROUP_ICON=1 RT_VERSION=1 RT_MANIFEST=1` (`asInvoker`, `PerMonitorV2`, `UTF-8`) | **PASS** |
| **Single-Instance IPC (exact-SID ACL)** | [`test_helix_sandbox.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/test_helix_sandbox.txt), [`clean_install_smoke.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/clean_install_smoke.txt) | SDDL `D:P(A;;GA;;;<USER_SID>)`; dùng chung `single_instance_key`; smoke test thực tế forward `https://example.com/` trong **`126 ms`** (`IPC_SECOND_EXIT=0`, `IPC_ROOT_STILL_ALIVE=True`) | **PASS** |
| **Default Browser HKCU & Taskbar** | [`OS_INTEGRATION_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/OS_INTEGRATION_REPORT.md) | User-scope `HKCU` (không cần Admin): `StartMenuInternet\Helix`, `RegisteredApplications`, `HelixURL`, `HelixHTML`, nút *"Đặt Helix làm trình duyệt mặc định"*, `AppUserModelID = "Helix.Browser.Beta"`, Jump List | **PASS** |
| **Crash Recovery, `helix://about` & `diagnostics`** | [`CRASH_DIAG_UPDATE_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/CRASH_DIAG_UPDATE_REPORT.md) | `SessionHealthMarker` (0 ghi ở `--private`/`--guest`), banner khôi phục dirty exit, trang **Tab Crash** có nút *"Tải lại tab"*, `helix://about` & `helix://diagnostics` xuất gói báo lỗi đã ẩn cookie/mật khẩu/token/URL nhạy cảm | **PASS** |
| **Update Checker (Opt-in / Read-only)** | [`test_phase17_crash_diag_update.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/test_phase17_crash_diag_update.txt) | Opt-in (`check_updates_opt_in: false`), chỉ đọc HTTPS (`rustls`), kiểm SemVer zero-regex + 64-hex SHA-256 + `<= 64 KiB`, không tự tải/chạy mã | **PASS** |
| **Portable ZIP, Installer & SBOM** | [`PACKAGING_AND_RELEASE_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/PACKAGING_AND_RELEASE_REPORT.md) | `helix-browser-0.17.0-beta-win64-portable.zip` (`45,776,319 B`), `HelixSetup-x64.exe` (`123,795,901 B`, `HELIXSFX` SHA-256 verified), `SBOM-phase17.json` (`926` components), `THIRD-PARTY-LICENSES.md`, `RELEASE_NOTES_VI.md`, `SHA256SUMS.txt` | **PASS** |
| **`dumpbin /dependents` Audit** | [`dumpbin_release_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/dumpbin_release_audit.txt) | **`FORBIDDEN_DLL_HITS = 0`** trên toàn bộ `.exe`/`.dll` trong `dist/` | **PASS** |
| **Clean-Install Smoke Test** | [`clean_install_smoke.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/clean_install_smoke.txt) | **`OVERALL_STATUS=PASS` (`FAILURES=none`)**: cài sạch (`5` files), shortcut `.lnk`, Uninstall + Default Browser HKCU keys, mở GUI (`CONHOST=0`), IPC forward (`183 ms`, **`IPC_EXTRA_ROOT_COUNT=0`**, `IPC_ROOT_TREE_COUNT=3`), đóng sạch (`LEFTOVER_PROCESSES=0`), gỡ sạch (`LEFTOVER_FILES=0`, `LEFTOVER_SHORTCUTS=0`, `LEFTOVER_REG_ROOT=0`) | **PASS** |
| **Test Suites & Clippy** | `docs/phase-17/data/*.txt` | **`167/167` test Phase 17 PASS** (`helix-sandbox` 25, `helix-installer` 3, `helix-servo-shell` 139 incl. `phase16_security_regression` 8/8 & `phase17_crash_diag_update` 10/10); `CLIPPY_EXIT=0` trên cả 3 crate | **PASS** |

---

## 2. Gói Phát hành (`dist/` — không commit vào Git)

| Artifact | Kích thước | SHA-256 |
|---|---:|---|
| `dist/helix-browser-0.17.0-beta-win64-portable.zip` | `45,776,319 B` | `cc5e0a48fcb4453566d61b475ce2d3bbb58e7476637539ced50356235fec91a3` |
| `dist/HelixSetup-x64.exe` | `123,795,901 B` | `cba9e7478ce7c8e0989f9286198ae7833ef03855a6d4432528659fb3216597c3` |
| `dist/SBOM-phase17.json` (CycloneDX 1.5, 926 components) | `628,364 B` | `8e1f7b2061d2335d4c29fc1e97c30567c9d8126a514bc2b83b7c3b3846168a38` |
| `dist/SHA256SUMS.txt` | — | Kiểm toàn bộ artifact phát hành |

*(Lưu ý trung thực: Cả `helix-servo.exe` và `HelixSetup-x64.exe` đều `Authenticode = NotSigned` do chưa mua chứng chỉ code-signing EV/OV — Windows SmartScreen có thể hiển thị cảnh báo lần đầu.)*

---

## 3. Kiểm toán Độc lập (`Independent Phase 17 Release Readiness Auditor`)

- **Phán quyết Release Readiness Gate:** **`GO WITH NOTES`** (**`0 HIGH`**, `2 MEDIUM` — **cả 2 đã vá sạch ngay sau kiểm toán**, `7 LOW`, `5 INFO`).
- **`MEDIUM #1` (ĐÃ SỬA):** Chạy lại `tools/phase17_clean_install_smoke.ps1` → lưu log gốc [`clean_install_smoke.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/clean_install_smoke.txt) đạt **`OVERALL_STATUS=PASS`**, `FAILURES=none`, **`IPC_EXTRA_ROOT_COUNT=0`**, `LEFTOVER_PROCESSES=0`, `LEFTOVER_REG_ROOT=0`.
- **`MEDIUM #2` + `LOW #4` (ĐÃ SỬA ở `src/diagnostics_page.rs`):** Nâng cấp `sanitize_inline_urls` tách URL theo delimiter (ngoặc, nháy, tab, phẩy, chấm phẩy) thay vì chỉ `' '`, và bổ sung khóa JSON có nháy (`"token":`, `"password":`, `"cookie":`, `"secret":`, `"authorization":`, `"api_key":`) vào `SENSITIVE_MARKERS`. *(Lưu ý: `dist/` được đóng gói ngay trước bản vá nhỏ `diagnostics_page.rs` này; test `phase17_crash_diag_update` đã kiểm chứng lại sau sửa.)*
- **`LOW #7` (ĐÃ SỬA):** Ghi chính xác kích thước `dist/SBOM-phase17.json` = `628,364 B`.

---

## 4. Danh sách Tài liệu Phase 17
- Root: [`RELEASE_NOTES_VI.md`](file:///C:/GiaThuanFile/Helix/helix/RELEASE_NOTES_VI.md) · [`THIRD-PARTY-LICENSES.md`](file:///C:/GiaThuanFile/Helix/helix/THIRD-PARTY-LICENSES.md)
- Báo cáo (`docs/phase-17/`):
  1. [`FINAL_REPORT_VI.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/FINAL_REPORT_VI.md)
  2. [`OS_INTEGRATION_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/OS_INTEGRATION_REPORT.md)
  3. [`CRASH_DIAG_UPDATE_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/CRASH_DIAG_UPDATE_REPORT.md)
  4. [`PACKAGING_AND_RELEASE_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/PACKAGING_AND_RELEASE_REPORT.md)
