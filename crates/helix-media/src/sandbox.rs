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
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::{
    CreateRestrictedToken, GetTokenInformation, SetTokenInformation, TokenIntegrityLevel,
    TokenUser, DISABLE_MAX_PRIVILEGE, LUA_TOKEN, PSID, SID_AND_ATTRIBUTES, TOKEN_ADJUST_DEFAULT,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER,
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelfSecurityReport {
    /// True nếu ghi file vào `C:\Windows\Temp` bị hệ điều hành từ chối.
    pub win_temp_write_blocked: bool,
    /// True nếu ghi file vào thư mục `%USERPROFILE%` bị từ chối.
    pub user_profile_write_blocked: bool,
    /// True nếu `OpenProcess(PROCESS_ALL_ACCESS, browser_pid)` bị từ chối.
    pub parent_open_all_access_blocked: bool,
    /// True nếu tạo tiến trình con (`cmd.exe`) bị chặn.
    pub child_spawn_blocked: bool,
    /// Mandatory Integrity Level RID quan sát được ngay trong chính process con.
    pub self_integrity_rid: u32,
    /// True nếu `TokenIsRestricted != 0`.
    pub self_is_restricted: bool,
    /// True nếu process nằm trong Job Object.
    pub self_in_job: bool,
    /// Ghi chú lỗi chi tiết (nếu có bước nào không bị chặn).
    pub detail: String,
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
        "\"{}\" --media-process \"{}\" \"{}\"",
        exe_path.display(),
        pipe_name,
        token_hex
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

    // Query current TokenUser SID so restricting-SID ACL checks allow our owner-only pipe
    // and COM/D3D11 user-class lookups while Low IL (`0x1000`) enforces NO_WRITE_UP.
    let mut user_len: u32 = 0;
    // SAFETY: First call retrieves required buffer length for `TokenUser`.
    #[allow(unsafe_code)]
    let _ = unsafe {
        GetTokenInformation(
            HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&cur_owned)),
            TokenUser,
            None,
            0,
            &raw mut user_len,
        )
    };
    if user_len < std::mem::size_of::<TOKEN_USER>() as u32 {
        return Err(MediaError::Process(String::from(
            "GetTokenInformation(TokenUser) returned invalid length",
        )));
    }
    let mut user_buf = vec![0_u64; (user_len as usize).div_ceil(8)];
    // SAFETY: `user_buf` is 8-byte aligned and allocated to at least OS-reported byte size for `TOKEN_USER`.
    #[allow(unsafe_code)]
    unsafe {
        GetTokenInformation(
            HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&cur_owned)),
            TokenUser,
            Some(user_buf.as_mut_ptr().cast::<c_void>()),
            (user_buf.len() * std::mem::size_of::<u64>()) as u32,
            &raw mut user_len,
        )
    }
    .map_err(|e| MediaError::Process(format!("GetTokenInformation(TokenUser) failed: {e}")))?;
    // SAFETY: `user_buf` holds a valid, 8-byte-aligned `TOKEN_USER` structure populated by Windows kernel;
    // `user_buf` remains alive until after `CreateRestrictedToken` returns.
    #[allow(unsafe_code)]
    let user_sid = unsafe { (*(user_buf.as_ptr().cast::<TOKEN_USER>())).User.Sid };

    // Well-known SIDs needed in RestrictedSids so `IsTokenRestricted() == TRUE` in kernel
    // while System32 DLLs, DXVA/D3D11, and WASAPI remain usable under Low IL (`0x1000`).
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
            Sid: user_sid,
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
            HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&cur_owned)),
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
    drop(user_buf);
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
        "il=0x{:x} restricted={} in_job={} strict={} no_child={} enabled_privs={:?}",
        insp.integrity_level_rid,
        insp.is_restricted_token,
        insp.in_job_object,
        insp.strict_handle_check,
        insp.no_child_process,
        insp.enabled_privilege_names
    );

    SelfSecurityReport {
        win_temp_write_blocked,
        user_profile_write_blocked,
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
