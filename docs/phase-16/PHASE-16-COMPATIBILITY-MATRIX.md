# Ma trận Tương thích Web Phase 16 (`PHASE-16-COMPATIBILITY-MATRIX`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`)
- **Ngày tổng hợp:** `2026-12-26`
- **Nguồn dữ liệu gốc:**
  - [web_compat_results.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/web_compat_results.txt) & `web_compat_results.json`
  - [full_test_summary.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/full_test_summary.txt) (`phase16_web_compat`, `phase15_web_compat`, `web_platform_apis`, `wpt_compat`)
  - Kiểm tra trực quan 14 ảnh chụp màn hình trong `docs/phase-16/screenshots/web_compat/` (theo biên bản kiểm tra trực quan `#45` của Coordinator)
- **Tài liệu liên quan:** [PHASE-16-ARCHITECTURE.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-ARCHITECTURE.md), [PHASE-16-MEDIA-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-MEDIA-REPORT.md)

> **Quy tắc trung thực:** Không dùng JS shim giả, không vượt tường đăng nhập/CAPTCHA/anti-bot. Mọi kết quả web thực tế trình bày song song cả **phân loại script thô** lẫn **phân loại sau kiểm tra ảnh chụp trực quan**.

---

## 1. Tóm tắt kết quả tổng thể

| Hạng mục | Kết quả | Ghi chú |
|---|---|---|
| API nội bộ (`PHASE16_COMPAT_JSON`, 36 khóa) | **27 `PASS`/`true`**, **2 `FAIL`**, **1 `PENDING`**, **6 `UNSUPPORTED`** | Kết quả giống hệt ở cả chế độ `--private` (`PHASE16_COMPAT_JSON`) và thường (`PHASE16_COMPAT_NORMAL_JSON`). |
| 14 website thực tế — mã thoát tiến trình | **14/14 `exit=0`** | Đã sửa hoàn toàn lỗi `exit=-3` của PowerShell 5.1 `Start-Process` từ Phase 15 nhờ chuyển sang `System.Diagnostics.ProcessStartInfo`. |
| Rò rỉ `bottles/` & tiến trình sót | **`BOTTLES_LEAKED_SITES=0`**, **`LEFTOVER_HELIX=0`** | Cách ly hoàn toàn thông qua `Opts::config_dir` và `--user-data-dir` tạm. |
| 14 website — Phân loại script thô (`web_compat_results.txt`) | **4 `PASS` / 7 `PARTIAL` / 3 `BLOCKED_BY_AUTH` / 0 `BLOCKED_BY_UPSTREAM` / 0 `FAIL`** | Chỉ dựa trên `status`, `textLen`, `elems`, `png_B`, `console_err` và regex URL/title. |
| 14 website — Phân loại trực quan (`#45`) | **4 `PASS` / 6 `PARTIAL` / 1 `BLOCKED_BY_UPSTREAM` / 3 `BLOCKED_BY_AUTH` / 0 `FAIL`** | Đánh giá thực chất trên ảnh chụp màn hình `docs/phase-16/screenshots/web_compat/`. |

---

## 2. Kết quả chi tiết `PHASE16_COMPAT_JSON` (36 khóa API)

Nguồn: [full_test_summary.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/full_test_summary.txt) (`phase16_web_compat::phase16_web_compat_and_bottles_isolation` — `1/1 PASS`, `10.97s`).

| Nhóm | Khóa | Trạng thái | Phân tích kỹ thuật (`servo = "=0.9.0"`) |
|---|---|---|---|
| **HTML (7/7)** | `malformedRecovery` | `PASS` | Phục hồi cây HTML lỗi cú pháp tốt. |
| | `forms` | `PASS` | Form cơ bản hoạt động. |
| | `template` | `PASS` | `<template>` hỗ trợ đầy đủ. |
| | `customElements` | `PASS` | Custom Elements hoạt động. |
| | `shadowDom` | `PASS` | Shadow DOM hoạt động. |
| | `svg` | `PASS` | Inline SVG cơ bản hiển thị được (một số SVG/CSS mask phức tạp trên site thật vẫn còn khuyết). |
| | `canvas2d` | `PASS` | Canvas 2D hoạt động. |
| **CSS (8/10)** | `flexbox` | `PASS` | Layout Flexbox chính xác. |
| | `grid` | `PASS` | Layout CSS Grid chính xác. |
| | `sticky` | `PASS` | `position: sticky` hoạt động. |
| | `transforms` | `PASS` | CSS 2D transforms hoạt động. |
| | `animations` | `PASS` | CSS Animations hoạt động. |
| | `filter` | `PASS` | CSS `filter` hoạt động. |
| | `backdropFilter` | `PASS` | `layout_css_backdrop_filter_enabled: true`. |
| | `webkitTextFillColor` | `PASS` | **Mới bật Phase 16** (`layout_css_webkit_text_fill_color_enabled: true`). |
| | `hasSelector` | `UNSUPPORTED:SyntaxError` | Gated bởi `stylo-0.25.0/servo/selector_parser.rs:601-602` (`layout.css.has-selector.enabled`), chưa map trong `servo-config-0.9.0/prefs.rs`. |
| | `containerQueries` | `UNSUPPORTED:color=rgb(220, 38, 38)` | Đã bật pref `layout_css_container_queries_enabled: true` nhưng `servo-layout-0.9.0` chưa hoàn thiện tính toán kích thước container. |
| **JS (4/6)** | `intersectionObserver` | `PASS` | Kiểm chứng thêm bởi `wpt_compat` (`wpt_intersection_observer_behavior`). |
| | `resizeObserver` | `PASS` | Bật sẵn ở upstream `0.9.0`. |
| | `requestIdleCallback` | `UNSUPPORTED:missing` | Không tồn tại trong `servo-script-0.9.0`. |
| | `webAnimations` | `FAIL` | Đã bật `dom_web_animations_enabled: true` nhưng bài test Web Animations chưa đạt. |
| | `esModules` | `PASS` | ES Modules hoạt động. |
| | `dynamicImport` | `PASS` | `import()` động hoạt động. |
| **APIs (8/13)** | `secureContext` | `true` | `window.isSecureContext === true` trên origin cục bộ. |
| | `fetch` | `PASS` | Fetch API hoạt động. |
| | `streams` | `PASS` | Streams API hoạt động. |
| | `indexedDB` | `PASS` | Hoạt động ổn định **không rò rỉ `bottles/`** sau khi sửa `Opts::config_dir` (`e1ef184`). |
| | `broadcastChannel` | `PASS` | Bật sẵn và xác minh `PASS` ở Phase 16. |
| | `cacheApi` | `FAIL:TypeError:cache.put is not a function` | `servo-storage-0.9.0/cache_storage.rs` chỉ có `MemCacheStorageEngine` một phần, thiếu phương thức `cache.put`. |
| | `serviceWorker` | `PENDING` | Đã bật `dom_serviceworker_enabled: true`; promise đăng ký chưa hoàn tất trong cửa sổ thời gian probe. |
| | `webCrypto` | `UNSUPPORTED:no-crypto-subtle` | `dom_crypto_subtle_enabled` mặc định `true`, nhưng `Cargo.toml` chưa bật Cargo feature `servo/subtlecrypto` (~40 phụ thuộc mật mã bổ sung; giữ nguyên tắt theo `ADR-0049`). |
| | `webAssembly` | `PASS` | `js_wasm_enabled: true`. |
| | `localStorage` | `PASS` | Hoạt động đầy đủ, cô lập trong `--private`. |
| | `sessionStorage` | `PASS` | Hoạt động đầy đủ, cô lập trong `--private`. |
| | `webgl` | `UNSUPPORTED:no-webgl-context` | Gated bởi Cargo feature `servo/webgl` (`servo-0.9.0/Cargo.toml:128-135`), chưa bật. |
| | `mediaSource` | `UNSUPPORTED:missing` | `servo-script-0.9.0` không có `MediaSource`/`SourceBuffer` (chỉ có 1 TODO tại `htmlmediaelement.rs:1869`). |

Ghi chú bổ sung từ `web_platform_apis` (`3/3 PASS`) và `wpt_compat` (`4/4 PASS`):
- `SSE` (`SSE_OK`), `WebSocket` (`WS_ECHO`), `FileReader` (`FR_OK`), `CORS` (`noCorsBlocked=true`, `preflightText=PF_OK`), và cô lập `--private` (`hdr=NONE`, `doc=""`, `ls=null`) đều **PASS**.
- `crossOriginIsolated=false`, `hasSharedArrayBuffer=false` (COOP/COEP `COI` chưa bật).

---

## 3. Kiểm thử tương thích 14 website thực tế

Chế độ chạy: `helix-servo.exe -M --headless --private --user-data-dir <temp> --width 1280 --height 800 --timeout-ms 25000 --auto-close-ms 3500` (`LAUNCHER=System.Diagnostics.ProcessStartInfo`).

| # | Website | Script thô (`web_compat_results.txt`) | Kiểm tra trực quan (`#45`) | `exit` | `init_ms` / `elapsed_ms` | `private_B` (MiB) | `png_B` | `textLen` / `elems` | `err` | `shot` | Ghi chú trung thực |
|---:|---|---|---|---:|---:|---:|---:|---:|---:|---|---|
| 1 | `rust_book` | `PASS` | **`PASS`** | 0 | 448.08 / 3,998.89 | 285.25 | 350,142 | 4,906 / 610 | 0 | `servo_take_screenshot` | Hiển thị sạch, đầy đủ nội dung. |
| 2 | `wikipedia` | `PARTIAL` (`frame_ready_fallback`) | **`PASS`** | 0 | 512.41 / 24,063.98 | 319.64 | 416,157 | 76,967 / 9,979 | 0 | `frame_ready_fallback` | Nội dung đầy đủ (`28/28` ảnh), còn ô vuông nhỏ ở vài biểu tượng mask. |
| 3 | `bbc_news` | `PASS` | **`PASS`** | 0 | 5,058.35 / 18,316.06 | 315.86 | 556,485 | 7,753 / 1,356 | 0 | `servo_take_screenshot` | Trang tin hiển thị tốt (`25/42` ảnh đã tải trong thời gian chờ). |
| 4 | `microsoft` | `PARTIAL` (`textLen=28`) | **`PASS`** | 0 | 495.10 / 21,833.06 | 479.29 | 466,729 | 28 / 266 | 0 | `servo_take_screenshot` | Giao diện chính `vi-vn` rõ ràng; thao tác cuộn/thanh toán là `NOT_TESTED`. |
| 5 | `google_search` | `PASS` | **`PARTIAL`** | 0 | 561.96 / 4,100.85 | 253.45 | 77,452 | 253 / 500 | 0 | `servo_take_screenshot` | Script thô đánh giá `PASS`, nhưng ảnh chụp **thiếu logo SVG Google ở giữa**. |
| 6 | `discord` | `PASS` | **`PARTIAL`** | 0 | 456.73 / 23,462.93 | 684.48 | 634,030 | 2,135 / 1,051 | 0 | `servo_take_screenshot` | Trang marketing đẹp (`96/171` ảnh), nhưng **ứng dụng chat sau đăng nhập `BLOCKED_BY_AUTH`**. |
| 7 | `amazon` | `PARTIAL` (`textLen=0`) | **`PARTIAL`** | 0 | 536.48 / 24,078.07 | 543.64 | 733,338 | 0 / 13 | 0 | `frame_ready_fallback` | Mặt tiền cửa hàng sắc nét; popup chồng lấp, tài khoản/checkout `NOT_TESTED`. |
| 8 | `mdn` | `PARTIAL` (`console_err=1`) | **`PARTIAL`** | 0 | 502.86 / 4,063.05 | 315.37 | 132,461 | 3,989 / 709 | 1 | `servo_take_screenshot` | Nội dung đọc được nhưng các ô icon CSS mask/SVG thanh điều hướng thành hình vuông trắng. |
| 9 | `github` | `PARTIAL` (`console_err=1`) | **`PARTIAL`** | 0 | 485.66 / 9,834.93 | 374.59 | 43,933 | 3,788 / 2,026 | 1 | `servo_take_screenshot` | Vùng hero trắng trống + `console_err=1`. |
| 10 | `reddit` | `BLOCKED_BY_AUTH` (`js_challenge=1`) | **`PARTIAL`** | 0 | 482.81 / 24,416.22 | 556.88 | 366,745 | 2,613 / 1,642 | 0 | `frame_ready_fallback` | URL chứa `js_challenge=1` và popup đăng nhập Google chồng lấp (không bypass). |
| 11 | `youtube` | `PARTIAL` (`textLen=0`) | **`BLOCKED_BY_UPSTREAM`** | 0 | 493.00 / 7,735.97 | 339.01 | 61,021 | 0 / 1,178 | 0 | `servo_take_screenshot` | Chỉ dựng shell tìm kiếm; phát video thích ứng bị chặn vì Servo `0.9.0` thiếu `MSE`/`EME`. |
| 12 | `facebook` | `PARTIAL` (`console_err=1`) | **`BLOCKED_BY_AUTH`** | 0 | 568.17 / 20,843.25 | 527.00 | 666,826 | 554 / 394 | 1 | `servo_take_screenshot` | Trang đăng nhập + mã QR trống + `console_err=1`. |
| 13 | `gmail` | `BLOCKED_BY_AUTH` | **`BLOCKED_BY_AUTH`** | 0 | 500.10 / 10,057.33 | 271.67 | 70,897 | 212 / 631 | 0 | `servo_take_screenshot` | Chuyển hướng sang `accounts.google.com/v3/signin/...` (không bypass). |
| 14 | `stackoverflow` | `BLOCKED_BY_AUTH` (`Just a moment...`) | **`BLOCKED_BY_AUTH`** | 0 | 7,359.37 / 11,000.33 | 265.92 | 95,028 | 265 / 47 | 0 | `servo_take_screenshot` | Cloudflare `"Performing security verification"` (tuân thủ không bypass). |

---

## 4. Thay đổi nổi bật so với Phase 15 & Giới hạn còn lại

- **Cải thiện thực tế:**
  - Khắc phục hoàn toàn lỗi `exit=-3` của trình chạy PowerShell 5.1 (`14/14` website trả `exit=0`).
  - Bật thành công `layout_css_webkit_text_fill_color_enabled` (`webkitTextFillColor: PASS`), xác minh `broadcastChannel`, `webAssembly`, `indexedDB` `PASS`.
  - Xác nhận **`BOTTLES_LEAKED_SITES=0`** ở cả kiểm thử tự động (`phase16_web_compat`) lẫn 14 website thực tế.
- **Giới hạn đã biết (`BLOCKED` upstream / tính năng chưa bật):**
  - Thiếu `MSE` (`MediaSource`/`SourceBuffer`) và `EME`/DRM → YouTube adaptive playback chưa thể chạy.
  - Thiếu `WebCrypto` (`subtlecrypto` chưa bật feature), `WebGL` (`webgl` chưa bật feature), `requestIdleCallback`, CSS `:has()`, CSS `@container`.
  - `cacheApi` (`cache.put is not a function`) và `webAnimations` trả `FAIL`; `serviceWorker` ở trạng thái `PENDING`.
  - Chế độ đăng nhập thực tế (Gmail, Facebook, Discord chat, checkout Amazon) là `BLOCKED_BY_AUTH` / `NOT_TESTED`.
