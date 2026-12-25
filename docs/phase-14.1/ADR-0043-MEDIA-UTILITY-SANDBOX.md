# ADR-0043 — Kiến trúc Sandbox cho Media Utility Process trên Windows

- **Trạng thái:** ĐÃ CHẤP NHẬN (Phase 14.1)
- **Ngày:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening`
- **Tài liệu liên quan:** `MEDIA-SECURITY-AUDIT.md`, `MEDIA-SANDBOX-REPORT.md`, `ADR-0042-MEDIA-BACKEND-SELECTION.md`

---

## 1. Bối cảnh
Ở Phase 14.0 (`3db8e9e`), `MediaBroker` khởi chạy tiến trình `--media-process` bằng `std::process::Command::spawn()`, do đó tiến trình giải mã phương tiện chạy dưới **Medium Integrity Level** mặc định của người dùng. Mặc dù đã có `WindowsJobObject`, `StrictHandle`, `NoChildProc` và `MFSTARTUP_NOSOCKET`, một lỗi bộ nhớ trong parser container hoặc MFT codec vẫn có thể ghi dữ liệu vào thư mục người dùng (`%USERPROFILE%`, `C:\Windows\Temp`) hoặc mở `OpenProcess(PROCESS_ALL_ACCESS)` lên Browser Process.

Yêu cầu Phase 14.1:
1. Hạ đặc quyền Media Utility Process xuống **Restricted Token + Low Integrity Level (`S-1-16-4096`)**.
2. Giữ nguyên **DXVA/D3D11 hardware video decoding** (`hw=true`) và **WASAPI audio**.
3. Tuyệt đối **fail-closed**: không bao giờ tự động fallback về Medium IL nếu tạo sandbox hoặc kiểm chứng token thất bại.
4. Không bao giờ suy yếu sandbox `AppContainer` (`Caps=0`, `Low 0x1000`) của Renderer Process.

---

## 2. Quyết định kiến trúc
Triển khai `crates/helix-media/src/sandbox.rs` (`spawn_sandboxed_media_process`):

1. **Restricted Token thực sự (`TokenIsRestricted == TRUE`):**
   - Gọi `CreateRestrictedToken` với cờ `DISABLE_MAX_PRIVILEGE | LUA_TOKEN` (loại bỏ toàn bộ privilege dư thừa, chỉ còn `SeChangeNotifyPrivilege` bắt buộc bởi Windows để duyệt đường dẫn; hạ nhóm Administrators thành `deny-only`).
   - Truyền `RestrictedSids = [S-1-5-12 (Restricted Code), S-1-1-0 (Everyone), S-1-5-32-545 (BUILTIN\Users), TokenUser]` để Windows kernel đặt `TokenIsRestricted = TRUE` và thực thi ACL pass thứ hai.
   - Đọc `TokenUser` vào vùng nhớ `Vec<u64>` căn chỉnh 8-byte; bọc mọi `PSID` cấp phát bởi `ConvertStringSidToSidW` trong `OwnedSid` (RAII `LocalFree`).
2. **Low Mandatory Integrity Level (`S-1-16-4096`):**
   - Gắn nhãn integrity bằng `SetTokenInformation(TokenIntegrityLevel, SE_GROUP_INTEGRITY)`.
   - Windows Mandatory Integrity Control (MIC) cưỡng chế chính sách `NO_WRITE_UP`, chặn ghi vào `C:\Windows\Temp`, `%USERPROFILE%`, và chặn `OpenProcess(PROCESS_ALL_ACCESS, browser_pid)`.
3. **Khởi chạy tối thiểu quyền và cách ly trước lệnh đầu tiên (`instruction #0`):**
   - `CreateProcessAsUserW` với `bInheritHandles = FALSE`, `CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT` và environment block tối thiểu (`SystemRoot`, `WINDIR`, `LOCALAPPDATA`, `TEMP`, `TMP`).
   - Gắn `WindowsJobObject` (`KILL_ON_JOB_CLOSE | ACTIVE_PROCESS_LIMIT = 1 | PROCESS_MEMORY_LIMIT = 512 MiB | UI restrictions`) trước khi `ResumeThread`.
   - Gọi `inspect_process_sandbox(pid)` fail-closed: hủy ngay tiến trình nếu `il != 0x1000 || !is_restricted_token || !in_job_object || enabled_privilege_count > 1`.
4. **Hardening ống pipe (`pipe.rs`):**
   - Utility pipe SDDL: `D:(A;;GA;;;OW)(A;;GA;;;SY)S:(ML;;NW;;;LW)` (cho phép kết nối từ Low IL mà vẫn chỉ giới hạn owner/SYSTEM).
   - `connect_dual_pipe_verified` kiểm tra `GetNamedPipeServerProcessId` trên **cả 2 pipe** (`-cmd` và `-evt`) khớp đúng `utility_pid` vừa tạo.
5. **Tự kiểm chứng (`SelfSecurityCheck` / `SelfSecurityReport`):**
   - Browser có thể gửi lệnh `SelfSecurityCheck { browser_pid }` để kiểm tra thực nghiệm ngay bên trong tiến trình Low-IL sống (`C:\Windows\Temp`, `%USERPROFILE%`, `OpenProcess(PROCESS_ALL_ACCESS)`, `cmd.exe`).

---

## 3. Đánh đổi được chấp nhận (Trade-offs)
- **Có `TokenUser` trong `RestrictedSids`:** Vì `TokenUser` hiện diện để đáp ứng pipe owner-only và các truy vấn COM/D3D11/MFT cấp người dùng, quyền **đọc** một số file do chính người dùng sở hữu không bị chặn tuyệt đối như `AppContainer`. Quyền **ghi** lên Medium/High IL, **mở handle tiến trình cha** và **tạo tiến trình con** đều đã được xác minh bị chặn thực tế bằng `SelfSecurityProbe`.
- **Chưa chuyển Media Utility sang `AppContainer` đầy đủ:** Để tránh rủi ro đứt gãy DXVA/D3D11/WASAPI trên Windows 11 trước khi có audio/GPU broker riêng; xem xét lại ở Phase 14.2/15 sau khi có *hardware-accelerated surface sharing* ổn định.

---

## 4. Phương án bị loại
- **Fallback sang Medium IL khi `CreateProcessAsUserW` lỗi:** Bị loại bỏ vì vi phạm nguyên tắc bảo mật fail-closed.
- **Chạy WMF in-process trong Renderer `AppContainer`:** Bị loại bỏ vì tăng bề mặt tấn công cho tiến trình chạy JavaScript không tin cậy và `MFTEnumEx`/D3D11/WASAPI bị giới hạn nghiêm trọng trong zero-capability `AppContainer`.
