# Báo cáo Hồi quy Bảo mật (`SECURITY_REGRESSION`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46` (`main @ 36a9fd0` không thay đổi)
- **Ngày lập:** `2026-12-26`
- **Bằng chứng nguồn:**
  - [test_results_full.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_full.txt)
  - [test_results_integration.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_integration.txt)
  - [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)
  - [release_build_dumpbin.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/release_build_dumpbin.txt)
  - [compat_12sites.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/compat_12sites.txt)

---

## 1. Bất biến bảo mật được kiểm chứng tự động

| Bề mặt bảo mật | Bộ kiểm thử | Kết quả |
|---|---|---|
| **Sandbox tiến trình con (`AppContainer Caps=0`, `Low IL`, `Job 512 MiB`)** | `helix-sandbox` (`appcontainer_negative 2/2`, `appcontainer_profile_and_token 4/4`, `detailed_memory_profiler 1/1`, `windows_sandbox_enforcement 1/1`) | **`8/8 PASS`** |
| **Cách ly crash tiến trình con** | `sandbox_crash_recovery` (`killing_one_appcontainer_content_process_preserves_browser_and_sibling_tab`) | **`1/1 PASS`** (`23.79s`) |
| **Hồi quy bảo mật Phase 16 (IPC, SDDL, scheme gate, `file://`, download sanitization, AppContainer & Media Utility)** | `phase16_security_regression` | **`8/8 PASS`** (`0.79s`) |
| **Hardening Media Utility (fuzz 2,500 inputs, replay IPC, Low IL probe)** | `media_hardening_security` | **`4/4 PASS`** (`0.46s`) |
| **LogonSID & Media sandbox** | `media_sandbox_logonsid_p14_3` | **`2/2 PASS`** (`4.35s`) |
| **Same-Origin Policy & cô lập tiến trình theo origin** | `origin_isolation_sop` | **`4/4 PASS`** (chạy lại trực tiếp sau 1 lần timing flake ở `sop_dom_postmessage_storage_cookie_and_opaque_iframes`, chi tiết tại [TEST_RESULTS.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/TEST_RESULTS.md)) |
| **Chặn quảng cáo & tracker (Helix Shields)** | `helix-adblock` (`14/14 PASS`, `0.06s`), `phase16_shields_ui` (`6/6 PASS`, `0.15s`), `phase16_shields_integration` (`4/4 PASS` khi chạy lại trực tiếp sau 1 lần timing flake dưới tải) | **`PASS` (lưu ý rerun)** |
| **Chế độ riêng tư `--private` (0 ghi đĩa TSV/hồ sơ)** | `phase16_cli_profile` (`11/11 PASS`, `1.66s`), `phase16_2_devtools_native` (`private_mode_writes_zero_tsv_files_to_disk`) | **`PASS`** |
| **Bảo vệ ranh giới `#![forbid(unsafe_code)]` & DLL** | `Cargo.toml` (`unsafe_code = "forbid"`), `dumpbin` (`release_build_dumpbin.txt`) | **`FORBIDDEN_DLL_HITS=0`** (chỉ `imm32.dll` + DLL hệ thống Windows) |
| **Bảo toàn `bottles/` & không vượt cổng xác thực** | `compat_12sites.txt`, `interactive_qa.txt`, `compat_bench_stdout.txt` | **`BOTTLES_BEFORE=7`, `BOTTLES_AFTER=7`, `BOTTLES_LEAKED=0`** |

---

## 2. Đánh giá bảo mật các thay đổi mới của Phase 16.2 (`9139e46`)

- **Feature `servo/devtools`:** `devtools_server_enabled = false` mặc định lúc khởi động; chỉ bind loopback `127.0.0.1` kèm `request_devtools_connection` / `token`.
- **Feature `servo/brotli-compression-stream`:** Pure Rust (`brotli 9.1.6` có sẵn trong `Cargo.lock`), không thêm crate mới.
- **Vá `winit-0.30.13.diff` (`unsafe` nằm trong crate phụ thuộc `winit`, không phá vỡ `#![forbid(unsafe_code)]` của shell):** Chặn orphan `WM_CHAR` khi đang composing (`w.ime_state == ImeState::Disabled`) và reset `pending_high_surrogate` trên `WM_IME_STARTCOMPOSITION`, `WM_IME_ENDCOMPOSITION`, `WM_KILLFOCUS`.
- **Trình tải tệp `downloads.rs`:** Tái sử dụng `rustls 0.23` (`aws-lc-rs`, `tls12`), kiểm tra redirect qua `helix_network::validate_redirect`, giới hạn `MAX_HEADER_BYTES = 64 KiB`, `MAX_HEADERS = 256`, `MAX_REDIRECT_HOPS = 5`, `MAX_CONCURRENT_DOWNLOADS = 4`, sanitize tên tệp, tệp tạm `.helixdownload`.
- **Hoãn các feature rủi ro supply-chain/kiến trúc:** Giữ tắt `subtlecrypto` (41 crates có `ed448-goldilocks =0.14.0-pre.15`, `x448 =0.14.0-pre.12`, `aes-gcm/hazmat`), `webgl`, `no-wgl`, `webgpu`.

---

## 3. Các mục tồn đọng từ Phase 16 (cần theo dõi trước Public Beta/GA)

- `crates/helix-media/src/broker.rs:1324-1363` (va chạm `player_id` liên phiên — `MEDIUM` từ Phase 16).
- `patches/ipc-channel-0.23.2.diff` (`MEDIUM` từ Phase 16).
- 3 mục `MEDIUM` Shields từ Phase 16 (`THIRD-PARTY-LICENSES.md`, race `apply_validated_list_update`, `youtube_on` timeout kill).
- 2 cảnh báo deprecation `rustls::ClientConfig::builder` & `WebPkiServerVerifier::builder` trong `patches/servo-net-0.9.0/connector.rs:381,509`.

---

## Kiểm toán độc lập Phase 16.2

- **Kiểm toán viên:** `p16_2-auditor` (kiểm toán độc lập chỉ đọc, mốc `e8b34d0..9139e46`, đối chiếu 16 báo cáo tiếng Việt với `docs/phase-16.2/data/*`)
- **Skills kích hoạt:** `verification-before-completion`, `ponytail-review`
- **Phán quyết kiểm toán:** **`CONDITIONAL PASS`** (bảo mật/sandbox/IME/media vững và tài liệu trung thực; bị chặn khỏi `PASS` tuyệt đối do 2 khuyết tật hiển thị GPU, hồi quy RAM `D`/`E`, lỗi nối chuỗi `.replace()` tại `devtools.rs`, và 2 tiến trình `helix-servo.exe` còn chạy lúc kiểm toán).

### 1. Các hạng mục bảo mật & vệ sinh ĐẠT

- `#![forbid(unsafe_code)]` nguyên vẹn trong `helix-servo-shell` (`lib.rs:7`, `main.rs:3`, `Cargo.toml`) và `helix-adblock` (`lib.rs:14`).
- Không có `transmute`, `.unwrap()`, `.expect()`, `panic!`, hoặc `cmd /c` mới trong diff production.
- `crates/helix-sandbox/src/windows_sandbox.rs:418-436` (`query_wheel_scroll_lines`): **AN TOÀN** (bộ đệm `u32` căn chỉnh `&raw mut lines`, fallback `3`).
- `downloads.rs`: chỉ cho phép `http`/`https`, tái kiểm tra redirect qua `validate_download_url` + `helix_network::validate_redirect`, sanitize tên tệp traversal/reserved/bidi (`security.rs:117`), chế độ `--private` ghi `0` tệp TSV (`downloads.rs:719,776`), gọi `explorer.exe /select,` không qua shell (`downloads.rs:1066`).
- `engine.rs:897-898,1115-1117,163-167`: `devtools_server_enabled: false` mặc định khi khởi động, chỉ bind loopback `127.0.0.1:7000`, `request_devtools_connection` từ chối khi tắt; `json_quote_str` (`devtools.rs:2100-2125`) escape đúng.
- `helix-media`: `pipe.rs`/sandbox/Job `512 MiB` giữ nguyên; shutdown có giới hạn (`250ms` send / `500ms` join) không dùng `unsafe`.
- `winit-0.30.13.diff`: thả mutex trước mọi `send_event`, xóa cặp surrogate khi chuyển focus/IME, cổng `WM_CHAR` khi đang composing (`matches!(result, DefWindowProc(_)) && ime_allowed && ime_state == Disabled`) và bộ lọc `!ch.is_control()` đều hợp lý.
- Vệ sinh kho mã: `feature/phase-16-compatibility-release`, `HEAD=9139e46`, `main=36a9fd0`, `feature/phase-15-browser-productization=279c9b2`, `bottles/`=`7` tệp, `dist/` untracked (không đóng gói lại), 19 crate gốc `OTHER_CRATES_DIFF_LEN=0`, 16 tài liệu `.md` không rỗng trong `docs/phase-16.2/`, `helix-servo.exe=123,288,064 B` xác minh trên đĩa.
- Đối chiếu dữ liệu thô: toàn bộ số liệu và công bố trung thực khớp với dữ liệu gốc (UniKey/EVKey `NOT_TESTED`, GPU DevTools/scrollbar `PARTIAL`, soak `>180s` `NOT_TESTED`, hồi quy RAM `D`/`E`, YouTube MSE/EME `BLOCKED_BY_UPSTREAM`, runner 12 trang `incomplete_status_unknown`, và cả 2 ca timing flake).

### 2. Phát hiện có cấu trúc (`HIGH` / `MEDIUM` / `LOW` / `INFO`)

| Mức độ | Vị trí | Nội dung chi tiết |
|---|---|---|
| **`HIGH`** | `crates/helix-servo-shell/src/window.rs:298-360,1647-1723` *(đã công khai)* | `GpuPresenter::present_frame()` bỏ quên `devtools_h_px` khỏi `content_h` (L321) và gọi `self.window_rc.present()` (L360) *trước* các lệnh blit DevTools và scrollbar dọc (L1661-1722), gây `present()` lần hai với overlay mất/nhấp nháy. Nhánh GPU còn kiểm tra `ScrollbarAxis::Horizontal` (L1661) nhưng không vẽ và dùng `blit_framebuffer` không alpha-blend. |
| **`HIGH`** | `docs/phase-16.2/data/bench_a_to_m.txt` *(đã công khai)* | Hồi quy Private Bytes lớn so với Brave Stable trên đa tab web thực tế: `D:5_real_sites` `+366.4 MiB` (`1,546,608,640` vs `1,162,375,168`), `E:10_real_sites` `+1,466.6 MiB` (`3,291,553,792` vs `1,753,665,536`). |
| **`MEDIUM`** | `crates/helix-servo-shell/src/chrome/devtools.rs:1338-1359` *(lỗi mã nguồn mới)* | Chuỗi `.replace()` liên tiếp trong `build_snapshot_js`/`build_inspect_js`/`build_set_style_js` thay thế `__PROP__`/`__VALUE__` *bên trong* `__SELECTOR__` đã được thay trước đó nếu selector chứa đúng các token literal này (gãy cú pháp JS / tiêm mã vào `eval` ngữ cảnh trang). **Khắc phục:** thay thế placeholder một lượt (single-pass). |
| **`MEDIUM`** | Vệ sinh runtime *(lúc kiểm toán)* | Phát hiện `2` tiến trình `helix-servo.exe` đang chạy (`PID 3024`, `PID 19324`, khởi tạo `00:09:33`/`00:10:07` giờ máy; giữ nguyên khi kiểm toán chỉ đọc). **Xác minh sau kiểm toán:** cả `PID 3024` & `PID 19324` đã tự thoát (`0` tiến trình). Sau đó lúc `00:14:02`, người dùng mở cửa sổ trình duyệt tương tác `PID 15528` (`"New Tab — Helix"`, không có `--auto-close-ms`/`--headless`) cùng tiến trình con media `PID 9456` — cả hai được **giữ nguyên, không kill**. |
| **`LOW`** | `crates/helix-servo-shell/src/downloads.rs:1357-1358,1093-1102` | MotW `:Zone.Identifier` (`ZoneId=3`) được ghi *sau* khi `finalize_temp_file` đổi tên (khoảng trống ngắn chưa gắn nhãn; lỗi ghi ADS trả về `false` âm thầm). |
| **`LOW`** | `crates/helix-servo-shell/src/downloads.rs:958-977` | `allocate_unique_path` quay về ghi đè `(clean, candidate)` hiện có nếu cạn `MAX_CONFLICT_INDEX=9_999`. |
| **`LOW`** | `crates/helix-servo-shell/patches/winit-0.30.13.diff` (`event_loop.rs:1630`) | `wparam as u32` chưa mask `& 0xFFFF` (vô hại với BMP UTF-16, nhưng nên mask cho chặt chẽ). |
| **`LOW`** | Tài liệu & lưu trữ bằng chứng | `+4,870,656 B` trước đây cắt thành `+4.64 MiB` thay vì làm tròn `+4.65 MiB` (đã chỉnh ở `PERFORMANCE_REPORT.md` và `FINAL_REPORT_VI.md`); `interactive_qa.json` ghi `screenshot_bytes: 0` cho cả 6 ca dù 4 ảnh PNG tồn tại trên đĩa (`272,253–775,175 B`); kết quả chạy lại `origin_isolation_sop`/`phase16_shields_integration` và `helix-sandbox 8/8` / `helix-adblock 14/14` chưa lưu thành tệp log riêng trong `docs/phase-16.2/data/`. |
| **`INFO`** | `downloads.rs:1116`, `patches/servo-net-0.9.0/connector.rs:381,509` | `1` cảnh báo `dead_code` (`final_url`), `2` cảnh báo deprecation `rustls`, cùng backlog `MEDIUM` từ Phase 16 vẫn mở như nêu tại Mục 3. |
