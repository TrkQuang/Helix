# Báo cáo Kiểm thử Tổng hợp Phase 15 (`PHASE-15-TEST-REPORT`) — Helix Browser

**Nhánh:** `feature/phase-15-browser-productization`  
**Tổng kết bộ test:** **`106/106 PASS` · `0 failed` · `0 ignored`**  
**Nguồn bằng chứng gốc:** `docs/phase-15/data/full_test_summary.txt`, `docs/phase-15/data/full_test_part2.txt`, `docs/phase-15/data/web_compat_results.{txt,json}`, `docs/phase-15/data/seek_loop_180s_release.txt`

---

## 1. Kết quả kiểm tra chất lượng tĩnh & định dạng

| Kiểm tra | Lệnh / Phạm vi | Kết quả |
|---|---|---|
| Định dạng mã nguồn | `cargo fmt --check` | **PASS** |
| Clippy nghiêm ngặt | `cargo clippy --no-deps --all-targets --features servo-engine -- -D warnings` | **PASS** (`0` warnings trong `helix-servo-shell`; `7` warnings kế thừa trong patch `servo-net-0.9.0`) |
| Kiểm toán tĩnh Rust | `35` tệp `.rs` trong `helix-servo-shell/src` + `helix-media/src` | **PASS** (`transmute=0`, `shell_unsafe=0`, `prod_unwrap=0`, `bin_unwrap_info=29`) |
| `dumpbin /dependents` | `helix-servo.exe`, `media_benchmark.exe`, `memory_benchmark.exe` | **PASS** (`FORBIDDEN_DLL_HITS=0`) |

---

## 2. Chi tiết từng bộ test Rust (**106/106 PASS**)

| Bộ test (binary) | Passed | Failed | Ignored | Thời gian | Ghi chú |
|---|---:|---:|---:|---:|---|
| `unittests src/lib.rs` | `13` | `0` | `0` | `0.01s` | Chrome, input, metrics, tabs, security, memory_profiler |
| `unittests src/main.rs` | `0` | `0` | `0` | `0.00s` | Entrypoint binary |
| `unittests src/bin/media_benchmark.rs` | `0` | `0` | `0` | `0.00s` | Benchmark binary |
| `unittests src/bin/memory_benchmark.rs` | `0` | `0` | `0` | `0.00s` | Benchmark binary |
| `frame_lifecycle` | `4` | `0` | `0` | `7.32s` | Đồng bộ frame & stress 100 lượt trong `AppContainer` |
| `lifecycle_stress` | `3` | `0` | `0` | `1.52s` | Tạo/đóng tab nhanh, chuyển 10 tab, resize, tắt sạch |
| `media_av_sync_regression` | `11` | `0` | `0` | `55.89s` | Seek/pause/resume/restart/30s seek-loop resync |
| `media_codec_validation` | `1` | `0` | `0` | `9.01s` | Giải mã codec thật & container hỏng |
| `media_d3d11_shared_texture` | `9` | `0` | `0` | `1.75s` | NV12/BGRA8 shared handle, RTX 3050/UHD, 1000 handoffs |
| `media_gpu_sync_and_recovery_p14_3` | `4` | `0` | `0` | `5.62s` | Raw HRESULT keyed mutex, 1000 handoffs, 50 resize, 20 crash |
| `media_hardening_security` | `4` | `0` | `0` | `0.37s` | 2500 fuzz IPC, replay rejection, Low IL self-probe |
| `media_idle_ttl_p14_3` | `4` | `0` | `0` | `1.71s` | Startup 0-spawn, TTL không ngắt player active, recycle |
| `media_lifecycle_stress` | `1` | `0` | `0` | `44.11s` | 100 chu kỳ media & phục hồi crash Low IL |
| `media_memory_and_security_p14_2` | `3` | `0` | `0` | `7.69s` | Ring slot, chặn command trái phép, `5 mixed < 512 MiB` |
| `media_poc_integration` | `2` | `0` | `0` | `3.44s` | Negative auth/limit IPC + MP4/WAV playback |
| `media_sandbox_logonsid_p14_3` | `2` | `0` | `0` | `4.31s` | `LogonSid` pipe & DXVA 480p/720p/1080p + WASAPI |
| `media_servo_web` | `1` | `0` | `0` | `4.99s` | `<video>` trong Servo + `AppContainer` |
| `network_loading` | `2` | `0` | `0` | `3.73s` | Redirect, chunked, gzip, range, IPv6 & live HTTPS |
| `origin_isolation_sop` | **`4`** | `0` | `0` | `26.90s` | **`4/4 PASS` với `--test-threads=1`** (xem Mục 3 về lỗi thoáng qua song song) |
| `phase15_browser_runtime` | `13` | `0` | `0` | `0.01s` | Bookmarks, history, downloads, settings, session, private, shortcuts |
| `phase15_media_stability` | `5` | `0` | `0` | `0.26s` | Bảng chân lý EOF underrun `WASAPI`, invariants clock & `canPlayType` |
| `phase15_memory_attribution` | `6` | `0` | `0` | `0.00s` | Math attribution, role cmdline, unqueried GPU, JSON/CSV, delta |
| `phase15_security_network` | `5` | `0` | `0` | `0.01s` | Filename/ext download safety, `LogonSid`/SDDL, `file://` gate |
| `phase15_web_compat` | `1` | `0` | `0` | `4.23s` | **`39 PASS / 4 UNSUPPORTED / 0 FAIL`** (`COMPAT_MATRIX_JSON`) |
| `sandbox_crash_recovery` | `1` | `0` | `0` | `23.85s` | Kill renderer `AppContainer` PID không ảnh hưởng browser/tab khác |
| `web_platform_apis` | `3` | `0` | `0` | `5.14s` | Private isolation, codec probe, Web APIs matrix |
| `wpt_compat` | `4` | `0` | `0` | `4.87s` | `IntersectionObserver`, DOM/observers, CORS/CSP, `IndexedDB` |
| **Tổng cộng** | **`106`** | **`0`** | **`0`** | — | **Tất cả xanh** |

---

## 3. Phân tích sự cố thoáng qua & quirk harness (ghi nhận trung thực)

1. **`origin_isolation_sop` chạy song song (`full_test_summary.txt` → `full_test_part2.txt`):**
   - Trong lượt chạy mặc định song song, `win_sop_tests::cross_scheme_http_and_https_get_distinct_appcontainer_renderers` thất bại tạm thời với lỗi hệ điều hành:
     `AppContainerProfile::ensure: Win32 CreateAppContainerProfile failed (0x8000ffff): Helix.WebContent.Renderer.v1` (`3 passed; 1 failed`).
   - Nguyên nhân gốc: Tranh chấp đồng thời lời gọi `CreateAppContainerProfile` cùng tên profile khi 4 test con chạy song song trong cùng process runner.
   - Xác minh lại với `--test-threads=1` (`full_test_part2.txt`): **`4/4 PASS` (`26.90s`)**. Khuyến nghị về sau: dùng khóa/serialize hoặc bỏ đua tạo profile trong `AppContainerProfile::ensure`.

2. **Quirk `exit=-3` trong `tools/phase15_compat.ps1`:**
   - Toàn bộ 13/13 lần chạy qua PowerShell 5.1 `Start-Process` + `--screenshot` ghi đủ `status=complete`, `frames=1`, DOM và PNG hợp lệ (`42.9–675.3 KiB`), nhưng `$proc.ExitCode` trả `$null` nên script gán phòng vệ `exit=-3` (`FAIL` ở cột thô).
   - Đối chứng độc lập không qua `--screenshot`: `helix-servo.exe --tab "https://doc.rust-lang.org/book/" -M --headless --private --auto-close-ms 5000` trả **`EXIT_CODE=0`** sạch.
   - Kiểm định trực quan 13 ảnh chụp: **6 `PASS`, 3 `PARTIAL`, 1 `BLOCKED_BY_UPSTREAM` (YouTube `MSE`/`EME`), 3 `BLOCKED_BY_AUTH` (Gmail, Facebook, Stack Overflow Cloudflare), 0 `FAIL`**.

3. **Các bài kiểm thử hệ thống / benchmark bổ sung đã chạy thật:**
   - `tools/phase15_bench.ps1` (`task-7221`): exit `0`, **`LEFTOVER_HELIX=0`**.
   - Soak media 3 phút (`--seek-loop-secs 180`): **`60` vòng lặp, `5310` decoded, `23` dropped (1 đợt stall tại `90s–120s`), `underruns=5` phẳng, `SOAK_CLEAN_SHUTDOWN`**.
   - Idle memory check 3 phút (`HELIX_IDLE_5_SITES`): **`312.74 MB → 294.34 MB` (`-18.40 MB`)**.

---

## 4. Hạng mục chưa kiểm thử (`NOT_TESTED`)

- **Soak media 30 phút wall-clock:** `NOT_TESTED` (thu hẹp xuống soak 3 phút `180s` theo yêu cầu người dùng).
- **Kịch bản `L_open_close_100_tabs` đủ 100 tabs:** `NOT_TESTED` (`--quick` chỉ chạy `1 wave × 10 tabs = 10 tabs`).
- **DXGI kernel-level TDR recovery:** `NOT_TESTED`.
- **Chạy workflow `.github/workflows/helix-phase15-ci.yml` trên runner GitHub cloud:** `NOT_TESTED` (chỉ commit cục bộ, không push).
- **Luồng sau đăng nhập / chống bot:** Gmail inbox, Discord chat/voice, Facebook feed, Amazon checkout, Stack Overflow Cloudflare (`BLOCKED_BY_AUTH` / `NOT_TESTED`).
