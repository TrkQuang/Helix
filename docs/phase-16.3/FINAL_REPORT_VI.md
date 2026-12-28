# BÁO CÁO TỔNG KẾT PHASE 16.3 — HELIX BROWSER

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Baseline đầu Phase 16.3:** `9b318b9`
- **Kiến trúc bất biến:** Helix Purple UI, Rust-first, Servo `0.9.0` (0 Chromium / WebView2 / CEF / Electron / Wry), `#![forbid(unsafe_code)]` ở `helix-servo-shell` và `helix-adblock`, Windows AppContainer (`Caps=0`, Low IL, Job Object `512 MiB`, ACL exact-SID), WMF + D3D11 zero-copy, `FORBIDDEN_DLL_HITS = 0`.
- **An toàn Git:** Chỉ commit cục bộ trên `feature/phase-16-compatibility-release`. **KHÔNG** push, merge, PR, rebase/reset. `main` giữ nguyên tại **`36a9fd0`**, `bottles/` giữ nguyên (`BOTTLES_LEAKED = 0`).

## 1. Các Milestone Commit trên `feature/phase-16-compatibility-release`

| Commit | Milestone | Nội dung chính |
|---|---|---|
| `0eb9c14` | M1 (WS3) | Đóng backlog kiểm toán Phase 16 / 16.2 / Shields (`devtools.rs` single-pass placeholder, `downloads.rs` MotW trước rename & conflict limit, `winit-0.30.13.diff`, `helix-media` `sandbox.rs`/`broker.rs`, `helix-adblock` race & license). |
| `742e9f7` | M2 (WS1) | Ẩn CMD bản Release (`windows_subsystem = "windows"`), khóa log sau `--verbose`/`HELIX_LOG`, xóa polling `250 ms`, chuyển `ControlFlow::Wait`, GPU `CachedGpuTex` + `AlphaQuadRenderer` 1 lần `present()`, Memory Saver. |
| `b089093` | M3 (WS2) | Chẩn đoán live 9 website thật (`before`) + vá SVG trùng thuộc tính `xmlns` (`dedup_duplicate_xml_attrs`, zero-regex, giới hạn `4 MiB`) trong `patches/servo-net-0.9.0/image_cache.rs`. |
| `7ad2141` | M4 (WS4) | Context menu Helix Purple (Web, Address Bar, Tab), đầy đủ `EmbedderControl` (`<select>`, `alert/confirm/prompt` ghim origin, file picker nền, color picker 24 ô, tooltip), `HelixClipboardDelegate` & shortcut clipboard Chrome. |
| `9b2a2ee` | M5 (WS5A) | `SearchEngine::Brave`, `BookmarksStore` V2 + `bookmarks_html.rs` (Netscape HTML import/export zero-regex), Tab Groups, Mute badge, Middle/`Ctrl+Click`, Hover URL pill, per-domain Zoom, Session V2, 5 kho dữ liệu mới (`0` ghi đĩa ở `--private`), `Ctrl+U`/`Ctrl+S`. |
| `fda44ce` | M6 (WS5B) | `ShieldsLevel`, HTTPS-Only upgrade (miễn trừ localhost/RFC1918), tracking-param stripping, `ABPVN_CORE_RULES`, `custom_filters.txt`, vá `servo-net-0.9.0` 3P cookies/referrer, live HTTPS `ListFetcher`, Sidebar 5 tab (`Ctrl+Shift+E`), NTP Stats/Clock, Clear Browsing Data (`Ctrl+Shift+Del`), Keyboard Shortcuts. |

*(Cộng 1 commit cuối lưu fix nhãn pill NTP từ kiểm toán độc lập + toàn bộ tài liệu, dữ liệu gốc, ảnh chụp và công cụ Phase 16.3.)*

## 2. Kết quả Nghiệm thu Cốt lõi

| Hạng mục | Bằng chứng gốc | Kết quả thực tế |
|---|---|---|
| 0 cửa sổ CMD ở GUI | `pe_and_dll_audit.txt`, `soak_5min.json` | **`subsystem = 2 (Windows GUI)`**, **`CONHOST_CHILDREN_OF_GUI = 0`** |
| Zero-lag soak 5 phút (5 tab thật, GPU GTX 1650) | [`soak_5min.json`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/soak_5min.json) | Idle CPU **`0.11% – 0.23%`** (mục tiêu `< 2%`), Active CPU **`0.03% – 0.15%`**, RAM **`1,023.2 → 974.6 MiB`** (`-48.52 MiB`), `EXITED_EARLY=False`, `CLEAN_EXIT=True`, `LEFTOVER_PROCESSES=0` |
| Render web thật (9 site × ON/OFF = 18 lượt) | [`web_after/summary.json`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/web_after/summary.json) | **`18/18 complete, 0 timeout`** (từ `15/18, 3 timeout` trước sửa). Google logo/icons, GitHub hero, Reddit (`31/31` imgs), Discord (`171/171`), Facebook (`1/1`), Amazon (`40/40`), YouTube SVG icons sắc nét. |
| Release `thin-LTO` + PE/DLL | [`pe_and_dll_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/pe_and_dll_audit.txt) | `helix-servo.exe` = **`116.7 MiB`**, **`FORBIDDEN_DLL_HITS = 0`**, `BOTTLES_LEAKED = 0` |
| Static safety audit | [`static_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/static_audit.txt) | `39` tệp: **`UNSAFE_HITS = 0`**, **`TRANSMUTE_HITS = 0`**, `0` prod `.unwrap()` ngoài `src/bin/media_benchmark.rs` (`29` hits) |
| Test suites (Milestone 7) | [`TEST_RESULTS.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/TEST_RESULTS.md) | **`133/133 PASS`** (`helix-adblock` 18, `helix-sandbox` 8, `helix-media` 11, `helix-servo-shell` 87 + `shields_ui` 6 + `security_regression` 4 default + `ui_shots` 1) |
| Benchmark A–M vs Brave Stable | [`bench_a_to_m.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/bench_a_to_m.txt) | Thắng Brave ở `A–C`, `F–I`, `K` (CPU thấp hơn nhiều lần, WS thấp hơn). **Thua RAM** ở `D:5_real_sites` (`2.23×`) và `E:10_real_sites` (`1.90×`). `L`/`M` = `NOT_TESTED`. |
| Media 1080p D3D11 zero-copy | [`media_bench.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/media_bench.txt) | `1080p C: NV12+GPU VP` **`0.78 ms`**, **`526.1 FPS`**, **`0.0 MiB/s` CPU copy** (harness Phase 14.2). |

## 3. Tổng hợp Kiểm toán Độc lập (`Independent Phase 16.3 Auditor`)

- **`HIGH`:** **0** phát hiện (an toàn bộ nhớ, `#![forbid(unsafe_code)]`, private mode 0-write, zero regex, `main`/`bottles/` sạch).
- **`MEDIUM` (4 mục — đã xử lý hoặc công bố trung thực):**
  1. Nhãn pill NTP dark đảo `session_blocked_count` / `site_blocked_count` (`chrome/surface.rs:84-89`) → **ĐÃ SỬA** thành `"Session blocked: {} · This site: {} · Rules: {}"` và chụp lại ảnh kiểm chứng (`ui_raster_ntp_dark_and_sidebar_shields.png`). *(Lưu ý: binary Release `01:57:49` được build trước 2-dòng sửa nhãn này.)*
  2. `helix_is_third_party_request` (`servo-net-0.9.0/http_loader.rs:389-391`) mới so sánh 2 nhãn DNS cuối (chưa có PSL đầy đủ cho `co.uk`, `com.vn`, ...).
  3. `test_phase16_security_regression.txt` ở M7 chạy default-feature (`4/4 PASS`), bỏ qua 4 test `win_phase16_security` (đã xác nhận `8/8 PASS` ở M1 và `sandbox_enabled: true` trực tiếp trên Release binary).
  4. `youtube_search` (`danny go!`) vẫn chưa paint thẻ video trong cửa sổ `8 s` dù DOM có `ytd=19/25`; `wa: true` trên YouTube là JS polyfill của YouTube (không phải hỗ trợ Web Animations native của Servo `0.9.0`).
- **`LOW` / `INFO`:** Đã ghi nhận đầy đủ trong các báo cáo chuyên đề (`patches/servo-net-0.9.0.diff` còn hunk `.cargo-ok` cũ; `patches/servo-constellation-0.9.0.diff` chưa chạm vẫn UTF-16LE; `helix-media` clippy baseline chưa lưu log riêng; `reddit_shields_on.png` popup Google One-Tap đè nhẹ nút Login; `bookmarks_html.rs` cho phép `ftp://`; `L`/`M` benchmark `NOT_TESTED`; `7` cảnh báo `dead_code` ở build default-feature không có `servo-engine`).

## 4. Danh sách 8 Báo cáo Phase 16.3

1. [`FINAL_REPORT_VI.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/FINAL_REPORT_VI.md)
2. [`LAG_AND_MEMORY_FIX_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/LAG_AND_MEMORY_FIX_REPORT.md)
3. [`WEB_RENDERING_DIAGNOSIS.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/WEB_RENDERING_DIAGNOSIS.md)
4. [`CONTEXT_MENU_AND_CONTROLS_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/CONTEXT_MENU_AND_CONTROLS_REPORT.md)
5. [`BRAVE_FEATURE_PARITY_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/BRAVE_FEATURE_PARITY_REPORT.md)
6. [`PERFORMANCE_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/PERFORMANCE_REPORT.md)
7. [`SECURITY_REGRESSION.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/SECURITY_REGRESSION.md)
8. [`TEST_RESULTS.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/TEST_RESULTS.md)
