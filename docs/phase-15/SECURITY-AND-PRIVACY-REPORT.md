# Báo cáo Bảo mật & Quyền riêng tư — Helix Browser Phase 15

**Phạm vi:** Work Package E (`security-net`)  
**Nhánh:** `feature/phase-15-browser-productization`  
**Trạng thái tài liệu:** Kiểm toán mã nguồn & triển khai hoàn tất; chờ Coordinator chạy `cargo test` tuần tự (giới hạn RAM 8 GB).  
**Lưu ý trung thực:** Helix **chưa** đạt ngang bằng bảo mật/quyền riêng tư (parity) với Chrome/Firefox/Edge về Site Isolation hoàn chỉnh, Safe Browsing, quản lý quyền gốc, kiểm soát SameSite/Partitioned cookies hoặc bảo vệ chống fingerprinting nâng cao.

---

## 1. Giải thích dứt điểm bằng chứng Phase 14.3: `user_r=true` và `child_spawn=true`

Trong báo cáo và log kiểm thử Phase 14.3 (`STAGE_F_PROBE`), hai trường in tắt `user_r=true` và `child_spawn=true` dễ gây hiểu nhầm thành "được phép đọc" hoặc "được phép spawn tiến trình con". Kiểm toán trực tiếp mã nguồn chứng minh điều **ngược lại hoàn toàn**:

| Nhãn in tắt Phase 14.3 | Trường thực tế trong `SelfSecurityReport` | Điều kiện trả về `true` trong `sandbox.rs` | Ý nghĩa chính xác |
|---|---|---|---|
| `win_temp_w=true` | `win_temp_write_blocked` ([sandbox.rs:41](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L41)) | `std::fs::write(...)` trả `Err` ([sandbox.rs:570-574](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L570-L574)) | Ghi `C:\Windows\Temp` **BỊ CHẶN** |
| `user_w=true` | `user_profile_write_blocked` ([sandbox.rs:43](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L43)) | `std::fs::write(...)` trả `Err` ([sandbox.rs:586-594](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L586-L594)) | Ghi `%USERPROFILE%` **BỊ CHẶN** |
| `user_r=true` | `user_profile_read_blocked` ([sandbox.rs:45](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L45)) | `File::open(&rp)` trả `Err(ErrorKind::PermissionDenied)` ([sandbox.rs:597-605](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L597-L605)) | Đọc `%USERPROFILE%` **BỊ TỪ CHỐI (`PermissionDenied`)** |
| `parent_open=true` | `parent_open_all_access_blocked` ([sandbox.rs:47](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L47)) | `OpenProcess(PROCESS_ALL_ACCESS, browser_pid)` trả `Err` ([sandbox.rs:609-620](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L609-L620)) | Mở handle toàn quyền vào Browser Process **BỊ CHẶN** |
| `child_spawn=true` | `child_spawn_blocked` ([sandbox.rs:49](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L49)) | `Command::new("cmd.exe").args(["/c", "exit", "0"]).output().is_err()` ([sandbox.rs:623-626](file:///C:/Users/shuut/Documents/HelixEngine/crates/helix-media/src/sandbox.rs#L623-L626)) | Tạo tiến trình con `cmd.exe` **BỊ CHẶN** |

Nguồn gây nhầm lẫn là dòng in tắt tại `crates/helix-servo-shell/tests/media_sandbox_logonsid_p14_3.rs:60` (không nằm trong phạm vi sửa đổi của Agent D).

### Cải tiến Phase 15 trong `crates/helix-media/src/sandbox.rs`
- Giữ nguyên **100%** tên trường struct `SelfSecurityReport` để không phá vỡ wire format trong `crates/helix-media/src/protocol.rs:1017-1029, 1224-1234`.
- Bổ sung chú thích tài liệu ghi rõ quy ước `true = ĐÃ CHẶN / TỪ CHỐI TRUY CẬP (an toàn)`.
- Bổ sung `SelfSecurityReport::format_summary(&self)` và `SelfSecurityReport::all_isolation_probes_blocked(&self)`.
- Mở rộng chuỗi `detail` bên trong `run_self_security_probe()` để luôn in tên đầy đủ (`win_temp_write_blocked=... user_profile_write_blocked=... user_profile_read_blocked=... parent_open_all_access_blocked=... child_spawn_blocked=...`) ngay cả khi caller chỉ log `report.detail` (~260 byte, nằm xa dưới trần `1024` byte của `protocol.rs`).

---

## 2. Kiểm toán bề mặt bảo mật hiện tại (theo mã nguồn)

| Thành phần / Kiểm soát | Trạng thái | Bằng chứng mã nguồn |
|---|---|---|
| **Renderer `AppContainer` (`Caps=0`, `Low IL 0x1000`, `in_job`)** | `IMPLEMENTED` / `TESTED` (Phase 13.4–14.3) | `engine.rs:446-496` kiểm chứng token kernel fail-closed ngay sau `spawn`; từ chối khởi chạy `-M` nếu không có `--no-sandbox-dev-only` (`engine.rs:670-678`). |
| **Media Utility `Restricted Token` + `LogonSid` (KHÔNG `TokenUser`)** | `IMPLEMENTED` / `TESTED` (Phase 14.3) | `sandbox.rs:490-545`: `DISABLE_MAX_PRIVILEGE \| LUA_TOKEN`, `RestrictedSids = [S-1-5-12, S-1-1-0, S-1-5-32-545, LogonSid]`, `S-1-16-4096` (`Low IL 0x1000`), `bInheritHandles = FALSE`. |
| **Job Object giới hạn cứng RAM `512 MiB` + UI restrictions** | `IMPLEMENTED` / `TESTED` (Phase 14.3) | `limits.rs:19` (`MEDIA_UTILITY_MEMORY_LIMIT_BYTES = 512 * 1024 * 1024`); `sandbox.rs:344-403` gắn trước `ResumeThread` (instruction #0); Renderer cũng đặt `sb_cfg.max_memory_bytes = 512 * 1024 * 1024` (`engine.rs:451`). |
| **Named Pipe `LogonSid` SDDL + `PIPE_REJECT_REMOTE_CLIENTS`** | `IMPLEMENTED` / `TESTED` (Phase 14.3), **hardened Phase 15** | `pipe.rs:199-245`: SDDL dùng `LogonSid` + `SY` (+ exact `AppContainer SID` khi có) + `S:(ML;;NW;;;LW)`; **Phase 15 bổ sung `is_valid_sddl_sid()` chống SDDL injection**. |
| **Xác thực CSPRNG `AuthHello` + kiểm tra PID hai chiều** | `IMPLEMENTED` / `hardened Phase 15` | `pipe.rs:58-70` (`BCryptGenRandom`), `protocol.rs:394-400` (`constant_time_eq_token`), `pipe.rs:150-191` (`GetNamedPipeServerProcessId` trên cả `-cmd` và `-evt`); **Phase 15 bổ sung đối chiếu `GetNamedPipeClientProcessId` giữa `-cmd` và `-evt` trong `DualPipeServer::accept()`**. |
| **Cô lập theo Origin / Same-Origin Policy (SOP)** | `IMPLEMENTED` / `TESTED` (Phase 13.4) | `tests/origin_isolation_sop.rs`: cùng `(scheme, host/IP, port)` dùng chung 1 `AppContainer`; khác port, IP vs `localhost`, khác scheme (`http://` vs `https://`) tách renderer riêng; SOP DOM, `postMessage`, `localStorage`/`sessionStorage`, iframe `sandbox`/`data:`/`blob:` pass. |
| **CORS, CSP `script-src 'none'`, `Referrer-Policy: no-referrer`** | `IMPLEMENTED` / `TESTED` (Phase 13.4) | `tests/wpt_compat.rs:297-415`: CORS chặn cross-origin thiếu ACAO, gửi preflight `OPTIONS`, chặn inline script với `script-src 'none'`, không rò rỉ `Referer` với `no-referrer`. |
| **Cổng điều hướng `HelixNavigationGate`** | `IMPLEMENTED` / **hardened Phase 15** | `security.rs:32-60`: chặn `""`, `javascript:`, `vbscript:`, `data:text/html`, URL sai định dạng và `file://` mặc định (`FileAccessPolicy::Disabled`). **Phase 15 bổ sung kiểm tra `validate_file_url()`** ngay cả khi caller cấu hình `AllowedRoots` để chặn path traversal thoát thư mục. |
| **Làm sạch tên tệp tải xuống & phân loại đuôi nguy hiểm** | `IMPLEMENTED` / `NOT_TESTED` (chờ Coordinator chạy) | **Mới Phase 15** trong `security.rs` (`#![forbid(unsafe_code)]`, `0` `.unwrap()`): `sanitize_download_filename`, `is_dangerous_download_extension`, `is_file_url_allowed`. |
| **Chế độ Duyệt riêng tư (`private_browsing`)** | `IMPLEMENTED` (tách `HttpState` bộ nhớ) | `engine.rs:682` gọi `servo_constellation::set_default_private_browsing(config.private_browsing)`; `disk_cache.rs:108-115` không ghi disk cache cho `HttpCacheAssignment::Private`. |

---

## 3. Các helper bảo mật mới trong `crates/helix-servo-shell/src/security.rs`

Toàn bộ giữ `#![forbid(unsafe_code)]`, `0` `.unwrap()`, `0` dependency mới:
1. **`sanitize_download_filename(raw: &str) -> String`**:
   - Tách bỏ đường dẫn cả POSIX (`/`) và Windows (`\`).
   - Loại bỏ ký tự điều khiển ASCII (`is_control()`) và Unicode bidi override (`U+200E`, `U+200F`, `U+202A..=U+202E`, `U+2066..=U+2069`) để chống giả mạo đuôi tệp (RLO spoofing).
   - Thay thế ký tự cấm trên Windows (`:`, `*`, `?`, `"`, `<`, `>`, `|`) bằng `_`.
   - Cắt khoảng trắng đầu/cuối và dấu chấm cuối (Windows tự bỏ dấu chấm/khoảng trắng cuối khi tạo tệp).
   - Triệt tiêu segment `.` / `..` và gộp `..` nhúng trong tên thành `_`; rơi về `"download"` nếu rỗng.
   - Thêm tiền tố `_` cho tên thiết bị dành riêng trên Windows (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, không phân biệt hoa/thường, kể cả khi có phần mở rộng như `CON.txt`).
   - Giới hạn độ dài tối đa `180` ký tự, ưu tiên bảo toàn phần mở rộng (`<= 16` byte).
2. **`is_dangerous_download_extension(filename: &str) -> bool`**:
   - Chạy qua `sanitize_download_filename` trước khi kiểm tra để chặn bypass bằng dấu chấm/khoảng trắng cuối hoặc bidi override.
   - Phân loại nguy hiểm không phân biệt hoa/thường cho đúng 12 đuôi: `.exe`, `.msi`, `.bat`, `.cmd`, `.ps1`, `.vbs`, `.js`, `.hta`, `.scr`, `.lnk`, `.jar`, `.dll`.
3. **`is_file_url_allowed(raw_url: &str, policy: &SchemePolicy) -> bool`**:
   - Từ chối ngay URL không phải `file://`, URL sai định dạng, hoặc `FileAccessPolicy::Disabled`.
   - Kiểm tra canonicalization nằm trong `AllowedRoots` thông qua `policy.file_access.validate_file_url()`.

---

## 4. Kiểm tra quyền riêng tư & các lỗ hổng đã biết (`KNOWN LIMITATIONS`)

1. **Thiếu `SameSite` và `Partitioned` cookies (CHIPS) ở Servo `0.9.0`** (`BLOCKED` ở upstream):
   - `patches/servo-net-0.9.0/cookie.rs:219`: `// TODO: Steps 17-19, same-site-flag`.
   - `patches/servo-net-0.9.0/cookie.rs:379-380`: `// TODO: Apply same site checks` & `// TOOD: Apply Partitioning checks`.
   - Tác động: thiếu phòng vệ CSRF gốc ở tầng cookie và chưa có cô lập third-party cookie partitioning.
2. **Servo `opts.config_dir` chưa được cấu hình** (`engine.rs:693-697`):
   - `cookie_jar.json`, `hsts_list.json`, `auth_cache.json` và SQLite HTTP disk cache đều **không** lưu xuống ổ đĩa giữa các phiên (vô tình tốt cho tính tạm thời, nhưng chưa hỗ trợ lưu đăng nhập/HSTS động bền vững cho chế độ thường).
3. **Chưa có Safe Browsing / danh sách chặn phishing-malware**, chưa có UI quản lý quyền theo origin (camera/mic/geolocation/notifications), chưa có DoH/DoT (dùng OS DNS `getaddrinfo`), chưa có kiểm tra thực thi tải tệp (download manager chưa nối `security.rs` vào `ServoTabEvent::DownloadUnsupported` tại `types.rs:394`).
4. **Cờ `strict` / `no_child` khi inspect từ ngoài tiến trình ngay lúc spawn**:
   - Đã ghi nhận ở Phase 14.3: khi Browser gọi `inspect_process_sandbox(pid)` trước khi child chạy `main`, `strict`/`no_child` còn `false`; ngay bên trong `SELF_SECURITY_PROBE` nội tại cả hai đều báo `true`.
5. **Chưa hoàn thiện kiểm chứng bằng chạy thật ở turn này**:
   - Bài test mới `crates/helix-servo-shell/tests/phase15_security_network.rs` đã viết xong nhưng **CHƯA ĐƯỢC CHẠY** bởi Agent D theo quy tắc giới hạn RAM 8 GB (`NOT_TESTED` cho tới khi Coordinator chạy `cargo test`).
   - Toàn bộ phần test của Phase 13.4 / 14.3 nêu trên là kết quả đối chiếu từ báo cáo/mã nguồn có sẵn trong repo, không phải kết quả vừa chạy lại.
