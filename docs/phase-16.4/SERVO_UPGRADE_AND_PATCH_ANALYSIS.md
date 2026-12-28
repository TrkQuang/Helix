# Phân tích Nâng cấp Servo & Thiết kế Patch Tối thiểu (Phase 16.4)

- **Ngày:** 2026-12-28
- **Workspace:** `C:\GiaThuanFile\Helix\helix` (branch `feature/phase-16-compatibility-release`, HEAD `58ccaf7`)
- **Phạm vi:** Nghiên cứu read-only, xác minh mã nguồn local cache `%USERPROFILE%\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\`, kiểm tra `crates/helix-servo-shell/patches/`, chẩn đoán log `youtube_search` từ Phase 16.3, và đề xuất ADR + danh sách patch an toàn cho `engine-patcher`.
- **Nguyên tắc:** Không bịa đặt, không shim giả (`window.MediaSource` giữ nguyên không giả lập), mọi khoảng trống thực sự của upstream đều được gắn nhãn `BLOCKED_BY_UPSTREAM` kèm bằng chứng `file:line`.

---

## 1. ADR — Quyết định Phiên bản Servo (Upgrade Verdict)

### Quyết định: **GIỮ `servo = "=0.9.0"` + áp dụng các patch phẫu thuật tối thiểu (surgical local patches) trên Windows MSVC**

### Căn cứ xác minh
1. **Phiên bản mới nhất trên `crates.io` và GitHub `servo/servo`:**
   - Crate `servo` trên `crates.io` đang ở phiên bản **`0.9.0`** (phát hành ngày **2026-12-11**, tổng hợp các thay đổi tháng 11/2026 — 585 commit từ 67 contributor; nguồn: `https://servo.org/blog/2026/12/11/servo-0.9.0-release/` và `crates.io/crates/servo`).
   - Chưa có bản phát hành `servo 0.10.0` chính thức trên `crates.io` cho trình duyệt `servo/servo` tại thời điểm 2026-12-28. *(Lưu ý tránh nhầm lẫn: `getservo.dev` v0.10.0 là một dự án AI terminal tool khác hoàn toàn, không phải `servo/servo` browser engine.)*
2. **Rủi ro chuyển sang `git` `main` (Windows MSVC + RAM 8 GB):**
   - `servo-0.9.0` đang khóa cứng 53 crate `servo-* = "=0.9.0"` và `stylo = "0.25.0"` trong `Cargo.toml` cùng 5 bộ patch local (`ipc-channel-0.23.2`, `servo-constellation-0.9.0`, `servo-net-0.9.0`, `servo-paint-0.9.0`, `winit-0.30.13`) trong `crates/helix-servo-shell/Cargo.toml:64-69`.
   - Kéo trực tiếp từ `github.com/servo/servo` `main` sẽ làm vỡ tính ổn định build của 5 patch Windows AppContainer/MSVC hiện có, kéo lại toàn bộ workspace `servo` (rủi ro OOM trên máy 8 GB RAM), và **không** giải quyết được các khoảng trống lớn nhất như MSE (`MediaSource`/`SourceBuffer`), `mask-image`, `subgrid`, `Cache` (`put`/`match`/`delete`), hay `Animation` (`play`/`pause`/`cancel`/`finished`).
3. **Điểm nổi bật đã có sẵn trong `servo 0.9.0`:**
   - HarfRust text shaping mặc định, tăng hiệu năng Speedometer 3.1 (~55% so với `0.6.0`: `7.66` -> `11.84`), hỗ trợ `popover`, modal `<dialog>` + `::backdrop`, form pseudo-classes (`:user-valid`, `:user-invalid`, `:focus-within`, `:focus-visible`, `:required`, `:optional`, `:in-range`, `:out-of-range`, `:default`), `align-content` trên block container, `text-underline-offset`, `random()`, `PerformanceResourceTiming.workerStart`, và cải thiện `<use>` SVG cơ bản (PR #46261).
   - **Hệ quả:** Ở lại `servo = "=0.9.0"` là lựa chọn an toàn, ít rủi ro hồi quy nhất cho Phase 16.4; sẽ đánh giá nâng cấp khi `servo 0.10.0` phát hành chính thức trên `crates.io` (dự kiến tháng 01/2027).

---

## 2. Ma trận Đánh giá Chi tiết Tính năng (`0.9.0` local cache vs `main`)

| Tính năng | Trạng thái trong `servo 0.9.0` local cache | Bằng chứng `file:line` | Phân loại Phase 16.4 |
| --- | --- | --- | --- |
| **Inline `<svg>` + `<use>` (Shadow DOM, `xlink:href`, `currentColor`)** | `process_single_use_element` chỉ đọc `href` (bỏ qua `xlink:href`), chỉ gọi `document.GetElementById` (không tra `ShadowRoot`), dùng `ShadowIncluding::No`, và serialize thành `data:image/svg+xml;base64,...` độc lập nên mất `currentColor`, `var(--...)`, và CSS host. | `servo-script-0.9.0/dom/svg/svgsvgelement.rs:110-118, 122, 137-169`; đối chiếu mẫu `xlink:href` sẵn có tại `servo-script-0.9.0/dom/svg/svgimageelement.rs:83` | **Có thể patch từng phần** (`xlink:href` + `ShadowRoot` ID lookup) / **`currentColor` & CSS inheritance: `BLOCKED_BY_UPSTREAM`** (kiến trúc rasterize qua `usvg` từ `data:` URL) |
| **SVG `xmlns` trùng lặp (`xml5ever`)** | Đã được xử lý cục bộ bằng `dedup_duplicate_xml_attrs` trong `servo-net-0.9.0` patch. | `crates/helix-servo-shell/patches/servo-net-0.9.0.diff` (`image_cache.rs:92-214`) | **ĐÃ FIX** |
| **CSS `mask-image` / `mask-border-source`** | Chưa triển khai painting/stacking context; `stylo_static_prefs` để `false`. | `servo-layout-0.9.0/style_ext.rs:716-717, 724` (`// TODO: Support mask-image, mask-border-source, and contain.`); `stylo_static_prefs-0.25.0/preferences.toml:50` (`"layout.css.masking.enabled" = false`) | **`BLOCKED_BY_UPSTREAM`** |
| **CSS `clip-path`** | Hỗ trợ `Circle`, `Ellipse`, `Rect`, và box clipping trong display list; **không** hỗ trợ `Polygon` và `PathOrShape` (trả `None`). | `servo-layout-0.9.0/display_list/clip.rs:79-111`; `servo-layout-0.9.0/style_ext.rs:732, 884` | **PARTIAL** (`polygon()`/`path()`: `BLOCKED_BY_UPSTREAM`) |
| **CSS `:has()`** | `parse_has()` gated bởi `layout.css.has-selector.enabled` (`false` mặc định, không map trong `servo-config-0.9.0/prefs.rs`). Stylo core và `ServoDangerousStyleElement` **có** `has_selector_flags` / `relative_selector_search_direction` / `apply_selector_flags`, **nhưng** `element.rs` `children_changed()` **không** xử lý `RELATIVE_SELECTOR_*` invalidation; ngoài ra `stylo-0.25.0/servo/` không dùng `AdditionalRelativeSelectorInvalidationMap`. | `stylo-0.25.0/servo/selector_parser.rs:601-602`; `stylo_static_prefs-0.25.0/preferences.toml:43`; `servo-config-0.9.0/prefs.rs:50-78`; `servo-script-0.9.0/layout_dom/servo_dangerous_style_element.rs:470-477, 923-935`; `servo-script-0.9.0/dom/element/element.rs:5591-5616` | **RỦI RO CAO — KHÔNG bật mặc định** (`BLOCKED_BY_UPSTREAM` cho dynamic invalidation hoàn chỉnh) |
| **CSS `@container` (Container Queries)** | **PHÁT HIỆN QUAN TRỌNG:** `engine.rs:1225` đang bật `layout_css_container_queries_enabled: true`, map vào Stylo tại `servo-config-0.9.0/prefs.rs:60-61`, **nhưng** `query_container_size()` là **`todo!()`**! Bất kỳ trang nào có `@container` kích hoạt size query sẽ có nguy cơ panic content process. | `crates/helix-servo-shell/src/engine.rs:1225`; `servo-config-0.9.0/prefs.rs:60-61`; `servo-script-0.9.0/layout_dom/servo_dangerous_style_element.rs:466-468` (`todo!()`); callers tại `stylo-0.25.0/stylesheets/container_rule.rs:288, 670` | **BUG/RỦI RO PANIC — KHUYẾN NGHỊ TẮT** `layout_css_container_queries_enabled: false` trong `engine.rs` (`BLOCKED_BY_UPSTREAM`) |
| **CSS Grid & Subgrid** | Grid cơ bản qua Taffy; **Subgrid chưa triển khai** ở cả layout lẫn `getComputedStyle`. | `servo-layout-0.9.0/taffy/stylo_taffy/wrapper.rs:291-292, 311-312, 371-372, 382-383`; `servo-layout-0.9.0/query.rs:499-506`; `servo-layout-0.9.0/style_ext.rs:765`; `stylo_static_prefs-0.25.0/preferences.toml:42` | **Grid: OK / Subgrid: `BLOCKED_BY_UPSTREAM`** |
| **Web Animations API (`Animation`)** | Chỉ có `constructor`, `effect`, `timeline`. Toàn bộ `play()`, `pause()`, `cancel()`, `finish()`, `finished`, `ready`, `playState`, `currentTime`, `startTime`, `playbackRate`, `onfinish`, `oncancel`, `onremove` đều **bị comment** trong WebIDL. Đã tắt đúng trong `engine.rs:1223`. | `servo-script-bindings-0.9.0/webidls/Animation.webidl:7-34`; `servo-script-0.9.0/dom/animations/animation.rs:1-120`; `crates/helix-servo-shell/src/engine.rs:1223` | **`BLOCKED_BY_UPSTREAM`** (giữ `dom_web_animations_enabled: false`) |
| **Cache API (`Cache` / `CacheStorage`)** | `Cache` **chỉ** có `keys()`; thiếu `put()`, `add()`, `addAll()`, `match()`, `matchAll()`, `delete()`. Backend IPC `CacheStorageThreadMessage` chỉ có `HasCache`, `OpenCache`, `Keys`, `DeleteCache`, `Exit`. | `servo-script-bindings-0.9.0/webidls/Cache.webidl:6-12`; `servo-script-0.9.0/dom/serviceworker/cache.rs:167-234`; `servo-storage-traits-0.9.0/cache_storage.rs:57-96` | **`BLOCKED_BY_UPSTREAM`** |
| **Service Worker Lifecycle** | `try_activate_registration` là stub rỗng (`// TODO: implement.`), `update()` và `onupdatefound` bị comment trong WebIDL, nhiều bước `Finish Job` / `Try Clear Registration` chưa làm. Đã tắt đúng trong `engine.rs:1222`. | `servo-script-0.9.0/dom/serviceworker/serviceworker_manager.rs:412-414, 432, 451, 454, 568-569, 590, 603-607, 736, 768`; `servo-script-bindings-0.9.0/webidls/ServiceWorkerRegistration.webidl:16-20`; `crates/helix-servo-shell/src/engine.rs:1222` | **`BLOCKED_BY_UPSTREAM`** (giữ `dom_serviceworker_enabled: false`) |
| **Fetch / Streams API** | Khá đầy đủ: có đủ `ReadableStream` (2.588 dòng), `BYOBReader`, `WritableStream`, `TransformStream`, `CompressionStream`, `DecompressionStream`, `CountQueuingStrategy`, `ByteLengthQueuingStrategy`. | `servo-script-0.9.0/dom/stream/` (23 file); `servo-script-bindings-0.9.0/webidls/ReadableStream.webidl`, `WritableStream.webidl`, `TransformStream.webidl` | **OK (không cần patch)** |
| **MSE (`MediaSource` / `SourceBuffer`)** | Hoàn toàn **không tồn tại** `MediaSource.webidl` và `SourceBuffer.webidl` trong `servo-script-bindings-0.9.0/webidls/`. Trong `htmlmediaelement.rs` chỉ có 1 dòng comment `TODO`. | `servo-script-0.9.0/dom/html/embedded_content/htmlmediaelement.rs:1869-1870`; vắng mặt trong `servo-script-bindings-0.9.0/webidls/` | **`BLOCKED_BY_UPSTREAM`** (không fake shim!) |
| **HTML `<video controls>` & `requestFullscreen`** | `controls` render ShadowRoot thường (`should_mark_as_ua_widget() -> false`) nạp `media-controls.js` (483 dòng) + `media-controls.css` (249 dòng) qua API nội bộ `document.servoGetMediaControls(id)`. `fullscreen_is_supported()` trả `true`; `Element::RequestFullscreen` đã triển khai (yêu cầu transient user activation); nút fullscreen đã có trong `media-controls.js`. | `servo-script-0.9.0/dom/html/embedded_content/htmlmediaelement.rs:354-399, 2995-3036, 3738-3744`; `servo-script-0.9.0/resources/media-controls.js:60, 396-397, 458-469`; `servo-script-0.9.0/dom/document/document_overlay_handler.rs:189-193`; `servo-script-0.9.0/dom/element/element.rs:4530-4569` | **OK (cần kiểm thử thực tế với user activation trên `youtube_watch` & HTML5 `<video>`)** |

---

## 3. Tương tác `intl_locale_override`, `Accept-Language`, `user_agent` & PSL trong `servo-net`

### 3.1. `intl_locale_override` vs `Accept-Language` (Phát hiện quan trọng!)
- `servo-config-0.9.0/prefs.rs:287, 556` định nghĩa `pub intl_locale_override: String` (mặc định `""`). `crates/helix-servo-shell/src/engine.rs:1170-1236` hiện **chưa** đặt trường này lẫn `user_agent`.
- `servo-net-traits-0.9.0/lib.rs:1436-1451` đọc `servo_config::pref!(intl_locale_override)` đúng 1 lần vào `OnceLock` (`CURRENT_LOCALE`), nếu rỗng sẽ dùng `sys_locale::get_locale().unwrap_or_else(|| "en-US".into())`.
- **CẢNH BÁO:** `navigator.language` (`servo-script-0.9.0/dom/navigator/navigator.rs:379-386` -> `navigatorinfo.rs:77-79`) dùng trực tiếp **`get_current_locale().0`**. Do đó:
  - **KHÔNG ĐƯỢC** nhét chuỗi weighted `"vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7"` vào `intl_locale_override`, vì sẽ làm hỏng `navigator.language` (vốn bắt buộc là 1 BCP 47 tag duy nhất như `"vi-VN"`).
  - Nên đặt `intl_locale_override: String::from("vi-VN")` (nếu muốn ưu tiên tiếng Việt nhất quán cho `navigator.language`), **và** tách riêng chuỗi header `Accept-Language` weighted ở `servo-net`!
- **CẢNH BÁO thứ hai về vị trí chèn `Accept-Language` trong `servo-net-0.9.0`:**
  - `fetch/methods.rs:256` gọi `set_default_accept_language(&mut request.headers);` (lấy giá trị đơn lẻ từ `get_current_locale().1`, xem comment `"To reduce fingerprinting we set only a single language."` tại `servo-net-traits-0.9.0/lib.rs:1461`).
  - `servo-script-0.9.0/navigation.rs:279` cũng gọi `set_default_accept_language(&mut request_builder.headers);` cho top-level navigation.
  - Vì vậy, nếu `engine-patcher` chỉ thêm `if !headers.contains_key(header::ACCEPT_LANGUAGE)` tại `http_loader.rs:1615`, header `Accept-Language` **đã bị gắn giá trị đơn lẻ từ trước đó** và điều kiện `!contains_key` sẽ bị bỏ qua âm thầm!
  - **Cách patch sạch nhất (chỉ chạm `crates/helix-servo-shell/patches/servo-net-0.9.0/`, không cần copy thêm `servo-net-traits-0.9.0` hay `servo-script-0.9.0`):**
    1. Trong `fetch/methods.rs:256`: thay lời gọi `set_default_accept_language(&mut request.headers)` bằng helper `crate::http_loader::set_helix_accept_language(&mut request.headers)` (chỉ gắn khi request chưa có `Accept-Language`, tôn trọng header do JS/author đặt).
    2. Trong `http_loader.rs` (gần `set_default_accept_encoding` tại line `221` và sau line `1615`, **cũng như** xử lý cho top-level navigation đến từ `navigation.rs:279` nếu giá trị hiện tại trùng đúng `net_traits::get_current_locale().1`): nâng cấp từ single-tag mặc định sang `"vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7"` (hoặc cấu hình được qua `Atomic`/mutex giống `HELIX_BLOCK_THIRD_PARTY_COOKIES`). Giữ nguyên nguyên tắc tôn trọng `Accept-Language` tùy chỉnh của trang nếu khác giá trị mặc định của Servo.
    - *Lưu ý spec:* Comment ở `http_loader.rs:1612` nhắc `Accept-Language` theo bước Fetch 8.20 (không override khi đã đi qua CORS/preflight hoặc author đã set). Nên chỉ thay thế khi `Destination::Document` / `Frame` / `IFrame` có giá trị đúng bằng `get_current_locale().1`, hoặc trong `fetch/methods.rs:256` trước khi tính CORS!

### 3.2. `user_agent` & Client Hints (`Sec-CH-UA*`)
- `servo-config-0.9.0/prefs.rs:654, 700-718`: trên Windows x86_64, UA mặc định là:
  `Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:153.0) Servo/0.9.0 Firefox/153.0`
- `crates/helix-servo-shell/patches/servo-net-0.9.0/http_loader.rs:1591-1597` chỉ chèn header `User-Agent` từ `context.user_agent` khi chưa có; **không** phát `Sec-CH-UA*` (Client Hints là tính năng Chromium, Firefox/Gecko cũng không gửi `Sec-CH-UA*`, nên khớp hoàn toàn với UA token `Firefox/153.0` và không tạo bất nhất fingerprint).
- `engine.rs` hiện để `..servo::Preferences::default()` (dùng `UserAgentPlatform::default()`). Không cần ép giả Chrome UA trong `http_loader.rs` (sẽ mâu thuẫn với vắng mặt `Sec-CH-UA*`, `window.chrome`, và MSE).

### 3.3. Public Suffix List cho `helix_is_third_party_request` — Tái sử dụng sẵn có!
- **PHÁT HIỆN RẤT TỐT:** Không cần tự viết danh sách tay `.com.vn`, `.org.vn`, `.co.uk` trong `http_loader.rs`!
- `crates/helix-servo-shell/patches/servo-net-0.9.0/http_loader.rs:45` **đã import sẵn**:
  ```rust
  use net_traits::pub_domains::{is_same_site, reg_suffix};
  ```
- Danh sách `servo-default-resources-0.9.0/resources/public_domains.txt` (nạp qua `PUB_DOMAINS` trong `servo-net-traits-0.9.0/pub_domains.rs:36, 139-149`) **đã chứa đầy đủ** các hậu tố đa nhãn:
  - `com.au` (line 171)
  - `co.jp` (line 1465)
  - `com.sg` (line 5401)
  - `co.uk` (line 5706)
  - `com.vn` (line 5993), `net.vn` (5994), `org.vn` (5995), `edu.vn` (5996), `gov.vn` (5997)
- Tại `crates/helix-servo-shell/patches/servo-net-0.9.0/http_loader.rs:376-392`, hàm `helix_is_third_party_request` hiện tại đang cắt cứng 2 nhãn cuối (`rsplit('.').take(2)`), khiến `a.com.vn` và `b.com.vn` bị nhận nhầm là same-party (`["vn", "com"] == ["vn", "com"]`) — lỗi nghiêm trọng với web Việt Nam (`shopee`, `vnexpress`, ngân hàng, giáo dục `.edu.vn`, `.gov.vn`, `.com.vn`, v.v.)!
- **Patch đề xuất (an toàn tuyệt đối, ~8 dòng, zero extra deps):** Dùng `reg_suffix(&a)` và `reg_suffix(&b)` trực tiếp (kèm kiểm tra `is_same_site` hoặc xử lý an toàn khi `a`/`b` là IP address hoặc `reg_suffix` rỗng/trùng toàn bộ domain khi khác nhau — xem mẫu `servo-net-traits-0.9.0/pub_domains.rs:185-190`):
  ```rust
  fn helix_is_third_party_request(url: &ServoUrl, referrer: &Referrer) -> bool {
      let ref_url = match referrer {
          Referrer::ReferrerUrl(u) | Referrer::Client(u) => u,
          _ => return false,
      };
      let (Some(a), Some(b)) = (ref_url.host_str(), url.host_str()) else {
          return false;
      };
      let a = a.to_ascii_lowercase();
      let b = b.to_ascii_lowercase();
      if a == b {
          return false;
      }
      // IPv4/IPv6 literals (not matched as domains by PSL): distinct hosts are third-party.
      if a.starts_with('[') || b.starts_with('[')
          || a.parse::<std::net::IpAddr>().is_ok()
          || b.parse::<std::net::IpAddr>().is_ok()
      {
          return true;
      }
      let a_reg = reg_suffix(&a);
      let b_reg = reg_suffix(&b);
      a_reg.is_empty() || a_reg != b_reg
  }
  ```

---

## 4. Chẩn đoán `youtube_search` (`danny go!`) từ Phase 16.3

Nguồn kiểm tra:
- `docs/phase-16.3/data/web_after/youtube_search_shields_on.metrics.json` & `.log.txt`
- `docs/phase-16.3/data/web_after/youtube_search_shields_off.metrics.json` & `.log.txt`
- `docs/phase-16.3/screenshots/after/youtube_search_shields_on.png` & `_off.png`

### Số liệu so sánh
| Chỉ số | Shields ON | Shields OFF |
| --- | --- | --- |
| `elems` | 5240 | 7059 |
| `ytd` custom elements | 19 | 25 |
| `svgs` / `uses` | 54 / 6 | 219 / 15 |
| `imgs` / `imgsLoaded` | 106 / **0** | 109 / **0** |
| `vids` | 0 | 1 |
| `textLen` | 78 | 78 |
| `scrollHeight` / `innerHeight` | **718 / 718** | **718 / 718** |
| `evaluated_requests` / `blocked_requests` | 87 / 1 (`googleads.g.doubleclick.net/pagead/id`) | 187 / 0 |
| `first_render_ms` / `elapsed_ms` | 8771 / 9702.29 | 8039 / 9057.56 |
| `private_bytes` / `working_set_bytes` | 308.6 MB / 161.5 MB | 356.7 MB / 169.5 MB |

### Bằng chứng hình ảnh & mạng
1. **Không phải lỗi do Shields:** Cả Shields ON **và** Shields OFF đều có vùng kết quả tìm kiếm **trắng hoàn toàn** (`scrollHeight === innerHeight === 718`, `textLen === 78`, `imgsLoaded === 0`). Shields ON chỉ chặn đúng 1 request (`https://googleads.g.doubleclick.net/pagead/id`).
2. **Không có bất kỳ request thumbnail `i.ytimg.com/vi/...` nào:** Trong cả hai log, request duy nhất tới `i.ytimg.com` là `https://i.ytimg.com/generate_204`. Không có request `POST /youtubei/v1/search` nào (dữ liệu ban đầu nằm trong SSR `ytInitialData`, còn các request chỉ gồm `log_event`, `guide`, `att/log`).
3. **Khác biệt icon giữa ON và OFF (mic / kebab / Filters / Sign-in user icon):**
   - Trong log Shields OFF, các icon `https://fonts.gstatic.com/s/i/youtube_outline_experimental/*.svg` và `youtube_fill_experimental/*.svg` được nạp muộn ở `+7372ms` đến `+7390ms` (sau đó `svgs` tăng từ 54 -> 219 và `ytd` tăng 19 -> 25).
   - Ở Shields ON, do tốc độ boot/render hơi chậm hơn (`first_render_ms: 8771` vs `8039`) và cửa sổ auto-close 8s chụp ảnh trước khi đợt nạp SVG sprite thứ hai kết thúc, một số icon (mic, kebab, Filters slider, user icon) bị thiếu.
4. **Giả thuyết gốc rễ (vì sao `ytd=19/25` nhưng `scrollHeight=718`, `imgsLoaded=0`, thẻ video không vẽ):**
   - **Giả thuyết A (khả năng cao nhất): YouTube Polymer/Lit layout/component initialization hoặc CSS/IntersectionObserver lazy-loading không hoàn tất trong cửa sổ 8s trên Servo 0.9.0.** `ytd-*` nodes đã được tạo trong DOM (5240-7059 phần tử), `imgs` có 106-109 thẻ `<img>` (nhiều thẻ placeholder hoặc `src` rỗng/lazy), nhưng không có `i.ytimg.com/vi/...` nào được yêu cầu — chứng tỏ pipeline stamp template Polymer / `iron-scroll-threshold` / `yt-img-shadow` chưa kích hoạt tải thumbnail hoặc chưa mở rộng chiều cao container `ytd-page-manager`.
   - **Giả thuyết B: Thiếu CSS hiện đại (`:has()`, `mask-image`, `subgrid`, `@container`) hoặc Web Components/Shadow DOM SVG `<use>` bị lỗi.** Cần đối chiếu thêm kết quả **25-site BEFORE** của `compat-runner` (đang chạy) — đặc biệt kiểm tra xem `youtube_search` có xuất hiện `console.error`/exception hay vẫn im lặng hoàn toàn với `--timeout-ms 25000 --auto-close-ms 8000`, và `textLen` có thay đổi không.
   - **Giả thuyết C: `dom_web_animations_enabled: false` hoặc thiếu `MediaSource` (giải thích riêng cho player mini/preview, không giải thích toàn bộ danh sách rỗng).** Ở `shields_off` có `vids: 1` và request `rr3---sn-q4fl6nds.googlevideo.com/videoplayback?itag=18` (MP4 progressive), nên thiếu `MediaSource` không phải nguyên nhân khiến danh sách search trắng.
   - **Đề xuất chẩn đoán tiếp theo cho `compat-runner` (không đoán mò):** Nếu có lượt sau, probe thêm `document.querySelector('ytd-search')?.getBoundingClientRect()`, số `ytd-video-renderer`, và `img.getAttribute('src')` mẫu để phân biệt chắc chắn giữa *DOM chưa stamp nội dung* vs *DOM đã có nhưng bị `display:none`/collapsed height*.

---

## 5. Danh sách Patch Phẫu thuật Đề xuất cho `engine-patcher`

### Nhóm A — An toàn cao, ưu tiên áp dụng ngay trong Phase 16.4
1. **`crates/helix-servo-shell/patches/servo-net-0.9.0/http_loader.rs:376-392`** — Sửa `helix_is_third_party_request`:
   - Thay logic cắt 2 nhãn (`rsplit('.').take(2)`) bằng `reg_suffix(&a)` / `reg_suffix(&b)` đã import sẵn ở `http_loader.rs:45` (dùng `servo-default-resources-0.9.0/resources/public_domains.txt`), kèm kiểm tra IP literal. Khắc phục triệt để `.com.vn`, `.org.vn`, `.gov.vn`, `.edu.vn`, `.net.vn`, `.co.uk`, `.co.jp`, `.com.au`, `.com.sg`, và toàn bộ PSL.
2. **`crates/helix-servo-shell/patches/servo-net-0.9.0/fetch/methods.rs:256` & `http_loader.rs:221, 1615`** — Nâng cấp `Accept-Language`:
   - Thêm helper `set_helix_accept_language(&mut HeaderMap)` với chuỗi mặc định `"vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7"` (không dùng `intl_locale_override` cho chuỗi weighted để không làm hỏng `navigator.language`).
   - Gọi tại `fetch/methods.rs:256` thay cho `set_default_accept_language` (tôn trọng header author nếu đã có), và ở `http_loader.rs` (sau line `1615`) nâng cấp nếu giá trị hiện tại trùng đúng `net_traits::get_current_locale().1` (tức giá trị đơn lẻ mặc định do `navigation.rs:279` đặt cho Document navigation).
3. **`crates/helix-servo-shell/src/engine.rs:1225` (và `build_servo_preferences`)** — Hai chỉnh sửa config an toàn:
   - **Đổi `layout_css_container_queries_enabled: false`** để ngăn nguy cơ panic `todo!()` tại `servo-script-0.9.0/layout_dom/servo_dangerous_style_element.rs:466-468` khi gặp `@container` size query!
   - *(Tùy chọn sản phẩm)* Đặt `intl_locale_override: String::from("vi-VN")` (một BCP 47 tag hợp lệ duy nhất) để `navigator.language` trả `"vi-VN"` nhất quán với `Accept-Language` ở mục #2. *(Nếu muốn theo locale hệ điều hành Windows cho `navigator.language`, giữ nguyên `""`.)*

### Nhóm B — Tùy chọn / cân nhắc chi phí build trên 8 GB RAM (`servo-script-0.9.0`)
4. **`servo-script-0.9.0/dom/svg/svgsvgelement.rs:137-148`** — Fix `<svg><use>` cho `xlink:href` và `ShadowRoot` ID lookup:
   - Fallback sang `ns!(xlink), &local_name!("href")` khi `href` rỗng (theo đúng mẫu `svgimageelement.rs:83`).
   - Khi `self.upcast::<Node>().get_root_node(...)` là `ShadowRoot`, tra `id_map()` của `ShadowRoot` trước rồi mới fallback `document.GetElementById` (line `143`).
   - *Lưu ý:* Việc thêm crate patch `servo-script-0.9.0` vào `[patch.crates-io]` tốn dung lượng đĩa/RAM khi copy và compile trên máy 8 GB. **Không** giải quyết được mất `currentColor` / `var(--...)` (vốn do serialize thành `data:image/svg+xml;base64,...` tại lines `110-118`). Chỉ nên làm nếu AFTER/BEFORE 25-site cho thấy icon `<use xlink:href>` hoặc ShadowRoot `<use>` vỡ đáng kể.

### Nhóm C — KHÔNG patch (quá rủi ro hoặc `BLOCKED_BY_UPSTREAM`)
- **KHÔNG** bật `layout.css.has-selector.enabled` (`stylo-0.25.0/servo/selector_parser.rs:601-602`) vì thiếu invalidation `RELATIVE_SELECTOR_*` trong `servo-script-0.9.0/dom/element/element.rs:5591-5616` — sẽ gây stale style sau JS DOM/class mutation.
- **KHÔNG** tự implement `mask-image`, `subgrid`, `clip-path: polygon()/path()`, `Animation` methods, `Cache.put/match/delete`, `ServiceWorker` `try_activate_registration`, hay `MediaSource`/`SourceBuffer` trong patch local — tất cả đều là `BLOCKED_BY_UPSTREAM`.

---

## 6. Tổng hợp `BLOCKED_BY_UPSTREAM`

1. **`MediaSource` / `SourceBuffer` (MSE):** Thiếu hoàn toàn WebIDL và implementation (`htmlmediaelement.rs:1869`).
2. **CSS `mask-image` / `mask-border-source`:** `servo-layout-0.9.0/style_ext.rs:716-717, 724`; `stylo_static_prefs-0.25.0/preferences.toml:50`.
3. **CSS `clip-path: polygon()` / `path()`:** `servo-layout-0.9.0/display_list/clip.rs:108`.
4. **CSS `:has()` dynamic invalidation:** `stylo-0.25.0/servo/selector_parser.rs:601-602`; `stylo_static_prefs-0.25.0/preferences.toml:43`; `servo-script-0.9.0/dom/element/element.rs:5591-5616`.
5. **CSS `@container` size queries:** `servo-script-0.9.0/layout_dom/servo_dangerous_style_element.rs:466-468` (`todo!()`).
6. **CSS Subgrid:** `servo-layout-0.9.0/taffy/stylo_taffy/wrapper.rs:291-292, 311-312, 371-372, 382-383`; `servo-layout-0.9.0/query.rs:499-506`.
7. **Web Animations (`play`/`pause`/`cancel`/`finish`/`finished`):** `servo-script-bindings-0.9.0/webidls/Animation.webidl:14-33`; `servo-script-0.9.0/dom/animations/animation.rs:1-120`.
8. **Cache API (`put`/`match`/`matchAll`/`add`/`addAll`/`delete`):** `servo-script-bindings-0.9.0/webidls/Cache.webidl:6-12`; `servo-storage-traits-0.9.0/cache_storage.rs:57-96`.
9. **Service Worker lifecycle (`try_activate_registration`, `update()`):** `servo-script-0.9.0/dom/serviceworker/serviceworker_manager.rs:412-414`; `servo-script-bindings-0.9.0/webidls/ServiceWorkerRegistration.webidl:16-20`.
10. **Inline `<svg>` `currentColor` / `var(--...)` / host CSS inheritance:** Kiến trúc serialize standalone `data:image/svg+xml;base64,...` (`svgsvgelement.rs:110-118`) và rasterize qua `usvg`.
11. **`<video controls>` native UA widget:** Đang dùng workaround `should_mark_as_ua_widget() -> false` + `document.servoGetMediaControls(id)` (`htmlmediaelement.rs:354-399`), dù đã có nút play/pause/seek/volume/fullscreen cơ bản.

---

## 7. Đối chiếu kết quả 25-site BEFORE (`compat-runner` #11)

Kết quả chạy thực tế 50 lượt (25 site × Shields ON/OFF, `docs/phase-16.4/data/web_before/summary.json`) khớp hoàn toàn với phân tích mã nguồn ở Mục 1–6:

- **Xác nhận locale & API matrix (23/23 site có probe):**
  - `lang=en-US` trên **23/23** site -> xác nhận cần `intl_locale_override: String::from("vi-VN")` trong `engine.rs` + header `Accept-Language: vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7` trong `servo-net`.
  - `sw=true: 0/23`, `caches=true: 0/23`, `mse=true: 0/23` (`youtube_watch` hiện `"Your browser can't play this video."`), `wa=true: 2/23` (do YouTube tự nạp polyfill `web-animations-next-lite`).
- **Xác nhận `mask-image` `BLOCKED_BY_UPSTREAM`:** Ảnh chụp `wikipedia`, `mdn`, `cloudflare_docs`, `thanhnien` đều hiển thị ô vuông/hình tròn đặc tại vị trí icon `mask-image` (`servo-layout-0.9.0/style_ext.rs:716-717, 724`; `stylo_static_prefs-0.25.0/preferences.toml:50`).
- **Xác nhận `youtube_search`:** Vẫn render navbar/chips/Filters nhưng 0 thẻ video ở cả ON và OFF (xem Mục 4).
- **4 phát hiện mới từ BEFORE 25-site (đã xác minh mã nguồn local):**
  1. **`zalo_web` (`WebCrypto not found`):** Feature `subtlecrypto` **CÓ SẴN** trong `servo-0.9.0/Cargo.toml:69, 113-115` -> `servo-script-0.9.0/Cargo.toml:53, 324-326` -> `servo-script-webcrypto-0.9.0/Cargo.toml`, nhưng hiện đang **tắt** trong `crates/helix-servo-shell/Cargo.toml:43` (ghi chú ở `engine.rs:1181`). Kiểm tra `servo-script-webcrypto-0.9.0/Cargo.toml`: gồm **41 optional RustCrypto deps** (thuần Rust, không kéo `ring`/`openssl`/C native nên tương thích Windows MSVC, nhưng có 2 bản pre-release `ed448-goldilocks = "=0.14.0-pre.15"` và `x448 = "=0.14.0-pre.12"` và tăng mạnh RAM/thời gian compile trên máy 8 GB). **Khuyến nghị Phase 16.4: KHÔNG bật ngay**, vì `zalo_web` còn bị lỗi `do open indexeddb zlocalstorage undefined` và kẹt cổng đăng nhập (`"Dang dang nhap..."`); nên đánh giá riêng ở Phase 16.5.
  2. **`google` (`document.fonts.check is not a function`):** `FontFaceSet.check()` bị comment trong `servo-script-bindings-0.9.0/webidls/FontFaceSet.webidl:49` -> **`BLOCKED_BY_UPSTREAM`**.
  3. **`notion` (`navigator.locks is undefined`):** Hoàn toàn thiếu `LockManager.webidl` / `Lock.webidl` trong `servo-script-bindings-0.9.0/webidls/` -> **`BLOCKED_BY_UPSTREAM`**.
  4. **`thanhnien` OFF shutdown panic:** `servo-storage-traits-0.9.0/client_storage.rs:71` gọi `self.sender.send(message).unwrap();` trong `delete_database()` khi pipe đã đóng lúc tắt process. *(Khuyến nghị ghi nhận cho đợt ổn định IPC tiếp theo nếu tái diễn ở AFTER.)*
- **Phân tích host quảng cáo/tracker VN từ `thanhnien` & `vnexpress` (ứng viên an toàn cho `ABPVN_CORE_RULES` trong `crates/helix-adblock/src/privacy.rs`):**
  - Từ `vnexpress_shields_on.log.txt`: `||la2.vnecdn.net^` (`adp_banner.js`, `device_model_min.js`, `?action=pv`), `||adp.vnecdn.net^` (`syncuser`, `iplookup`, `fopt.js`), `||imasdk.googleapis.com^` (Google IMA video ad SDK). *(Tuyệt đối **không** chặn rộng `vnecdn.net` vì `s1`/`s`/`is`/`i1-*.vnecdn.net` là CDN ảnh/font/CSS chính.)*
  - Từ `thanhnien_shields_on.log.txt`: `||amcdn.vn^` (`static.amcdn.vn/core/analytics.js`, `amcdn.vn/ftest`), `||contineljs.com^` (`lgnews.js`, `ftest`, `_tracking1.gif`), `||deqik.com^`, `||newsroom.bi^$third-party` (`events.newsroom.bi`, `icu.newsroom.bi`), `||prod.uidapi.com^` (UID2 tracking SDK), `||sdk.mrf.io^` (Marfeel SDK), `||onthe.io^` (`cdn.onthe.io`, `tt.onthe.io`). *(Chưa nên chặn `js.aiservice.vn`/`rec.aiservice.vn` và giữ nguyên `static.mediacdn.vn`/`thanhnien.mediacdn.vn`.)*
- **Đánh giá `shopee` ON (`/verify/traffic`) vs OFF:**
  - `shopee_shields_on.log.txt` chỉ chặn đúng **1 request** (`https://www.googletagmanager.com/gtm.js?id=GTM-WJZQSJF`). Trang vẫn nạp `title="Shopee Việt Nam | Mua Sắm Online"`, `textLen=15888`, `imgs=49`, `imgsLoaded=45`, `imgsBroken=0` trước khi bị điều hướng sang `/verify/traffic?anti_bot_tracking_id=...`. Đây nhiều khả năng là kích hoạt anti-bot crawler challenge trên phiên headless, **không** có bằng chứng là false positive của rule `gtm.js` — không nên allowlist `googletagmanager.com`, chỉ cần kiểm chứng lại ở AFTER.
- **Chẩn đoán `navigation superseded during screenshot` (`vnexpress` ON/OFF):**
  - Guard tại `crates/helix-servo-shell/src/engine.rs:2398-2403` (và `2509-2514` trong `wait_until_loaded`, timeout fallback `2420-2425`) hủy screenshot ngay khi `tab.navigation_generation != start_gen`.
  - `tab.navigation_generation` bị tăng tại `crates/helix-servo-shell/src/tabs.rs:296, 427, 521-525` — trong đó `tabs.rs:521-525` tăng generation mỗi khi có `LoadStatus::Started` mới sau khi tab rời trạng thái `Navigating` (kể cả do ad/analytics redirect/reload trên `vnexpress`: `gen 13 -> 14`).
  - **Khuyến nghị sửa an toàn (không làm yếu guard chống frame cũ):** Giữ nguyên kiểm tra `tab.navigation_generation != start_gen`, nhưng bọc vòng retry có giới hạn (ví dụ 2-3 lần) ở caller/headless screenshot khi nhận lỗi `navigation superseded during screenshot` (hoặc re-arm `take_screenshot` với `new_gen` sau khi đợi frame ổn định tối đa vài trăm ms) để không tạo file PNG 0-byte trên các trang báo nhảy quảng cáo liên tục.
- **Các điểm khác đáng theo dõi ở AFTER:** `mdn` (`overflowX=true` + `uncaught exception: undefined`), `bbc` (`client error (Connect)` do mạng).
