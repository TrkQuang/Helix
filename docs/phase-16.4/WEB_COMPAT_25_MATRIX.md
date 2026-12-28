# Báo cáo Tương thích Web 25 Trang — Helix Browser Phase 16.4 (BEFORE vs AFTER)

> Môi trường kiểm thử: Windows (x86_64 MSVC), viewport `1280x800`, `-M --headless --private --verbose --trace-resources --timeout-ms 25000 --auto-close-ms 8000`, cả chế độ `Shields ON` và `Shields OFF` (tổng **50 lượt chạy** cho mỗi đợt).
> Harness: [phase16_4_compat_25.ps1](file:///C:/GiaThuanFile/Helix/helix/tools/phase16_4_compat_25.ps1)

## 1. Tổng quan & Kiểm tra an toàn quy trình

| Chỉ số | BEFORE (`docs/phase-16.4/data/web_before/`) | AFTER (`docs/phase-16.4/data/web_after/`) | Delta / Ghi chú |
| --- | --- | --- | --- |
| Binary | Release cũ (`122,377,728` B) | Release Phase 16.4 (`122,291,712` B) | Đã tích hợp PSL, `Accept-Language`, `vi-VN`, ABPVN, retry screenshot, `container_queries=false` |
| Tổng lượt chạy | 50 (25 ON + 25 OFF) | 50 (25 ON + 25 OFF) | Đầy đủ 100% |
| Tổng thời gian | `736.1s` | `1041.7s` | Tải máy/mạng + retry screenshot dài hơn |
| Timeout (`taskkill`) | `1` (`thanhnien` OFF) | `2` (`shopee` ON + OFF) | Xem mục 4 |
| Exit code != 0 | `3` (`vnexpress` ON/OFF, `thanhnien` OFF) | `5` (`reddit` ON/OFF, `vnexpress` ON, `shopee` ON/OFF) | Xem mục 4 |
| Ảnh PNG tạo được | `48/50` | `47/50` | `vnexpress` OFF đã chụp được (`108 KB`) |
| `bottles_leaked` | `false` | `false` | Sạch |
| `stray_helix_servo` | `0` | `0` | Không rò rỉ tiến trình |
| `navigator.language` (ON probed) | `0/23` `vi-VN` (`23/23` `en-US`) | **`23/23` `vi-VN`** | **100% đạt** (`youtube`, `google`, `spotify` chuyển sang tiếng Việt) |
| `console.error` thực tế (50 lượt) | `7` (ON: 3, OFF: 4) | **`6` (ON: 3, OFF: 3)** | Đã loại regex dương tính giả `reddit` ở log URL; `google` OFF `fonts.check` không tái diễn |
| `console.warn` thực tế (50 lượt) | `2` | **`1`** | Giảm 1 cảnh báo |
| `sw` / `caches` / `mse` | `0 / 0 / 0` | `0 / 0 / 0` | `BLOCKED_BY_UPSTREAM` (Servo `0.9.0`) |
| `wa` (`Element.prototype.animate`) | `2/23` (polyfill YT) | `3/23` (polyfill) | Upstream `Animation.webidl` bị comment |

Tệp dữ liệu gốc:
- BEFORE: [summary.json](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/web_before/summary.json) · [run_meta.json](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/web_before/run_meta.json)
- AFTER: [summary.json](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/web_after/summary.json) · [run_meta.json](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/web_after/run_meta.json)

## 2. Bảng so sánh chi tiết 25 trang (Shields ON & OFF)

| # | Site | BEFORE ON (PNG / ms / blk / lang / brk) | AFTER ON (PNG / ms / blk / lang / brk / ovfX) | AFTER OFF (PNG / ms) | Phân loại (AFTER) |
| --- | --- | --- | --- | --- | --- |
| 1 | `youtube_home` | 67,938B / 10,454ms / blk=2 / `en-US` / 0/7 | 68,099B / 28,213ms / blk=1 / `vi-VN` / 0/3 / F | 68,099B / 14,933ms | **PARTIAL** (tiếng Việt tốt; logged-out trống; icon SVG chụp sớm) |
| 2 | `youtube_search` | 49,052B / 9,419ms / blk=2 / `en-US` / 0/113 | 40,622B / 21,428ms / blk=1 / `vi-VN` / 0/10 / F | 40,622B / 17,436ms | **PARTIAL** (tiếng Việt tốt; 0 thẻ kết quả video cả ON/OFF) |
| 3 | `youtube_watch` | 64,018B / 41,120ms / blk=2 / `none` (timeout probe) | **466,224B** / 27,757ms / blk=2 / `vi-VN` / 0/4 / F | 518,476B / 24,937ms | **BLOCKED_BY_UPSTREAM** (đã hydrate đầy đủ tiếng Việt; video báo không phát được do thiếu MSE) |
| 4 | `google` | 87,274B / 8,951ms / blk=0 / `en-US` / 0/7 | 87,274B / 10,379ms / blk=0 / `vi-VN` / 0/7 / F | 87,274B / 10,437ms | **PASS** (100% tiếng Việt, 0 lỗi console cả ON & OFF) |
| 5 | `gmail` | 72,403B / 9,297ms / blk=0 / `en-US` / 0/2 | 89,456B / 11,963ms / blk=0 / `vi-VN` / 0/2 / F | 89,249B / 11,081ms | **BLOCKED_BY_AUTH** (hiển thị form đăng nhập Google sạch đẹp) |
| 6 | `github` | 191,733B / 11,212ms / blk=0 / `en-US` / 0/24 | 47,362B / 17,863ms / blk=0 / `vi-VN` / 0/21 / F | 47,362B / 10,785ms | **PARTIAL** (header + rainbow bar hiện rõ, hero body trắng cả ON/OFF — cần kiểm tra thêm ảnh hưởng `container_queries=false` hoặc timing) |
| 7 | `discord` | 638,621B / 16,673ms / blk=0 / `en-US` / 0/171 | 640,981B / 27,922ms / blk=0 / `vi-VN` / 0/171 / F | 636,915B / 25,683ms | **PASS** (render đầy đủ 165/171 ảnh, `stats_blk=1`) |
| 8 | `reddit` | 757,344B / 9,463ms / blk=0 / `en-US` / 0/36 | 0B / 20,605ms / blk=0 / `vi-VN` / 0/37 / F | 0B / 22,301ms | **PARTIAL** (`?js_challenge=1` + `tab tab-1 closed or crashed during screenshot` cả ON/OFF; title đã sang tiếng Việt) |
| 9 | `facebook` | 752,659B / 9,284ms / blk=0 / `en-US` / 0/1 | 757,951B / 11,149ms / blk=0 / `vi-VN` / 0/1 / F | 757,710B / 10,690ms | **PASS** (render trang đăng nhập đầy đủ) |
| 10 | `wikipedia` | 395,681B / 9,605ms / blk=0 / `en-US` / 0/205 | 341,554B / 42,698ms / blk=0 / `none` (probe timeout) | 411,077B / 21,761ms | **PARTIAL** (OFF đầy đủ; ON dính `frame_ready_fallback` chưa kịp vẽ quốc kỳ/quốc huy; vẫn còn ô vuông `mask-image`) |
| 11 | `mdn` | 271,435B / 9,119ms / blk=0 / `en-US` / 0/1 | 271,435B / 11,368ms / blk=0 / `vi-VN` / 0/1 / **T** | 271,435B / 9,677ms | **PARTIAL** (`overflowX=true`, 1 `uncaught exception: undefined`, ô vuông `mask-image`) |
| 12 | `bbc` | 28,776B / 9,151ms / blk=0 / `en-US` / 0/0 | 28,776B / 9,196ms / blk=0 / `vi-VN` / 0/0 / F | 28,776B / 10,571ms | **BLOCKED_BY_UPSTREAM** (`client error (Connect)` — lỗi kết nối mạng/ISP) |
| 13 | `amazon` | 734,762B / 29,405ms / blk=1 / `en-US` / 0/40 | 732,171B / 30,377ms / blk=1 / `vi-VN` / 0/40 / F | 732,171B / 11,040ms | **PASS** (40/40 ảnh, giao diện đầy đủ, chặn 1 quảng cáo `amazon-adsystem`) |
| 14 | `microsoft` | 467,363B / 44,494ms / blk=0 / `none` | 213,808B / 43,782ms / blk=0 / `none` | 213,808B / 18,682ms | **PASS** (trang `vi-vn` hiển thị đẹp; lưu ý ON vẫn `probe=none`, `213,808B` vs `467,363B` BEFORE) |
| 15 | `chatgpt` | 138,295B / 8,979ms / blk=0 / `en-US` / 0/2 | 177,308B / 13,055ms / blk=0 / `vi-VN` / 0/2 / F | 175,803B / 13,689ms | **PASS** (landing sạch, 0 lỗi console) |
| 16 | `notion` | 378,909B / 31,108ms / blk=0 / `en-US` / 0/102 | 369,172B / 31,596ms / blk=0 / `vi-VN` / 0/101 / F | 399,790B / 32,619ms | **PASS** (101/101 ảnh, `stats_blk=1`; log `console.info` thiếu `navigator.locks` upstream) |
| 17 | `vnexpress` | 0B / 9,465ms / blk=43 / `en-US` / 30/54 | 0B / 19,576ms / **blk=49** / `vi-VN` / 27/62 / **T** | **108,429B** / 36,878ms | **PARTIAL** (OFF chụp được qua `frame_ready_fallback`; ON chặn 49 tracker gồm các rule ABPVN mới nhưng vẫn vượt quá 3 lần retry do `gen 4 -> 5`) |
| 18 | `thanhnien` | 960,812B / 9,124ms / blk=5 (`sblk=15`) / `en-US` / 0/63 | **312,339B** / 12,578ms / **blk=8** / `vi-VN` / 0/60 / F | 286,121B / 31,915ms | **PASS** (tiếng Việt chuẩn, 60/60 ảnh, chặn thực tế 8 tracker ABPVN mới, không còn timeout OFF; lưu ý 2 banner cũng vắng ở OFF kèm `admerrorload/arferrorload`) |
| 19 | `shopee` | 22,310B / 10,177ms / blk=1 / `en-US` / 0/49 | 148,254B / 49,179ms / blk=1 / `vi-VN` / 0/0 / F | 148,254B / 48,721ms | **PARTIAL** (cả ON & OFF đều timeout ở `shopee.vn/` spinner `...` tiếng Việt — xác nhận `/verify/traffic` ở BEFORE không phải dương tính giả của `gtm.js`) |
| 20 | `tiki` | 787,930B / 8,988ms / blk=4 / `en-US` / 0/91 | **847,911B** / 11,791ms / blk=2 / `vi-VN` / 0/91 / F | 849,152B / 11,412ms | **PASS** (91/91 ảnh, layout + tiếng Việt hoàn chỉnh, 0 lỗi console) |
| 21 | `zalo_web` | 27,271B / 9,273ms / blk=0 / `en-US` / 0/2 | 27,258B / 14,248ms / blk=0 / `vi-VN` / 0/0 / F | 27,260B / 13,559ms | **BLOCKED_BY_UPSTREAM** (`WebCrypto not found` + `do open indexeddb zlocalstorage undefined`; kẹt `"Đang đăng nhập..."`) |
| 22 | `stackoverflow` | 97,547B / 9,120ms / blk=0 / `en-US` / 1/1 | 100,865B / 18,975ms / blk=0 / `vi-VN` / 1/1 / F | 100,846B / 27,361ms | **BLOCKED_BY_AUTH** (cổng Cloudflare Turnstile — không bypass) |
| 23 | `figma_landing` | 466,229B / 21,035ms / blk=0 / `en-US` / 0/124 | 433,998B / 37,892ms / blk=0 / `vi-VN` / 0/124 / F | 66,092B / 13,117ms | **PASS** (ON 124/124 ảnh đầy đủ, `stats_blk=2`) |
| 24 | `spotify_landing` | 103,155B / 10,007ms / blk=1 / `en-US` / 0/2 | 22,105B / 11,168ms / blk=1 / `vi-VN` / 0/0 / F | 118,988B / 20,341ms | **PARTIAL** (đã redirect `open.spotify.com/intl-vi/` nhờ `Accept-Language: vi-VN`; ON chụp lúc spinner đang tải, OFF hiện header + banner cookie tiếng Việt) |
| 25 | `cloudflare_docs` | 231,893B / 9,795ms / blk=0 / `en-US` / 0/19 | 231,893B / 14,479ms / blk=0 / `vi-VN` / 0/19 / F | 231,893B / 13,051ms | **PASS** (layout sắc nét 19/19 ảnh; còn ô vuông xám `mask-image` nhỏ ở sidebar) |

**Tổng kết phân loại (25 trang, AFTER):**
- **PASS:** `11` (`google`, `discord`, `facebook`, `amazon`, `microsoft`, `chatgpt`, `notion`, `thanhnien`, `tiki`, `figma_landing`, `cloudflare_docs`)
- **PARTIAL:** `9` (`youtube_home`, `youtube_search`, `github`, `reddit`, `wikipedia`, `mdn`, `vnexpress`, `shopee`, `spotify_landing`)
- **BLOCKED_BY_AUTH / GATE:** `2` (`gmail`, `stackoverflow`)
- **BLOCKED_BY_UPSTREAM / NETWORK:** `3` (`youtube_watch` [MSE], `zalo_web` [WebCrypto + IndexedDB], `bbc` [Connect error])

## 3. Bằng chứng ABPVN & Đánh giá Shields ON vs OFF (0 dương tính giả)

10 rule mới thêm vào `ABPVN_CORE_RULES` đã chặn thực tế các tracker Việt Nam trong lượt chạy AFTER:
- **[vnexpress_shields_on.log.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/web_after/vnexpress_shields_on.log.txt)** (`blk=49`, tăng từ `43`):
  - `https://la2.vnecdn.net/static/adp_banner.js` (x3), `device_model_min.js`, `/get?...action=pv`
  - `https://adp.vnecdn.net/syncuser`, `/iplookup`, `/fopt.js`
  - `https://imasdk.googleapis.com/js/sdkloader/ima3.js`
  - Các CDN tài nguyên `s1.vnecdn.net`, `i1-*.vnecdn.net` không bị chặn nhầm.
- **[thanhnien_shields_on.log.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/web_after/thanhnien_shields_on.log.txt)** (`blk=8`, `stats_blk=8`):
  - `https://sdk.mrf.io/statics/marfeel-sdk.js?id=8312`
  - `https://static.amcdn.vn/tka/cdn.js`
  - `https://deqik.com/tag/corejs/ATM5SR6XGS3FO.js`
  - `https://cdn.onthe.io/io.js/Et5BLNwqiW2L`
  - `https://prod.uidapi.com/static/js/uid2-sdk-2.0.0.js`
  - `https://media1.admicro.vn/cms/Arf.min.js`, `gtag`, `gtm`
  - Kiểm tra ảnh [thanhnien_shields_on.png](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/screenshots/after/thanhnien_shields_on.png) so với [BEFORE](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/screenshots/before/thanhnien_shields_on.png): hai banner quảng cáo lớn `TH trueFOOD` và `BCONS` không còn xuất hiện, bố cục bài báo + 60/60 ảnh nguyên vẹn và không có request `amcdn.vn/ftest|cmd_track|blc|anlz`. *(Ghi nhận chính xác từ kiểm toán độc lập: ảnh [thanhnien_shields_off.png](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/screenshots/after/thanhnien_shields_off.png) (`286,121 B`) cũng không hiện 2 banner này kèm log `admerrorload/arferrorload` lúc `+17.7s`, nên chưa thể quy toàn bộ việc biến mất banner cho riêng Shields ON.)*
- **Shopee (`gtm.js`):** Trong AFTER cả ON và OFF đều dừng ở `https://shopee.vn/` với màn hình loading `...` (`148 KB`), không còn `/verify/traffic`. Xác nhận `gtm.js` không phải dương tính giả gây vỡ trang.
- **Kết luận dương tính giả:** `0` dương tính giả được xác nhận trên toàn bộ 25 trang.

## 4. Các lỗi / hồi quy còn tồn tại & hướng xử lý Phase 16.5

1. **`vnexpress` ON vẫn vượt quá 3 retry screenshot (`gen 4 -> 5`):** `capture_active_screenshot` retry 3 lần giúp `vnexpress` OFF chụp được (`108 KB`), nhưng ON vẫn dính nav-bump liên tục trong cửa sổ tải. Hướng tiếp theo: chờ `document.readyState !== 'loading'` hoặc ổn định nav-gen 300ms trước khi gọi `take_screenshot`.
2. **`reddit` ON/OFF (`tab tab-1 closed or crashed during screenshot`):** Cả ON & OFF đều dính `?js_challenge=1` rồi content tab đóng/crash khi chụp. Cần kiểm tra riêng với trace chi tiết.
3. **`github` ON/OFF hero trắng (47 KB vs 191 KB BEFORE):** Cả ON và OFF giống hệt nhau (không phải lỗi Shields); cần tái kiểm tra riêng lẻ để xác định do `layout_css_container_queries_enabled: false` hay timing tải trang.
4. **Hạn chế upstream Servo `0.9.0` giữ nguyên:** MSE (`youtube_watch`), WebCrypto (`zalo_web`), CSS `mask-image` (`wikipedia`, `mdn`, `cloudflare_docs`), `FontFaceSet.check()`, `navigator.locks` (`notion`), `Animation` API, `Cache` API, `ServiceWorker` lifecycle.
5. **Mạng/Cổng xác thực ngoài tầm kiểm soát:** `bbc` (`Connect` error), `gmail` (Sign-in), `stackoverflow` (Cloudflare Turnstile).
