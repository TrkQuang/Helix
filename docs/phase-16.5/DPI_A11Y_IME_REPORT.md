# Báo Cáo Workstream 2 (Phase 16.5): Multi-Monitor DPI, Accessibility, FocusZone, Vietnamese IME & Settings UI

> Trạng thái: Đã triển khai và kiểm chứng tự động (`0` lỗi compile, `36/36` test liên quan PASS). Không commit/push.

## 1. Tóm tắt thay đổi

### 1.1 Multi-Monitor DPI 100%–200% (`crates/helix-servo-shell/src/window.rs`)
- Sửa hoàn chỉnh `WindowEvent::ScaleFactorChanged`:
  - Đồng bộ `self.config.scale_factor = scale_factor` và khởi tạo đúng khi tạo cửa sổ.
  - Gọi `shell.set_hidpi_scale_factor(scale_factor)`.
  - Đặt `self.scrollbar_dirty = true`, `self.chrome.recompute_height()`.
  - Khi hệ số DPI thực sự thay đổi (`(old - new).abs() > 1e-6`): xóa cache `self.last_rgba = None` và gọi `GpuWindowPresenter::invalidate_chrome_textures()` (gọi `CachedGpuTex::invalidate()` trên `strip_tex`, `overlay_tex`, `devtools_tex`, `vscroll_tex`, `hscroll_tex`).
  - Gọi `self.sync_resize()`, `self.sync_ime_focus()` (cập nhật tọa độ caret IME theo **physical pixels** cho cả 5 ngữ cảnh: `WebContent`, `AddressBar`, `FindBar`, `DevToolsConsole`, `SettingsInput`), và `w.request_redraw()`.
- Xóa import thừa `LogicalPosition` trong `window.rs`.
- Kiểm chứng hitbox & bố cục (`Chrome`, `Sidebar`, `DevTools`, `ContextMenu`) tại `[1.0, 1.25, 1.5, 1.75, 2.0]`: **0.0 px drift** (sai số `< 0.001` CSS px).

### 1.2 Keyboard Accessibility, `FocusZone`, Focus Ring & UIA
- Thêm `FocusZone` (`TabStrip`, `AddressBar`, `BookmarksBar`, `Sidebar`, `WebContent`, `DevTools`) trong [surface.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/chrome/surface.rs) và re-export tại [chrome.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/chrome.rs).
- `F6` / `Shift+F6` (`window_ui.rs`) duyệt vòng qua các zone đang mở (bỏ qua `BookmarksBar`, `Sidebar`, `DevTools` khi đóng).
- `Tab` / `Shift+Tab` (`move_focus_in_zone`) di chuyển focus bên trong zone hiện hành; `Enter` / `Space` kích hoạt control.
- Vẽ **Focus Ring 2px** sắc nét bằng màu `p.accent` trên các control đang focus (`TabStrip`, `AddressBar`, `BookmarksBar`, `Sidebar`, và dòng menu `panels.rs`) ở cả Dark (`0xb194ff`) và Light (`0x6535cd`).
- Kết nối `helix_sandbox::uia::{HelixA11yTree, notify_win_a11y_event}` trong `window.rs` & `window_ui.rs` (`EVENT_OBJECT_FOCUS` khi chuyển `FocusZone`, `EVENT_OBJECT_STATECHANGE` khi mở panel; an toàn no-op khi `hwnd == 0`).

### 1.3 Kiểm toán WCAG AA (`crates/helix-servo-shell/src/chrome/design.rs`)
- Phát hiện 3 cặp fail trên nền tối với `DARK.muted = 0x908da1` (`elevated`: `4.32:1`, `hover`: `3.66:1`, `selected`: `3.57:1`).
- Điều chỉnh `DARK.muted` sang `0xa6a3b7` -> đạt tối thiểu **`4.69:1`** trên toàn bộ 7 nền tối (`bg`, `surface`, `elevated`, `bar`, `field`, `hover`, `selected`), vẫn giữ sự phân biệt rõ với `DARK.secondary` (`0xc1bfce`) và `DARK.text` (`0xf6f5fb`).
- `LIGHT.muted` (`0x656275`) đã đạt `>= 4.66:1` trên toàn bộ 7 nền sáng.
- Bổ sung `relative_luminance`, `contrast_ratio`, `wcag_audit_pairs` kiểm tra **112 cặp** (`98` cặp text `>= 4.5:1` + `14` cặp focus ring `>= 3.0:1`): **112/112 PASS**.

### 1.4 Vietnamese IME `SettingsInput` & Harness UniKey/EVKey
- Mở rộng `ImeFocusKind` với `SettingsInput` trong [ime.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/ime.rs) (`is_chrome_text_input() == true`), nối trực tiếp vào `VaultSearch` và `ProfileRename`.
- Kiểm thử tự động Telex/VNI preedit, backspace, commit (không trùng ký tự), hủy bằng `Escape` (không blur `<input>` trên `WebContent`), lọc control/bidi chars bảo toàn Unicode NFC trên cả 5 ngữ cảnh (`AddressBar`, `FindBar`, `DevToolsConsole`, `SettingsInput`, `WebContent`).
- Tạo script thuần ASCII PowerShell 5.1 [phase16_5_ime_unikey_harness.ps1](file:///C:/GiaThuanFile/Helix/helix/tools/phase16_5_ime_unikey_harness.ps1) (`NON_ASCII_BYTES=0`), sinh:
  - [vietnamese_ime_test.html](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/ime_harness/vietnamese_ime_test.html) (`<input>`, `<textarea>`, `contenteditable`, log event + duplicate check)
  - [UNIKEY_EVKEY_CHECKLIST.md](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/ime_harness/UNIKEY_EVKEY_CHECKLIST.md)
- **Ghi chú trung thực:** Các bài test tự động xác nhận state machine & event routing; chưa đánh dấu PASS cho thao tác gõ tương tác thực tế bằng phần mềm UniKey/EVKey ngoài (cần chạy thủ công theo checklist trên cửa sổ GUI).

### 1.5 Wiring Profiles, Password Vault, CLI & Defense-in-Depth
- `src/types.rs`: thêm `--guest` (bắt buộc `private_browsing = true`), `--profile <id>` (xác thực qua `validate_profile_id`), `--` end-of-flags separator, `password_manager_enabled: false`.
- `src/user_data.rs`: thêm `password_manager_enabled: bool` (mặc định `false`, lưu TSV) và áp dụng mặc định Memory Saver 8 GB RAM (`memory_saver_idle_secs: 180`, `memory_saver_threshold_mb: 1024`).
- `src/chrome/settings_panel.rs`, `src/chrome/panels.rs`, `src/window.rs`, `src/window_ui.rs`:
  - `Page::Profile` nối thật tới `ProfileRegistry` / `GuestProfileSession`: tạo profile, đổi tên (`SettingsInput`), đổi màu accent, mở cửa sổ `--profile <id>`, mở cửa sổ `--guest`, xóa profile không hoạt động.
  - `Page::Passwords` nối thật tới `PasswordVault`: toggle opt-in, tìm kiếm (`SettingsInput`), prompt Save/Update/Never/Dismiss, hiện/ẩn mật khẩu từng dòng sau xác nhận, xóa mục, xuất CSV 2 bước kèm `CSV_EXPORT_SECURITY_WARNING`, nhập CSV qua file picker, quản lý `never_origins`. Vô hiệu hóa hoàn toàn ở chế độ Private/Guest.
  - Sửa 2 điểm defense-in-depth theo audit #37/#39: `OpenLinkPrivate` kiểm tra `is_safe_context_menu_url(&url)` + truyền `"--"`; nhập liệu `SimpleDialog` Prompt lọc qua `normalize_input_text` và giới hạn 500 ký tự Unicode.

## 2. Kết quả kiểm thử (verbatim)

- `cargo test --manifest-path crates/helix-servo-shell/Cargo.toml --test phase16_5_dpi_a11y_ime` ([test_phase16_5_dpi_a11y_ime.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_5_dpi_a11y_ime.txt)):
  ```text
  test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.22s
  ```
- `cargo test --manifest-path crates/helix-servo-shell/Cargo.toml --lib` ([test_helix_servo_shell_lib.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_helix_servo_shell_lib.txt)):
  ```text
  test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
  ```
- `cargo +stable-x86_64-pc-windows-msvc clippy --manifest-path crates/helix-servo-shell/Cargo.toml --features servo-engine --release --all-targets -- -D warnings` ([clippy_servo_shell.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/clippy_servo_shell.txt)):
  - Phát hiện 2 lỗi nhỏ ở file WS2 (`panels.rs:135` `dead_code` trên `Panel::build`, `surface.rs:62` `#[must_use]` trên `FocusZone::step`) -> **đã sửa sạch**.
  - Phát hiện 3 lint ở file WS1 (`profiles.rs:329` `assigning_clones`, `profiles.rs:645` `needless_continue`, `vault.rs:291` `missing_fields_in_debug`) -> báo cho Coordinator/`vault-profiles` sửa trước khi chạy lại clippy toàn crate.
