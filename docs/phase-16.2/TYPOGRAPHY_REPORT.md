# Báo cáo Typography & Hiển thị Chữ Tiếng Việt (`TYPOGRAPHY_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46`
- **Ngày lập:** `2026-12-26`
- **Mã nguồn & Bằng chứng:**
  - [design.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/chrome/design.rs) (`1,220` dòng, `41,560 B`)
  - [engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs) (`build_servo_preferences()`)
  - [test_results_full.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_full.txt) & [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)
  - [ime_web_input.png](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/screenshots/interactive/ime_web_input.png) (`426,570 B`)

---

## 1. Kiến trúc Typography hai tầng

Helix tách biệt hoàn toàn đường vẽ chữ giao diện trình duyệt và nội dung web để không rò phông chữ/CSS của Helix vào DOM của trang web:

1. **Giao diện Helix Purple (`src/chrome/design.rs`):**
   - Dùng `skrifa 0.49.0` + `tiny-skia 0.12.0` + phông hệ thống Windows (`Segoe UI Variable` / fallback).
   - Hình học tính theo DIP, metrics tuyến tính, hinting glyph outline theo đúng hệ số scale DPI của màn hình.
   - Bổ sung trong Phase 16.2 (`+197` dòng chỉnh sửa `chrome/design.rs`): sRGB gamma blending và baseline snapping cho văn bản sắc nét hơn ở cả theme `DARK` (`bg #15141b`, `text #f6f5fb`, `accent #b194ff`) và `LIGHT` (`bg #ebeaf2`, `text #211e30`, `accent #6535cd`).
2. **Nội dung web (Servo `0.9.0`):**
   - Dùng DirectWrite (`dwrote 0.11.5`) + `harfrust` shaping + WebRender (`enable_aa = true`, `enable_subpixel_aa = true`).
   - **Thay đổi Phase 16.2:** Bật `layout_css_font_variations_enabled = true` trong `build_servo_preferences()` (trước đó mặc định `false` ở `servo-config-0.9.0/prefs.rs:596`), mở khóa variable fonts (`truetype-variations`, `opentype-variations`, `woff-variations`, `woff2-variations`) qua `DWRITE_FONT_AXIS_VALUE`.

---

## 2. Kết quả kiểm thử tự động

| Bộ test | Ca kiểm thử | Kết quả |
|---|---|---|
| `helix-servo-shell --lib` | `chrome::design::tests::chrome_foreground_contrast` | **`ok`** |
| `helix-servo-shell --lib` | `chrome::design::tests::windows_ui_font_order_and_advances` | **`ok`** |
| `helix-servo-shell --lib` | `chrome::design::tests::labels_are_clipped_and_proportional_at_monitor_scales` | **`ok`** |
| `helix-servo-shell --lib` | `chrome::design::tests::icon_masks_have_coverage` | **`ok`** |
| `phase16_2_scroll_typo` | `typography_srgb_gamma_blend_and_baseline_snapping` | **`ok`** |
| `phase16_2_scroll_typo` | `typography_vietnamese_nfc_and_nfd_render_across_dpi_and_themes` | **`ok`** |

---

## 3. Xác minh trực quan trên ảnh chụp thực tế

- **`ime_web_input.png` (`426,570 B`, `DPR=1.25`, `exit=0`):**
  - Tiêu đề trang (`Trình duyệt Helix — Kiểm thử Phase 16.2`), dòng mẫu `12px: Ă ă Â â Đ đ Ê ê Ô ô Ơ ơ Ư ư — sắc huyền hỏi ngã nặng ...`, chữ `Bold 700 / Italic`, và nội dung trong thẻ `<input>` (`"xin chào tiếng Việt Nguyễn Văn A"`) hiển thị rõ ràng, cân bằng dấu kép (như `ể`, `ệ`, `ễ`, `ắ`, `ồ`, `ư`), không cắt nét hay chồng dấu.
- **Website thực tế (`docs/phase-16.2/screenshots/compat/`):**
  - `google.png`: tiếng Việt (`Đăng nhập`, `Chế độ AI`, `Việt Nam`, `Quyền riêng tư`) và emoji sắc nét.
  - `microsoft.png`: hero tiếng Việt (`Được thiết kế cho cuộc sống hôm nay và mai sau`, `Hỗ trợ`) hiển thị sắc nét.
  - `discord.png`, `wikipedia.png`, `bbc.png`, `amazon.png`: phân cấp serif/sans-serif và web fonts hiển thị tốt.

---

## 4. Hạn chế còn mở

- **BiDi / Shaping phức tạp & emoji màu trên Chrome UI:** Bộ vẽ UI `skrifa` + `tiny-skia` nội bộ chưa hỗ trợ đầy đủ văn bản hai chiều (BiDi) hay emoji màu COLRv1 cho thanh địa chỉ/tab; nội dung web đi qua `harfrust`/DirectWrite của Servo.
- **ClearType / synthetic italic trên Servo `0.9.0`:** `servo-fonts-0.9.0/platform/windows/font.rs:296-306` chỉ đặt `FontInstanceFlags::SUBPIXEL_POSITION` (và `SYNTHETIC_BOLD` khi cần), chưa hỗ trợ synthetic italic (`TODO #39637`) hay tùy biến gamma/contrast ClearType trực tiếp từ hệ thống Windows.
- **Biểu tượng CSS `mask-image`/SVG trên một số trang:** `mdn.png` có ô vuông trắng cạnh mục nav (`HTML`, `CSS`, `JavaScript`, `Search`, `Theme`, `English (US)`), và `wikipedia.png` có vài ô vuông icon tối nhỏ (xem [WEB_COMPATIBILITY_MATRIX.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/WEB_COMPATIBILITY_MATRIX.md)).
