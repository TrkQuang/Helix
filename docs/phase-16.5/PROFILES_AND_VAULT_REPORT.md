# Báo Cáo Workstream 1: DPAPI, UIA FFI Bridge, Multi-Profile & Encrypted Password Vault (Helix Browser Phase 16.5)

## 1. Phạm vi triển khai

Toàn bộ triển khai nằm trên nhánh `feature/phase-16-compatibility-release`, không thêm bất kỳ crate ngoài nào (`windows-sys = "0.61.2"` đã có sẵn trong cache cục bộ, chỉ bật thêm 2 feature `"Win32_Security_Cryptography"` và `"Win32_UI_Accessibility"` trong `crates/helix-sandbox/Cargo.toml`).

Danh sách tệp đã tạo/cập nhật:
- `crates/helix-sandbox/Cargo.toml` — bật feature `Win32_Security_Cryptography` và `Win32_UI_Accessibility`.
- `crates/helix-sandbox/src/lib.rs` — xuất thêm `dpapi` và `uia` cùng các hàm/kiểu public.
- `crates/helix-sandbox/src/dpapi.rs` (mới) — lớp bọc DPAPI tối thiểu, an toàn (`unsafe_code = "deny"`, ADR-0040).
- `crates/helix-sandbox/src/uia.rs` (mới) — mô hình cây trợ năng `HelixA11yTree` và cầu nối `NotifyWinEvent`.
- `crates/helix-servo-shell/src/profiles.rs` (mới, `#![forbid(unsafe_code)]`) — quản lý đa hồ sơ `ProfileRegistry` và phiên khách `GuestProfileSession`.
- `crates/helix-servo-shell/src/vault.rs` (mới, `#![forbid(unsafe_code)]`) — kho mật khẩu mã hóa DPAPI `PasswordVault` với kiểm tra exact-origin HTTPS.
- `crates/helix-servo-shell/src/lib.rs` — chỉ bổ sung `pub mod profiles; pub mod vault;`.
- `crates/helix-servo-shell/tests/phase16_5_profiles_vault.rs` (mới) — bộ kiểm thử tích hợp cho Multi-Profile, Guest và Vault.

## 2. Thiết kế kỹ thuật & bảo mật

### 2.1. Windows DPAPI (`crates/helix-sandbox/src/dpapi.rs`)
- Giới hạn kích thước payload: `MAX_DPAPI_PAYLOAD_BYTES = 4 * 1024 * 1024` (4 MiB).
- `dpapi_protect(plaintext, entropy)` gọi `CryptProtectData` với cờ `CRYPTPROTECT_UI_FORBIDDEN`, domain entropy thông qua `CRYPT_INTEGER_BLOB`, sao chép dữ liệu sang `Vec<u8>` và giải phóng vùng nhớ hệ điều hành bằng `LocalFree` qua RAII guard `DpapiBlobGuard`.
- `dpapi_unprotect(ciphertext, entropy)` gọi `CryptUnprotectData` với `CRYPTPROTECT_UI_FORBIDDEN`, xóa trắng vùng nhớ `pbData` đã giải mã bằng `std::ptr::write_bytes` kèm `compiler_fence(SeqCst)` trước khi gọi `LocalFree`.
- Kiểm thử thực tế trên Windows phát hiện `CryptProtectData` trả lỗi Win32 `87` (`ERROR_INVALID_PARAMETER`) nếu `pbData == NULL` ngay cả khi `cbData == 0`; đã sửa `make_input_blob` dùng `data.as_ptr().cast_mut()` (con trỏ slice Rust luôn khác null) nên round-trip cho plaintext rỗng hoạt động đúng trên Windows.
- Trên nền tảng không phải Windows, cả hai hàm trả lỗi `Err("DPAPI is not supported on this platform")`.

### 2.2. Cầu nối UI Automation / MSAA (`crates/helix-sandbox/src/uia.rs`)
- Định nghĩa vai trò `HelixA11yRole` (`Window`, `TabList`, `Tab`, `Edit`, `Button`, `ToolBar`, `Document`, `Panel`), nút `HelixA11yNode` và cây `HelixA11yTree`.
- Hằng số sự kiện khớp chính xác `windows-sys` (`EVENT_OBJECT_FOCUS = 0x8005`, `EVENT_OBJECT_NAMECHANGE = 0x800C`, `EVENT_OBJECT_STATECHANGE = 0x800A`) — đã xác nhận qua unit test `event_constants_match_windows_sys`.
- Hàm `notify_win_a11y_event(hwnd, event_id, child_id)` gọi `NotifyWinEvent(event_id, hwnd, OBJID_CLIENT, child_id)` với khối `unsafe` duy nhất có chú thích `// SAFETY:`; là no-op tuyệt đối khi `hwnd == 0` hoặc trên non-Windows.

### 2.3. Quản lý đa hồ sơ & Phiên Khách (`crates/helix-servo-shell/src/profiles.rs`)
- `ProfileAccent` gồm 6 màu: `HelixPurple` (`#7C5CFF`), `Indigo` (`#6366F1`), `Teal` (`#14B8A6`), `Emerald` (`#10B981`), `Amber` (`#F59E0B`), `Rose` (`#F43F5E`).
- `ProfileRegistry` lưu chỉ mục nguyên tử tại `<root>/profiles.tsv` thông qua `crate::user_data::atomic_write_text`, giới hạn tối đa `MAX_PROFILES = 32`.
- `validate_profile_id` chỉ cho phép `[a-z0-9_-]{1..32}`, chặn tuyệt đối `..`, `/`, `\`, ký tự hoa, dấu chấm, dấu hai chấm, và tên thiết bị dành riêng của Windows (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`).
- Mỗi hồ sơ sở hữu thư mục cô lập `<root>/profiles/<id>/` tách riêng `bookmarks.tsv`, `history.tsv`, `downloads.tsv`, `settings.cfg`, `shields_stats.cfg`, `session.cfg` và `vault.enc`.
- `delete_profile` cấm xóa hồ sơ đang hoạt động hoặc hồ sơ cuối cùng, kiểm tra `symlink_metadata` (kể cả symlink hỏng) và đường dẫn cha trước khi xóa đệ quy.
- `GuestProfileSession` cấp phát thư mục `%TEMP%/helix-guest-<pid>-<seq>`, ép `private_mode = true`, ghi 0 bản ghi vào `profiles.tsv`, và xóa sạch 100% thư mục tạm trong cả `cleanup()` (idempotent) lẫn `Drop`.

### 2.4. Kho mật khẩu mã hóa DPAPI (`crates/helix-servo-shell/src/vault.rs`)
- Không lưu mật khẩu dạng văn bản thuần trên đĩa hoặc log; `CredentialEntry` giữ trường `password` private và cài `Debug` tùy chỉnh in `[REDACTED]`, tương tự với `PasswordPromptState`.
- `normalize_https_origin(raw_url)` chỉ chấp nhận `https://` hợp lệ: từ chối `http://`, `file://`, `javascript:`, `data:`, `about:`, `ftp://`, ký tự điều khiển, userinfo (`https://user@host`, `https://@host`), dấu `\` trong authority; chuẩn hóa `(scheme, host, effective_port)` (lược bỏ `:443`, giữ port khác).
- Tệp `vault.enc` có header `HELIX_VAULT_V1\n<hex>` mã hóa bằng `helix_sandbox::dpapi_protect` kèm entropy tách miền `helix-browser:vault:v1:{profile_id}`; `MAX_VAULT_ENTRIES = 1_000`, `MAX_NEVER_ORIGINS = 500`, giới hạn tệp `MAX_STORE_FILE_BYTES` (8 MiB).
- Chế độ Private/Guest (`private_or_guest == true`): 0 lần đọc/ghi đĩa, 0 hộp thoại nhắc lưu mật khẩu, mọi thao tác ghi/xuất/nhập đều trả lỗi rõ ràng.
- `PasswordPromptState` hỗ trợ `Idle`, `PendingSave`, `PendingUpdate` với `prompt_save`, `prompt_never_for_origin` (danh sách `never_origins` được mã hóa bên trong `vault.enc`), và `prompt_dismiss` (xóa trắng mật khẩu trong RAM).
- `matching_for_origin` chỉ trả `Vec<CredentialSummary>` (metadata, không kèm mật khẩu); `reveal_password(id, confirmed)` bắt buộc `confirmed == true`.
- `export_csv(confirmed_warning)` bắt buộc `confirmed_warning == true`, trả kèm `CSV_EXPORT_SECURITY_WARNING`, thoát ký tự theo RFC 4180 và bị khóa ở Private/Guest.
- `import_csv(csv_text)` dùng bộ phân tích RFC 4180 không regex, kiểm tra `normalize_https_origin`, bỏ qua dòng lỗi/không phải HTTPS và tôn trọng trần `MAX_VAULT_ENTRIES`.
- `PasswordVault::drop` xóa trắng toàn bộ mật khẩu trong bộ nhớ (bằng Rust an toàn, không dùng `unsafe`).

## 3. Kết quả kiểm thử thực tế

Biến môi trường: `CARGO_BUILD_JOBS=2` (cổng RAM 8 GB).

| Lệnh kiểm tra | Kết quả | Tệp log gốc |
| --- | --- | --- |
| `cargo clippy --manifest-path crates/helix-sandbox/Cargo.toml --all-targets -- -D warnings` | Đạt (`EXIT=0`, 0 cảnh báo) | — |
| `cargo test --manifest-path crates/helix-sandbox/Cargo.toml` | **16 passed, 0 failed** (8 unit + 2 `appcontainer_negative` + 4 `appcontainer_profile_and_token` + 1 `detailed_memory_profiler` + 1 `windows_sandbox_enforcement`) | `docs/phase-16.5/data/test_helix_sandbox.txt` |
| `cargo test --manifest-path crates/helix-servo-shell/Cargo.toml --test phase16_5_profiles_vault` | **8 passed, 0 failed** (0 cảnh báo từ `profiles.rs` và `vault.rs`) | `docs/phase-16.5/data/test_phase16_5_profiles_vault.txt` |

Ghi chú: các cảnh báo `dead_code` hiện có khi biên dịch `helix-servo-shell (lib)` nằm ở `src/chrome/{design,nav,panels,surface}.rs` do Workstream 2 đang hoàn thiện nối giao diện; không có bất kỳ cảnh báo nào trong `dpapi.rs`, `uia.rs`, `profiles.rs` hoặc `vault.rs`.

## 4. Hạn chế còn lại
- Chưa thực hiện kiểm thử end-to-end DPAPI trên nền tảng Linux/macOS (chỉ có nhánh fallback trả lỗi không hỗ trợ).
- Trên Windows, `profiles.rs` sử dụng `fs::symlink_metadata` để chặn xóa thư mục symlink nhưng chưa kiểm tra toàn bộ junction/reparse point đặc thù ở cấp thư mục cha bên ngoài `<root>/profiles/`.
- `PasswordVault` phụ thuộc `window.rs` / UI Workstream 2 để kích hoạt hộp thoại `notify_form_submitted` thực tế từ trang web.
