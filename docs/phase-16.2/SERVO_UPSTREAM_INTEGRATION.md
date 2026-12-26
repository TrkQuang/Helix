# Báo cáo Kiểm toán Tích hợp Servo Upstream (`SERVO_UPSTREAM_INTEGRATION`) — Phase 16.2

- **Phiên bản động cơ:** `servo = "=0.9.0"` (registry cục bộ `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`)
- **Mốc mã nguồn Helix:** Kiểm toán tại `e8b34d0` → Đã áp dụng & dựng release tại `9139e46` (`crates/helix-servo-shell/Cargo.toml`)
- **Ngày cập nhật sau build/test:** `2026-12-26`
- **Trạng thái áp dụng thực tế (`9139e46`):**
  - Đã bật `"brotli-compression-stream"` và `"devtools"` trong `crates/helix-servo-shell/Cargo.toml:43` (`features = ["aws-lc-rs", "brotli-compression-stream", "bundled", "devtools", "js_jit", "harfrust", "multiprocess"]`).
  - Đã giữ tắt/hoãn `"clipboard"`, `"subtlecrypto"`, `"webgl"`, `"no-wgl"`, và `"webgpu"`.
  - Đã thêm local patch thứ 5: `winit = { path = "patches/winit-0.30.13" }` (`crates/helix-servo-shell/patches/winit-0.30.13.diff`, `208` dòng) để sửa `VK_PACKET`, orphan `WM_CHAR` (có UTF-16 surrogate pair), và `WM_UNICHAR`.
  - Bản dựng release `thin-LTO`: `RELEASE_BUILD_EXIT=0`, `helix-servo.exe = 123,288,064 B` (`+4.64 MiB` so với `118,417,408 B`), `FORBIDDEN_DLL_HITS=0`.
  - Lưu ý trung thực: `devtools_f12.png` xác nhận DevTools chưa hiện ra trên đường GPU do lỗi thứ tự blit trong `window.rs:1647-1663` (xem [DEVTOOLS_REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/DEVTOOLS_REPORT.md)).

---

## 1. Bảng kiểm toán các Cargo feature của `servo-0.9.0` đang tắt

Trong `crates/helix-servo-shell/Cargo.toml:40`, Helix khai báo:
```toml
servo = { version = "=0.9.0", default-features = false, features = ["aws-lc-rs", "bundled", "js_jit", "harfrust", "multiprocess"], optional = true }
```
Trong khi `default` của upstream `servo-0.9.0/Cargo.toml:55-64` còn bao gồm `clipboard` và `default_tooling` (`["devtools"]`).

| Feature | Trạng thái hiện tại | Phụ thuộc bổ sung chính xác | Giấy phép | Trạng thái registry cục bộ | Tương thích Windows MSVC | Phân tích kỹ thuật & bảo mật | Khuyến nghị Phase 16.2 |
|---|---|---|---|---|---|---|---|
| **`devtools`** | TẮT (mặc định upstream là BẬT qua `default_tooling`) | `servo-devtools =0.9.0`, `servo-devtools-traits =0.9.0` (và kích hoạt `net/devtools`, `script/devtools`, `servo-constellation/devtools`). **Toàn bộ 23 phụ thuộc của `servo-devtools` đã có sẵn** trong đồ thị phụ thuộc Servo (`atomic_refcell`, `base64`, `crossbeam-channel`, `headers`, `http`, `jiff`, `log`, `parking_lot`, `rand`, `rustc-hash`, `serde`, `serde_json`, `uuid`, các crate `servo-*`). | `MPL-2.0` | Chưa tải `servo-devtools-0.9.0` về registry cục bộ (cần Cargo tải khi bật) | **TỐT** — 100% pure Rust, không có thư viện C/C++ mới | Trong `servo-0.9.0/servo.rs:1066-1071`, server chỉ khởi động khi `pref!(devtools_server_enabled)` là `true`. Địa chỉ lắng nghe cấu hình qua `devtools_server_listen_address` (mặc định `127.0.0.1:7000`, `prefs.rs:126-127`), giới hạn body mạng `devtools_network_response_body_limit = 1 MB`. Giao tiếp qua `EmbedderMsg::OnDevtoolsStarted(port, token)` và `EmbedderMsg::RequestDevtoolsConnection(response_sender)` (`servo.rs:734-752`, `servo_delegate.rs:24-29`). | **BẬT (`ENABLE`)** — giữ `devtools_server_enabled: false` mặc định khi khởi động; chỉ bật khi người dùng mở DevTools, luôn bind `127.0.0.1` + kiểm tra `token`/`request_devtools_connection`. |
| **`clipboard`** | TẮT (mặc định upstream là BẬT) | `arboard = "3"` (feature `wayland-data-control` trên non-Android/OHOS), `ohos-pasteboard` (chỉ OHOS). | `MIT OR Apache-2.0` (`arboard`), `1Password/arboard` | Chưa tải `arboard` về registry cục bộ | **TỐT** — Win32 clipboard API gốc (`windows-sys`), không cần DLL ngoài | `servo-0.9.0/clipboard_delegate.rs:116-159` dùng `OnceLock<Option<Mutex<Clipboard>>>` (an toàn luồng trên Windows) với fallback bộ nhớ nội bộ. Tuy nhiên, Helix **đã có sẵn `clipboard-win = "5"` (`5.5.1`, `BSL-1.0`)** trong `Cargo.toml` và có thể tự hiện thực `servo::ClipboardDelegate` mà không cần thêm `arboard`. | **TÙY CHỌN (`DEFER feature` / ưu tiên `ClipboardDelegate` dùng `clipboard-win 5.5.1`)** — tiết kiệm dependency mới trên Windows; chỉ bật `servo/clipboard` nếu cần đường mặc định đa nền tảng của Servo. |
| **`brotli-compression-stream`** | TẮT | `script/brotli-compression-stream` → `dep:brotli` (`9.1.1`). | `BSD-3-Clause AND MIT` | **`brotli-9.1.6` và `brotli-decompressor-6.4.2` ĐÃ CÓ SẴN** trong `crates/helix-servo-shell/Cargo.lock`! | **TỐT** — pure Rust, `edition = 2015`, `rust-version = 1.59.0` | Không thêm bất kỳ crate mới nào vào `Cargo.lock`, mở rộng hỗ trợ Compression Streams chuẩn web. | **BẬT (`ENABLE`)** — chi phí gần như bằng 0, rủi ro cực thấp. |
| **`subtlecrypto`** | TẮT | `servo-script-webcrypto/subtlecrypto` kích hoạt **41 crate tùy chọn (`dep:`)**: `aes`, `aes-gcm` (**bật feature `hazmat`**!), `aes-kw`, `argon2`, `base64ct`, `cbc`, `chacha20poly1305`, `crypto-bigint`, `cshake`, `ctr`, `ctutils`, `ecdsa`, `ed25519-dalek`, **`ed448-goldilocks = "=0.14.0-pre.15"`** (pre-release!), `elliptic-curve`, `hkdf`, `itertools`, `k12`, `keccak`, `ml-dsa`, `ml-kem`, `ocb3`, `p256`, `p384`, `p521`, `pbkdf2`, `pkcs8`, `rsa`, `rustc-hash`, `serde_core`, `servo-base`, `servo-constellation-traits`, `sha1`, `sha2`, `sha3`, `sponge-cursor`, `strum`, `x-wing`, `x25519-dalek`, **`x448 = "=0.14.0-pre.12"`** (pre-release!), `zeroize`; kèm `script_bindings/subtlecrypto` và `servo-constellation-traits/subtlecrypto`. | `MPL-2.0` + giấy phép đa dạng từ hệ RustCrypto | Chưa tải phần lớn crate mật mã | Pure Rust, nhưng **chưa kiểm thử** thời gian biên dịch/link MSVC và dung lượng binary trên máy `8 GB RAM` (`NOT_TESTED`) | Phình 41 dependencies, bao gồm 2 bản pre-release pinned, thuật toán hậu lượng tử (`ml-dsa`, `ml-kem`, `x-wing`) và feature `hazmat` của `aes-gcm`. Tăng bề mặt kiểm toán supply-chain. | **TẠM HOÃN (`DEFER`)** — không bật mặc định trong Phase 16.2; chỉ thử nghiệm ở nhánh riêng khi có yêu cầu cụ thể từ site thực tế và đã đo binary/link time. |
| **`webgl`** (và **`no-wgl`**) | TẮT | `servo-webgl =0.9.0`, `paint/webgl`, `script/webgl` (**kéo `dep:mozangle = "0.7"`** trên non-iOS!), `script_traits/webgl`, `servo-constellation/webgl`, `servo-constellation-traits/webgl`. Nếu bật kèm `no-wgl` sẽ kéo thêm `mozangle/egl`, `mozangle/build_dlls`, **`surfman/sm-angle-default`**, `paint_api/no-wgl`. | `MPL-2.0` (`servo-webgl`) + BSD-style (`mozangle`/ANGLE) | Chưa tải `servo-webgl` hay `mozangle` | Rủi ro cao trên `8 GB RAM` (biên dịch/đóng gói ANGLE C++) | **`no-wgl` xung đột trực tiếp với kiến trúc `ADR-0047`** (`surfman::wgl` + `WGL_NV_DX_interop` + D3D11 zero-copy media). Ngay cả `webgl` không kèm `no-wgl` vẫn kéo `mozangle 0.7` qua `servo-script-0.9.0/Cargo.toml:60`. | **TẠM HOÃN (`DEFER`) `webgl`**, **KHÔNG BẬT `no-wgl`**. |
| **`webgpu`** | TẮT | `servo-webgpu =0.9.0`, `servo-webgpu-traits =0.9.0`, **`wgpu-core = "30"`**, `script/webgpu`, `paint/webgpu`, `servo-constellation/webgpu`, `servo-constellation-traits/webgpu`. | `MPL-2.0` + `MIT OR Apache-2.0` (`wgpu`) | Chưa tải `servo-webgpu`; registry cục bộ đang có **`wgpu-core-31.0.1`** (lệch major so với `30`!) | Rất nặng (kéo stack DX12/Vulkan + `naga`) | Chi phí biên dịch, kích thước binary và bộ nhớ quá lớn cho mục tiêu nhẹ `8 GB RAM` của Phase 16.2; không giải quyết blocker web phổ thông. | **TẠM HOÃN (`DEFER`)**. |

---

## 2. Kiểm toán `servo-config-0.9.0/prefs.rs` cho `build_servo_preferences()`

So sánh `servo-config-0.9.0/prefs.rs` với `crates/helix-servo-shell/src/engine.rs:774-816`:

| Pref | Mặc định upstream | Giá trị hiện tại trong Helix | Tác dụng & Vị trí sử dụng | Khuyến nghị |
|---|---|---|---|---|
| `dom_composition_event_enabled` | `false` | (chưa đặt → `false`) | Bật `CompositionEvent` (`compositionstart`/`update`/`end`) cho bộ gõ IME tiếng Việt/CJK. | **BẬT (`true`)** trong Phase 16.2 đi cùng hoàn thiện handler `WindowEvent::Ime`. |
| `layout_css_font_variations_enabled` | `false` | (chưa đặt → `false`) | Được ánh xạ sang Stylo (`prefs.rs:68-70`) và kiểm tra tại `servo-fonts-0.9.0/font.rs:323` và `font_context.rs:584` (`truetype-variations`, `opentype-variations`, `woff-variations`, `woff2-variations`). | **BẬT (`true`)** để hiển thị đúng Variable Fonts (Google Fonts, GitHub, MDN...). |
| `gfx_text_antialiasing_enabled` | `true` | `true` | Truyền vào `webrender::WebRenderOptions::enable_aa` (`painter.rs:250`). | **Giữ `true`**. |
| `gfx_subpixel_text_antialiasing_enabled` | `true` | `true` | Truyền vào `webrender::WebRenderOptions::enable_subpixel_aa` (`painter.rs:251`). | **Giữ `true`** (xác minh trực quan chất lượng chữ nhỏ trên nền trong suốt/GPU). |
| `devtools_server_enabled` | `false` | (chưa đặt → `false`) | Chỉ có hiệu lực khi bật feature `servo/devtools` (`servo.rs:1066`). | **Giữ `false` lúc khởi động**; chỉ bật theo yêu cầu người dùng. |
| `devtools_server_listen_address` | `""` (default `127.0.0.1:7000`) | (chưa đặt) | Địa chỉ TCP server DevTools lắng nghe. | **Ép rõ `"127.0.0.1:7000"`** (hoặc cổng loopback động) khi bật DevTools — **tuyệt đối không bind `0.0.0.0`**. |
| `dom_async_clipboard_enabled` | `false` | (chưa đặt → `false`) | Bật Async Clipboard API (`navigator.clipboard`). | **Chỉ bật (`true`) SAU KHI** nối `ClipboardDelegate` (`clipboard-win 5.5.1`) kèm kiểm tra bảo mật user-gesture/secure-context. |
| `layout_css_writing_mode_enabled` | `false` | (chưa đặt → `false`) | Được ánh xạ sang Stylo (`prefs.rs:76-78`). | Tùy chọn/cân nhắc khi mở rộng tương thích CSS nâng cao. |
| `dom_storage_manager_api_enabled` | `false` | (chưa đặt → `false`) | Storage API (`navigator.storage`). | Để `false` cho đến khi kiểm toán quota với `UserProfileStore`. |
| `dom_offscreen_canvas_enabled` | `false` | (chưa đặt → `false`) | OffscreenCanvas. | Để `false` (tốn tài nguyên worker/GPU). |
| `media_glvideo_enabled` | `false` | `gpu_media_enabled` (`true` ở GUI) | Video GPU zero-copy (`ADR-0047`). | **Giữ `gpu_media_enabled`**. |
| `js_mem_gc_compacting_enabled` | `false` | `false` | Cảnh báo upstream `#47577` (lỗi với hệ thống layout). | **Giữ `false`**. |
| CSS `:has()` (`layout.css.has-selector.enabled`) | N/A | N/A | Gated trong `stylo-0.25.0/servo/selector_parser.rs:601-602`, **không được ánh xạ** trong `servo-config-0.9.0/prefs.rs`. | Không thể bật qua `Preferences` ở `0.9.0` (cần vá `servo-config` hoặc đợi upstream). |

---

## 3. Nguyên nhân gốc chính xác của 3 lỗi/chờ trong `PHASE16_COMPAT_JSON`

Các phát hiện dưới đây được đọc trực tiếp từ `servo-script-0.9.0`, `servo-script-bindings-0.9.0`, `servo-storage-0.9.0`, và `crates/helix-servo-shell/tests/phase16_web_compat.rs`:

### 3.1. `cacheApi`: `FAIL:TypeError:cache.put is not a function`
- **Nguyên nhân gốc đã xác minh 100%:** `Cache` trong `servo = "=0.9.0"` là bản cài đặt sơ khai **chỉ có đúng 1 phương thức `keys()`**!
- **Bằng chứng:**
  - `servo-script-bindings-0.9.0/webidls/Cache.webidl` (17 dòng) chỉ khai báo duy nhất `keys(optional RequestInfo request, optional CacheQueryOptions options = {})`. Không có `put`, `add`, `addAll`, `match`, `matchAll`, hay `delete`.
  - `servo-script-0.9.0/dom/serviceworker/cache.rs` (234 dòng) chỉ triển khai `CacheMethods::Keys` (dòng 163-233).
  - `servo-storage-0.9.0/cache_storage.rs` (328 dòng) `MemCacheStorageEngine` chỉ hỗ trợ `has_cache`, `open_cache`, `keys`, `delete_cache` (không có thao tác lưu/truy vấn `Request`/`Response` pair).
- **Hệ quả:** Bài test `phase16_web_compat.rs:429` gọi `cache.put(...)` ném `TypeError: cache.put is not a function` là **hạn chế upstream `0.9.0`**, không thể sửa bằng pref hay cấu hình Helix.

### 3.2. `webAnimations`: `FAIL`
- **Nguyên nhân gốc đã xác minh 100%:** `Animation` trong `servo = "=0.9.0"` mới chỉ là khung xương (skeleton) — **chưa có `cancel()`, `play()`, `pause()`, `finish()`, `ready`, `finished`, `playState`, `currentTime`, `startTime`!**
- **Bằng chứng:**
  - `servo-script-bindings-0.9.0/webidls/Animation.webidl` (34 dòng) comment toàn bộ các phương thức/thuộc tính điều khiển (`cancel`, `finish`, `play`, `pause`, `reverse`, `persist`, `commitStyles`, `startTime`, `currentTime`, `playState`, `ready`, `finished`, `onfinish`, `oncancel`, `onremove`). Chỉ còn mở `constructor`, `effect`, `timeline`.
  - `servo-script-0.9.0/dom/animations/animation.rs` (120 dòng) xác nhận cả `set_the_timeline` (dòng 56) và `set_the_associated_effect` (dòng 62) đều là `// FIXME: Implement this fully`, và `impl AnimationMethods` chỉ có `Constructor`, `GetEffect`, `SetEffect`, `GetTimeline`, `SetTimeline`.
- **Hệ quả:** Bài test `phase16_web_compat.rs:335-338` kiểm tra `typeof a.cancel === 'function'` trả `false` → **`FAIL`** là **hạn chế upstream `0.9.0`**, không thể bật thêm bằng pref.

### 3.3. `serviceWorker`: `PENDING`
- **Nguyên nhân gốc đã xác minh (bán phần upstream + cần kiểm chứng log runtime):**
  1. `ServiceWorkerManager::try_activate_registration` (`servo-script-0.9.0/dom/serviceworker/serviceworker_manager.rs:412`) hoàn toàn **rỗng (`// TODO: implement.`)**, và `ServiceWorkerMsg::Timeout` (`:313`) cũng là `// TODO`.
  2. Bước 18 của `install()` (`:735`) bị comment (`// TODO: registration.update_registration_state(Installing, None)`).
  3. Quan trọng hơn đối với `PENDING` của promise `navigator.serviceWorker.register('/sw.js')` (`phase16_web_compat.rs:446`): `constellation.rs:2843` gọi `content.spawn_multiprocess()` để **khởi chạy một tiến trình `AppContainer` riêng cho `ServiceWorkerUnprivilegedContent`**, và trong `serviceworker_manager.rs:774-785`, `update_serviceworker()` chặn đồng bộ tại `context_receiver.recv().expect(...)` trước khi `install()` gửi `JobResultValue::Register` về script. Nếu tiến trình SW chậm khởi động/gặp lỗi trong cửa sổ timeout của `--probe-js`, hoặc không trả phản hồi kịp trên `generic_channel`, promise sẽ ở trạng thái `PENDING`. (Lưu ý: nhánh `try_activate` chưa hoàn thiện nghĩa là ngay cả khi đăng ký xong, vòng đời `activate` vẫn chưa hoàn chỉnh ở `0.9.0`.)
- **Khuyến nghị:** Trung thực giữ nhãn `PARTIAL/BLOCKED_BY_UPSTREAM` cho Service Worker ở `0.9.0`; kiểm tra log stderr khi chạy `phase16_web_compat` để tách bạch rõ tiến trình SW con có được spawn thành công qua `HelixAppContainerSpawner` hay không.

---

## 4. Kiểm toán DirectWrite & Font Rendering (`servo-fonts-0.9.0` & `servo-paint-0.9.0`)

- **`servo-fonts-0.9.0/platform/windows/font.rs:296-306`:**
  ```rust
  fn webrender_font_instance_flags(&self) -> FontInstanceFlags {
      let mut flags = FontInstanceFlags::SUBPIXEL_POSITION;
      if self.uses_synthetic_bold() {
          flags |= FontInstanceFlags::SYNTHETIC_BOLD;
      }
      flags
  }
  ```
  - **Nhận xét:** DirectWrite trên Windows **chỉ đặt `FontInstanceFlags::SUBPIXEL_POSITION`** (và `SYNTHETIC_BOLD` nếu font sử dụng `FontSimulations::Bold` / `BoldOblique`). Chưa có synthetic italic (`TODO #39637`), chưa truyền cờ ClearType/gamma/contrast hay `LCD_VERTICAL` tùy biến từ hệ thống Windows.
- **`servo-fonts-0.9.0/platform/windows/font_list.rs`:**
  - `GenericFontFamily::SansSerif` → `"Arial"`, `Serif` → `"Times New Roman"`, `Monospace` → `"Courier New"`, `SystemUi` → `"Segoe UI"`.
  - Fallback Latin Extended C/D sử dụng `"Segoe UI"`, `"Segoe UI Symbol"`, `"Arial"`, `"Arial Unicode MS"`.
- **`servo-paint-0.9.0/painter.rs:250-252`:**
  - `enable_aa: pref!(gfx_text_antialiasing_enabled)` (mặc định `true`).
  - `enable_subpixel_aa: pref!(gfx_subpixel_text_antialiasing_enabled)` (mặc định `true`).
  - `allow_texture_swizzling: pref!(gfx_texture_swizzling_enabled)` (mặc định `true`).
- **Variable Fonts (`layout_css_font_variations_enabled`):**
  - Được đọc tại `servo-fonts-0.9.0/font.rs:323` và `servo-fonts-0.9.0/font_context.rs:584` (`truetype-variations`, `opentype-variations`, `woff-variations`, `woff2-variations`).
  - Mặc định **`false`** ở upstream `0.9.0` và **chưa được bật** trong `build_servo_preferences()` → bật `true` sẽ mở khóa variable fonts thực sự trên Windows DirectWrite (`DWRITE_FONT_AXIS_VALUE`).

---

## 5. Tổng hợp khuyến nghị cuối cùng cho Coordinator

### `crates/helix-servo-shell/Cargo.toml` — `servo` features
- **BẬT (`ADD`):**
  1. `"brotli-compression-stream"` (`brotli 9.1.6` **đã có sẵn** trong `Cargo.lock` — 0 crate mới!)
  2. `"devtools"` (pure Rust, 23/23 phụ thuộc đã có trong đồ thị Servo, không overhead khi tắt, giữ bind `127.0.0.1` + `token` + `request_devtools_connection`).
- **KHÔNG BẬT / HOÃN (`DEFER`):**
  1. `"clipboard"` → ưu tiên tự nối `servo::ClipboardDelegate` bằng `clipboard-win 5.5.1` đã có sẵn.
  2. `"subtlecrypto"` → hoãn (kéo 41 crate crypto, có 2 pre-release pinned `=0.14.0-pre.15` / `=0.14.0-pre.12` và `aes-gcm/hazmat`, chưa đo MSVC link trên `8 GB RAM`).
  3. `"webgl"` & **`"no-wgl"`** → hoãn (`script/webgl` kéo `mozangle 0.7`, `no-wgl` phá vỡ kiến trúc `surfman::wgl` + D3D11 zero-copy `ADR-0047`).
  4. `"webgpu"` → hoãn (yêu cầu `wgpu-core = 30`, registry đang có `31.0.1`, stack DX12/Vulkan/`naga` nặng).

### `build_servo_preferences()` (`crates/helix-servo-shell/src/engine.rs`)
- **BẬT NGAY:**
  - `dom_composition_event_enabled: true` (kèm hoàn thiện `WindowEvent::Ime` đầy đủ `Enabled`/`Preedit`/`Commit`/`Disabled` + `set_ime_allowed` / `set_ime_cursor_area`).
  - `layout_css_font_variations_enabled: true` (mở khóa DirectWrite variable fonts).
- **GIỮ AN TOÀN:**
  - `devtools_server_enabled: false` (chỉ bật động khi người dùng mở DevTools).
  - `devtools_server_listen_address: String::from("127.0.0.1:7000")` (hoặc cổng loopback động; tuyệt đối không `0.0.0.0`).
  - `gfx_text_antialiasing_enabled: true`, `gfx_subpixel_text_antialiasing_enabled: true` (đã `true`).
  - `dom_async_clipboard_enabled: true` **chỉ sau khi** gắn `ClipboardDelegate` có kiểm tra bảo mật.
  - `js_mem_gc_compacting_enabled: false` (giữ theo upstream `#47577`).
