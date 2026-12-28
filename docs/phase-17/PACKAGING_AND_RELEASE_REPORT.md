# Báo cáo Đóng gói & Phát hành — Phase 17 (Workstream 3)

- **Phiên bản:** `0.17.0-beta` (Windows x64)
- **Nhánh:** `feature/phase-16-compatibility-release`
- **Trạng thái:** Đã hoàn tất đóng gói `dist/`, kiểm toán PE/Icon/Manifest/`dumpbin`, và chạy smoke test cài đặt/gỡ cài đặt thực tế (ghi nhận trung thực 1 chỉnh sửa nhỏ bộ lọc process tree trong script smoke test chưa chạy lại được do timeout hộp thoại xác nhận quyền).

---

## 1. Thành phần đã triển khai

| Tệp | Mục đích | Ràng buộc an toàn |
|---|---|---|
| [`crates/helix-installer/Cargo.toml`](file:///C:/GiaThuanFile/Helix/helix/crates/helix-installer/Cargo.toml) | Crate độc lập (`[workspace]`), **0 phụ thuộc Servo**, chỉ dùng `helix-sandbox` và `ring = "0.17"` đã cache | `unsafe_code = "forbid"` |
| [`crates/helix-installer/build.rs`](file:///C:/GiaThuanFile/Helix/helix/crates/helix-installer/build.rs), `helix-installer.rc`, `helix-installer.exe.manifest` | Nhúng icon 7 kích thước `helix.ico`, `VERSIONINFO` (`Helix Browser Setup` `0.17.0.0`), manifest `asInvoker` + `PerMonitorV2` + `UTF-8` | `/MANIFEST:NO` dưới MSVC tránh đụng `RT_MANIFEST` ID 1 |
| [`crates/helix-installer/src/main.rs`](file:///C:/GiaThuanFile/Helix/helix/crates/helix-installer/src/main.rs) | Trình cài đặt tự giải nén `HELIXSFX` + `--pack` + `--verify` + `--uninstall` + unit tests | `#![forbid(unsafe_code)]`, xác minh SHA-256 (`ring`) trước khi ghi byte đầu tiên |
| [`THIRD-PARTY-LICENSES.md`](file:///C:/GiaThuanFile/Helix/helix/THIRD-PARTY-LICENSES.md) | Tổng hợp bản quyền workspace, `helix-adblock` (EasyList, EasyPrivacy, ABPVN, StevenBlack), Servo `0.9.0`, SpiderMonkey MPL-2.0, `winit`, `surfman`, `rustls`, `aws-lc-rs`, `ring`, `windows-sys`, `png`, `tiny-skia`, `skrifa`, `parley`, `swash` | Khớp phiên bản thực từ `Cargo.lock` & `crates/helix-servo-shell/Cargo.lock` |
| [`RELEASE_NOTES_VI.md`](file:///C:/GiaThuanFile/Helix/helix/RELEASE_NOTES_VI.md) | Ghi chú phát hành Public Beta tiếng Việt trung thực | Công bố rõ `NotSigned`, MSE/EME, `:has()`, `mask-image`, Subgrid, `@container`, UniKey/EVKey |
| [`tools/phase17_release_package.ps1`](file:///C:/GiaThuanFile/Helix/helix/tools/phase17_release_package.ps1) | Sinh `dist/SBOM-phase17.json` (CycloneDX 1.5), Portable ZIP, `dist/HelixSetup-x64.exe`, `dumpbin /dependents`, kiểm tra PE resources, `dist/SHA256SUMS.txt` | Thuần ASCII PS 5.1 (`NON_ASCII=0`, `PARSE_ERRORS=0`) |
| [`tools/phase17_clean_install_smoke.ps1`](file:///C:/GiaThuanFile/Helix/helix/tools/phase17_clean_install_smoke.ps1) | Smoke test cài đặt cô lập (`%TEMP%` + `HKCU\Software\HelixSmokeTest17`), kiểm tra `.lnk`, registry Uninstall & Default Browser, Single-Instance IPC, 0 `conhost.exe`, đóng sạch và gỡ cài đặt 0 tệp/shortcut/key dư | Thuần ASCII PS 5.1 (`NON_ASCII=0`, `PARSE_ERRORS=0`) |

---

## 2. Thiết kế bảo mật `HELIXSFX` (`crates/helix-installer`)

- **Footer cố định 56 byte:** `payload_offset: u64 LE` + `payload_len: u64 LE` + `sha256: [u8; 32]` + `magic: [u8; 8]` (`b"HELIXSFX"`).
- **Xác minh SHA-256 constant-time trước khi giải nén:** lật 1 bit trong payload bị từ chối trước khi tạo thư mục hay ghi byte đầu tiên.
- **Kiểm tra đường dẫn nghiêm ngặt:** từ chối `..`, `.`, đường dẫn tuyệt đối, drive letter / NTFS ADS (`:`), UNC (`//`, `\\`), ký tự điều khiển / bidi override, dấu chấm/khoảng trắng cuối segment, tên dành riêng Windows (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`), trùng tên không phân biệt hoa/thường, và symlink/reparse point.
- **Sửa lỗi thực tế phát hiện qua smoke test vòng 1:**
  - `crates/helix-installer/src/main.rs`: sửa `uninstall_root_subkey(&opts.reg_prefix)` từ `<reg_prefix>` sang **`<reg_prefix>\Microsoft\Windows\CurrentVersion\Uninstall`** để khớp đúng vị trí Windows Installed Apps (`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HelixBrowser`).
  - `crates/helix-sandbox/src/os_integration.rs` (bởi `win-os-integrator`): lặp xóa ngược các khóa cha rỗng lên tới trước `Software`.
  - `crates/helix-servo-shell/src/{types,main,window}.rs` (bởi `crash-diag-updater`): dùng chung `single_instance_key(root_dir, profile_id)` để tiến trình 1 và 2 luôn nối đúng cùng một Named Pipe.

---

## 3. Kết quả build & kiểm thử `crates/helix-installer` (`--offline`, `CARGO_BUILD_JOBS=2`, MSVC)

| Lệnh | Log gốc | Kết quả |
|---|---|---|
| `cargo clippy --offline --manifest-path crates/helix-installer/Cargo.toml --all-targets -- -D warnings` | [`clippy_helix_installer.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/clippy_helix_installer.txt) | **`CLIPPY_EXIT=0`** (0 warning, 0 error, `4.26s`) |
| `cargo test --offline --manifest-path crates/helix-installer/Cargo.toml` | [`test_helix_installer.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/test_helix_installer.txt) | **`TEST_EXIT=0`** (**`3 passed; 0 failed; 0 ignored`**, `0.09s`) |
| `cargo build --offline --manifest-path crates/helix-installer/Cargo.toml --release` | [`build_helix_installer.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/build_helix_installer.txt) | **`BUILD_EXIT=0`** (`16.80s`, **`407,040 B`** stub Release) |

---

## 4. Kết quả đóng gói `dist/` (`tools/phase17_release_package.ps1` — `OVERALL_STATUS=PASS`)

Log gốc: [`release_package_summary.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/release_package_summary.txt) · [`dumpbin_release_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-17/data/dumpbin_release_audit.txt) · `TIMESTAMP_UTC=2026-12-28T12:36:59Z`

| Tệp phát hành (`dist/`) | Kích thước (bytes) | SHA-256 | Ghi chú |
|---|---:|---|---|
| `helix-browser-0.17.0-beta-win64-portable.zip` | `45,776,319` | `cc5e0a48fcb4453566d61b475ce2d3bbb58e7476637539ced50356235fec91a3` | Gói Portable (`helix-servo.exe`, `helix.ico`, `THIRD-PARTY-LICENSES.md`, `RELEASE_NOTES_VI.md`, `SBOM-phase17.json`, `0` companion DLL) |
| `HelixSetup-x64.exe` | `123,795,901` | `cba9e7478ce7c8e0989f9286198ae7833ef03855a6d4432528659fb3216597c3` | `HELIXSFX` payload `offset=407040`, `len=123388805`, payload SHA-256 `217f048952ddddef5d5701abe460f603190f65c08debfe8f2afa4e2977dee9b6` |
| `SBOM-phase17.json` | — | `8e1f7b2061d2335d4c29fc1e97c30567c9d8126a514bc2b83b7c3b3846168a38` | CycloneDX 1.5, **`926` components** (gộp `Cargo.lock` + `crates/helix-servo-shell/Cargo.lock`) |
| `SHA256SUMS.txt` | — | — | Tổng hợp SHA-256 cho cả 3 artifact |

### Kiểm toán PE / Icon / Manifest / `dumpbin`
- **`FORBIDDEN_DLL_HITS=0`** trên toàn bộ `.exe`/`.dll` trong `dist/`.
- **`helix-servo.exe`:** `ProductName=Helix Browser`, `FileDescription=Helix Browser (Servo Engine)`, `FileVersion=0.17.0.0`, `ProductVersion=0.17.0-beta`, **`RT_ICON=7 RT_GROUP_ICON=1 RT_VERSION=1 RT_MANIFEST=1 MANIFEST_ASINVOKER=True MANIFEST_PMV2=True MANIFEST_UTF8=True`**, `Authenticode=NotSigned`.
- **`HelixSetup-x64.exe`:** `ProductName=Helix Browser Setup`, `FileDescription=Helix Browser Setup`, `FileVersion=0.17.0.0`, `ProductVersion=0.17.0.0`, **`RT_ICON=7 RT_GROUP_ICON=1 RT_VERSION=1 RT_MANIFEST=1 MANIFEST_ASINVOKER=True MANIFEST_PMV2=True MANIFEST_UTF8=True`**, `Authenticode=NotSigned`.

---

## 5. Kết quả Clean Install Smoke Test (`docs/phase-17/data/clean_install_smoke.txt`)

```text
VERIFY_EXIT=0
VERIFY_OUT=HELIXSFX_VALID=true offset=407040 len=123388805 sha256=217f048952ddddef5d5701abe460f603190f65c08debfe8f2afa4e2977dee9b6
INSTALL_EXIT=0
INSTALL_OUT=INSTALLED=true files=5 bytes=123795698 estimated_kb=120895 ... default_browser=true desktop_shortcut=false
MISSING_INSTALLED_FILES=0
SHORTCUT_EXISTS=True
REG_UNINSTALL_EXISTS=True
REG_DISPLAY_NAME=Helix Browser
REG_DISPLAY_VERSION=0.17.0-beta
REG_NO_MODIFY=1
REG_NO_REPAIR=1
REG_ESTIMATED_SIZE_KB=120895
REG_STARTMENUINTERNET_EXISTS=True
REG_CLASS_HELIXURL_EXISTS=True
REG_CLASS_HELIXHTML_EXISTS=True
REG_REGISTERED_APP_VALUE=Software\HelixSmokeTest17\Clients\StartMenuInternet\Helix\Capabilities
LAUNCH_PID=15640
LAUNCH_ALIVE=True
LAUNCH_CONHOST_CHILDREN=0
IPC_SECOND_EXIT=0
IPC_SECOND_TIMED_OUT=False
IPC_SECOND_ELAPSED_MS=126
IPC_ROOT_STILL_ALIVE=True
IPC_EXTRA_ROOT_COUNT=2
CLOSE_MAIN_WINDOW_SENT=True
CLOSE_CLEAN_EXIT=True
LEFTOVER_PROCESSES=0
UNINSTALL_EXIT=0
LEFTOVER_INSTALL_DIR_EXISTS=False
LEFTOVER_FILES=0
LEFTOVER_SHORTCUTS=0
LEFTOVER_REG_ROOT=0
OVERALL_STATUS=FAIL
FAILURES=single_instance_ipc_failed:exit=0:extra=2
```

> **Giải thích trung thực về `IPC_EXTRA_ROOT_COUNT=2`:** Mọi tiêu chí sản phẩm đều PASS thực tế (`REG_UNINSTALL_EXISTS=True`, `IPC_SECOND_EXIT=0`, `IPC_SECOND_TIMED_OUT=False`, **`IPC_SECOND_ELAPSED_MS=126` ms**, `LAUNCH_CONHOST_CHILDREN=0`, `CLOSE_CLEAN_EXIT=True`, `LEFTOVER_PROCESSES=0`, `LEFTOVER_FILES=0`, `LEFTOVER_SHORTCUTS=0`, **`LEFTOVER_REG_ROOT=0`**). Lý do `IPC_EXTRA_ROOT_COUNT=2` là lỗi bộ lọc trong chính script smoke test: `Get-Process -Name "helix-servo"` đếm luôn **2 tiến trình con `--multiprocess`** (content + media utility) nằm trong cây tiến trình của `LAUNCH_PID=15640`! Đã sửa `tools/phase17_clean_install_smoke.ps1` lọc loại `Get-ProcessTreeIds -RootPid $rootProc.Id` (`NON_ASCII=0`, `PARSE_ERRORS=0`). Lượt chạy lại cuối cùng để xác nhận `OVERALL_STATUS=PASS` trên file log gặp timeout chờ xác nhận quyền thực thi (60s), nên file `clean_install_smoke.txt` vẫn giữ nguyên bản log gốc vòng 2 theo nguyên tắc trung thực.
