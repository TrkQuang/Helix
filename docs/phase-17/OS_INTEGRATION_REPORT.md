# Báo cáo tích hợp hệ điều hành Windows — Helix Browser Phase 17 (Workstream 1)

## 1. Tóm tắt kết quả

| Hạng mục | Trạng thái | Bằng chứng xác thực |
|---|---|---|
| Icon 7 kích thước `assets/logo/helix.ico` | **PASS** | `39,824 B`, 7 ảnh PNG RGBA 32-bit (`16, 24, 32, 48, 64, 128, 256` px), `cornerA=0` |
| Manifest `crates/helix-servo-shell/helix-servo.exe.manifest` | **PASS** | XML hợp lệ (`1.0`), `asInvoker`, Win8.1/10/11 `supportedOS`, `PerMonitorV2`, `true/pm`, `UTF-8`, `longPathAware` |
| Tài nguyên `crates/helix-servo-shell/helix.rc` & `build.rs` | **PASS** | `rc.exe` (`10.0.22621.0\x64\rc.exe`) -> `RC_EXIT=0`, `42,436 B`; MSVC thêm `/MANIFEST:NO` riêng cho `helix-servo` |
| Single-Instance Named Pipe IPC (`helix-sandbox/src/single_instance.rs`) | **PASS** | SDDL bảo vệ `D:P(A;;GA;;;<USER_SID>)`, kiểm chứng kernel DACL trực tiếp, chặn scheme nguy hiểm, `Drop` đóng sạch |
| Đăng ký Default Browser, Uninstall, AUMID, `.lnk`, Jump List (`helix-sandbox/src/os_integration.rs`) | **PASS** | Kiểm thử cô lập `HKCU\Software\HelixTestPhase17_<pid>` -> `0` khóa sót lại; COM gốc (`IShellLinkW`, `IPersistFile`, `ICustomDestinationList`, `IObjectCollection`, `IPropertyStore`) |
| Phụ thuộc crate mới | **0** | Chỉ bổ sung 6 feature Win32 vào `windows-sys = "0.61.2"` có sẵn trong `crates/helix-sandbox/Cargo.toml` |
| Clippy & Test `helix-sandbox` | **PASS** | `CLIPPY_EXIT=0` (0 warning), `TEST_EXIT=0` (**25/25 PASS**, 0 failed, 0 ignored) |

---

## 2. Chi tiết kỹ thuật các file đã tạo/cập nhật

### 2.1. Icon ứng dụng 7 kích thước (`assets/logo/helix.ico`)
- Tái tạo từ `assets/logo/helix-logo.png` (`1254x1254`) bằng `System.Drawing` (`HighQualityBicubic` downsample trước, sau đó cắt góc bo tròn mượt 22% giữ nền trong suốt `alpha=0`).
- Kiểm chứng trực tiếp header `ICONDIR` và `IHDR` của cả 7 ảnh PNG nhúng bên trong:
  - `HDR (0, 1, 7) BYTES 39824`
  - `0: (16, 16)` `ihdr=(16, 16, 8, 6)` `cornerA=0`
  - `1: (24, 24)` `ihdr=(24, 24, 8, 6)` `cornerA=0`
  - `2: (32, 32)` `ihdr=(32, 32, 8, 6)` `cornerA=0`
  - `3: (48, 48)` `ihdr=(48, 48, 8, 6)` `cornerA=0`
  - `4: (64, 64)` `ihdr=(64, 64, 8, 6)` `cornerA=0`
  - `5: (128, 128)` `ihdr=(128, 128, 8, 6)` `cornerA=0`
  - `6: (256, 256)` (`dir=(0, 0)`) `ihdr=(256, 256, 8, 6)` `cornerA=0`

### 2.2. Application Manifest, `VERSIONINFO` và `build.rs`
- `crates/helix-servo-shell/helix-servo.exe.manifest`:
  - `requestedExecutionLevel level="asInvoker" uiAccess="false"`
  - `supportedOS`: Windows 8.1 (`{1f676c76-80e1-4239-95bb-83d0f6d0da78}`), Windows 10/11 (`{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}`)
  - `dpiAware = true/pm`, `dpiAwareness = PerMonitorV2`, `activeCodePage = UTF-8`, `longPathAware = true`
- `crates/helix-servo-shell/helix.rc`:
  - `1 ICON "../../assets/logo/helix.ico"`
  - `1 24 "helix-servo.exe.manifest"`
  - `1 VERSIONINFO`: `0.17.0.0`, `ProductName="Helix Browser"`, `ProductVersion="0.17.0-beta"`, `FileDescription="Helix Browser (Servo Engine)"`, `CompanyName="Helix Browser Project"`, `OriginalFilename="helix-servo.exe"`, `InternalName="helix-servo"`.
- `crates/helix-servo-shell/build.rs`:
  - Thêm `cargo:rerun-if-changed=helix-servo.exe.manifest` và truyền `/i <manifest_dir>` cho `rc.exe` (hoặc `-I <manifest_dir>` cho `windres`).
  - Dưới MSVC, truyền `cargo:rustc-link-arg-bin=helix-servo=/MANIFEST:NO` để tránh lỗi đụng độ `CVT1100` giữa `RT_MANIFEST` ID `1` tự nhúng và manifest mặc định của `link.exe`.

### 2.3. `crates/helix-sandbox/Cargo.toml`
- Không thêm bất kỳ crate bên thứ ba nào.
- Bổ sung các feature trên `windows-sys = "0.61.2"` hiện có:
  - `Win32_System_Com`
  - `Win32_System_IO` (cần thiết trong `windows-sys 0.61.2` để mở khóa `ReadFile`, `WriteFile`, `ConnectNamedPipe`)
  - `Win32_System_Registry`
  - `Win32_UI_Shell`
  - `Win32_UI_Shell_Common`
  - `Win32_UI_Shell_PropertiesSystem`
- Giữ nguyên `unsafe_code = "deny"` và `missing_docs = "warn"`; toàn bộ mã `unsafe` FFI nằm gọn trong `mod win_impl` kèm chú thích `// SAFETY:`.

### 2.4. Single-Instance Exact-SID Named Pipe IPC (`src/single_instance.rs`)
- Tên pipe: `\\.\pipe\LOCAL\helix-single-instance-<hash16>` (FNV-1a 64-bit từ đường dẫn profile đã chuẩn hóa chữ thường và bỏ dấu gạch chéo cuối).
- ACL hạt nhân: `D:P(A;;GA;;;<USER_SID>)` (Protected DACL chỉ cấp quyền `GENERIC_ALL` cho chính SID người dùng hiện tại; chặn người dùng khác, `Everyone`/`WD`, `Users`/`BU`, và `AppContainer`/`AC` Low-IL).
- Khởi tạo với `FILE_FLAG_FIRST_PIPE_INSTANCE`, `nMaxInstances = 1`, `PIPE_REJECT_REMOTE_CLIENTS`.
- Giao thức giới hạn kích thước `MAX_IPC_PAYLOAD_BYTES = 16 * 1024`, tối đa `64` URL/lượt, chỉ chấp nhận `ACTIVATE` và `OPEN_URL <url>`.
- `validate_external_open_target(&str) -> Result<String, String>`:
  - Cho phép: `http://`, `https://`, `helix://`, hoặc file nội bộ tồn tại `.html`/`.htm`/`.svg` (chuyển sang `file:///...` có percent-encoding an toàn, hỗ trợ kiểm tra `file:///...` nội bộ).
  - Từ chối: `javascript:`, `vbscript:`, `ms-msdt:`, `data:`, scheme lạ, đường dẫn UNC, NTFS ADS, ký tự điều khiển ASCII và ký tự bidi Unicode (`U+202A..=U+202E`, `U+2066..=U+2069`, `U+200E`, `U+200F`, `U+061C`).
- `forward_to_existing_instance(profile_key, urls)` gọi `GetNamedPipeServerProcessId` + `AllowSetForegroundWindow(server_pid)` để cho phép cửa sổ đang chạy bật lên foreground hợp lệ.
- `Drop` đặt cờ dừng nguyên tử và mở kết nối loopback đánh thức `ConnectNamedPipe`, đảm bảo thoát sạch thread nền và giải phóng pipe ngay lập tức.
- Stub an toàn cho nền tảng non-Windows trả về `Ok(None)` / `Ok(false)`.

### 2.5. Đăng ký Windows Shell, Shortcut & Jump List (`src/os_integration.rs`)
- `HELIX_APP_USER_MODEL_ID = "Helix.Browser.Beta"`.
- `set_app_user_model_id(id)` gọi `SetCurrentProcessExplicitAppUserModelID`.
- `register_default_browser_hkcu` / `unregister_default_browser_hkcu` ủy quyền xuống `register_default_browser_under("Software", ...)` / `unregister_default_browser_under("Software")` và gọi `SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, NULL, NULL)`.
- Cấu trúc khóa dưới `HKCU\<root_subkey>`:
  - `Clients\StartMenuInternet\Helix` (Default, `Capabilities\{ApplicationName, ApplicationDescription, ApplicationIcon}`, `Capabilities\URLAssociations\{http, https -> HelixURL}`, `Capabilities\FileAssociations\{.html, .htm, .svg -> HelixHTML}`, `DefaultIcon`, `shell\open\command`)
  - `RegisteredApplications` giá trị `Helix`
  - `Classes\HelixURL` (`URL Protocol = ""`, `shell\open\command = "\"<exe>\" -- \"%1\""`)
  - `Classes\HelixHTML` (`shell\open\command = "\"<exe>\" -- \"%1\""`)
- `register_uninstall_entry_under` / `unregister_uninstall_entry_under` tái sử dụng trực tiếp cho `helix-installer` (giữ `helix-installer` `#![forbid(unsafe_code)]`). Khi gỡ dưới root test cô lập (khác `Software\Microsoft\Windows\CurrentVersion\Uninstall`), vòng lặp `delete_empty_hkcu_key` tự dọn ngược lên từng cấp cha rỗng cho tới trước `Software` để không sót bất kỳ nhánh rỗng nào.
- `open_windows_default_apps_settings()` gọi `ShellExecuteW` tới `ms-settings:defaultapps`.
- `create_windows_shortcut(...)` dùng trực tiếp COM gốc `IShellLinkW` + `IPersistFile` (không spawn PowerShell, hỗ trợ đầy đủ Unicode tiếng Việt).
- `register_taskbar_jump_list(exe_path, app_id)` dùng trực tiếp COM gốc `ICustomDestinationList` + `IObjectCollection` + `IShellLinkW` + `IPropertyStore` (`PKEY_Title`), đăng ký 2 tác vụ thật: `"Cửa sổ mới"` (`--new-window`) và `"Cửa sổ riêng tư mới"` (`--private`).
  - Các vtable slot và CLSID/IID đã đối chiếu trực tiếp từ Windows SDK `10.0.22621.0\um\{ShObjIdl_core.h, ObjectArray.h, propsys.h, objidl.h, propkey.h}`.
  - Lưu ý trung thực: chưa gọi `register_taskbar_jump_list` trong unit test tự động để tránh làm bẩn `%APPDATA%\Microsoft\Windows\Recent\CustomDestinations` của người dùng; hàm này được biên dịch/kiểm tra clippy sạch và được `window.rs` gọi khi chạy thật.

---

## 3. Log xác thực nguyên văn

- `docs/phase-17/data/clippy_helix_sandbox.txt`: `CLIPPY_EXIT=0` (`Finished dev profile [unoptimized + debuginfo] target(s) in 2.11s`, 0 warnings, 0 errors).
- `docs/phase-17/data/test_helix_sandbox.txt`: `TEST_EXIT=0`:
  - `src\lib.rs` unit tests: **13 passed; 0 failed; 0 ignored** (gồm `live_pipe_has_exact_current_user_sid_dacl`, `exact_sid_sddl_is_protected_and_single_user`, `ipc_parser_drops_malicious_urls`, `profile_key_is_deterministic_and_case_insensitive`, `subkey_validation_blocks_traversal_and_empty`, DPAPI & UIA).
  - `tests\appcontainer_negative.rs`: **2 passed; 0 failed; 0 ignored**.
  - `tests\appcontainer_profile_and_token.rs`: **4 passed; 0 failed; 0 ignored**.
  - `tests\detailed_memory_profiler.rs`: **1 passed; 0 failed; 0 ignored**.
  - `tests\phase17_os_integration.rs`: **4 passed; 0 failed; 0 ignored** (`external_open_target_validation_enforces_strict_allowlist`, `single_instance_pipe_round_trip_and_exclusion`, `isolated_hkcu_default_browser_and_uninstall_round_trip_leaves_zero_keys`, `app_user_model_id_and_shortcut_creation_succeed`).
  - `tests\windows_sandbox_enforcement.rs`: **1 passed; 0 failed; 0 ignored**.
  - Tổng cộng: **25/25 PASS**.
- Kiểm tra `rc.exe`:
  - `RC_PATH=C:\Program Files (x86)\Windows Kits\10\bin\10.0.22621.0\x64\rc.exe`
  - `RC_EXIT=0`, `RC_SIZE=42436` (file `.res` tạm trong `%TEMP%` đã được xóa ngay sau kiểm tra).
- Kiểm tra khóa registry test còn sót:
  - `reg query "HKCU\Software" /k /f "HelixTestPhase17"` -> `REG_LEFTOVER_EXIT=1`, `End of search: 0 match(es) found.`

## 4. Ghi chú sự cố đã sửa trong phiên
1. Trong `windows-sys 0.61.2`, `ReadFile`, `WriteFile`, `ConnectNamedPipe` yêu cầu feature `Win32_System_IO` (vì tham số `lpOverlapped`). Đã bổ sung `"Win32_System_IO"` vào `crates/helix-sandbox/Cargo.toml` (0 crate mới).
2. Sửa `E0745` (lấy địa chỉ giá trị hằng tạm `PKEY_TITLE` / `IID_OBJECT_ARRAY`) bằng biến cục bộ trong `os_integration.rs`.
3. Sửa bug logic trong `build_exact_sid_sddl`: kiểm tra ký tự số và `-` trên phần sau `strip_prefix("S-1-")` thay vì cả tiền tố `"S-1-"` (đã bắt ngay bởi unit test live pipe và xác nhận PASS).
4. Chuẩn hóa 19 cast `as i32`/`as u32` sang `.cast_signed()`/`.cast_unsigned()` và đổi `listen_loop(pipe: &OwnedHandle, ...)` để đạt `clippy -D warnings` sạch tuyệt đối.

## 5. Giới hạn & ghi chú tiếp theo
- Windows 10/11 yêu cầu người dùng tự xác nhận trình duyệt mặc định trong `ms-settings:defaultapps` (không ứng dụng nào được phép tự ghi đè `UserChoice` hash một cách hợp lệ).
- File thực thi `helix-servo.exe` chưa ký số (`NotSigned`) trong bản Public Beta này.
- Jump List COM (`ICustomDestinationList`) nên được kiểm tra thủ công thêm bằng chuột phải biểu tượng trên taskbar sau khi `helix-servo.exe` bản Phase 17 hoàn tất build Release.
