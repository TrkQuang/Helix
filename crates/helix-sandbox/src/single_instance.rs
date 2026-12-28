//! Hardened Single-Instance IPC over a per-profile, exact-user-SID Windows Named Pipe.
//!
//! Security model:
//! - Named pipe path: `\\.\pipe\LOCAL\helix-single-instance-<hash16>`.
//! - Kernel security descriptor: `D:P(A;;GA;;;<USER_SID>)` — protected DACL granting access
//!   exclusively to the current user's exact SID (rejecting other users, `Everyone`, `Users`,
//!   and zero-capability Low-IL `AppContainer` renderers).
//! - Created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, `nMaxInstances = 1`, and
//!   `PIPE_REJECT_REMOTE_CLIENTS`.
//! - Bounded UTF-8 newline-delimited protocol (`MAX_IPC_PAYLOAD_BYTES = 16 KiB`) supporting only
//!   `ACTIVATE` and `OPEN_URL <url>`.
//! - Every external target is validated both on the client and independently on the server via
//!   [`validate_external_open_target`].
//! - All `unsafe` Win32 FFI is isolated inside `mod win_impl` with explicit `// SAFETY:` comments
//!   (`unsafe_code = "deny"`).

use std::path::{Path, PathBuf};

/// Maximum IPC message payload accepted by the single-instance pipe server (16 KiB).
pub const MAX_IPC_PAYLOAD_BYTES: usize = 16 * 1024;

/// Maximum number of URLs accepted in a single IPC request.
pub const MAX_URLS_PER_REQUEST: usize = 64;

/// Maximum byte length of a single external URL or file path target.
const MAX_TARGET_BYTES: usize = 4096;

/// Canonical Windows named-pipe prefix scoped to the current logon session (`LOCAL`).
const PIPE_PREFIX: &str = r"\\.\pipe\LOCAL\helix-single-instance-";

/// Parsed external activation request delivered from a secondary Helix invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalOpenRequest {
    /// Validated target URLs (`http://`, `https://`, `helix://`, or local `file:///...`).
    pub urls: Vec<String>,
    /// Whether the existing browser window should be raised/activated.
    pub activate: bool,
}

/// Computes a deterministic 16-hex-character instance key from a normalized profile directory path.
///
/// Uses 64-bit FNV-1a over the lowercased, slash-normalized path with trailing separators
/// trimmed so equivalent Windows spellings resolve to the same single-instance pipe.
pub fn profile_instance_key(profile_dir: &Path) -> String {
    let raw = profile_dir.to_string_lossy();
    let mut normalized = raw.replace('/', "\\");
    while normalized.len() > 1 && normalized.ends_with('\\') {
        // Keep drive root separator like `C:\` intact.
        if normalized.len() == 3 && normalized.as_bytes()[1] == b':' {
            break;
        }
        normalized.pop();
    }
    normalized.make_ascii_lowercase();
    format!("{:016x}", fnv1a_64(normalized.as_bytes()))
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn sanitize_profile_key(profile_key: &str) -> String {
    let trimmed = profile_key.trim();
    if trimmed.len() == 16 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        trimmed.to_ascii_lowercase()
    } else {
        format!("{:016x}", fnv1a_64(trimmed.as_bytes()))
    }
}

fn build_pipe_name(profile_key: &str) -> String {
    format!("{PIPE_PREFIX}{}", sanitize_profile_key(profile_key))
}

fn has_forbidden_control_or_bidi(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\u{061C}'
                    | '\u{200E}'
                    | '\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
            )
    })
}

fn has_ntfs_ads_colon(path_str: &str) -> bool {
    let bytes = path_str.as_bytes();
    let start = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        2
    } else {
        0
    };
    path_str[start..].contains(':')
}

fn is_allowed_local_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("html")
                || ext.eq_ignore_ascii_case("htm")
                || ext.eq_ignore_ascii_case("svg")
        })
}

fn percent_decode_utf8(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(String::from("truncated percent-encoding in file URI"));
            }
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            let val = (hi << 4) | lo;
            if val == 0 {
                return Err(String::from("NUL byte in percent-encoded file URI"));
            }
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| String::from("invalid UTF-8 in percent-encoded file URI"))
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(10 + (b - b'a')),
        b'A'..=b'F' => Ok(10 + (b - b'A')),
        _ => Err(String::from("invalid hex digit in percent-encoded URI")),
    }
}

fn path_to_file_url(path: &Path) -> Result<String, String> {
    let canonical = std::fs::canonicalize(path)
        .map_err(|e| format!("failed to canonicalize local file '{}': {e}", path.display()))?;
    let mut s = canonical.to_string_lossy().into_owned();
    if s.starts_with(r"\\?\UNC\") {
        return Err(String::from("UNC network paths are rejected"));
    }
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_owned();
    }
    if s.starts_with(r"\\") {
        return Err(String::from("UNC network paths are rejected"));
    }
    if has_ntfs_ads_colon(&s) {
        return Err(String::from("NTFS alternate data stream path rejected"));
    }
    let normalized = s.replace('\\', "/");
    let mut out = String::from("file://");
    if !normalized.starts_with('/') {
        out.push('/');
    }
    for (idx, b) in normalized.bytes().enumerate() {
        let is_drive_colon = idx == 1 && b == b':' && normalized.as_bytes()[0].is_ascii_alphabetic();
        if b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/')
            || is_drive_colon
        {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(upper_hex_char(b >> 4));
            out.push(upper_hex_char(b & 0x0F));
        }
    }
    Ok(out)
}

const fn upper_hex_char(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

fn validate_local_file_path(raw_path: &str) -> Result<String, String> {
    if raw_path.starts_with(r"\\") || raw_path.starts_with("//") {
        return Err(String::from("UNC network paths are rejected"));
    }
    if has_ntfs_ads_colon(raw_path) {
        return Err(String::from("NTFS alternate data stream path rejected"));
    }
    let candidate = PathBuf::from(raw_path);
    if !is_allowed_local_extension(&candidate) {
        return Err(String::from(
            "only existing .html, .htm, or .svg local files are allowed",
        ));
    }
    let meta = std::fs::metadata(&candidate)
        .map_err(|_| String::from("local file target does not exist or is unreadable"))?;
    if !meta.is_file() {
        return Err(String::from("local target is not a regular file"));
    }
    path_to_file_url(&candidate)
}

/// Validates an external URL or local document path received from CLI arguments or IPC.
///
/// Allowed targets:
/// - `http://<host>...`
/// - `https://<host>...`
/// - `helix://<route>...`
/// - Existing local `.html`, `.htm`, or `.svg` file paths (or `file:///...` referencing one),
///   returned as a canonical percent-encoded `file:///...` URI.
///
/// Strictly rejects `javascript:`, `vbscript:`, `ms-msdt:`, `data:`, unknown schemes,
/// UNC paths, NTFS alternate data streams, ASCII control characters, and Unicode bidi controls.
///
/// # Errors
/// Returns an error string describing why the target was rejected.
pub fn validate_external_open_target(raw: &str) -> Result<String, String> {
    if raw.len() > MAX_TARGET_BYTES {
        return Err(format!(
            "external open target exceeds maximum length of {MAX_TARGET_BYTES} bytes"
        ));
    }
    if has_forbidden_control_or_bidi(raw) {
        return Err(String::from(
            "external open target contains forbidden control or bidi characters",
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(String::from("external open target is empty"));
    }

    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
    {
        if rest.is_empty()
            || rest.starts_with('/')
            || rest.starts_with('\\')
            || rest.starts_with('?')
            || rest.starts_with('#')
            || rest.starts_with(':')
        {
            return Err(String::from("HTTP(S) URL is missing a valid host"));
        }
        return Ok(trimmed.to_owned());
    }
    if let Some(rest) = lower.strip_prefix("helix://") {
        if rest.is_empty() || rest.starts_with('/') {
            return Err(String::from("helix:// URL is missing a route"));
        }
        return Ok(trimmed.to_owned());
    }
    if lower.starts_with("file://") {
        let Some(rest) = trimmed
            .get(7..)
            .filter(|s| s.starts_with('/'))
        else {
            return Err(String::from("file:// URL with remote host is rejected"));
        };
        let path_part = rest.split(['?', '#']).next().unwrap_or("");
        let decoded = percent_decode_utf8(path_part)?;
        if has_forbidden_control_or_bidi(&decoded) {
            return Err(String::from(
                "decoded file:// path contains forbidden control or bidi characters",
            ));
        }
        let local = if decoded.len() >= 3
            && decoded.as_bytes()[0] == b'/'
            && decoded.as_bytes()[1].is_ascii_alphabetic()
            && decoded.as_bytes()[2] == b':'
        {
            decoded[1..].replace('/', "\\")
        } else {
            decoded
        };
        return validate_local_file_path(&local);
    }

    // Reject any URI scheme before the first path separator (except a Windows drive letter `C:`).
    let is_windows_drive = trimmed.len() >= 3
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
        && matches!(trimmed.as_bytes()[2], b'\\' | b'/');
    if !is_windows_drive {
        if let Some(colon_idx) = trimmed.find(':') {
            let sep_idx = trimmed.find(['/', '\\']).unwrap_or(usize::MAX);
            if colon_idx < sep_idx {
                let scheme = &lower[..colon_idx];
                return Err(format!("disallowed external URL scheme '{scheme}:'"));
            }
        }
    }

    validate_local_file_path(trimmed)
}

#[cfg(any(windows, test))]
fn build_exact_sid_sddl(user_sid: &str) -> Result<String, String> {
    let Some(rest) = user_sid.strip_prefix("S-1-") else {
        return Err(format!("invalid Windows user SID format: '{user_sid}'"));
    };
    if rest.len() < 2
        || rest.starts_with('-')
        || rest.ends_with('-')
        || !rest.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    {
        return Err(format!("invalid Windows user SID format: '{user_sid}'"));
    }
    Ok(format!("D:P(A;;GA;;;{user_sid})"))
}

#[cfg(any(windows, test))]
fn parse_ipc_payload(payload: &str) -> ExternalOpenRequest {
    let mut urls = Vec::new();
    let mut activate = false;
    for raw_line in payload.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line == "ACTIVATE" {
            activate = true;
        } else if let Some(raw_url) = line.strip_prefix("OPEN_URL ") {
            if urls.len() < MAX_URLS_PER_REQUEST {
                if let Ok(valid) = validate_external_open_target(raw_url) {
                    urls.push(valid);
                    activate = true;
                }
            }
        }
    }
    ExternalOpenRequest { urls, activate }
}

#[cfg(windows)]
mod win_impl {
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};

    use windows_sys::Win32::Foundation::{
        GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_BROKEN_PIPE,
        ERROR_FILE_NOT_FOUND, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
        ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, HLOCAL, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL,
        FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
        WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    use super::{
        build_exact_sid_sddl, build_pipe_name, parse_ipc_payload, validate_external_open_target,
        ExternalOpenRequest, MAX_IPC_PAYLOAD_BYTES,
    };
    use crate::appcontainer::to_wide_nul;
    use crate::token_inspect::inspect_current_process_sandbox;
    use crate::windows_sandbox::OwnedHandle;

    struct OwnedSecurityDescriptor {
        ptr: PSECURITY_DESCRIPTOR,
    }

    impl OwnedSecurityDescriptor {
        fn from_exact_current_user() -> Result<Self, String> {
            let info = inspect_current_process_sandbox()
                .map_err(|e| format!("failed to inspect current process user SID: {e}"))?;
            let sid = info
                .user_sid
                .as_deref()
                .ok_or_else(|| String::from("current process token did not expose a user SID"))?;
            let sddl = build_exact_sid_sddl(sid)?;
            let sddl_w = to_wide_nul(&sddl);
            let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
            // SAFETY: `sddl_w` is NUL-terminated UTF-16; `sd` receives a LocalAlloc descriptor
            // released via `LocalFree` in `Drop`.
            #[allow(unsafe_code)]
            let ok = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    sddl_w.as_ptr(),
                    SDDL_REVISION_1,
                    &raw mut sd,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || sd.is_null() {
                return Err(format!(
                    "ConvertStringSecurityDescriptorToSecurityDescriptorW failed (Win32 error {})",
                    last_error()
                ));
            }
            Ok(Self { ptr: sd })
        }
    }

    impl Drop for OwnedSecurityDescriptor {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                // SAFETY: `self.ptr` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
                #[allow(unsafe_code)]
                unsafe {
                    let _ = LocalFree(self.ptr as HLOCAL);
                }
            }
        }
    }

    fn last_error() -> u32 {
        // SAFETY: Thread-local Win32 error getter takes no pointers.
        #[allow(unsafe_code)]
        unsafe {
            GetLastError()
        }
    }

    /// Server end of the per-profile Helix single-instance Windows Named Pipe.
    pub struct SingleInstanceServer {
        pipe_name: String,
        stop: Arc<AtomicBool>,
        queue: Arc<Mutex<Vec<ExternalOpenRequest>>>,
        thread: Option<JoinHandle<()>>,
    }

    impl SingleInstanceServer {
        /// Attempts to become the sole single-instance owner for `profile_key`.
        ///
        /// Returns `Ok(Some(server))` when bound successfully, `Ok(None)` when another instance
        /// already owns the pipe, or `Err(...)` on unexpected Win32/security failures.
        ///
        /// # Errors
        /// Returns an error if the exact-SID security descriptor cannot be built, the listener
        /// thread cannot spawn, or `CreateNamedPipeW` fails unexpectedly.
        pub fn try_bind(profile_key: &str) -> Result<Option<Self>, String> {
            let pipe_name = build_pipe_name(profile_key);
            let pipe_w = to_wide_nul(&pipe_name);
            let sd = OwnedSecurityDescriptor::from_exact_current_user()?;
            let mut sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.ptr,
                bInheritHandle: 0,
            };

            let open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE;
            let pipe_mode =
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
            let buf_size = MAX_IPC_PAYLOAD_BYTES as u32;

            // SAFETY: `pipe_w` is NUL-terminated UTF-16 and `sa` points to a valid security
            // descriptor for the duration of this synchronous syscall.
            #[allow(unsafe_code)]
            let raw = unsafe {
                CreateNamedPipeW(
                    pipe_w.as_ptr(),
                    open_mode,
                    pipe_mode,
                    1,
                    buf_size,
                    buf_size,
                    0,
                    &raw mut sa,
                )
            };
            drop(sd);

            if raw == INVALID_HANDLE_VALUE || raw.is_null() {
                let err = last_error();
                if matches!(
                    err,
                    ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY | ERROR_ALREADY_EXISTS
                ) {
                    return Ok(None);
                }
                return Err(format!("CreateNamedPipeW failed (Win32 error {err})"));
            }

            let pipe = OwnedHandle::from_raw(raw)
                .ok_or_else(|| String::from("CreateNamedPipeW returned NULL handle"))?;
            let stop = Arc::new(AtomicBool::new(false));
            let queue = Arc::new(Mutex::new(Vec::new()));
            let stop_bg = Arc::clone(&stop);
            let queue_bg = Arc::clone(&queue);
            let thread = thread::Builder::new()
                .name(String::from("helix-single-instance"))
                .spawn(move || listen_loop(&pipe, &stop_bg, &queue_bg))
                .map_err(|e| format!("failed to spawn single-instance IPC thread: {e}"))?;

            Ok(Some(Self {
                pipe_name,
                stop,
                queue,
                thread: Some(thread),
            }))
        }

        /// Drains all validated external activation requests received since the previous poll.
        pub fn poll_requests(&self) -> Vec<ExternalOpenRequest> {
            match self.queue.lock() {
                Ok(mut guard) => std::mem::take(&mut *guard),
                Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
            }
        }

        /// Returns the full Windows named-pipe path owned by this server.
        pub fn pipe_name(&self) -> &str {
            &self.pipe_name
        }
    }

    impl Drop for SingleInstanceServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // Wake blocking `ConnectNamedPipe` cleanly with a zero-byte loopback connect.
            let pipe_w = to_wide_nul(&self.pipe_name);
            for _ in 0..3 {
                // SAFETY: `pipe_w` is NUL-terminated UTF-16. Handle is closed immediately via OwnedHandle.
                #[allow(unsafe_code)]
                let wake = unsafe {
                    CreateFileW(
                        pipe_w.as_ptr(),
                        GENERIC_WRITE,
                        0,
                        ptr::null(),
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL,
                        ptr::null_mut(),
                    )
                };
                if wake != INVALID_HANDLE_VALUE && !wake.is_null() {
                    let _guard = OwnedHandle::from_raw(wake);
                    break;
                }
                let err = last_error();
                if err == ERROR_PIPE_BUSY {
                    // SAFETY: `pipe_w` is valid NUL-terminated UTF-16.
                    #[allow(unsafe_code)]
                    unsafe {
                        let _ = WaitNamedPipeW(pipe_w.as_ptr(), 150);
                    }
                    continue;
                }
                break;
            }
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }

    fn listen_loop(
        pipe: &OwnedHandle,
        stop: &AtomicBool,
        queue: &Mutex<Vec<ExternalOpenRequest>>,
    ) {
        let mut buf = vec![0_u8; MAX_IPC_PAYLOAD_BYTES + 1];
        while !stop.load(Ordering::SeqCst) {
            // SAFETY: `pipe` is exclusively owned by this thread and remains valid throughout.
            #[allow(unsafe_code)]
            let connected = unsafe { ConnectNamedPipe(pipe.as_raw(), ptr::null_mut()) };
            if connected == 0 && last_error() != ERROR_PIPE_CONNECTED {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                thread::yield_now();
                continue;
            }

            if !stop.load(Ordering::SeqCst) {
                if let Some(req) = read_bounded_request(pipe, &mut buf) {
                    if let Ok(mut guard) = queue.lock() {
                        guard.push(req);
                    }
                }
            }

            // SAFETY: Disconnects the current client session before accepting the next one.
            #[allow(unsafe_code)]
            unsafe {
                let _ = DisconnectNamedPipe(pipe.as_raw());
            }
        }
    }

    fn read_bounded_request(pipe: &OwnedHandle, buf: &mut [u8]) -> Option<ExternalOpenRequest> {
        let mut total = 0_usize;
        loop {
            if total >= buf.len() {
                // Payload exceeded MAX_IPC_PAYLOAD_BYTES; drop defensively.
                return None;
            }
            let remaining = &mut buf[total..];
            let chunk_len = remaining.len().min(u32::MAX as usize) as u32;
            let mut bytes_read = 0_u32;
            // SAFETY: `remaining` is a valid mutable slice of `chunk_len` bytes.
            #[allow(unsafe_code)]
            let ok = unsafe {
                ReadFile(
                    pipe.as_raw(),
                    remaining.as_mut_ptr(),
                    chunk_len,
                    &raw mut bytes_read,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                let err = last_error();
                if matches!(
                    err,
                    ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED
                ) {
                    break;
                }
                return None;
            }
            if bytes_read == 0 {
                break;
            }
            total += bytes_read as usize;
        }
        if total == 0 || total > MAX_IPC_PAYLOAD_BYTES {
            return None;
        }
        let text = std::str::from_utf8(&buf[..total]).ok()?;
        let req = parse_ipc_payload(text);
        if req.activate || !req.urls.is_empty() {
            Some(req)
        } else {
            None
        }
    }

    /// Forwards `urls` (or an `ACTIVATE` command if empty) to an already-running Helix instance
    /// owning `profile_key`, calling `AllowSetForegroundWindow(server_pid)` on success.
    ///
    /// Returns `Ok(true)` if forwarded, `Ok(false)` if no existing instance owns the pipe, or
    /// `Err(...)` if a URL is rejected, payload exceeds [`MAX_IPC_PAYLOAD_BYTES`], or access is
    /// denied by the pipe's exact-SID ACL.
    ///
    /// # Errors
    /// Returns an error string on invalid target URLs, oversized payloads, or unexpected Win32 errors.
    pub fn forward_to_existing_instance(
        profile_key: &str,
        urls: &[String],
    ) -> Result<bool, String> {
        let mut payload = String::new();
        if urls.is_empty() {
            payload.push_str("ACTIVATE\n");
        } else {
            payload.push_str("ACTIVATE\n");
            for raw in urls {
                let validated = validate_external_open_target(raw)?;
                payload.push_str("OPEN_URL ");
                payload.push_str(&validated);
                payload.push('\n');
            }
        }
        if payload.len() > MAX_IPC_PAYLOAD_BYTES {
            return Err(format!(
                "single-instance IPC payload exceeds {MAX_IPC_PAYLOAD_BYTES} bytes"
            ));
        }

        let pipe_name = build_pipe_name(profile_key);
        let pipe_w = to_wide_nul(&pipe_name);

        let mut handle: Option<OwnedHandle> = None;
        for _ in 0..3 {
            // SAFETY: `pipe_w` is NUL-terminated UTF-16.
            #[allow(unsafe_code)]
            let raw = unsafe {
                CreateFileW(
                    pipe_w.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    ptr::null_mut(),
                )
            };
            if raw != INVALID_HANDLE_VALUE && !raw.is_null() {
                handle = OwnedHandle::from_raw(raw);
                break;
            }
            let err = last_error();
            if err == ERROR_FILE_NOT_FOUND {
                return Ok(false);
            }
            if err == ERROR_PIPE_BUSY {
                // SAFETY: `pipe_w` is valid NUL-terminated UTF-16.
                #[allow(unsafe_code)]
                unsafe {
                    let _ = WaitNamedPipeW(pipe_w.as_ptr(), 1500);
                }
                continue;
            }
            if err == ERROR_ACCESS_DENIED {
                return Err(String::from(
                    "access denied opening single-instance pipe (SID mismatch)",
                ));
            }
            return Err(format!(
                "CreateFileW failed opening single-instance pipe (Win32 error {err})"
            ));
        }

        let Some(client) = handle else {
            return Ok(false);
        };

        let mut server_pid = 0_u32;
        // SAFETY: `client` is a valid connected named-pipe handle.
        #[allow(unsafe_code)]
        if unsafe { GetNamedPipeServerProcessId(client.as_raw(), &raw mut server_pid) } != 0
            && server_pid != 0
        {
            // SAFETY: Grants foreground activation permission only to the verified pipe server PID.
            #[allow(unsafe_code)]
            unsafe {
                let _ = AllowSetForegroundWindow(server_pid);
            }
        }

        let bytes = payload.as_bytes();
        let mut written_total = 0_usize;
        while written_total < bytes.len() {
            let slice = &bytes[written_total..];
            let chunk_len = slice.len().min(u32::MAX as usize) as u32;
            let mut written = 0_u32;
            // SAFETY: `slice` is valid for `chunk_len` bytes; `client` is a valid write handle.
            #[allow(unsafe_code)]
            let ok = unsafe {
                WriteFile(
                    client.as_raw(),
                    slice.as_ptr(),
                    chunk_len,
                    &raw mut written,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                return Err(format!(
                    "WriteFile failed forwarding to single-instance pipe (Win32 error {})",
                    last_error()
                ));
            }
            written_total += written as usize;
        }

        // SAFETY: Ensures all bytes are delivered to the server before closing handle.
        #[allow(unsafe_code)]
        unsafe {
            let _ = FlushFileBuffers(client.as_raw());
        }
        Ok(true)
    }

    #[cfg(test)]
    pub(super) fn query_pipe_dacl_sddl(pipe_name: &str) -> Result<String, String> {
        use std::ffi::c_void;
        use windows_sys::Win32::Security::Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo,
            SE_KERNEL_OBJECT,
        };
        use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

        // Win32 READ_CONTROL access right (0x0002_0000).
        const READ_CONTROL: u32 = 0x0002_0000;
        let pipe_w = to_wide_nul(pipe_name);
        // SAFETY: Opens existing pipe handle only for reading its kernel security descriptor.
        #[allow(unsafe_code)]
        let raw = unsafe {
            CreateFileW(
                pipe_w.as_ptr(),
                READ_CONTROL,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            return Err(format!(
                "CreateFileW(READ_CONTROL) failed (Win32 error {})",
                last_error()
            ));
        }
        let handle = OwnedHandle::from_raw(raw)
            .ok_or_else(|| String::from("NULL handle from CreateFileW(READ_CONTROL)"))?;
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `handle` is valid; `sd` receives a LocalAlloc descriptor freed below.
        #[allow(unsafe_code)]
        let status = unsafe {
            GetSecurityInfo(
                handle.as_raw(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &raw mut sd,
            )
        };
        if status != 0 || sd.is_null() {
            return Err(format!("GetSecurityInfo failed (Win32 error {status})"));
        }
        let _sd_guard = OwnedSecurityDescriptor { ptr: sd };
        let mut sddl_ptr: *mut u16 = ptr::null_mut();
        // SAFETY: `sd` is valid; `sddl_ptr` receives a LocalAlloc UTF-16 string freed below.
        #[allow(unsafe_code)]
        let ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &raw mut sddl_ptr,
                ptr::null_mut(),
            )
        };
        if ok == 0 || sddl_ptr.is_null() {
            return Err(format!(
                "ConvertSecurityDescriptorToStringSecurityDescriptorW failed (Win32 error {})",
                last_error()
            ));
        }
        let mut len = 0_usize;
        // SAFETY: `sddl_ptr` is NUL-terminated UTF-16 allocated by `LocalAlloc`.
        #[allow(unsafe_code)]
        let out = unsafe {
            while *sddl_ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(sddl_ptr, len));
            let _ = LocalFree(sddl_ptr.cast::<c_void>() as HLOCAL);
            text
        };
        Ok(out)
    }
}

#[cfg(not(windows))]
mod stub_impl {
    use super::ExternalOpenRequest;

    /// Non-Windows stub for [`SingleInstanceServer`].
    pub struct SingleInstanceServer {
        pipe_name: String,
    }

    impl SingleInstanceServer {
        /// Always returns `Ok(None)` on non-Windows targets.
        ///
        /// # Errors
        /// Never returns an error on non-Windows targets.
        pub fn try_bind(_profile_key: &str) -> Result<Option<Self>, String> {
            Ok(None)
        }

        /// Always returns an empty list on non-Windows targets.
        pub fn poll_requests(&self) -> Vec<ExternalOpenRequest> {
            Vec::new()
        }

        /// Returns the placeholder pipe name on non-Windows targets.
        pub fn pipe_name(&self) -> &str {
            &self.pipe_name
        }
    }

    /// Always returns `Ok(false)` on non-Windows targets.
    ///
    /// # Errors
    /// Never returns an error on non-Windows targets.
    pub fn forward_to_existing_instance(
        _profile_key: &str,
        _urls: &[String],
    ) -> Result<bool, String> {
        Ok(false)
    }
}

#[cfg(windows)]
pub use win_impl::{forward_to_existing_instance, SingleInstanceServer};

#[cfg(not(windows))]
pub use stub_impl::{forward_to_existing_instance, SingleInstanceServer};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_sid_sddl_is_protected_and_single_user() {
        let sddl = build_exact_sid_sddl("S-1-5-21-1000-2000-3000-1001").unwrap();
        assert_eq!(sddl, "D:P(A;;GA;;;S-1-5-21-1000-2000-3000-1001)");
        assert!(build_exact_sid_sddl("S-1-5-21-1000;WD").is_err());
        assert!(build_exact_sid_sddl("WD").is_err());
    }

    #[test]
    fn profile_key_is_deterministic_and_case_insensitive() {
        let a = profile_instance_key(Path::new(r"C:\Users\Alice\Helix\Default\"));
        let b = profile_instance_key(Path::new("c:/users/alice/helix/default"));
        assert_eq!(a, b);
        assert_eq!(a.len(), 16);
        assert!(a.bytes().all(|ch| ch.is_ascii_hexdigit()));
    }

    #[test]
    fn ipc_parser_drops_malicious_urls() {
        let payload = concat!(
            "ACTIVATE\n",
            "OPEN_URL https://example.com/a\n",
            "OPEN_URL javascript:alert(1)\n",
            "OPEN_URL helix://about\n",
            "EVIL_CMD foo\n",
        );
        let req = parse_ipc_payload(payload);
        assert!(req.activate);
        assert_eq!(
            req.urls,
            vec!["https://example.com/a", "helix://about"]
        );
    }

    #[cfg(windows)]
    #[test]
    fn live_pipe_has_exact_current_user_sid_dacl() {
        let key = format!("{:016x}", fnv1a_64(b"helix-unit-test-pipe-acl"));
        let server = SingleInstanceServer::try_bind(&key)
            .expect("try_bind failed")
            .expect("expected first bind to succeed");
        let sddl = win_impl::query_pipe_dacl_sddl(server.pipe_name()).expect("query ACL failed");
        let user_sid = crate::token_inspect::inspect_current_process_sandbox()
            .expect("inspect failed")
            .user_sid
            .expect("missing user SID");
        assert!(sddl.starts_with("D:P"), "expected protected DACL, got {sddl}");
        assert!(
            sddl.contains(&user_sid),
            "expected current user SID {user_sid} in {sddl}"
        );
        assert!(!sddl.contains(";;;WD)"), "Everyone must not appear in {sddl}");
        assert!(!sddl.contains(";;;BU)"), "Users must not appear in {sddl}");
        assert!(!sddl.contains(";;;AC)"), "AppContainer must not appear in {sddl}");
    }
}
