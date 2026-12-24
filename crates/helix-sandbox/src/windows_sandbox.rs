//! Real Windows OS-level sandboxing backed by `windows-sys 0.61.2`.
//!
//! All `unsafe` Win32 FFI calls are isolated exclusively in this module with explicit
//! `// SAFETY:` comments and RAII handle ownership (ADR-0040).

#![cfg(windows)]

use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{CreateRestrictedToken, DISABLE_MAX_PRIVILEGE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
    JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
    JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcessToken, SetProcessMitigationPolicy,
    PROCESS_MITIGATION_POLICY,
};

use crate::config::{
    ProcessMemorySnapshot, ProcessMitigationReport, SandboxConfig, SandboxEnforcementReport,
};

// Win32 mitigation policy structs matching Microsoft SDK (`processthreadsapi.h` / `winnt.h`).
const PROCESS_STRICT_HANDLE_CHECK_POLICY: PROCESS_MITIGATION_POLICY = 3;
const PROCESS_CHILD_PROCESS_POLICY: PROCESS_MITIGATION_POLICY = 13;

#[repr(C)]
struct StrictHandleCheckPolicy {
    flags: u32,
}

#[repr(C)]
struct ChildProcessPolicy {
    flags: u32,
}

/// RAII wrapper ensuring Win32 `HANDLE` values are always closed exactly once.
pub struct OwnedHandle(HANDLE);

// SAFETY: Win32 kernel handles (`HANDLE`) are opaque process-wide descriptors safe to send across threads.
#[allow(unsafe_code)]
unsafe impl Send for OwnedHandle {}
// SAFETY: Shared references only expose immutable handle value for read/query syscalls.
#[allow(unsafe_code)]
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// Wraps a non-null, non-invalid Win32 handle.
    pub(crate) fn from_raw(h: HANDLE) -> Option<Self> {
        if h.is_null() {
            None
        } else {
            Some(Self(h))
        }
    }

    /// Returns the underlying raw handle without transferring ownership.
    pub const fn as_raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is exclusively owned by `OwnedHandle` and valid until Drop.
            #[allow(unsafe_code)]
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Active Windows Job Object enforcing process containment, memory caps, and UI isolation.
pub struct WindowsJobObject {
    handle: OwnedHandle,
    /// Truthful enforcement report reflecting the exact Win32 calls that succeeded.
    pub report: SandboxEnforcementReport,
}

impl WindowsJobObject {
    /// Creates and configures a Windows Job Object according to `cfg`.
    ///
    /// # Errors
    /// Returns an OS error message if `CreateJobObjectW` or `SetInformationJobObject` fails.
    pub fn create(cfg: &SandboxConfig) -> Result<Self, String> {
        // SAFETY: Passing null security attributes and null name creates an anonymous Job Object.
        #[allow(unsafe_code)]
        let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        let handle = OwnedHandle::from_raw(raw)
            .ok_or_else(|| String::from("CreateJobObjectW returned NULL"))?;

        let mut report = SandboxEnforcementReport {
            job_object_active: true,
            appcontainer_active: false,
            ..SandboxEnforcementReport::default()
        };

        // SAFETY: JOBOBJECT_EXTENDED_LIMIT_INFORMATION is a plain C struct where zero is valid.
        #[allow(unsafe_code)]
        let mut ext: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        let mut flags = 0_u32;
        if cfg.kill_on_job_close {
            flags |= JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        if cfg.deny_child_processes {
            flags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            ext.BasicLimitInformation.ActiveProcessLimit = 1;
        }
        if cfg.max_memory_bytes > 0 {
            flags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            ext.ProcessMemoryLimit = cfg.max_memory_bytes;
        }
        ext.BasicLimitInformation.LimitFlags = flags;

        let ext_size =
            u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(0);
        // SAFETY: `handle` is valid and `ext` lives for the duration of the call with exact byte size.
        #[allow(unsafe_code)]
        let ok_ext = unsafe {
            SetInformationJobObject(
                handle.as_raw(),
                JobObjectExtendedLimitInformation,
                (&raw const ext).cast::<c_void>(),
                ext_size,
            )
        };
        if ok_ext == 0 {
            return Err(String::from(
                "SetInformationJobObject(ExtendedLimitInformation) failed",
            ));
        }
        report.child_process_blocked = cfg.deny_child_processes;
        report.memory_limit_enforced = cfg.max_memory_bytes > 0;

        if cfg.apply_ui_restrictions {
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
            let ui_size =
                u32::try_from(std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>()).unwrap_or(0);
            // SAFETY: `handle` is valid and `ui` is initialized with exact size.
            #[allow(unsafe_code)]
            let ok_ui = unsafe {
                SetInformationJobObject(
                    handle.as_raw(),
                    JobObjectBasicUIRestrictions,
                    (&raw const ui).cast::<c_void>(),
                    ui_size,
                )
            };
            report.ui_restrictions_enforced = ok_ui != 0;
        }

        report.restricted_token_probed = probe_restricted_token();
        report.summary = format!(
            "job=true mem_cap={} no_child={} ui_restrict={} restricted_token_probe={} appcontainer=false(deferred)",
            report.memory_limit_enforced,
            report.child_process_blocked,
            report.ui_restrictions_enforced,
            report.restricted_token_probed
        );

        Ok(Self { handle, report })
    }

    /// Assigns a spawned `std::process::Child` into this Job Object.
    ///
    /// # Errors
    /// Returns an error if `AssignProcessToJobObject` fails (e.g., incompatible parent job).
    pub fn assign_child(&self, child: &std::process::Child) -> Result<(), String> {
        self.assign_raw_handle(child.as_raw_handle())
    }

    /// Assigns a raw Win32 process handle into this Job Object.
    ///
    /// # Errors
    /// Returns an error if `AssignProcessToJobObject` fails.
    pub(crate) fn assign_raw_handle(&self, proc_handle: HANDLE) -> Result<(), String> {
        // SAFETY: `self.handle` is a valid Job handle and `proc_handle` belongs to a live process.
        #[allow(unsafe_code)]
        let ok = unsafe { AssignProcessToJobObject(self.handle.as_raw(), proc_handle) };
        if ok == 0 {
            Err(String::from("AssignProcessToJobObject failed"))
        } else {
            Ok(())
        }
    }
}

/// Verifies whether the OS allows minting a `DISABLE_MAX_PRIVILEGE` restricted token.
pub fn probe_restricted_token() -> bool {
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_DUPLICATE: u32 = 0x0002;
    const TOKEN_ASSIGN_PRIMARY: u32 = 0x0001;
    let mut cur_token: HANDLE = ptr::null_mut();
    // SAFETY: Queries the current process token into an initialized local handle slot.
    #[allow(unsafe_code)]
    let opened = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY,
            &raw mut cur_token,
        )
    };
    if opened == 0 {
        return false;
    }
    let Some(owned_cur) = OwnedHandle::from_raw(cur_token) else {
        return false;
    };
    let mut restricted: HANDLE = ptr::null_mut();
    // SAFETY: Derives a restricted token from valid `owned_cur` and drops both via RAII.
    #[allow(unsafe_code)]
    let ok = unsafe {
        CreateRestrictedToken(
            owned_cur.as_raw(),
            DISABLE_MAX_PRIVILEGE,
            0,
            ptr::null(),
            0,
            ptr::null(),
            0,
            ptr::null(),
            &raw mut restricted,
        )
    };
    let _owned_restricted = OwnedHandle::from_raw(restricted);
    ok != 0
}

/// Applies irreversible OS self-hardening mitigations inside `helix renderer-worker`.
pub fn apply_renderer_self_hardening() -> ProcessMitigationReport {
    let mut report = ProcessMitigationReport::default();

    // RaiseExceptionOnInvalidHandleReference (bit 0) | HandleExceptionPermanentlyEnabled (bit 1)
    let strict = StrictHandleCheckPolicy { flags: 0b11 };
    // SAFETY: `strict` matches Win32 PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY layout.
    #[allow(unsafe_code)]
    let ok_strict = unsafe {
        SetProcessMitigationPolicy(
            PROCESS_STRICT_HANDLE_CHECK_POLICY,
            (&raw const strict).cast::<c_void>(),
            std::mem::size_of::<StrictHandleCheckPolicy>(),
        )
    };
    report.strict_handle_check = ok_strict != 0;

    // NoChildProcessCreation (bit 0)
    let no_child = ChildProcessPolicy { flags: 0b1 };
    // SAFETY: `no_child` matches Win32 PROCESS_MITIGATION_CHILD_PROCESS_POLICY layout.
    #[allow(unsafe_code)]
    let ok_child = unsafe {
        SetProcessMitigationPolicy(
            PROCESS_CHILD_PROCESS_POLICY,
            (&raw const no_child).cast::<c_void>(),
            std::mem::size_of::<ChildProcessPolicy>(),
        )
    };
    report.no_child_process = ok_child != 0;
    report
}

/// Queries live OS memory usage for the current process via `GetProcessMemoryInfo`.
pub fn query_current_process_memory() -> Option<ProcessMemorySnapshot> {
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle requiring no close.
    #[allow(unsafe_code)]
    let proc_handle = unsafe { GetCurrentProcess() };
    query_handle_memory(proc_handle)
}

/// Queries live OS memory usage for a child process via `GetProcessMemoryInfo`.
pub fn query_child_process_memory(child: &std::process::Child) -> Option<ProcessMemorySnapshot> {
    query_handle_memory(child.as_raw_handle())
}

pub(crate) fn query_handle_memory(handle: HANDLE) -> Option<ProcessMemorySnapshot> {
    // SAFETY: Plain Win32 POD struct; `cb` initialized immediately below.
    #[allow(unsafe_code)]
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    counters.cb = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
    // SAFETY: `handle` is valid and `counters` is correctly sized.
    #[allow(unsafe_code)]
    let ok = unsafe { GetProcessMemoryInfo(handle, &raw mut counters, counters.cb) };
    if ok == 0 {
        None
    } else {
        Some(ProcessMemorySnapshot {
            working_set_bytes: counters.WorkingSetSize,
            peak_working_set_bytes: counters.PeakWorkingSetSize,
            pagefile_usage_bytes: counters.PagefileUsage,
        })
    }
}

/// Returns the current OS process ID.
pub fn current_pid() -> u32 {
    // SAFETY: Lock-free Win32 query returning current process ID.
    #[allow(unsafe_code)]
    unsafe {
        GetCurrentProcessId()
    }
}
