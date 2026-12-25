# Báo cáo Vòng đời Tab — Phase 15 (Work Package D)

- **Nhánh:** `feature/phase-15-browser-productization`
- **Tệp chỉnh sửa:** `crates/helix-servo-shell/src/types.rs`, `crates/helix-servo-shell/src/tabs.rs`, `crates/helix-servo-shell/src/window.rs`
- **Tệp kiểm thử:** `crates/helix-servo-shell/tests/phase15_browser_runtime.rs`
- **Trạng thái kiểm thử:** Đã viết mã & test; **CHƯA chạy `cargo test`** (chờ Coordinator chạy tuần tự trên MSVC).

---

## 1. Các năng lực vòng đời tab bổ sung (`IMPLEMENTED`)

Giữ nguyên 100% chữ ký API cũ của `TabRegistry` và `ServoTab::new`, đồng thời bổ sung:

| API mới | Vai trò | Ràng buộc an toàn / bộ nhớ |
| --- | --- | --- |
| `ServoTab::is_private: bool` | Đánh dấu tab riêng tư | Mặc định `false` ở `ServoTab::new`; `true` ở `ServoTab::new_private` |
| `TabRegistry::create_private_tab(url, activate)` | Tạo tab riêng tư | Không bao giờ đưa vào `closed_stack` hay `SessionSnapshot` |
| `TabRegistry::duplicate_tab(id, activate)` | Nhân bản tab ngay sau vị trí nguồn | Bảo toàn URL, title, `is_private`, `history_entries`, `history_index`, `can_go_back`/`forward`; ID mới đơn điệu |
| `TabRegistry::reorder_tab(from_idx, to_idx)` | Kéo/đổi vị trí tab | Kiểm tra biên an toàn; giữ nguyên tab đang chọn (`active_tab_id`) |
| `MAX_CLOSED_TABS = 25` + `ClosedTabEntry` | Ngăn xếp tab vừa đóng | Giới hạn cứng 25 mục (đẩy mục cũ nhất ra khi đầy); bỏ qua URL rỗng, `helix://newtab`, và **mọi tab `is_private`** |
| `TabRegistry::closed_tab_count()` | Đếm số tab có thể khôi phục | O(1) |
| `TabRegistry::pop_last_closed_tab()` | Lấy metadata tab vừa đóng | Dùng trong `window.rs` để mở lại qua `shell.open_tab(&entry.url, true)` (tránh tạo tab trùng) |
| `TabRegistry::restore_last_closed_tab()` | Khôi phục trực tiếp trong `TabRegistry` | Luôn cấp `ServoTabId` mới, **không tái sử dụng tombstone ID**, chèn lại đúng `entry.index` (clamp vào độ dài hiện tại) |
| `TabRegistry::set_tab_crashed(id, reason)` | Ghi nhận crash tab | Tăng `crash_count`, đặt `last_error`, `TabLoadStatus::Failed`, `FrameLifecycleState::Crashed` |
| `TabRegistry::prepare_crash_recovery(id)` | Chuẩn bị tải lại tab crash | Đặt lại `Idle`, xóa `last_error`, tăng `navigation_generation`, trả `Option<String>` URL để tải lại |
| Đồng bộ `sync_chrome` | Phản ánh lên Chrome UI | Cập nhật `chrome.active_tab_is_private` và `chrome.active_tab_crashed` |

## 2. Đảm bảo tính đúng đắn & phòng chống lỗi

- **Không rò rỉ sự kiện cũ (stale event guard):** Khi khôi phục tab đã đóng, `ServoTabId` mới luôn khác ID cũ nằm trong `destroyed_ids`. Callback muộn từ engine mang ID cũ vẫn bị chặn.
- **Bảo vệ quyền riêng tư:**
  - `close_tab` kiểm tra `!removed.is_private` trước khi đẩy vào `closed_stack`.
  - `SessionSnapshot::from_tabs` kiểm tra `if tab.is_private || tab.destroyed { continue; }`.
  - `window.rs` kiểm tra `self.profile.private_mode || tab.is_private` trước khi ghi lịch sử duyệt web.
- **Không dùng `unsafe` / không `.unwrap()`:** Toàn bộ thao tác chỉ số đều dùng `.get()`, `.min()`, `.position()` và xử lý an toàn.

## 3. Điểm cần lưu ý khi tích hợp (`KNOWN LIMITATIONS`)

- `window.rs` khôi phục tab vừa đóng qua `shell.tabs.pop_last_closed_tab()` + `shell.open_tab(&entry.url, true)` (tạo `WebView` mới thật ở cuối dải tab thay vì chèn giữa dải tab), vì `ensure_webview_for_tab` hiện là phương thức riêng tư trong `engine.rs`.
- Nếu cần mở tab ở vị trí chỉ định `entry.index` khi nhấn `Ctrl+Shift+T`, Coordinator có thể bổ sung helper `restore_last_closed_tab(&mut self)` trong `engine.rs`.
- Khôi phục session sau crash của cả tiến trình browser (`SessionSnapshot`) chưa bao gồm khôi phục lịch sử back/forward từng tab (chỉ lưu danh sách URL và `active_index`).
- Kiểm thử động (chạy thật `TabRegistry` + `ServoShell`) đang ở trạng thái **`NOT_TESTED`** cho tới khi Coordinator chạy `cargo test --test phase15_browser_runtime`.
