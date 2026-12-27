# BÁO CÁO TÍNH NĂNG DESKTOP CHUẨN BRAVE (KHÔNG BLOAT) — PHASE 16.3

- **Các commit:** `9b2a2ee` (Milestone 5 — Workstream 5A) và `fda44ce` (Milestone 6 — Workstream 5B)
- **Triết lý:** Bổ sung đầy đủ tiện ích cốt lõi hằng ngày của Brave desktop, giữ nhận diện **Helix Purple**, **KHÔNG** nhồi crypto wallet / Rewards / VPN.

## 1. Quản lý Tab & Điều hướng nâng cao

| Tính năng | Trạng thái | Triển khai thực tế & Ghi chú trung thực |
|---|---|---|
| Tab Groups (nhóm tab) | **Đã triển khai** | `TabGroupMeta`, `TAB_GROUP_COLORS` (`tabs.rs`), tạo/đổi tên/đổi màu/thu gọn/gán/gỡ nhóm; vẽ dải màu accent phía dưới tab trong `chrome/strip.rs`. |
| Mute Tab (tắt tiếng tab) | **UI + cờ trạng thái** | `TabRegistry::toggle_mute`, vẽ huy hiệu `M` trên tab (`strip.rs`). **Giới hạn upstream:** Servo `0.9.0` WebAudio chưa cung cấp API mute theo từng `WebView`, được thông báo trung thực trên thanh trạng thái khi người dùng bật mute. |
| Reopen Closed Tab (`Ctrl+Shift+T`) | **Đã triển khai** | Stack nhiều cấp `closed_stack` (`MAX_CLOSED_TABS = 25`), loại trừ tab riêng tư. |
| Middle-Click & `Ctrl+Click` mở tab nền | **Đã triển khai** | `window.rs` bắt `MouseButton::Middle` và `Left + Ctrl` khi `hover_url` là `http(s)://`, mở qua `shell.open_tab(&url, false)`. |
| Link Hover URL Preview | **Đã triển khai** | `ServoTabEvent::HoverUrlChanged` hiển thị pill góc dưới trái (`chrome/surface.rs`), xác minh trong `ui_raster_web_context_menu.png`. |
| Zoom theo từng domain | **Đã triển khai** | `SiteZoomStore` (`user_data_extra.rs`), `Ctrl++`/`Ctrl+-`/`Ctrl+0`/`Ctrl+Wheel`, tự động tải khi đổi tab/điều hướng. |
| Session Restore V2 | **Đã triển khai** | `SessionSnapshot` V2 lưu `urls`, `pinned`, `group_ids`, `active_index` (tương thích ngược V1; tắt tuyệt đối ở `--private`). |
| View Source (`Ctrl+U`) & Save Page (`Ctrl+S`) | **Đã triển khai** | Gắn vào `chrome_key` (`window_ui.rs`) và menu chuột phải. |
| New Window (`Ctrl+N`) / Private Window (`Ctrl+Shift+N`) | **Đã triển khai** | Khởi chạy tiến trình GUI sạch có/không `--private`, huy hiệu `Private` trên thanh tab, `0` ghi đĩa ở chế độ riêng tư. |

## 2. Bookmarks V2, History, Downloads & Kho dữ liệu mới

- **`SearchEngine::Brave`:** Bổ sung `https://search.brave.com/search?q=` cùng `DuckDuckGo`, `Google`, `Bing`, `Startpage`.
- **`BookmarksStore` V2 + `chrome/bookmarks_html.rs`:** Hỗ trợ thư mục, sửa/chuyển thư mục, tương thích ngược V1. **Import/Export Netscape Bookmark HTML** zero-regex tương thích Brave/Chrome/Firefox, chặn scheme nguy hiểm (`javascript:` bị từ chối). Đã gắn `ImportBookmarksHtml` / `ExportBookmarksHtml` trong menu `Bookmarks`.
- **`HistoryStore`:** Thêm `remove_at`, `purge_since(cutoff_epoch_ms)` và `group_by_day` (`Today`, `Yesterday`, `Last 7 days`, `Older`).
- **5 kho dữ liệu mới (`user_data_extra.rs`, ghi nguyên tử `.tmp` + rename, `0` ghi đĩa khi `private_mode == true`):**
  - `ReadingListStore` (thêm/xóa/đánh dấu đã đọc)
  - `TopSitesStore` (Speed Dial tùy biến)
  - `SiteZoomStore` (zoom theo domain)
  - `SitePermissionsStore` (`Popups`, `Notifications`, `Clipboard`, `Autoplay`, `Geolocation`; mặc định an toàn `Deny`/`Ask`)
  - `ShieldsLifetimeStats` (tổng request bị chặn, ước tính bytes & thời gian tiết kiệm)

## 3. Helix Shields & Quyền riêng tư nâng cao (`crates/helix-adblock` + `servo-net-0.9.0`)

- **`ShieldsLevel`:** `Off` / `Standard` / `Aggressive` theo domain.
- **HTTPS-Only Upgrade (`upgrade_to_https_if_eligible`):** Zero-regex, tự nâng `http://` công cộng lên `https://`, **miễn trừ** `localhost`, `127.0.0.1`, `[::1]`, IP RFC1918 (`10.x`, `172.16-31.x`, `192.168.x`), `.local`, `file://`, `about:`, `helix://`.
- **Tracking-Parameter Stripping (`strip_tracking_parameters`):** Zero-regex, gỡ `fbclid`, `gclid`, `gclsrc`, `dclid`, `yclid`, `mc_eid`, `mc_cid`, `msclkid`, `igshid`, `twclid`, `ttclid`, `utm_*`... mà vẫn giữ nguyên tham số thật và `#fragment`.
- **Block Third-Party Cookies & Cross-Origin Referrer Trimming (`patches/servo-net-0.9.0/http_loader.rs`):** Điều khiển bằng atomic flags runtime đồng bộ qua `servo_net::http_loader::{set_block_third_party_cookies, set_trim_cross_origin_referrer}` (không đụng format các dòng chưa sửa; `patches/servo-net-0.9.0.diff` UTF-8).
- **Per-site Block Scripts:** Chặn `HelixResourceType::Script` cho domain được cấu hình (`"helix-block-scripts"`).
- **ABPVN (bộ lọc tiếng Việt) & `custom_filters.txt`:** Gói `ABPVN_CORE_RULES` tích hợp sẵn, bật/tắt sống (`set_abpvn_enabled` recompile ngay engine); `save_custom_rules` kiểm tra hợp lệ, ghi nguyên tử (bỏ qua ở `--private`) và recompile ngay.
- **Live HTTPS `ListFetcher`:** Gắn vào `HelixShieldsService::set_fetcher(...)` trong `engine.rs` tái sử dụng trực tiếp `helix_network::build_default_tls_config()` + `http_fetch_with_options(...)` (xác thực chứng chỉ TLS đầy đủ, timeout, giới hạn dung lượng, **0 dependency mới**).
- **Clear Browsing Data (`Ctrl+Shift+Del`):** `ClearTimeRange` (`1h`, `24h`, `7d`, `All time`), `ClearDataOptions`, xóa lịch sử/danh sách tải và gọi `servo.network_manager().clear_cache()`. *Ghi nhận trung thực:* xóa cookie/storage theo mốc thời gian chi tiết chưa được Servo `0.9.0` expose API riêng.

## 4. Sidebar, New Tab Page tùy biến & Settings

- **Sidebar (`chrome/sidebar.rs`, `Ctrl+Shift+E`):** Thanh trượt 5 tab thật: **Bookmarks**, **History**, **Downloads**, **Reading List**, **Shields Stats** (hiển thị ảnh [`ui_raster_sidebar_bookmarks.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/ui/ui_raster_sidebar_bookmarks.png) và [`ui_raster_ntp_dark_and_sidebar_shields.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/ui/ui_raster_ntp_dark_and_sidebar_shields.png)).
- **NTP (`chrome/ntp.rs` & `surface.rs`):** Đồng hồ, thống kê Shields, banner chế độ riêng tư (xem ảnh live GPU [`gui_ntp_default.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/ui/gui_ntp_default.png)), thanh tìm kiếm nhanh, Speed Dial. *Đã sửa sau kiểm toán (`MEDIUM #1`):* sửa nhãn pill NTP dark thành `"Session blocked: 42 · This site: 7 · Rules: 129"` khớp đúng với Sidebar và toolbar badge.
- **Settings (`chrome/panels.rs` & `chrome/settings_panel.rs`):** Tích hợp Brave Search, giao diện Dark/Light/System, Startup, Memory Saver toggle, các nút bật/tắt Privacy & ABPVN, Clear Browsing Data, và bảng tham chiếu `KEYBOARD_SHORTCUTS` (21 phím tắt).
