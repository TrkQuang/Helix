//! Independent OS-level Windows token, `AppContainer`, Job, and mitigation inspector.
//!
//! Queries kernel state directly via `OpenProcessToken` / `GetTokenInformation` /
//! `IsProcessInJob` / `GetProcessMitigationPolicy` rather than trusting child self-reports.

#[cfg(not(windows))]
use crate::appcontainer::AppContainerError;

/// Ground-truth sandbox posture observed from the Windows kernel for a live process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct ProcessSandboxInspection {
    /// Target OS process ID.
    pub pid: u32,
    /// True when `TokenIsAppContainer != 0`.
    pub is_app_container: bool,
    /// `AppContainer` SID (`S-1-15-2-...`) when `is_app_container` is true.
    pub app_container_sid: Option<String>,
    /// Token user SID (`S-1-5-21-...`).
    pub user_sid: Option<String>,
    /// Mandatory integrity RID (e.g., `0x1000` Low, `0x2000` Medium, `0x3000` High).
    pub integrity_level_rid: u32,
    /// Human-readable integrity label.
    pub integrity_label: String,
    /// Exact capability SIDs granted in `TokenCapabilities`.
    pub capability_sids: Vec<String>,
    /// Total group entries in `TokenGroups`.
    pub group_count: usize,
    /// Total privilege entries in `TokenPrivileges`.
    pub privilege_count: usize,
    /// Count of privileges currently enabled (`SE_PRIVILEGE_ENABLED`).
    pub enabled_privilege_count: usize,
    /// Exact names of privileges currently enabled (via `LookupPrivilegeNameW`).
    pub enabled_privilege_names: Vec<String>,
    /// True when `TokenIsRestricted != 0`.
    pub is_restricted_token: bool,
    /// True when the process is a member of any Windows Job Object.
    pub in_job_object: bool,
    /// True when `ProcessStrictHandleCheckPolicy` is enabled.
    pub strict_handle_check: bool,
    /// True when `ProcessChildProcessPolicy` (`NoChildProcessCreation`) is enabled.
    pub no_child_process: bool,
    /// Current open kernel handle count (`GetProcessHandleCount`).
    pub handle_count: u32,
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::c_void;
    use std::ptr;

    use windows_sys::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, LookupPrivilegeNameW,
        TokenAppContainerSid, TokenCapabilities, TokenGroups, TokenIntegrityLevel,
        TokenIsAppContainer, TokenIsRestricted, TokenPrivileges, TokenUser, SE_PRIVILEGE_ENABLED,
        TOKEN_APPCONTAINER_INFORMATION, TOKEN_GROUPS, TOKEN_MANDATORY_LABEL, TOKEN_PRIVILEGES,
        TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, GetProcessHandleCount, GetProcessMitigationPolicy,
        OpenProcess, OpenProcessToken, PROCESS_MITIGATION_POLICY,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::ProcessSandboxInspection;
    use crate::appcontainer::{last_error, sid_to_string, AppContainerError};
    use crate::windows_sandbox::OwnedHandle;

    const PROCESS_STRICT_HANDLE_CHECK_POLICY: PROCESS_MITIGATION_POLICY = 3;
    const PROCESS_CHILD_PROCESS_POLICY: PROCESS_MITIGATION_POLICY = 13;

    #[repr(C)]
    struct PolicyFlags {
        flags: u32,
    }

    fn query_token_buf(token: *mut c_void, class: i32) -> Result<Vec<u64>, AppContainerError> {
        let mut needed: u32 = 0;
        // SAFETY: Sizing query with NULL buffer returns required byte length.
        #[allow(unsafe_code)]
        let _ = unsafe { GetTokenInformation(token, class, ptr::null_mut(), 0, &raw mut needed) };
        if needed == 0 {
            return Err(AppContainerError::Win32 {
                op: "GetTokenInformation(size)",
                code: last_error(),
                detail: format!("class={class}"),
            });
        }
        let words = (needed as usize).div_ceil(std::mem::size_of::<u64>());
        let mut buf = vec![0_u64; words];
        // SAFETY: `buf` is 8-byte aligned and has at least `needed` bytes.
        #[allow(unsafe_code)]
        let ok = unsafe {
            GetTokenInformation(
                token,
                class,
                buf.as_mut_ptr().cast(),
                needed,
                &raw mut needed,
            )
        };
        if ok == 0 {
            return Err(AppContainerError::Win32 {
                op: "GetTokenInformation",
                code: last_error(),
                detail: format!("class={class}"),
            });
        }
        Ok(buf)
    }

    fn integrity_label(rid: u32) -> String {
        match rid {
            0x0000 => String::from("Untrusted (0x0000)"),
            0x1000 => String::from("Low (0x1000)"),
            0x2000 => String::from("Medium (0x2000)"),
            0x2100 => String::from("MediumPlus (0x2100)"),
            0x3000 => String::from("High (0x3000)"),
            0x4000 => String::from("System (0x4000)"),
            other => format!("RID(0x{other:04x})"),
        }
    }

    fn populate_token_identity(token_raw: *mut c_void, out: &mut ProcessSandboxInspection) {
        if let Ok(buf) = query_token_buf(token_raw, TokenIsAppContainer) {
            out.is_app_container = (buf[0] as u32) != 0;
        }
        if let Ok(buf) = query_token_buf(token_raw, TokenIsRestricted) {
            out.is_restricted_token = (buf[0] as u32) != 0;
        }
        if out.is_app_container {
            if let Ok(buf) = query_token_buf(token_raw, TokenAppContainerSid) {
                // SAFETY: `buf` holds `TOKEN_APPCONTAINER_INFORMATION` returned by the kernel.
                #[allow(unsafe_code)]
                let info = unsafe { &*buf.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>() };
                if !info.TokenAppContainer.is_null() {
                    out.app_container_sid = sid_to_string(info.TokenAppContainer).ok();
                }
            }
        }
        if let Ok(buf) = query_token_buf(token_raw, TokenUser) {
            // SAFETY: `buf` holds `TOKEN_USER`.
            #[allow(unsafe_code)]
            let info = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
            if !info.User.Sid.is_null() {
                out.user_sid = sid_to_string(info.User.Sid).ok();
            }
        }
        if let Ok(buf) = query_token_buf(token_raw, TokenIntegrityLevel) {
            // SAFETY: `buf` holds `TOKEN_MANDATORY_LABEL` with a valid integrity SID.
            #[allow(unsafe_code)]
            let rid = unsafe {
                let label = &*buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
                if label.Label.Sid.is_null() {
                    0
                } else {
                    let count_ptr = GetSidSubAuthorityCount(label.Label.Sid);
                    let count = u32::from(*count_ptr);
                    if count == 0 {
                        0
                    } else {
                        *GetSidSubAuthority(label.Label.Sid, count - 1)
                    }
                }
            };
            out.integrity_level_rid = rid;
            out.integrity_label = integrity_label(rid);
        }
    }

    fn populate_token_caps_and_privs(token_raw: *mut c_void, out: &mut ProcessSandboxInspection) {
        if let Ok(buf) = query_token_buf(token_raw, TokenCapabilities) {
            // SAFETY: `buf` holds `TOKEN_GROUPS` header followed by `GroupCount` elements.
            #[allow(unsafe_code)]
            unsafe {
                let groups = &*buf.as_ptr().cast::<TOKEN_GROUPS>();
                let ptr_first = groups.Groups.as_ptr();
                for i in 0..groups.GroupCount as usize {
                    let entry = &*ptr_first.add(i);
                    if !entry.Sid.is_null() {
                        if let Ok(s) = sid_to_string(entry.Sid) {
                            out.capability_sids.push(s);
                        }
                    }
                }
            }
        }
        if let Ok(buf) = query_token_buf(token_raw, TokenGroups) {
            // SAFETY: `buf` holds `TOKEN_GROUPS`.
            #[allow(unsafe_code)]
            let groups = unsafe { &*buf.as_ptr().cast::<TOKEN_GROUPS>() };
            out.group_count = groups.GroupCount as usize;
        }
        if let Ok(buf) = query_token_buf(token_raw, TokenPrivileges) {
            // SAFETY: `buf` holds `TOKEN_PRIVILEGES`.
            #[allow(unsafe_code)]
            unsafe {
                let privs = &*buf.as_ptr().cast::<TOKEN_PRIVILEGES>();
                out.privilege_count = privs.PrivilegeCount as usize;
                let ptr_first = privs.Privileges.as_ptr();
                for i in 0..privs.PrivilegeCount as usize {
                    let entry = &*ptr_first.add(i);
                    if (entry.Attributes & SE_PRIVILEGE_ENABLED) != 0 {
                        out.enabled_privilege_count += 1;
                        let mut name_buf = [0_u16; 128];
                        let mut name_len = 128_u32;
                        let ok = LookupPrivilegeNameW(
                            ptr::null(),
                            &raw const entry.Luid,
                            name_buf.as_mut_ptr(),
                            &raw mut name_len,
                        );
                        if ok != 0 {
                            let s = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                            out.enabled_privilege_names.push(s);
                        }
                    }
                }
            }
        }
    }

    fn inspect_handle(
        proc_handle: *mut c_void,
        pid: u32,
    ) -> Result<ProcessSandboxInspection, AppContainerError> {
        let mut raw_token: *mut c_void = ptr::null_mut();
        // SAFETY: Queries token handle for valid `proc_handle`.
        #[allow(unsafe_code)]
        let opened = unsafe { OpenProcessToken(proc_handle, TOKEN_QUERY, &raw mut raw_token) };
        if opened == 0 {
            return Err(AppContainerError::Win32 {
                op: "OpenProcessToken",
                code: last_error(),
                detail: format!("pid={pid}"),
            });
        }
        let token = OwnedHandle::from_raw(raw_token).ok_or_else(|| AppContainerError::Win32 {
            op: "OpenProcessToken",
            code: 0,
            detail: String::from("returned NULL token handle"),
        })?;

        let mut out = ProcessSandboxInspection {
            pid,
            ..ProcessSandboxInspection::default()
        };

        populate_token_identity(token.as_raw(), &mut out);
        populate_token_caps_and_privs(token.as_raw(), &mut out);

        let mut in_job = 0_i32;
        // SAFETY: Passing NULL job checks whether `proc_handle` is in any Job Object.
        #[allow(unsafe_code)]
        if unsafe { IsProcessInJob(proc_handle, ptr::null_mut(), &raw mut in_job) } != 0 {
            out.in_job_object = in_job != 0;
        }
        let mut strict = PolicyFlags { flags: 0 };
        // SAFETY: `PolicyFlags` matches Win32 `PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY`.
        #[allow(unsafe_code)]
        if unsafe {
            GetProcessMitigationPolicy(
                proc_handle,
                PROCESS_STRICT_HANDLE_CHECK_POLICY,
                (&raw mut strict).cast(),
                std::mem::size_of::<PolicyFlags>(),
            )
        } != 0
        {
            out.strict_handle_check = (strict.flags & 0b1) != 0;
        }
        let mut no_child = PolicyFlags { flags: 0 };
        // SAFETY: `PolicyFlags` matches Win32 `PROCESS_MITIGATION_CHILD_PROCESS_POLICY`.
        #[allow(unsafe_code)]
        if unsafe {
            GetProcessMitigationPolicy(
                proc_handle,
                PROCESS_CHILD_PROCESS_POLICY,
                (&raw mut no_child).cast(),
                std::mem::size_of::<PolicyFlags>(),
            )
        } != 0
        {
            out.no_child_process = (no_child.flags & 0b1) != 0;
        }
        let mut hc = 0_u32;
        // SAFETY: Queries open kernel handle count on valid `proc_handle`.
        #[allow(unsafe_code)]
        if unsafe { GetProcessHandleCount(proc_handle, &raw mut hc) } != 0 {
            out.handle_count = hc;
        }
        Ok(out)
    }

    /// Inspects the live kernel token and sandbox posture of `pid`.
    ///
    /// # Errors
    /// Returns [`AppContainerError`] if `OpenProcess` or token query fails.
    pub fn inspect_process_sandbox(
        pid: u32,
    ) -> Result<ProcessSandboxInspection, AppContainerError> {
        // SAFETY: Requests least-privilege query access on `pid`.
        #[allow(unsafe_code)]
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        let proc_h = OwnedHandle::from_raw(raw).ok_or_else(|| AppContainerError::Win32 {
            op: "OpenProcess",
            code: last_error(),
            detail: format!("pid={pid}"),
        })?;
        inspect_handle(proc_h.as_raw(), pid)
    }

    /// Inspects the live kernel token and sandbox posture of the calling process.
    ///
    /// # Errors
    /// Returns [`AppContainerError`] if token inspection fails.
    pub fn inspect_current_process_sandbox() -> Result<ProcessSandboxInspection, AppContainerError>
    {
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle requiring no close.
        #[allow(unsafe_code)]
        let (handle, pid) = unsafe { (GetCurrentProcess(), GetCurrentProcessId()) };
        inspect_handle(handle, pid)
    }
}

#[cfg(windows)]
pub use win_impl::{inspect_current_process_sandbox, inspect_process_sandbox};

#[cfg(not(windows))]
/// Always returns [`AppContainerError::UnsupportedOs`] on non-Windows targets.
///
/// # Errors
/// Always returns [`AppContainerError::UnsupportedOs`].
pub fn inspect_process_sandbox(_pid: u32) -> Result<ProcessSandboxInspection, AppContainerError> {
    Err(AppContainerError::UnsupportedOs)
}

#[cfg(not(windows))]
/// Always returns [`AppContainerError::UnsupportedOs`] on non-Windows targets.
///
/// # Errors
/// Always returns [`AppContainerError::UnsupportedOs`].
pub fn inspect_current_process_sandbox() -> Result<ProcessSandboxInspection, AppContainerError> {
    Err(AppContainerError::UnsupportedOs)
}
