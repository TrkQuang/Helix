# Kiểm toán Kiến trúc Ban đầu Phase 16.2 (`INITIAL_ARCHITECTURE_AUDIT`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn ban đầu (`HEAD`):** `e8b34d0` (*Phase 16.1 — nền tảng giao diện Helix Purple*)
- **Mốc triển khai sau kiểm toán:** `9139e46` (*Phase 16.2 — tích hợp IME/VK_PACKET tiếng Việt, scrollbar & wheel DPI, typography sRGB, DevTools F12, Downloads streaming, F11 fullscreen, devtools/brotli Servo 0.9.0 và tối ưu media 1080p*; nhánh `main @ 36a9fd0` không thay đổi)
- **Ngày kiểm toán:** `2026-12-26`
- **Tài liệu tham chiếu:**
  - [PHASE-16-ARCHITECTURE.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-ARCHITECTURE.md)
  - [PHASE-16-COMPATIBILITY-MATRIX.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-COMPATIBILITY-MATRIX.md)
  - [PHASE-16-UI-UX-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-UI-UX-REPORT.md)
  - [PHASE-16-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-REPORT.md)
  - [SERVO_UPSTREAM_INTEGRATION.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SERVO_UPSTREAM_INTEGRATION.md)
  - [TECHNOLOGY_SELECTION.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/TECHNOLOGY_SELECTION.md)

---

## 1. Tổng quan kiến trúc hiện hành (Mốc Phase 16.1 `e8b34d0`)

`helix-servo-shell` nằm ngoài workspace gốc (`exclude = ["crates/helix-servo-shell"]` trong [Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/Cargo.toml#L22)) nhằm cô lập xung đột `icu_normalizer` với 19 crate gốc. Kiến trúc đa tiến trình hiện tại gồm ba tiến trình:

1. **Browser Process (`helix-servo.exe`, `#![forbid(unsafe_code)]`):**
   - Sở hữu `winit 0.30.13` event loop, `surfman 0.14.0` (`WGL` + `WGL_NV_DX_interop` cho GUI mặc định; `SoftwareRenderingContext` cho `--headless`/`--cpu-render`), một `Servo` (`=0.9.0`) duy nhất, `TabRegistry`, `UserProfileStore`, `HelixShieldsService` (`crates/helix-adblock` bọc `adblock-rust =0.14.0`), và `MediaBroker`.
   - Giao diện **Helix Purple** (`src/chrome.rs` + `src/chrome/{design,nav,panels,shields,strip,surface}.rs`, `src/window_ui.rs`) dùng `skrifa 0.49.0` + `tiny-skia 0.12.0` + Segoe UI Variable trên lớp RGBA ghép qua texture GL (không chèn phông/CSS của Helix vào nội dung trang).
   - 4 local patches (`[patch.crates-io]`): `ipc-channel-0.23.2`, `servo-constellation-0.9.0`, `servo-net-0.9.0` (gồm Happy Eyeballs `300ms` và sửa redirect bypass `request.current_url()`), `servo-paint-0.9.0` (gồm `has_unrendered_scene` và `HelixTopDownMediaWrapper`).
2. **Renderer Process (`AppContainer Caps=0`, `Low IL 0x1000`, `Job 512 MiB`):**
   - Chạy `servo::run_content_process` với SpiderMonkey (`js_jit`), Stylo `0.25.0`, Layout, và `HelixServoMediaBackend`.
   - Khởi chạy qua `HelixAppContainerSpawner` (`engine.rs:532`) vì `gaol = "0.2.1"` của Servo `0.9.0` panic trên Windows.
3. **Media Utility Process (`helix-media`, WMF + WASAPI + D3D11):**
   - Giải mã H.264/AAC/MP3/PCM/VP8/VP9, chia sẻ khung D3D11 zero-copy sang Browser Process qua `SHARED_NTHANDLE` + `WGL_NV_DX_interop`.

---

## 2. Cơ sở bằng chứng Phase 16.1 (`e8b34d0`)

- **Bản dựng Release Phase 16.1:** `helix-servo.exe = 119,005,696 B` (`+574.5 KiB` so với bản Shields `118,417,408 B`).
- **Tương thích API nội bộ (`PHASE16_COMPAT_JSON`, 36 khóa):** **27 `PASS`/`true`**, **2 `FAIL`** (`cacheApi`, `webAnimations`), **1 `PENDING`** (`serviceWorker`), **6 `UNSUPPORTED`** (`hasSelector`, `containerQueries`, `requestIdleCallback`, `webCrypto`, `webgl`, `mediaSource`).
- **14 website thực tế (`#45` trực quan):** **4 `PASS` / 6 `PARTIAL` / 1 `BLOCKED_BY_UPSTREAM` (YouTube) / 3 `BLOCKED_BY_AUTH` / 0 `FAIL`** (`14/14 exit=0`, `BOTTLES_LEAKED_SITES=0`).
- **UI QA (`tools/phase16_ui_qa.py`):** **CONDITIONAL PASS** (11 tiêu chí `PASS`, 5 `CONDITIONAL PASS`, 15/15 trạng thái đạt trên Windows 125% DPI).
- **Soak 180 giây (Phase 16.1):** Idle `359.27 → 287.77 MiB`, Mixed `415.24 → 354.76 MiB`, Media `1080p` `230.50 → 223.85 MiB` (ổn định PID nhưng còn `3,048/5,250` khung bị bỏ, P95 drift `942.5 ms`).

---

## 3. Các khuyết tật ĐÃ XÁC NHẬN (`CONFIRMED DEFECTS`)

| Miền | Hiện trạng đã xác minh trong mã nguồn | Vị trí chính xác | Tác động người dùng |
|---|---|---|---|
| **IME / Gõ tiếng Việt** | `window.rs` chỉ bắt `WindowEvent::Ime(Ime::Commit(text))`; **chưa xử lý** `Ime::Enabled`, `Ime::Preedit`, `Ime::Disabled`; chưa gọi `set_ime_allowed` hay `set_ime_cursor_area`. `engine.rs` chỉ có `forward_ime_commit`. Đồng thời `dom_composition_event_enabled` mặc định **`false`** trong `servo-config-0.9.0/prefs.rs:463` và chưa bật trong `build_servo_preferences()`. | [window.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs#L1687-L1702), [engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L1921-L1926) | Bộ gõ Telex/VNI/TSF không hiển thị chuỗi tiền soạn thảo (`preedit`), không định vị bảng ứng viên, và trang web không nhận `CompositionEvent`. |
| **Cuộn chuột (`MouseWheel`)** | Trong `window.rs:1655-1683`, `MouseWheel` cuộn `ActiveOverlay::MainMenu` hoặc đẩy thẳng `delta` (`DeltaLine`/`DeltaPixel`) vào `shell.forward_wheel(...)`. Chưa có làm mượt (smooth scroll), kiểm tra hướng/hệ số DPI `LineDelta`, hay cuộn cho các overlay khác (Shields/Bookmarks/Settings/Downloads). | [window.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs#L1655-L1683), [engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L1865-L1891) | Trải nghiệm cuộn có thể giật hoặc lệch tốc độ trên Windows `LineDelta`/touchpad; thiếu cuộn ở các panel phụ. |
| **Scrollbar** | Không có logic scrollbar tùy chỉnh/overlay trên tầng shell (`chrome/` chưa có thành phần scrollbar cho panel nội bộ; nội dung web phụ thuộc WebRender/Servo). | `src/chrome/`, `src/window.rs` | Khó quan sát vị trí cuộn trong panel dài và thiếu điều khiển kéo thanh cuộn. |
| **Typography & Biến thể phông** | `servo-fonts-0.9.0/platform/windows/font.rs:297` chỉ bật `FontInstanceFlags::SUBPIXEL_POSITION` (cộng `SYNTHETIC_BOLD` khi cần), không bật các cờ LCD/ClearType khác. `layout_css_font_variations_enabled` mặc định **`false`** (`prefs.rs:596`) và chưa bật trong `build_servo_preferences()`. `chrome/design.rs` ghi nhận rõ bộ vẽ UI chưa xử lý đầy đủ chữ hai chiều (BiDi), shaping phức tạp và emoji màu. | `servo-fonts-0.9.0/platform/windows/font.rs:296-306`, `servo-fonts-0.9.0/font.rs:323`, [engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L774-L816) | Variable fonts (`woff2-variations`/`truetype-variations`) bị bỏ qua trên trang web hiện đại; chữ nhỏ trên Windows có thể kém sắc nét hơn ClearType hệ thống. |
| **Clipboard web** | `helix-servo-shell/Cargo.toml` tắt `default-features` của `servo` nên **không bật `clipboard`**; đồng thời **không cài đặt `ClipboardDelegate`** trong `engine.rs`. `dom_async_clipboard_enabled` mặc định `false`. | [Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/Cargo.toml#L40), [engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L774-L816) | Trang web không đọc/ghi clipboard hệ thống; Async Clipboard API (`navigator.clipboard`) bị tắt. |
| **Media (1080p & YouTube)** | Thiếu `MSE` (`MediaSource`/`SourceBuffer`) và `EME`/DRM trong `servo-script-0.9.0` → YouTube adaptive playback là **`BLOCKED_BY_UPSTREAM`**. Đường `media_benchmark` 1080p (CPU readback + seek `5s`) còn rớt `3,048/5,250` khung (P95 `942.5 ms`). | [PHASE-16-COMPATIBILITY-MATRIX.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-COMPATIBILITY-MATRIX.md), [PHASE-16-MEMORY-BENCHMARK.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-MEMORY-BENCHMARK.md#L48) | Không phát được video thích ứng YouTube; seek liên tục ở 1080p bị giật mạnh. |
| **DevTools** | `helix-servo-shell/Cargo.toml` chưa bật feature `servo/devtools`, và `devtools_server_enabled` mặc định `false`. Chưa có drawer UI hay phím tắt `F12` để mở DevTools. | [Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/Cargo.toml#L40), `servo-config-0.9.0/prefs.rs:125,450` | Không có công cụ kiểm tra DOM/Console/Network cho nhà phát triển ngay trong trình duyệt. |
| **Downloads** | `window.rs:732-734` chỉ gán thông báo `"Downloads not yet wired in engine"` khi nhận `ServoTabEvent::DownloadUnsupported`. `user_data.rs` chỉ lưu/xóa TSV bản ghi (`DownloadsStore`, tối đa `500` mục); chưa nối backend tải tệp mạng của Servo hay hộp thoại chọn thư mục. | [window.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs#L732-L735), [window_ui.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window_ui.rs#L160-L174), [PHASE-16-UI-UX-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-UI-UX-REPORT.md#L76) | Không tải tệp thực qua HTTP/HTTPS được từ trình duyệt. |
| **Toàn màn hình (`F11`)** | `window.rs:1117-1125` chuyển `Fullscreen::Borderless(None)` nhưng **vẫn giữ nguyên thanh chrome điều khiển trên cùng** (`PHASE-16-UI-UX-REPORT.md:75`), không tự ẩn thanh tab/địa chỉ. | [window.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs#L1117-L1125) | Chế độ F11 chưa đạt toàn màn hình nội dung thực sự như trình duyệt desktop. |

---

## 4. Các nghi vấn cần kiểm chứng thêm (`SUSPECTED DEFECTS`)

1. **Nguyên nhân `serviceWorker: PENDING` trong `phase16_web_compat`:** `ServiceWorkerManager::try_activate_registration` (`serviceworker_manager.rs:412`) đang rỗng (`// TODO: implement.`), và quá trình spawn tiến trình riêng cho `ServiceWorkerUnprivilegedContent` đi qua `HelixAppContainerSpawner` (`constellation.rs:2843`) — cần đo log thực tế để tách bạch liệu `PENDING` do chưa hoàn tất `FinishInstall`/`try_activate`, do chặn mạng/script trong `AppContainer`, hay do timeout của `--probe-js`.
2. **Thiếu logo SVG/CSS mask trên Google/MDN/Wikipedia:** Chưa xác định chắc chắn thuộc `resvg 0.50.0` hay xử lý CSS `mask-image`/data-URI trong `servo-layout-0.9.0`.
3. **`youtube_on` timeout kill (`exit=-1`) sau `status=complete`:** Ghi nhận ở `shields_compat_results.txt` Phase 16 — cần tái hiện với log chi tiết shutdown của `Servo` + `MediaBroker`.
4. **Độ lệch dọc ~5 px trên `example.org` sau thay đổi UI Phase 16.1:** Chưa cô lập hết nguyên nhân giữa thay đổi chiều cao nội dung (103 px thay vì 82 px ở 125% DPI) và phông/viewport.
5. **Thay đổi DPI động (`100% ↔ 125% ↔ 150%`) và đổi chủ đề hệ thống khi đang chạy:** `NOT_TESTED` trên phần cứng nhiều màn hình.

---

## 5. Năng lực có sẵn của Servo `0.9.0` chưa khai thác

Chi tiết đầy đủ nằm tại [SERVO_UPSTREAM_INTEGRATION.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SERVO_UPSTREAM_INTEGRATION.md):
- **`devtools` (`servo-devtools =0.9.0`):** Có sẵn, dùng toàn bộ các crate đã có trong đồ thị phụ thuộc hiện tại, hỗ trợ server loopback (`127.0.0.1:7000`), `token`, và `ServoDelegate::request_devtools_connection`.
- **`brotli-compression-stream`:** Crate `brotli 9.1.6` **đã có sẵn** trong `crates/helix-servo-shell/Cargo.lock` → bật không tăng thêm bất kỳ dependency nào.
- **Clipboard:** Đã có `clipboard-win 5.5.1` (`Cargo.toml` Windows) để hiện thực `ClipboardDelegate` mà không cần thêm `arboard`.
- **Các pref `prefs.rs` đang tắt có giá trị cao:** `dom_composition_event_enabled`, `layout_css_font_variations_enabled`, (và `devtools_server_*` khi bật DevTools, `dom_async_clipboard_enabled` khi nối `ClipboardDelegate`).

---

## 6. Ràng buộc bảo mật bắt buộc phải bảo toàn

- **Sandbox tiến trình con:** Giữ nguyên `AppContainer Caps=0`, `Low IL 0x1000`, `Job Object 512 MiB`, `ipc-channel` exact-SID ACL (chặn wildcard `S-1-15-2-1`).
- **Tường trình diễn GPU:** Giữ nguyên `surfman::wgl` + `WGL_NV_DX_interop` (`ADR-0047`); **không** bật `no-wgl`/`mozangle` làm phá vỡ zero-copy D3D11.
- **Ranh giới Rust an toàn:** Giữ `#![forbid(unsafe_code)]` trong `helix-servo-shell` và `crates/helix-adblock`.
- **Quyền riêng tư & DevTools:** DevTools server **chỉ** bind `127.0.0.1` (cổng ephemeral hoặc `127.0.0.1:7000`), mặc định **tắt** khi khởi động, và bắt buộc qua `request_devtools_connection` / `token`.
- **Cô lập dữ liệu & kiểm thử:** Bảo toàn nguyên vẹn `bottles/` (`BOTTLES_LEAKED=0`), tuyệt đối không chạm hồ sơ Brave cá nhân, không vượt cổng đăng nhập/CAPTCHA/anti-bot.
- **2 mục `MEDIUM` bảo mật mở từ Phase 16 (cần đóng trước Public Beta/GA):** `crates/helix-media/src/broker.rs:1324-1363` (va chạm `player_id` liên phiên) và `patches/ipc-channel-0.23.2.diff`; cùng 3 mục `MEDIUM` Shields (`THIRD-PARTY-LICENSES.md`, race `apply_validated_list_update`, `youtube_on` timeout kill).
