# Báo Cáo Bảo Mật, Kiểm Thử & Audit — Helix Browser Phase 16.4

- **Nhánh:** `feature/phase-16-compatibility-release` (nền `58ccaf7`)
- **Toolchain Release:** `stable-x86_64-pc-windows-msvc` (MSVC `vcvars64.bat`, `CARGO_BUILD_JOBS=2`)
- **Binary:** [helix-servo.exe](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/target/release/helix-servo.exe) (`122,291,712` bytes, `LAST_WRITE_UTC=2026-12-28T07:50:05.6922201Z`)
- **Tổng hợp kiểm thử:** **147 passed; 0 failed; 0 ignored**

## 1. Tổng hợp kết quả kiểm thử (verbatim từ logs)

| Crate / Bộ test | Profile / Feature | Kết quả | Thời gian | File log |
|---|---|---|---|---|
| `helix-adblock` (`clippy --all-targets -- -D warnings`) | `dev` | `0 warnings, 0 errors` | `1.20s` | [test_helix_adblock.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_adblock.txt) |
| `helix-adblock` (lib) | `dev` | `1 passed; 0 failed; 0 ignored` | `0.00s` | [test_helix_adblock.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_adblock.txt) |
| `helix-adblock` (`phase16_3_privacy`) | `dev` | `3 passed; 0 failed; 0 ignored` | `0.01s` | [test_helix_adblock.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_adblock.txt) |
| `helix-adblock` (`shields_integration`) | `dev` | `15 passed; 0 failed; 0 ignored` | `0.09s` | [test_helix_adblock.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_adblock.txt) |
| `helix-sandbox` (`clippy --all-targets -- -D warnings`) | `dev` | `0 warnings, 0 errors` | `9.44s` | [test_helix_sandbox.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_sandbox.txt) |
| `helix-sandbox` (`appcontainer_negative`) | `dev` | `2 passed; 0 failed; 0 ignored` | `3.04s` | [test_helix_sandbox.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_sandbox.txt) |
| `helix-sandbox` (`appcontainer_profile_and_token`) | `dev` | `4 passed; 0 failed; 0 ignored` | `0.07s` | [test_helix_sandbox.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_sandbox.txt) |
| `helix-sandbox` (`detailed_memory_profiler`) | `dev` | `1 passed; 0 failed; 0 ignored` | `0.02s` | [test_helix_sandbox.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_sandbox.txt) |
| `helix-sandbox` (`windows_sandbox_enforcement`) | `dev` | `1 passed; 0 failed; 0 ignored` | `0.00s` | [test_helix_sandbox.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_sandbox.txt) |
| `helix-media` (lib) | `dev` | `19 passed; 0 failed; 0 ignored` | `0.09s` | [test_helix_media.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_media.txt) |
| `helix-servo-shell` (`clippy --all-targets -- -D warnings`) | `release` + `servo-engine` | `0 warnings, 0 errors` | `1m 04s` | *(gate run trước build)* |
| `helix-servo-shell` (`build --bin helix-servo`) | `release` + `servo-engine` | `Finished release profile [optimized]` | `40m 29s` | [release_build.log](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/release_build.log) |
| `helix-servo-shell` (lib) | `release` + `servo-engine` | `28 passed; 0 failed; 0 ignored` | `0.05s` | [test_servo_shell_lib.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_servo_shell_lib.txt) |
| `phase16_2_devtools_native` | `dev` (default features) | `8 passed; 0 failed; 0 ignored` | `0.58s` | [test_servo_shell_integration.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_servo_shell_integration.txt) |
| `phase16_2_ime_input` | `dev` (default features) | `8 passed; 0 failed; 0 ignored` | `0.00s` | [test_servo_shell_integration.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_servo_shell_integration.txt) |
| `phase16_2_scroll_typo` | `dev` (default features) | `9 passed; 0 failed; 0 ignored` | `0.51s` | [test_servo_shell_integration.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_servo_shell_integration.txt) |
| `phase16_3_controls_and_context_menu` | `dev` (default features) | `6 passed; 0 failed; 0 ignored` | `0.00s` | [test_servo_shell_integration.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_servo_shell_integration.txt) |
| `phase16_3_shields_privacy_ui` | `dev` (default features) | `3 passed; 0 failed; 0 ignored` | `0.00s` | [test_servo_shell_integration.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_servo_shell_integration.txt) |
| `phase16_3_tabs_bookmarks_userdata` | `dev` (default features) | `6 passed; 0 failed; 0 ignored` | `0.01s` | [test_servo_shell_integration.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_servo_shell_integration.txt) |
| `phase16_native_ui` | `dev` (default features) | `8 passed; 0 failed; 0 ignored` | `0.81s` | [test_servo_shell_integration.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_servo_shell_integration.txt) |
| `phase16_cli_profile` | `release` + `servo-engine` | `11 passed; 0 failed; 0 ignored` | `12.69s` | [test_phase16_cli_profile.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_phase16_cli_profile.txt) |
| `phase16_shields_ui` | `release` + `servo-engine` | `6 passed; 0 failed; 0 ignored` | `0.08s` | [test_phase16_shields_ui.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_phase16_shields_ui.txt) |
| `phase16_security_regression` | `release` + `servo-engine` | `8 passed; 0 failed; 0 ignored` | `2.78s` | [test_phase16_security_regression.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_phase16_security_regression.txt) |
| **TỔNG CỘNG** | — | **`147 passed; 0 failed; 0 ignored`** | — | — |

> Ghi chú cảnh báo biên dịch:
> - `helix-servo-shell` với `--features servo-engine --release`: **0 warnings, 0 errors** (bao gồm `patches/servo-net-0.9.0` và `patches/servo-constellation-0.9.0`).
> - `helix-servo-shell` default features (khi tắt `servo-engine`): 7 cảnh báo `dead_code` chỉ liên quan các hàm UI chỉ gọi trong nhánh `#[cfg(feature = "servo-engine")]` (`TOOLTIP_DELAY_MS`, `Icon`, `Kind`, `drag_address`, `update_suggestions`, `is_web_url`, `Panel`, `move_focus`, `activate_focus`, `popup`).
> - `helix-media`: **0 warnings** trong `src/fmp4.rs`, `src/broker.rs`, `src/wasapi.rs`, `src/lib.rs`; giữ nguyên 3 cảnh báo cũ tại `src/wmf/wgl_interop.rs`.

## 2. Xác minh hồi quy bảo mật (`phase16_security_regression` & `helix-sandbox`)

Tất cả 8/8 bài `phase16_security_regression` đạt (`2.78s`):
- `download_sanitization_blocks_ads_reserved_names_traversal_and_spoofing ... ok`
- `scheme_gate_blocks_dangerous_obfuscated_and_data_schemes ... ok`
- `tab_crash_recovery_and_bounded_tracking_invariants ... ok`
- `file_url_blocks_unc_shares_device_paths_nul_and_traversal ... ok`
- `win_phase16_security::rejects_malformed_and_oversized_ipc_frames_and_payloads ... ok`
- `win_phase16_security::rejects_invalid_sddl_sids_and_unauthorized_pipe_clients ... ok`
- `win_phase16_security::appcontainer_profile_and_host_token_invariants ... ok`
- `win_phase16_security::media_utility_sandbox_enforces_low_il_job_and_isolation_probes ... ok`

Tất cả 8/8 bài `helix-sandbox` đạt (chạy ngoài sandbox để kiểm tra token & Job Object thực):
- Xác nhận AppContainer deny truy cập FS, pipe, network, process ngoài phạm vi trong khi vẫn cho phép thư mục `TEMP` scoped.
- Xác nhận browser process không nằm trong AppContainer, từ chối tên profile không hợp lệ và từ chối xóa profile khi child còn sống.
- Xác nhận Job Object và memory profiler báo cáo chính xác private WS, handles và threads.

## 3. Kiểm toán PE header, DLL imports & rò rỉ `bottles/`

Nguồn verbatim: [pe_and_dll_audit.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/pe_and_dll_audit.txt)

- **File:** `C:\GiaThuanFile\Helix\helix\crates\helix-servo-shell\target\release\helix-servo.exe`
- **Kích thước:** `122291712` bytes (`~116.6 MiB`)
- **Kiến trúc:** `MACHINE=0x8664 (0x8664=AMD64)`
- **Subsystem:** `SUBSYSTEM=2 (2=Windows GUI)`
- **Số DLL phụ thuộc (`dumpbin /dependents`):** `DLL_COUNT=42` (chỉ system Windows/UCRT/MSVC/WMF/D3D11/OpenGL32: `advapi32.dll`, `bcrypt.dll`, `bcryptprimitives.dll`, `combase.dll`, `comdlg32.dll`, `crypt32.dll`, `d3d11.dll`, `dbghelp.dll`, `dwmapi.dll`, `dxgi.dll`, `GDI32.dll`, `imm32.dll`, `KERNEL32.dll`, `mfplat.dll`, `mfreadwrite.dll`, `MSVCP140.dll`, `ntdll.dll`, `ole32.dll`, `oleaut32.dll`, `OPENGL32.dll`, `propsys.dll`, `psapi.dll`, `shell32.dll`, `USER32.dll`, `userenv.dll`, `uxtheme.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, `ws2_32.dll`, và bộ `api-ms-win-core-*` / `api-ms-win-crt-*`).
- **DLL cấm (`gstreamer`/`gst`/`ffmpeg`/`avcodec`/`avformat`/`chromium`/`cef`/`electron`/`webview2`/`libwebkit`):** `FORBIDDEN_DLL_HITS=0`
- **Rò rỉ thư mục `bottles/`:** `BOTTLES_COUNT=0`, `BOTTLES_LEAKED=0`

## 4. Static safety audit (`unsafe` / `transmute`)

Nguồn verbatim: [static_audit.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/static_audit.txt)

- **Phạm vi quét:** `helix\crates\helix-servo-shell\src`; `helix\crates\helix-adblock\src`; `helix\crates\helix-media\src\fmp4.rs`
- **`UNSAFE_HITS=0`** (loại trừ comment và chỉ thị `#![forbid(unsafe_code)]` / `unsafe_code = "forbid"`)
- **`TRANSMUTE_HITS=0`**
- Ghi chú: `crates/helix-servo-shell` giữ `[lints.rust] unsafe_code = "forbid"` và `crates/helix-media/src/fmp4.rs` đặt `#![forbid(unsafe_code)]` ở đầu file.

## 5. Vệ sinh mã hóa UTF-8 cho các file patch diff

Vì `servo-net-0.9.0` và `servo-constellation-0.9.0` được override bởi `[patch.crates-io]` nên Cargo không cache `.crate` gốc trong `%USERPROFILE%\.cargo\registry\cache\`. Hai file diff đã được chuẩn hóa sạch:

1. [servo-net-0.9.0.diff](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/patches/servo-net-0.9.0.diff) (**UTF-8 không BOM, LF**):
   - Đã loại bỏ hoàn toàn hunk nhiễu `.cargo-ok` ở đầu file (`net_has_cargo_ok=False`).
   - Đã nối sạch các hunk Phase 16.4 (`HELIX_DEFAULT_ACCEPT_LANGUAGE` / `helix_set_default_accept_language` cho `vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7` trong `http_loader.rs` & `fetch/methods.rs`, cùng `helix_is_third_party_host` dùng `reg_suffix` + `helix_is_ip_literal` guard).
2. [servo-constellation-0.9.0.diff](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/patches/servo-constellation-0.9.0.diff) (**UTF-8 không BOM, LF**, `36,453` bytes):
   - Đã chuyển đổi sạch từ **UTF-16LE BOM** (`60,438` bytes, `0xFF 0xFE`) sang **UTF-8 không BOM** (`LF`).
   - Đã đồng bộ đầy đủ các hunk Phase 16.4 cho `webview_content_process_pids(WebViewId) -> Vec<u32>` (dùng `std::rc::Weak` khớp `BrowsingContextGroup::event_loops`, không `unsafe`/`unwrap`/`panic` dưới `#![deny(unsafe_code)]`, `#![deny(clippy::unwrap_used)]`, `#![deny(clippy::panic)]`).

## 6. Ghi chú thay đổi Phase 16.4 đã đóng gói trong binary Release

- `patches/servo-net-0.9.0/http_loader.rs` & `fetch/methods.rs`: khớp 3P đa nhãn PSL (`reg_suffix` + guard IPv4/IPv6 literal) và `Accept-Language: vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7` (giữ nguyên header custom của tác giả và UA mặc định `Firefox/153.0`).
- `patches/servo-constellation-0.9.0/{process_manager.rs,event_loop.rs,constellation.rs,lib.rs}` + `src/media_backend.rs` + `src/engine.rs` + `src/window.rs`: theo dõi OS PID của content process theo `WebViewId` và nối WASAPI Mute Tab thật (`TabMuteOutcome::Applied` / `SharedProcess` / `Deferred`, ghi chú trung thực WebAudio còn dùng `DummyBackend`).
- `src/engine.rs`: đặt `layout_css_container_queries_enabled: false` (tránh panic `todo!()` tại `servo_dangerous_style_element.rs:466-468`), `intl_locale_override: String::from("vi-VN")`, và retry giới hạn tối đa 3 lần cho `capture_active_screenshot` khi gặp `navigation superseded`.
- `src/chrome/surface.rs` & `src/window.rs`: tách `browser_fullscreen` (`F11`) và `dom_fullscreen` (`requestFullscreen()`), ẩn toàn bộ chrome/sidebar/devtools khi fullscreen, và gọi `wv.exit_fullscreen()` khi nhấn `Esc` mà không phá trạng thái `devtools.open`/`sidebar.open`.
- `crates/helix-adblock/src/privacy.rs`: bổ sung 10 luật VN ad/tracker 0-FP vào `ABPVN_CORE_RULES` (được kiểm chứng bởi `abpvn_core_blocks_verified_vn_trackers_without_cdn_false_positives`).
- `crates/helix-media/src/{fmp4.rs,broker.rs,wasapi.rs,lib.rs}`: parser fMP4 pure-safe-Rust `#![forbid(unsafe_code)]` + `MuteRegistry` per-PID/global + `effective_audio_gain`.
- Lưu ý: `crates/helix-servo-shell/src/ime.rs` có diff 5 dòng từ trước phiên làm việc này và không bị chỉnh sửa.
