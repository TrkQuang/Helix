# Báo cáo Đường ống Đầu vào (`INPUT_PIPELINE_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46`
- **Ngày lập:** `2026-12-26`
- **Mã nguồn liên quan:**
  - [input.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/input.rs) (`11,609 B`)
  - [ime.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/ime.rs) (`23,485 B`)
  - [window.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs) (`133,247 B`)
  - [winit-0.30.13.diff](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/patches/winit-0.30.13.diff) (`208` dòng)

---

## 1. Phân tách chặt chẽ Chrome UI và Web Content

`src/input.rs` định nghĩa ranh giới định tuyến nghiêm ngặt giữa giao diện trình duyệt Helix (`FocusTarget::BrowserChrome`) và tài liệu web Servo (`FocusTarget::WebContent`):

- **Phím tắt trình duyệt (`BrowserShortcut`):** Được chặn trước khi nội dung web thấy phím (`match_browser_shortcut`):
  - Tab & Điều hướng: `Ctrl+T` (`NewTab`), `Ctrl+W` (`CloseTab`), `Ctrl+Shift+T` (`RestoreClosedTab`), `Ctrl+Tab` / `Ctrl+Shift+Tab` (`NextTab`/`PrevTab`), `Ctrl+1..9` (`SelectTabNumber`), `Ctrl+L` / `Alt+D` (`FocusAddressBar`), `Alt+ArrowLeft` / `Alt+ArrowRight` (`Back`/`Forward`), `F5` / `Ctrl+R` (`Reload`), `Escape` (`Escape`).
  - Giao diện & Công cụ: `Ctrl+D` (`ToggleBookmark`), `Ctrl+Shift+B` (`ToggleBookmarksBar`), `Ctrl++`/`=` (`ZoomIn`), `Ctrl+-` (`ZoomOut`), `Ctrl+0` (`ResetZoom`), `Ctrl+F` (`FindInPage`), `F11` (`ToggleFullscreen`), `Alt+S` (`ToggleShieldsPanel`), **`F12` / `Ctrl+Shift+I` (`ToggleDevTools` — mới Phase 16.2)**.
- **Con trỏ (`PointerRoute`):** Tọa độ chuột trên vùng chrome/overlay/sidebar/DevTools drawer được chặn ở `PointerRoute::Chrome`; tọa độ trong vùng trang web được chuyển thành tọa độ cục bộ viewport `PointerRoute::WebContent { local_x, local_y }`.
- **IME (`ImeFocusKind`):** Tách biệt hoàn toàn vùng composition của `AddressBar`, `FindBar`, `DevToolsConsole` khỏi `WebContent`. Khi chuyển focus hoặc đổi tab, composition đang mở bị hủy an toàn để không rò chuỗi tiền soạn thảo sang ô/tab khác.

---

## 2. Xử lý đầu vào Win32 cấp thấp (`winit-0.30.13.diff`)

Các sự kiện bàn phím và IME từ Windows đi qua lớp vá `winit-0.30.13`:
1. **`VK_PACKET` (`SendInput(KEYEVENTF_UNICODE)`):** Giữ nguyên Unicode text và `PartialLogicalKey::TextOr(...)` ngay cả khi không đi qua tổ hợp phím chuẩn hoặc có cờ điều khiển.
2. **Orphan `WM_CHAR`:** Bắt ký tự gửi trực tiếp không có `WM_KEYDOWN` đi trước (thường gặp từ Windows Emoji Picker, TSF hoặc chế độ gửi ký tự của bộ gõ) nhưng khóa chặt bằng điều kiện `w.ime_allowed && w.ime_state == ImeState::Disabled` để tránh nhân đôi với `GCS_RESULTSTR`.
3. **UTF-16 Surrogate Pair & `WM_UNICHAR`:** Ghép đúng `high` (`0xD800..=0xDBFF`) + `low` (`0xDC00..=0xDFFF`) thành mã điểm non-BMP (emoji), và trả `TRUE` cho `UNICODE_NOCHAR`.
4. **`MouseWheel` (`LineDelta` / `PixelDelta`):** Chuyển đổi sang `WheelMode::DeltaPixel` dựa trên DPI và `SPI_GETWHEELSCROLLLINES` (xem chi tiết tại [SCROLLING_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SCROLLING_REPORT.md)).

---

## 3. Kiểm chứng tự động

Từ [test_results_full.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_full.txt) và [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt):

| Bộ test | Ca kiểm thử | Kết quả |
|---|---|---|
| `helix-servo-shell --lib` | `input::tests::address_bar_captures_typing_and_content_receives_when_focused` | **`ok`** |
| `helix-servo-shell --lib` | `input::tests::pointer_translates_content_coords_and_shields_chrome_regions` | **`ok`** |
| `helix-servo-shell --lib` | `input::tests::shortcuts_never_leak_to_web_content` | **`ok`** |
| `phase16_native_ui` | `ctrl_k_and_ctrl_l_route_to_the_editor_and_escape_restores_the_url` | **`ok`** |
| `phase16_native_ui` | `toolbar_hits_stay_distinct_for_large_counts_zoom_and_compact_windows` | **`ok`** |
| `phase16_shields_ui` | `alt_s_routes_to_shields_panel_shortcut` | **`ok`** |
| `phase16_2_ime_input` | Toàn bộ 8 ca (IME/Telex/VNI/`VK_PACKET`/orphan `WM_CHAR`/cancel/switch) | **`8/8 ok`** (`0.00s`) |

---

## 4. Điểm lưu ý & Khuyết tật liên quan

- **Vật lý bên thứ ba:** UniKey/EVKey vật lý được ghi nhận là **`NOT_TESTED`**.
- **Định tuyến DevTools drawer trên GPU:** `F12` thay đổi đúng `innerH` (`677 → 417 CSS px`, đặt chỗ `260 CSS px`) nhưng hình ảnh drawer bị che trên đường GPU do thứ tự `present_frame()` tại `window.rs:1647-1663` (xem [DEVTOOLS_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/DEVTOOLS_REPORT.md)).
- **Cuộn overlay & thanh cuộn GPU:** Cuộn bánh xe chuột hoạt động chuẩn xác (`SY=324` / `SY=432`), tuy nhiên thanh cuộn overlay bên phải không hiển thị trên đường GPU cùng nguyên nhân thứ tự blit (xem [SCROLLING_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SCROLLING_REPORT.md)).
