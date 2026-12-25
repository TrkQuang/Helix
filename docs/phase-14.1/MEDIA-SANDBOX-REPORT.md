# Báo cáo Sandbox cho Media Utility Process (Phase 14.1)

- **Ngày xác minh:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening` @ `7e16f37`
- **Tệp thực thi chính:** `crates/helix-media/src/sandbox.rs`
- **ADR liên quan:** `ADR-0043-MEDIA-UTILITY-SANDBOX.md`

---

## 1. Mục tiêu bảo mật
Hạ đặc quyền tiến trình giải mã phương tiện (`--media-process`) từ Medium IL mặc định (Phase 14.0) xuống **Restricted Token + Low Integrity Level (`S-1-16-4096`) + `WindowsJobObject`**, theo nguyên tắc **fail-closed** (tuyệt đối không fallback sang Medium IL), trong khi:
- Bảo toàn **DXVA/D3D11 hardware decode (`hw=true`)**.
- Bảo toàn **WASAPI audio output**.
- Bảo toàn nguyên vẹn sandbox zero-capability **`AppContainer`** (`Caps=0`, `Low 0x1000`) của Renderer Process.

---

## 2. Cơ chế Cô lập Được Triển khai (`spawn_sandboxed_media_process`)

1. **`CreateRestrictedToken`:**
   - Cờ: `DISABLE_MAX_PRIVILEGE | LUA_TOKEN`.
   - Danh sách `RestrictedSids`:
     - `S-1-5-12` (*Restricted Code*)
     - `S-1-1-0` (*Everyone*)
     - `S-1-5-32-545` (*BUILTIN\Users*)
     - `TokenUser` (đọc vào `Vec<u64>` căn chỉnh 8-byte để tránh misaligned cast)
   - Lần chạy đầu tiên khi để `RestrictedSids = None`, kiểm chứng kernel fail-closed đã phát hiện `restricted=false` và từ chối chạy ngay — xác nhận cơ chế kiểm chứng hoạt động đúng thực chất.
2. **Low Mandatory Integrity Level:**
   - `SetTokenInformation(TokenIntegrityLevel, S-1-16-4096, SE_GROUP_INTEGRITY)`.
   - Mọi `PSID` cấp phát từ `ConvertStringSidToSidW` được quản lý bằng `OwnedSid` (`Drop` gọi `LocalFree`).
3. **Khởi tạo bị tạm dừng (`CREATE_SUSPENDED`):**
   - `bInheritHandles = FALSE` (chặn kế thừa handle từ Browser Process).
   - `CREATE_UNICODE_ENVIRONMENT` với minimal environment (`SystemRoot`, `WINDIR`, `LOCALAPPDATA`, `TEMP`, `TMP`).
   - Gắn `WindowsJobObject` (`KILL_ON_JOB_CLOSE | ACTIVE_PROCESS_LIMIT = 1 | PROCESS_MEMORY_LIMIT = 512 MiB | UI restrictions`) trước lệnh đầu tiên (`instruction #0`).
4. **Kiểm chứng kernel Fail-Closed:**
   - Gọi `inspect_process_sandbox(pid)` ngay trước `ResumeThread`.
   - Hủy tiến trình ngay nếu `il != 0x1000 || !is_restricted_token || !in_job_object || enabled_privilege_count > 1`.

---

## 3. Bằng chứng Kiểm chứng Thực nghiệm trên Windows 11 25H2

Nguồn: `cargo test --features servo-engine --test media_hardening_security -- --nocapture`

### 3.1. Kiểm tra Kernel Token tại thời điểm khởi chạy (trước `ResumeThread`)
```text
KERNEL_INSPECT pid=12136 il=0x1000 restricted=true in_job=true appcontainer=false strict=false no_child=false enabled_privs=["SeChangeNotifyPrivilege"]
```
*(Ghi chú: `strict=false no_child=false` lúc kiểm tra suspended là đúng vì process mitigation policy `StrictHandle` và `NoChildProc` được chính tiến trình con tự bật ở đầu `run_media_utility_process()` ngay sau khi resume.)*

### 3.2. Tự kiểm tra Cô lập (`SelfSecurityProbe`) **bên trong** tiến trình Low-IL đang chạy
```text
SELF_SECURITY_PROBE win_temp_blocked=true user_profile_blocked=true parent_open_blocked=true child_spawn_blocked=true il=0x1000 restricted=true in_job=true detail=il=0x1000 restricted=true in_job=true strict=true no_child=true enabled_privs=["SeChangeNotifyPrivilege"]
```

| Phép thử xâm nhập thực tế | Kết quả | Ý nghĩa bảo mật |
|---|---|---|
| Ghi file vào `C:\Windows\Temp\helix_media_il_probe_<pid>.tmp` | **BỊ CHẶN (`true`)** | Low IL `NO_WRITE_UP` ngăn ghi vào thư mục hệ thống |
| Ghi file vào `%USERPROFILE%\helix_media_il_probe_<pid>.tmp` *(suy ra từ `LOCALAPPDATA`, không giả `true` khi thiếu env)* | **BỊ CHẶN (`true`)** | Ngăn parser media bị khai thác ghi đè file người dùng |
| `OpenProcess(PROCESS_ALL_ACCESS, browser_pid)` | **BỊ CHẶN (`true`)** | Không thể đọc/ghi bộ nhớ hoặc inject Browser Process |
| Tạo tiến trình con `cmd.exe /c exit 0` | **BỊ CHẶN (`true`)** | Chặn leo thang bằng spawn shell (`NoChildProc` + `ACTIVE_PROCESS_LIMIT=1`) |
| `StrictHandleCheck` & `NoChildProcess` (sau resume) | **`strict=true`, `no_child=true`** | Mitigation policy hiệu lực thực tế |
| Privilege đang bật | Chỉ `SeChangeNotifyPrivilege` (1) | Không có privilege quản trị nào |

### 3.3. Kiểm chứng Sau Crash Recovery (`media_lifecycle_stress`)
```text
CRASH_RECOVERY_OK dead_pid=5652 new_pid=3916 il=0x1000 restricted=true in_job=true crashes=1
```
Tiến trình thay thế sau khi crash cưỡng bức vẫn được spawn lại trong cùng cấu hình Low-IL Restricted Token + Job Object.

### 3.4. Bảo toàn DXVA / WASAPI / Renderer `AppContainer`
- `media_codec_validation`: `480p`/`720p`/`1080p` H.264+AAC giải mã phần cứng **`hw=true`**, `dropped=0` dưới Low IL.
- `media_poc_integration`: MP4 + WASAPI audio (`underruns=0`) + pause/seek/stop hoạt động đầy đủ dưới Low IL.
- `media_servo_web`: `<video>` phát thực trong Renderer `AppContainer` (`-M --headless`) với `meta=true`, `w=854`, `h=480`, `playing=true`, `pausedOk=true`, `seekOk=true`.
- `origin_isolation_sop` (`4/4`) và `sandbox_crash_recovery` (`1/1`): giữ nguyên cô lập `AppContainer` của Renderer.

---

## 4. Giới hạn trung thực (Trade-offs)
- **Không dùng `AppContainer` cho Media Utility** ở Phase 14.1 (đã ghi rõ trong `ADR-0043`).
- **`TokenUser` có mặt trong `RestrictedSids`**: giúp pipe owner-only và D3D11/DXVA/WASAPI hoạt động ổn định trên Windows 11, nhưng đồng nghĩa quyền **đọc** một số tài nguyên thuộc chính user chưa bị cô lập ở mức `AppContainer`. Quyền **ghi** lên Medium/High IL đã được xác minh bị chặn.
