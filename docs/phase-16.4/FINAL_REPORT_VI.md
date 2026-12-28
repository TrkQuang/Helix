# BÁO CÁO TỔNG KẾT PHASE 16.4 — HELIX BROWSER
## Deep Web Compatibility, Servo 0.9.0 Surgical Patches, 25-Site Matrix & Streaming Media

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Baseline đầu Phase 16.4:** `58ccaf7` (Phase 16.3)
- **Kiến trúc bất biến:** Helix Purple UI, Rust-first, Servo `0.9.0` Chromium-free (0 Chromium / WebView2 / CEF / Electron / Wry / FFmpeg / GStreamer), `#![forbid(unsafe_code)]` tại `helix-servo-shell`, `helix-adblock`, và `crates/helix-media/src/fmp4.rs`, Windows AppContainer (`Caps=0`, Low IL, Job Object `512 MiB`, ACL exact-SID), WMF + D3D11 zero-copy, `FORBIDDEN_DLL_HITS = 0`.
- **An toàn Git:** Chỉ commit cục bộ trên `feature/phase-16-compatibility-release`. **KHÔNG** push, merge, PR, rebase/reset. `main` giữ nguyên tại **`36a9fd0`**, `bottles/` và `dist/` không bị động chạm (`BOTTLES_LEAKED = 0`).

---

## 1. Tóm tắt Kết quả 3 Workstream

### Workstream 1 — Đánh giá Servo & Bản vá Phẫu thuật (ADR)
Chi tiết: [`SERVO_UPGRADE_AND_PATCH_ANALYSIS.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/SERVO_UPGRADE_AND_PATCH_ANALYSIS.md)
- **Quyết định (ADR):** **GIỮ `servo = "=0.9.0"`** (phiên bản mới nhất trên crates.io; `getservo.dev` v0.10.0 là công cụ khác không liên quan) kèm các bản vá cục bộ nhỏ, an toàn trên Windows MSVC. Không bật `subtlecrypto` trong Phase 16.4 (41 dep phụ, có 2 pre-release, `zalo_web` vẫn vướng `do open indexeddb zlocalstorage undefined`).
- **Bản vá đã áp dụng:**
  1. **Multi-label PSL cho 3P cookie/referrer** (`patches/servo-net-0.9.0/http_loader.rs`): thay `rsplit('.').take(2)` bằng `reg_suffix` (tái sử dụng `public_domains.txt` có `.com.vn`, `.org.vn`, `.gov.vn`, `.edu.vn`, `.net.vn`, `.co.uk`, `.co.jp`, `.com.au`, `.com.sg`) + kiểm tra IP literal. Đóng mục `MEDIUM #2` từ kiểm toán Phase 16.3.
  2. **Chuẩn hóa `Accept-Language` & `navigator.language` tiếng Việt** (`patches/servo-net-0.9.0/fetch/methods.rs:35,59,259`, `http_loader.rs:1652`, `src/engine.rs`): gửi `Accept-Language: vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7` và đặt `intl_locale_override = "vi-VN"` (vẫn tôn trọng header tác giả, giữ UA mặc định `Firefox/153.0`, không giả mạo `Sec-CH-UA*`).
  3. **Sửa nguy cơ panic `@container`** (`src/engine.rs`): đặt `layout_css_container_queries_enabled: false` vì `ServoDangerousStyleElement::query_container_size()` là `todo!()` tại `servo-script-0.9.0/layout_dom/servo_dangerous_style_element.rs:466-468`.
  4. **Retry có giới hạn khi chụp ảnh gặp redirect quảng cáo** (`src/engine.rs:2335-2485`): `MAX_ATTEMPTS = 3` khi gặp `navigation superseded during screenshot`, giữ nguyên guard `navigation_generation`.
  5. **Làm sạch patch UTF-8:** loại bỏ nhiễu `.cargo-ok` khỏi `patches/servo-net-0.9.0.diff`; chuyển `patches/servo-constellation-0.9.0.diff` từ UTF-16LE sang UTF-8 không BOM (`36,453 B`).

### Workstream 2 — Ma trận 25 Website Thực tế & ABPVN Việt Nam
Chi tiết: [`WEB_COMPAT_25_MATRIX.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/WEB_COMPAT_25_MATRIX.md) · Harness: [`tools/phase16_4_compat_25.ps1`](file:///C:/GiaThuanFile/Helix/helix/tools/phase16_4_compat_25.ps1)

| Chỉ số (25 trang × Shields ON/OFF = 50 lượt) | BEFORE | AFTER | Ghi chú |
|---|---:|---:|---|
| `navigator.language === "vi-VN"` (ON có probe) | `0/23` (`en-US`) | **`23/23`** | Google, YouTube, Reddit, Microsoft, Spotify (`/intl-vi/`) tự bản địa hóa tiếng Việt |
| Tổng `console.error` thật (`[tab-N console.error]`) | `7` (3 ON / 4 OFF) | **`6`** (3 ON / 3 OFF) | Sửa regex loại false-positive `reddit` `data:` URL; `google` OFF hết lỗi `document.fonts.check` |
| Tổng `console.warn` thật | `2` | **`1`** | |
| `vnexpress` ON số request bị chặn | `43` | **`49`** | Chặn sạch `la2.vnecdn.net`, `adp.vnecdn.net`, `imasdk.googleapis.com`; giữ nguyên `s1.vnecdn.net` |
| `thanhnien` ON số request bị chặn | `5` (`sblk=15`) | **`8`** (`sblk=8`) | Chặn thực tế 8 tracker/ad (`static.amcdn.vn`, `sdk.mrf.io`, `deqik.com`, `onthe.io`, `prod.uidapi.com`, `admicro`, `gtag`, `gtm`), `60/60` ảnh giữ nguyên, `12.6s` (OFF không còn timeout). *(Lưu ý nhân quả chính xác: ở ảnh `after/thanhnien_shields_off.png` hai banner `TH trueFOOD` & `BCONS` cũng không hiện kèm log `admerrorload/arferrorload`, nên chưa thể quy toàn bộ việc biến mất banner cho riêng Shields ON.)* |
| `youtube_watch` ON | `64 KB` (41s, `probe=none`) | **`466 KB`** (`27.8s`) | Hydrate đầy đủ giao diện tiếng Việt (video vẫn báo không phát được do thiếu MSE) |
| `vnexpress` OFF screenshot | `0 B` (`exit=1`) | **`108 KB`** (`exit=0`) | Chụp được qua `frame_ready_fallback` |
| `bottles_leaked` / `stray_procs` | `false` / `0` | **`false` / `0`** | |

**Phân loại trung thực AFTER (25 trang):**
- **`PASS`:** **`11`** (`google`, `discord`, `facebook`, `amazon`, `microsoft`, `chatgpt`, `notion`, `thanhnien`, `tiki`, `figma_landing`, `cloudflare_docs`)
- **`PARTIAL`:** **`9`** (`youtube_home`, `youtube_search`, `github`, `reddit`, `wikipedia`, `mdn`, `vnexpress`, `shopee`, `spotify_landing`)
- **`BLOCKED_BY_AUTH` / Gate:** **`2`** (`gmail`, `stackoverflow`)
- **`BLOCKED_BY_UPSTREAM` / Mạng:** **`3`** (`youtube_watch` thiếu MSE, `zalo_web` thiếu WebCrypto + `zlocalstorage`, `bbc` `client error (Connect)`)

**Ghi nhận trung thực các điểm bất thường / hồi quy cần theo dõi Phase 16.5:**
- `github` ON/OFF: header + dải cầu vồng hiển thị nhưng vùng hero trắng (`47 KB` vs `191 KB` BEFORE; giống nhau ON & OFF — nghi do `layout_css_container_queries_enabled=false` hoặc timing `8s`).
- `reddit` ON/OFF: cả 2 lượt dính `?js_challenge=1` và đóng/crash tab trong lúc chụp (`0 B`, `exit=1`).
- `vnexpress` ON: retry vẫn gặp `navigation superseded during screenshot` (`gen 4 → 5`, `0 B`).
- `spotify_landing` ON (`22 KB` spinner) vs OFF (`119 KB` header tiếng Việt + cookie banner).
- `shopee`: cả ON & OFF đều dừng ở spinner tải (`148 KB`, timeout `48–49s`), xác nhận BEFORE `/verify/traffic` không phải false-positive từ `gtm.js`.

### Workstream 3 — Mute Tab WASAPI Thật, DOM Fullscreen, fMP4 & Hardware Media
Chi tiết: [`MEDIA_AND_STREAMING_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/MEDIA_AND_STREAMING_REPORT.md)
- **Mute Tab thật qua WASAPI theo PID/session:**
  - `crates/helix-media/src/broker.rs`: bổ sung `MuteRegistry`, `set_session_mute_by_pid`, `set_all_mute`, `active_players_for_pid`, `is_pid_muted`, `is_global_muted`, `active_player_pids`, `clear_pid_mute`, tự truyền `SetMute(true)` cho player mới trong tab đang tắt tiếng và dọn sạch khi đóng/ngắt kết nối.
  - `crates/helix-media/src/wasapi.rs`: tách `effective_audio_gain(volume, muted)`.
  - `patches/servo-constellation-0.9.0/`: bổ sung `webview_content_process_pids(WebViewId) -> Vec<u32>`.
  - `crates/helix-servo-shell/src/{media_backend.rs,engine.rs,window.rs}`: đấu nối `apply_tab_mute` thật vào `ContextMenuCmd::TabToggleMute` (báo trung thực nếu process chia sẻ hoặc WebAudio còn ở `DummyBackend`).
- **DOM `requestFullscreen()`:** tách bạch `browser_fullscreen` (`F11`) và `dom_fullscreen`; ẩn toàn bộ Chrome/sidebar/devtools; nhấn `Esc` thoát gọn và khôi phục trạng thái trước đó. Ghi nhận trung thực widget `<video controls>` native bị tắt upstream trong Servo `0.9.0` (`htmlmediaelement.rs:354-399`).
- **Hạ tầng ISO BMFF Fragmented MP4 (`fMP4`) thuần Rust an toàn:** `crates/helix-media/src/fmp4.rs` (`#![forbid(unsafe_code)]`) parse `ftyp`/`moov`/`moof`/`mdat`, `tfdt` v0/v1, `trun`, kiểm soát `Fmp4Limits` + `Fmp4SegmentBuffer` + fuzz 500 mẫu dị dạng (0 panic). Không tạo shim giả `window.MediaSource`; MSE/EME (Widevine) ghi rõ `BLOCKED_BY_UPSTREAM` kèm lộ trình.
- **Đo thực tế GTX 1650 (`docs/phase-16.4/data/media_1080p60.txt`):**
  - `--d3d11-bench` (1080p, 30 frames): `B: NV12 Shared (vram=30/30)` đạt Med **`1.75 ms`**, P95 **`5.71 ms`**, **`281.2 FPS`**; `C: NV12+GPU VP (shared)` đạt Med **`3.52 ms`**, P95 **`11.07 ms`**, **`154.6 FPS`**, **Copy BW `0.0 MiB/s`** (vượt xa ngưỡng 60 fps `16.67 ms`).
  - `--seek-loop-secs 15 --soak-res 1080p`: `decoded=360 dropped=198 underruns=0 loops=5 hw_decode=true p95_drift_ms=86.4 errors=0`, `SOAK_CLEAN_SHUTDOWN running=false` — **nguyên nhân đã xác minh:** fixture tích hợp là `1080p@30fps` và `run_seek_loop_soak` (`media_benchmark.rs:435-458`) chưa gọi `broker.configure_gpu_target(...)` nên chạy qua CPU readback (~`20.1 FPS`). Đã ghi nhận trung thực là mục ưu tiên Phase 16.5.

---

## 2. Nghiệm thu Chất lượng, Bảo mật & Build Release
Chi tiết: [`SECURITY_AND_TEST_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/SECURITY_AND_TEST_REPORT.md)
- **Tổng test PASS:** **`147/147`** (`0 failed`, `0 ignored`):
  - `helix-adblock`: `19/19` (`clippy -D warnings`: 0 lỗi, 0 cảnh báo)
  - `helix-sandbox`: `8/8` (`clippy -D warnings`: 0 lỗi, 0 cảnh báo)
  - `helix-media --lib`: `19/19` (0 cảnh báo trong `fmp4.rs`/`broker.rs`/`wasapi.rs`/`lib.rs`)
  - `helix-servo-shell --lib` (`--features servo-engine --release`): `28/28`
  - 7 bộ integration test: `48/48`
  - `phase16_cli_profile`: `11/11`
  - `phase16_shields_ui`: `6/6`
  - `phase16_security_regression` (**FULL `--features servo-engine --release`**): **`8/8`** (đóng luôn `MEDIUM #3` của kiểm toán Phase 16.3)
- **Clippy `helix-servo-shell --features servo-engine --release --all-targets -- -D warnings`:** **0 lỗi, 0 cảnh báo**.
- **Release `thin-LTO` `helix-servo.exe`:** **`122,291,712 B`**, `MACHINE=0x8664`, `SUBSYSTEM=2 (Windows GUI)`, `DLL_COUNT=42`, **`FORBIDDEN_DLL_HITS=0`**, **`BOTTLES_LEAKED=0`**.
- **Static safety audit:** **`UNSAFE_HITS=0`**, **`TRANSMUTE_HITS=0`**.

---

## 3. Kiểm toán Độc lập (`Independent Phase 16.4 Auditor`)

- **Kết luận:** **`PASS WITH NOTES`** (**`0 HIGH`**, `1 MEDIUM` — đã sửa ngay trước commit, `4 LOW`, `3 INFO`).
- **`MEDIUM` đã sửa:** Loại bỏ hunk `.cargo-ok` cũ khỏi `crates/helix-servo-shell/patches/servo-constellation-0.9.0.diff:1-8` (file sạch UTF-8 không BOM LF).
- **Xác nhận độc lập:** `#![forbid(unsafe_code)]` trên `fmp4.rs`, `helix-servo-shell`, `helix-adblock`; không có shim `window.MediaSource` giả; Mute Tab đấu nối thật `window.rs` → `engine.rs` → `media_backend.rs` → `broker.rs` → `wasapi.rs`; `147/147` test khớp log gốc; `FORBIDDEN_DLL_HITS = 0`, `UNSAFE_HITS = 0`, `main == 36a9fd0`.
- **`LOW`/`INFO` ghi nhận trung thực:** Đã chuẩn hóa câu chữ nhân quả trên `thanhnien` (`blk=5` vs `sblk=15` BEFORE; `after/thanhnien_shields_off.png` cũng thiếu 2 banner), ghi chú `microsoft` ON có `probe=none` (`213,808 B` / `43.8s`), giữ nguyên 5 dòng rustfmt chưa stage ở `ime.rs`, để Phase 16.5 xử lý `configure_gpu_target` cho `media_benchmark` seek-loop soak, `github` blank hero, `reddit` `?js_challenge=1`, `vnexpress` ON `gen 4→5` screenshot retry, collapse khoảng trắng banner `thanhnien`, và lưu log `clippy` riêng.

---

## 4. Danh sách 5 Báo cáo Phase 16.4
1. [`FINAL_REPORT_VI.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/FINAL_REPORT_VI.md)
2. [`SERVO_UPGRADE_AND_PATCH_ANALYSIS.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/SERVO_UPGRADE_AND_PATCH_ANALYSIS.md)
3. [`WEB_COMPAT_25_MATRIX.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/WEB_COMPAT_25_MATRIX.md)
4. [`MEDIA_AND_STREAMING_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/MEDIA_AND_STREAMING_REPORT.md)
5. [`SECURITY_AND_TEST_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/SECURITY_AND_TEST_REPORT.md)
