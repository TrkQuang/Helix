# Báo cáo Tương thích Web Phase 15 (`WEB-COMPATIBILITY-REPORT`) — Helix Browser

**Gói công việc:** WP B (`web-compat`) — Phase 15  
**Nhánh:** `feature/phase-15-browser-productization`  
**Ngày ghi nhận dữ liệu thực tế:** `2026-12-25T16:39:31Z`  
**Nhị phân kiểm thử:** `crates/helix-servo-shell/target/release/helix-servo.exe` (Servo `0.9.0`, chế độ `-M --headless --private --width 1280 --height 800 --timeout-ms 25000 --auto-close-ms 3500`)  
**Bằng chứng gốc:**
- Ma trận Web Platform nội bộ: `crates/helix-servo-shell/tests/phase15_web_compat.rs` (kết quả trong lần chạy full test suite `106/106 PASS`)
- Script kiểm thử 13 trang web thực tế: `tools/phase15_compat.ps1`
- Dữ liệu thô: `docs/phase-15/data/web_compat_results.txt`, `docs/phase-15/data/web_compat_results.json`
- Ảnh chụp màn hình kiểm định: `docs/phase-15/screenshots/web_compat/*.png`

> **Nguyên tắc bảo mật & trung thực:** Tuyệt đối **không** vượt rào cản đăng nhập (auth/OAuth), CAPTCHA hay anti-bot (Cloudflare / JS challenge). Mọi phiên thử nghiệm chạy cô lập với cờ `--private` (vì cờ `--user-data-dir` chưa được mở trong `helix-servo.exe`). Không giả mạo kết quả hay che giấu lỗi script.

---

## 1. Tóm tắt Trạng thái (`IMPLEMENTED / TESTED / BLOCKED / NOT_TESTED / KNOWN LIMITATIONS`)

| Hạng mục | Trạng thái | Tóm tắt bằng chứng |
|---|---|---|
| Bộ test ma trận chuẩn web (`phase15_web_compat.rs`) | **IMPLEMENTED & TESTED** | `1/1 PASS` (`4.23s`), thuộc full suite **`106/106 PASS`** (`0 failed`, `0 ignored`). **39/43** mục con `PASS`, **4/43** `UNSUPPORTED`, **0** `FAIL`. |
| Harness 13 trang web thực tế (`tools/phase15_compat.ps1`) | **IMPLEMENTED & TESTED** | Chạy hoàn tất 13/13 trang, **`LEFTOVER_HELIX=0`** (không để sót tiến trình con do script sinh ra). |
| Kiểm định trực quan ảnh chụp 13 trang | **TESTED** | **6 `PASS`**, **3 `PARTIAL`**, **1 `BLOCKED_BY_UPSTREAM`**, **3 `BLOCKED_BY_AUTH`**, **0 `FAIL` trực quan** (so với **13/13 `FAIL`** ở cột auto-classify của script chỉ do lỗi `exit=-3` mô tả tại Mục 3). |
| Quy trình sau đăng nhập (Gmail, Discord app, Facebook feed, Amazon checkout) | **BLOCKED_BY_AUTH / NOT_TESTED** | Không có tài khoản xác thực và tuyệt đối không vượt login/OAuth. |
| Phát video thích ứng trên YouTube (`MSE`/`EME`) | **BLOCKED_BY_UPSTREAM** | Servo `0.9.0` chưa hỗ trợ Media Source Extensions / Encrypted Media Extensions. |
| API & CSS upstream thiếu (`@container`, `:has()`, `crypto.subtle`, WebGL headless) | **KNOWN LIMITATIONS** | Ghi nhận trung thực qua `COMPAT_MATRIX_JSON`, không cài JS shim giả. |

---

## 2. Ma trận Tương thích Động cơ Servo `0.9.0` (`phase15_web_compat.rs`)

Test `phase15_web_compat` chạy trực tiếp trên `helix-servo.exe -M` thật trong `AppContainer` với HTTP/1.1 cục bộ (`127.0.0.1:0`), đạt **`1/1 PASS` (`4.23s`)**.

Chuỗi kết quả thực tế:
```json
{
  "html": {
    "malformedRecovery": "PASS",
    "forms": "PASS",
    "template": "PASS",
    "customElements": "PASS",
    "shadowDom": "PASS",
    "iframe": "PASS",
    "svg": "PASS",
    "canvas2d": "PASS"
  },
  "css": {
    "flexbox": "PASS:dx=108",
    "grid": "PASS:dx=108",
    "sticky": "PASS",
    "transforms": "PASS:matrix(1, 0, 0, 1, 24, 0)",
    "animations": "PASS",
    "containerQueries": "UNSUPPORTED:color=rgb(220, 38, 38)",
    "mediaQueries": "PASS",
    "filter": "PASS:blur(2px)",
    "backdropFilter": "PASS:blur(4px)",
    "selectors": {
      "has": "UNSUPPORTED:SyntaxError",
      "is": "PASS",
      "where": "PASS"
    },
    "responsiveViewport": "PASS:inner=1280x718,box=640"
  },
  "js": {
    "promises": "PASS",
    "asyncAwait": "PASS",
    "timers": "PASS",
    "mutationObserver": "PASS",
    "intersectionObserver": "PASS",
    "resizeObserver": "PASS",
    "requestAnimationFrame": "PASS",
    "webWorker": "PASS",
    "domEvents": "PASS",
    "esModules": "PASS",
    "dynamicImport": "PASS"
  },
  "apis": {
    "secureContext": true,
    "fetch": "PASS",
    "streams": "PASS",
    "blob": "PASS",
    "fileReader": "PASS",
    "indexedDB": "PASS",
    "webCrypto": "UNSUPPORTED:no-crypto-subtle",
    "url": "PASS",
    "localStorage": "PASS",
    "sessionStorage": "PASS",
    "history": "PASS",
    "webgl": "UNSUPPORTED:no-webgl-context"
  }
}
```

### Tổng hợp theo nhóm

| Nhóm | PASS | UNSUPPORTED | FAIL | Chi tiết nổi bật |
|---|---:|---:|---:|---|
| **HTML** | `8` | `0` | `0` | Phục hồi HTML lỗi cú pháp, form/FormData, `<template>`, Custom Elements, Shadow DOM + `<slot>`, `<iframe>` cùng nguồn, inline `<svg>`, `<canvas>` 2D đọc pixel chính xác. |
| **CSS** | `11` | `2` | `0` | Flexbox (`dx=108`), Grid (`dx=108`), `sticky`, `transform` (`matrix(1, 0, 0, 1, 24, 0)`), `@keyframes`, `@media`, `filter: blur(2px)`, `backdrop-filter: blur(4px)`, `:is()`, `:where()`, viewport `1280x718` (`50vw=640px`). **Thiếu:** `@container` (giữ màu fallback `rgb(220, 38, 38)`) và `:has()` (`SyntaxError`). |
| **JavaScript** | `11` | `0` | `0` | `Promise.all`, `async`/`await`, `setTimeout`/`setInterval`, `MutationObserver`, `IntersectionObserver`, `ResizeObserver`, `requestAnimationFrame`, **Web Worker** echo round-trip, DOM events + `CustomEvent`, ES Modules, dynamic `import()`. |
| **Web APIs** | `9` | `2` | `0` | `secureContext=true` (`127.0.0.1`), `fetch`, `ReadableStream` (cả thủ công lẫn `fetch().body`), `Blob.text()`, `FileReader`, `IndexedDB` (mở/nâng cấp/ghi/đọc), `URL`/`URLSearchParams`, `localStorage`, `sessionStorage`, `History`. **Thiếu:** `crypto.subtle` (`no-crypto-subtle`) và `WebGL` context (`no-webgl-context` trong chế độ headless CPU). |
| **Tổng cộng** | **`39`** | **`4`** | **`0`** | Không tính trường cờ ngữ cảnh `secureContext: true`. Đếm riêng từng selector `:has()`, `:is()`, `:where()`. |

---

## 3. Ghi chú kỹ thuật quan trọng về `exit=-3` trong `tools/phase15_compat.ps1`

Để đảm bảo minh bạch tuyệt đối, báo cáo tách riêng **phân loại tự động thô của script** và **phân loại sau kiểm định trực quan ảnh chụp + DOM**:

- Trong `tools/phase15_compat.ps1`, mọi tiến trình con chạy bằng PowerShell 5.1 `Start-Process -PassThru -NoNewWindow -RedirectStandardOutput ... -RedirectStandardError ...` với cờ `--screenshot` đều ghi đủ `status=complete`, `frames=1`, `PROBE_JSON=...`, `SCREENSHOT_META=...`, file PNG hợp lệ (`42.9 KiB` – `675.3 KiB`), nhưng thuộc tính `$proc.ExitCode` trả về `$null`. Script đã kiểm tra phòng vệ (`if ($null -eq $proc.ExitCode) { $exitCode = -3 }`) thay vì ép kiểu `$null` thành `0`, dẫn tới **cả 13/13 dòng trong `web_compat_results.txt` đều bị tự động gán `class=FAIL reason=nonzero_exit_-3`**.
- **Đối chứng độc lập:** Chạy trực tiếp `helix-servo.exe --tab "https://doc.rust-lang.org/book/" -M --headless --private --auto-close-ms 5000` (không qua wrapper `--screenshot` trong script) kết thúc với **`EXIT_CODE=0`** sạch (`private_B=193978368`, khoảng `185.0 MiB`).
- **Kết luận nguyên nhân:** Đây là quirk trả về mã thoát của harness headless/`--screenshot` dưới PowerShell 5.1 `Start-Process`, **không phải** lỗi tải trang web của engine. Không tự sửa script hay dữ liệu thô để "làm đẹp" số liệu sau khi chạy.

---

## 4. Kết quả Tương thích 13 Trang Web Thực tế

Mọi giá trị bộ nhớ, thời gian, `status`, `shot_source`, `textLen`, `elems`, `imgs`, `console_err`, `png_KB` lấy trực tiếp từ `docs/phase-15/data/web_compat_results.json`.

| Trang web | Nhóm | Script thô (`exit`) | Kiểm định trực quan | `status` / `shot_source` | `init_ms` / `elapsed_ms` / `wall_ms` | Private / WS (MiB) | `textLen` / `elems` / `imgs` | PNG (KiB) | `console_err` | Ghi chú thực tế |
|---|---|---|---|---|---:|---:|---:|---:|---:|---|
| **Rust Book** (`doc.rust-lang.org/book/`) | Tài liệu | `FAIL` (`-3`) | **PASS** | `complete` / `servo_take_screenshot` | `5414.06` / `8970.66` / `9210` | `287.3` / `133.4` | `4906` / `610` / `0/0` | `341.9` | `0` | Bố cục, sidebar, font, code block và callout sắc nét. `init_ms` cao bất thường ở lượt cuối batch (lượt độc lập không `--screenshot` đạt `EXIT_CODE=0`, `185.0 MiB`). |
| **Wikipedia** (`Rust_(programming_language)`) | Tri thức | `FAIL` (`-3`) | **PASS** | `complete` / `frame_ready_fallback` | `547.31` / `24096.47` / `26488` | `324.9` / `157.5` | `76967` / `9978` / `28/28` | `406.8` | `0` | Infobox, mục lục, biểu tượng SVG, sidebar rõ nét, đủ `28/28` ảnh. Lưu ý chụp qua `frame_ready_fallback` (chậm hơn). |
| **BBC News** (`bbc.com/news`) | Tin tức | `FAIL` (`-3`) | **PASS** | `complete` / `servo_take_screenshot` | `561.99` / `4100.84` / `4401` | `286.4` / `166.9` | `7116` / `1306` / `21/21` | `429.9` | `0` | Thanh điều hướng, tiêu đề và toàn bộ `21/21` ảnh hiển thị sắc nét. |
| **Microsoft** (`microsoft.com/vi-vn`) | Doanh nghiệp | `FAIL` (`-3`) | **PASS** | `complete` / `servo_take_screenshot` | `588.21` / `6116.33` / `6459` | `470.1` / `247.9` | `2821` / `770` / `15/15` | `455.8` | `0` | Trang tiếng Việt, hero banner, gradient và ảnh laptop rõ nét, đủ `15/15` ảnh. |
| **Discord** (`discord.com`) | Chat | `FAIL` (`-3`) | **PASS** *(marketing)* | `complete` / `servo_take_screenshot` | `586.16` / `21337.32` / `23683` | `698.0` / `426.5` | `2134` / `1066` / `170/171` | `622.9` | `0` | Trang giới thiệu hiển thị đúng font và artwork (`170/171` ảnh). Ứng dụng chat/voice sau đăng nhập là **`BLOCKED_BY_AUTH`**. Mức Private RAM cao nhất nhóm (`698.0 MiB`). |
| **Amazon** (`amazon.com`) | TMĐT | `FAIL` (`-3`) | **PASS** *(storefront)* | `complete` / `servo_take_screenshot` | `599.80` / `4620.09` / `5049` | `416.0` / `207.1` | `788` / `694` / `7/8` | `675.3` | `0` | Mặt tiền storefront, thanh điều hướng, thẻ sản phẩm locale VN hiển thị tốt (`7/8` ảnh). Luồng giỏ hàng/thanh toán/tài khoản là **`NOT_TESTED`**. |
| **Reddit** (`reddit.com`) | Diễn đàn | `FAIL` (`-3`) | **PARTIAL** | `complete` / `servo_take_screenshot` | `536.56` / `10986.72` / `11239` | `339.0` / `171.4` | `11043` / `1366` / `0/34` | `488.9` | `0` | Feed trực tiếp, ảnh và sidebar đã render; có popup đăng nhập Google chồng nhẹ, URL đích chứa `js_challenge=1&solution=...`, và `imgsLoaded` báo `0/34` tại thời điểm chạy probe (có thể do lazy-load/chưa giải mã xong). |
| **Google Search** (`google.com`) | Tìm kiếm | `FAIL` (`-3`) | **PARTIAL** | `complete` / `servo_take_screenshot` | `534.32` / `4081.30` / `5421` | `255.2` / `127.6` | `253` / `499` / `1/7` | `75.6` | `0` | Giao diện tìm kiếm tiếng Việt sạch sẽ, có form; logo Google trung tâm (SVG) bị thiếu. |
| **GitHub** (`github.com`) | Lập trình | `FAIL` (`-3`) | **PARTIAL** | `complete` / `servo_take_screenshot` | `551.45` / `9259.11` / `11724` | `388.9` / `206.2` | `3752` / `2025` / `24/24` | `42.9` | `1` | Navbar, thanh tìm kiếm, nút Sign in/up hiển thị; vùng hero canvas trống/mất và phát sinh `console_err=1`. |
| **YouTube** (`youtube.com`) | Video | `FAIL` (`-3`) | **BLOCKED_BY_UPSTREAM** | `complete` / `servo_take_screenshot` | `546.58` / `6152.71` / `6484` | `335.8` / `154.7` | `124` / `1250` / `0/3` | `59.6` | `0` | Khung vỏ và thanh tìm kiếm hiển thị, nhưng phát video thích ứng bị chặn do Servo `0.9.0` thiếu **`MSE`/`EME`**. |
| **Facebook** (`facebook.com`) | Mạng xã hội | `FAIL` (`-3`) | **BLOCKED_BY_AUTH** | `complete` / `servo_take_screenshot` | `586.37` / `4242.28` / `4526` | `521.5` / `231.4` | `514` / `407` / `1/1` | `650.3` | `0` | Trang đăng nhập, ảnh và ô nhập hiển thị sạch (ô QR trống); feed sau đăng nhập bắt buộc xác thực. |
| **Gmail** (`mail.google.com`) | Email | `FAIL` (`-3`) | **BLOCKED_BY_AUTH** | `complete` / `servo_take_screenshot` | `574.24` / `5709.08` / `5972` | `251.5` / `136.6` | `212` / `631` / `1/2` | `69.2` | `0` | Chuyển hướng sạch sang `accounts.google.com/v3/signin/...`; dừng tại cổng đăng nhập, không vượt xác thực. |
| **Stack Overflow** (`stackoverflow.com`) | Hỏi đáp | `FAIL` (`-3`) | **BLOCKED_BY_AUTH** | `complete` / `servo_take_screenshot` | `611.12` / `6310.62` / `6690` | `326.3` / `206.9` | `265` / `47` / `0/1` | `93.0` | `0` | Trang challenge anti-bot Cloudflare **`"Just a moment..."`** — nghiêm ngặt **không vượt qua**. |

**Thống kê tổng hợp:**
- **Raw script (`web_compat_results.txt`):** `TOTAL=13`, `PASS=0`, `PARTIAL=0`, `BLOCKED_BY_AUTH=0`, `BLOCKED_BY_UPSTREAM=0`, `FAIL=13` (`nonzero_exit_-3`), `NOT_TESTED=0`, **`LEFTOVER_HELIX=0`**.
- **Kiểm định trực quan:** `TOTAL=13`, **`PASS=6`**, **`PARTIAL=3`**, **`BLOCKED_BY_UPSTREAM=1`**, **`BLOCKED_BY_AUTH=3`**, **`FAIL=0`**.
- **Biên độ bộ nhớ Private (một tab cô lập):** thấp nhất `251.5 MiB` (Gmail signin), trung vị nằm khoảng `339.0 MiB` (Reddit), cao nhất `698.0 MiB` (Discord marketing).

---

## 5. Giới hạn đã biết (`KNOWN LIMITATIONS`) & Khuyến nghị

1. **Giới hạn upstream Servo `0.9.0` (chưa vá nóng bằng JS shim giả):**
   - Thiếu CSS Container Queries (`@container`) — kết quả trả về fallback `rgb(220, 38, 38)`.
   - Thiếu CSS selector `:has()` — ném `SyntaxError`.
   - Thiếu `crypto.subtle` (`Web Crypto` API) — trả về `UNSUPPORTED:no-crypto-subtle`.
   - Thiếu `WebGL` context trong chế độ headless CPU (`no-webgl-context`).
   - Thiếu `MSE` / `EME` khiến phát video thích ứng trên YouTube bị chặn (`BLOCKED_BY_UPSTREAM`).
2. **Chất lượng render trên site thực tế phức tạp:**
   - GitHub có `1` `console.error` và thiếu hero canvas; Google Search thiếu logo SVG trung tâm; Wikipedia mất `24.1s` và phải dùng `frame_ready_fallback`.
   - Discord trang marketing tiêu tốn `698.0 MiB` Private RAM do tải `171` ảnh và `6` phần tử `<video>`.
3. **Hạ tầng kiểm thử & CLI:**
   - `helix-servo.exe` chưa có cờ CLI `--user-data-dir` (đã thay thế trung thực bằng `--private` trong `tools/phase15_compat.ps1`).
   - Cần điều tra riêng nguyên nhân `$proc.ExitCode` trả `$null` (`exit=-3`) khi kết hợp PowerShell 5.1 `Start-Process` + `--screenshot` trên Windows (trái ngược với `EXIT_CODE=0` khi chạy độc lập không qua `--screenshot`).
4. **Hạng mục chưa kiểm thử (`NOT_TESTED`):**
   - Tương tác đa bước có đăng nhập (Gmail inbox, Discord chat/voice, Facebook feed, Amazon checkout/tài khoản, Reddit đăng bài).
   - Luồng WebGL/GPU tăng tốc phần cứng trong cửa sổ GUI thật trên các trang web ngoài Internet (chỉ mới đo headless CPU trong báo cáo này).
   - Các trang bị Cloudflare / anti-bot chặn (`stackoverflow.com`).
