# Báo Cáo Workstream 4 — Tối Ưu RAM 8 GB, Benchmark Brave Stable A–M & Endurance Soak 30 Phút (Helix Phase 16.5)

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Binary Release:** `crates\helix-servo-shell\target\release\helix-servo.exe` (`122,489,344 B`, `AMD64`, `SUBSYSTEM=2 / WINDOWS_GUI`, `MTIME_UTC=2026-12-28T09:46:37.5910428Z`)
- **CPU Host:** `LOGICAL_CPUS=12`
- **Cô lập kiểm thử:** Cả Helix (`-M --private`) và Brave Stable đều chạy trên thư mục `--user-data-dir` tạm riêng biệt; **không bao giờ** đụng hoặc đóng trình duyệt Brave cá nhân của người dùng.
- **Vệ sinh tiến trình & thư mục:** `LEFTOVER_HELIX=0`, `LEFTOVER_SPAWNED=0`, `CONHOST=0`, `BOTTLES_BEFORE=0`, `BOTTLES_AFTER=0`, `BOTTLES_LEAKED=0`.

---

## 1. Tổng Kết Build Release, Clippy, Regression & Audit

| Hạng mục | Tệp log gốc | Kết quả verbatim |
|---|---|---|
| Clippy (`--features servo-engine --release --all-targets -- -D warnings`) | `docs/phase-16.5/data/clippy_servo_shell.txt` | `CLIPPY_EXIT=0` (`0` warning, `0` error, `14.77s`) |
| Build Release (`thin-LTO`, `--bin helix-servo`) | `docs/phase-16.5/data/release_build.log` | `BUILD_EXIT=0` (`19m 03s`, `122,489,344 B`) |
| Default-feature regression (7 suites) | `docs/phase-16.5/data/test_servo_shell_regression.txt` | **`48 passed; 0 failed; 0 ignored`** (`devtools_native` 8 + `ime_input` 8 + `scroll_typo` 9 + `controls_and_context_menu` 6 + `shields_privacy_ui` 3 + `tabs_bookmarks_userdata` 6 + `phase16_native_ui` 8) |
| `helix-servo-shell --features servo-engine --release --lib` | `docs/phase-16.5/data/test_servo_shell_lib_release.txt` | **`29 passed; 0 failed; 0 ignored`** (`0.02s`) |
| `phase16_cli_profile` (`--features servo-engine --release`) | `docs/phase-16.5/data/test_phase16_cli_profile.txt` | **`11 passed; 0 failed; 0 ignored`** (`4.96s`) |
| `phase16_shields_ui` (`--features servo-engine --release`) | `docs/phase-16.5/data/test_phase16_shields_ui.txt` | **`6 passed; 0 failed; 0 ignored`** (`0.02s`) |
| `phase16_security_regression` (`--features servo-engine --release`) | `docs/phase-16.5/data/test_phase16_security_regression.txt` | **`8 passed; 0 failed; 0 ignored`** (`0.92s`) |
| PE & DLL audit | `docs/phase-16.5/data/pe_and_dll_audit.txt` | `MACHINE=0x8664 (AMD64)`, `SUBSYSTEM=2`, `DLL_COUNT=42`, `FORBIDDEN_DLL_HITS=0`, `BOTTLES_LEAKED=0`, `DIST_COUNT=0` |
| Static safety audit (`helix-servo-shell/src`, `helix-adblock/src`, `helix-media/src/fmp4.rs`) | `docs/phase-16.5/data/static_audit.txt` | `UNSAFE_HITS=0`, `TRANSMUTE_HITS=0` |

> **Ghi chú Clippy:** Lần chạy clippy đầu tiên gặp đúng 1 lỗi `clippy::format-push-string` tại `crates/helix-servo-shell/tests/phase16_5_profiles_vault.rs:418` (đã được `@vault-profiles` sửa bằng `writeln!`). Lần chạy lại đạt `CLIPPY_EXIT=0`.

---

## 2. Tối Ưu Memory Saver Cho Máy RAM 8 GB

### Đã áp dụng trong `crates/helix-servo-shell/src/engine.rs`
1. **`build_servo_preferences` (`engine.rs:1206-1209`):**
   - `network_http_cache_size: 128 -> 96` (số lượng entry trong `HttpCache` dùng `UnitWeighter`, mặc định upstream `5000`; giảm 25% entry cache giữ trong RAM).
   - `network_http_disk_cache_size: 64 * 1024 * 1024` (giới hạn phòng thủ `64 MiB`, mặc định upstream `100 MiB`).
   - `thread_pool_fallback_workers: 2` (mặc định upstream `3`, đồng bộ với `thread_pool_workers_max` và `thread_pool_webrender_workers_max`).
   - Giữ nguyên toàn bộ JS GC prefs đã tối ưu và `js_mem_gc_compacting_enabled = false` theo Servo upstream `#47577`.
2. **Cooldown thu hồi áp lực RAM (`engine.rs:1289,1596,1960-1971`):**
   - Thêm `last_pressure_reclaim: Option<Instant>` với `PRESSURE_RECLAIM_COOLDOWN = 60s` trong `maybe_discard_idle_tabs`.
   - Khi có tab mới bị discard (`discarded > 0`), gọi `reclaim_memory()` ngay lập tức. Khi RAM vẫn vượt ngưỡng nhưng không có thêm tab để discard, chỉ gọi `clear_cache()` tối đa 1 lần / 60 giây để tránh thrashing HTTP cache mỗi 15 giây.
3. **Dọn sạch trạng thái per-tab khi discard (`engine.rs:1873-1879`):**
   - `discard_tab` giờ xóa luôn `favicon_changes`, `first_render_at`, `tab_urls`, `tab_blocked_counts`, `tab_cosmetic_applied` khi drop `WebView` (`restore_discarded_if_needed` sẽ khôi phục đầy đủ khi người dùng quay lại tab).
   - Các chốt an toàn được giữ nguyên: không discard tab đang active, tab pinned, trang nội bộ, tab đã discard, `playing_audio`, `has_form_input`. *(Trung thực: cờ `playing_audio` và `has_form_input` đã được kiểm tra trên `ServoTab`, nhưng callback Servo `0.9.0` hiện chưa tự động bật 2 cờ này.)*
4. **Shrink buffer rỗng (`engine.rs:2102-2116`):**
   - `reclaim_memory()` khi `webviews.is_empty()` shrink thêm `favicon_changes`, `stop_requested`, `animating_tabs`, `tab_urls`, `tab_blocked_counts`, `tab_cosmetic_applied`, `tab_last_active`.
5. **Hardening phụ theo yêu cầu #39 (`engine.rs:262-270`):**
   - `HelixServoDelegate::request_devtools_connection` luôn `request.deny()` kèm ghi chú rằng callback này của Servo không mang session token để xác thực (`devtools_server_enabled = false`).

### Mặc định đã cập nhật trong `crates/helix-servo-shell/src/user_data.rs` (do `@dpi-a11y-ime` áp dụng theo đề xuất #38/#41)
- `memory_saver_enabled: true`
- `memory_saver_idle_secs: 300 -> 180` (3 phút)
- `memory_saver_threshold_mb: 1536 -> 1024` (1.0 GiB Private Bytes kích hoạt discard nhanh sau 10s idle)

---

## 3. Endurance Soak Thực 30 Phút (1.800 giây)

- **Script:** `tools/phase16_5_soak_30min.ps1` (ASCII PowerShell 5.1)
- **Dữ liệu gốc:** `docs/phase-16.5/data/soak_30min.{txt,json}`, `docs/phase-16.5/data/soak_30min_stderr.txt` (**0 byte — không có lỗi/panic/warning stderr**)
- **5 trang web thực:** Wikipedia (Rust), MDN, GitHub, Google, BBC News
- **Thời gian chạy thực:** `30m 14s` (`1.800s` checkpoint + warmup/cleanup)
- **Tương tác mỗi block 5 phút:** cuộn chuột `WM_MOUSEWHEEL`, right-click mở context menu + `Esc` đóng, `F12` mở/đóng DevTools drawer.
- **Giới hạn minh bạch:** Chạy với `-DisableForegroundShortcuts` (`ALLOW_FOREGROUND_SHORTCUTS=False`) để không cướp focus desktop Windows trong lúc soak tự động, nên `Ctrl+Tab`/`Ctrl+T`/`Ctrl+W` ghi rõ `ctrl_shortcuts=disabled`.

### Bảng checkpoint `t = 0, 5, 10, 15, 20, 25, 30 min`

| Phút | Giây | Alive | PIDs | Act CPU% | Idle CPU% | Tail60 CPU% | Private (MiB) | WS (MiB) | Delta Priv (MiB) | Handles | GDI | USER | Tương tác |
|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 0 | 0 | `True` | 7 | 0.00% | 0.00% | 0.00% | 1065.6 | 1087.3 | 0.00 | 4104 | 19 | 59 | `warmup_complete` |
| 5 | 300 | `True` | 2 | 0.00% | 0.06% | 0.10% | 347.5 | 284.2 | -718.11 | 1415 | 19 | 47 | `wheel=ok;rclick_esc=ok;f12_toggle=ok;ctrl_shortcuts=disabled` |
| 10 | 600 | `True` | 2 | 0.19% | 0.09% | 0.08% | 348.1 | 284.7 | -717.53 | 1415 | 19 | 47 | `wheel=ok;rclick_esc=ok;f12_toggle=ok;ctrl_shortcuts=disabled` |
| 15 | 900 | `True` | 2 | 0.19% | 0.08% | 0.11% | 342.4 | 282.3 | -723.21 | 1413 | 19 | 47 | `wheel=ok;rclick_esc=ok;f12_toggle=ok;ctrl_shortcuts=disabled` |
| 20 | 1200 | `True` | 2 | 0.12% | 0.09% | 0.08% | 350.9 | 282.4 | -714.71 | 1413 | 19 | 47 | `wheel=ok;rclick_esc=ok;f12_toggle=ok;ctrl_shortcuts=disabled` |
| 25 | 1500 | `True` | 2 | 0.27% | 0.08% | 0.07% | 350.6 | 282.5 | -715.05 | 1413 | 19 | 47 | `wheel=ok;rclick_esc=ok;f12_toggle=ok;ctrl_shortcuts=disabled` |
| 30 | 1800 | `True` | 2 | 0.14% | 0.08% | 0.08% | 349.5 | 282.5 | -716.10 | 1413 | 19 | 47 | `wheel=ok;rclick_esc=ok;f12_toggle=ok;ctrl_shortcuts=disabled` |

**Kết thúc:** `EXITED_EARLY=False`, `EXIT_CODE=0`, `CLEAN_EXIT=True`, `LEFTOVER_PROCESSES=0`, `CONHOST=0`, `BOTTLES_LEAKED=0`.

### Biểu đồ ASCII — Private Bytes (MiB) theo thời gian

```text
MiB
1100 | * (1065.6, 7 PIDs)
 900 |
 700 |
 500 |
 350 |       *-------*-------*-------*-------*-------* (347.5 -> 349.5, 2 PIDs)
 200 |
   0 +-------+-------+-------+-------+-------+-------+--> phút
     0       5      10      15      20      25      30
```

### Phân tích rò rỉ & độ ổn định
- **Memory Saver hoạt động thực sự:** Ở `t=0`, 5 trang web thực vượt ngưỡng `1024 MiB` (`1065.6 MiB`, `7 PIDs`). Đến `t=5 min`, Memory Saver discard các tab nền và giải phóng **`718.11 MiB` (`-67.4%`)**, hạ xuống **`347.5 MiB` (`2 PIDs`)**.
- **Độ trôi bộ nhớ ở trạng thái ổn định (`t=5 -> t=30 min`, 25 phút):**
  - Private Bytes: `347.5 -> 349.5 MiB` (**`+2.0 MiB` / 25 phút ≈ `+0.08 MiB/phút`** — phẳng hoàn toàn).
  - Working Set: `284.2 -> 282.5 MiB` (**`-1.7 MiB`**).
- **Idle CPU%:** **`0.06% – 0.09%`** (`tail60%`: **`0.07% – 0.11%`**), **thấp hơn ~20× mục tiêu `< 2%`**.
- **Handles / GDI / USER:** Handles `1415 -> 1413` (`-2`), GDI `19 -> 19` (`0`), USER `47 -> 47` (`0`) — **không phát hiện rò rỉ tài nguyên Windows**.
- **Lưu ý trung thực:** Do Memory Saver discard 4 tab nền sau `t=0`, giai đoạn `t=5..30 min` đo độ bền của tiến trình trình duyệt + tab active + vòng lặp tương tác `wheel`/`right-click`/`F12` (không giữ cả 5 renderer sống cùng lúc). Đây chính là hành vi mong muốn trên máy RAM 8 GB.

---

## 4. Benchmark Công Bằng Brave Stable vs Helix (Đầy Đủ A–M)

- **Script:** `tools/phase16_5_bench_a_to_m.ps1` (ASCII PowerShell 5.1)
- **Dữ liệu gốc:** `docs/phase-16.5/data/bench_a_to_m.{txt,json}`
- **Brave Stable:** `C:\Users\lamgi\AppData\Local\BraveSoftware\Brave-Browser\Application\brave.exe` (temp `--user-data-dir` riêng)
- **Ghi chú CPU:** `cpu` là tổng multi-core (khớp định nghĩa Phase 16.2); `cpu_norm` chia cho `LOGICAL_CPUS=12` (khớp `< 2%` soak).
- **Ghi chú video cục bộ `H`/`I`:** Không có `sample_720p.mp4` / `sample_1080p.mp4` trên đĩa trong lần chạy này nên `H`/`I` đo shell YouTube công khai (MSE chưa có ở Servo `0.9.0`).

| Kịch bản | Helix Priv (MiB) | Brave Priv (MiB) | Δ Priv | Helix WS (MiB) | Brave WS (MiB) | Δ WS | Helix CPU (norm) | Brave CPU (norm) | Helix PIDs/Hnd/GDI/USR | Brave PIDs/Hnd/GDI/USR |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|
| **A: `1_blank`** | 306.8 | 309.7 | **-0.9%** | 201.3 | 425.7 | **-52.7%** | 2.6% (0.22%) | 78.61% (6.55%) | 2 / 1186 / 19 / 43 | 7 / 3474 / 97 / 94 |
| **B: `5_blank`** | 361.4 | 383.5 | **-5.8%** | 355.7 | 590.2 | **-39.7%** | 0.52% (0.04%) | 27.07% (2.26%) | 6 / 2270 / 19 / 47 | 11 / 4623 / 97 / 98 |
| **C: `10_blank`** | 426.5 | 500.2 | **-14.7%** | 526.6 | 806.5 | **-34.7%** | 0.52% (0.04%) | 17.23% (1.44%) | 11 / 3625 / 19 / 52 | 16 / 6084 / 97 / 103 |
| **D: `5_real_sites`** | 1481.5 | 664.3 | +123.0% | 1386.1 | 1027.0 | +35.0% | 151.69% (12.64%) | 142.5% (11.88%) | 7 / 4231 / 19 / 61 | 11 / 5460 / 97 / 101 |
| **E: `10_real_sites`** | 2530.3 | 1151.7 | +119.7% | 2734.9 | 1807.5 | +51.3% | 16.78% (1.40%) | 239.7% (19.97%) | 13 / 7464 / 19 / 77 | 17 / 8166 / 97 / 105 |
| **F: `js_heavy`** | 243.0 | 309.4 | **-21.5%** | 145.7 | 435.2 | **-66.5%** | 1.04% (0.09%) | 32.8% (2.73%) | 1 / 884 / 19 / 39 | 7 / 3486 / 97 / 94 |
| **G: `long_scroll`** | 243.8 | 276.0 | **-11.7%** | 144.9 | 448.8 | **-67.7%** | 0% (0%) | 29.62% (2.47%) | 1 / 884 / 19 / 39 | 7 / 3502 / 97 / 95 |
| **H: `youtube_720p_local`** | 730.2 | 814.4 | **-10.3%** | 645.5 | 900.8 | **-28.3%** | 5.86% (0.49%) | 54.19% (4.52%) | 4 / 2948 / 19 / 56 | 10 / 5153 / 97 / 102 |
| **I: `youtube_1080p_local`** | 737.3 | 781.0 | **-5.6%** | 641.5 | 907.1 | **-29.3%** | 5.86% (0.49%) | 70.3% (5.86%) | 4 / 3144 / 19 / 56 | 10 / 5183 / 97 / 104 |
| **J: `5_tabs_plus_video`** | 791.2 | 721.9 | +9.6% | 808.1 | 1013.7 | **-20.3%** | 10.55% (0.88%) | 71.13% (5.93%) | 9 / 4468 / 19 / 61 | 15 / 6505 / 97 / 107 |
| **K: `10_tabs_plus_video`** | 828.7 | 847.4 | **-2.2%** | 976.6 | 1227.2 | **-20.4%** | 6.26% (0.52%) | 80.6% (6.72%) | 14 / 5485 / 19 / 61 | 20 / 7967 / 97 / 112 |
| **L: `devtools_open`** | 284.7 | 470.2 | **-39.5%** | 202.0 | 630.0 | **-67.9%** | 151.58% (12.63%) | 19.9% (1.66%) | 1 / 885 / 19 / 39 | 8 / 4083 / 97 / 95 |
| **M: `vietnamese_ime`** | 243.1 | 297.5 | **-18.3%** | 145.2 | 449.4 | **-67.7%** | 0.39% (0.03%) | 40.82% (3.40%) | 1 / 884 / 19 / 39 | 7 / 3526 / 97 / 96 |

### Ghi chú trung thực cho các kịch bản mới `L` & `M`
- **`L:devtools_open`:** Helix mở DevTools docked qua `PostMessageW(VK_F12)` (`f12_postmessage_ok=True`) so với Brave `--auto-open-devtools-for-tabs` trên cùng `js_heavy.html`. Helix **tiết kiệm 39.5% Private Bytes và 67.9% Working Set** (1 tiến trình vs 8 tiến trình). **Tuy nhiên**, trong cửa sổ đo 4 giây ngay sau khi mở DevTools, CPU của Helix là `12.63%` (`gpu=42.18%`) so với Brave `1.66%` (`gpu=0%`) — đây là điểm cần điều tra/tối ưu trong Phase 16.6 (khả năng drawer đang redraw/repaint liên tục khi mở).
- **`M:vietnamese_ime`:** Dùng `SYNTHETIC_WM_CHAR_UNICODE` gửi 37 ký tự tiếng Việt có dấu UTF-16 (`Xin chào Việt Nam - tiếng Việt có dấu`) qua `PostMessageW(WM_CHAR)` tới `MainWindowHandle` riêng của từng trình duyệt — **không phải** gõ Telex/VNI tương tác thật qua TSF/UniKey/EVKey. Kiểm thử gõ UniKey/EVKey thủ công vẫn dùng checklist `docs/phase-16.5/data/ime_harness/UNIKEY_EVKEY_CHECKLIST.md`.

### So sánh nhanh với Phase 16.2 (`docs/phase-16.3/data/bench_a_to_m.txt`)
- `D:5_real_sites` Private Bytes: `1556.6 -> 1481.5 MiB` (**-75.1 MiB**).
- `E:10_real_sites` Private Bytes: `2398.4 -> 2530.3 MiB` (`+131.9 MiB`, biến động mạng/nội dung web thực, đo ở `t=12s` trước nhịp quét Memory Saver 15s đầu tiên).
- `L` và `M`: lần đầu có số liệu đo thực (`NOT_TESTED -> MEASURED`).
- Ở **mọi kịch bản**, Helix dùng **ít GDI (19 vs 97 — -80%)**, **ít USER (39–77 vs 94–112)**, **ít Handles**, và **ít tiến trình hơn** Brave Stable.

---

## 5. Đánh Giá Trung Thực Cho Máy RAM 8 GB & Ưu Tiên Phase 16.6

- **Điểm mạnh đã chứng minh:**
  1. **Endurance 30 phút sạch tuyệt đối:** `EXIT_CODE=0`, `stderr` 0 byte, idle CPU `0.06–0.09%`, không rò rỉ handle/GDI/USER, Memory Saver hạ ngay 5 tab web thực từ `1065.6 -> 347.5 MiB`.
  2. **Nhẹ hơn Brave rõ rệt** ở tab trống (`A–C`), trang JS/scroll cục bộ (`F–G`), YouTube shell (`H–I`), `10_tabs_plus_video` (`K`), **DevTools mở** (`L`: -39.5% Private / -67.9% WS), và **nhập Unicode tiếng Việt** (`M`: -18.3% Private / -67.7% WS).
- **Điểm yếu còn tồn tại (cần xử lý ở Phase 16.6):**
  1. **Peak ban đầu khi mở 5–10 trang web thực cùng lúc (`D: 1481.5 MiB`, `E: 2530.3 MiB`):** Cao gấp ~2.2× Brave trước khi Memory Saver kịp discard ở giây 15. Cần tối ưu lazy loading / tab throttling ngay khi mở nhiều tab, hoặc chia sẻ tài nguyên font/image cache tốt hơn giữa các renderer AppContainer.
  2. **CPU/GPU khi DevTools drawer đang mở (`L: 12.63% CPU / 42.18% GPU`):** Cần kiểm tra điều kiện `want_redraw` / timer repaint khi DevTools drawer hiển thị.
  3. **Tự động phát hiện `playing_audio` và `has_form_input`:** Đã có chốt bảo vệ trong `discard_tab`, nhưng cần nối thêm tín hiệu từ `servo-media` / DOM input để Memory Saver không vô tình discard tab đang có nhạc hoặc form chưa lưu.
  4. **Kiểm thử thủ công:** Gõ Telex/VNI thật qua UniKey/EVKey và soak tương tác `Ctrl+Tab`/`Ctrl+T`/`Ctrl+W` thực vẫn cần vòng QA tương tác của người dùng.
