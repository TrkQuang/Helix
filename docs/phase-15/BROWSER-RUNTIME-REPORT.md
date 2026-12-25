# Báo cáo Hoàn thiện Runtime Trình duyệt — Phase 15 (Work Package D)

- **Nhánh:** `feature/phase-15-browser-productization`
- **Thành phần phụ trách:** Agent E (`browser-ux`)
- **Trạng thái kiểm thử:** Mã nguồn & bài kiểm thử đã viết xong; **CHƯA chạy `cargo test`/`cargo build`** theo quy định điều phối (Coordinator chạy tuần tự MSVC build/test trên máy 8 GB RAM sau Wave 1).

---

## 1. Kết quả kiểm toán UI/Runtime trước nâng cấp

Qua rà soát `chrome.rs`, `tabs.rs`, `input.rs`, `window.rs`, và `types.rs`:

| Hạng mục | Hiện trạng trước Phase 15 | Vấn đề phát hiện |
| --- | --- | --- |
| `Ctrl+Shift+B` (`ToggleBookmarksBar`) | Có trong `input.rs` | Nhánh rỗng `{}` trong `window.rs` (phím chết) |
| Nút Bookmark (`*`) / `Ctrl+D` | Chưa có | Không có UI hay lưu trữ bookmark |
| Lưu trữ hồ sơ người dùng | Chưa có | Không có bookmarks, history, downloads, settings, session snapshot |
| Tìm kiếm trong trang (`Ctrl+F`) | Chưa có | Không có trạng thái thanh tìm kiếm hay xử lý phím |
| Zoom (`Ctrl++`, `Ctrl+-`, `Ctrl+0`) | `engine.rs::set_active_zoom` đã có | Chưa nối phím tắt hay badge hiển thị zoom |
| Khôi phục tab vừa đóng (`Ctrl+Shift+T`) | Chưa có | Đóng tab là mất vĩnh viễn |
| Toàn màn hình (`F11`) | Chưa có | Chưa map `NamedKey::F11` |
| Định tuyến công cụ tìm kiếm | Hardcode Google | Không cấu hình được DuckDuckGo / Google / Bing / Startpage |
| Bảng glyph ASCII `glyph_5x7` | Thiếu `*`, `%`, `=`, `(`, `)`, `|`, `!`, `#`, `,` | Không thể hiển thị sao bookmark, zoom `%`, thanh find |
| `ActiveOverlay::MainMenu` | Có biến thể enum | Không có nút hiển thị hay renderer (tránh vẽ nút chết) |

## 2. Những thay đổi đã triển khai (`IMPLEMENTED`)

### 2.1. Module lưu trữ hồ sơ bền vững — `src/user_data.rs` (mới)
- Tuân thủ `#![forbid(unsafe_code)]`, **`0` `.unwrap()`**, **`0` crate phụ thuộc mới** trong `Cargo.toml`/`Cargo.lock`.
- Định dạng TSV escape an toàn (`\`, `\t`, `\n`, `\r`) kèm giới hạn kích thước tệp `MAX_STORE_FILE_BYTES = 8 MiB`.
- Ghi nguyên tử `atomic_write_text`: ghi tệp tạm `.tmp` cùng thư mục → `sync_all()` → `rename()` (tự xóa `.tmp` khi lỗi).
- **Chế độ riêng tư (`private_mode == true`):** Bỏ qua hoàn toàn mọi thao tác tạo thư mục/ghi đĩa (`save_all()`, `save_bookmarks()`, `record_visit()`, `save_to_file()` trả về `Ok(false)`).
- Các kho dữ liệu:
  - `BookmarksStore` (`MAX_BOOKMARKS = 2_000`): `add`, `remove`, `toggle`, `is_bookmarked`, `list`, `clear`, `save_to_file`/`load_from_file`.
  - `HistoryStore` (`MAX_HISTORY_ENTRIES = 1_000`): `record_visit` (bỏ qua `helix://newtab` và `private_mode`), `search` (không phân biệt hoa thường, mới nhất trước), `clear`, persistence.
  - `DownloadsStore` (`MAX_DOWNLOADS = 500`): `DownloadItem` (`id`, `url`, `filename`, `dest_path`, `bytes_received`, `total_bytes`, `state: Active/Completed/Cancelled/Failed`, `dangerous_warning`), `update_progress`, `cancel`, `remove`, bounded eviction ưu tiên bản ghi đã kết thúc.
  - `BrowserSettings`: `search_engine` (`DuckDuckGo` / `Google` / `Bing` / `Startpage`), `zoom_pct` (`50..=300`), `homepage`, `restore_session`, `download_dir`, `zoom_in`/`zoom_out`/`reset_zoom`/`zoom_factor`.
  - `SessionSnapshot` (`MAX_SESSION_TABS = 100`): `from_tabs` loại bỏ tuyệt đối tab `is_private` và tab `destroyed`, ánh xạ lại `active_index` chính xác.
  - `UserProfileStore`: tổng hợp toàn bộ kho hồ sơ theo `default_profile_dir()`.

### 2.2. Nâng cấp `src/chrome.rs` & `src/input.rs`
- Thêm đầy đủ phím tắt vào `BrowserShortcut` và `match_browser_shortcut`:
  - `Ctrl+T` (`NewTab`), `Ctrl+Shift+T` (`RestoreClosedTab`), `Ctrl+W` (`CloseTab`), `Ctrl+D` (`ToggleBookmark`), `Ctrl+L` / `Alt+D` (`FocusAddressBar`), `Ctrl+R` / `F5` (`Reload`), `Ctrl+F` (`FindInPage`), `Ctrl+Shift+B` (`ToggleBookmarksBar`), `Ctrl++`/`Ctrl+=` (`ZoomIn`), `Ctrl+-`/`Ctrl+_` (`ZoomOut`), `Ctrl+0` (`ResetZoom`), `Ctrl+Tab`/`Ctrl+Shift+Tab` (`NextTab`/`PrevTab`), `Ctrl+1..9` (`SelectTabNumber`), `F11` (`ToggleFullscreen`), `Alt+Left`/`Alt+Right` (`Back`/`Forward`), `Esc` (`Escape`).
- Thêm điều khiển thực sự trong `chrome.rs`:
  - Nút sao bookmark (`ChromeHitTarget::BookmarkToggle` → `ChromeAction::ToggleBookmark`) bên trong cạnh phải Omnibox, đổi màu vàng `#F5C542` khi đã lưu.
  - Badge zoom (`ChromeHitTarget::ZoomBadge` → `ChromeAction::ResetZoom`) chỉ hiện khi `zoom_pct != 100`.
  - Thanh trạng thái bookmark (`BOOKMARKS_BAR_HEIGHT = 26.0`, bật/tắt bằng `Ctrl+Shift+B`).
  - Thanh Find-in-page (`FIND_BAR_HEIGHT = 34.0`, bật bằng `Ctrl+F`, đóng bằng nút `x` hoặc `Esc`), tự động cập nhật `chrome.height` để không che nội dung web.
  - Đổi màu badge Omnibox cho tab riêng tư (`ACCENT_PRIVATE = #9B7CF7`), HTTPS (`ACCENT_HTTPS = #38BD7E`), HTTP (`ACCENT_SHIELD = #E85D3F`).
  - Bổ sung `resolve_omnibox_with_search_base(raw, prefix)` và giữ nguyên `resolve_omnibox_or_search(raw)` (tương thích ngược).
  - Bổ sung glyph `*`, `%`, `=`, `(`, `)`, `|`, `!`, `#`, `,`.

### 2.3. Nâng cấp `src/window.rs`
- Tích hợp `UserProfileStore` (tải lúc khởi chạy, lưu nguyên tử khi đóng cửa sổ nếu `!private_mode`).
- Khôi phục phiên trước (`SessionSnapshot`) khi `config.initial_urls` rỗng, `!private_browsing`, và `restore_session == true`.
- Kết nối toàn bộ phím tắt mới (`RestoreClosedTab`, `ToggleBookmark`, `ToggleBookmarksBar`, `ZoomIn`/`ZoomOut`/`ResetZoom`, `FindInPage`, `ToggleFullscreen`, `Escape` theo thứ tự: đóng find bar → đóng overlay → bỏ focus omnibox → dừng tải).
- Hiển thị thông báo trung thực khi Servo phát `Crashed` hoặc `DownloadUnsupported` (không giả lập tải xuống hoàn tất khi backend chưa nối).

## 3. Dòng mã cần Coordinator nối dây (chưa chỉnh sửa ngoài quyền sở hữu)

1. **`crates/helix-servo-shell/src/lib.rs` (bắt buộc):**
   - Thêm khai báo module: `pub mod user_data;`
   - Tùy chọn re-export: `pub use user_data::{BookmarkEntry, BookmarksStore, BrowserSettings, DownloadItem, DownloadState, DownloadsStore, HistoryEntry, HistoryStore, SearchEngine, SessionSnapshot, UserProfileStore};`
2. **`crates/helix-servo-shell/src/engine.rs` (tùy chọn nâng cao):**
   - `set_active_zoom` (dòng ~1018) hiện clamp `0.5..=2.0`; nếu muốn đồng bộ hoàn toàn với `BrowserSettings` (`50..=300%`), cân nhắc mở rộng clamp thành `0.5..=3.0`.
   - Find-in-page thực trên DOM của Servo chưa được nối vào `engine.rs` (UI bar và phím tắt đã hoạt động đầy đủ ở tầng Chrome).

## 4. Hạn chế còn tồn tại & Phân loại trạng thái

| Hạng mục | Trạng thái | Ghi chú |
| --- | --- | --- |
| `user_data.rs` persistence + private zero-IO | `IMPLEMENTED` / `NOT_TESTED` | Chờ Coordinator chạy `cargo test` |
| Chrome bookmark/zoom/find/bookmarks bar UI | `IMPLEMENTED` / `NOT_TESTED` | Chờ Coordinator biên dịch + chạy test |
| Find-in-page DOM match highlighting trong Servo | `NOT_IMPLEMENTED` | Chỉ mới có UI bar & state; cần hook `engine.rs`/Servo API |
| Tải tệp thực tế (download byte stream từ mạng) | `NOT_IMPLEMENTED` | `DownloadsStore` đã sẵn sàng; cần nối `DownloadUnsupported` từ Servo |
| Giới hạn zoom tối đa trên engine | `KNOWN LIMITATION` | UI/Settings cho `50..=300%`, `engine.rs` hiện clamp `50..=200%` |
| Hiển thị văn bản Unicode/tiếng Việt trong Chrome | `KNOWN LIMITATION` | `glyph_5x7` chỉ hỗ trợ ASCII cơ bản (xem ADR-0048) |
