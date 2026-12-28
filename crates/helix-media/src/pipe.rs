//! Authenticated Windows Named Pipe transport using **dual unidirectional pipes**
//! (`{base}-cmd` client->server, `{base}-evt` server->client) to eliminate Windows
//! synchronous-handle `ReadFile`/`WriteFile` deadlocks completely.
//!
//! Enforces explicit owner-only or exact-SID AppContainer SDDL DACLs and
//! `PIPE_REJECT_REMOTE_CLIENTS`.

use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    LocalFree, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_INBOUND,
    PIPE_ACCESS_OUTBOUND,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_core::PCWSTR;

use crate::error::MediaError;
use crate::protocol::AUTH_TOKEN_LEN;

static PIPE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Generates a unique Windows named pipe base path inside the `LOCAL\` namespace.
pub fn unique_local_pipe_name(prefix: &str) -> String {
    let pid = std::process::id();
    let seq = PIPE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(r"\\.\pipe\LOCAL\helix-{prefix}-{pid}-{seq}-{nanos:x}")
}

/// Generates a unique Browser-owned Windows named pipe base path reachable from an
/// exact-SID Low-IL Windows AppContainer client (matching Phase 13.2 `ipc-channel`).
pub fn unique_appcontainer_bridge_pipe_name(prefix: &str) -> String {
    let pid = std::process::id();
    let seq = PIPE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(r"\\.\pipe\helix-{prefix}-{pid}-{seq}-{nanos:x}")
}

/// Generates a 32-byte cryptographically random session token via `BCryptGenRandom`.
pub fn generate_auth_token() -> Result<[u8; AUTH_TOKEN_LEN], MediaError> {
    let mut token = [0_u8; AUTH_TOKEN_LEN];
    // SAFETY: Standard OS CSPRNG call filling an initialized stack buffer.
    #[allow(unsafe_code)]
    let status = unsafe { BCryptGenRandom(None, &mut token, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.is_err() {
        return Err(MediaError::Process(format!(
            "BCryptGenRandom failed: {status:?}"
        )));
    }
    Ok(token)
}

/// Read-only pipe half (`Read`).
pub struct PipeReader(File);

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

/// Write-only pipe half (`Write`).
pub struct PipeWriter(File);

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Server-side dual unidirectional named pipe pair:
/// - `{base}-cmd`: inbound (`PIPE_ACCESS_INBOUND`, client writes commands, server reads).
/// - `{base}-evt`: outbound (`PIPE_ACCESS_OUTBOUND`, server writes events/frames, client reads).
pub struct DualPipeServer {
    cmd_in: File,
    evt_out: File,
    base_name: String,
}

impl DualPipeServer {
    /// Creates both unidirectional pipes with an identical explicit SDDL DACL.
    ///
    /// If `appcontainer_sid` is `Some(sid)`, grants access strictly to owner, SYSTEM, and that
    /// exact AppContainer SID. Otherwise grants access strictly to owner and SYSTEM.
    pub fn create(base_name: &str, appcontainer_sid: Option<&str>) -> Result<Self, MediaError> {
        let cmd_name = format!("{base_name}-cmd");
        let evt_name = format!("{base_name}-evt");
        let cmd_in = create_one_pipe(
            &cmd_name,
            PIPE_ACCESS_INBOUND,
            64 * 1024,
            1024 * 1024,
            appcontainer_sid,
        )?;
        let evt_out = create_one_pipe(
            &evt_name,
            PIPE_ACCESS_OUTBOUND,
            1024 * 1024,
            64 * 1024,
            appcontainer_sid,
        )?;
        Ok(Self {
            cmd_in,
            evt_out,
            base_name: base_name.to_owned(),
        })
    }

    /// Base pipe path (without `-cmd`/`-evt` suffix).
    pub fn name(&self) -> &str {
        &self.base_name
    }

    /// Accepts the client on `{base}-cmd` then `{base}-evt` and returns separate reader/writer halves.
    ///
    /// Also verifies that when Windows reports client PIDs for both pipe halves, they belong to
    /// the exact same client process (prevents cross-process squatting on the `-evt` half).
    pub fn accept(self) -> Result<(PipeReader, PipeWriter, u32), MediaError> {
        let client_pid = accept_one_pipe(&self.cmd_in)?;
        let evt_client_pid = accept_one_pipe(&self.evt_out)?;
        if client_pid == 0 || evt_client_pid == 0 {
            return Err(MediaError::Unauthorized(format!(
                "pipe client PID unavailable on {}: cmd={client_pid}, evt={evt_client_pid}",
                self.base_name
            )));
        }
        if evt_client_pid != client_pid {
            return Err(MediaError::Unauthorized(format!(
                "pipe client PID mismatch on {}: cmd={client_pid}, evt={evt_client_pid}",
                self.base_name
            )));
        }
        Ok((
            PipeReader(self.cmd_in),
            PipeWriter(self.evt_out),
            client_pid,
        ))
    }
}

/// Kết nối vào [`DualPipeServer`], trả về `(cmd_writer, evt_reader)`.
///
/// Nếu `expected_server_pid` được truyền vào, xác minh `GetNamedPipeServerProcessId` trên **cả 2**
/// pipe khớp đúng PID mong đợi để chống tấn công *pipe squatting*.
pub fn connect_dual_pipe_verified(
    base_name: &str,
    timeout: Duration,
    expected_server_pid: Option<u32>,
) -> Result<(PipeWriter, PipeReader), MediaError> {
    let start = Instant::now();
    let cmd_name = format!("{base_name}-cmd");
    let evt_name = format!("{base_name}-evt");
    let cmd_file = open_one_pipe(&cmd_name, GENERIC_WRITE.0, start, timeout)?;
    let evt_file = open_one_pipe(&evt_name, GENERIC_READ.0, start, timeout)?;
    if let Some(expected) = expected_server_pid {
        verify_server_pid(&cmd_file, expected, &cmd_name)?;
        verify_server_pid(&evt_file, expected, &evt_name)?;
    }
    Ok((PipeWriter(cmd_file), PipeReader(evt_file)))
}

/// Kết nối không ràng buộc PID (chỉ dùng cho test / client tự xác thực bằng AuthHello).
pub fn connect_dual_pipe(
    base_name: &str,
    timeout: Duration,
) -> Result<(PipeWriter, PipeReader), MediaError> {
    connect_dual_pipe_verified(base_name, timeout, None)
}

fn verify_server_pid(file: &File, expected_pid: u32, name: &str) -> Result<(), MediaError> {
    let h = HANDLE(file.as_raw_handle());
    let mut actual_pid: u32 = 0;
    // SAFETY: `file` sở hữu handle pipe hợp lệ suốt lời gọi Win32 đồng bộ; `actual_pid` nằm trên stack.
    #[allow(unsafe_code)]
    unsafe { GetNamedPipeServerProcessId(h, &raw mut actual_pid) }.map_err(|e| {
        MediaError::Unauthorized(format!("GetNamedPipeServerProcessId({name}): {e}"))
    })?;
    if actual_pid != expected_pid {
        return Err(MediaError::Unauthorized(format!(
            "pipe server PID mismatch on {name}: expected {expected_pid}, got {actual_pid}"
        )));
    }
    Ok(())
}

/// Checks that `sid` is a strictly numeric Windows SID string safe to interpolate into SDDL
/// (`S-1-<authority>(<subauthority>)+`).
pub fn is_valid_sddl_sid(sid: &str) -> bool {
    if sid.len() > 184 {
        return false;
    }
    let Some(rest) = sid.strip_prefix("S-1-") else {
        return false;
    };
    let mut parts = rest.split('-');
    let Some(authority) = parts.next() else {
        return false;
    };
    if authority.is_empty() || !authority.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sub_count = 0_usize;
    for sub in parts {
        if sub.is_empty() || !sub.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        sub_count += 1;
    }
    sub_count >= 1
}

fn create_one_pipe(
    name: &str,
    open_mode: windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES,
    out_buf_bytes: u32,
    in_buf_bytes: u32,
    appcontainer_sid: Option<&str>,
) -> Result<File, MediaError> {
    let logon_sid = crate::sandbox::query_current_logon_sid_string()?;
    if !is_valid_sddl_sid(&logon_sid) {
        return Err(MediaError::Ipc(format!(
            "invalid LogonSid string for SDDL: {logon_sid}"
        )));
    }
    let sddl = match appcontainer_sid {
        // LogonSid của phiên hiện tại & SYSTEM: toàn quyền; exact AppContainer SID: đọc+ghi;
        // Low Mandatory Label cho phép tiến trình con Low-IL kết nối nhưng chặn phiên/AppContainer khác.
        Some(sid) => {
            if !is_valid_sddl_sid(sid) {
                return Err(MediaError::Unauthorized(format!(
                    "invalid AppContainer SID for SDDL: {sid}"
                )));
            }
            format!("D:(A;;GA;;;{logon_sid})(A;;GA;;;SY)(A;;GRGW;;;{sid})S:(ML;;NW;;;LW)")
        }
        // Utility pipe thay thế `OW` bằng `LogonSid` cụ thể của phiên đăng nhập.
        None => format!("D:(A;;GA;;;{logon_sid})(A;;GA;;;SY)S:(ML;;NW;;;LW)"),
    };
    let sddl_w = to_wide_nul(&sddl);
    let name_w = to_wide_nul(name);

    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Converting a valid NUL-terminated SDDL string; freed with LocalFree below.
    #[allow(unsafe_code)]
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_w.as_ptr()),
            1, // SDDL_REVISION_1
            &raw mut sd,
            None,
        )
    }
    .map_err(|e| MediaError::Ipc(format!("ConvertSDDL failed: {e}")))?;

    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };

    // SAFETY: Valid NUL-terminated pipe name and SECURITY_ATTRIBUTES; `sd` freed right after.
    #[allow(unsafe_code)]
    let raw = unsafe {
        CreateNamedPipeW(
            PCWSTR(name_w.as_ptr()),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            out_buf_bytes,
            in_buf_bytes,
            5000,
            Some(&raw const sa),
        )
    };
    // SAFETY: Balanced with ConvertStringSecurityDescriptorToSecurityDescriptorW.
    #[allow(unsafe_code)]
    unsafe {
        let _ = LocalFree(Some(HLOCAL(sd.0)));
    }

    if raw == INVALID_HANDLE_VALUE {
        return Err(MediaError::Ipc(format!(
            "CreateNamedPipeW({name}) failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    // SAFETY: `raw` is a newly created, uniquely owned valid Win32 handle.
    #[allow(unsafe_code)]
    let owned = unsafe { OwnedHandle::from_raw_handle(raw.0) };
    Ok(File::from(owned))
}

fn accept_one_pipe(file: &File) -> Result<u32, MediaError> {
    let h = HANDLE(file.as_raw_handle());
    // SAFETY: `h` is owned by `file` and open for the duration of this call.
    #[allow(unsafe_code)]
    let res = unsafe { ConnectNamedPipe(h, None) };
    if let Err(e) = res {
        if e.code() != ERROR_PIPE_CONNECTED.to_hresult() {
            return Err(MediaError::Ipc(format!("ConnectNamedPipe failed: {e}")));
        }
    }
    let mut client_pid: u32 = 0;
    // SAFETY: Valid live named pipe handle and output pointer.
    #[allow(unsafe_code)]
    let _ = unsafe { GetNamedPipeClientProcessId(h, &raw mut client_pid) };
    Ok(client_pid)
}

fn open_one_pipe(
    name: &str,
    desired_access: u32,
    start: Instant,
    timeout: Duration,
) -> Result<File, MediaError> {
    let name_w = to_wide_nul(name);
    loop {
        // SAFETY: Standard Win32 CreateFileW opening an existing named pipe with no inheritance.
        #[allow(unsafe_code)]
        let raw = unsafe {
            CreateFileW(
                PCWSTR(name_w.as_ptr()),
                desired_access,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        };
        if let Ok(h) = raw {
            if h != INVALID_HANDLE_VALUE {
                // SAFETY: `h` is a newly opened uniquely owned valid handle.
                #[allow(unsafe_code)]
                let owned = unsafe { OwnedHandle::from_raw_handle(h.0) };
                return Ok(File::from(owned));
            }
        }
        if start.elapsed() >= timeout {
            return Err(MediaError::Ipc(format!(
                "timed out connecting to pipe {name}: {}",
                std::io::Error::last_os_error()
            )));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
