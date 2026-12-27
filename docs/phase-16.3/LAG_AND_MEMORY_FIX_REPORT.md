# BÁO CÁO SỬA LỖI LAG TÍCH LŨY, CMD CHẠY NGẦM, GPU PRESENT & QUẢN LÝ RAM — PHASE 16.3

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Commit chính:** `742e9f7` (Milestone 2 — Workstream 1)
- **Binary kiểm chứng:** `crates\helix-servo-shell\target\release\helix-servo.exe` (`122,377,728` B ≈ `116.7 MiB`, `thin-LTO`)
- **Dữ liệu gốc:** [`docs/phase-16.3/data/soak_5min.json`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/soak_5min.json), [`docs/phase-16.3/data/soak_5min.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/soak_5min.txt), [`docs/phase-16.3/data/pe_and_dll_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/data/pe_and_dll_audit.txt)

## 1. Các nguyên nhân gốc đã khắc phục

1. **Cửa sổ CMD chạy ngầm & log spam đồng bộ (`crates/helix-servo-shell/src/main.rs`):**
   - Áp dụng `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` cho bản Release và `attach_parent_console_if_needed()` chỉ khi truyền cờ CLI.
   - Kết quả PE Header (`dumpbin /headers`): **`subsystem = 2 (Windows GUI)`**.
   - Kiểm chứng thực tế trên GPU GUI (`soak_5min.json` và `gui_ntp_default.png`): **`CONHOST_CHILDREN_OF_GUI = 0`** (không bật cửa sổ CMD).
   - Toàn bộ `println!`/`eprintln!` lặp theo frame/request được chặn sau cờ `--verbose` hoặc biến môi trường `HELIX_LOG`.

2. **Xóa vòng lặp polling `250 ms` & chuyển sang event-driven thực thụ (`crates/helix-servo-shell/src/window.rs`):**
   - Xóa hẳn việc gọi `shell.query_scrollbar_metrics()` (`SCROLLBAR_QUERY_JS`) mỗi `250 ms` khi idle; chỉ truy vấn lại (debounce `>= 60 ms`) sau sự kiện cuộn, resize, đổi tab, hoặc `LoadStatus::Complete`, và chỉ vẽ lại khi metrics thực sự thay đổi.
   - Thay `ControlFlow::WaitUntil(+16ms)` cố định bằng `ControlFlow::Wait` thực thụ; chỉ hẹn `16 ms` khi có media/animation đang chạy, `100 ms` khi đang tải file, và `15 s` cho vòng quét Memory Saver khi có tab nền.

3. **Sửa GPU Present / Blit Ordering & Texture Thrashing:**
   - Tách riêng `CachedGpuTex` (`strip_tex`, `overlay_tex`, `devtools_tex`, `vscroll_tex`, `hscroll_tex`) thay vì tái cấp phát `tex_image_2d` qua lại giữa kích thước cửa sổ và nội dung mỗi frame.
   - Xây dựng `AlphaQuadRenderer` (`#![forbid(unsafe_code)]`) vẽ Chrome UI, DevTools drawer (`F12`), thanh cuộn overlay dọc/ngang và popup/context menu **trước đúng 1 lần `window_rc.present()` duy nhất mỗi frame**.
   - Truyền chính xác `devtools_h_px` vào `PresentFrameInput` để tránh kéo giãn nội dung web khi mở DevTools.

4. **Memory Saver & Background Tab Discarding kiểu Brave/Chrome:**
   - Cấu hình mặc định trong `BrowserSettings`: `memory_saver_enabled = true`, `memory_saver_idle_secs = 300`, `memory_saver_threshold_mb = 1536`.
   - Vòng quét nền mỗi `15 s` loại bỏ `WebView` của tab nền không hoạt động (giữ nguyên tab đang ghim, đang phát media, hoặc có nhập form `has_form_input`), khôi phục tức thì khi người dùng bấm lại tab.

## 2. Kết quả Soak 5 phút trên 5 trang web thật (`tools/phase16_3_soak_5min.ps1`)

5 tab mở đồng thời (`wikipedia.org`, `developer.mozilla.org`, `github.com`, `google.com`, `bbc.com/news`) ở chế độ **GPU (`NVIDIA GeForce GTX 1650`, `luid=0xf8ad`, `interop=true`)**, `LOGICAL_CPUS=12`:

| Phút | `alive` | `pids` | Active CPU% (`5s` scroll) | Idle CPU% (`55s` nghỉ) | Private Bytes (MiB) | Working Set (MiB) | Δ Private (MiB) |
|---:|:---:|---:|---:|---:|---:|---:|---:|
| 0 | `True` | 7 | 0.00% | 0.00% | 1,023.16 | 1,100.11 | 0.00 |
| 1 | `True` | 7 | 0.10% | 0.15% | 1,008.04 | 1,096.11 | -15.12 |
| 2 | `True` | 7 | 0.08% | 0.23% | 1,008.20 | 1,096.18 | -14.96 |
| 3 | `True` | 7 | 0.03% | 0.11% | 973.62 | 1,089.18 | -49.54 |
| 4 | `True` | 7 | 0.05% | 0.16% | 973.95 | 1,089.47 | -49.21 |
| 5 | `True` | 7 | 0.15% | 0.15% | 974.64 | 1,090.68 | **-48.52** |

- **Idle CPU%:** `0.11% – 0.23%` (đạt xa mục tiêu `< 2.0%`).
- **Active Scroll CPU%:** `0.03% – 0.15%`.
- **Xu hướng RAM:** Giảm ròng **`-48.52 MiB`** trong 5 phút (không tăng tuyến tính).
- **Thoát sạch:** `EXITED_EARLY = False`, `CLEAN_EXIT = True`, **`LEFTOVER_PROCESSES = 0`**, **`CONHOST = 0`**.

## 3. Hạn chế thực tế còn tồn tại (trung thực)

- Trên benchmark `D:5_real_sites` (`1,556.6 MiB` Private vs Brave `698.1 MiB`) và `E:10_real_sites` (`2,398.4 MiB` vs Brave `1,265.5 MiB`), Helix vẫn ngốn Private Bytes cao hơn Brave `1.90×–2.23×` do kiến trúc 1 process nội dung/tab của Servo `0.9.0` + SpiderMonkey heap khi chưa quá thời gian chờ discard `300 s`. Chi tiết xem [`PERFORMANCE_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.3/PERFORMANCE_REPORT.md).
- Ở lần chạy soak đầu tiên (`task-2461`), tiến trình thoát sớm sau `t=0` trước khi bổ sung log chi tiết `alive`/`stderr`. Sau khi nâng cấp script (`task-2489`), toàn bộ 6 mốc `t=0..5` đều `alive=True, pids=7, CLEAN_EXIT=True` và `task-2470`/`task-2477` xác nhận GUI chạy ổn định sau sự kiện cuộn và quét Memory Saver.
