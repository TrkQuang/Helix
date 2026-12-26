# Kết quả Kiểm thử Toàn diện Phase 16 (`PHASE-16-TEST-RESULTS`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`)
- **Ngày tổng hợp:** `2026-12-26`
- **Nguồn dữ liệu gốc:**
  - [full_test_summary.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/full_test_summary.txt)
  - [dumpbin_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/dumpbin_release.txt)
  - [packaging_verify.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/packaging_verify.txt)
  - [web_compat_results.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/web_compat_results.txt)
  - [media_probe_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/media_probe_release.txt)
  - [soak_idle_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_idle_180s.txt), [soak_media_1080p_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_media_1080p_180s.txt), [soak_mixed_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_mixed_180s.txt)

---

## 1. Tổng hợp cổng kiểm tra chất lượng & biên dịch

| Kiểm tra | Kết quả | Chi tiết xác minh |
|---|---|---|
| `rustfmt --check` | **`PASS`** | `FMT_EXIT=0` (theo biên bản build `#45`). |
| `cargo clippy -D warnings` | **`PASS`** | `CLIPPY_EXIT=0` (theo biên bản build `#45`). |
| Release build MSVC (`thin-LTO`) | **`PASS`** | `RELEASE_BUILD_EXIT=0`; `helix-servo.exe = 115,422,208 B` (`-23,040 B` vs Phase 15), `media_benchmark.exe = 700,416 B`, `memory_benchmark.exe = 33,022,976 B`. |
| `dumpbin /dependents` DLL cấm | **`PASS`** | `FORBIDDEN_DLL_HITS=0` trên cả 3 tệp thực thi Release. |
| Bộ kiểm thử `helix-servo-shell` (29 targets) | **`PASS`** | **`135/135 passed; 0 failed; 0 ignored`** (`29/29` targets `EXIT=0`). |
| `helix-media` lib test trực tiếp | **`EXIT=101` (lỗi cấu hình workspace)** | `crates/helix-media` không nằm trong `workspace.members` gốc và chưa có bảng `[workspace]` riêng (nên `cargo test --manifest-path` báo lỗi workspace). Các chức năng `helix-media` vẫn được thực thi và kiểm chứng trực tiếp qua bộ integration test của `helix-servo-shell`. |
| Đóng gói Portable & CLI launch | **`PASS`** | `OVERALL_STATUS=PASS`, `ZIP_BYTES=42,683,101`, `--version` & `--help` `exit=0`. |
| 14 site thực tế (`phase16_compat.ps1`) | **`PASS` (trình chạy)** | `COMPAT_SCRIPT_EXIT=0`, `14/14 exit=0`, `BOTTLES_LEAKED_SITES=0`, `LEFTOVER_HELIX=0` (xem chi tiết phân loại trong [PHASE-16-COMPATIBILITY-MATRIX.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-COMPATIBILITY-MATRIX.md)). |
| 3 bài soak `180s` | **`EXIT=0` (3/3)** | Run 2 Idle `PASS` (`-37.51 MB`), Media `1080p` tài nguyên phẳng nhưng `dropped=3369/5250`, Mixed `PARTIAL` (nhiễm `session.cfg` từ Run 1). |
| GitHub Actions Cloud CI | **`NOT_TESTED`** | Chưa push nhánh lên GitHub. |
| Soak dài hạn (>180 giây) | **`NOT_TESTED`** | Ngoài phạm vi `180s` Phase 16. |

---

## 2. Kết quả chi tiết 29/29 Test Targets của `helix-servo-shell` (`135/135 PASS`)

Nguồn nguyên văn: [full_test_summary.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/full_test_summary.txt).

| # | Target | Passed | Failed | Ignored | Thời gian | Ghi chú |
|---:|---|---:|---:|---:|---:|---|
| 1 | `lib` | 13 | 0 | 0 | `0.01s` | Unit test nội bộ `helix-servo-shell` |
| 2 | `frame_lifecycle` | 4 | 0 | 0 | `11.21s` | `STRESS_100_OK`, `servo_sync=100`, `fallback=0` |
| 3 | `lifecycle_stress` | 3 | 0 | 0 | `1.99s` | Chuyển đổi 10 tab & vòng đời tạo/hủy |
| 4 | `media_av_sync_regression` | 11 | 0 | 0 | `194.94s` | Gồm `seek_loop_resync_30s` (`dropped=0, underruns=0`) |
| 5 | `media_codec_validation` | 1 | 0 | 0 | `15.09s` | Decode thật `480p/720p/1080p`, `WAV`, `MP3`, malformed inputs |
| 6 | `media_d3d11_shared_texture` | 9 | 0 | 0 | `6.93s` | `SHARED_NTHANDLE`, Low IL, `TEXTURE_LIFECYCLE_1000_OK (+0.02MB)` |
| 7 | `media_gpu_sync_and_recovery_p14_3` | 4 | 0 | 0 | `14.96s` | Device recreation ×10, crash recovery ×20, handoff ×1000 |
| 8 | `media_hardening_security` | 4 | 0 | 0 | `1.04s` | `FUZZ_2500_OK`, replay `AuthHello`, 5 probe Low IL |
| 9 | `media_idle_ttl_p14_3` | 4 | 0 | 0 | `3.84s` | Bảo vệ active player, idle startup 0 spawn, recycle |
| 10 | `media_lifecycle_stress` | 1 | 0 | 0 | `59.96s` | Stress vòng đời media utility |
| 11 | `media_memory_and_security_p14_2` | 3 | 0 | 0 | `12.61s` | Bộ nhớ & sandbox media |
| 12 | `media_poc_integration` | 2 | 0 | 0 | `5.85s` | Tích hợp đường media IPC |
| 13 | `media_sandbox_logonsid_p14_3` | 2 | 0 | 0 | `6.95s` | Kiểm chứng sandbox `LogonSid` |
| 14 | `media_servo_web` | 1 | 0 | 0 | `6.24s` | Tích hợp `HelixServoMediaBackend` với Servo |
| 15 | `network_loading` | 2 | 0 | 0 | `7.59s` | Tải mạng & HTTP |
| 16 | `origin_isolation_sop` | 4 | 0 | 0 | `28.47s` | Cách ly origin & SOP |
| 17 | `phase15_browser_runtime` | 13 | 0 | 0 | `0.10s` | Hồi quy runtime Phase 15 |
| 18 | `phase15_media_stability` | 5 | 0 | 0 | `0.10s` | Hồi quy ổn định media Phase 15 |
| 19 | `phase15_memory_attribution` | 6 | 0 | 0 | `0.00s` | Hồi quy attribution bộ nhớ Phase 15 |
| 20 | `phase15_security_network` | 5 | 0 | 0 | `0.02s` | Hồi quy bảo mật mạng Phase 15 |
| 21 | `phase15_web_compat` | 1 | 0 | 0 | `7.59s` | Hồi quy ma trận web Phase 15 |
| 22 | **`phase16_cli_profile`** *(mới)* | **11** | 0 | 0 | `4.79s` | CLI `--help`/`--version`/`--user-data-dir`/`--new-window`/`--new-tab`, `--private`, tombstone cap |
| 23 | **`phase16_media_mse`** *(mới)* | **4** | 0 | 0 | `18.21s` | Codec/MSE/EME matrix, decode 480p/720p/1080p, 2 player đồng thời, malformed input |
| 24 | **`phase16_memory_perf`** *(mới)* | **5** | 0 | 0 | `0.00s` | Attribution 5 vai trò, tách Private/WS, bounded log, nhãn kịch bản L |
| 25 | **`phase16_security_regression`** *(mới)* | **8** | 0 | 0 | `0.98s` | UNC/NUL/control-char, download spoofing, SID/IPC/AppContainer/Low IL |
| 26 | **`phase16_web_compat`** *(mới)* | **1** | 0 | 0 | `10.97s` | `PHASE16_COMPAT_JSON` & cô lập `bottles/` ở cả `--private` và thường |
| 27 | `sandbox_crash_recovery` | 1 | 0 | 0 | `12.03s` | Giết 1 `AppContainer` content process giữ sống browser & tab anh em |
| 28 | `web_platform_apis` | 3 | 0 | 0 | `9.25s` | Web API matrix, CSP/COOP, `--private` isolation |
| 29 | `wpt_compat` | 4 | 0 | 0 | `13.26s` | CORS/CSP/Referrer, Core APIs, `IntersectionObserver`, `IndexedDB` |
| — | **`helix-media-lib`** *(riêng)* | `N/A` | `N/A` | `N/A` | — | **`EXIT=101`** (ngoài workspace gốc & thiếu `[workspace]` riêng; đã ghi nhận trung thực) |
| | **Tổng (`helix-servo-shell`)** | **`135`** | **`0`** | **`0`** | — | **`GRAND_TOTAL_PASSED=135 GRAND_TOTAL_FAILED=0 GRAND_TOTAL_IGNORED=0`** |

---

## 3. Cảnh báo biên dịch & vấn đề cần lưu ý

- `patches/servo-net-0.9.0` tiếp tục phát sinh **7 cảnh báo biên dịch** (`2` deprecated `rustls::ClientConfig::builder` / `WebPkiServerVerifier::builder`, `4` biến không dùng, `1` `dead_code` trường `devtools_sender`). Không có cảnh báo trong mã nguồn Helix ngoài patch này.
- `surfman` in cảnh báo chưa gọi macro `declare_surfman!()` để ép chọn GPU rời/tích hợp trên máy dual-GPU (trên máy test hiện đã chọn đúng `NVIDIA GeForce RTX 3050 Laptop GPU`, `luid=0xfee3`).
- Nên bổ sung bảng `[workspace]` rỗng vào `crates/helix-media/Cargo.toml` (hoặc đưa vào `workspace.exclude`) ở đợt bảo trì kế tiếp để `cargo test --manifest-path crates/helix-media/Cargo.toml --lib` chạy trực tiếp không trả `EXIT=101`.

---

## 4. Kết quả Kiểm thử Late-Stage: Helix Native Shields (`f300243..edaf1ba`)

> **Kiểm toán độc lập `shields-auditor`:** **`CONDITIONAL PASS`** (chi tiết tại [PHASE-16-SHIELDS-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SHIELDS-REPORT.md)).

| Bộ kiểm thử | Nguồn log gốc | Kết quả | Thời gian | Ghi chú |
|---|---|---|---:|---|
| **`helix-adblock`** (`tests/shields_integration.rs`) | [adblock_unit_tests.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/adblock_unit_tests.txt) | **`14/14 PASS`** (`0` fail, `0` ignored) | `0.05s` | `src/lib.rs` unittests `0`, doc-tests `0`. |
| `phase16_shields_integration` *(trước vá redirect)* | [test_phase16_shields_integration.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/test_phase16_shields_integration.txt) | `3/4 PASS, 1 FAIL` *(đã sửa)* | `2.32s` | Tái hiện lỗi Servo `0.9.0` `request.url()` (`left: 2, right: 0`). |
| **`phase16_shields_integration`** *(sau vá `request.current_url()`)* | [shields_regression_tests.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_regression_tests.txt) | **`4/4 PASS`** (`EXIT=0`) | `2.18s` | `live_servo_shields_end_to_end` PASS. |
| **`phase16_shields_ui`** | [test_phase16_shields_ui.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/test_phase16_shields_ui.txt) | **`6/6 PASS`** (`0` fail) | `0.08s` | Lặp lại trong regression đạt `6/6 PASS` (`0.04s`). |
| **Shields Regression (`15/15` suites)** | [shields_regression_tests.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_regression_tests.txt) | **`72/72 PASS`** (`0` fail, `0` ignored) | — | `SHELL_FMT_EXIT=0`; `EXIT=0` toàn bộ `15/15` targets: `lib` (13), `phase16_shields_ui` (6), `phase16_shields_integration` (4), `phase16_cli_profile` (11), `phase16_web_compat` (1), `phase16_media_mse` (4), `phase16_memory_perf` (5), `phase16_security_regression` (8), `network_loading` (2), `origin_isolation_sop` (4), `wpt_compat` (4), `web_platform_apis` (3), `sandbox_crash_recovery` (1), `media_hardening_security` (4), `media_sandbox_logonsid_p14_3` (2). |
| `shields_dumpbin_release.txt` | [shields_dumpbin_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/shields_dumpbin_release.txt) | **`FORBIDDEN_DLL_HITS=0`** | — | `helix-servo.exe = 118,417,408 B` (`+2,995,200 B`). |
| `2×180s` Shields soaks | `soak_{idle,mixed}_shields_180s.txt` | **`2/2 EXIT_CODE=0`** | `2×180s` | `BOTTLES_LEAKED=False`; **`>180s: NOT_TESTED`**. |
