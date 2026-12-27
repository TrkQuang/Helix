//! Real Windows OS-level sandboxing backed by `windows-sys 0.61.2`.
//!
//! All `unsafe` Win32 FFI calls are isolated exclusively in this module with explicit
//! `// SAFETY:` comments and RAII handle ownership (ADR-0040).

#![cfg(windows)]

use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::{CreateRestrictedToken, DISABLE_MAX_PRIVILEGE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
    JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
    JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
};
use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessHandleCount, GetProcessTimes, OpenProcess,
    OpenProcessToken, SetProcessMitigationPolicy, PROCESS_MITIGATION_POLICY,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::config::{
    DetailedProcessMemory, ProcessMemorySnapshot, ProcessMitigationReport, SandboxConfig,
    SandboxEnforcementReport,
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

/// Win32 `PROCESS_MEMORY_COUNTERS_EX2` layout (Windows 10 20H1+ / Windows 11).
#[repr(C)]
struct ProcessMemoryCountersEx2 {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
    private_working_set_size: usize,
    shared_commit_usage: u64,
}

fn filetime_to_ms(ft: FILETIME) -> u64 {
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    ticks / 10_000
}

/// Enumerates direct child PIDs and thread counts via `CreateToolhelp32Snapshot`.
pub fn enumerate_child_pids(parent_pid: u32) -> Vec<u32> {
    let mut out = Vec::new();
    // SAFETY: Snapshot handle validated against `INVALID_HANDLE_VALUE` and wrapped in `OwnedHandle`.
    #[allow(unsafe_code)]
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return out;
    }
    let Some(snap) = OwnedHandle::from_raw(raw) else {
        return out;
    };
    // SAFETY: POD Win32 struct with `dwSize` initialized before calling `Process32FirstW`.
    #[allow(unsafe_code)]
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0);
    // SAFETY: `snap` is a valid ToolHelp process snapshot; `entry` is correctly sized.
    #[allow(unsafe_code)]
    let mut ok = unsafe { Process32FirstW(snap.as_raw(), &raw mut entry) };
    while ok != 0 {
        if entry.th32ParentProcessID == parent_pid && entry.th32ProcessID != parent_pid {
            out.push(entry.th32ProcessID);
        }
        // SAFETY: Advances iterator on valid snapshot handle.
        #[allow(unsafe_code)]
        {
            ok = unsafe { Process32NextW(snap.as_raw(), &raw mut entry) };
        }
    }
    out
}

fn query_thread_count(target_pid: u32) -> u32 {
    // SAFETY: Snapshot handle validated and closed via `OwnedHandle`.
    #[allow(unsafe_code)]
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return 0;
    }
    let Some(snap) = OwnedHandle::from_raw(raw) else {
        return 0;
    };
    // SAFETY: POD Win32 struct with `dwSize` initialized below.
    #[allow(unsafe_code)]
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0);
    // SAFETY: Valid ToolHelp snapshot and correctly sized entry struct.
    #[allow(unsafe_code)]
    let mut ok = unsafe { Process32FirstW(snap.as_raw(), &raw mut entry) };
    while ok != 0 {
        if entry.th32ProcessID == target_pid {
            return entry.cntThreads;
        }
        // SAFETY: Advances iterator on valid snapshot handle.
        #[allow(unsafe_code)]
        {
            ok = unsafe { Process32NextW(snap.as_raw(), &raw mut entry) };
        }
    }
    0
}

/// Queries the Windows `SPI_GETWHEELSCROLLLINES` user setting (defaults to `3` on failure).
///
/// May return `u32::MAX` (`WHEEL_PAGESCROLL`) when the user configured page-at-a-time scrolling.
pub fn query_wheel_scroll_lines() -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETWHEELSCROLLLINES,
    };
    let mut lines: u32 = 3;
    // SAFETY: `lines` is a valid aligned `u32` output buffer for `SPI_GETWHEELSCROLLLINES`.
    #[allow(unsafe_code)]
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            (&raw mut lines).cast::<std::ffi::c_void>(),
            0,
        )
    };
    if ok != 0 {
        lines
    } else {
        3
    }
}

/// Queries detailed Windows memory, handle, thread, and CPU metrics for `pid`.
///
/// Prefers `PROCESS_MEMORY_COUNTERS_EX2` for kernel-exact `PrivateWorkingSetSize` and
/// falls back to `PROCESS_MEMORY_COUNTERS_EX` on older Windows builds.
pub fn query_process_memory_detailed(pid: u32) -> Option<DetailedProcessMemory> {
    // SAFETY: Least-privilege handle query wrapped in `OwnedHandle`.
    #[allow(unsafe_code)]
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let proc_handle = OwnedHandle::from_raw(raw)?;
    let mut out = DetailedProcessMemory {
        pid,
        thread_count: query_thread_count(pid),
        ..DetailedProcessMemory::default()
    };

    // SAFETY: `ProcessMemoryCountersEx2` matches Win32 `PROCESS_MEMORY_COUNTERS_EX2` ABI.
    #[allow(unsafe_code)]
    let mut ex2: ProcessMemoryCountersEx2 = unsafe { std::mem::zeroed() };
    ex2.cb = u32::try_from(std::mem::size_of::<ProcessMemoryCountersEx2>()).ok()?;
    // SAFETY: `proc_handle` is valid and `ex2` is sized accurately; kernel checks `cb`.
    #[allow(unsafe_code)]
    let ok_ex2 = unsafe {
        GetProcessMemoryInfo(
            proc_handle.as_raw(),
            (&raw mut ex2).cast::<PROCESS_MEMORY_COUNTERS>(),
            ex2.cb,
        )
    };
    if ok_ex2 != 0 {
        let ws = ex2.working_set_size as u64;
        let pws = ex2.private_working_set_size as u64;
        out.working_set_bytes = ws;
        out.working_set_private_bytes = pws;
        out.working_set_shared_bytes = ws.saturating_sub(pws);
        out.peak_working_set_bytes = ex2.peak_working_set_size as u64;
        out.private_bytes = ex2.private_usage as u64;
        out.commit_size_bytes = ex2.pagefile_usage as u64;
        out.shared_commit_bytes = ex2.shared_commit_usage;
        out.exact_private_ws = true;
    } else {
        // SAFETY: Fallback to `PROCESS_MEMORY_COUNTERS_EX` on older OS versions.
        #[allow(unsafe_code)]
        let mut ex: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
        ex.cb = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>()).ok()?;
        // SAFETY: `proc_handle` is valid and `ex` is correctly sized.
        #[allow(unsafe_code)]
        let ok_ex = unsafe {
            GetProcessMemoryInfo(
                proc_handle.as_raw(),
                (&raw mut ex).cast::<PROCESS_MEMORY_COUNTERS>(),
                ex.cb,
            )
        };
        if ok_ex == 0 {
            return None;
        }
        out.working_set_bytes = ex.WorkingSetSize as u64;
        out.peak_working_set_bytes = ex.PeakWorkingSetSize as u64;
        out.private_bytes = ex.PrivateUsage as u64;
        out.commit_size_bytes = ex.PagefileUsage as u64;
    }

    let mut handles = 0_u32;
    // SAFETY: Queries open handle count for valid `proc_handle`.
    #[allow(unsafe_code)]
    if unsafe { GetProcessHandleCount(proc_handle.as_raw(), &raw mut handles) } != 0 {
        out.handle_count = handles;
    }

    // SAFETY: Plain Win32 FILETIME structs filled by `GetProcessTimes`.
    #[allow(unsafe_code)]
    let (mut creation, mut exit, mut kernel, mut user): (
        FILETIME,
        FILETIME,
        FILETIME,
        FILETIME,
    ) = unsafe { std::mem::zeroed() };
    // SAFETY: Queries cumulative CPU times for valid `proc_handle`.
    #[allow(unsafe_code)]
    if unsafe {
        GetProcessTimes(
            proc_handle.as_raw(),
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    } != 0
    {
        out.cpu_kernel_ms = filetime_to_ms(kernel);
        out.cpu_user_ms = filetime_to_ms(user);
    }

    Some(out)
}

/// Terminates a tracked child process if it is still running (used as a bounded shutdown backstop).
///
/// Refuses to terminate PID `0` or the current process. Returns `true` if `TerminateProcess` succeeded.
pub fn terminate_process_if_alive(pid: u32, exit_code: u32) -> bool {
    if pid == 0 || pid == current_pid() {
        return false;
    }
    // SAFETY: Opens the target PID solely with `PROCESS_TERMINATE` and closes the handle before returning.
    #[allow(unsafe_code)]
    let raw = unsafe {
        OpenProcess(
            windows_sys::Win32::System::Threading::PROCESS_TERMINATE,
            0,
            pid,
        )
    };
    let Some(handle) = OwnedHandle::from_raw(raw) else {
        return false;
    };
    // SAFETY: `handle` is a valid process handle owned exclusively by this scope.
    #[allow(unsafe_code)]
    let ok = unsafe {
        windows_sys::Win32::System::Threading::TerminateProcess(handle.as_raw(), exit_code)
    };
    ok != 0
}

/// Attaches to the parent console ONLY when neither `stdout` nor `stderr` is already redirected
/// to a pipe or disk file (preserving `Command::output()` / PowerShell capture cleanly).
///
/// Intended for `windows_subsystem = "windows"` CLI/diagnostic invocations (`--help`, `--version`,
/// `--headless`, `--probe-media`, `--verbose`, etc.).
pub fn attach_parent_console_if_needed() -> bool {
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK, FILE_TYPE_PIPE};
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };

    for std_id in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: `GetStdHandle` returns a non-owning standard handle or NULL/INVALID_HANDLE_VALUE.
        #[allow(unsafe_code)]
        let h = unsafe { GetStdHandle(std_id) };
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            // SAFETY: Valid non-null handle returned by `GetStdHandle`.
            #[allow(unsafe_code)]
            let ft = unsafe { GetFileType(h) };
            if ft == FILE_TYPE_PIPE || ft == FILE_TYPE_DISK {
                return true;
            }
        }
    }
    // SAFETY: Attaches to parent process console when running under GUI subsystem without pipes.
    #[allow(unsafe_code)]
    let ok = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    ok != 0
}

fn to_wide_nul_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn build_filter_wide(filters: &[(String, String)]) -> Vec<u16> {
    let mut wide = Vec::new();
    for (label, pattern) in filters {
        if label.is_empty() || pattern.is_empty() {
            continue;
        }
        wide.extend(label.encode_utf16());
        wide.push(0);
        wide.extend(pattern.encode_utf16());
        wide.push(0);
    }
    if wide.is_empty() {
        wide.extend("All Files (*.*)".encode_utf16());
        wide.push(0);
        wide.extend("*.*".encode_utf16());
        wide.push(0);
    }
    wide.push(0);
    wide
}

/// Opens a native Windows file-open dialog (`GetOpenFileNameW`).
///
/// Only grants paths explicitly selected by the user; never accesses arbitrary filesystem locations.
pub fn open_file_picker_dialog(
    title: &str,
    filters: &[(String, String)],
    multiple: bool,
) -> Option<Vec<std::path::PathBuf>> {
    use std::path::PathBuf;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    const BUF_CHARS: usize = 32_768;
    let mut file_buf = vec![0_u16; BUF_CHARS];
    let title_w = to_wide_nul_str(title);
    let filter_w = build_filter_wide(filters);
    let mut flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if multiple {
        flags |= OFN_ALLOWMULTISELECT;
    }

    // SAFETY: `OPENFILENAMEW` is a plain C struct initialized with valid pointers that outlive the call.
    #[allow(unsafe_code)]
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = u32::try_from(std::mem::size_of::<OPENFILENAMEW>()).unwrap_or(0);
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = u32::try_from(file_buf.len()).unwrap_or(0);
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.Flags = flags;

    // SAFETY: All buffers pointed to by `ofn` are valid, writable/readable, and live for the entire call.
    #[allow(unsafe_code)]
    let ok = unsafe { GetOpenFileNameW(&raw mut ofn) };
    if ok == 0 {
        return None;
    }

    // Split multi-NUL UTF-16 output: single file => `[full_path]`; multi => `[dir, name1, name2, ...]`.
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0_usize;
    while start < file_buf.len() {
        let Some(rel_end) = file_buf[start..].iter().position(|&c| c == 0) else {
            break;
        };
        if rel_end == 0 {
            break;
        }
        parts.push(String::from_utf16_lossy(&file_buf[start..start + rel_end]));
        start += rel_end + 1;
    }
    match parts.len() {
        0 => None,
        1 => Some(vec![PathBuf::from(&parts[0])]),
        _ => {
            let dir = PathBuf::from(&parts[0]);
            Some(parts[1..].iter().map(|name| dir.join(name)).collect())
        }
    }
}

/// Opens a native Windows Save-As dialog (`GetSaveFileNameW`).
pub fn save_file_dialog(
    title: &str,
    suggested_name: &str,
    default_ext: Option<&str>,
    filters: &[(String, String)],
) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OPENFILENAMEW,
    };

    const BUF_CHARS: usize = 4_096;
    let mut file_buf = vec![0_u16; BUF_CHARS];
    for (dst, src) in file_buf
        .iter_mut()
        .zip(suggested_name.encode_utf16().take(BUF_CHARS - 1))
    {
        *dst = src;
    }
    let title_w = to_wide_nul_str(title);
    let filter_w = build_filter_wide(filters);
    let ext_w = default_ext.map(to_wide_nul_str);

    // SAFETY: `OPENFILENAMEW` is a plain C struct initialized with valid pointers that outlive the call.
    #[allow(unsafe_code)]
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = u32::try_from(std::mem::size_of::<OPENFILENAMEW>()).unwrap_or(0);
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = u32::try_from(file_buf.len()).unwrap_or(0);
    ofn.lpstrTitle = title_w.as_ptr();
    if let Some(ref ext) = ext_w {
        ofn.lpstrDefExt = ext.as_ptr();
    }
    ofn.Flags = OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR;

    // SAFETY: All buffers pointed to by `ofn` are valid and live for the entire call.
    #[allow(unsafe_code)]
    let ok = unsafe { GetSaveFileNameW(&raw mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    if end == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..end])))
}
