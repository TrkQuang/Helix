# BÁO CÁO BẢO MẬT & HỒI QUY — PHASE 16.3

- **Dữ liệu gốc:** [`static_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/static_audit.txt), [`pe_and_dll_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/pe_and_dll_audit.txt), [`test_helix_sandbox.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/test_helix_sandbox.txt), [`test_phase16_security_regression.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/test_phase16_security_regression.txt)

## 1. Kiểm toán tĩnh mã nguồn (`static_audit.txt`)

- **Số tệp quét:** `39` tệp `.rs` trong `crates/helix-servo-shell/src` và `crates/helix-adblock/src`.
- **`UNSAFE_HITS = 0`** (`#![forbid(unsafe_code)]` giữ nguyên tuyệt đối trên cả hai crate).
- **`TRANSMUTE_HITS = 0`**.
- **`PROD_UNWRAP_HITS = 29`:** Toàn bộ **29/29** dòng đều nằm duy nhất trong binary benchmark offline `crates/helix-servo-shell/src/bin/media_benchmark.rs` (`0` hit trong mã thư viện và trình duyệt chính).
- **Zero-regex:** Bộ nhập/xuất `bookmarks_html.rs`, `upgrade_to_https_if_eligible`, `strip_tracking_parameters`, và `dedup_duplicate_xml_attrs` đều viết bằng state machine thuần Rust (0 regex).

## 2. Kiểm toán PE & DLL phụ thuộc (`pe_and_dll_audit.txt`)

- **Tệp thực thi:** `crates\helix-servo-shell\target\release\helix-servo.exe` (`122,377,728` B, x64).
- **PE Subsystem:** `2 (Windows GUI)`.
- **`FORBIDDEN_DLL_HITS = 0`:** Không chứa `WebView2`, `libcef`, `chrome_elf`, `electron`, `wry`, `node.dll`, `msedge`.
- Chỉ liên kết các DLL hệ thống chuẩn Windows (`kernel32`, `ntdll`, `user32`, `gdi32`, `dxgi`, `d3d11`, `OPENGL32`, `mfplat`, `mfreadwrite`, `comdlg32`, `imm32`, `dwmapi`, `crypt32`, `bcrypt`, `ws2_32`, ...).

## 3. Sandbox AppContainer & Cách ly tiến trình

- `web_after/*.metrics.json` xác nhận trực tiếp trên binary Release:
  - `multiprocess_enabled: true`
  - `sandbox_enabled: true`
  - `sandbox_verified_count: 1` (Google, GitHub) / `2` (Reddit, YouTube)
  - `appcontainer_sid: "S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158"`
- `helix-sandbox`: **8/8 PASS** (AppContainer `Caps=0`, Low IL, Job Object `512 MiB`, ACL exact-SID).
- `phase16_security_regression`:
  - **Milestone 1 (`0eb9c14`):** `8/8 PASS` (`BypassSandbox: true`, gồm đầy đủ 4 test `win_phase16_security` — Low IL / Job Object / SDDL / IPC sau khi gỡ `CREATE_NO_WINDOW` tại `crates/helix-media/src/sandbox.rs:313`).
  - **Milestone 7 (default-feature):** `4/4 PASS` — *ghi nhận trung thực (`MEDIUM #3`):* log `test_phase16_security_regression.txt` được chạy **không có `--features servo-engine`**, nên 4 test live trong module `win_phase16_security` chưa được biên dịch/chạy lại trong log M7 (nhưng binary Release vẫn xác minh trực tiếp `sandbox_enabled: true`, `sandbox_verified_count: 1..2` trên các website thật trong `web_after/*.metrics.json`).
- **Hạn chế trung thực của kiểm tra 3P cookie (`MEDIUM #2`, `LOW #7`):** `helix_is_third_party_request` trong `patches/servo-net-0.9.0/http_loader.rs:389-391` hiện so sánh 2 nhãn DNS cuối (`rsplit('.').take(2)`), chưa dùng bảng Public Suffix List đầy đủ (`co.uk`, `com.vn`, ...); và hai cờ `HELIX_BLOCK_THIRD_PARTY_COOKIES` / `HELIX_TRIM_CROSS_ORIGIN_REFERRER` là cờ toàn tiến trình (chưa theo từng site allowlist).
- **Ghi nhận vệ sinh patch (`LOW #5`, `INFO #12`):** `patches/servo-net-0.9.0.diff` là UTF-8 sạch (`0` byte NUL), nhưng phần đầu diff cũ vẫn còn hunk `.cargo-ok` và đường dẫn dev tuyệt đối; `patches/servo-constellation-0.9.0.diff` không đụng tới trong Phase 16.3 vẫn là UTF-16LE.

## 4. Đóng backlog kiểm toán Phase 16 / 16.2 (`0eb9c14`)

- **`devtools.rs` single-pass placeholder replacement:** Ngăn chained injection khi selector chứa `__PROP__`/`__VALUE__` (unit test `single_pass_prevents_chained_placeholder_injection` PASS).
- **`downloads.rs`:** Ghi MotW `:Zone.Identifier` (`ZoneId=3`) trước khi rename hoàn tất; trả lỗi rõ ràng khi cạn `MAX_CONFLICT_INDEX`; dọn `dead_code` `final_url`.
- **`winit-0.30.13.diff` & `servo-net-0.9.0.diff`:** UTF-8 sạch, mask `wparam as u32 & 0xFFFF`, cập nhật loại deprecation của `rustls`.
- **`helix-media/src/broker.rs`:** Báo `child_status` và xử lý va chạm `player_id` liên phiên.
- **`helix-adblock`:** Hoàn thiện `THIRD-PARTY-LICENSES.md` (gồm `abpvn-core`, `clipboard-win`, `ListFetcher`), serialize race condition `apply_validated_list_update`, test `test_phase16_3_cosmetic_and_localhost_and_concurrent_updates` PASS.

## 5. Bảo vệ quyền riêng tư & chống giả mạo UI trong Phase 16.3

- **Chế độ `--private`:** Kiểm thử `private_mode_never_writes_any_store_to_disk` và `abpvn_toggle_and_custom_rules_compile_live_and_private_mode_skips_writes` khẳng định **0 file/thư mục tạo ra trên đĩa** across toàn bộ kho dữ liệu (`bookmarks`, `history`, `downloads`, `settings`, `session`, `reading_list`, `top_sites`, `site_zoom`, `site_permissions`, `shields_stats`, `custom_filters.txt`).
- **Chống giả mạo `alert()`/`confirm()`/`prompt()`:** Luôn ghim origin rõ ràng (`https://example.com says:`), giới hạn độ dài `origin` (`120` chars) & `message` (`600` chars).
- **HTTPS-Only & Bookmark HTML Import:** Chỉ cho phép `http://`/`https://`/`ftp://` khi import HTML (`javascript:` bị từ chối); `upgrade_to_https_if_eligible` miễn trừ localhost và IP nội bộ RFC1918; `ListFetcher` dùng `helix_network::build_default_tls_config()` (xác thực chứng chỉ TLS đầy đủ).
- **Chế độ Git & `bottles/`:** `main` giữ nguyên tại `36a9fd0`, `BOTTLES_BEFORE=0 BOTTLES_AFTER=0 BOTTLES_LEAKED=0` (không rò rỉ file tạm vào repo).
