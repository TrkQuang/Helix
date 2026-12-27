//! Secure Windows `AppContainer` process spawner using `STARTUPINFOEXW`,
//! `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`, explicit handle allowlists,
//! and `CREATE_SUSPENDED` → `AssignProcessToJobObject` → `ResumeThread`.

use std::ffi::OsString;
use std::path::PathBuf;

#[cfg(not(windows))]
use crate::appcontainer::{AppContainerError, AppContainerProfile};
use crate::config::SandboxConfig;
#[cfg(not(windows))]
use crate::config::{ProcessMemorySnapshot, SandboxEnforcementReport};
#[cfg(not(windows))]
use crate::token_inspect::ProcessSandboxInspection;

/// Explicit request for spawning a sandboxed content process.
#[derive(Clone, Debug)]
pub struct ContentProcessSpawnRequest {
    /// Executable image to launch.
    pub executable: PathBuf,
    /// Command-line arguments (excluding `argv[0]`).
    pub args: Vec<OsString>,
    /// Minimal explicit environment block (`KEY`, `VALUE`). Never blind parent inheritance.
    ///
    /// On Windows, `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`
    /// requires `LOCALAPPDATA` to be present (otherwise fails with `ERROR_ENVVAR_NOT_FOUND` 203).
    pub env: Vec<(OsString, OsString)>,
    /// Optional working directory.
    pub working_dir: Option<PathBuf>,
    /// Optional explicit allowlist of inheritable Win32 handles (empty sets `bInheritHandles = FALSE`).
    pub inherited_handles: Vec<usize>,
    /// Job Object resource & UI restrictions applied BEFORE the child executes instruction #0.
    pub sandbox_config: SandboxConfig,
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    use windows_sys::Win32::Foundation::{HANDLE, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::Security::{SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES};
    const SE_GROUP_ENABLED: u32 = 0x0000_0004;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
        InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED,
        CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTUPINFOEXW,
    };

    use super::ContentProcessSpawnRequest;
    use crate::appcontainer::{
        last_error, to_wide_nul, AppContainerError, AppContainerIdentity, AppContainerProfile,
        OwnedCapSid, ProfileLiveGuard,
    };
    use crate::config::{ProcessMemorySnapshot, SandboxEnforcementReport};
    use crate::token_inspect::{inspect_process_sandbox, ProcessSandboxInspection};
    use crate::windows_sandbox::{query_handle_memory, OwnedHandle, WindowsJobObject};

    struct AttrListGuard {
        buf: Vec<u64>,
        initialized: bool,
    }

    impl AttrListGuard {
        fn new(attr_count: u32) -> Result<Self, AppContainerError> {
            let mut size: usize = 0;
            // SAFETY: First call queries required attribute-list byte count.
            #[allow(unsafe_code)]
            let _ = unsafe {
                InitializeProcThreadAttributeList(ptr::null_mut(), attr_count, 0, &raw mut size)
            };
            if size == 0 {
                return Err(AppContainerError::Win32 {
                    op: "InitializeProcThreadAttributeList(size)",
                    code: last_error(),
                    detail: format!("attr_count={attr_count}"),
                });
            }
            let words = size.div_ceil(std::mem::size_of::<u64>());
            let mut buf = vec![0_u64; words];
            // SAFETY: `buf` is 8-byte aligned and has at least `size` bytes.
            #[allow(unsafe_code)]
            let ok = unsafe {
                InitializeProcThreadAttributeList(
                    buf.as_mut_ptr().cast::<c_void>() as LPPROC_THREAD_ATTRIBUTE_LIST,
                    attr_count,
                    0,
                    &raw mut size,
                )
            };
            if ok == 0 {
                return Err(AppContainerError::Win32 {
                    op: "InitializeProcThreadAttributeList",
                    code: last_error(),
                    detail: format!("attr_count={attr_count}"),
                });
            }
            Ok(Self {
                buf,
                initialized: true,
            })
        }

        fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
            self.buf.as_mut_ptr().cast::<c_void>() as LPPROC_THREAD_ATTRIBUTE_LIST
        }
    }

    impl Drop for AttrListGuard {
        fn drop(&mut self) {
            if self.initialized {
                // SAFETY: `buf` was successfully initialized by `InitializeProcThreadAttributeList`.
                #[allow(unsafe_code)]
                unsafe {
                    DeleteProcThreadAttributeList(self.as_ptr());
                }
            }
        }
    }

    /// Owns a live AppContainer-isolated child process bound to a Windows Job Object.
    pub struct SpawnedSandboxedProcess {
        process_handle: OwnedHandle,
        pid: u32,
        job: WindowsJobObject,
        identity: AppContainerIdentity,
        _live_guard: ProfileLiveGuard,
        exited: Option<u32>,
    }

    impl SpawnedSandboxedProcess {
        /// Returns OS process ID.
        pub const fn pid(&self) -> u32 {
            self.pid
        }

        /// Returns the `AppContainer` identity assigned at creation.
        pub const fn identity(&self) -> &AppContainerIdentity {
            &self.identity
        }

        /// Returns the Job Object enforcement report.
        pub const fn job_report(&self) -> &SandboxEnforcementReport {
            &self.job.report
        }

        /// Returns `true` if the child has not exited yet.
        pub fn is_alive(&mut self) -> bool {
            self.try_wait().is_none()
        }

        /// Non-blocking exit check returning `Some(exit_code)` once terminated.
        pub fn try_wait(&mut self) -> Option<u32> {
            if self.exited.is_some() {
                return self.exited;
            }
            // SAFETY: Valid process handle owned by `self`.
            #[allow(unsafe_code)]
            let wait = unsafe { WaitForSingleObject(self.process_handle.as_raw(), 0) };
            if wait == WAIT_OBJECT_0 {
                let mut code = 0_u32;
                // SAFETY: Process has signaled exit; reads exit code.
                #[allow(unsafe_code)]
                if unsafe { GetExitCodeProcess(self.process_handle.as_raw(), &raw mut code) } != 0 {
                    self.exited = Some(code);
                    return Some(code);
                }
                self.exited = Some(1);
                return Some(1);
            }
            let _ = WAIT_TIMEOUT;
            None
        }

        /// Blocks until the child process exits and returns its exit code.
        pub fn wait(&mut self) -> u32 {
            if let Some(code) = self.exited {
                return code;
            }
            // SAFETY: Valid process handle owned by `self`; `INFINITE` waits for process termination.
            #[allow(unsafe_code)]
            unsafe {
                let _ = WaitForSingleObject(
                    self.process_handle.as_raw(),
                    windows_sys::Win32::System::Threading::INFINITE,
                );
            }
            let mut code = 0_u32;
            // SAFETY: Process signaled exit; reads exit code.
            #[allow(unsafe_code)]
            if unsafe { GetExitCodeProcess(self.process_handle.as_raw(), &raw mut code) } != 0
                && code != STILL_ACTIVE as u32
            {
                self.exited = Some(code);
                return code;
            }
            self.exited = Some(1);
            1
        }

        /// Forcefully terminates the child process.
        pub fn terminate(&mut self, exit_code: u32) {
            if self.exited.is_some() {
                return;
            }
            // SAFETY: Valid live process handle owned by `self`.
            #[allow(unsafe_code)]
            unsafe {
                let _ = TerminateProcess(self.process_handle.as_raw(), exit_code);
            }
            let _ = self.wait();
        }

        /// Queries current memory snapshot via Win32 `GetProcessMemoryInfo`.
        pub fn memory_snapshot(&self) -> Option<ProcessMemorySnapshot> {
            query_handle_memory(self.process_handle.as_raw())
        }

        /// Independently inspects the child's kernel token, integrity, capabilities, and Job state.
        ///
        /// # Errors
        /// Returns [`AppContainerError`] if kernel inspection fails.
        pub fn inspect_sandbox(&self) -> Result<ProcessSandboxInspection, AppContainerError> {
            inspect_process_sandbox(self.pid)
        }
    }

    /// Launches Windows child processes atomically inside a managed [`AppContainerProfile`].
    pub struct AppContainerProcessSpawner;

    impl AppContainerProcessSpawner {
        fn build_attr_list(
            profile: &AppContainerProfile,
            sec_caps: &SECURITY_CAPABILITIES,
            handle_list_copy: &mut [HANDLE],
        ) -> Result<AttrListGuard, AppContainerError> {
            let inherit_handles = !handle_list_copy.is_empty();
            let attr_count = if inherit_handles { 2_u32 } else { 1_u32 };
            let mut attr_list = AttrListGuard::new(attr_count)?;

            // SAFETY: Caller keeps `sec_caps` and its referenced SIDs alive until after `CreateProcessW`.
            #[allow(unsafe_code)]
            let ok_cap = unsafe {
                UpdateProcThreadAttribute(
                    attr_list.as_ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
                    ptr::from_ref(sec_caps).cast::<c_void>(),
                    std::mem::size_of::<SECURITY_CAPABILITIES>(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            };
            if ok_cap == 0 {
                return Err(AppContainerError::Win32 {
                    op: "UpdateProcThreadAttribute(SECURITY_CAPABILITIES)",
                    code: last_error(),
                    detail: profile.identity().profile_name.clone(),
                });
            }

            if inherit_handles {
                // SAFETY: `handle_list_copy` outlives `CreateProcessW` and contains allowlisted handles only.
                #[allow(unsafe_code)]
                let ok_hl = unsafe {
                    UpdateProcThreadAttribute(
                        attr_list.as_ptr(),
                        0,
                        PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                        handle_list_copy.as_mut_ptr().cast::<c_void>(),
                        std::mem::size_of_val(handle_list_copy),
                        ptr::null_mut(),
                        ptr::null(),
                    )
                };
                if ok_hl == 0 {
                    return Err(AppContainerError::Win32 {
                        op: "UpdateProcThreadAttribute(HANDLE_LIST)",
                        code: last_error(),
                        detail: format!("count={}", handle_list_copy.len()),
                    });
                }
            }
            Ok(attr_list)
        }

        fn assign_and_resume(
            job: &WindowsJobObject,
            proc_handle: &OwnedHandle,
            thread_handle: OwnedHandle,
            pid: u32,
        ) -> Result<(), AppContainerError> {
            // Fail-closed: bind Job Object BEFORE resuming instruction #0.
            if let Err(err) = job.assign_raw_handle(proc_handle.as_raw()) {
                // SAFETY: Terminates the suspended child immediately so it never runs outside a Job.
                #[allow(unsafe_code)]
                unsafe {
                    let _ = TerminateProcess(proc_handle.as_raw(), 1);
                }
                return Err(AppContainerError::JobAssignment(err));
            }

            // SAFETY: `thread_handle` is the valid suspended primary thread returned by `CreateProcessW`.
            #[allow(unsafe_code)]
            let resume_rc = unsafe { ResumeThread(thread_handle.as_raw()) };
            drop(thread_handle);
            if resume_rc == u32::MAX {
                // SAFETY: Terminate unresumable child to prevent zombie handle/process.
                #[allow(unsafe_code)]
                unsafe {
                    let _ = TerminateProcess(proc_handle.as_raw(), 1);
                }
                return Err(AppContainerError::Win32 {
                    op: "ResumeThread",
                    code: last_error(),
                    detail: format!("pid={pid}"),
                });
            }
            Ok(())
        }

        /// Spawns `req` suspended inside `profile`, assigns its Job Object, then resumes it.
        ///
        /// **Fail-closed:** terminates immediately and returns `Err` if Job assignment or resume fails.
        ///
        /// # Errors
        /// Returns [`AppContainerError`] on any Win32 or Job failure.
        pub fn spawn(
            profile: &AppContainerProfile,
            req: &ContentProcessSpawnRequest,
        ) -> Result<SpawnedSandboxedProcess, AppContainerError> {
            let job = WindowsJobObject::create(&req.sandbox_config)
                .map_err(AppContainerError::JobAssignment)?;

            let cap_sids: Vec<OwnedCapSid> = profile
                .capabilities()
                .iter()
                .copied()
                .map(OwnedCapSid::new)
                .collect::<Result<_, _>>()?;
            let mut cap_attrs: Vec<SID_AND_ATTRIBUTES> = cap_sids
                .iter()
                .map(|c| SID_AND_ATTRIBUTES {
                    Sid: c.as_psid(),
                    Attributes: SE_GROUP_ENABLED,
                })
                .collect();

            let sec_caps = SECURITY_CAPABILITIES {
                AppContainerSid: profile.raw_sid(),
                Capabilities: if cap_attrs.is_empty() {
                    ptr::null_mut()
                } else {
                    cap_attrs.as_mut_ptr()
                },
                CapabilityCount: u32::try_from(cap_attrs.len()).unwrap_or(0),
                Reserved: 0,
            };

            let mut handle_list_copy: Vec<HANDLE> =
                req.inherited_handles.iter().map(|&h| h as HANDLE).collect();
            let inherit_handles = !handle_list_copy.is_empty();
            let mut attr_list = Self::build_attr_list(profile, &sec_caps, &mut handle_list_copy)?;

            // SAFETY: `STARTUPINFOEXW` is a plain C struct where zero is valid before setting `cb`.
            #[allow(unsafe_code)]
            let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
            si.StartupInfo.cb = u32::try_from(std::mem::size_of::<STARTUPINFOEXW>()).unwrap_or(0);
            si.lpAttributeList = attr_list.as_ptr();

            let app_w = to_wide_nul(&req.executable.to_string_lossy());
            let mut cmdline_w = build_command_line(&req.executable, &req.args);
            let env_block = build_environment_block(&req.env);
            let cwd_w = req
                .working_dir
                .as_ref()
                .map(|p| to_wide_nul(&p.to_string_lossy()));

            // SAFETY: `PROCESS_INFORMATION` is a plain C struct initialized by `CreateProcessW`.
            #[allow(unsafe_code)]
            let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
            let flags = EXTENDED_STARTUPINFO_PRESENT
                | CREATE_SUSPENDED
                | CREATE_UNICODE_ENVIRONMENT
                | CREATE_NO_WINDOW;

            // SAFETY: All pointers (`app_w`, `cmdline_w`, `env_block`, `cwd_w`, `si`, `attr_list`,
            // `sec_caps`, `handle_list_copy`) live until after `CreateProcessW` returns.
            #[allow(unsafe_code)]
            let created = unsafe {
                CreateProcessW(
                    app_w.as_ptr(),
                    cmdline_w.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    i32::from(inherit_handles),
                    flags,
                    env_block.as_ptr().cast::<c_void>(),
                    cwd_w.as_ref().map_or(ptr::null(), Vec::as_ptr),
                    (&raw const si).cast(),
                    &raw mut pi,
                )
            };
            if created == 0 {
                return Err(AppContainerError::Win32 {
                    op: "CreateProcessW(AppContainer)",
                    code: last_error(),
                    detail: req.executable.display().to_string(),
                });
            }

            let proc_handle =
                OwnedHandle::from_raw(pi.hProcess).ok_or_else(|| AppContainerError::Win32 {
                    op: "CreateProcessW",
                    code: 0,
                    detail: String::from("NULL hProcess"),
                })?;
            let thread_handle =
                OwnedHandle::from_raw(pi.hThread).ok_or_else(|| AppContainerError::Win32 {
                    op: "CreateProcessW",
                    code: 0,
                    detail: String::from("NULL hThread"),
                })?;

            Self::assign_and_resume(&job, &proc_handle, thread_handle, pi.dwProcessId)?;

            Ok(SpawnedSandboxedProcess {
                process_handle: proc_handle,
                pid: pi.dwProcessId,
                job,
                identity: profile.identity().clone(),
                _live_guard: profile.acquire_live_guard(),
                exited: None,
            })
        }
    }

    fn push_quoted_arg(out: &mut Vec<u16>, arg: &OsStr) {
        let s = arg.to_string_lossy();
        let needs_quotes = s.is_empty() || s.contains([' ', '\t', '"']);
        if !needs_quotes {
            out.extend(s.encode_utf16());
            return;
        }
        out.push(u16::from(b'"'));
        let mut backslashes = 0_usize;
        for ch in s.chars() {
            if ch == '\\' {
                backslashes += 1;
            } else if ch == '"' {
                for _ in 0..=(backslashes * 2) {
                    out.push(u16::from(b'\\'));
                }
                backslashes = 0;
                out.push(u16::from(b'"'));
            } else {
                for _ in 0..backslashes {
                    out.push(u16::from(b'\\'));
                }
                backslashes = 0;
                let mut tmp = [0_u16; 2];
                out.extend_from_slice(ch.encode_utf16(&mut tmp));
            }
        }
        for _ in 0..(backslashes * 2) {
            out.push(u16::from(b'\\'));
        }
        out.push(u16::from(b'"'));
    }

    fn build_command_line(exe: &std::path::Path, args: &[std::ffi::OsString]) -> Vec<u16> {
        let mut out = Vec::new();
        push_quoted_arg(&mut out, exe.as_os_str());
        for arg in args {
            out.push(u16::from(b' '));
            push_quoted_arg(&mut out, arg.as_os_str());
        }
        out.push(0);
        out
    }

    fn build_environment_block(env: &[(std::ffi::OsString, std::ffi::OsString)]) -> Vec<u16> {
        let mut sorted: Vec<(&std::ffi::OsStr, &std::ffi::OsStr)> = env
            .iter()
            .map(|(k, v)| (k.as_os_str(), v.as_os_str()))
            .collect();
        sorted.sort_by(|a, b| {
            a.0.to_string_lossy()
                .to_ascii_uppercase()
                .cmp(&b.0.to_string_lossy().to_ascii_uppercase())
        });
        let mut out = Vec::new();
        for (k, v) in sorted {
            out.extend(k.encode_wide());
            out.push(u16::from(b'='));
            out.extend(v.encode_wide());
            out.push(0);
        }
        if out.is_empty() {
            out.push(0);
        }
        out.push(0);
        out
    }
}

#[cfg(windows)]
pub use win_impl::{AppContainerProcessSpawner, SpawnedSandboxedProcess};

#[cfg(not(windows))]
/// Non-Windows placeholder for [`SpawnedSandboxedProcess`].
pub struct SpawnedSandboxedProcess;

#[cfg(not(windows))]
/// Non-Windows placeholder for [`AppContainerProcessSpawner`].
pub struct AppContainerProcessSpawner;

#[cfg(not(windows))]
impl AppContainerProcessSpawner {
    /// Always returns [`AppContainerError::UnsupportedOs`] on non-Windows targets.
    ///
    /// # Errors
    /// Always returns [`AppContainerError::UnsupportedOs`].
    pub fn spawn(
        _profile: &AppContainerProfile,
        _req: &ContentProcessSpawnRequest,
    ) -> Result<SpawnedSandboxedProcess, AppContainerError> {
        Err(AppContainerError::UnsupportedOs)
    }
}
