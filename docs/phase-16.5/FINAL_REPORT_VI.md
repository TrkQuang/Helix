# BÁO CÁO TỔNG KẾT PHASE 16.5 — HELIX BROWSER
## Public Beta Hardening: Multi-Profile, Encrypted Vault, Full DPI & A11y, Pen-Test & 30-Minute Soak

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Baseline đầu Phase 16.5:** `93a73a6` (Phase 16.4)
- **Kiến trúc bất biến:** Helix Purple UI, Rust-first, Servo `0.9.0` Chromium-free (0 Chromium / WebView2 / CEF / Electron / Wry / FFmpeg / GStreamer), `#![forbid(unsafe_code)]` tại `helix-servo-shell` & `helix-adblock`, FFI `unsafe` mới (`DPAPI` & `NotifyWinEvent`) **chỉ** cô lập trong `crates/helix-sandbox/` (ADR-0040), **0 crate bên thứ ba mới**, Windows AppContainer (`Caps=0`, Low IL, Job `512 MiB`, exact-SID ACL), WMF + D3D11 zero-copy, `FORBIDDEN_DLL_HITS = 0`.
- **An toàn Git:** Chỉ commit cục bộ trên `feature/phase-16-compatibility-release`. **KHÔNG** push, merge, PR, rebase/reset. `main` giữ nguyên tại **`36a9fd0`**, `bottles/` và `dist/` không bị chạm (`BOTTLES_LEAKED = 0`, `DIST_COUNT = 0`).

---

## 1. Bảng Cổng Đánh giá Sẵn sàng Public Beta (Public Beta Readiness Gate)

| Hạng mục | Bằng chứng gốc | Kết quả thực tế | Trạng thái |
|---|---|---|---|
| **Multi-Profile & Guest** | [`PROFILES_AND_VAULT_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/PROFILES_AND_VAULT_REPORT.md) | `ProfileRegistry` cô lập `profiles/<id>/`, `--profile <id>`, `--guest` xóa sạch 100% khi đóng | **PASS** |
| **Encrypted Password Vault** | [`test_phase16_5_profiles_vault.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_5_profiles_vault.txt) | Opt-in (`false`), Win32 **DPAPI** (`CryptProtectData`), **0 plaintext** trên đĩa/Debug, exact-origin `https://`, `--private`/`--guest` 0 ghi đĩa, CSV có cảnh báo | **PASS** |
| **DPI 100%–200% & Hitbox** | [`test_phase16_5_dpi_a11y_ime.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_5_dpi_a11y_ime.txt) | `ScaleFactorChanged` làm mới scale/chrome/GPU tex/IME; **0.0 px drift** trên `[1.0, 1.25, 1.5, 1.75, 2.0]` | **PASS** |
| **A11y, Focus Ring & WCAG AA** | [`DPI_A11Y_IME_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/DPI_A11Y_IME_REPORT.md) | `F6`/`Shift+F6`/`Tab`, 2px Focus Ring Dark/Light, **112/112 cặp màu đạt WCAG AA**, `HelixA11yTree` + `NotifyWinEvent` | **PASS** |
| **IME Tiếng Việt** | `tools/phase16_5_ime_unikey_harness.ps1` | Đủ 5 vùng nhập (`AddressBar`, `FindBar`, `DevToolsConsole`, `SettingsInput`, `WebContent`); *(gõ tay UniKey/EVKey vật lý chờ người dùng chạy checklist)* | **PASS WITH NOTE** |
| **Pen-Test & Fuzzing** | [`SECURITY_PENTEST_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/SECURITY_PENTEST_REPORT.md) | Vá **3 `HIGH` + 1 `MEDIUM`** (`ContextMenu` URL, `SimpleDialog` RTL/origin, `downloads.rs` + `helix-network` HTTPS→HTTP downgrade, TOCTOU `privacy.rs`, `request_devtools_connection` `deny()`); 2.500 fuzz rule adblock **0 panic** | **PASS** |
| **Clippy & Static Safety** | [`clippy_servo_shell.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/clippy_servo_shell.txt), [`static_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/static_audit.txt) | **`CLIPPY_EXIT=0` (0 warning, 0 error)** trên `helix-servo-shell` & `helix-network` (có log gốc); `helix-sandbox` & `helix-adblock` cũng PASS (chưa tách file log clippy riêng); `UNSAFE_HITS=0`, `TRANSMUTE_HITS=0` | **PASS** |
| **Build Release & PE/DLL** | [`pe_and_dll_audit.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/pe_and_dll_audit.txt) | `122,489,344 B`, `AMD64`, `SUBSYSTEM=2 (Windows GUI)`, `DLL_COUNT=42`, **`FORBIDDEN_DLL_HITS=0`**, `BOTTLES_LEAKED=0` | **PASS** |
| **Endurance Soak 30 phút (1.800s)** | [`soak_30min.json`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/soak_30min.json) | Memory Saver thu hồi **`-718.11 MiB` (`7 → 2` PID)**; `t=5..30 min` phẳng **`347.5 → 349.5 MiB` (`+2.0 MiB`/25 phút)**; **`idle_cpu%=0.06%–0.09%`** (`< 2%`); handles `1415→1413`, GDI `19→19`, USER `47→47`; `CLEAN_EXIT=True`, `LEFTOVER_PROCESSES=0`, `CONHOST=0` | **PASS** |
| **Benchmark Brave Stable A–M** | [`bench_a_to_m.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/bench_a_to_m.txt) | Đủ **13/13 kịch bản**; **`L:devtools_open`** (`-39.5%` Priv, `-67.9%` WS), **`M:vietnamese_ime`** (`-18.3%` Priv, `-67.7%` WS); GDI `19` vs Brave `97` (`-80%`). *(Lưu ý: `H`/`I` mang nhãn `_local` nhưng `has_local_video: false` do không có MP4 trên đĩa; RAM active 5/10 tab thật trước sweep vẫn cao hơn Brave.)* | **PASS WITH NOTE** |

---

## 2. Tổng hợp Test Suites (187/187 PASS, 0 failed, 0 ignored)

| Bộ test | Tệp log | Kết quả |
|---|---|---:|
| `helix-sandbox` (incl. `dpapi`, `uia`, AppContainer) | [`test_helix_sandbox.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_helix_sandbox.txt) | **`16 passed; 0 failed`** |
| `helix-adblock` (incl. 2.500 fuzz rules `0.37s`) | [`test_helix_adblock.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_helix_adblock.txt) | **`23 passed; 0 failed`** |
| `helix-network` (incl. HTTPS→HTTP block) | [`test_helix_network.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_helix_network.txt) | **`19 passed; 0 failed`** |
| `phase16_5_profiles_vault` | [`test_phase16_5_profiles_vault.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_5_profiles_vault.txt) | **`8 passed; 0 failed`** |
| `phase16_5_dpi_a11y_ime` | [`test_phase16_5_dpi_a11y_ime.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_5_dpi_a11y_ime.txt) | **`7 passed; 0 failed`** |
| `phase16_5_security_pentest` | [`test_phase16_5_security_pentest.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_5_security_pentest.txt) | **`12 passed; 0 failed`** |
| `helix-servo-shell --lib` (`servo-engine --release`) | [`test_servo_shell_lib_release.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_servo_shell_lib_release.txt) | **`29 passed; 0 failed`** |
| 7 bộ hồi quy Phase 16.2/16.3 | [`test_servo_shell_regression.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_servo_shell_regression.txt) | **`48 passed; 0 failed`** |
| `phase16_cli_profile` (`servo-engine --release`) | [`test_phase16_cli_profile.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_cli_profile.txt) | **`11 passed; 0 failed`** |
| `phase16_shields_ui` (`servo-engine --release`) | [`test_phase16_shields_ui.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_shields_ui.txt) | **`6 passed; 0 failed`** |
| `phase16_security_regression` (`servo-engine --release`) | [`test_phase16_security_regression.txt`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/test_phase16_security_regression.txt) | **`8 passed; 0 failed`** |
| **TỔNG CỘNG** | | **`187 passed; 0 failed; 0 ignored`** |

*(Ghi chú: `helix-media` không sửa trong Phase 16.5, giữ nguyên `19/19 PASS` từ Phase 16.4.)*

---

## 3. Kiểm toán Độc lập (`Independent Phase 16.5 Public Beta Readiness Auditor`)

- **Phán quyết Public Beta Readiness Gate:** **`GO WITH NOTES`** (**`0 HIGH`**, `2 MEDIUM`, `6 LOW`, `7 INFO`).
- **`MEDIUM #1` (CSV export hardening — ĐÃ SỬA ở `src/window_ui.rs`):** Thêm kiểm tra lại `self.vault_export_warning_pending`, mở hộp thoại **`save_file_dialog`** thay vì ghi đè đường dẫn cố định `<download_dir>/helix-passwords-export.csv`, và chặn symlink qua `symlink_metadata`. Đồng thời vá **`LOW #3`**: giới hạn đọc `VaultImportCsv` bằng `File::open().take(MAX_STORE_FILE_BYTES + 1)`. *(Lưu ý: binary Release `122,489,344 B` được build ngay trước bản vá nhỏ `window_ui.rs` này; `clippy -- -D warnings` đã kiểm chứng lại sau sửa.)*
- **`MEDIUM #2` (Tự động bắt submit form web — ghi nhận trung thực cho Phase 16.6):** `PasswordVault::notify_form_submitted` đã sẵn sàng và có unit/pen-test đầy đủ nhưng hiện **chưa có call site tự động từ Servo DOM form submit** (người dùng quản lý/nhập thủ công qua Settings/CSV trong Phase 16.5).
- **`LOW` còn lại (đưa vào backlog Phase 16.6):** Dùng `write_volatile` cho zeroize bộ nhớ bí mật (`dpapi.rs`, `vault.rs`), rollback `import_csv` khi `save()` lỗi, hiển thị cảnh báo nếu `ProfileRegistry::load_or_init`/`PasswordVault::open` fallback và tránh ghi đè `active=` từ cửa sổ phụ `--profile`, lưu log gốc `clippy` cho `helix-sandbox`/`helix-adblock`, và chuẩn hóa nhãn `H`/`I` khi `has_local_video: false`.

---

## 4. Giới hạn Công bố Trung thực & Lộ trình Phase 16.6
1. **RAM active trên 5/10 tab JS nặng trước khi Memory Saver kích hoạt:** `D:5_real_sites` (`1,481.5 MiB` vs Brave `664.3 MiB`, đã giảm `-75.1 MiB` so với Phase 16.3) và `E:10_real_sites` (`2,530.3 MiB` vs `1,151.7 MiB` ở mốc `t=12s`). Tuy nhiên khi chạy thực tế trên máy 8 GB, Memory Saver thu hồi sạch **`-718.11 MiB`** sau ngưỡng chờ và giữ ổn định ~`349.5 MiB` suốt 30 phút.
2. **Chi phí CPU/GPU khi mở DevTools (`L:devtools_open`):** RAM thấp hơn Brave rất nhiều (`-39.5%` Priv, `-67.9%` WS), nhưng `cpu_norm=12.63%`, `gpu=42.18%` cần tối ưu redraw trong Phase 16.6.
3. **Kiểm thử thủ công vật lý còn chờ người dùng:** Gõ tương tác trực tiếp bằng **UniKey / EVKey** theo checklist [`UNIKEY_EVKEY_CHECKLIST.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/data/ime_harness/UNIKEY_EVKEY_CHECKLIST.md) (kịch bản `M` đo tự động bằng `SYNTHETIC_WM_CHAR_UNICODE`).
4. **Giới hạn upstream Servo `0.9.0` kế thừa từ Phase 16.4:** MSE/EME (YouTube Watch), CSS `mask-image`, `:has()`, Subgrid, `@container`, Web Animations native, Cache API, widget `<video controls>` native, `FontFaceSet.check()`, `navigator.locks`, và `media_benchmark.rs` seek-loop GPU target.
5. **Tương lai UIA sâu:** Hiện đã có `HelixA11yTree` + `NotifyWinEvent` (`OBJID_CLIENT`); full COM `IRawElementProviderSimple` để Narrator/NVDA đọc từng control là bước nâng cấp tiếp theo.

---

## 5. Danh sách 5 Báo cáo Phase 16.5
1. [`FINAL_REPORT_VI.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/FINAL_REPORT_VI.md)
2. [`PROFILES_AND_VAULT_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/PROFILES_AND_VAULT_REPORT.md)
3. [`DPI_A11Y_IME_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/DPI_A11Y_IME_REPORT.md)
4. [`SECURITY_PENTEST_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/SECURITY_PENTEST_REPORT.md)
5. [`SOAK_30MIN_AND_BENCH_REPORT.md`](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.5/SOAK_30MIN_AND_BENCH_REPORT.md)
