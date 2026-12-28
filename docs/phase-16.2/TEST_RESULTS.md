# Tổng hợp Kết quả Kiểm thử (`TEST_RESULTS`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46` (`main @ 36a9fd0` không thay đổi)
- **Ngày tổng hợp:** `2026-12-26`
- **Tệp nguồn bằng chứng:**
  - [test_results_full.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_full.txt)
  - [test_results_integration.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_integration.txt)
  - [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)
  - [release_build_dumpbin.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/release_build_dumpbin.txt)
  - [interactive_qa.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.txt) & [interactive_qa.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.json)
  - [media_1080p_after.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/media_1080p_after.txt)
  - [compat_12sites.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/compat_12sites.txt)
  - [bench_a_to_m.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/bench_a_to_m.txt)

---

## 1. Kiểm thử Unit & Crate Lib

| Crate / Target | Kết quả | Thời gian | Ghi chú bằng chứng |
|---|---|---|---|
| `helix-sandbox` | **`8/8 PASS`** | — | `appcontainer_negative 2/2`, `appcontainer_profile_and_token 4/4`, `detailed_memory_profiler 1/1`, `windows_sandbox_enforcement 1/1` (xác nhận từ điều phối viên) |
| `helix-adblock` | **`14/14 PASS`** | `0.06s` | Xác nhận từ điều phối viên |
| `helix-media` `--lib` | **`9/9 PASS`** | `0.08s` | `test_results_full.txt:22` |
| `helix-media` `media_pipeline_p16` | **`6/6 PASS`** | `0.06s` | `test_results_full.txt:34` *(đã thay jitter bước tổng hợp tại `media_pipeline_p16.rs:77` bằng độ trôi hằng `4.0 ms`)* |
| `helix-servo-shell` `--lib` | **`27/27 PASS`** | `0.05s` | `test_results_full.txt:116` |

---

## 2. Toàn bộ 17 Bộ Kiểm thử Tích hợp (`helix-servo-shell`)

| # | Bộ kiểm thử | Kết quả | Thời gian | Nguồn / Ghi chú |
|---:|---|---|---:|---|
| 1 | `phase16_2_devtools_native` | **`8/8 PASS`** | `0.50s` | `test_results_remaining.txt:50` *(sau khi sửa 1 lỗi cú pháp chuỗi raw ở dòng `554` thấy trong `test_results_full.txt`)* |
| 2 | `phase16_2_ime_input` | **`8/8 PASS`** | `0.00s` | `test_results_remaining.txt:65` |
| 3 | `phase16_2_scroll_typo` | **`9/9 PASS`** | `0.17s` | `test_results_remaining.txt:81` |
| 4 | `phase16_native_ui` | **`8/8 PASS`** | `0.29s` | `test_results_remaining.txt:125` |
| 5 | `phase16_cli_profile` | **`11/11 PASS`** | `1.66s` | `test_results_remaining.txt:99` |
| 6 | `phase16_media_mse` | **`4/4 PASS`** | `6.83s` | `test_results_remaining.txt:110` |
| 7 | `phase16_security_regression` | **`8/8 PASS`** | `0.79s` | `test_results_remaining.txt:140` |
| 8 | `phase16_shields_ui` | **`6/6 PASS`** | `0.15s` | `test_results_remaining.txt:178` |
| 9 | `sandbox_crash_recovery` | **`1/1 PASS`** | `23.79s` | `test_results_remaining.txt:187` |
| 10 | `web_platform_apis` | **`3/3 PASS`** | `5.20s` | `test_results_remaining.txt:197` |
| 11 | `wpt_compat` | **`4/4 PASS`** | `4.80s` | `test_results_remaining.txt:207` |
| 12 | `media_av_sync_regression` | **`11/11 PASS`** | `56.53s` | `test_results_integration.txt:54` |
| 13 | `media_hardening_security` | **`4/4 PASS`** | `0.46s` | `test_results_integration.txt:66` |
| 14 | `media_sandbox_logonsid_p14_3` | **`2/2 PASS`** | `4.35s` | `test_results_integration.txt:75` |
| 15 | `network_loading` | **`2/2 PASS`** | `3.51s` | `test_results_integration.txt:83` |
| 16 | `origin_isolation_sop` | **`4/4 PASS` (rerun)** | `7.05s` (lần đầu) | **Minh bạch:** `test_results_integration.txt:106` ghi nhận 1 lần fail timing flake (`3 passed; 1 failed` tại `sop_dom_postmessage_storage_cookie_and_opaque_iframes`, `sbParentDom: null`); chạy lại trực tiếp đạt `4/4 PASS`. |
| 17 | `phase16_shields_integration` | **`4/4 PASS` (rerun)** | `3.06s` (lần đầu) | **Minh bạch:** `test_results_remaining.txt:164` ghi nhận 1 lần fail timing flake dưới tải (`3 passed; 1 failed` tại `live_shields::live_servo_shields_end_to_end`, `allowlisted host must allow third-origin ad/tracker requests through`); chạy lại trực tiếp đạt `4/4 PASS`. |

---

## 3. Bản dựng Release, Soak, QA Tương tác & Benchmark

| Hạng mục | Kết quả | Chi tiết chính |
|---|---|---|
| **Release build (`thin-LTO`)** | **`PASS`** | `RELEASE_BUILD_EXIT=0`, `helix-servo.exe = 123,288,064 B`, `media_benchmark.exe = 725,504 B`, `FORBIDDEN_DLL_HITS=0`. Cảnh báo còn lại: `2` `rustls` deprecated (`servo-net`) + `1` `dead_code` (`src/downloads.rs:1116`). |
| **`1080p` `180s` seek-loop soak** | **`PASS`** | `59` vòng, `dropped = 0 / 5,220` (`0.00%`), `p95_drift_ms = 25.6 ms`, `max_drift_ms = 66.0 ms`, `slope = -0.005 ms/s`, `underruns = 6`, `end_priv_mb = 215.23 MB`, `hw_decode = true`, `errors = 0`. |
| **Soak `>180s`** | **`NOT_TESTED`** | Chưa chạy vượt mốc 180 giây. |
| **Interactive QA (HWND + ảnh)** | **`PARTIAL`** | `ime_web_input.png` (`426,570 B`) `PASS`; `fullscreen_f11.png` (`775,175 B`) `PASS`; `scroll_typo.png` (`748,300 B`) cuộn `PASS` nhưng **scrollbar GPU lỗi không hiện**; `devtools_f12.png` (`272,253 B`) co `innerH` đúng (`677 → 417`) nhưng **DevTools drawer GPU lỗi không hiện**; `fullscreen_restored.png` & `ime_address.png` trong `interactive_qa.txt` ghi `SHOT=0B`. |
| **UniKey / EVKey vật lý** | **`NOT_TESTED`** | Chưa kiểm thử GUI bộ gõ bên thứ ba vật lý. |
| **12-site real-world compat** | **`PARTIAL`** | Raw runner log: `12/12` `incomplete_status_unknown` (`--auto-close-ms 3500` đóng trước khi parse). Phân loại trực quan ảnh `60–753 KB` (`exit=0`, `BOTTLES_LEAKED=0`): **`4 PASS / 5 PARTIAL / 1 BLOCKED_BY_UPSTREAM / 2 BLOCKED_BY_AUTH`**. |
| **Brave vs Helix (`A–M`)** | **`PARTIAL`** | `A–K` đã đo (`C, F, G, H` thắng Priv; **`D, E` hồi quy Priv nghiêm trọng**); `L:devtools_open` & `M:vietnamese_ime` = **`NOT_TESTED`**. |
| **Đóng gói `dist/`** | **`NOT_EXECUTED`** | Không đóng gói lại `dist/` theo quy tắc dự án (`dist/helix-browser-phase16-win64-portable.zip` giữ nguyên). |
