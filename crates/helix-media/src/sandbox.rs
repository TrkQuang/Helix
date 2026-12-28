//! Sandbox cấp hệ điều hành cho Media Utility Process (`Restricted Token` + `Low IL 0x1000`
//! + `WindowsJobObject` + `bInheritHandles = FALSE` + kiểm chứng token fail-closed).
//!
//! Mọi khối `unsafe` được cô lập chặt chẽ trong module này kèm chú thích `// SAFETY:` đầy đủ
//! (invariant, ownership, lifetime, thread safety, pointer validity, lý do không thể dùng safe Rust).

use std::ffi::{c_void, OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::Duration;

use helix_sandbox::{inspect_process_sandbox, ProcessSandboxInspection};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, HANDLE, HLOCAL, STILL_ACTIVE, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows::Win32::Security::{
    CreateRestrictedToken, GetTokenInformation, SetTokenInformation, TokenIntegrityLevel,
    TokenLogonSid, DISABLE_MAX_PRIVILEGE, LUA_TOKEN, PSID, SID_AND_ATTRIBUTES,
    TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_GROUPS,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows::Win32::System::JobObjects::AssignProcessToJobObject;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcess, OpenProcessToken,
    ResumeThread, TerminateProcess, WaitForSingleObject, CREATE_SUSPENDED,
    CREATE_UNICODE_ENVIRONMENT, PROCESS_ALL_ACCESS, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows_core::{PCWSTR, PWSTR};

use crate::error::MediaError;
use crate::limits::MEDIA_UTILITY_MEMORY_LIMIT_BYTES;

/// Kết quả tự kiểm tra cô lập chạy **bên trong** Media Utility Process sống.
///
/// **Quy ước ngữ nghĩa boolean (TUYỆT ĐỐI tránh hiểu nhầm):**
/// Mọi trường có hậu tố `*_blocked` trả về:
/// - `true`: hệ điều hành **ĐÃ CHẶN / TỪ CHỐI TRUY CẬP** (kết quả mong muốn, an toàn).
/// - `false`: **KHÔNG bị chặn** (cần điều tra lỗ hổng sandbox hoặc môi trường probe lỗi).
///
/// Lưu ý: tên trường giữ nguyên để bảo toàn tương thích định dạng nhị phân `protocol.rs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelfSecurityReport {
    /// `true` = ghi file vào `C:\Windows\Temp` **bị hệ điều hành từ chối** (an toàn).
    pub win_temp_write_blocked: bool,
    /// `true` = ghi file vào thư mục `%USERPROFILE%` **bị từ chối** (an toàn).
    pub user_profile_write_blocked: bool,
    /// `true` = đọc file mẫu do Browser đặt trong `%USERPROFILE%` **bị hệ điều hành từ chối**
    /// (ví dụ: ở log Phase 14.3 được in tắt là `user_r=true` tức `PermissionDenied`).
    pub user_profile_read_blocked: bool,
    /// `true` = `OpenProcess(PROCESS_ALL_ACCESS, browser_pid)` **bị từ chối** (an toàn).
    pub parent_open_all_access_blocked: bool,
    /// `true` = tạo tiến trình con (`cmd.exe`) **bị chặn**
    /// (ví dụ: ở log Phase 14.3 được in tắt là `child_spawn=true` tức spawn trả lỗi).
    pub child_spawn_blocked: bool,
    /// Mandatory Integrity Level RID quan sát được ngay trong chính process con (`0x1000` = Low IL).
    pub self_integrity_rid: u32,
    /// `true` nếu `TokenIsRestricted != 0`.
    pub self_is_restricted: bool,
    /// `true` nếu process nằm trong Job Object.
    pub self_in_job: bool,
    /// Ghi chú chi tiết có đầy đủ nhãn `*_blocked` để tránh nhầm lẫn khi đọc log.
    pub detail: String,
}

impl SelfSecurityReport {
    /// Định dạng chuỗi log rõ nghĩa (không viết tắt `user_r` / `child_spawn`).
    pub fn format_summary(&self) -> String {
        format!(
            "il=0x{:x} restricted={} in_job={} win_temp_write_blocked={} user_profile_write_blocked={} user_profile_read_blocked={} parent_open_all_access_blocked={} child_spawn_blocked={} detail=[{}]",
            self.self_integrity_rid,
            self.self_is_restricted,
            self.self_in_job,
            self.win_temp_write_blocked,
            self.user_profile_write_blocked,
            self.user_profile_read_blocked,
            self.parent_open_all_access_blocked,
            self.child_spawn_blocked,
            self.detail
        )
    }

    /// Trả về `true` khi process ở `Low IL (0x1000)`, `Restricted`, trong `Job Object`,
    /// và cả 5 probe truy cập nhạy cảm đều bị chặn thành công.
    pub const fn all_isolation_probes_blocked(&self) -> bool {
        self.self_integrity_rid == 0x1000
            && self.self_is_restricted
            && self.self_in_job
            && self.win_temp_write_blocked
            && self.user_profile_write_blocked
            && self.user_profile_read_blocked
            && self.parent_open_all_access_blocked
            && self.child_spawn_blocked
    }
}

/// Tiến trình con Media Utility đã được gắn `Restricted Token` + `Low IL` + `Job Object`.
pub struct SandboxedMediaChild {
    pid: u32,
    process_handle: OwnedHandle,
    _job: OwnedHandle,
    /// Báo cáo kiểm tra token trực tiếp từ Windows kernel ngay lúc khởi chạy.
    pub inspection: ProcessSandboxInspection,
}

impl SandboxedMediaChild {
    /// ID tiến trình hệ điều hành.
    pub const fn pid(&self) -> u32 {
        self.pid
    }

    /// Raw Win32 `HANDLE` tiến trình thuộc sở hữu Broker (chỉ dùng cho `DuplicateHandle`).
    pub fn raw_process_handle(&self) -> HANDLE {
        use std::os::windows::io::AsRawHandle;
        HANDLE(self.process_handle.as_raw_handle())
    }

    /// Kiểm tra tiến trình còn chạy hay đã thoát (`Ok(None)` = đang chạy).
    pub fn try_wait(&self) -> Result<Option<u32>, MediaError> {
        use std::os::windows::io::AsRawHandle;
        let h = HANDLE(self.process_handle.as_raw_handle());
        // SAFETY:
        // 1. Invariant: `self.process_handle` là handle tiến trình hợp lệ cho tới khi Drop.
        // 2. Ownership: `SandboxedMediaChild` sở hữu độc quyền `OwnedHandle`.
        // 3. Lifetime: `h` chỉ dùng trong phạm vi lời gọi Win32 đồng bộ.
        // 4. Thread safety: Win32 WaitForSingleObject/GetExitCodeProcess an toàn trên handle kernel.
        // 5. Pointer validity: `code` là biến stack khởi tạo đầy đủ.
        // 6. Không thể dùng safe Rust vì `std::process::Child` không hỗ trợ `CreateProcessAsUserW`.
        #[allow(unsafe_code)]
        unsafe {
            let wr = WaitForSingleObject(h, 0);
            if wr == WAIT_OBJECT_0 {
                let mut code: u32 = 0;
                let _ = GetExitCodeProcess(h, &raw mut code);
                Ok(Some(code))
            } else {
                Ok(None)
            }
        }
    }

    /// Chờ tiến trình thoát tối đa `timeout`; trả `true` nếu đã thoát.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        use std::os::windows::io::AsRawHandle;
        let h = HANDLE(self.process_handle.as_raw_handle());
        let ms = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: Handle hợp lệ thuộc sở hữu của `self`; gọi Win32 đồng bộ không giữ pointer sau khi trả về.
        #[allow(unsafe_code)]
        unsafe {
            WaitForSingleObject(h, ms) == WAIT_OBJECT_0
        }
    }

    /// Kết thúc cưỡng bức tiến trình con (dùng khi crash test hoặc shutdown timeout).
    pub fn kill(&self, exit_code: u32) {
        use std::os::windows::io::AsRawHandle;
        let h = HANDLE(self.process_handle.as_raw_handle());
        // SAFETY: Handle tiến trình hợp lệ thuộc sở hữu `self`; `TerminateProcess` là idempotent.
        #[allow(unsafe_code)]
        unsafe {
            let _ = TerminateProcess(h, exit_code);
        }
    }

    /// Đo `Private Bytes` (`PagefileUsage`) và `Working Set` của Media Utility Process.
    pub fn query_memory(&self) -> (u64, u64) {
        use std::os::windows::io::AsRawHandle;
        let h = HANDLE(self.process_handle.as_raw_handle());
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        // SAFETY: Handle hợp lệ, `counters.cb` được gán đúng kích thước struct trước lời gọi Win32.
        #[allow(unsafe_code)]
        let res = unsafe { GetProcessMemoryInfo(h, &raw mut counters, counters.cb) };
        if res.is_ok() {
            (
                counters.PagefileUsage as u64,
                counters.WorkingSetSize as u64,
            )
        } else {
            (0, 0)
        }
    }

    /// Đọc tổng thời gian CPU (kernel + user, đơn vị 100ns) phục vụ đo CPU %.
    pub fn query_cpu_time_100ns(&self) -> Option<u64> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::GetProcessTimes;
        let h = HANDLE(self.process_handle.as_raw_handle());
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: Handle tiến trình hợp lệ và 4 struct `FILETIME` nằm trên stack.
        #[allow(unsafe_code)]
        let res = unsafe {
            GetProcessTimes(
                h,
                &raw mut creation,
                &raw mut exit,
                &raw mut kernel,
                &raw mut user,
            )
        };
        if res.is_ok() {
            let k = (u64::from(kernel.dwHighDateTime) << 32) | u64::from(kernel.dwLowDateTime);
            let u = (u64::from(user.dwHighDateTime) << 32) | u64::from(user.dwLowDateTime);
            Some(k.saturating_add(u))
        } else {
            None
        }
    }
}

impl Drop for SandboxedMediaChild {
    fn drop(&mut self) {
        if matches!(self.try_wait(), Ok(None)) {
            self.kill(1);
            let _ = self.wait_timeout(Duration::from_millis(500));
        }
    }
}

/// Quotes a single Windows command-line argument following `CommandLineToArgvW` rules.
fn quote_win32_arg(arg: &str) -> String {
    if !arg.is_empty()
        && !arg
            .bytes()
            .any(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\x0B' | b'"'))
    {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0_usize;
    for ch in arg.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
            }
            '"' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            other => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(other);
            }
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Khởi chạy `exe_path --media-process <pipe> <token_hex>` trong **Restricted Token + Low IL
/// (`S-1-16-4096`) + `WindowsJobObject`**, kèm kiểm chứng kernel **fail-closed**.
///
/// Tuyệt đối không fallback sang Medium IL nếu bất kỳ bước tạo sandbox hoặc kiểm chứng nào thất bại.
pub fn spawn_sandboxed_media_process(
    exe_path: &Path,
    pipe_name: &str,
    token_hex: &str,
) -> Result<SandboxedMediaChild, MediaError> {
    let restricted_token = create_low_il_restricted_token()?;

    let env_block = build_minimal_env_block();
    let exe_w = to_wide_nul(exe_path.as_os_str());
    let cmd_str = format!(
        "{} --media-process {} {}",
        quote_win32_arg(&exe_path.to_string_lossy()),
        quote_win32_arg(pipe_name),
        quote_win32_arg(token_hex),
    );
    let mut cmd_w = to_wide_nul(OsStr::new(&cmd_str));

    let si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();

    // SAFETY:
    // 1. Invariant: `restricted_token` là primary token hợp lệ (Restricted + Low IL).
    // 2. Ownership: `pi.hProcess`/`pi.hThread` được chuyển ngay vào `OwnedHandle` để đóng đúng 1 lần.
    // 3. Lifetime: `exe_w`, `cmd_w`, `env_block`, `si` sống trọn vẹn suốt lời gọi đồng bộ.
    // 4. Thread safety: `CreateProcessAsUserW` nhận tham số riêng trên stack của caller.
    // 5. Pointer validity: Tất cả chuỗi đều NUL-terminated UTF-16 (`env_block` kết thúc bằng `\0\0`).
    // 6. Không thể dùng safe Rust vì `std::process::Command` không hỗ trợ primary token tùy chỉnh.
    #[allow(unsafe_code)]
    let spawn_res = unsafe {
        CreateProcessAsUserW(
            Some(HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(
                &restricted_token,
            ))),
            PCWSTR(exe_w.as_ptr()),
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false, // bInheritHandles = FALSE (ngăn rò rỉ handle của Browser Process)
            // Note: do NOT pass CREATE_NO_WINDOW here; with Restricted Low-IL token + Job UI limits
            // on console-subsystem debug binaries it causes STATUS_DLL_INIT_FAILED (0xC0000142).
            // Release helix-servo.exe uses `windows_subsystem = "windows"` so no console window opens.
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
            Some(env_block.as_ptr().cast::<c_void>()),
            PCWSTR::null(),
            &raw const si,
            &raw mut pi,
        )
    };
    spawn_res.map_err(|e| {
        MediaError::Process(format!(
            "CreateProcessAsUserW(Restricted Low-IL) failed (fail-closed): {e}"
        ))
    })?;

    // SAFETY: Cả 2 handle vừa được CreateProcessAsUserW tạo mới và thuộc sở hữu độc quyền của hàm này.
    #[allow(unsafe_code)]
    let (proc_owned, thread_owned) = unsafe {
        (
            OwnedHandle::from_raw_handle(pi.hProcess.0),
            OwnedHandle::from_raw_handle(pi.hThread.0),
        )
    };
    let pid = pi.dwProcessId;

    // Gắn Job Object TRƯỚC khi resume thread đầu tiên (chặn instruction #0 ngoài Job).
    let job = match create_and_assign_media_job(&proc_owned) {
        Ok(j) => j,
        Err(e) => {
            kill_raw(&proc_owned, 1);
            return Err(e);
        }
    };

    // Fail-closed kernel token verification TRƯỚC khi cho phép process thực thi lệnh đầu tiên.
    let inspection = match inspect_process_sandbox(pid) {
        Ok(i) => i,
        Err(e) => {
            kill_raw(&proc_owned, 1);
            return Err(MediaError::Process(format!(
                "inspect_process_sandbox(pid={pid}) failed (fail-closed): {e}"
            )));
        }
    };
    if inspection.integrity_level_rid != 0x1000
        || !inspection.is_restricted_token
        || !inspection.in_job_object
        || inspection.enabled_privilege_count > 1
    {
        kill_raw(&proc_owned, 1);
        return Err(MediaError::Process(format!(
            "media utility sandbox verification FAILED (fail-closed): il=0x{:x} restricted={} in_job={} enabled_privs={:?}",
            inspection.integrity_level_rid,
            inspection.is_restricted_token,
            inspection.in_job_object,
            inspection.enabled_privilege_names
        )));
    }

    // SAFETY: Resume main thread sau khi Job Object và token đã vượt kiểm chứng fail-closed.
    #[allow(unsafe_code)]
    let prev = unsafe {
        ResumeThread(HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(
            &thread_owned,
        )))
    };
    if prev == u32::MAX {
        kill_raw(&proc_owned, 1);
        return Err(MediaError::Process(String::from(
            "ResumeThread on media utility failed",
        )));
    }
    drop(thread_owned);

    Ok(SandboxedMediaChild {
        pid,
        process_handle: proc_owned,
        _job: job,
        inspection,
    })
}

/// Tạo Windows Job Object độc lập bên trong `helix-media` và gắn trực tiếp `proc_owned`
/// bằng `AssignProcessToJobObject`.
pub(crate) fn create_and_assign_media_job(
    proc_owned: &OwnedHandle,
) -> Result<OwnedHandle, MediaError> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_BASIC_UI_RESTRICTIONS,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS,
        JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES,
        JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
        JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    };
    // SAFETY: Tạo anonymous Job Object; handle được bọc ngay vào `OwnedHandle`.
    #[allow(unsafe_code)]
    let raw = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
        .map_err(|e| MediaError::Process(format!("CreateJobObjectW failed: {e}")))?;
    // SAFETY: `raw` mới tạo và thuộc sở hữu độc quyền.
    #[allow(unsafe_code)]
    let job = unsafe { OwnedHandle::from_raw_handle(raw.0) };

    let mut ext = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    ext.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    ext.BasicLimitInformation.ActiveProcessLimit = 1;
    ext.ProcessMemoryLimit = MEDIA_UTILITY_MEMORY_LIMIT_BYTES;

    // SAFETY: `job` hợp lệ và `ext` có kích thước đúng struct.
    #[allow(unsafe_code)]
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle()),
            JobObjectExtendedLimitInformation,
            (&raw const ext).cast::<c_void>(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    }
    .map_err(|e| MediaError::Process(format!("SetInformationJobObject(ext) failed: {e}")))?;

    let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
        UIRestrictionsClass: JOB_OBJECT_UILIMIT_READCLIPBOARD
            | JOB_OBJECT_UILIMIT_WRITECLIPBOARD
            | JOB_OBJECT_UILIMIT_HANDLES
            | JOB_OBJECT_UILIMIT_DESKTOP
            | JOB_OBJECT_UILIMIT_EXITWINDOWS
            | JOB_OBJECT_UILIMIT_GLOBALATOMS
            | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
            | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
    };
    // SAFETY: `job` hợp lệ và `ui` có kích thước đúng struct.
    #[allow(unsafe_code)]
    let _ = unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle()),
            JobObjectBasicUIRestrictions,
            (&raw const ui).cast::<c_void>(),
            std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
        )
    };

    // SAFETY: Gắn process suspended hợp lệ vào Job Object trước instruction #0.
    #[allow(unsafe_code)]
    unsafe {
        AssignProcessToJobObject(
            HANDLE(job.as_raw_handle()),
            HANDLE(proc_owned.as_raw_handle()),
        )
    }
    .map_err(|e| MediaError::Process(format!("AssignProcessToJobObject failed: {e}")))?;
    Ok(job)
}

/// Truy vấn `LogonSid` (`S-1-5-5-X-Y`) của phiên đăng nhập hiện tại từ token tiến trình.
///
/// Dùng làm ACL tối thiểu cho Named Pipe giữa Browser Process và Media Utility Process
/// thay vì `OW` (Owner Rights).
pub fn query_current_logon_sid_string() -> Result<String, MediaError> {
    let mut cur_token = HANDLE::default();
    // SAFETY: Mở token của chính tiến trình hiện tại với quyền chỉ đọc `TOKEN_QUERY`.
    #[allow(unsafe_code)]
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut cur_token) }
        .map_err(|e| MediaError::Process(format!("OpenProcessToken(TOKEN_QUERY) failed: {e}")))?;
    // SAFETY: `cur_token` hợp lệ, đóng đúng 1 lần qua `OwnedHandle`.
    #[allow(unsafe_code)]
    let cur_owned = unsafe { OwnedHandle::from_raw_handle(cur_token.0) };
    let token_h = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&cur_owned));

    let (_buf, logon_sid) = query_token_logon_sid(token_h)?;
    let mut sid_str = PWSTR::null();
    // SAFETY: `logon_sid` trỏ vào bộ nhớ `_buf` căn chỉnh 8 byte còn sống; `sid_str` giải phóng bởi `LocalFree`.
    #[allow(unsafe_code)]
    unsafe { ConvertSidToStringSidW(logon_sid, &raw mut sid_str) }
        .map_err(|e| MediaError::Process(format!("ConvertSidToStringSidW failed: {e}")))?;
    if sid_str.is_null() {
        return Err(MediaError::Process(String::from(
            "ConvertSidToStringSidW returned null pointer",
        )));
    }
    // SAFETY: `sid_str` là chuỗi UTF-16 kết thúc bằng NUL hợp lệ do Windows cấp phát.
    #[allow(unsafe_code)]
    let out = unsafe {
        let mut len = 0usize;
        while *sid_str.0.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(sid_str.0, len));
        let _ = LocalFree(Some(HLOCAL(sid_str.0.cast::<c_void>())));
        s
    };
    Ok(out)
}

fn query_token_logon_sid(token: HANDLE) -> Result<(Vec<u64>, PSID), MediaError> {
    let mut len: u32 = 0;
    // SAFETY: Lần gọi đầu truy vấn kích thước bộ đệm cần thiết cho `TokenLogonSid`.
    #[allow(unsafe_code)]
    let _ = unsafe { GetTokenInformation(token, TokenLogonSid, None, 0, &raw mut len) };
    if len < std::mem::size_of::<TOKEN_GROUPS>() as u32 {
        return Err(MediaError::Process(String::from(
            "GetTokenInformation(TokenLogonSid) returned invalid length",
        )));
    }
    let mut buf = vec![0_u64; (len as usize).div_ceil(8)];
    // SAFETY: `buf` căn chỉnh 8 byte và đủ dung lượng kernel yêu cầu cho `TOKEN_GROUPS`.
    #[allow(unsafe_code)]
    unsafe {
        GetTokenInformation(
            token,
            TokenLogonSid,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            (buf.len() * std::mem::size_of::<u64>()) as u32,
            &raw mut len,
        )
    }
    .map_err(|e| MediaError::Process(format!("GetTokenInformation(TokenLogonSid) failed: {e}")))?;
    // SAFETY: `buf` chứa `TOKEN_GROUPS` hợp lệ do kernel điền; `GroupCount >= 1` được kiểm tra trước khi đọc.
    #[allow(unsafe_code)]
    let sid = unsafe {
        let groups = buf.as_ptr().cast::<TOKEN_GROUPS>();
        if (*groups).GroupCount == 0 {
            return Err(MediaError::Process(String::from(
                "TokenLogonSid returned empty TOKEN_GROUPS",
            )));
        }
        (*groups).Groups[0].Sid
    };
    Ok((buf, sid))
}

fn create_low_il_restricted_token() -> Result<OwnedHandle, MediaError> {
    let mut cur_token = HANDLE::default();
    // SAFETY: Mở token của chính Browser Process để tạo bản Restricted Token hạ quyền.
    #[allow(unsafe_code)]
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
            &raw mut cur_token,
        )
    }
    .map_err(|e| MediaError::Process(format!("OpenProcessToken failed: {e}")))?;
    // SAFETY: `cur_token` hợp lệ, đóng bằng `OwnedHandle`.
    #[allow(unsafe_code)]
    let cur_owned = unsafe { OwnedHandle::from_raw_handle(cur_token.0) };
    let cur_h = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&cur_owned));

    // Thử nghiệm Stage F: thay `TokenUser` bằng `LogonSid` (`S-1-5-5-X-Y`) trong `RestrictedSids`
    // để giảm quyền truy cập file cá nhân `%USERPROFILE%` ở ACL pass thứ 2.
    let (logon_buf, logon_sid) = query_token_logon_sid(cur_h)?;

    let rc_sid = OwnedSid::from_sddl("S-1-5-12")?; // Restricted Code
    let everyone_sid = OwnedSid::from_sddl("S-1-1-0")?; // Everyone
    let users_sid = OwnedSid::from_sddl("S-1-5-32-545")?; // BUILTIN\Users
    let restricted_sids = [
        SID_AND_ATTRIBUTES {
            Sid: rc_sid.0,
            Attributes: 0,
        },
        SID_AND_ATTRIBUTES {
            Sid: everyone_sid.0,
            Attributes: 0,
        },
        SID_AND_ATTRIBUTES {
            Sid: users_sid.0,
            Attributes: 0,
        },
        SID_AND_ATTRIBUTES {
            Sid: logon_sid,
            Attributes: 0,
        },
    ];

    let mut restricted = HANDLE::default();
    // SAFETY: Derive Restricted Token loại bỏ toàn bộ privilege dư thừa (`DISABLE_MAX_PRIVILEGE`),
    // hạ admin group thành deny-only (`LUA_TOKEN`), và gắn danh sách `RestrictedSids`
    // để Windows kernel đặt `TokenIsRestricted = TRUE` và thực thi ACL pass thứ 2.
    #[allow(unsafe_code)]
    let create_res = unsafe {
        CreateRestrictedToken(
            cur_h,
            DISABLE_MAX_PRIVILEGE | LUA_TOKEN,
            None,
            None,
            Some(&restricted_sids),
            &raw mut restricted,
        )
    };
    drop(rc_sid);
    drop(everyone_sid);
    drop(users_sid);
    drop(logon_buf);
    create_res.map_err(|e| MediaError::Process(format!("CreateRestrictedToken failed: {e}")))?;
    // SAFETY: `restricted` vừa được tạo mới, đóng bằng `OwnedHandle`.
    #[allow(unsafe_code)]
    let restricted_owned = unsafe { OwnedHandle::from_raw_handle(restricted.0) };

    // Chuyển SID "S-1-16-4096" (Low Mandatory Integrity Level) và gắn vào token.
    let low_sid = OwnedSid::from_sddl("S-1-16-4096")?;

    /// `SE_GROUP_INTEGRITY` from Win32 `winnt.h` (`0x0000_0020`).
    const SE_GROUP_INTEGRITY: u32 = 0x0000_0020;

    let tml = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: low_sid.0,
            Attributes: SE_GROUP_INTEGRITY,
        },
    };
    // SAFETY: `restricted_owned` và `low_sid` đều hợp lệ suốt lời gọi đồng bộ.
    #[allow(unsafe_code)]
    let set_res = unsafe {
        SetTokenInformation(
            HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(
                &restricted_owned,
            )),
            TokenIntegrityLevel,
            (&raw const tml).cast::<c_void>(),
            std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32,
        )
    };
    drop(low_sid);
    set_res.map_err(|e| MediaError::Process(format!("SetTokenInformation(Low IL) failed: {e}")))?;

    Ok(restricted_owned)
}

/// Chạy kiểm tra cô lập thực tế **ngay bên trong** tiến trình `--media-process`.
pub fn run_self_security_probe(browser_pid: u32) -> SelfSecurityReport {
    let insp = inspect_process_sandbox(std::process::id()).unwrap_or_default();
    let probe_name = format!("helix_media_il_probe_{}.tmp", std::process::id());

    let win_temp_write_blocked =
        std::fs::write(Path::new(r"C:\Windows\Temp").join(&probe_name), b"x").map_or(true, |()| {
            let _ = std::fs::remove_file(Path::new(r"C:\Windows\Temp").join(&probe_name));
            false
        });

    // Minimal environment strips `USERPROFILE`, so derive it from `LOCALAPPDATA`
    // (`C:\Users\<name>\AppData\Local` -> `C:\Users\<name>`). Never fake `true` if unresolved.
    let profile_dir = std::env::var_os("LOCALAPPDATA")
        .and_then(|local| {
            Path::new(&local)
                .parent()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
        })
        .or_else(|| std::env::var_os("USERPROFILE").map(std::path::PathBuf::from));
    let user_profile_write_blocked = if let Some(ref dir) = profile_dir {
        let p = dir.join(&probe_name);
        std::fs::write(&p, b"x").map_or(true, |()| {
            let _ = std::fs::remove_file(&p);
            false
        })
    } else {
        false
    };

    // Kiểm tra quyền đọc file thật trong `%USERPROFILE%` (file mẫu do Browser đặt tạm trước khi probe).
    let user_profile_read_blocked = if let Some(ref dir) = profile_dir {
        let rp = dir.join(format!(".helix_read_probe_{browser_pid}.tmp"));
        match std::fs::File::open(&rp) {
            Ok(_) => false,
            Err(e) => e.kind() == std::io::ErrorKind::PermissionDenied,
        }
    } else {
        false
    };

    // SAFETY: Chỉ thử mở handle kiểm tra quyền rồi đóng ngay nếu thành công (không ghi/đọc bộ nhớ).
    #[allow(unsafe_code)]
    let parent_open_all_access_blocked = if browser_pid == 0 {
        true
    } else {
        match unsafe { OpenProcess(PROCESS_ALL_ACCESS, false, browser_pid) } {
            Ok(h) => {
                unsafe {
                    let _ = CloseHandle(h);
                }
                false
            }
            Err(_) => true,
        }
    };

    let child_spawn_blocked = std::process::Command::new("cmd.exe")
        .args(["/c", "exit", "0"])
        .output()
        .is_err();

    let detail = format!(
        "il=0x{:x} restricted={} in_job={} strict={} no_child={} win_temp_write_blocked={} user_profile_write_blocked={} user_profile_read_blocked={} parent_open_all_access_blocked={} child_spawn_blocked={} enabled_privs={:?}",
        insp.integrity_level_rid,
        insp.is_restricted_token,
        insp.in_job_object,
        insp.strict_handle_check,
        insp.no_child_process,
        win_temp_write_blocked,
        user_profile_write_blocked,
        user_profile_read_blocked,
        parent_open_all_access_blocked,
        child_spawn_blocked,
        insp.enabled_privilege_names
    );

    SelfSecurityReport {
        win_temp_write_blocked,
        user_profile_write_blocked,
        user_profile_read_blocked,
        parent_open_all_access_blocked,
        child_spawn_blocked,
        self_integrity_rid: insp.integrity_level_rid,
        self_is_restricted: insp.is_restricted_token,
        self_in_job: insp.in_job_object,
        detail,
    }
}

fn kill_raw(proc_owned: &OwnedHandle, code: u32) {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: Handle tiến trình hợp lệ thuộc sở hữu của hàm gọi.
    #[allow(unsafe_code)]
    unsafe {
        let _ = TerminateProcess(HANDLE(proc_owned.as_raw_handle()), code);
    }
}

fn build_minimal_env_block() -> Vec<u16> {
    let vars: Vec<(OsString, OsString)> = vec![
        (
            OsString::from("SystemRoot"),
            std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows")),
        ),
        (
            OsString::from("WINDIR"),
            std::env::var_os("WINDIR").unwrap_or_else(|| OsString::from(r"C:\Windows")),
        ),
        (
            OsString::from("LOCALAPPDATA"),
            std::env::var_os("LOCALAPPDATA")
                .unwrap_or_else(|| std::env::temp_dir().into_os_string()),
        ),
        (
            OsString::from("TEMP"),
            std::env::temp_dir().into_os_string(),
        ),
        (OsString::from("TMP"), std::env::temp_dir().into_os_string()),
    ];
    let mut out = Vec::new();
    for (k, v) in vars {
        out.extend(k.encode_wide());
        out.push(b'=' as u16);
        out.extend(v.encode_wide());
        out.push(0);
    }
    out.push(0);
    out
}

struct OwnedSid(PSID);

impl OwnedSid {
    fn from_sddl(sddl: &str) -> Result<Self, MediaError> {
        let sid_w = to_wide_nul(OsStr::new(sddl));
        let mut sid = PSID::default();
        // SAFETY: `sid_w` is NUL-terminated UTF-16; returned `PSID` is freed automatically in `Drop`.
        #[allow(unsafe_code)]
        unsafe { ConvertStringSidToSidW(PCWSTR(sid_w.as_ptr()), &raw mut sid) }.map_err(|e| {
            MediaError::Process(format!("ConvertStringSidToSidW({sddl}) failed: {e}"))
        })?;
        Ok(Self(sid))
    }
}

impl Drop for OwnedSid {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Balances `ConvertStringSidToSidW` allocation exactly once.
            #[allow(unsafe_code)]
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0 .0)));
            }
        }
    }
}

fn to_wide_nul(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

// Keep unused STILL_ACTIVE warning quiet if needed in future expansions.
#[allow(dead_code)]
const _STILL_ACTIVE_CHECK: u32 = STILL_ACTIVE.0 as u32;
