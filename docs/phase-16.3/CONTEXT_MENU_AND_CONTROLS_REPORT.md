# BÁO CÁO CHUỘT PHẢI, `EmbedderControl` & ĐỒNG BỘ CLIPBOARD — PHASE 16.3

- **Commit:** `7ad2141` (Milestone 4 — Workstream 4)
- **Tệp chính:** `crates/helix-servo-shell/src/chrome/context_menu.rs`, `src/engine.rs`, `src/window.rs`, `src/window_ui.rs`, `src/chrome/devtools.rs`, `src/chrome/surface.rs`, `src/tabs.rs`, `src/types.rs`
- **Test tự động:** `tests/phase16_3_controls_and_context_menu.rs` (**6/6 PASS**), `tests/phase16_2_ime_input.rs` (**8/8 PASS**)
- **Ràng buộc an toàn:** `#![forbid(unsafe_code)]`, 0 `transmute`, 0 production `.unwrap()`

## 1. Hệ thống Context Menu Helix Purple (`chrome/context_menu.rs`)

- **Menu trang web (`ContextMenuKind::Web`):** Tự xây dựng mục theo ngữ cảnh hit-test (`is_link`, `is_image`, `has_selection`, `is_editable`, `can_go_back`, `can_go_forward`):
  - *Trang web:* Back (`Alt+Left`), Forward (`Alt+Right`), Reload (`Ctrl+R`), Save as... (`Ctrl+S`), View page source (`Ctrl+U`), Inspect element (`F12` — mở DevTools tab `Elements` và chạy `DevToolsState::build_snapshot_js()` qua `shell.evaluate_js_async`).
  - *Liên kết (`<a>`):* Open link in new tab (nền), Open link in private tab (mở cửa sổ `--private` thực thụ qua `Command::new(exe).arg("--private").arg(&url).spawn()`), Copy link address.
  - *Hình ảnh (`<img>`):* Open image in new tab, Copy image address, Save image as... (đi qua `downloads.rs`).
  - *Văn bản / ô nhập liệu:* Cut (`Ctrl+X`), Copy (`Ctrl+C`), Paste (`Ctrl+V`), Select all (`Ctrl+A`), `Search <tên công cụ tìm kiếm> for "..."`.
- **Menu thanh địa chỉ (`ContextMenuKind::AddressBar`):** Cut, Copy, Paste, Paste and go, Select all (tự bật/tắt theo trạng thái có text và có clipboard).
- **Menu Tab (`ContextMenuKind::Tab`):** Reload tab, Duplicate tab, Pin/Unpin tab, Mute/Unmute tab, Add to new group / Remove from group, Close tab, Close other tabs, Close tabs to the right, Reopen closed tab (`Ctrl+Shift+T`).
- **Tương tác & chống tràn:** Phím mũi tên `Up`/`Down` (tự bỏ qua mục bị vô hiệu hóa), `Enter`, `Esc`, và hàm `bounds(win_w, win_h)` luôn clamp vào trong viewport (lề tối thiểu `6 px`).

## 2. Triển khai đầy đủ `WebViewDelegate::show_embedder_control` & `hide_embedder_control`

- **`EmbedderControl::ContextMenu`:** Mở menu Helix Purple và gửi `ContextMenuAction` / `dismiss_context_menu` tương ứng.
- **`EmbedderControl::SelectElement`:** Dropdown native `SelectDropdownState` hỗ trợ `<optgroup>` header (không chọn được, thụt lề `<option>`), tự lật lên trên khi gần cạnh dưới cửa sổ, phím `Up`/`Down`/`Enter`/`Esc`.
- **`EmbedderControl::SimpleDialog`:** Hộp thoại modal `SimpleDialogState` cho `alert()`, `confirm()`, `prompt()` **luôn ghim rõ origin của trang web** (ví dụ `https://example.com says:`) và giới hạn độ dài để chống giả mạo UI trình duyệt.
- **`EmbedderControl::FilePicker`:** Mở hộp thoại Windows native `helix_sandbox::open_file_picker_dialog(title, filters, multiple)` trên luồng nền riêng (`helix-file-picker`), gửi kết quả qua `file_picker_rx`, đánh thức event loop bằng `wake_cb` (không treo UI thread). Thư mục (`select_directory`) được dismiss an toàn và ghi nhận trung thực là chưa mở `IFileOpenDialog` folder picker.
- **`EmbedderControl::ColorPicker`:** Bộ chọn màu 24 ô swatch (`COLOR_SWATCHES`) kèm mã hex `#RRGGBB`.
- **`EmbedderControl::Tooltip`:** Tooltip nổi `WebTooltipState` cho thuộc tính HTML `title="..."`.
- **Bảo vệ IME & đóng an toàn:** Khóa `active_ime_control_id` ngăn `hide_embedder_control` của control không phải IME làm mất phiên gõ tiếng Việt. Hàm `dismiss_all_embedder_controls()` gửi tín hiệu dismiss/cancel về Servo khi chuyển tab hoặc đóng tab để không control nào bị treo.

## 3. Đồng bộ Windows Clipboard

- Triển khai `HelixClipboardDelegate` sử dụng `clipboard-win` (`5.5.1`, BSL-1.0) gắn vào **cả hai** vị trí tạo `WebView` (`request_create_new` và `ensure_webview_for_tab`).
- Thêm `handle_chrome_clipboard_shortcut()` xử lý `Ctrl+C`/`Ctrl+X`/`Ctrl+V`/`Ctrl+Shift+V` cho **DevTools Console/Style**, **Find-in-Page Bar**, và **Address Bar**.

## 4. Ảnh kiểm chứng trực quan (`read_file`)

> Lưu ý trung thực: Các ảnh `ui_raster_*.png` dưới đây được render thực tế từ hàm `rasterize_chrome_rgba()` của Helix Chrome (tách biệt với ảnh live GPU window `gui_ntp_default.png` và `gui_github_live.png`).

- [`ui_raster_web_context_menu.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/ui/ui_raster_web_context_menu.png): Menu chuột phải Web đầy đủ (Link, Image, Edit, Search Brave Search, Back/Forward/Reload, Save/Source/Inspect), kèm Hover URL pill góc dưới trái, Tab Group bar tím và badge `M`.
- [`ui_raster_tab_context_menu.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/ui/ui_raster_tab_context_menu.png): Menu chuột phải Tab (Reload, Duplicate, Pin, Unmute, Remove from group, Close, Close others/right, Reopen closed).
- [`ui_raster_select_and_color_picker.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/ui/ui_raster_select_and_color_picker.png): `<select>` có `<optgroup>` (`Search Engines`) + bảng 24 màu `#7C3AED`.
- [`ui_raster_simple_dialog_prompt.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/ui/ui_raster_simple_dialog_prompt.png): Hộp thoại `prompt()` ghim origin `https://example.com says:`.
