//! Windows `AppContainer` profile lifecycle, SID validation, and minimal ACL scoping.
//!
//! All Win32 `AppContainer` FFI is strictly isolated here with RAII wrappers and
//! explicit `// SAFETY:` invariants (ADR-0043).

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Default stable `AppContainer` profile identity for Helix web-content renderers.
pub const DEFAULT_RENDERER_PROFILE_NAME: &str = "Helix.WebContent.Renderer.v1";

/// Minimum explicit Windows `AppContainer` capability enum.
///
/// Helix Servo content processes default to **zero** capabilities (`CapabilityCount = 0`)
/// because Servo's `net` subsystem executes inside the Browser process.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AppContainerCapability {
    /// Outbound TCP/UDP internet access (`internetClient`).
    InternetClient,
    /// Inbound + outbound internet access (`internetClientServer`).
    InternetClientServer,
    /// Private LAN / home-network access (`privateNetworkClientServer`).
    PrivateNetworkClientServer,
}

impl AppContainerCapability {
    /// Human-readable capability name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::InternetClient => "internetClient",
            Self::InternetClientServer => "internetClientServer",
            Self::PrivateNetworkClientServer => "privateNetworkClientServer",
        }
    }
}

/// Configuration for creating or reusing a Helix `AppContainer` profile.
#[derive(Clone, Debug)]
pub struct AppContainerProfileConfig {
    /// Stable `AppContainer` profile name (e.g., `Helix.WebContent.Renderer.v1`).
    pub profile_name: String,
    /// Display name recorded in Windows `AppContainer` registry.
    pub display_name: String,
    /// Human-readable profile description.
    pub description: String,
    /// Explicit minimum capabilities (empty for zero-network renderers).
    pub capabilities: Vec<AppContainerCapability>,
    /// Dedicated writable temporary directory scoped exclusively to this SID.
    pub scoped_temp_dir: Option<PathBuf>,
    /// Dedicated writable cache directory scoped exclusively to this SID.
    pub scoped_cache_dir: Option<PathBuf>,
}

impl AppContainerProfileConfig {
    /// Default hardened configuration for Helix Servo content processes (`0` capabilities).
    pub fn helix_renderer() -> Self {
        let base = std::env::var_os("LOCALAPPDATA")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join("Helix")
            .join("Sandbox");
        Self {
            profile_name: String::from(DEFAULT_RENDERER_PROFILE_NAME),
            display_name: String::from("Helix Browser Web Content Renderer"),
            description: String::from(
                "Isolated zero-capability Windows AppContainer for untrusted web content",
            ),
            capabilities: Vec::new(),
            scoped_temp_dir: Some(base.join("temp")),
            scoped_cache_dir: Some(base.join("cache")),
        }
    }
}

/// Immutable `AppContainer` identity metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppContainerIdentity {
    /// `AppContainer` profile name.
    pub profile_name: String,
    /// String form of the validated SID (`S-1-15-2-...`).
    pub sid_string: String,
}

/// Errors produced by `AppContainer` profile management, ACL scoping, spawning, or inspection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppContainerError {
    /// Host OS does not support Windows `AppContainer`.
    UnsupportedOs,
    /// Profile name is empty or contains invalid characters.
    InvalidProfileName(String),
    /// Refused to delete profile while sandboxed children are still active.
    ProfileInUse {
        /// Profile name.
        name: String,
        /// Number of live child processes referencing this profile.
        live_children: usize,
    },
    /// Win32 API failure with descriptive context and raw error/HRESULT code.
    Win32 {
        /// Failing Win32 API operation.
        op: &'static str,
        /// Raw Win32 error or HRESULT code.
        code: u32,
        /// Additional detail.
        detail: String,
    },
    /// Filesystem I/O failure preparing scoped directories.
    Io(String),
    /// Job Object assignment failed (fail-closed).
    JobAssignment(String),
}

impl fmt::Display for AppContainerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedOs => write!(f, "Windows AppContainer is unsupported on this OS"),
            Self::InvalidProfileName(m) => write!(f, "invalid AppContainer profile name: {m}"),
            Self::ProfileInUse {
                name,
                live_children,
            } => write!(
                f,
                "AppContainer profile '{name}' is still in use by {live_children} live child process(es)"
            ),
            Self::Win32 { op, code, detail } => {
                write!(f, "Win32 {op} failed (0x{code:08x}): {detail}")
            }
            Self::Io(m) => write!(f, "AppContainer I/O error: {m}"),
            Self::JobAssignment(m) => write!(f, "Job Object assignment failed: {m}"),
        }
    }
}

impl std::error::Error for AppContainerError {}

/// RAII counter guard decrementing live child count when a spawned process drops.
#[derive(Clone, Debug)]
pub(crate) struct ProfileLiveGuard(Arc<AtomicUsize>);

impl Drop for ProfileLiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use std::ptr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HLOCAL};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW,
        EXPLICIT_ACCESS_W, GRANT_ACCESS, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SE_FILE_OBJECT,
        TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::Isolation::{
        CreateAppContainerProfile, DeleteAppContainerProfile,
        DeriveAppContainerSidFromAppContainerName,
    };
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, FreeSid, IsValidSid, WinCapabilityInternetClientServerSid,
        WinCapabilityInternetClientSid, WinCapabilityPrivateNetworkClientServerSid, ACL,
        DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    };

    use super::{
        AppContainerCapability, AppContainerError, AppContainerIdentity, AppContainerProfileConfig,
        ProfileLiveGuard,
    };

    const HRESULT_ERROR_ALREADY_EXISTS: i32 = -2_147_024_713; // 0x8007_00B7

    /// Encodes a Rust `&str` as a NUL-terminated UTF-16 buffer for Win32 `*W` APIs.
    pub(crate) fn to_wide_nul(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    /// Converts a valid Win32 `PSID` to its canonical string (`S-1-...`).
    pub(crate) fn sid_to_string(sid: PSID) -> Result<String, AppContainerError> {
        if sid.is_null() {
            return Err(AppContainerError::Win32 {
                op: "IsValidSid",
                code: 0,
                detail: String::from("SID pointer was NULL"),
            });
        }
        // SAFETY: `sid` checked non-null; `IsValidSid` validates header/sub-authority bounds.
        #[allow(unsafe_code)]
        let valid = unsafe { IsValidSid(sid) } != 0;
        if !valid {
            return Err(AppContainerError::Win32 {
                op: "IsValidSid",
                code: 0,
                detail: String::from("SID failed kernel validation"),
            });
        }
        let mut raw_str: *mut u16 = ptr::null_mut();
        // SAFETY: `sid` is valid; `raw_str` receives a LocalAlloc string freed below.
        #[allow(unsafe_code)]
        let ok = unsafe { ConvertSidToStringSidW(sid, &raw mut raw_str) };
        if ok == 0 || raw_str.is_null() {
            return Err(AppContainerError::Win32 {
                op: "ConvertSidToStringSidW",
                code: last_error(),
                detail: String::from("failed to format SID"),
            });
        }
        let mut len = 0_usize;
        // SAFETY: `ConvertSidToStringSidW` guarantees a NUL-terminated UTF-16 string.
        #[allow(unsafe_code)]
        let text = unsafe {
            while *raw_str.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(raw_str, len);
            let out = String::from_utf16_lossy(slice);
            let _ = LocalFree(raw_str.cast::<c_void>() as HLOCAL);
            out
        };
        Ok(text)
    }

    pub(crate) fn last_error() -> u32 {
        // SAFETY: Lock-free Win32 TLS error getter.
        #[allow(unsafe_code)]
        unsafe {
            windows_sys::Win32::Foundation::GetLastError()
        }
    }

    /// Owns a SID allocated by `userenv.dll` and frees it via `FreeSid` on `Drop`.
    struct OwnedSid {
        ptr: PSID,
    }

    // SAFETY: Windows SIDs are immutable byte buffers safe to share across threads.
    #[allow(unsafe_code)]
    unsafe impl Send for OwnedSid {}
    // SAFETY: Shared references only read the immutable SID memory.
    #[allow(unsafe_code)]
    unsafe impl Sync for OwnedSid {}

    impl Drop for OwnedSid {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                // SAFETY: `self.ptr` was allocated by `CreateAppContainerProfile`/`DeriveAppContainerSidFromAppContainerName`.
                #[allow(unsafe_code)]
                unsafe {
                    let _ = FreeSid(self.ptr);
                }
            }
        }
    }

    /// Owns a well-known capability SID backed by an aligned byte vector.
    pub(crate) struct OwnedCapSid {
        buf: Vec<u64>,
    }

    impl OwnedCapSid {
        pub(crate) fn new(cap: AppContainerCapability) -> Result<Self, AppContainerError> {
            let sid_type = match cap {
                AppContainerCapability::InternetClient => WinCapabilityInternetClientSid,
                AppContainerCapability::InternetClientServer => {
                    WinCapabilityInternetClientServerSid
                }
                AppContainerCapability::PrivateNetworkClientServer => {
                    WinCapabilityPrivateNetworkClientServerSid
                }
            };
            // SECURITY_MAX_SID_SIZE = 68 bytes -> 10 u64s (80 bytes, 8-byte aligned).
            let mut buf = vec![0_u64; 10];
            let mut size = (buf.len() * std::mem::size_of::<u64>()) as u32;
            // SAFETY: `buf` is 8-byte aligned and sized >= SECURITY_MAX_SID_SIZE.
            #[allow(unsafe_code)]
            let ok = unsafe {
                CreateWellKnownSid(
                    sid_type,
                    ptr::null_mut(),
                    buf.as_mut_ptr().cast(),
                    &raw mut size,
                )
            };
            if ok == 0 {
                return Err(AppContainerError::Win32 {
                    op: "CreateWellKnownSid",
                    code: last_error(),
                    detail: format!("capability {}", cap.name()),
                });
            }
            Ok(Self { buf })
        }

        pub(crate) fn as_psid(&self) -> PSID {
            self.buf.as_ptr().cast_mut().cast()
        }
    }

    /// Managed Windows `AppContainer` profile with active-child tracking and ACL helpers.
    pub struct AppContainerProfile {
        config: AppContainerProfileConfig,
        identity: AppContainerIdentity,
        sid: Arc<OwnedSid>,
        live_children: Arc<AtomicUsize>,
    }

    impl AppContainerProfile {
        /// Creates or reuses the configured Windows `AppContainer` profile and validates its SID.
        ///
        /// # Errors
        /// Returns [`AppContainerError`] on invalid name or Win32 failure.
        pub fn ensure(config: AppContainerProfileConfig) -> Result<Self, AppContainerError> {
            validate_profile_name(&config.profile_name)?;
            let name_w = to_wide_nul(&config.profile_name);
            let display_w = to_wide_nul(&config.display_name);
            let desc_w = to_wide_nul(&config.description);

            let mut raw_sid: PSID = ptr::null_mut();
            // SAFETY: All strings are NUL-terminated UTF-16 and live for the duration of the call.
            #[allow(unsafe_code)]
            let hr = unsafe {
                CreateAppContainerProfile(
                    name_w.as_ptr(),
                    display_w.as_ptr(),
                    desc_w.as_ptr(),
                    ptr::null(),
                    0,
                    &raw mut raw_sid,
                )
            };

            if hr == HRESULT_ERROR_ALREADY_EXISTS {
                raw_sid = ptr::null_mut();
                // SAFETY: Profile already exists; derive its exact SID from name.
                #[allow(unsafe_code)]
                let d_hr = unsafe {
                    DeriveAppContainerSidFromAppContainerName(name_w.as_ptr(), &raw mut raw_sid)
                };
                if d_hr < 0 || raw_sid.is_null() {
                    return Err(AppContainerError::Win32 {
                        op: "DeriveAppContainerSidFromAppContainerName",
                        code: d_hr.cast_unsigned(),
                        detail: config.profile_name.clone(),
                    });
                }
            } else if hr < 0 || raw_sid.is_null() {
                return Err(AppContainerError::Win32 {
                    op: "CreateAppContainerProfile",
                    code: hr.cast_unsigned(),
                    detail: config.profile_name.clone(),
                });
            }

            let sid = Arc::new(OwnedSid { ptr: raw_sid });
            let sid_string = sid_to_string(sid.ptr)?;
            let identity = AppContainerIdentity {
                profile_name: config.profile_name.clone(),
                sid_string,
            };

            Ok(Self {
                config,
                identity,
                sid,
                live_children: Arc::new(AtomicUsize::new(0)),
            })
        }

        /// Returns the validated profile identity (`profile_name` + `S-1-15-2-...` SID).
        pub const fn identity(&self) -> &AppContainerIdentity {
            &self.identity
        }

        /// Returns the configured capability list.
        pub fn capabilities(&self) -> &[AppContainerCapability] {
            &self.config.capabilities
        }

        /// Returns the configured profile details.
        pub const fn config(&self) -> &AppContainerProfileConfig {
            &self.config
        }

        /// Returns the number of live child processes currently using this profile.
        pub fn live_child_count(&self) -> usize {
            self.live_children.load(Ordering::Acquire)
        }

        /// Acquires a live-child counter guard released when the spawned process drops.
        pub(crate) fn acquire_live_guard(&self) -> ProfileLiveGuard {
            self.live_children.fetch_add(1, Ordering::AcqRel);
            ProfileLiveGuard(Arc::clone(&self.live_children))
        }

        /// Returns raw SID pointer strictly for sibling `spawner` inside `helix-sandbox`.
        pub(crate) fn raw_sid(&self) -> PSID {
            self.sid.ptr
        }

        /// Creates scoped `temp`/`cache` directories (if configured) and grants RW ACL ONLY to this SID.
        ///
        /// # Errors
        /// Returns [`AppContainerError`] on directory creation or ACL failure.
        pub fn prepare_scoped_directories(
            &self,
        ) -> Result<(Option<PathBuf>, Option<PathBuf>), AppContainerError> {
            let rw = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE;
            let temp = if let Some(ref p) = self.config.scoped_temp_dir {
                std::fs::create_dir_all(p)
                    .map_err(|e| AppContainerError::Io(format!("{}: {e}", p.display())))?;
                self.grant_path_acl(p, rw, true)?;
                Some(p.clone())
            } else {
                None
            };
            let cache = if let Some(ref p) = self.config.scoped_cache_dir {
                std::fs::create_dir_all(p)
                    .map_err(|e| AppContainerError::Io(format!("{}: {e}", p.display())))?;
                self.grant_path_acl(p, rw, true)?;
                Some(p.clone())
            } else {
                None
            };
            Ok((temp, cache))
        }

        /// Grants **read + execute ONLY** (never write) to this `AppContainer` SID on `path`.
        ///
        /// # Errors
        /// Returns [`AppContainerError`] if ACL update fails.
        pub fn grant_executable_read_access(&self, path: &Path) -> Result<(), AppContainerError> {
            self.grant_path_acl(path, FILE_GENERIC_READ | FILE_GENERIC_EXECUTE, false)
        }

        /// Grants read+write+execute access strictly to this `AppContainer` SID on a scoped directory.
        ///
        /// # Errors
        /// Returns [`AppContainerError`] if ACL update fails.
        pub fn grant_scoped_dir_rw(&self, path: &Path) -> Result<(), AppContainerError> {
            self.grant_path_acl(
                path,
                FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE,
                true,
            )
        }

        /// Revokes this `AppContainer` SID's explicit ACL entry from `path` (clean rollback/teardown).
        ///
        /// # Errors
        /// Returns [`AppContainerError`] if ACL update fails.
        pub fn revoke_path_acl(&self, path: &Path) -> Result<(), AppContainerError> {
            self.modify_path_acl(path, 0, REVOKE_ACCESS, false)
        }

        fn grant_path_acl(
            &self,
            path: &Path,
            access_mask: u32,
            inherit: bool,
        ) -> Result<(), AppContainerError> {
            self.modify_path_acl(path, access_mask, GRANT_ACCESS, inherit)
        }

        fn modify_path_acl(
            &self,
            path: &Path,
            access_mask: u32,
            mode: i32,
            inherit: bool,
        ) -> Result<(), AppContainerError> {
            let path_w = to_wide_nul(&path.to_string_lossy());
            let mut old_dacl: *mut ACL = ptr::null_mut();
            let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
            // SAFETY: Reads existing DACL into `old_dacl` backed by `sd` (freed with `LocalFree`).
            #[allow(unsafe_code)]
            let rc_get = unsafe {
                GetNamedSecurityInfoW(
                    path_w.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    &raw mut old_dacl,
                    ptr::null_mut(),
                    &raw mut sd,
                )
            };
            if rc_get != ERROR_SUCCESS {
                return Err(AppContainerError::Win32 {
                    op: "GetNamedSecurityInfoW",
                    code: rc_get,
                    detail: path.display().to_string(),
                });
            }

            let ea = EXPLICIT_ACCESS_W {
                grfAccessPermissions: access_mask,
                grfAccessMode: mode,
                grfInheritance: if inherit {
                    SUB_CONTAINERS_AND_OBJECTS_INHERIT
                } else {
                    0
                },
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: ptr::null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
                    ptstrName: self.sid.ptr.cast::<u16>(),
                },
            };

            let mut new_dacl: *mut ACL = ptr::null_mut();
            // SAFETY: `ea` points to live `self.sid.ptr`; `old_dacl` is valid while `sd` is alive.
            #[allow(unsafe_code)]
            let rc_acl = unsafe { SetEntriesInAclW(1, &raw const ea, old_dacl, &raw mut new_dacl) };
            if rc_acl != ERROR_SUCCESS {
                // SAFETY: `sd` was allocated by `GetNamedSecurityInfoW`.
                #[allow(unsafe_code)]
                unsafe {
                    let _ = LocalFree(sd as HLOCAL);
                }
                return Err(AppContainerError::Win32 {
                    op: "SetEntriesInAclW",
                    code: rc_acl,
                    detail: path.display().to_string(),
                });
            }

            // SAFETY: Applies `new_dacl` to `path_w` while both `sd` and `new_dacl` are valid.
            #[allow(unsafe_code)]
            let rc_set = unsafe {
                SetNamedSecurityInfoW(
                    path_w.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    new_dacl,
                    ptr::null(),
                )
            };
            // SAFETY: Free both kernel-allocated buffers exactly once.
            #[allow(unsafe_code)]
            unsafe {
                if !new_dacl.is_null() {
                    let _ = LocalFree(new_dacl.cast::<c_void>() as HLOCAL);
                }
                if !sd.is_null() {
                    let _ = LocalFree(sd as HLOCAL);
                }
            }
            if rc_set != ERROR_SUCCESS {
                return Err(AppContainerError::Win32 {
                    op: "SetNamedSecurityInfoW",
                    code: rc_set,
                    detail: path.display().to_string(),
                });
            }
            Ok(())
        }

        /// Attempts to delete the `AppContainer` profile from Windows.
        ///
        /// Refuses if any sandboxed child process tracked by this profile handle is still alive.
        ///
        /// # Errors
        /// Returns [`AppContainerError::ProfileInUse`] or [`AppContainerError::Win32`].
        pub fn try_delete_profile(self) -> Result<(), AppContainerError> {
            let live = self.live_child_count();
            if live > 0 {
                return Err(AppContainerError::ProfileInUse {
                    name: self.identity.profile_name,
                    live_children: live,
                });
            }
            let name_w = to_wide_nul(&self.identity.profile_name);
            // SAFETY: `name_w` is NUL-terminated UTF-16 and zero tracked children remain alive.
            #[allow(unsafe_code)]
            let hr = unsafe { DeleteAppContainerProfile(name_w.as_ptr()) };
            if hr < 0 {
                return Err(AppContainerError::Win32 {
                    op: "DeleteAppContainerProfile",
                    code: hr.cast_unsigned(),
                    detail: self.identity.profile_name,
                });
            }
            Ok(())
        }
    }

    pub(crate) fn validate_profile_name(name: &str) -> Result<(), AppContainerError> {
        if name.is_empty() || name.len() > 64 {
            return Err(AppContainerError::InvalidProfileName(String::from(
                "length must be 1..=64",
            )));
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(AppContainerError::InvalidProfileName(format!(
                "'{name}' contains disallowed characters"
            )));
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use win_impl::AppContainerProfile;
#[cfg(windows)]
pub(crate) use win_impl::{last_error, sid_to_string, to_wide_nul, OwnedCapSid};

#[cfg(not(windows))]
/// Non-Windows placeholder for [`AppContainerProfile`].
pub struct AppContainerProfile;

#[cfg(not(windows))]
impl AppContainerProfile {
    /// Always returns [`AppContainerError::UnsupportedOs`] on non-Windows targets.
    ///
    /// # Errors
    /// Always returns [`AppContainerError::UnsupportedOs`].
    pub fn ensure(_config: AppContainerProfileConfig) -> Result<Self, AppContainerError> {
        Err(AppContainerError::UnsupportedOs)
    }
}
