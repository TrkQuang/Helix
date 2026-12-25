# Hoàn thiện sandbox Media Utility (`Media Sandbox Finalization`) — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Cổng chất lượng:** `GATE F / G7` — **PASS**  
**Ngày kiểm chứng:** 2026-12-25  
**Môi trường:** Windows 11 25H2 Pro x64 · Intel Core i5-12500H · RTX 3050 (`luid=0xfee3`) · Rust MSVC `1.99.1`.

## 1. Bước đột phá bảo mật Stage F: Loại bỏ `TokenUser` khỏi `RestrictedSids`

Ở các phase trước (14.0–14.2), `create_low_il_restricted_token()` trong `crates/helix-media/src/sandbox.rs` vẫn giữ `TokenUser` trong danh sách `RestrictedSids`, khiến ACL pass thứ 2 vẫn cho phép tiến trình Media Utility đọc các tệp thuộc quyền sở hữu của người dùng trong `%USERPROFILE%` (chỉ chặn ghi nhờ `Low IL 0x1000` `NO_WRITE_UP`).

Trong Phase 14.3 Stage F, nhóm kỹ thuật đã **loại bỏ hoàn toàn `TokenUser`** khỏi `RestrictedSids` và thay thế bằng `LogonSid` (`S-1-5-5-X-Y`) của phiên đăng nhập hiện tại:

- `S-1-5-12` (`Restricted Code`)
- `S-1-1-0` (`Everyone`)
- `S-1-5-32-545` (`BUILTIN\Users`)
- `{LogonSid}` (ví dụ thực tế khi chạy kiểm thử: `S-1-5-5-0-806029`)

Kết hợp cùng:
- Cờ `DISABLE_MAX_PRIVILEGE | LUA_TOKEN` (loại bỏ đặc quyền dư thừa và hạ nhóm Admin thành deny-only).
- `TokenIntegrityLevel` = `S-1-16-4096` (`Low IL 0x1000`).
- `bInheritHandles = FALSE` (chặn rò rỉ handle của Browser Process).
- `WindowsJobObject`: `ActiveProcessLimit = 1`, `KILL_ON_JOB_CLOSE`, giới hạn cứng RAM **`512 MiB`**, và `JOBOBJECT_BASIC_UI_RESTRICTIONS`.
- Kiểm chứng kernel **fail-closed** (`inspect_process_sandbox`) trước `ResumeThread` (instruction #0).

## 2. Kết quả kiểm chứng thực nghiệm (`media_sandbox_logonsid_p14_3`)

Không cần fallback giữ `TokenUser` — **toàn bộ giải mã DXVA `NV12` GPU và WASAPI đều chạy thành công**:

```text
STAGE_F_LOGON_SID=S-1-5-5-0-806029
STAGE_F_LOGONSID_PIPE_OK pid=6756
STAGE_F_PROBE pid=9360 il=0x1000 restricted=true in_job=true privs=1
  win_temp_w=true user_w=true user_r=true parent_open=true child_spawn=true
  detail=il=0x1000 restricted=true in_job=true strict=true no_child=true enabled_privs=["SeChangeNotifyPrivilege"]
STAGE_F_DECODE_480p gpu_frames=3 cpu_frames=0 err=None
STAGE_F_DECODE_720p gpu_frames=3 cpu_frames=0 err=None
STAGE_F_DECODE_1080p gpu_frames=3 cpu_frames=0 err=None
```

| Hạng mục kiểm chứng | Trạng thái | Chi tiết thực tế |
|---|---|---|
| Loại bỏ `TokenUser` khỏi `RestrictedSids` | **PASS** | Thay bằng `LogonSid` (`S-1-5-5-0-806029`); `TokenIsRestricted = true`. |
| Chặn **đọc** tệp thật trong `%USERPROFILE%` (`user_r`) | **PASS** | `broker.run_self_security_check()` tạo tệp tạm `.helix_read_probe_<pid>.tmp` (RAII Drop xóa sạch); tiến trình Media Utility bị kernel trả `PermissionDenied` (`user_r=true`). |
| Chặn **ghi** `%USERPROFILE%` (`user_w`) và `C:\Windows\Temp` (`win_temp_w`) | **PASS** | `user_w=true`, `win_temp_w=true`. |
| Chặn `OpenProcess(PROCESS_ALL_ACCESS, browser_pid)` | **PASS** | `parent_open=true`. |
| Chặn tạo tiến trình con (`cmd.exe`) | **PASS** | `child_spawn=true`, `no_child=true` (trong probe tự thân). |
| `StrictHandleCheck` & `enabled_privileges` | **PASS** | `strict=true`, chỉ giữ `SeChangeNotifyPrivilege` (`privs=1`). |
| Giải mã `DXVA NV12` GPU `480p / 720p / 1080p` + `WASAPI` | **PASS** | Cả 3 độ phân giải đều đạt `gpu_frames=3, cpu_frames=0, err=None`. |

## 3. So sánh kiến trúc cô lập: Media Utility vs Renderer

| Tiến trình | Cơ chế Sandbox | Quyền đặc biệt | Dữ liệu nhạy cảm được bảo vệ |
|---|---|---|---|
| **Renderer** | Windows `AppContainer` (`Caps=0`), `Low IL 0x1000`, `StrictHandle`, `NoChildProc` | Không nhận `DXGI` handle thô | Không thể truy cập filesystem, mạng tự ý, hoặc `ConfigureGpuTarget`. |
| **Media Utility** | `Restricted Token` (`LogonSid`, **không `TokenUser`**), `Low IL 0x1000`, `Job 512 MiB` | `DXVA`/`D3D11` & `WASAPI` hoạt động bình thường | Chặn đọc/ghi `%USERPROFILE%`, chặn ghi `C:\Windows\Temp`, chặn mở Browser Process, chặn sinh child process. |

## 4. Giới hạn còn lại & trạng thái

- **ĐÃ TRIỂN KHAI & ĐÃ KIỂM THỬ:** Loại bỏ `TokenUser`, `LogonSid` trong `RestrictedSids` và SDDL pipe, probe chặn đọc `%USERPROFILE%` thật, kiểm chứng DXVA 480p/720p/1080p + WASAPI.
- **LƯU Ý:** Khi chạy `inspect_process_sandbox(pid)` từ bên ngoài trên tiến trình vừa tạo (chưa vào `main`), cờ `strict` và `no_child` trong `KERNEL_INSPECT` báo `false` nhưng ngay trong `SELF_SECURITY_PROBE` nội tại (`detail=...`) cả hai đều báo **`strict=true no_child=true`** do các mitigation policy được áp lúc khởi tạo trong process con.
- **TIẾP THEO:** Stage G — bổ sung pre-buffering ~`40 ms` (trần `120 ms`) cho `WASAPI` và chạy hồi quy A/V sync 11/11.
