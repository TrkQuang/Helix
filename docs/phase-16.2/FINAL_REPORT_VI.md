# Báo cáo Tổng kết Phase 16.2 (`FINAL_REPORT_VI`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Nền tảng trước Phase 16.2:** `e8b34d0` (Phase 16.1 — giao diện Helix Purple)
- **Mốc triển khai Phase 16.2:** `9139e46` (`main @ 36a9fd0` không thay đổi)
- **Ngày hoàn tất bộ tài liệu:** `2026-12-26`
- **Phạm vi đóng gói:** `dist/` **không** được đóng gói lại theo quy tắc; `bottles/` giữ nguyên (`7` tệp, `BOTTLES_LEAKED=0`).

---

## 1. Tóm tắt thành tựu nổi bật

1. **Hỗ trợ tiếng Việt đầu-cuối (IME + `VK_PACKET` + `CompositionEvent` + Typography):**
   - Bổ sung [ime.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/ime.rs) (`668` dòng, `#![forbid(unsafe_code)]`) giải quyết bất biến chống chèn lặp của Servo `0.9.0`.
   - Vá `winit-0.30.13.diff` (`208` dòng) thêm `VK_PACKET`, orphan `WM_CHAR` (kèm ghép cặp UTF-16 surrogate cho emoji/non-BMP), và `WM_UNICHAR`.
   - Bật `dom_composition_event_enabled = true` và `layout_css_font_variations_enabled = true`.
   - `phase16_2_ime_input` đạt **`8/8 PASS` (`0.00s`)**; ảnh `ime_web_input.png` (`426,570 B`) xác nhận văn bản tiếng Việt trên trang & trong HTML `<input>` (`"xin chào tiếng Việt Nguyễn Văn A"`) sắc nét, không mất/lặp ký tự.
2. **Đột phá Media `1080p` (`180s` seek-loop soak, `59` vòng lặp):**
   - Khung bị bỏ: **`0 / 5,220` (`0.00%`)** (so với Phase 16: `3,369 / 5,250`, `64.2%`).
   - `p95_drift_ms`: **`25.6 ms`** (so với `956.1 ms`, giảm `37.3×`); `max_drift_ms`: **`66.0 ms`** (so với `1,037.3 ms`); `drift_slope = -0.005 ms/s`; `underruns = 6` (vs `8`); `end_priv_mb = 215.23 MB` (vs `223.73 MB`); `hw_decode = true`; `errors = 0`.
3. **Năng lực mới không phình phụ thuộc (`helix-servo.exe = 123,288,064 B`, `+4.65 MiB` / `+4,870,656 B` vs Shields):**
   - Bật `servo/brotli-compression-stream` (`brotli 9.1.6` sẵn có) và `servo/devtools` (bind `127.0.0.1`, mặc định tắt).
   - Triển khai [downloads.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/downloads.rs) (`1,986` dòng, HTTP/1.1 + HTTPS streaming dùng lại `rustls 0.23` `aws-lc-rs`, pause/resume `206 Range`, sanitize, `--private` 0 ghi đĩa).
   - Hoàn thiện toàn màn hình **`F11` thực sự** (`0 px` chrome strip, `innerH=864` ở `1080p @ 1.25×`, khôi phục `677`).
   - Hoàn thiện chuyển đổi cuộn bánh xe chuột theo DPI & Windows `SPI_GETWHEELSCROLLLINES` (`108 CSS px/nấc`).
   - `RELEASE_BUILD_EXIT=0`, `FORBIDDEN_DLL_HITS=0` (chỉ `imm32.dll` + DLL hệ thống).
4. **Kiểm thử tự động:** `helix-sandbox 8/8`, `helix-adblock 14/14`, `helix-media 9/9 + 6/6`, `helix-servo-shell --lib 27/27`, và **17/17 bộ integration test** (`15/17` pass ngay lần đầu + `origin_isolation_sop 4/4` và `phase16_shields_integration 4/4` pass khi chạy lại trực tiếp sau 1 lần timing flake dưới tải).

---

## 2. Đánh giá trung thực các Cổng Chất lượng (Gates A–G)

| Gate | Nội dung | Trạng thái trung thực | Bằng chứng & Lý do chính xác |
|---|---|---|---|
| **Gate A** | Tiếng Việt IME (`Telex`/`VNI`/`TSF`/`VK_PACKET`, không lặp/mất dấu) | **`PARTIAL`** | Máy trạng thái IME, `VK_PACKET`, orphan `WM_CHAR`, `8/8` integration, `3/3` unit và ảnh `ime_web_input.png` đều `PASS`. **Tuy nhiên:** bộ gõ desktop vật lý bên thứ ba (**UniKey / EVKey**) và `ime_address.png` (`SHOT=0B`) là **`NOT_TESTED`**. |
| **Gate B** | Đường ống đầu vào, Cuộn chuột DPI & Scrollbar overlay | **`PARTIAL`** | Input routing, phím tắt, cuộn bánh xe chuột (`SY=324` sau 3 nấc = `108 CSS px/nấc`, `SY=432` sau 4 nấc) và `phase16_2_scroll_typo 9/9` đều `PASS`. **Khuyết tật thật:** dải **scrollbar dọc KHÔNG hiển thị** trong chế độ GPU (`scroll_typo.png`) do `window.rs:1647-1663` gọi `gpu.present_frame()` (swap buffer) trước `blit_framebuffer` và thiếu alpha blending. |
| **Gate C** | Typography sRGB, Variable Fonts & Tiếng Việt đa cỡ chữ | **`PASS`** | Bật `layout_css_font_variations_enabled = true`, `2/2` test typography (`NFC`/`NFD`, sRGB blend, baseline snap), `4/4` test `chrome::design`, xác minh trực quan rõ nét trên `ime_web_input.png`, `google.png`, `microsoft.png`. *(Còn ghi chú nhỏ: chưa hỗ trợ BiDi/COLRv1 trên Chrome UI, CSS `mask-image`/SVG ô vuông trắng trên `mdn.png`.)* |
| **Gate D** | Tương thích Web 12 trang & YouTube / Media `1080p` | **`PARTIAL` / `BLOCKED_BY_UPSTREAM`** | Media `1080p` soak **`PASS`** (`dropped = 0/5,220`, `p95_drift_ms = 25.6 ms`). 12 trang thực tế (`exit=0`, `BOTTLES_LEAKED=0`): phân loại trực quan **`4 PASS / 5 PARTIAL / 1 BLOCKED_BY_UPSTREAM (YouTube MSE/EME) / 2 BLOCKED_BY_AUTH`**. Raw runner log ghi `12/12 incomplete_status_unknown` do `--auto-close-ms 3500`. |
| **Gate E** | DevTools `F12`, Downloads streaming & Fullscreen `F11` | **`PARTIAL`** | `F11` Fullscreen **`PASS`** (`fullscreen_f11.png`: `0 px` chrome, `innerH=864`, restore `677`). Downloads streaming **`PASS`** (`7/7` ca test + security sanitization, 1 cảnh báo `dead_code` nhỏ `src/downloads.rs:1116`). **Khuyết tật thật trên DevTools GPU:** `innerH` co đúng `677 → 417`, nhưng **drawer DevTools KHÔNG hiển thị** trên `devtools_f12.png` do `window.rs:1647-1663` bỏ quên `devtools_h_px` và gọi `present()` trước `blit_chrome_subrect`. |
| **Gate F** | Hiệu năng & So sánh công bằng Brave Stable (`A–M`) | **`PARTIAL`** | Thắng Brave trên `C:10_blank` (`-91.0 MiB` Priv / `-267.2 MiB` WS), `F:js_heavy`, `G:long_scroll`, `H:youtube_720p_local`. **Hồi quy bộ nhớ thật:** Helix cao hơn Brave về Private Bytes trên `D:5_real_sites` (`1,546,608,640 B` vs `1,162,375,168 B`, **`+366.4 MiB`**) và `E:10_real_sites` (`3,291,553,792 B` vs `1,753,665,536 B`, **`+1,466.6 MiB`**). `L:devtools_open`, `M:vietnamese_ime`, và soak `>180s` = **`NOT_TESTED`**. |
| **Gate G** | Bảo mật, Cô lập `bottles/`, Build & Kiểm toán độc lập | **`CONDITIONAL PASS`** | `helix-sandbox 8/8`, `phase16_security_regression 8/8`, `media_hardening_security 4/4`, `sandbox_crash_recovery 1/1`, `FORBIDDEN_DLL_HITS=0`, `BOTTLES_LEAKED=0`. `p16_2-auditor` kết luận **`CONDITIONAL PASS`** (cần đóng lỗi nối chuỗi `.replace()` tại `devtools.rs:1338-1359`, backlog `MEDIUM` từ Phase 16; `PID 3024`/`19324` đã tự thoát, chỉ còn cửa sổ tương tác `PID 15528`+`9456` do người dùng mở lúc `00:14:02` được giữ nguyên). |

---

## 3. Lộ trình khắc phục ưu tiên Phase 16.3

1. **P0 — Sửa thứ tự GPU present & blit (`window.rs:298-360,1647-1723`):** Truyền `devtools_h_px` vào `gpu.present_frame()` để cắt đúng vùng nội dung web, và vẽ cả **DevTools drawer** lẫn **alpha-blended overlay scrollbar** (bao gồm kiểm tra/vẽ `ScrollbarAxis::Horizontal` nếu bật) TRƯỚC `window_rc.present()`.
2. **P0 — Điều tra hồi quy Private Bytes trên `D:5_real_sites` (`+366.4 MiB`) & `E:10_real_sites` (`+1,466.6 MiB`):** Profiler heap/DOM/WebRender/SpiderMonkey trên các tab web thực tế nền.
3. **P0/P1 — Sửa lỗi nối chuỗi `.replace()` trong DevTools (`chrome/devtools.rs:1338-1359`):** Chuyển `build_snapshot_js`/`build_inspect_js`/`build_set_style_js` sang thay thế placeholder một lượt (single-pass) để tránh phá vỡ cú pháp JS / tiêm nội dung vào `eval` khi selector chứa `__PROP__` hoặc `__VALUE__`.
4. **P1 — Hoàn thiện QA:** Kiểm thử thủ công **UniKey/EVKey vật lý**, sửa `--auto-close-ms`/status parser của runner 12-site, sửa `screenshot_bytes: 0` trong `interactive_qa.json`, chụp lại `ime_address.png` & `fullscreen_restored.png`, lưu log riêng cho các lần chạy lại/`helix-sandbox`/`helix-adblock`, chạy benchmark `L`/`M` và soak `>180s`.
5. **P1 — Dọn kỹ thuật & các mục `LOW` kiểm toán:** Ghi MotW `:Zone.Identifier` trước khi rename và xử lý lỗi ADS (`downloads.rs:1357-1358,1093-1102`), không ghi đè khi vượt `MAX_CONFLICT_INDEX=9_999` (`downloads.rs:958-977`), mask `wparam as u32 & 0xFFFF` (`winit-0.30.13.diff`, `event_loop.rs:1630`), sửa 1 cảnh báo `dead_code` (`src/downloads.rs:1116`), 2 cảnh báo deprecation `rustls` (`patches/servo-net-0.9.0/connector.rs:381,509`), và đóng các mục `MEDIUM` bảo mật Phase 16 trước khi đóng gói lại `dist/`.

---

## 4. Danh mục 16 Báo cáo Phase 16.2 (`docs/phase-16.2/`)

1. [INITIAL_ARCHITECTURE_AUDIT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/INITIAL_ARCHITECTURE_AUDIT.md)
2. [TECHNOLOGY_SELECTION.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/TECHNOLOGY_SELECTION.md)
3. [SERVO_UPSTREAM_INTEGRATION.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SERVO_UPSTREAM_INTEGRATION.md)
4. [VIETNAMESE_IME_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/VIETNAMESE_IME_REPORT.md)
5. [INPUT_PIPELINE_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/INPUT_PIPELINE_REPORT.md)
6. [SCROLLING_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SCROLLING_REPORT.md)
7. [TYPOGRAPHY_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/TYPOGRAPHY_REPORT.md)
8. [WEB_COMPATIBILITY_MATRIX.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/WEB_COMPATIBILITY_MATRIX.md)
9. [YOUTUBE_MEDIA_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/YOUTUBE_MEDIA_REPORT.md)
10. [DEVTOOLS_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/DEVTOOLS_REPORT.md)
11. [DOWNLOADS_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/DOWNLOADS_REPORT.md)
12. [FULLSCREEN_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/FULLSCREEN_REPORT.md)
13. [PERFORMANCE_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/PERFORMANCE_REPORT.md)
14. [SECURITY_REGRESSION.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SECURITY_REGRESSION.md)
15. [TEST_RESULTS.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/TEST_RESULTS.md)
16. [FINAL_REPORT_VI.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/FINAL_REPORT_VI.md)

---

## Kiểm toán độc lập (`p16_2-auditor`)

- **Phán quyết kiểm toán Phase 16.2:** **`CONDITIONAL PASS`** (kiểm toán chỉ đọc `e8b34d0..9139e46`, đối chiếu 16 báo cáo tiếng Việt với `docs/phase-16.2/data/*`; chi tiết đầy đủ tại [SECURITY_REGRESSION.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SECURITY_REGRESSION.md)).
- **Tổng hợp Gates A–G:** `A PARTIAL` | `B PARTIAL` | `C PASS` | `D PARTIAL / BLOCKED_BY_UPSTREAM` | `E PARTIAL` | `F PARTIAL` | `G CONDITIONAL PASS`.
- **Phát hiện chính:** `2 HIGH` đã công khai (`window.rs:298-360,1647-1723`, hồi quy RAM `D`/`E`); `2 MEDIUM` (`devtools.rs:1338-1359` chuỗi `.replace()` có thể gây injection trong JS `eval` ngữ cảnh trang; `2` tiến trình `helix-servo.exe` PID `3024`/`19324` đang chạy lúc kiểm toán — đã tự thoát khi kiểm tra lại; cửa sổ tương tác `PID 15528`+`9456` do người dùng mở lúc `00:14:02` được giữ nguyên); `4 LOW` (MotW sau rename, fallback ghi đè `MAX_CONFLICT_INDEX=9_999`, `wparam as u32` chưa mask `& 0xFFFF`, và 3 chi tiết tài liệu/log); `INFO` (1 `dead_code`, 2 deprecation `rustls`, backlog `MEDIUM` Phase 16).
- **Khuyến nghị phát hành:** **Chỉ phát hành `Internal Preview` — KHÔNG phát hành `Public Beta / GA`** cho đến khi đóng lỗi P0 GPU present/blit ordering, hồi quy RAM `D`/`E`, sửa `devtools.rs` single-pass placeholder replacement, kiểm thử vật lý UniKey/EVKey, soak `>180s`, và các mục `MEDIUM` còn mở từ Phase 16.
