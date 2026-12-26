# Báo cáo Phase 16 Shields (`PHASE-16-SHIELDS-REPORT`) — Helix Native Shields (`helix-adblock` / `adblock-rust 0.14.0`)

- **Nhánh làm việc:** `feature/phase-16-compatibility-release` (`HEAD = edaf1ba`, 4 commit Shields trên nền `d5a809e`: `f300243`, `44f3a70`, `d85c258`, `edaf1ba`)
- **Ngày tổng hợp:** `2026-12-26`
- **Thư mục dữ liệu gốc:** `docs/phase-16/data/` · **Ảnh chụp kiểm chứng:** `docs/phase-16/screenshots/shields/`
- **Bảo toàn hiện trạng:** `main @ 36a9fd0` & 19 crate gốc giữ nguyên; `bottles/` giữ nguyên; **`BOTTLES_LEAKED=0`** trong toàn bộ benchmark A–I, 11 site ON/OFF, allowlist check và 2×180s soak.
- **Trạng thái kiểm toán độc lập:** **`PENDING`** — chờ `shields-auditor` (xem Mục 11).

> **Nguyên tắc trung thực:** Tài liệu này **không** tuyên bố ngang bằng đầy đủ với Brave Shields hay uBlock Origin. Mọi số liệu đều trích nguyên văn từ dữ liệu gốc trong `docs/phase-16/data/` và mã nguồn trên nhánh hiện tại.

---

## 1. Tổng quan Kiến trúc (`crates/helix-adblock` & tích hợp Servo)

| Thành phần | Tệp / Crate | Thiết kế chính |
|---|---|---|
| Crate độc lập `helix-adblock` | `crates/helix-adblock/` (`[workspace]` riêng, `MIT OR Apache-2.0`) | Bọc **Brave `adblock-rust =0.14.0`** (`default-features = false`, `features = ["embedded-domain-resolver", "full-regex-handling"]`). Tắt `single-thread` để `adblock::Engine` đạt `Send + Sync`; tắt `css-validation` và `content-blocking` để tránh xung đột `cssparser`/`selectors` với Servo. |
| An toàn bộ nhớ | `crates/helix-adblock/src/lib.rs:14` & `Cargo.toml:21` | `#![forbid(unsafe_code)]`, `unsafe_code = "forbid"`, `clippy::all` + `pedantic` warn. |
| Kiến trúc **Dual Engine** | `crates/helix-adblock/src/engine.rs` (`CompiledEngines`) | Tách riêng `ad_engine` (`easylist-core`, `hosts-core`, ad local list) và `tracking_engine` (`easyprivacy-core`, privacy local list) giúp bật/tắt độc lập `adblock_enabled` và `tracking_protection_enabled`; `cosmetic_filtering_enabled` độc lập. |
| Bền vững hóa cấu hình nguyên tử | `CONFIG_FILE_NAME = "shields_config.cfg"`, `atomic_write_file()` | Ghi qua file `.tmp` + `sync_all()` + `fs::rename()`. Trong chế độ **`--private`**: **0 ghi đĩa** và tắt cập nhật nền (`trigger_background_update()` trả `false`). |
| Cập nhật danh sách an toàn | `apply_validated_list_update()`, `validate_list_bytes()`, `validate_https_update_url()` | Kiểm tra **validate-before-swap**: từ chối payload rỗng, > `32 MiB` (`MAX_LIST_BYTES`), chứa byte NUL, không phải UTF-8 hợp lệ, URL không phải `https://`, hoặc 0 rule hợp lệ. Build engine ứng viên ngoài khóa đọc rồi hoán đổi nguyên tử; lỗi giữ nguyên engine & file cũ. |
| Transport cập nhật có thể cắm ngoài (`ListFetcher`) | `crates/helix-adblock/src/lists.rs:24`, `set_fetcher()` | **Không** liên kết HTTP client trực tiếp để tránh trùng/xung đột TLS stack (`aws-lc-rs` của Servo vs `ring` của `helix-network`). Khi chưa gắn fetcher, `trigger_background_update()` báo trung thực: `"Update fetcher not configured (bundled/local rules active)"` — **không giả lập tải từ xa**. Timeout `15s` (`UPDATE_TIMEOUT`), trần `32 MiB`. |
| Thu thập telemetry có giới hạn | `crates/helix-adblock/src/stats.rs` (`StatsTracker`) | Ring buffer độ trễ `LATENCY_RING_CAPACITY = 1024` mẫu (tính chính xác `median_match_us` và `p95_match_us`), giới hạn `MAX_TRACKED_SITES = 4096` host và trả tối đa `MAX_SNAPSHOT_SITES = 64` host trong `ShieldsStatsSnapshot`. |

```mermaid
flowchart LR
    subgraph Shell["helix-servo-shell (Browser Process)"]
        CLI["CLI Flags\n--disable-shields\n--shields-list / --shields-allow"]
        UI["chrome.rs / input.rs / tabs.rs / window.rs\nShield button + badge (#E85D3F)\nPopover + Alt+S"]
        Svc["HelixShieldsService\n(Send + Sync, Arc)"]
        AdEng["ad_engine\n(EasyList + Hosts)"]
        TrkEng["tracking_engine\n(EasyPrivacy)"]
        Cos["CosmeticPlan\n(CSS-only, <=512 selectors)"]
        CLI --> Svc
        Svc --> AdEng
        Svc --> TrkEng
        Svc --> Cos
        UI <--> Svc
    end
    subgraph ServoNet["patches/servo-net-0.9.0"]
        Hook["fetch/methods.rs:558\nRequestInterceptor::intercept_request"]
        Fix["request_interceptor.rs:35\nrequest.url() -> request.current_url()"]
        Hook --> Fix
    end
    Fix -->|"WebViewDelegate::load_web_resource\n(engine.rs:332)"| Svc
    Svc -->|"Chặn: load.intercept(resp).cancel()"| Fix
    Cos -->|"HeadParsed / Complete\n<style id='helix-shields-cosmetic'>"| Shell
```

---

## 2. Hook Pre-dispatch trên Servo 0.9.0 & Bản vá Redirect Upstream (1 dòng)

- **Điểm chặn pre-dispatch:** `WebViewDelegate::load_web_resource` ([crates/helix-servo-shell/src/engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L332-L352), gọi từ `patches/servo-net-0.9.0/fetch/methods.rs:558` → `request_interceptor.intercept_request(...)`). Khi Shields quyết định chặn, shell thực thi:
  ```rust
  load.intercept(WebResourceResponse::new(url)).cancel();
  ```
  Nhờ chặn **trước khi gửi request ra mạng**, request bị chặn **không bao giờ chạm tới máy chủ quảng cáo/tracker** (kiểm chứng bằng `srv_hits` giảm thực tế từ `23 → 18` trên `A` vs `B`, `112 → 90` trên `D` 5 tab).
- **Lỗi bypass redirect của Servo 0.9.0 & Bản vá 1 dòng:**
  - Trong lần chạy đầu [test_phase16_shields_integration.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/test_phase16_shields_integration.txt), test `live_shields::live_servo_shields_end_to_end` **thất bại** (`assertion left == right failed: left: 2, right: 0`) vì request sau redirect HTTP `301/307` vẫn đi lọt tới server quảng cáo.
  - **Nguyên nhân gốc:** `patches/servo-net-0.9.0/request_interceptor.rs:35` truyền `request.url()` (URL gốc trước redirect) thay vì `request.current_url()` (URL đích hiện tại của từng hop redirect).
  - **Khắc phục (commit `44f3a70`):** đổi đúng **1 dòng**:
    ```diff
    -            url: request.url(),
    +            url: request.current_url(),
    ```
  - Sau khi sửa, `phase16_shields_integration` đạt **`4/4 PASS` (`EXIT=0`)** trong [shields_regression_tests.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_regression_tests.txt).
- **Bảo toàn ngữ nghĩa trình duyệt:** Các navigation top-level (`Destination::Document`) không bao giờ bị chặn bởi Shields (`main-frame navigations are never blocked`, ghi chú rõ trong `soak_idle_shields_180s.txt`). Bộ hồi quy `network_loading` (`2/2 PASS`), `wpt_compat` (`4/4 PASS` — CORS/CSP/Referrer/IndexedDB), `web_platform_apis` (`3/3 PASS` — private isolation/TLS) và `origin_isolation_sop` (`4/4 PASS`) xác nhận redirect `301/307`, CORS, CSP, cookie và TLS vẫn hoạt động nguyên vẹn.

---

## 3. Danh sách Lọc, CLI Flags & Telemetry (`SHIELDS_STATS`)

### 3.1. Bộ quy tắc đóng gói sẵn (`crates/helix-adblock/src/lists.rs`)

| List ID | Định dạng (`ListKind`) | Hằng số nguồn | Dòng quy tắc ứng viên (không phải comment) | Nguồn tham chiếu upstream |
|---|---|---|---:|---|
| `easylist-core` | `AdStandard` (`FilterFormat::Standard`) | `EASYLIST_CORE_RULES` | `58` | `https://easylist.to/easylist/easylist.txt` |
| `easyprivacy-core` | `TrackingStandard` (`FilterFormat::Standard`) | `EASYPRIVACY_CORE_RULES` | `41` | `https://easylist.to/easylist/easyprivacy.txt` |
| `hosts-core` | `Hosts` (`FilterFormat::Hosts`) | `HOSTS_CORE_RULES` | `14` | `https://github.com/StevenBlack/hosts` |
| **Tổng ứng viên / Đang hiệu lực runtime** | — | — | **`113` ứng viên / `active_rule_count = 112` hợp lệ** | Xác nhận ở `shields_ab_bench.txt`, `soak_idle_shields_180s.txt`, `soak_mixed_shields_180s.txt`. |

*Lưu ý minh bạch:* `HOSTS_CORE_RULES` có chứa dòng `0.0.0.0 localhost`; do navigation main-frame không bị chặn nên các tab kiểm thử `http://localhost:18715/...` vẫn tải bình thường. `EASYLIST_CORE_RULES` và `EASYPRIVACY_CORE_RULES` đều chứa các rule ngoại lệ thiết yếu (`@@||googlevideo.com^`, `@@||youtubei.googleapis.com^`, `@@||www.youtube.com/youtubei/`, `@@||s.ytimg.com^`, `@@||i.ytimg.com^`, `@@||accounts.google.com^`, `@@||fonts.googleapis.com^`, `@@||fonts.gstatic.com^`, riêng EasyList thêm `@@||www.gstatic.com^`).

### 3.2. Cờ CLI & Telemetry stdout

- `--disable-shields`: tắt hoàn toàn Shields (`active_rule_count=0`).
- `--shields-list <path>` (hoặc `--shields-list=<path>`, lặp lại được): nạp thêm file EasyList/hosts cục bộ (từ chối giá trị rỗng/thiếu).
- `--shields-allow <host>` (hoặc `--shields-allow=<host>`, lặp lại được): đưa host vào danh sách ngoại lệ (allowlist) phiên chạy (từ chối giá trị rỗng/thiếu).
- `SHIELDS_STATS={...}` (`crates/helix-servo-shell/src/main.rs:175`, định dạng tại `engine.rs:2210`): in JSON một dòng khi thoát gồm `evaluated_requests`, `blocked_requests`, `cosmetic_injections`, `active_rule_count`, `engine_load_ms`, `median_match_us`, `p95_match_us`, `blocked_by_type`, `blocked_by_site`.

### 3.3. Cú pháp chưa hỗ trợ (ghi nhận trung thực)

- **Scriptlet injection (`##+js(...)`)**: **UNSUPPORTED / bỏ qua an toàn** — không bao giờ thực thi JS tùy ý từ filter list; `collect_scriptlet_hosts()` đánh dấu `CosmeticPlan::unsupported_scriptlet_skipped = true`.
- **Procedural cosmetic rules** (`procedural_actions` không phải CSS thuần): **UNSUPPORTED / bỏ qua an toàn**.
- **Tải cập nhật HTTPS trực tiếp mặc định**: **PARTIAL** — đã có validate URL `https://`, timeout `15s`, cap `32 MiB` và hook `ListFetcher`, nhưng **chưa gắn HTTPS fetcher mặc định**.

---

## 4. Lọc Cosmetic CSS Thuần (`crates/helix-adblock/src/cosmetic.rs`)

- **Cơ chế chèn:** Inject idempotent thẻ `<style id="helix-shields-cosmetic" data-helix-shields="1">` vào `document.head || document.documentElement` tại cả `LoadStatus::HeadParsed` lẫn `LoadStatus::Complete` (`crates/helix-servo-shell/src/engine.rs:191, 2192`).
- **Sanitization (`sanitize_selector`):**
  - Từ chối selector rỗng hoặc > `MAX_SELECTOR_LEN = 512` byte.
  - Từ chối ký tự điều khiển / phá ngữ cảnh CSS/HTML: `{`, `}`, `<`, `>`, `;`, `\0`, `\r`, `\n`.
  - Từ chối token nạp tài nguyên/thực thi ngoài: `url(`, `@import`, `expression(`.
- **Giới hạn số lượng:** Sắp xếp, khử trùng lặp và cắt tối đa **`MAX_COSMETIC_SELECTORS = 512`** selector cho mỗi `CosmeticPlan`.
- **Hỗ trợ `$generichide`:** Phản ánh trung thực qua `CosmeticPlan::generic_hide`.

---

## 5. Giao diện Native Shields UI (`src/{chrome,input,tabs,window}.rs`)

- **Commit:** `d85c258` (`phase16_shields_ui`: `6/6 PASS`).
- **Nút Shield & Badge trên thanh công cụ:** Màu nhấn Helix shield **`#E85D3F`** (`ACCENT_SHIELD = Color::rgb(0xe8, 0x5d, 0x3f)` tại `chrome.rs:106`) khi bảo vệ đang bật; chuyển màu muted khi trang đang allowlist hoặc tất cả toggle đều tắt.
- **Popover panel tối (Dark overlay):**
  - Nút bật/tắt theo trang: `"SHIELDS FOR THIS SITE"` (`ShieldsSiteToggle`).
  - 3 toggle toàn cục độc lập: `"AD BLOCK"` (`ShieldsAdblockToggle`), `"TRACKING"` (`ShieldsTrackingToggle`), `"COSMETIC"` (`ShieldsCosmeticToggle`).
  - Thống kê trực tiếp: số request bị chặn của tab hiện tại, tổng phiên, phân nhóm theo loại (`blocked_by_type`).
  - Danh sách bộ lọc + trạng thái cập nhật + nút **`"REFRESH"`** (`ShieldsRefreshLists`) + hiển thị lỗi nội dòng `last_error`.
- **Phím tắt:** **`Alt+S`** (`BrowserShortcut::ToggleShieldsPanel` tại `input.rs:55, 142, 274`) — không rò rỉ phím sang nội dung web.
- **Đếm chặn theo tab (`TabRegistry`):** `blocked_counts: HashMap<ServoTabId, u64>` (`tabs.rs:35, 342-359, 494-506`), tự động reset khi bắt đầu navigation mới hoặc đóng tab (`remove`).

---

## 6. Kết quả Build, Test Suites, Kích thước Binary & Đóng gói Portable

### 6.1. Kiểm thử Unit, Integration, UI & Regression

| Bộ kiểm thử | Nguồn bằng chứng | Kết quả | Thời gian | Ghi chú |
|---|---|---|---:|---|
| `helix-adblock` (`tests/shields_integration.rs`) | [adblock_unit_tests.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/adblock_unit_tests.txt) | **`14/14 PASS`** (`0` fail, `0` ignored) | `0.05s` | Domain/3p/resource-type, redirect security, exception YouTube, atomic update & rollback, private 0 write, concurrent read during swap, independent toggles, cosmetic sanitization, honest fetcher, percentiles. |
| `phase16_shields_integration` *(lần chạy trước bản vá redirect)* | [test_phase16_shields_integration.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/test_phase16_shields_integration.txt) | **`3/4 PASS, 1 FAIL`** *(đã sửa)* | `2.32s` | Tái hiện đúng bug Servo 0.9.0 `request.url()` (`left: 2, right: 0` tại dòng 369). |
| `phase16_shields_integration` *(sau vá `request.current_url()`)* | [shields_regression_tests.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_regression_tests.txt) | **`4/4 PASS`** (`EXIT=0`) | `2.18s` | `live_servo_shields_end_to_end` PASS (`0` request quảng cáo/redirect tới ad server). |
| `phase16_shields_ui` | [test_phase16_shields_ui.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/test_phase16_shields_ui.txt) | **`6/6 PASS`** (`0` fail) | `0.08s` | `Alt+S`, hit test/toggle, màu active vs allowlisted, panel actions, rasterize narrow/desktop/closed, `TabRegistry` counter reset. |
| **Toàn bộ regression (`shields_regression_tests.txt`)** | [shields_regression_tests.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_regression_tests.txt) | **`72/72 PASS` (`15/15` suites `EXIT=0`)** | — | `SHELL_FMT_EXIT=0`; `lib` (13), `phase16_shields_ui` (6), `phase16_shields_integration` (4), `phase16_cli_profile` (11), `phase16_web_compat` (1), `phase16_media_mse` (4), `phase16_memory_perf` (5), `phase16_security_regression` (8), `network_loading` (2), `origin_isolation_sop` (4), `wpt_compat` (4), `web_platform_apis` (3), `sandbox_crash_recovery` (1), `media_hardening_security` (4), `media_sandbox_logonsid_p14_3` (2). |

### 6.2. Kích thước Release `thin-LTO`, DLL cấm & Portable ZIP

| Hạng mục | Trước Shields (`d5a809e`) | Sau Shields (`edaf1ba`) | Chênh lệch | Nguồn |
|---|---:|---:|---:|---|
| `helix-servo.exe` | `115,422,208 B` (`110.08 MiB`) | **`118,417,408 B`** (`112.93 MiB`) | **`+2,995,200 B`** (`+2.86 MiB`, `+2.595%`) | `dumpbin_release.txt` vs `shields_dumpbin_release.txt` |
| `media_benchmark.exe` | `700,416 B` | `700,416 B` | `0 B` | nt. |
| `memory_benchmark.exe` | `33,022,976 B` | `33,022,464 B` | `-512 B` | nt. |
| `FORBIDDEN_DLL_HITS` | `0` | **`0`** | `0` | `shields_dumpbin_release.txt` |
| `COMPANION_DLL_COUNT` | `0` | **`0`** | `0` | `packaging_verify.txt` |
| Portable ZIP (`dist/...zip`) | `42,683,101 B` (`40.71 MiB`) | **`43,552,749 B`** (`41.54 MiB`) | **`+869,648 B`** (`+0.83 MiB`) | `packaging_verify.txt` |
| `ZIP_SHA256` | `42ab3053...2c` | **`9c6dea7d2da266a8cd51a6a050a98af81380cf1a66c523b980ae8a718e0ec346`** | — | `packaging_verify.txt` |
| `EXTRACTED_EXE_SHA256` | `5debc81f...6f` | **`850c6e39b87d8b2e14c5a622ba89d39ab6071f60d769951f234c99078e4df62a`** (`MATCH=True`) | — | `packaging_verify.txt` |
| `AUTHENTICODE_STATUS` | `NotSigned` | **`NotSigned`** | — | `packaging_verify.txt` |
| `LAUNCH_VERSION` / `LAUNCH_HELP` | `PASS` / `PASS` (`624 B`) | **`PASS` / `PASS` (`700 B`)** | `+76 B` (cờ CLI Shields) | `packaging_verify.txt` |

*Ghi chú trung thực về metadata đóng gói:* `packaging_verify.txt` ghi `TIMESTAMP_UTC=2026-12-26T13:55:36Z` và `GIT_HEAD=d5a809e` vì script đóng gói chạy ngay trên binary Release đã build với Shields (`118,417,408 B`, `LAUNCH_HELP_LEN=700`, timestamp tệp `13:55:29Z`) **trước khi** 4 commit `f300243..edaf1ba` (`20:56:56–20:57:01 +07:00` = `13:56:56–13:57:01Z`) được tạo.

---

## 7. Benchmark A/B có Kiểm soát (Kịch bản `A`–`I`)

Nguồn nguyên văn: [shields_ab_bench.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_ab_bench.txt) & `shields_ab_bench.json` (`TIMESTAMP_UTC=2026-12-26T13:57:14Z`, chế độ `-M --headless --private --user-data-dir <temp> --width 1280 --height 800`, `FIRST_PARTY_ORIGIN=http://127.0.0.1:18715`, `AD_TRACKER_ORIGIN=http://127.0.0.1:18716`). **`BOTTLES_LEAKED_SCENARIOS=0`**.

| Kịch bản | `exit` | `status` | `priv_B` (`MB`) | `ws_B` (`MB`) | `cpu%` | `rules` | `load_ms` | `eval` / `blk` / `cos` | `med` / `p95` (µs) | `srv_hits` | `textLen` / `elems` |
|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---|---:|
| `A_DISABLED_AD_HEAVY` | 0 | `complete` | `228,581,376` (`217.99`) | `119,898,112` (`114.34`) | `N/A` | 0 | 0 | 27 / 0 / 0 | 0.9 / 21.5 | `23 (ads=11,trk=5,pg=2,as=1,tp=4)` | 210 / 30 |
| `B_DEFAULT_BUNDLED_AD_HEAVY` | 0 | `head_parsed` | `223,223,808` (`212.88`) | `104,800,256` (`99.95`) | `1.6%` | 112 | 2 | 26 / **5** / 1 | 7.6 / 133.6 | **`18`** `(ads=9,trk=5,pg=0,as=0,tp=4)` | 157 / 31 |
| `C_MULTI_LIST_AD_HEAVY` | 0 | `head_parsed` | `226,050,048` (`215.58`) | `120,918,016` (`115.32`) | `0%` | 2,681 | 7 | 26 / **5** / 1 | 12.7 / 128.9 | **`18`** `(ads=9,trk=5,pg=0,as=0,tp=4)` | 157 / 31 |
| `D_5TABS_AD_HEAVY_OFF` | 0 | `complete` | `231,768,064` (`221.03`) | `122,781,696` (`117.09`) | `0%` | 0 | 0 | 135 / 0 / 0 | 1.0 / 13.5 | `112 (ads=53,trk=25,pg=9,as=5,tp=20)` | 210 / 30 |
| `D_5TABS_AD_HEAVY_ON` | 0 | `head_parsed` | `226,770,944` (`216.27`) | `122,458,112` (`116.79`) | `1.6%` | 123 | 1 | 130 / **25** / 5 | 9.1 / 47.2 | **`90`** `(ads=45,trk=25,pg=0,as=0,tp=20)` | 157 / 31 |
| `E_JS_HEAVY_OFF` | 0 | `complete` | `207,855,616` (`198.23`) | `116,580,352` (`111.18`) | `0%` | 0 | 0 | 16 / 0 / 0 | 1.5 / 22.1 | `15 (ads=6,trk=8,pg=1,as=0,tp=0)` | 2,948 / 610 |
| `E_JS_HEAVY_ON` | 0 | `complete` | `208,261,120` (`198.61`) | `117,485,568` (`112.04`) | `1.6%` | 123 | 0 | 16 / **1** / 1 | 7.6 / 86.8 | **`14`** `(ads=6,trk=8,pg=0,as=0,tp=0)` | 2,948 / 611 |
| `F_IMAGE_GRID_OFF` | 0 | `complete` | `248,213,504` (`236.71`) | `123,457,536` (`117.74`) | `1.6%` | 0 | 0 | 35 / 0 / 0 | 1.5 / 12.5 | `8 (ads=4,trk=2,pg=0,as=0,tp=2)` | 162 / 51 |
| `F_IMAGE_GRID_ON` | 0 | `complete` | `249,286,656` (`237.74`) | `123,768,832` (`118.04`) | `1.6%` | 123 | 1 | 35 / **2** / 1 | 3.7 / 24.7 | **`6`** `(ads=2,trk=2,pg=0,as=0,tp=2)` | 162 / 52 |
| `G_YOUTUBE_OFF` | 0 | `complete` | `281,690,112` (`268.64`) | `147,927,040` (`141.07`) | `148.4%` | 0 | 0 | 56 / 0 / 0 | 2.0 / 13.5 | `N/A` | 0 / 1,181 |
| `G_YOUTUBE_ON` | 0 | `complete` | `254,717,952` (`242.92`) | `143,306,752` (`136.67`) | `81.2%` | 112 | 0 | 51 / **1** / 1 | 9.8 / 343.8 | `N/A` | 0 / 1,316 |
| `H_LIST_OVERHEAD_DEFAULT` | 0 | `head_parsed` | `222,973,952` (`212.64`) | `119,771,136` (`114.22`) | `1.6%` | 112 | 0 | 26 / **5** / 1 | 8.5 / 131.3 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` | 157 / 31 |
| `H_LIST_OVERHEAD_AB_SMALL` | 0 | `head_parsed` | `225,148,928` (`214.72`) | `122,884,096` (`117.19`) | `0%` | 123 | 1 | 26 / **5** / 1 | 6.4 / 65.0 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` | 157 / 31 |
| `H_LIST_OVERHEAD_MULTI_2K` | 0 | `head_parsed` | `225,742,848` (`215.29`) | `122,269,696` (`116.61`) | `0%` | 2,681 | 3 | 26 / **5** / 1 | 7.4 / 83.5 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` | 157 / 31 |
| `I_IDLE_15S_AFTER_FILTER_OFF` | 0 | `complete` | `230,309,888` (`219.64`) | `121,143,296` (`115.53`) | `1.6%` | 0 | 0 | 27 / 0 / 0 | 1.8 / 26.5 | `23 (ads=11,trk=5,pg=2,as=1,tp=4)` | 210 / 30 |
| `I_IDLE_15S_AFTER_FILTER_ON` | 0 | `head_parsed` | `225,447,936` (`215.00`) | `120,668,160` (`115.08`) | `0%` | 123 | 1 | 26 / **5** / 1 | 8.9 / 77.4 | `18 (ads=9,trk=5,pg=0,as=0,tp=4)` | 157 / 31 |

*Phát hiện quan trọng từ A/B:*
- `pg=0, as=0` (pagead/adserver) trên toàn bộ kịch bản ON (`B`, `C`, `D`, `E`, `H`, `I`), chứng minh request bị chặn **trước khi gửi ra mạng**.
- Chi phí nạp rule thấp: `0–2 ms` cho `112–123` rule; **`3–7 ms` cho `2,681` rule** (`C`, `H_MULTI_2K`). Overhead bộ nhớ Private từ `112 → 2,681` rule chỉ `+2.65 MB` (`H_DEFAULT 212.64 → H_MULTI_2K 215.29 MB`).
- Độ trễ khớp trung vị ở các kịch bản chính khoảng `3.7–12.7 µs` (P95 `24.7–133.6 µs`, riêng `G_YOUTUBE_ON` đạt `p95=343.8 µs`).
- Lưu ý: khi chặn `subdocument`/`script`/`image` trên trang test cục bộ `ad_heavy`, Servo đôi khi dừng sự kiện `LoadStatus` ở `head_parsed` thay vì `complete` (`B`, `C`, `D_ON`, `H`, `I_ON`), và `textLen` giảm `210 → 157` kèm `elems +1` (do chèn `<style id="helix-shields-cosmetic">`).
- `G_YOUTUBE`: chỉ kiểm tra HTML shell & endpoint thiết yếu; **không** tuyên bố phát video MSE/EME/DRM.

---

## 8. Tương thích 11 Website Thực tế (`ON` vs `OFF`) & Kiểm tra Allowlist

Nguồn nguyên văn: [shields_compat_results.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_compat_results.txt) & `shields_compat_results.json` (`TIMESTAMP_UTC=2026-12-26T14:01:24Z`, `--timeout-ms 25000 --auto-close-ms 3500`, **`ALLOWLIST_CHECK=PASS`**, **`BOTTLES_LEAKED_RUNS=0`**). Không vượt đăng nhập/CAPTCHA/anti-bot.

| Site | `ON` (class / exit / status) | `OFF` (class / exit / status) | `eval` / `blk` / `cos` (`ON`) | `med` / `p95` µs (`ON`) | `priv_MB` (`ON` / `OFF`) | `png_B` (`ON` / `OFF`) | Ghi chú trung thực |
|---|---|---|---|---:|---:|---:|---|
| `google_search` | `PASS` / 0 / `complete` | `PASS` / 0 / `complete` | 36 / 0 / 1 | 40.7 / 131.5 | 253.5 / 252.42 | 77,581 / 70,499 | `console_err=0` cả hai chế độ. |
| **`youtube`** | **`FAIL` (`process_timeout_killed`) / `-1` / `complete`** | `PARTIAL` (`minimal_dom_text`) / 0 / `complete` | 0 / 0 / 0 *(chết trước khi flush stats)* | 0 / 0 | 339.54 / 337.27 | 61,021 / 60,701 | **`youtube_on` đã đạt `status=complete` và chụp `servo_take_screenshot` (`61,021 B`) nhưng bị timeout kill `-1` lúc thoát (`G_YOUTUBE_ON` trong A/B thoát `exit=0`).** Phát video thích ứng vẫn **`BLOCKED_BY_UPSTREAM`** (thiếu `MSE`/`EME`). |
| `github` | `PASS` / 0 / `complete` | `PASS` / 0 / `complete` | 175 / 0 / 1 | 3.2 / 25.8 | 364.06 / 361.92 | 43,957 / 43,957 | `console_err=0`, `png_B` trùng khớp tuyệt đối. |
| `discord` | `PASS` / 0 / `complete` | `PASS` / 0 / `complete` | 408 / **1** / 1 | 7.4 / 44.5 | 690.62 / 680.25 | 638,597 / 636,852 | Chặn `1` request bên thứ ba; `textLen` `2135` vs `2134`. |
| `wikipedia` | `PARTIAL` (`frame_ready_fallback`) / 0 / `complete` | `PARTIAL` (`frame_ready_fallback`) / 0 / `complete` | 82 / 0 / 1 | 10.5 / 61.7 | 333.71 / 320.10 | 416,157 / 416,266 | Tương đương ON/OFF (`textLen` `77,425` vs `77,813`). |
| `reddit` | `BLOCKED_BY_AUTH` / 0 / `complete` | `BLOCKED_BY_AUTH` / 0 / `complete` | 238 / 0 / 2 | 9.2 / 67.1 | 520.87 / 375.34 | 518,711 / 621,391 | Cổng `js_challenge=1` cả hai chế độ (không bypass). |
| `duckduckgo_images` | `PASS` / 0 / `complete` | `PASS` / 0 / `complete` | 121 / 0 / 1 | 7.7 / 52.0 | 298.67 / 300.41 | 219,762 / 221,450 | Đã kiểm trực quan `duckduckgo_images_{on,off}.png`: **các khung thumbnail lazy-load trống giống hệt nhau ở cả ON lẫn OFF** (lỗi không liên quan Shields); riêng favicon cạnh domain hiển thị trong `OFF` nhưng trống trong `ON` (có thể do timing vì `blocked=0`). |
| `microsoft` | `PASS` / 0 / `complete` | `PASS` / 0 / `complete` | 316 / 0 / 1 | 7.3 / 57.9 | 465.68 / 471.99 | 466,729 / 466,729 | `png_B` trùng khớp tuyệt đối. |
| `amazon` | `PASS` / 0 / `complete` | `PASS` / 0 / `complete` | 86 / 0 / 2 | 9.4 / 53.8 | 409.61 / 444.77 | 629,735 / 740,495 | `console_err=0` cả hai chế độ. |
| `bbc_news` | `PASS` / 0 / `complete` | `PASS` / 0 / `complete` | 213 / 0 / 1 | 7.2 / 43.6 | 281.50 / 312.66 | 365,887 / 521,658 | Đã kiểm trực quan `bbc_news_{on,off}.png`: **nhãn `"ADVERTISEMENT"` hiện trong `OFF` và đã bị ẩn trong `ON` (`cos=1`)**, tiêu đề/ảnh tin bài nguyên vẹn. |
| `gmail` | `BLOCKED_BY_AUTH` / 0 / `complete` | `BLOCKED_BY_AUTH` / 0 / `complete` | 50 / 0 / 1 | 11.8 / 85.7 | 253.02 / 259.71 | 70,689 / 70,897 | Chuyển hướng sang `accounts.google.com/v3/signin/...` (không bypass). |

**Kiểm tra Allowlist cục bộ (`ALLOWLIST_CHECK=PASS`):**
- `local_allowlist_enforced`: `PASS`, `exit=0`, `eval=26`, `blocked=5`, `cos=1`, `srv_hits=18 (ads=9, trk=5, pagead=0, adserver=0, tracking_paths=4)`, `bottles_leaked=False`.
- `local_allowlist_allowed`: `PASS`, `exit=0`, `eval=27`, `blocked=0`, `cos=0`, `srv_hits=23 (ads=11, trk=5, pagead=2, adserver=1, tracking_paths=4)`, `bottles_leaked=False`.

---

## 9. Độ bền `2×180s` Soak với Shields Bật (`>180s: NOT_TESTED`)

Cả hai chạy trên `--private`, GPU WGL-D3D11 (`NVIDIA GeForce RTX 3050 Laptop GPU`, `luid=0xfee3`, `interop=true`), bộ rule mặc định (`112` rules, `load_ms=0`), đúng `180s` (checkpoint `T=0/60/120/180s`).

### 9.1. `BROWSER_IDLE_SHIELDS_180S` ([soak_idle_shields_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_idle_shields_180s.txt))
- **Tabs:** 5 trang cục bộ đa origin (`127.0.0.1`/`localhost`, ports `18715`/`18718`), `procs=5` (`1 browser + 4 renderer`).

| Mốc | `procs` | `priv` (MB) | `ws` (MB) | `ws_priv` (MB) | `cpu` | `threads` | `handles` |
|---|---:|---:|---:|---:|---:|---:|---:|
| `T=0s` | 5 | `322.9` | `293.36` | `106.02` | `N/A` | 140 | 2,166 |
| `T=60s` (`60.3s`) | 5 | `274.94` | `248.67` | `61.01` | `1%` | 125 | 2,157 |
| `T=120s` (`120.2s`) | 5 | `275.01` | `202.57` | `14.91` | `0.8%` | 123 | 2,151 |
| `T=180s` (`180.5s`) | 5 | **`260.93`** | **`194.15`** | **`6.48`** | `0.6%` | 119 | 2,149 |

- **Kết quả:** `delta priv = -61.97 MB` (`slope = -20.66 MB/min`), `delta ws = -99.21 MB`, `EXIT_CODE=0`, `TIMED_OUT=False`, `BOTTLES_LEAKED=False`.
- `SHIELDS_STATS`: `evaluated_requests=10`, `blocked_requests=0`, `cosmetic_injections=5`, `active_rule_count=112`, `engine_load_ms=0`, `median_match_us=47.40`, `p95_match_us=96.10`.

### 9.2. `MIXED_WORKLOAD_SHIELDS_180S` ([soak_mixed_shields_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_mixed_shields_180s.txt))
- **Tabs:** 5 trang cục bộ + `video_480p.html` (`procs=6`: `1 browser + 4 renderer + 1 media`), `posted_messages=33/33` (chỉ `PostMessage` tới HWND riêng, không chiếm focus).

| Mốc | `procs` | `priv` (MB) | `ws` (MB) | `ws_priv` (MB) | `cpu` | `threads` | `handles` |
|---|---:|---:|---:|---:|---:|---:|---:|
| `T=0s` | 6 | `407.25` | `399.45` | `147.75` | `N/A` | 178 | 2,922 |
| `T=60s` (`60.3s`) | 6 | `395.84` | `404.28` | `151.45` | `3.1%` | 154 | 2,892 |
| `T=120s` (`120.1s`) | 6 | `395.47` | `289.34` | `36.52` | `1.5%` | 152 | 2,888 |
| `T=180s` (`180s`) | 6 | **`374.36`** | **`273.51`** | `N/A` | `1.4%` | 147 | 2,881 |

- **Kết quả:** `delta priv = -32.89 MB` (`slope = -10.96 MB/min`), `delta ws = -125.94 MB`, `EXIT_CODE=0`, `TIMED_OUT=False`, `BOTTLES_LEAKED=False`.
- `GPU_MEDIA_STATS`: `active_pools=0`, `in_use_slots=0`, `gpu_frames_ready=91`, `gpu_frames_presented=93`, **`cpu_fallback_frames=0`**, **`cpu_readback_frames=0`**.
- `SHIELDS_STATS`: `evaluated_requests=12`, `blocked_requests=0`, `cosmetic_injections=6`, `active_rule_count=112`, `engine_load_ms=0`, `median_match_us=39.30`, `p95_match_us=62.50`.
- **Giới hạn:** Thời gian chạy **>180s: `NOT_TESTED`**. Lưu ý cả 2 bài soak đều chạy với trang nội bộ sạch (`blocked_requests=0`) nên soak dài hạn dưới lưu lượng chặn quảng cáo nặng liên tục cũng chưa được kiểm chứng (`NOT_TESTED`).

---

## 10. Tuân thủ Giấy phép (`MPL-2.0` & Bộ lọc) & Bảng Năng lực Trung thực

### 10.1. Giấy phép (`crates/helix-adblock/THIRD-PARTY-LICENSES.md`)
- Wrapper **`helix-adblock`**: **`MIT OR Apache-2.0`** (đồng nhất toàn repo Helix Engine).
- **`adblock-rust` (`adblock 0.14.0`)**: **`MPL-2.0`** (file-level copyleft). Được dùng **nguyên bản không chỉnh sửa** qua crates.io; kết hợp vào "Larger Work" với mã `MIT OR Apache-2.0` được phép. Nếu sửa đổi hoặc tái phân phối mã nguồn file MPL-2.0, phải giữ nguyên giấy phép MPL-2.0, thông báo bản quyền và hướng dẫn truy xuất mã nguồn gốc.
- **Filter lists:** `EasyList Core` & `EasyPrivacy Core` tham chiếu chuẩn **CC BY-SA 3.0 / GPLv3+** (gói đóng sẵn là tập rule khởi động nhỏ gọn; nếu nạp/tải bộ upstream đầy đủ phải tuân thủ attribution & share-alike tương ứng); `Hosts Core` tham chiếu `StevenBlack/hosts` (**MIT License**).

### 10.2. Bảng Trạng thái Năng lực Trung thực (Không tuyên bố ngang bằng Brave/uBO)

| Năng lực | Trạng thái | Ghi chú thực tế |
|---|---|---|
| Chặn request mạng (domain, 3rd-party, resource type, hosts format) | **`PASS`** | Dual `Engine`, pre-dispatch `load_web_resource`, `14/14` + `4/4` PASS. |
| Chặn redirect chain (`301`/`307`) | **`PASS`** | Đã vá 1 dòng `request.url() -> request.current_url()` tại `request_interceptor.rs:35`. |
| Toggle độc lập Ad Block / Tracking / Cosmetic & Allowlist theo site | **`PASS`** | `ALLOWLIST_CHECK=PASS`, `0` ghi đĩa trong `--private`. |
| Lọc Cosmetic CSS thuần (sanitized, capped `512`, idempotent) | **`PASS`** | Xác minh ẩn nhãn `"ADVERTISEMENT"` trên BBC News ON vs OFF. |
| Scriptlet injection (`##+js(...)`) & Procedural cosmetic rules | **`PARTIAL` *(UNSUPPORTED / skipped)*** | Bỏ qua an toàn, không thực thi JS tùy ý. |
| Cập nhật HTTPS filter list trực tiếp | **`PARTIAL`** | Validate URL/size/rollback & hook `ListFetcher` xong; **chưa gắn HTTPS fetcher mặc định**. |
| Giao diện Native Shields UI (nút, badge `#E85D3F`, popover, `Alt+S`) | **`PASS`** | `phase16_shields_ui` `6/6 PASS`. |
| Tương thích 11 website thực tế ON vs OFF | **`CONDITIONAL PASS`** | `7 PASS / 1 PARTIAL / 2 BLOCKED_BY_AUTH / 1 FAIL timeout (-1) YouTube ON`. |
| Phát video thích ứng YouTube (`MSE`/`EME`/DRM) | **`FAIL` / `BLOCKED_BY_UPSTREAM`** | Giới hạn của `servo = "=0.9.0"`, không do Shields. |
| Soak `180s` (Idle & Mixed) với Shields | **`PASS` *(tải sạch `blocked=0`)*** | Cả hai giảm bộ nhớ, `EXIT_CODE=0`, `BOTTLES_LEAKED=False`. |
| Soak `>180s` & soak tải quảng cáo nặng liên tục | **`NOT_TESTED`** | Ngoài phạm vi Phase 16 Shields. |
| Ngang bằng đầy đủ với Brave Shields / uBlock Origin | **KHÔNG TUYÊN BỐ** | Thiếu full default lists, live HTTPS fetcher, scriptlets, procedural filters, `$redirect` resource payloads. |

---

## 11. Kiểm toán độc lập Shields (`shields-auditor`)

- **Trạng thái kiểm toán Shields:** **`CONDITIONAL PASS`** *(độc lập, read-only trên `d5a809e..edaf1ba`, 4 commit; `git status --short` giữ nguyên, `0` tệp mã nguồn bị sửa)*.
- **Kết luận phát hành cuối cùng:**
  - **Internal Preview / Research Portable (Windows x64, unsigned):** **`CONDITIONAL GO`**
  - **Public Beta / GA:** **`NO-GO`** *(do 3 mục `MEDIUM` Shields mới dưới đây + các mục tồn đọng từ Phase 16 Core: `broker.rs:1324-1363`, `patches/ipc-channel-0.23.2.diff`, `NotSigned`, test máy Windows sạch, GitHub Actions cloud CI, soak `>180s`, `MSE`/`EME`)*.

### 11.1. Phát hiện theo mức độ nghiêm trọng

- **`BLOCKER` / `HIGH`:** **Không có (`0`).**
- **`MEDIUM` (3 mục Shields mới; các mục Phase 16 Core cũ vẫn mở):**
  1. **Thiếu thông báo `MPL-2.0` & filter list trong gói `dist/` portable** (`dist/helix-browser-phase16-win64-portable/{DEPENDENCY-MANIFEST.txt,README-PORTABLE.md}`): `crates/helix-adblock/THIRD-PARTY-LICENSES.md` chính xác và `adblock =0.14.0` (`MPL-2.0`) được liên kết vào `helix-servo.exe`, nhưng thư mục `dist/` chưa đóng gói kèm `THIRD-PARTY-LICENSES.md`, ghi công `MPL-2.0` / EasyList / EasyPrivacy / StevenBlack và hướng dẫn CLI `--disable-shields` / `--shields-list` / `--shields-allow`.
  2. **Race lost-update / split-state khi gọi `apply_validated_list_update` đồng thời** (`crates/helix-adblock/src/engine.rs:742-795`, `crates/helix-adblock/src/lists.rs:340-353`): `lists` được clone dưới read lock, compile không khóa, sau đó khóa ghi `engines` và `lists` được lấy tách biệt. Hai lần cập nhật đồng thời (thủ công + nền) có thể ghi đè mất một bản hoặc ghép engine A với metadata danh sách B. Ngoài ra `atomic_write_file` dùng tên tệp tạm cố định `{name}.tmp` thay vì tên duy nhất.
  3. **`youtube_on` bị timeout kill (`exit=-1`) trong bộ kiểm thử tương thích 11 site** (`docs/phase-16/data/shields_compat_results.txt`): đạt `status=complete`, `elems=1317`, `png_B=61021`, nhưng bị dừng ở `--timeout-ms 25000` trước khi xuất `SHIELDS_STATS` (`eval=0, blocked=0`). *(Trong A/B, `G_YOUTUBE_ON` thoát mã `0` với `eval=51, blocked=1, p95=343.8 µs`; nguyên nhân gốc khiến luồng thoát treo vẫn chưa xác minh).*
- **`LOW` (6 mục):**
  1. **`0.0.0.0 localhost` trong `HOSTS_CORE_RULES`** (`crates/helix-adblock/src/lists.rs:195`): main-frame nav bỏ qua bộ lọc nên trang vẫn mở, **nhưng subresource cục bộ `http://localhost:...` (CSS/JS/XHR/media) sẽ bị chặn**.
  2. **Cú pháp luật multi-list A/B chứa số cổng nên không tăng số chặn** (`tools/phase16_shields_eval.ps1:877-883,894-897`, `shields_ab_bench.txt`): `||127.0.0.1:18716/...` có kèm port; `C_MULTI_LIST_AD_HEAVY` và `H_LIST_OVERHEAD_MULTI_2K` chặn đúng 5 đường dẫn bundled giống `B_DEFAULT_BUNDLED_AD_HEAVY` (`srv_hits=18`, `ads=9, trk=5, tp=4`).
  3. **Ghi nhận log cũ & lệch nhỏ tài liệu:** `PHASE-16-RELEASE-READINESS.md:71,78` trước kiểm toán vẫn ghi `G12 | PENDING_AUDIT` *(đã sửa đồng bộ sau kiểm toán)*; `test_phase16_shields_integration.txt` lưu chủ đích kết quả trước vá redirect (`3/4 PASS, 1 FAIL`), bản `4/4 PASS` nằm trong `shields_regression_tests.txt`; `packaging_verify.txt` ghi `GIT_HEAD=d5a809e` vì chạy ngay trước commit `f300243..edaf1ba` (kích thước `118,417,408 B` và `HELP_LEN=700` khớp).
  4. **`mutate_config` giữ write lock `config` xuyên qua `sync_all()` I/O** (`crates/helix-adblock/src/engine.rs:872-886`): không deadlock, nhưng ổ đĩa chậm có thể làm chậm read lock `config()` trong `evaluate_network_request`.
  5. **TOCTOU nhỏ khi kiểm kích thước ở `load_local_list_file`** (`crates/helix-adblock/src/lists.rs:285-296`): gọi `fs::metadata` trước `fs::read` (vẫn từ chối sau khi đọc nếu vượt `32 MiB`).
  6. **Phòng thủ chiều sâu cosmetic CSS & phạm vi soak:** `cosmetic.rs:34-48` + `engine.rs:2192` (`json_quote_str` + `s.textContent`) chặn chắc JS/`</style>` breakout và bỏ qua `##+js(...)`/procedural rules, nhưng chưa lọc CSS escape (ví dụ `\75 rl(`) hay `/*`. Hai bài soak `180s` đều chạy trang sạch (`blocked_requests=0`; `ws_priv=N/A` tại `T=180s` trong Mixed soak), do đó **soak tải chặn nặng và `>180s` đều là `NOT_TESTED`**.

### 11.2. Hạng mục đã xác minh sạch (`INFO`)

- `#![forbid(unsafe_code)]` (`crates/helix-adblock/src/lib.rs:14`, `Cargo.toml:21`); **`0`** `unsafe`, `transmute`, `.unwrap()`, `.expect()`, `panic!`, `unreachable!`, `todo!`, `unimplemented!` trong `crates/helix-adblock/src/*.rs` và toàn bộ diff `crates/helix-servo-shell/src/`.
- `adblock 0.14.0` với `full-regex-handling` dùng `regex::Regex` tuyến tính (`adblock-0.14.0/src/filters/network.rs:782-798`); **`0`** `fancy-regex` trong cả hai `Cargo.lock`.
- Các borrow `RefCell<DelegateState>` trong `crates/helix-servo-shell/src/engine.rs` được drop trước khi gọi `shields.*`, `evaluate_javascript` và `load.intercept(...).cancel()`.
- `patches/servo-net-0.9.0/request_interceptor.rs:35`: vá 1 dòng `request.url()` → `request.current_url()` (chỉ kiểm subresource redirect, không chạm main-frame nav).
- Chế độ riêng tư (`--private`): `storage_dir = None`, `0` ghi đĩa, `trigger_background_update()` trả `false`, `BOTTLES_LEAKED=0` trên mọi lần chạy.
- 7 crate mới trong `Cargo.lock` khớp giấy phép (`adblock 0.14.0` `MPL-2.0`, `addr 0.15.6` `MIT/Apache-2.0`, `flatbuffers 25.12.19` `Apache-2.0`, `helix-adblock 0.1.0` `MIT OR Apache-2.0`, `psl 2.1.284` `MIT/Apache-2.0`, `psl-types 2.0.11` `MIT/Apache-2.0`, `seahash 4.1.0` `MIT`).
- Đối chiếu chéo toàn bộ 11 báo cáo tiếng Việt với `docs/phase-16/data/*`: **`0` sai lệch số liệu**.
- Vệ sinh repo: `HEAD=edaf1ba`, `main=36a9fd0`, `279c9b2` là ancestor của `HEAD`, `ROOT_DIFF_LEN=0` (19 crate gốc nguyên vẹn), `bottles/` còn đúng `7` tệp, `dist/` untracked, `11` tệp `.md` không rỗng trong `docs/phase-16/`, `PHASE-16-{MEDIA,STABILITY}-REPORT.md` không đổi so với `d5a809e`, `0` tiến trình `helix-servo.exe`/`helix.exe` sót lại.

### 11.3. Tổng hợp cổng `G1`–`G12` sau Shields

| Cổng | Trạng thái | Ghi chú / Thay đổi |
|---|---|---|
| `G1–G3` | **`PASS`** | Không đổi (`ADR-0049`, `bottles/` 7 tệp, CLI/profile `11/11`). |
| `G4` | **`PARTIAL`** | Trước Shields 14 site `4/6/1/3/0`; sau Shields 11 site `7 PASS / 1 PARTIAL / 2 BLOCKED_BY_AUTH / 1 FAIL (youtube_on timeout -1)`; `ALLOWLIST_CHECK=PASS`. |
| `G5` | **`PASS` *(non-DRM)*** | Không đổi (`phase16_media_mse` `4/4`, `gpu_frames_ready=91, cpu_fallback=0, cpu_readback=0` trong Mixed Shields soak). |
| `G6` | **`PASS` *(có ghi chú)*** | Overhead Shields A/B đã đo (`+2.65 MB` cho `2,681` rule, nạp `3–7 ms`). |
| `G7` | **`PARTIAL` *(180s)*** | `2×180s` Shields soak `EXIT_CODE=0`, giảm `Priv` (`-61.97 MB`, `-32.89 MB`), `blocked_requests=0`; **`>180s` & soak tải chặn nặng: `NOT_TESTED`**. |
| `G8` | **`CONDITIONAL PASS`** | Đã vá redirect bypass, `0` unsafe/unwrap, private 0-write; còn 2 mục `MEDIUM` cũ + race `apply_validated_list_update`. |
| `G9` | **`PASS`** | `72/72` regression (`15/15` suites), `14/14` adblock, `6/6` UI, `118,417,408 B` (`+2.86 MiB`). |
| `G10` | **`PASS` *(unsigned / Preview)*** | `OVERALL_STATUS=PASS`, `FORBIDDEN_DLL_HITS=0`, `COMPANION_DLL_COUNT=0`, `NotSigned`; **cần thêm `THIRD-PARTY-LICENSES.md` (`MPL-2.0`) & hướng dẫn CLI Shields vào `dist/` trước Beta/GA**. |
| `G11` | **`LOCAL_PASS` / Cloud `NOT_TESTED`** | Không đổi. |
| `G12` | **`CONDITIONAL PASS`** | `code-auditor-p16` + `shields-auditor` đều **`CONDITIONAL PASS`**, `0` tuyên bố sai lệch. |
