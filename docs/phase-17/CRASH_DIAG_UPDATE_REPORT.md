# Báo cáo Workstream 2 — Khôi phục sự cố, `helix://about`, `helix://diagnostics` và Kiểm tra cập nhật (Phase 17)

## 1. Phạm vi triển khai

Workstream 2 bổ sung các tính năng vận hành ổn định, chẩn đoán an toàn và tích hợp hệ điều hành cho `helix-servo-shell` (giữ nguyên `#![forbid(unsafe_code)]`, không dùng regex, không thêm crate ngoài):

- **`src/crash_recovery.rs`**:
  - `SessionHealthMarker`: ghi nguyên tử (`atomic_write_text`) tệp `<profile_dir>/session_health.tsv` (`state=running\tpid=...\tts=...` khi khởi động, `state=clean` khi thoát bình thường). Bỏ qua hoàn toàn trong chế độ `--private` và `--guest` (0 thao tác ghi đĩa).
  - `CrashRecoveryBanner`: hiển thị khi phiên trước thoát đột ngột (`state == running`), không phải Private/Guest và có tab khôi phục được: *"Helix vừa đóng đột ngột — Khôi phục các tab trước đó?"* với 2 nút **Khôi phục** và **Bỏ qua**.
  - `TabCrashState`: màn hình sự cố theo từng tab (Helix Purple) có nút **Tải lại tab**; các tab khác tiếp tục hoạt động bình thường.
- **`src/diagnostics_page.rs`**:
  - Trang nội bộ không đặc quyền web (`ABOUT_URL = "helix://about"`, `DIAGNOSTICS_URL = "helix://diagnostics"`), được nhận diện bởi `is_internal_helix_url` và `InternalPageKind::from_url`.
  - `AboutPageInfo`: hiển thị phiên bản Helix `0.17.0-beta`, Servo `0.9.0`, nền tảng Windows x64 GUI subsystem, tóm tắt sandbox `AppContainer Caps=0, Low IL, Job 512 MiB`, tên GPU adapter, trạng thái WMF HW decode, trạng thái trình duyệt mặc định và trạng thái cập nhật.
  - `DiagnosticsSnapshot` + `ProcessMemEntry` + `sanitize_diagnostic_bundle(...)` xuất JSON an toàn:
    - Tự động ẩn toàn bộ cookie, header `Authorization`, mật khẩu, vault, token và lịch sử duyệt web.
    - `sanitize_url_for_diagnostics` loại bỏ userinfo, path, query string và fragment (chỉ giữ `scheme://host` hoặc `[REDACTED]`).
    - `strip_sensitive_kv_lines` lọc không phân biệt hoa/thường các dòng chứa `cookie:`, `set-cookie:`, `authorization:`, `password=`, `token=`, `bearer `, `secret=`, v.v.
    - Nút **Xuất gói báo lỗi an toàn** gọi `helix_sandbox::save_file_dialog`, từ chối symlink (`symlink_metadata`) và ghi nguyên tử.
- **`src/update_check.rs`**:
  - Mặc định **TẮT** (`BrowserSettings::check_updates_opt_in = false`), chỉ đọc (**read-only**), tuyệt đối không tự tải hoặc chạy trình cài đặt.
  - Giới hạn manifest tối đa `64 KiB` (`MAX_MANIFEST_BYTES`), xác thực SemVer 2.0.0 không regex (`parse_semver`, `is_newer_version`), kiểm tra `sha256` đúng 64 ký tự hex (`is_valid_sha256_hex`), bắt buộc `release_url` là `https://` sạch (không userinfo/control chars).
  - `check_updates_https` dùng `helix_network` (`rustls` + `webpki-roots`, TLS bắt buộc, chỉ cho phép HTTPS, timeout ngắn).
- **Tích hợp Shell & OS (`src/main.rs`, `src/window.rs`, `src/window_ui.rs`, `src/chrome.rs`, `src/chrome/panels.rs`, `src/chrome/surface.rs`)**:
  - Gọi `set_app_user_model_id("Helix.Browser.Beta")` khi khởi chạy GUI.
  - Tích hợp `SingleInstanceServer` + `forward_to_existing_instance` cho phiên tương tác chính (bỏ qua khi `--new-window`, `--private`, `--guest`, `--headless`, hoặc tiến trình con).
  - Đăng ký `register_taskbar_jump_list` cho phiên tương tác bình thường.
  - Nút **Đặt Helix làm trình duyệt mặc định** ở Settings (`General`) và `helix://about` gọi `register_default_browser_hkcu` + `open_windows_default_apps_settings`.
  - Công tắc opt-in & nút **Kiểm tra cập nhật** ở Settings (`About`) và `helix://about` (chạy trên luồng nền, không chặn UI).
  - Hỗ trợ mở trực tiếp `helix://about` và `helix://diagnostics` từ thanh địa chỉ hoặc CLI mà không đi qua mạng/Servo web origin.

## 2. Kiểm thử tự động

- Tệp kiểm thử: `crates/helix-servo-shell/tests/phase17_crash_diag_update.rs`.
- Bao phủ:
  - Đánh dấu thoát đột ngột / thoát sạch và xác minh 0 ghi đĩa ở chế độ Private/Guest.
  - Quy tắc hiển thị và chuỗi tiếng Việt của `CrashRecoveryBanner`.
  - Làm sạch chuỗi lý do và nhãn `Tải lại tab` của `TabCrashState`.
  - Phân loại URL nội bộ `helix://newtab`, `helix://about`, `helix://diagnostics`.
  - Kiểm chứng không rò rỉ bí mật trong `sanitize_url_for_diagnostics`, `strip_sensitive_kv_lines`, và `sanitize_diagnostic_bundle`.
  - Kiểm chứng `parse_semver`, `is_newer_version`, `is_valid_sha256_hex`, `validate_https_url`, và `parse_and_validate_manifest` (manifest hợp lệ, bằng phiên bản, quá 64 KiB, HTTP, SHA-256 sai, byte thừa).
  - Cờ CLI `--new-window` và giá trị mặc định `check_updates_opt_in = false`.
  - Hit-test & rasterize các bề mặt mới trong `BrowserChromeState`.

## 3. Kết quả biên dịch và kiểm thử thực tế (Verbatim)

Tất cả lệnh chạy tuần tự với `CARGO_BUILD_JOBS=2` trên toolchain `+stable-x86_64-pc-windows-msvc` (MSVC `vcvars64.bat`, `--offline`):

| Bước | Log | Kết quả |
| --- | --- | --- |
| `clippy --features servo-engine --release --all-targets -- -D warnings` | `docs/phase-17/data/clippy_servo_shell.txt` | **`CLIPPY_EXIT=0`** (0 lỗi, 0 cảnh báo, `59.14s`) |
| `test --test phase17_crash_diag_update` | `docs/phase-17/data/test_phase17_crash_diag_update.txt` | **`P17_TEST_EXIT=0`** — **10 passed; 0 failed; 0 ignored** (`0.08s`) |
| `test --lib` | `docs/phase-17/data/test_servo_shell_lib_release.txt` | **`LIB_EXIT=0`** — **29 passed; 0 failed; 0 ignored** (`0.02s`) |
| `test` hồi quy Phase 16.2–16.5 (10 bộ) | `docs/phase-17/data/test_servo_shell_regression.txt` | **`REG_EXIT=0`** — **75 passed; 0 failed; 0 ignored** |
| `test --test phase16_cli_profile` (`BypassSandbox`) | `docs/phase-17/data/test_phase16_cli_profile.txt` | **`CLI_EXIT=0`** — **11 passed; 0 failed; 0 ignored** (`7.50s`) |
| `test --test phase16_shields_ui` (`BypassSandbox`) | `docs/phase-17/data/test_phase16_shields_ui.txt` | **`SHIELDS_EXIT=0`** — **6 passed; 0 failed; 0 ignored** (`0.06s`) |
| `test --test phase16_security_regression` (`BypassSandbox`) | `docs/phase-17/data/test_phase16_security_regression.txt` | **`SEC_EXIT=0`** — **8 passed; 0 failed; 0 ignored** (`1.45s`) |
| `build --features servo-engine --release --bin helix-servo` | `docs/phase-17/data/release_build.log` | **`BUILD_EXIT=0`** (`11.88s`, **`122,706,944 B`**) |

Chi tiết 10 bộ hồi quy (`test_servo_shell_regression.txt`):
- `phase16_2_devtools_native`: 8 passed; 0 failed (`0.46s`)
- `phase16_2_ime_input`: 8 passed; 0 failed (`0.00s`)
- `phase16_2_scroll_typo`: 9 passed; 0 failed (`0.02s`)
- `phase16_3_controls_and_context_menu`: 6 passed; 0 failed (`0.00s`)
- `phase16_3_shields_privacy_ui`: 3 passed; 0 failed (`0.00s`)
- `phase16_3_tabs_bookmarks_userdata`: 6 passed; 0 failed (`0.00s`)
- `phase16_5_dpi_a11y_ime`: 7 passed; 0 failed (`0.03s`)
- `phase16_5_profiles_vault`: 8 passed; 0 failed (`0.33s`)
- `phase16_5_security_pentest`: 12 passed; 0 failed (`0.12s`)
- `phase16_native_ui`: 8 passed; 0 failed (`0.09s`)

**Tổng cộng:** **139/139 PASS**, 0 lỗi, 0 ignored. Tệp thực thi: `crates/helix-servo-shell/target/release/helix-servo.exe` (`122,706,944 B`).

### Các lỗi biên dịch/clippy/tích hợp đã sửa trong lúc xác minh
- `src/types.rs`, `src/main.rs`, `src/window.rs`: đồng nhất khóa Single-Instance IPC qua `single_instance_key(root_dir, profile_id)` (bắt được từ bài smoke test clean-install: trước đó `main.rs` băm `root_dir` còn `window.rs` băm `<root_dir>\profiles\default`).
- `src/update_check.rs`: đổi `CancellationToken::new()` thành `CancellationToken::never()` và bỏ 3 `continue` thừa (`clippy::needless_continue`).
- `src/window_ui.rs`: đổi `if let Ok(m)` sang `if let Some(m)` cho `query_process_memory_detailed`, truyền thêm `Some("json")` vào `save_file_dialog`, và dùng `shell.tabs.active_tab_id()` + `get_mut(id)`.
- `src/window.rs`: dời `sync_internal_and_crash_view()` ra ngoài phạm vi borrow `self.shell` bằng cờ `crash_occurred`, đồng thời thay các kiểm tra `self.chrome.is_new_tab` còn sót (kể cả `route_pointer`, `route_key_down`, `hscroll_layer`, `about_to_wait`) sang `has_full_content_surface()`.
- `src/chrome/surface.rs`: công khai (`pub`) 4 hàm hình học nút bấm với doc comment để `phase17_crash_diag_update` kiểm thử chính xác tọa độ hit-test.
- `tests/phase17_crash_diag_update.rs`: đổi 2 `assert_eq!(..., false)` sang `assert!(!...)` (`clippy::bool_assert_comparison`).
