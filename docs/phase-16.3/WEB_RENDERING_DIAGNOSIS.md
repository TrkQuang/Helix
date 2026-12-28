# BÁO CÁO CHẨN ĐOÁN & SỬA LỖI RENDER WEB THẬT — PHASE 16.3

- **Commit sửa lỗi:** `b089093` (Milestone 3 — Workstream 2)
- **Dữ liệu gốc:** [`docs/phase-16.3/data/web_before/summary.json`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/web_before/summary.json) (Debug trước sửa), [`docs/phase-16.3/data/web_after/summary.json`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/web_after/summary.json) (Release sau sửa)
- **Ảnh chụp trực quan:** `docs/phase-16.3/screenshots/before/` vs `docs/phase-16.3/screenshots/after/`

## 1. Tổng hợp TRƯỚC vs SAU (9 website thật × Shields ON/OFF = 18 lượt)

- **TRƯỚC (`before`):** `15/18 status=complete`, **`3` timeout** (`youtube_home` ON/OFF, `youtube_search` ON).
- **SAU (`after`, Release `thin-LTO`):** **`18/18 status=complete`, `0` timeout** (chạy hết 18 lượt trong `3m 36s`).

| Trang web | Chế độ | `before` status / PNG | `after` status / PNG | `err` | `blk` | `elems` | `svg`/`use` | `img` loaded | Ghi chú trực quan (`read_file`) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| `youtube_home` | ON | timeout / `0 B` | **complete / `67,931 B`** | 0 | 2 | 2,029 | 82 / 15 | 0/7 | Logo YouTube, hamburger, kính lúp, micro, 3-dot, Sign in sắc nét. Chặn đúng `doubleclick.net` (`2` req). |
| `youtube_home` | OFF | timeout / `0 B` | **complete / `67,931 B`** | 0 | 0 | 2,027 | 82 / 15 | 0/7 | Tương đồng Shields ON (`0` false positive). |
| `youtube_search` (`danny go!`) | ON | timeout / `0 B` | **complete / `46,154 B`** | 0 | 1 | 5,240 | 54 / 6 | 0/106 | Header, thanh tìm kiếm `"danny go!"`, chips `All/Unwatched/Videos/Recently uploaded/Live` rõ nét; `ytd=19` trong DOM nhưng thẻ video chưa paint/ảnh chưa tải xong. |
| `youtube_search` (`danny go!`) | OFF | complete / `26,403 B` | **complete / `49,052 B`** | 0 | 0 | 7,059 | 219 / 15 | 0/109 | Thêm icon `Filters` & micro sắc nét; `ytd=25` trong DOM nhưng thẻ video vẫn trống phía dưới. |
| `github` | ON | complete / `47,362 B` | **complete / `191,733 B`** | 0 | 0 | 2,054 | 92 / 0 | **24/24** | Hiển thị đầy đủ hero `"Software still starts with you"`, Octocat, Mona mascot, cookie banner. |
| `github` | OFF | complete / `107,402 B` | **complete / `191,733 B`** | 0 | 0 | 2,051 | 92 / 0 | **24/24** | Đồng nhất hoàn toàn với Shields ON. |
| `mdn` | ON | complete / `270,640 B` | **complete / `271,435 B`** | 1 | 0 | 740 | 5 / 0 | 1/1 | Logo `M mdn _` hiện lại; các ô vuông trắng trên thanh nav vẫn do `mask-image` (`BLOCKED_BY_UPSTREAM`). |
| `mdn` | OFF | complete / `270,640 B` | **complete / `271,435 B`** | 1 | 0 | 739 | 5 / 0 | 1/1 | Lỗi duy nhất `Error at :0:1 uncaught exception: undefined` giống hệt ON/OFF. |
| `google` | ON | complete / `77,448 B` | **complete / `79,842 B`** | 0 | 0 | 483 | 24 / 0 | 1/7 | **ĐÃ SỬA TRIỆT ĐỂ:** Logo Google, bàn phím, Lens, `+`, AI Mode hiển thị sắc nét. |
| `google` | OFF | complete / `79,897 B` | **complete / `87,274 B`** | 0 | 0 | 499 | 26 / 0 | 1/7 | Tương đồng Shields ON. |
| `discord` | ON | complete / `637,938 B` | **complete / `637,594 B`** | 0 | 0 | 1,068 | 30 / 0 | **171/171** | Sắc nét, không hồi quy. |
| `reddit` | ON | complete / `131,327 B` | **complete / `554,069 B`** | 0 | 0 | 1,648 | 32 / 0 | **31/31** | **Cải thiện lớn:** Hiển thị ảnh bài viết đầy đủ, logo Reddit, menu trái, hộp Google Sign-In tiếng Việt (trước là `0/33` ảnh và khung đen). |
| `reddit` | OFF | complete / `141,954 B` | **complete / `552,662 B`** | 0 | 0 | 1,642 | 30 / 0 | **33/33** | Tương đồng Shields ON. |
| `facebook` | ON | complete / `753,567 B` | **complete / `754,672 B`** | 0 | 0 | 395 | 2 / 0 | **1/1** | QR code, layout đăng nhập và logo Meta sắc nét. |
| `amazon` | ON | complete / `702,334 B` | **complete / `742,017 B`** | 0 | 1 | 1,508 | 8 / 0 | **40/40** | Sắc nét, đầy đủ thẻ danh mục, popup giao hàng Việt Nam. |

## 2. Nguyên nhân gốc & bản vá SVG trùng thuộc tính `xmlns`

- **Nguyên nhân:** `xml5ever-0.40.0/src/serialize/mod.rs:152-176` ghi `xmlns="http://www.w3.org/2000/svg"` từ `current_namespace.get_scope_iter()` và ghi lặp lại thuộc tính `xmlns` gốc của phần tử trong vòng lặp `for (name, value) in attrs`. XML không hợp lệ khiến `usvg`/`resvg` từ chối toàn bộ SVG — gây mất logo/bàn phím/mic/Lens trên Google và logo `M mdn _` trên MDN.
- **Giải pháp tối thiểu an toàn (`crates/helix-servo-shell/patches/servo-net-0.9.0/image_cache.rs:88-234`):** Thêm `dedup_duplicate_xml_attrs(&[u8])` (giới hạn `4 MiB`, **zero-regex**, bỏ qua `<!-- ... -->` và `<![CDATA[ ... ]]>`) chỉ chạy như fallback khi `usvg::Tree::from_data` trả `Err(_)`. Đã cập nhật `crates/helix-servo-shell/patches/servo-net-0.9.0.diff` (UTF-8).
- **Xác minh thực tế:** Trên [`google_shields_on.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/after/google_shields_on.png), [`youtube_home_shields_on.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/after/youtube_home_shields_on.png), và [`mdn_shields_on.png`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/screenshots/after/mdn_shields_on.png), các SVG bị lỗi trước đó đã hiển thị đầy đủ.

## 3. Feature-detection trong `engine.rs` & kiểm chứng trung thực

- Đã tắt `dom_serviceworker_enabled = false` và `dom_web_animations_enabled = false` trong `crates/helix-servo-shell/src/engine.rs`.
- **Kết quả probe trực tiếp (`web_after/summary.json`):**
  - `sw`: **`false`** (ServiceWorker đã tắt thành công).
  - `caches`: **`false`** (Cache API skeleton đã tắt thành công).
  - `mse`: **`false`** (`MediaSource` chưa được Servo `0.9.0` hỗ trợ).
  - **`wa`: `true` CHỈ trên 4 lượt YouTube (ON/OFF, giống `web_before`) và `false` trên toàn bộ 7 site còn lại (14 lượt):** Kiểm chứng độc lập của Auditor xác nhận `typeof Element.prototype.animate === 'function'` là do **JS polyfill của chính YouTube**, KHÔNG phải hỗ trợ Web Animations native của Servo `0.9.0`.
- **Ghi nhận trung thực về `youtube_search` (`danny go!`):** Dù DOM có `ytd=19` (Shields ON) / `25` (Shields OFF) và `imgs=106/109`, cả hai ảnh chụp `youtube_search_shields_{on,off}.png` **vẫn chưa paint thẻ video** (`imgsLoaded=0`, `textLen=78`, `scrollHeight=718`), và `youtube_search_shields_on.png` thiếu một số icon SVG (`svgs=54` vs `219`, `uses=6` vs `15`). Trang `youtube_home` hiển thị prompt khi chưa đăng nhập (`"Try searching to get started"`, `imgsLoaded=0/7`).
- **Ghi nhận trung thực về `reddit_shields_on.png`:** Đã render đầy đủ `31/31` ảnh và nội dung chính, nhưng popup Google One-Tap (`"Đăng nhập vào Reddit bằng Google"`) hơi đè lên nút Sign Up/Log In ở góc trên phải.

## 4. Các giới hạn `BLOCKED_BY_UPSTREAM` trong Servo `0.9.0`

| Tính năng thiếu | Bằng chứng mã nguồn | Hệ quả thực tế |
|---|---|---|
| CSS `mask-image` | `servo-layout-0.9.0/style_ext.rs:724` (`// TODO: Support mask-image, mask-border-source, and contain.`) | Các icon nav trên MDN hiện ô vuông trắng. |
| MSE (`MediaSource` / `SourceBuffer`) | `servo-script-0.9.0/dom/html/embedded_content/htmlmediaelement.rs:1869` (`// TODO Step 7.3 ... MediaSource`) | Phát video streaming kiểu YouTube DASH/HLS chưa hoạt động (video MP4 trực tiếp chạy tốt qua WMF+D3D11). |
| Inline `<svg><use>` Shadow DOM / `xlink:href` / `currentColor` | `servo-script-0.9.0/dom/svg/svgsvgelement.rs:121-175` | Một số icon sprite lồng trong Shadow DOM không kế thừa `currentColor`. |
| CSS `@container` size queries | Thiếu evaluation container-size query trong `servo-layout-0.9.0` | Một số layout responsive dựa vào container query chưa co giãn đúng. |
| YouTube search video card painting | `youtube_search_shields_on/off`: DOM có `ytd=19/25`, `imgs=106/109`, `imgsLoaded=0` | Có thể do lazy hydration / custom element / Shadow DOM / animation timing trong Servo `0.9.0` (chưa hoàn tất paint thẻ video trong cửa sổ `8 s`). |
| `shields_on` false-positive check | YouTube chặn `googleads.g.doubleclick.net/pagead/id` & `static.doubleclick.net/instream/ad_status.js` | **0** chặn nhầm script/API phát video cốt lõi của YouTube. |
