# Báo cáo Cuộn Chuột & Thanh Cuộn (`SCROLLING_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46`
- **Ngày lập:** `2026-12-26`
- **Mã nguồn liên quan:**
  - [scrollbar.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/chrome/scrollbar.rs) (`1,031` dòng, `39,458 B`)
  - [window.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs#L1643-L1710)
  - [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)
  - [interactive_qa.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.txt) & [interactive_qa.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.json)
  - [scroll_typo.png](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/screenshots/interactive/scroll_typo.png) (`748,300 B`)

---

## 1. Hạn chế upstream Servo `0.9.0`

Kiểm tra mã nguồn upstream ghi nhận trực tiếp trong `src/chrome/scrollbar.rs:3-5`:
1. `servo-layout-0.9.0/flow/mod.rs:722` **không vẽ** thanh cuộn viewport.
2. `servo-paint-0.9.0/webview_renderer.rs:1202-1209` coi trực tiếp `WheelEvent::delta` là pixel thiết bị và **bỏ qua** `WheelMode::DeltaLine`.

Do đó, trước Phase 16.2 việc cuộn bánh xe chuột trên Windows vừa thiếu thanh cuộn trực quan, vừa lệch tốc độ cuộn theo DPI và `SPI_GETWHEELSCROLLLINES`.

---

## 2. Triển khai Phase 16.2 ([scrollbar.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/chrome/scrollbar.rs))

### 2.1. Chuyển đổi bánh xe chuột theo DPI & Windows `SPI_GETWHEELSCROLLLINES`
- Hằng số: `DEFAULT_WHEEL_SCROLL_LINES = 3`, `WHEEL_PAGESCROLL = u32::MAX`, `WHEEL_CSS_PX_PER_LINE = 36.0`, `PAGE_SCROLL_FACTOR = 0.875`.
- Với `LineDelta`: mỗi nấc mặc định cuộn `3 × 36.0 = 108 CSS px/nấc` (nhân hệ số DPI khi đổi sang `WheelMode::DeltaPixel`). Hỗ trợ cấu hình tùy chỉnh số dòng, giá trị `0`, và chế độ `WHEEL_PAGESCROLL`.
- Với `PixelDelta` (touchpad): đi thẳng qua `WheelMode::DeltaPixel`.
- Vì `helix-servo-shell` bật `#![forbid(unsafe_code)]`, lời gọi Win32 `SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, ...)` được đặt ở crate hạ tầng (`helix-sandbox` / `helix-core`) và truyền giá trị vào `compute_wheel_delta_px`.

### 2.2. Overlay scrollbar Helix Purple
- Truy vấn chỉ đọc qua `SCROLLBAR_QUERY_JS` (trả JSON gọn `{"sw","sh","cw","ch","sx","sy"}`, không mutate DOM) và parse bằng parser không thêm dependency.
- Kích thước thiết kế (CSS px):
  - Track nghỉ / hover: `8.0` / `12.0` (`STRIP_RESERVE_CSS = 14.0`).
  - Thumb nghỉ / hover: `4.0` / `8.0`, tối thiểu `MIN_THUMB_CSS = 28.0`.
- Hỗ trợ hit-test theo DPI, mở rộng khi hover, kéo thumb, và nhấn vùng track để nhảy trang (`PAGE_SCROLL_FACTOR = 0.875`).

---

## 3. Kết quả kiểm thử & Khuyết tật GPU đã xác minh

### 3.1. Kiểm thử đơn vị & tích hợp (`9/9 PASS`)
Từ [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt) (`phase16_2_scroll_typo`, `0.17s`):
- `wheel_delta_default_3_lines_across_dpi_scales` — `ok`
- `wheel_delta_custom_lines_zero_and_pagescroll` — `ok`
- `wheel_delta_touchpad_pixel_delta_passes_through` — `ok`
- `scrollbar_query_and_scroll_target_js_are_safe` — `ok`
- `scrollbar_metrics_from_json_valid_and_edge_cases` — `ok`
- `scrollbar_visibility_min_thumb_and_hover_expansion` — `ok`
- `scrollbar_drag_math_track_page_step_and_dpi_hit_test` — `ok`
*(2 ca typography cùng file được ghi nhận tại [TYPOGRAPHY_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/TYPOGRAPHY_REPORT.md).)*

### 3.2. Kiểm thử tương tác thực tế & **KHUYẾT TẬT THẬT**
- **Cuộn bánh xe chuột (`PASS`):**
  - Xác nhận trực quan trên `scroll_typo.png` (`748,300 B`, `exit=0`): **`SY=324`** sau 3 nấc cuộn (`3 × 108 = 324 CSS px`), khớp tuyệt đối với Windows `SPI_GETWHEELSCROLLLINES = 3` (`3 × 36 CSS px/nấc`).
  - `ime_address.png` (`interactive_qa.txt`) cũng xác nhận **`SY=432`** sau 4 nấc cuộn (`4 × 108 = 432 CSS px`).
  - Lưu ý trung thực độ lệch dữ liệu log: [interactive_qa.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.json) cho ca `scroll_typo.png` ghi `title_after_wheel: "SY=432|..."` và `title_final: "SY=108|..."` (`frames=98`, `init_ms=651.05`, `elapsed_ms=2828.86`, `private_B=332,791,808`), do script harness tiếp tục gửi sự kiện sau thời điểm chụp ảnh `scroll_typo.png` (`SY=324`).
- **Thanh cuộn overlay trên chế độ GPU (`DEFECT — PARTIAL`):**
  - **Quan sát trực quan:** Trong `scroll_typo.png`, dải thanh cuộn dọc **KHÔNG hiển thị** ở cạnh phải màn hình ở chế độ GPU (`gpu-wgl-d3d11`).
  - **Nguyên nhân gốc đã xác minh trong mã nguồn ([window.rs:1647-1710](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs#L1647-L1710)):**
    1. `gpu.present_frame(...)` gọi `self.window_rc.present()` (đã swap buffer ra màn hình) **TRƯỚC** khối `blit_framebuffer` dành cho `devtools` và `scrollbar_strip_buf`!
    2. Lệnh `gl::blit_framebuffer` không hỗ trợ alpha blending cho dải thanh cuộn trong suốt.
  - **Hướng khắc phục (Phase 16.3):** Đưa bước vẽ `scrollbar` và `devtools` (cùng `chrome_h_px` / `devtools_h_px`) vào **trước** `window_rc.present()` và dùng shader/alpha-blend quad hoặc ghép trực tiếp trong texture chrome thay vì `blit_framebuffer` sau khi swap.
- **Benchmark cuộn dài (`G:long_scroll`):** `frame_pacing_ms` / `dropped_frames` ghi nhận `null` (`N/A`) trong [bench_a_to_m.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/bench_a_to_m.json) do thiếu bộ kích cuộn HWND tự động trong script benchmark; bộ nhớ đạt `196,022,272 B` Priv / `131,497,984 B` WS (thấp hơn Brave `254,451,712 B` / `430,362,624 B`).
