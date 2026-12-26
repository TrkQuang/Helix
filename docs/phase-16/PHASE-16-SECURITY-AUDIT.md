# Kiểm toán Bảo mật Phase 16 (`PHASE-16-SECURITY-AUDIT`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`)
- **Ngày tổng hợp:** `2026-12-26`
- **Nguồn xác minh trực tiếp:**
  - Biên bản kiểm toán `security-audit` (`#30`), sửa đổi `browser-runtime` (`#33`), sửa đổi `compat-media` (`#36`)
  - [full_test_summary.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/full_test_summary.txt): `phase16_security_regression` (`8/8 PASS`), `media_hardening_security` (`4/4 PASS`), `media_sandbox_logonsid_p14_3` (`2/2 PASS`), `sandbox_crash_recovery` (`1/1 PASS`), `origin_isolation_sop` (`4/4 PASS`), `phase15_security_network` (`5/5 PASS`)
  - [dumpbin_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/dumpbin_release.txt): `FORBIDDEN_DLL_HITS=0`
  - [packaging_verify.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/packaging_verify.txt): `AUTHENTICODE_STATUS=NotSigned`

> **Kết luận `G12 — Independent Code Audit` (`code-auditor-p16`):** **`CONDITIONAL PASS`** — xem phát hiện `MEDIUM` mới tại `crates/helix-media/src/broker.rs:1324-1363` ở mục 3 bên dưới.

---

## 1. Các hạng mục gia cố đã hoàn tất (`FIXED` trong Phase 16)

| Mức | File / Vị trí | Nội dung khắc phục | Bằng chứng kiểm thử |
|---|---|---|---|
| **HIGH** | `crates/helix-servo-shell/src/security.rs` (`e588da9`) | Từ chối control chars (`trimmed.chars().any(char::is_control)`) trước khi parse URL (chặn `java\tscript:`, CRLF smuggling); thêm chẩn đoán rõ cho `data:application/xhtml+xml` & `data:image/svg+xml`. | `phase16_security_regression` (`8/8 PASS`) |
| **HIGH** | `crates/helix-servo-shell/src/security.rs` (`e588da9`) | Thêm `validate_local_file_url_syntax()` chạy **trước** `std::fs::canonicalize`: chặn UNC/host từ xa (`file://evil.example/...`, `file://192.168.1.10/...`), device prefixes (`file:////...`, `\\.\`, `\\?\`, `%5c%5c`, `/./`, `/?/`), và `%00`/`\0` NUL smuggling (ngăn rò rỉ SMB/NTLM). | `file_url_blocks_unc_shares_device_paths_nul_and_traversal` |
| **MEDIUM** | `crates/helix-servo-shell/src/security.rs` (`e588da9`) | Mở rộng `RESERVED_WINDOWS_NAMES` thêm `CONIN$`, `CONOUT$`; mở rộng `DANGEROUS_DOWNLOAD_EXTENSIONS` thêm 13 phần mở rộng (`msp`, `msc`, `com`, `pif`, `cpl`, `reg`, `psm1`, `psd1`, `vbe`, `jse`, `wsf`, `wsh`, `scf`); nâng cấp lọc ký tự ẩn `is_bidi_or_zero_width_control` (`U+200B..=U+200F`, `U+202A..=U+202E`, `U+2066..=U+2069`, `U+FEFF`). | `download_sanitization_blocks_ads_reserved_names_traversal_and_spoofing` |
| **MEDIUM** | `crates/helix-media/src/pipe.rs:209` (`e1ef184`) | Siết chặt `is_valid_sddl_sid()` theo mẫu chính xác `S-1-<digits>(-<digits>)+`, từ chối `"S-1-"`, `"S-1-S-S"`, `"S-1--1"`, `"S-1-5"`, v.v. | `rejects_invalid_sddl_sids_and_unauthorized_pipe_clients` |
| **LOW→FIXED** | `crates/helix-media/src/broker.rs` (`e1ef184`) | Giới hạn **`MAX_RENDERER_BRIDGE_PLAYERS = 16`**, từ chối trùng `player_id`, ràng buộc quyền sở hữu `player_id` theo từng phiên renderer bridge cho `DestroyPlayer` và mọi lệnh gắn với player. | `phase16_security_regression` + `media_gpu_sync_and_recovery_p14_3` |
| **LOW→FIXED** | `crates/helix-servo-shell/src/tabs.rs:31` (`02c3f6e`) | Giới hạn `TabRegistry::destroyed_ids` bằng **`MAX_DESTROYED_TAB_TOMBSTONES = 1024`** (`VecDeque` FIFO, tra cứu O(1)), loại bỏ nguy cơ tăng không giới hạn khi churn tab vô hạn. | `tab_registry_bounds_destroyed_tombstones` (`phase16_cli_profile`) |

---

## 2. Ranh giới bảo mật hiện hữu đã kiểm chứng (`EXISTING-VERIFIED`)

| Hạng mục | Vị trí mã nguồn | Trạng thái | Kết quả runtime từ test log |
|---|---|---|---|
| `AppContainer` Renderer (`Caps=0`, `S-1-15-2-*`, `!= S-1-15-2-1`) | `engine.rs:320,451,473-482,655,698` | `VERIFIED` | `appcontainer_profile_and_host_token_invariants` (`PASS`), `sandbox_crash_recovery` (`1/1 PASS`). |
| Media Utility Sandbox (`Low IL 0x1000`, restricted token, Job `512 MiB`) | `crates/helix-media/src/sandbox.rs:318,378` | `VERIFIED` | `KERNEL_INSPECT il=0x1000 restricted=true in_job=true enabled_privs=["SeChangeNotifyPrivilege"]`; cả 5 probe `win_temp_write_blocked`, `user_profile_write_blocked`, `user_profile_read_blocked`, `parent_open_all_access_blocked`, `child_spawn_blocked` đều `true`. |
| Xác thực IPC & chống phân bổ quá khổ | `crates/helix-media/src/protocol.rs:393,570` | `VERIFIED` | So sánh token constant-time XOR; `read_frame` từ chối `len==0` / `len > max_bytes` trước khi allocate; `FUZZ_2500_OK: cmd_accepted=267 evt_accepted=200`; `AuthHello` replay bị từ chối. |
| Cô lập Broker & Renderer Bridge | `crates/helix-media/src/broker.rs:838,1353,1389` | `VERIFIED` | Broker xác thực PID server trên cả 2 ống; chặn `ExportSharedTestFrame`, `SelfSecurityCheck`, `ConfigureGpuTarget`, `Shutdown`, `AuthHello` từ renderer bridge. |
| Cô lập `--private` & `BOTTLES_LEAKED_SITES=0` | `engine.rs`, `user_data.rs` | `VERIFIED` | `private_browsing_cli_isolates_cookies_and_storage` (`hdr=NONE, doc="", ls=null`), `phase16_cli_profile` (`0` ghi đĩa trong `UserProfileStore`), `web_compat_results.txt` (`BOTTLES_LEAKED_SITES=0`). |
| Cách ly Origin (SOP / CORS / CSP) | `origin_isolation_sop`, `wpt_compat` | `VERIFIED` | `origin_isolation_sop` (`4/4 PASS`), `wpt_cors_csp_and_referrer_enforcement` (`noCorsBlocked=true, preflightText=PF_OK`). |
| TLS Provider (`aws-lc-rs`) & `rustls` | `engine.rs`, `Cargo.toml` | `VERIFIED` | `helix-servo-shell` cài đặt `aws-lc-rs` mặc định; `0` DLL OpenSSL 1.1. |
| Chữ ký số nhị phân | `packaging_verify.txt` | **CHƯA KÝ** | **`AUTHENTICODE_STATUS=NotSigned`** (không có chứng chỉ EV/OV Code Signing; đã cảnh báo rõ trong `README-PORTABLE.md`). |

---

## 3. Rủi ro còn mở ngoài phạm vi sửa đổi (`OPEN RISKS`)

Trích nguyên văn từ kiểm toán `security-audit` (`#30`):

| Mức | File / Vị trí | Mô tả rủi ro | Khuyến nghị xử lý |
|---|---|---|---|
| **MEDIUM** *(mới, `code-auditor-p16` #48 — blocking Beta/GA)* | `crates/helix-media/src/broker.rs:1324-1363` | `CreatePlayer` trên renderer bridge chỉ kiểm tra `forwarders.contains_key(&player_id)` theo phiên (`line 1325`), **chưa** kiểm tra toàn cục `st.players.contains_key(&player_id)` trước `map.insert(player_id, tx)` (`line 1350`) — renderer bị chiếm quyền có thể ghi đè kênh sự kiện của phiên khác; ngoài ra nếu `broker.send_raw(MediaCommand::CreatePlayer { .. })` (`line 1353`) lỗi thì không rollback `st.players`, làm rò rỉ map entry. | Kiểm tra & giữ chỗ nguyên tử trong `st.players.lock()` trên toàn bộ phiên và rollback nếu `send_raw` trả lỗi; bổ sung test hồi quy cho `run_renderer_bridge_session`. |
| **MEDIUM** | `crates/helix-servo-shell/patches/ipc-channel-0.23.2.diff` | **(a)** Bộ kiểm tra SID trong patch chấp nhận chuỗi lỗi dạng `"S-1-15-2-"` / `"S-1-15-2-S"` / `"S-1-15-2---1"` (vẫn chặn đúng wildcard `S-1-15-2-1`); **(b)** Pipe SDDL còn dùng `OW` thay vì numeric `LogonSid`; **(c)** `Message::oob_data` gọi `.expect("Failed to deserialize OOB data")` (nguy cơ panic DoS khi nhận byte OOB lỗi); **(d)** Map `TRANSFERRED_SENDER_PIDS` / `TRANSFERRED_RECEIVER_PID` thiếu eviction khi tiến trình thoát (tăng bộ nhớ / nguy cơ tái sử dụng PID). | Đưa vào kế hoạch sửa patch `ipc-channel` đợt kế tiếp kèm kiểm thử hồi quy `AppContainer`. |
| **LOW** | `crates/helix-media/src/pipe.rs:144` | `DualPipeServer::accept` bỏ qua đối chiếu PID chéo giữa 2 pipe nếu `GetNamedPipeClientProcessId` trả `0` (đã giảm thiểu bởi `AuthHello` token). | Fail-closed khi PID trả `0` trên Windows. |
| **LOW** | `crates/helix-media/src/broker.rs:1125` | `MediaBridgeClient::connect` gọi `connect_dual_pipe` với `expected_server_pid: None` (dựa vào `AuthHello` token). | Ghim `expected_server_pid` nếu API khởi tạo cho phép. |
| **LOW** | `crates/helix-media/src/sandbox.rs:241` | `cmd_str` ghép `exe_path`/`pipe_name`/`token_hex` trong dấu ngoặc kép (an toàn hiện tại vì cả 3 đều sinh nội bộ). | Thoát ký tự chuẩn Win32 command-line nếu sau này nhận đầu vào bên ngoài. |
| **LOW** | `crates/helix-media/src/protocol.rs:478,483,488,740,821,1245,1260` | Dùng `.expect(...)` sau `take(N)?` đã kiểm tra độ dài (không thể panic về mặt cấu trúc, ghi nhận style). | Thay bằng chuyển đổi slice trả `Result`. |
| **LOW** | `crates/helix-network/src/tls.rs:37` | Crate độc lập `helix-network` vẫn cấu hình `ring::default_provider()` (ADR-0025), trong khi `helix-servo-shell` dùng `aws-lc-rs`. | Đồng bộ khi bỏ hỗ trợ GNU toolchain. |
| **LOW** *(non-blocking, `code-auditor-p16` #48)* | `crates/helix-servo-shell/src/engine.rs:584-614` | `create_ephemeral_private_dir()` dùng `create_dir_all()` với tên dễ đoán (`PID+seq+ms`) trong `%TEMP%`; `cleanup_ephemeral_dir()` chỉ thử lại `5×20ms` (`100ms`), có thể sót thư mục nếu SQLite đóng chậm trên Windows. | Chuyển sang `create_dir()` độc quyền và tăng cửa sổ retry cleanup. |
| **LOW** *(non-blocking, `code-auditor-p16` #48)* | `crates/helix-servo-shell/tests/phase16_security_regression.rs` | Kiểm tra bounds `encode_command`, chưa gọi trực tiếp `run_renderer_bridge_session` để kiểm chứng `MAX_RENDERER_BRIDGE_PLAYERS = 16`, duplicate ID, collision liên phiên và từ chối `DestroyPlayer` không sở hữu. | Bổ sung integration test trực tiếp cho renderer bridge session. |
| **LOW** | `crates/helix-servo-shell/src/engine.rs:540` | `let _ = set_content_process_spawner(...)` bỏ qua `Result` lỗi (an toàn khi single-init, giảm khả năng quan sát). | Ghi log cảnh báo khi lỗi không mong đợi. |

---

## 4. Ràng buộc an toàn dữ liệu người dùng (Phát hiện thực nghiệm trong Soak Run 1)

Trong lần chạy soak đầu tiên không truyền `--private` ([soak_idle_180s_run1_evidence.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_idle_180s_run1_evidence.txt)), cửa sổ trình duyệt hiển thị đã nhận thao tác duyệt web thực tế, làm `%LOCALAPPDATA%\HelixBrowser\Default\history.tsv` và `session.cfg` lưu lại phiên người dùng. Phát hiện này chứng minh cơ chế lưu profile hoạt động đúng thực tế, đồng thời nhấn mạnh yêu cầu mọi harness tự động **phải luôn truyền `--private --user-data-dir <temp>`** để tránh nhiễm chéo dữ liệu (xem thêm [PHASE-16-STABILITY-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-STABILITY-REPORT.md)).

---

## 5. Ranh giới Bảo mật Helix Native Shields (`f300243..edaf1ba`)

> **Kiểm toán độc lập `shields-auditor`:** **`CONDITIONAL PASS`** (`0` `BLOCKER`/`HIGH`; `3` `MEDIUM` mới: thiếu `MPL-2.0`/filter-list notices trong `dist/`, race lost-update/split-state trong `apply_validated_list_update` tại `engine.rs:742-795` & `lists.rs:340-353`, và `youtube_on` timeout `-1` ở bộ 11 site; xem [PHASE-16-SHIELDS-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SHIELDS-REPORT.md)). Các rủi ro mở gốc Phase 16 ở Mục 3 (`broker.rs:1324-1363`, `patches/ipc-channel-0.23.2.diff`, `NotSigned`) **không thay đổi**.

| Hạng mục bảo mật Shields | Vị trí | Trạng thái / Bằng chứng |
|---|---|---|
| Cấm hoàn toàn `unsafe` | `crates/helix-adblock/src/lib.rs:14`, `Cargo.toml:21` | `#![forbid(unsafe_code)]`, `unsafe_code = "forbid"`. |
| **Bịt bypass redirect `301`/`307`** | `patches/servo-net-0.9.0/request_interceptor.rs:35` (`44f3a70`) | Sửa `request.url()` → `request.current_url()` (1 dòng); `phase16_shields_integration` chuyển từ `FAIL (left: 2, right: 0)` sang **`4/4 PASS`**. |
| `0` ghi đĩa trong chế độ `--private` | `crates/helix-adblock/src/engine.rs` (`trigger_background_update`, `apply_validated_list_update`) | `test_persistence_and_private_mode_zero_write` (`PASS`); `BOTTLES_LEAKED=0` trên toàn bộ A–I, 11 site ON/OFF và 2×180s soak. |
| Sanitizer & giới hạn cosmetic CSS | `crates/helix-adblock/src/cosmetic.rs` | Chặn `{`, `}`, `<`, `>`, `;`, `\0`, `\r`, `\n`, `url(`, `@import`, `expression(`; `MAX_SELECTOR_LEN = 512`, `MAX_COSMETIC_SELECTORS = 512`; **không thực thi** scriptlet (`##+js(...)`) hoặc procedural rules. |
| Atomic validate-before-swap & rollback | `crates/helix-adblock/src/lists.rs`, `engine.rs` | Chặn payload rỗng, > `32 MiB`, NUL byte, invalid UTF-8, 0 rule hợp lệ, non-`https://` URL; ghi `.tmp` + `sync_all()` + `fs::rename()`. Kiểm chứng bởi `test_atomic_update_and_rollback_on_corruption` & `test_concurrent_reads_during_live_engine_swap`. |
| Không thêm TLS/HTTP client stack | `crates/helix-adblock/Cargo.toml`, `lists.rs:24` | Tách transport qua `ListFetcher` cắm ngoài (chưa gắn HTTPS fetcher mặc định; không tạo báo cáo tải giả). |
| Bảo toàn SOP / CORS / CSP / Sandbox | `shields_regression_tests.txt` | `origin_isolation_sop` `4/4`, `wpt_compat` `4/4`, `phase16_security_regression` `8/8`, `media_hardening_security` `4/4`, `media_sandbox_logonsid_p14_3` `2/2`, `sandbox_crash_recovery` `1/1` — đều `PASS`. |
