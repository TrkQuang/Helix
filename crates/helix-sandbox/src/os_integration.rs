//! Windows OS integration helpers for Helix Browser (Phase 17).
//!
//! Provides per-user (`HKCU`) Default Browser registration, Add/Remove Programs uninstall
//! registration, `AppUserModelID`, `ms-settings:defaultapps` launch, native COM `.lnk` shortcut
//! creation (`IShellLinkW` + `IPersistFile`), and taskbar Jump List registration
//! (`ICustomDestinationList` + `IObjectCollection` + `IShellLinkW` + `IPropertyStore`).
//!
//! All `unsafe` Win32/COM FFI is isolated in `mod win_impl` with explicit `// SAFETY:` comments
//! (`unsafe_code = "deny"`). Non-Windows targets provide explicit unsupported stubs.

use std::path::Path;

/// Canonical Windows `AppUserModelID` for Helix Browser Public Beta.
pub const HELIX_APP_USER_MODEL_ID: &str = "Helix.Browser.Beta";

/// Validates a registry subkey path passed to `*_under` helpers.
#[cfg(any(windows, test))]
fn validate_subkey(subkey: &str, label: &str) -> Result<String, String> {
    let trimmed = subkey.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('\\')
        || trimmed.ends_with('\\')
        || trimmed.contains("..")
        || trimmed.contains("\\\\")
        || trimmed.chars().any(char::is_control)
    {
        return Err(format!("invalid registry {label}: '{subkey}'"));
    }
    Ok(trimmed.to_owned())
}

#[cfg(any(windows, test))]
fn validate_key_segment(segment: &str, label: &str) -> Result<String, String> {
    let trimmed = segment.trim();
    if trimmed.is_empty()
        || trimmed.contains('\\')
        || trimmed.contains('/')
        || trimmed.contains("..")
        || trimmed.chars().any(char::is_control)
    {
        return Err(format!("invalid registry {label}: '{segment}'"));
    }
    Ok(trimmed.to_owned())
}

#[cfg(windows)]
fn validate_path_arg(path: &Path, label: &str) -> Result<String, String> {
    let text = path.to_string_lossy();
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(format!("invalid {label} path"));
    }
    Ok(text.into_owned())
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr;

    use windows_sys::core::{GUID, HRESULT};
    use windows_sys::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, PROPERTYKEY, RPC_E_CHANGED_MODE,
    };
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegDeleteValueW,
        RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows_sys::Win32::UI::Shell::{
        SHChangeNotify, SetCurrentProcessExplicitAppUserModelID, ShellExecuteW, SHCNE_ASSOCCHANGED,
        SHCNF_IDLIST,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use super::{validate_key_segment, validate_path_arg, validate_subkey};
    use crate::appcontainer::to_wide_nul;

    struct OwnedHkey(HKEY);

    impl Drop for OwnedHkey {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is exclusively owned by `OwnedHkey` and opened via RegCreate/RegOpen.
                #[allow(unsafe_code)]
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    fn create_hkcu_key(subkey: &str) -> Result<OwnedHkey, String> {
        let subkey_w = to_wide_nul(subkey);
        let mut hkey: HKEY = ptr::null_mut();
        // SAFETY: `subkey_w` is NUL-terminated UTF-16; `hkey` receives the opened handle on success.
        #[allow(unsafe_code)]
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                ptr::null(),
                &raw mut hkey,
                ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS || hkey.is_null() {
            return Err(format!(
                "RegCreateKeyExW failed for HKCU\\{subkey} (Win32 error {status})"
            ));
        }
        Ok(OwnedHkey(hkey))
    }

    fn set_reg_sz(hkey: &OwnedHkey, name: Option<&str>, value: &str) -> Result<(), String> {
        let name_w = name.map(to_wide_nul);
        let name_ptr = name_w.as_ref().map_or(ptr::null(), Vec::as_ptr);
        let val_w = to_wide_nul(value);
        let byte_len = (val_w.len() * std::mem::size_of::<u16>()) as u32;
        // SAFETY: `val_w` is NUL-terminated UTF-16 whose byte slice is valid for `byte_len` bytes.
        #[allow(unsafe_code)]
        let status = unsafe {
            RegSetValueExW(
                hkey.0,
                name_ptr,
                0,
                REG_SZ,
                val_w.as_ptr().cast::<u8>(),
                byte_len,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "RegSetValueExW(REG_SZ) failed for '{}' (Win32 error {status})",
                name.unwrap_or("(Default)")
            ));
        }
        Ok(())
    }

    fn set_reg_dword(hkey: &OwnedHkey, name: &str, value: u32) -> Result<(), String> {
        let name_w = to_wide_nul(name);
        let bytes = value.to_le_bytes();
        // SAFETY: `bytes` is a valid 4-byte little-endian DWORD buffer.
        #[allow(unsafe_code)]
        let status = unsafe {
            RegSetValueExW(
                hkey.0,
                name_w.as_ptr(),
                0,
                REG_DWORD,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "RegSetValueExW(REG_DWORD) failed for '{name}' (Win32 error {status})"
            ));
        }
        Ok(())
    }

    fn delete_hkcu_tree(subkey: &str) -> Result<(), String> {
        let subkey_w = to_wide_nul(subkey);
        // SAFETY: `subkey_w` is NUL-terminated UTF-16 under HKCU.
        #[allow(unsafe_code)]
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, subkey_w.as_ptr()) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "RegDeleteTreeW failed for HKCU\\{subkey} (Win32 error {status})"
            ));
        }
        Ok(())
    }

    fn delete_hkcu_value(subkey: &str, value_name: &str) -> Result<(), String> {
        let subkey_w = to_wide_nul(subkey);
        let mut hkey: HKEY = ptr::null_mut();
        // SAFETY: `subkey_w` is NUL-terminated UTF-16.
        #[allow(unsafe_code)]
        let open_status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_WRITE, &raw mut hkey) };
        if open_status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_status != ERROR_SUCCESS || hkey.is_null() {
            return Err(format!(
                "RegOpenKeyExW failed for HKCU\\{subkey} (Win32 error {open_status})"
            ));
        }
        let guard = OwnedHkey(hkey);
        let val_w = to_wide_nul(value_name);
        // SAFETY: `guard.0` is valid and `val_w` is NUL-terminated UTF-16.
        #[allow(unsafe_code)]
        let del_status = unsafe { RegDeleteValueW(guard.0, val_w.as_ptr()) };
        if del_status != ERROR_SUCCESS && del_status != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "RegDeleteValueW failed for HKCU\\{subkey}\\{value_name} (Win32 error {del_status})"
            ));
        }
        Ok(())
    }

    fn delete_empty_hkcu_key(subkey: &str) -> bool {
        let subkey_w = to_wide_nul(subkey);
        // SAFETY: `RegDeleteKeyW` only succeeds when the subkey is empty (no child keys/values).
        #[allow(unsafe_code)]
        let status = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, subkey_w.as_ptr()) };
        status == ERROR_SUCCESS
    }

    fn notify_assoc_changed() {
        // SAFETY: `SHCNE_ASSOCCHANGED` with `SHCNF_IDLIST` expects two NULL item pointers.
        #[allow(unsafe_code)]
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED.cast_signed(),
                SHCNF_IDLIST,
                ptr::null(),
                ptr::null(),
            );
        }
    }

    /// Sets the explicit Windows `AppUserModelID` for the current process so taskbar grouping,
    /// icons, and Jump Lists bind consistently to Helix Browser.
    ///
    /// # Errors
    /// Returns an error string if `id` is invalid or `SetCurrentProcessExplicitAppUserModelID` fails.
    pub fn set_app_user_model_id(id: &str) -> Result<(), String> {
        let trimmed = id.trim();
        if trimmed.is_empty() || trimmed.len() > 128 || trimmed.chars().any(char::is_control) {
            return Err(format!("invalid AppUserModelID: '{id}'"));
        }
        let id_w = to_wide_nul(trimmed);
        // SAFETY: `id_w` is NUL-terminated UTF-16.
        #[allow(unsafe_code)]
        let hr: HRESULT = unsafe { SetCurrentProcessExplicitAppUserModelID(id_w.as_ptr()) };
        if hr < 0 {
            return Err(format!(
                "SetCurrentProcessExplicitAppUserModelID failed (HRESULT 0x{:08x})",
                hr.cast_unsigned()
            ));
        }
        Ok(())
    }

    /// Registers Helix Browser as an available per-user (`HKCU\Software`) browser for
    /// `http`, `https`, `.html`, `.htm`, and `.svg`, then notifies Windows Shell.
    ///
    /// # Errors
    /// Returns an error string if registry writes fail or paths are invalid.
    pub fn register_default_browser_hkcu(exe_path: &Path, icon_path: &Path) -> Result<(), String> {
        register_default_browser_under("Software", exe_path, icon_path)?;
        notify_assoc_changed();
        Ok(())
    }

    /// Removes Helix Browser's per-user (`HKCU\Software`) Default Browser registration and
    /// notifies Windows Shell.
    ///
    /// # Errors
    /// Returns an error string if registry cleanup fails.
    pub fn unregister_default_browser_hkcu() -> Result<(), String> {
        unregister_default_browser_under("Software")?;
        notify_assoc_changed();
        Ok(())
    }

    /// Registers Helix Browser's Default Browser entries under an arbitrary `HKCU\<root_subkey>`
    /// path (e.g., `"Software"` in production or `"Software\\HelixTestPhase17"` in tests).
    ///
    /// # Errors
    /// Returns an error string if arguments are invalid or any registry write fails.
    pub fn register_default_browser_under(
        root_subkey: &str,
        exe_path: &Path,
        icon_path: &Path,
    ) -> Result<(), String> {
        let root = validate_subkey(root_subkey, "root_subkey")?;
        let exe_str = validate_path_arg(exe_path, "exe_path")?;
        let icon_str = validate_path_arg(icon_path, "icon_path")?;
        let icon_ref = format!("{icon_str},0");
        let open_cmd = format!("\"{exe_str}\" -- \"%1\"");
        let start_menu_cmd = format!("\"{exe_str}\"");

        let client_base = format!(r"{root}\Clients\StartMenuInternet\Helix");
        let caps_path = format!(r"{client_base}\Capabilities");
        let url_assoc_path = format!(r"{caps_path}\URLAssociations");
        let file_assoc_path = format!(r"{caps_path}\FileAssociations");
        let client_icon_path = format!(r"{client_base}\DefaultIcon");
        let client_cmd_path = format!(r"{client_base}\shell\open\command");
        let reg_apps_path = format!(r"{root}\RegisteredApplications");
        let helix_url_path = format!(r"{root}\Classes\HelixURL");
        let helix_url_icon = format!(r"{helix_url_path}\DefaultIcon");
        let helix_url_cmd = format!(r"{helix_url_path}\shell\open\command");
        let helix_html_path = format!(r"{root}\Classes\HelixHTML");
        let helix_html_icon = format!(r"{helix_html_path}\DefaultIcon");
        let helix_html_cmd = format!(r"{helix_html_path}\shell\open\command");

        let client_key = create_hkcu_key(&client_base)?;
        set_reg_sz(&client_key, None, "Helix Browser")?;

        let caps_key = create_hkcu_key(&caps_path)?;
        set_reg_sz(&caps_key, Some("ApplicationName"), "Helix Browser")?;
        set_reg_sz(
            &caps_key,
            Some("ApplicationDescription"),
            "Helix Browser (Servo Engine)",
        )?;
        set_reg_sz(&caps_key, Some("ApplicationIcon"), &icon_ref)?;

        let url_assoc_key = create_hkcu_key(&url_assoc_path)?;
        set_reg_sz(&url_assoc_key, Some("http"), "HelixURL")?;
        set_reg_sz(&url_assoc_key, Some("https"), "HelixURL")?;

        let file_assoc_key = create_hkcu_key(&file_assoc_path)?;
        set_reg_sz(&file_assoc_key, Some(".html"), "HelixHTML")?;
        set_reg_sz(&file_assoc_key, Some(".htm"), "HelixHTML")?;
        set_reg_sz(&file_assoc_key, Some(".svg"), "HelixHTML")?;

        let client_icon_key = create_hkcu_key(&client_icon_path)?;
        set_reg_sz(&client_icon_key, None, &icon_ref)?;

        let client_cmd_key = create_hkcu_key(&client_cmd_path)?;
        set_reg_sz(&client_cmd_key, None, &start_menu_cmd)?;

        let reg_apps_key = create_hkcu_key(&reg_apps_path)?;
        set_reg_sz(&reg_apps_key, Some("Helix"), &caps_path)?;

        let helix_url_key = create_hkcu_key(&helix_url_path)?;
        set_reg_sz(&helix_url_key, None, "Helix URL")?;
        set_reg_sz(&helix_url_key, Some("URL Protocol"), "")?;
        set_reg_sz(&helix_url_key, Some("FriendlyTypeName"), "Helix URL")?;

        let helix_url_icon_key = create_hkcu_key(&helix_url_icon)?;
        set_reg_sz(&helix_url_icon_key, None, &icon_ref)?;

        let helix_url_cmd_key = create_hkcu_key(&helix_url_cmd)?;
        set_reg_sz(&helix_url_cmd_key, None, &open_cmd)?;

        let helix_html_key = create_hkcu_key(&helix_html_path)?;
        set_reg_sz(&helix_html_key, None, "Helix HTML Document")?;
        set_reg_sz(
            &helix_html_key,
            Some("FriendlyTypeName"),
            "Helix HTML Document",
        )?;

        let helix_html_icon_key = create_hkcu_key(&helix_html_icon)?;
        set_reg_sz(&helix_html_icon_key, None, &icon_ref)?;

        let helix_html_cmd_key = create_hkcu_key(&helix_html_cmd)?;
        set_reg_sz(&helix_html_cmd_key, None, &open_cmd)?;

        Ok(())
    }

    /// Removes Helix Browser's Default Browser entries under `HKCU\<root_subkey>`.
    ///
    /// For isolated non-`"Software"` roots (such as test keys), also prunes empty parent
    /// containers so zero leftover keys remain.
    ///
    /// # Errors
    /// Returns an error string if `root_subkey` is invalid or deletion fails.
    pub fn unregister_default_browser_under(root_subkey: &str) -> Result<(), String> {
        let root = validate_subkey(root_subkey, "root_subkey")?;
        delete_hkcu_tree(&format!(r"{root}\Clients\StartMenuInternet\Helix"))?;
        delete_hkcu_tree(&format!(r"{root}\Classes\HelixURL"))?;
        delete_hkcu_tree(&format!(r"{root}\Classes\HelixHTML"))?;
        delete_hkcu_value(&format!(r"{root}\RegisteredApplications"), "Helix")?;

        if !root.eq_ignore_ascii_case("Software") {
            let _ = delete_empty_hkcu_key(&format!(r"{root}\Clients\StartMenuInternet"));
            let _ = delete_empty_hkcu_key(&format!(r"{root}\Clients"));
            let _ = delete_empty_hkcu_key(&format!(r"{root}\Classes"));
            let _ = delete_empty_hkcu_key(&format!(r"{root}\RegisteredApplications"));
            let _ = delete_empty_hkcu_key(&root);
        }
        Ok(())
    }

    /// Registers an Add/Remove Programs (`Uninstall`) entry under
    /// `HKCU\<root_subkey>\<uninstall_key_name>`.
    ///
    /// # Errors
    /// Returns an error string if arguments are invalid or registry writes fail.
    #[allow(clippy::too_many_arguments)]
    pub fn register_uninstall_entry_under(
        root_subkey: &str,
        uninstall_key_name: &str,
        display_name: &str,
        version: &str,
        install_dir: &Path,
        exe_path: &Path,
        uninstall_cmd: &str,
        estimated_kb: u32,
    ) -> Result<(), String> {
        let root = validate_subkey(root_subkey, "root_subkey")?;
        let key_name = validate_key_segment(uninstall_key_name, "uninstall_key_name")?;
        let install_str = validate_path_arg(install_dir, "install_dir")?;
        let exe_str = validate_path_arg(exe_path, "exe_path")?;
        if display_name.trim().is_empty() || version.trim().is_empty() || uninstall_cmd.trim().is_empty()
        {
            return Err(String::from(
                "display_name, version, and uninstall_cmd must be non-empty",
            ));
        }

        let full_key = format!(r"{root}\{key_name}");
        let hkey = create_hkcu_key(&full_key)?;
        set_reg_sz(&hkey, Some("DisplayName"), display_name)?;
        set_reg_sz(&hkey, Some("DisplayVersion"), version)?;
        set_reg_sz(&hkey, Some("Publisher"), "Helix Browser Project")?;
        set_reg_sz(&hkey, Some("InstallLocation"), &install_str)?;
        set_reg_sz(&hkey, Some("DisplayIcon"), &format!("{exe_str},0"))?;
        set_reg_sz(&hkey, Some("UninstallString"), uninstall_cmd)?;
        set_reg_dword(&hkey, "EstimatedSize", estimated_kb)?;
        set_reg_dword(&hkey, "NoModify", 1)?;
        set_reg_dword(&hkey, "NoRepair", 1)?;
        Ok(())
    }

    /// Removes an Add/Remove Programs (`Uninstall`) entry at
    /// `HKCU\<root_subkey>\<uninstall_key_name>`.
    ///
    /// For isolated non-standard test roots, also attempts to prune the empty parent key.
    ///
    /// # Errors
    /// Returns an error string if arguments are invalid or deletion fails.
    pub fn unregister_uninstall_entry_under(
        root_subkey: &str,
        uninstall_key_name: &str,
    ) -> Result<(), String> {
        let root = validate_subkey(root_subkey, "root_subkey")?;
        let key_name = validate_key_segment(uninstall_key_name, "uninstall_key_name")?;
        delete_hkcu_tree(&format!(r"{root}\{key_name}"))?;
        if !root.eq_ignore_ascii_case(r"Software\Microsoft\Windows\CurrentVersion\Uninstall") {
            let mut cur = root.as_str();
            while !cur.is_empty() && !cur.eq_ignore_ascii_case("Software") {
                if !delete_empty_hkcu_key(cur) {
                    break;
                }
                match cur.rsplit_once('\\') {
                    Some((parent, _)) => cur = parent,
                    None => break,
                }
            }
        }
        Ok(())
    }

    /// Opens the Windows Default Apps Settings page (`ms-settings:defaultapps`) so the user can
    /// explicitly choose Helix Browser as their default handler (required by Windows 10/11).
    ///
    /// # Errors
    /// Returns an error string if `ShellExecuteW` fails.
    pub fn open_windows_default_apps_settings() -> Result<(), String> {
        let verb = to_wide_nul("open");
        let target = to_wide_nul("ms-settings:defaultapps");
        // SAFETY: Both strings are valid NUL-terminated UTF-16 buffers.
        #[allow(unsafe_code)]
        let rc = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc as isize) <= 32 {
            return Err(format!(
                "ShellExecuteW(ms-settings:defaultapps) failed (code {})",
                rc as isize
            ));
        }
        Ok(())
    }

    // ---- Minimal, SDK-verified COM vtable helpers for shortcuts & Jump Lists ----

    struct ComInitGuard {
        should_uninit: bool,
    }

    impl ComInitGuard {
        fn init_sta() -> Result<Self, String> {
            // SAFETY: Initializes COM apartment for the current thread.
            #[allow(unsafe_code)]
            let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };
            if hr == RPC_E_CHANGED_MODE {
                return Ok(Self {
                    should_uninit: false,
                });
            }
            if hr < 0 {
                return Err(format!("CoInitializeEx failed (HRESULT 0x{:08x})", hr.cast_unsigned()));
            }
            Ok(Self {
                should_uninit: true,
            })
        }
    }

    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                // SAFETY: Matches successful `CoInitializeEx` on this thread.
                #[allow(unsafe_code)]
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    struct ComPtr(*mut c_void);

    impl ComPtr {
        fn release_raw(ptr: *mut c_void) {
            if !ptr.is_null() {
                // SAFETY: Every COM interface inherits `IUnknown` at vtable slot 2 (`Release`).
                #[allow(unsafe_code)]
                unsafe {
                    let vtbl = *(ptr.cast::<*const usize>());
                    let release: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtbl.add(2));
                    let _ = release(ptr);
                }
            }
        }

        fn query_interface(&self, iid: &GUID) -> Result<Self, String> {
            let mut out: *mut c_void = ptr::null_mut();
            // SAFETY: `IUnknown::QueryInterface` is vtable slot 0 on every COM interface.
            #[allow(unsafe_code)]
            let hr: HRESULT = unsafe {
                let vtbl = *(self.0.cast::<*const usize>());
                let qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
                    std::mem::transmute(*vtbl);
                qi(self.0, iid, &raw mut out)
            };
            if hr < 0 || out.is_null() {
                return Err(format!("QueryInterface failed (HRESULT 0x{:08x})", hr.cast_unsigned()));
            }
            Ok(Self(out))
        }

        fn create_instance(clsid: &GUID, iid: &GUID, label: &str) -> Result<Self, String> {
            let mut out: *mut c_void = ptr::null_mut();
            // SAFETY: Standard COM activation for an in-proc shell object.
            #[allow(unsafe_code)]
            let hr = unsafe {
                CoCreateInstance(clsid, ptr::null_mut(), CLSCTX_INPROC_SERVER, iid, &raw mut out)
            };
            if hr < 0 || out.is_null() {
                return Err(format!(
                    "CoCreateInstance({label}) failed (HRESULT 0x{:08x})",
                    hr.cast_unsigned()
                ));
            }
            Ok(Self(out))
        }

        /// Reads a typed function pointer at `slot` from this COM object's vtable.
        ///
        /// # Safety
        /// `self.0` must point to a valid COM interface whose vtable contains a function with
        /// signature `T` at index `slot`.
        #[allow(unsafe_code)]
        unsafe fn vtbl_fn<T: Copy>(&self, slot: usize) -> T {
            let vtbl = *(self.0.cast::<*const usize>());
            std::mem::transmute_copy(&*vtbl.add(slot))
        }
    }

    impl Drop for ComPtr {
        fn drop(&mut self) {
            Self::release_raw(self.0);
        }
    }

    const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x0002_1401_0000_0000_c000_0000_0000_0046);
    const IID_SHELL_LINK_W: GUID = GUID::from_u128(0x0002_14f9_0000_0000_c000_0000_0000_0046);
    const IID_PERSIST_FILE: GUID = GUID::from_u128(0x0000_010b_0000_0000_c000_0000_0000_0046);
    const CLSID_DESTINATION_LIST: GUID = GUID::from_u128(0x77f1_0cf0_3db5_4966_b520_b7c5_4fd3_5ed6);
    const IID_CUSTOM_DESTINATION_LIST: GUID =
        GUID::from_u128(0x6332_debf_87b5_4670_90c0_5e57_b408_a49e);
    const CLSID_ENUMERABLE_OBJECT_COLLECTION: GUID =
        GUID::from_u128(0x2d34_68c1_36a7_43b6_ac24_d3f0_2fd9_607a);
    const IID_OBJECT_COLLECTION: GUID = GUID::from_u128(0x5632_b1a4_e38a_400a_928a_d4cd_6323_0295);
    const IID_OBJECT_ARRAY: GUID = GUID::from_u128(0x92ca_9dcd_5622_4bba_a805_5e9f_541b_d8c9);
    const IID_PROPERTY_STORE: GUID = GUID::from_u128(0x886d_8eeb_8cf2_4446_8d02_cdba_1dbd_cf99);
    const PKEY_TITLE: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xf29f_85e0_4ff9_1068_ab91_0800_2b27_b3d9),
        pid: 2,
    };

    /// `PROPVARIANT` layout for `VT_LPWSTR` (24 bytes on 64-bit Windows).
    #[repr(C)]
    struct PropVariantLpWstr {
        vt: u16,
        reserved1: u16,
        reserved2: u16,
        reserved3: u16,
        pwsz_val: *const u16,
        pad: u64,
    }

    const VT_LPWSTR: u16 = 31;

    fn build_shell_link(
        target_exe: &Path,
        args: &str,
        icon_path: &Path,
        description: &str,
        working_dir: Option<&Path>,
        title_for_jump_list: Option<&str>,
    ) -> Result<ComPtr, String> {
        let exe_w = to_wide_nul(&validate_path_arg(target_exe, "target_exe")?);
        let args_w = to_wide_nul(args);
        let icon_w = to_wide_nul(&validate_path_arg(icon_path, "icon_path")?);
        let desc_w = to_wide_nul(description);
        let work_w = match working_dir {
            Some(dir) => Some(to_wide_nul(&validate_path_arg(dir, "working_dir")?)),
            None => None,
        };

        let link = ComPtr::create_instance(&CLSID_SHELL_LINK, &IID_SHELL_LINK_W, "IShellLinkW")?;

        // IShellLinkW vtable slots (verified against Windows SDK ShObjIdl_core.h):
        // 7=SetDescription, 9=SetWorkingDirectory, 11=SetArguments, 17=SetIconLocation, 20=SetPath
        // SAFETY: `link.0` is a valid `IShellLinkW` and all `*w` slices are NUL-terminated UTF-16.
        #[allow(unsafe_code)]
        unsafe {
            let set_path: extern "system" fn(*mut c_void, *const u16) -> HRESULT = link.vtbl_fn(20);
            let hr = set_path(link.0, exe_w.as_ptr());
            if hr < 0 {
                return Err(format!("IShellLinkW::SetPath failed (0x{:08x})", hr.cast_unsigned()));
            }
            let set_args: extern "system" fn(*mut c_void, *const u16) -> HRESULT = link.vtbl_fn(11);
            let hr = set_args(link.0, args_w.as_ptr());
            if hr < 0 {
                return Err(format!("IShellLinkW::SetArguments failed (0x{:08x})", hr.cast_unsigned()));
            }
            let set_icon: extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT =
                link.vtbl_fn(17);
            let hr = set_icon(link.0, icon_w.as_ptr(), 0);
            if hr < 0 {
                return Err(format!(
                    "IShellLinkW::SetIconLocation failed (0x{:08x})",
                    hr.cast_unsigned()
                ));
            }
            let set_desc: extern "system" fn(*mut c_void, *const u16) -> HRESULT = link.vtbl_fn(7);
            let hr = set_desc(link.0, desc_w.as_ptr());
            if hr < 0 {
                return Err(format!(
                    "IShellLinkW::SetDescription failed (0x{:08x})",
                    hr.cast_unsigned()
                ));
            }
            if let Some(ref w) = work_w {
                let set_work: extern "system" fn(*mut c_void, *const u16) -> HRESULT =
                    link.vtbl_fn(9);
                let hr = set_work(link.0, w.as_ptr());
                if hr < 0 {
                    return Err(format!(
                        "IShellLinkW::SetWorkingDirectory failed (0x{:08x})",
                        hr.cast_unsigned()
                    ));
                }
            }
        }

        if let Some(title) = title_for_jump_list {
            let store = link.query_interface(&IID_PROPERTY_STORE)?;
            let title_w = to_wide_nul(title);
            let pv = PropVariantLpWstr {
                vt: VT_LPWSTR,
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
                pwsz_val: title_w.as_ptr(),
                pad: 0,
            };
            // IPropertyStore slots (propsys.h): 6=SetValue, 7=Commit
            // SAFETY: `store.0` is a valid `IPropertyStore`; `title_w` stays alive through `SetValue` and `Commit`.
            #[allow(unsafe_code)]
            unsafe {
                let set_val: extern "system" fn(
                    *mut c_void,
                    *const PROPERTYKEY,
                    *const PropVariantLpWstr,
                ) -> HRESULT = store.vtbl_fn(6);
                let pkey = PKEY_TITLE;
                let hr = set_val(store.0, &raw const pkey, &raw const pv);
                if hr < 0 {
                    return Err(format!(
                        "IPropertyStore::SetValue(PKEY_Title) failed (0x{:08x})",
                        hr.cast_unsigned()
                    ));
                }
                let commit: extern "system" fn(*mut c_void) -> HRESULT = store.vtbl_fn(7);
                let hr = commit(store.0);
                if hr < 0 {
                    return Err(format!("IPropertyStore::Commit failed (0x{:08x})", hr.cast_unsigned()));
                }
            }
        }

        Ok(link)
    }

    /// Creates a Windows `.lnk` shortcut via native COM `IShellLinkW` + `IPersistFile` (zero
    /// shell spawning, full Unicode support).
    ///
    /// # Errors
    /// Returns an error string if COM activation, property setup, or file save fails.
    pub fn create_windows_shortcut(
        lnk_path: &Path,
        target_exe: &Path,
        args: &str,
        icon_path: &Path,
        description: &str,
        working_dir: &Path,
    ) -> Result<(), String> {
        let _com = ComInitGuard::init_sta()?;
        let lnk_w = to_wide_nul(&validate_path_arg(lnk_path, "lnk_path")?);
        let link = build_shell_link(
            target_exe,
            args,
            icon_path,
            description,
            Some(working_dir),
            None,
        )?;
        let persist = link.query_interface(&IID_PERSIST_FILE)?;
        // IPersistFile slot 6 = Save(pszFileName, fRemember).
        // SAFETY: `persist.0` is a valid `IPersistFile`; `lnk_w` is NUL-terminated UTF-16.
        #[allow(unsafe_code)]
        let hr = unsafe {
            let save: extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT =
                persist.vtbl_fn(6);
            save(persist.0, lnk_w.as_ptr(), 1)
        };
        if hr < 0 {
            return Err(format!(
                "IPersistFile::Save failed for '{}' (HRESULT 0x{:08x})",
                lnk_path.display(),
                hr.cast_unsigned()
            ));
        }
        Ok(())
    }

    /// Registers Helix Browser's taskbar Jump List user tasks (`"Cửa sổ mới"` `--new-window` and
    /// `"Cửa sổ riêng tư mới"` `--private`) via native COM `ICustomDestinationList`.
    ///
    /// # Errors
    /// Returns an error string if COM activation, `BeginList`, `AddUserTasks`, or `CommitList`
    /// fails.
    #[allow(clippy::too_many_lines)]
    pub fn register_taskbar_jump_list(exe_path: &Path, app_id: &str) -> Result<(), String> {
        let trimmed_id = app_id.trim();
        if trimmed_id.is_empty() || trimmed_id.chars().any(char::is_control) {
            return Err(format!("invalid Jump List AppUserModelID: '{app_id}'"));
        }
        let _com = ComInitGuard::init_sta()?;
        let cdl = ComPtr::create_instance(
            &CLSID_DESTINATION_LIST,
            &IID_CUSTOM_DESTINATION_LIST,
            "ICustomDestinationList",
        )?;
        let app_id_w = to_wide_nul(trimmed_id);

        // ICustomDestinationList slots (ShObjIdl_core.h):
        // 3=SetAppID, 4=BeginList, 7=AddUserTasks, 8=CommitList, 11=AbortList
        let mut min_slots = 0_u32;
        let mut removed_raw: *mut c_void = ptr::null_mut();
        // SAFETY: `cdl.0` is a valid `ICustomDestinationList`; `app_id_w` is NUL-terminated UTF-16.
        #[allow(unsafe_code)]
        unsafe {
            let set_app_id: extern "system" fn(*mut c_void, *const u16) -> HRESULT =
                cdl.vtbl_fn(3);
            let hr = set_app_id(cdl.0, app_id_w.as_ptr());
            if hr < 0 {
                return Err(format!(
                    "ICustomDestinationList::SetAppID failed (HRESULT 0x{:08x})",
                    hr.cast_unsigned()
                ));
            }
            let begin_list: extern "system" fn(
                *mut c_void,
                *mut u32,
                *const GUID,
                *mut *mut c_void,
            ) -> HRESULT = cdl.vtbl_fn(4);
            let iid_obj_array = IID_OBJECT_ARRAY;
            let hr = begin_list(
                cdl.0,
                &raw mut min_slots,
                &raw const iid_obj_array,
                &raw mut removed_raw,
            );
            if hr < 0 {
                return Err(format!(
                    "ICustomDestinationList::BeginList failed (HRESULT 0x{:08x})",
                    hr.cast_unsigned()
                ));
            }
        }
        let _removed_guard = if removed_raw.is_null() {
            None
        } else {
            Some(ComPtr(removed_raw))
        };

        let result = (|| -> Result<(), String> {
            let collection = ComPtr::create_instance(
                &CLSID_ENUMERABLE_OBJECT_COLLECTION,
                &IID_OBJECT_COLLECTION,
                "IObjectCollection",
            )?;
            let work_dir = exe_path.parent();
            let new_win = build_shell_link(
                exe_path,
                "--new-window",
                exe_path,
                "Mở cửa sổ Helix Browser mới",
                work_dir,
                Some("Cửa sổ mới"),
            )?;
            let private_win = build_shell_link(
                exe_path,
                "--private",
                exe_path,
                "Mở cửa sổ riêng tư mới",
                work_dir,
                Some("Cửa sổ riêng tư mới"),
            )?;

            // IObjectCollection slot 5 = AddObject(IUnknown*)
            // SAFETY: Both `new_win` and `private_win` are valid COM pointers inheriting IUnknown.
            #[allow(unsafe_code)]
            unsafe {
                let add_obj: extern "system" fn(*mut c_void, *mut c_void) -> HRESULT =
                    collection.vtbl_fn(5);
                let hr1 = add_obj(collection.0, new_win.0);
                if hr1 < 0 {
                    return Err(format!(
                        "IObjectCollection::AddObject(--new-window) failed (0x{:08x})",
                        hr1.cast_unsigned()
                    ));
                }
                let hr2 = add_obj(collection.0, private_win.0);
                if hr2 < 0 {
                    return Err(format!(
                        "IObjectCollection::AddObject(--private) failed (0x{:08x})",
                        hr2.cast_unsigned()
                    ));
                }
            }

            let obj_array = collection.query_interface(&IID_OBJECT_ARRAY)?;
            // SAFETY: `cdl.0` has an active BeginList session; `obj_array.0` is a valid IObjectArray.
            #[allow(unsafe_code)]
            unsafe {
                let add_tasks: extern "system" fn(*mut c_void, *mut c_void) -> HRESULT =
                    cdl.vtbl_fn(7);
                let hr = add_tasks(cdl.0, obj_array.0);
                if hr < 0 {
                    return Err(format!(
                        "ICustomDestinationList::AddUserTasks failed (HRESULT 0x{:08x})",
                        hr.cast_unsigned()
                    ));
                }
                let commit: extern "system" fn(*mut c_void) -> HRESULT = cdl.vtbl_fn(8);
                let hr = commit(cdl.0);
                if hr < 0 {
                    return Err(format!(
                        "ICustomDestinationList::CommitList failed (HRESULT 0x{:08x})",
                        hr.cast_unsigned()
                    ));
                }
            }
            Ok(())
        })();

        if result.is_err() {
            // SAFETY: Aborts the uncommitted BeginList transaction cleanly.
            #[allow(unsafe_code)]
            unsafe {
                let abort: extern "system" fn(*mut c_void) -> HRESULT = cdl.vtbl_fn(11);
                let _ = abort(cdl.0);
            }
        }
        result
    }
}

#[cfg(not(windows))]
mod stub_impl {
    use std::path::Path;

    const UNSUPPORTED: &str = "Windows OS integration is unsupported on this platform";

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn set_app_user_model_id(_id: &str) -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn register_default_browser_hkcu(_exe_path: &Path, _icon_path: &Path) -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn unregister_default_browser_hkcu() -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn register_default_browser_under(
        _root_subkey: &str,
        _exe_path: &Path,
        _icon_path: &Path,
    ) -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn unregister_default_browser_under(_root_subkey: &str) -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    #[allow(clippy::too_many_arguments)]
    pub fn register_uninstall_entry_under(
        _root_subkey: &str,
        _uninstall_key_name: &str,
        _display_name: &str,
        _version: &str,
        _install_dir: &Path,
        _exe_path: &Path,
        _uninstall_cmd: &str,
        _estimated_kb: u32,
    ) -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn unregister_uninstall_entry_under(
        _root_subkey: &str,
        _uninstall_key_name: &str,
    ) -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn open_windows_default_apps_settings() -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn create_windows_shortcut(
        _lnk_path: &Path,
        _target_exe: &Path,
        _args: &str,
        _icon_path: &Path,
        _description: &str,
        _working_dir: &Path,
    ) -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }

    /// Unsupported on non-Windows targets.
    ///
    /// # Errors
    /// Always returns an unsupported-platform error.
    pub fn register_taskbar_jump_list(_exe_path: &Path, _app_id: &str) -> Result<(), String> {
        Err(String::from(UNSUPPORTED))
    }
}

#[cfg(windows)]
pub use win_impl::{
    create_windows_shortcut, open_windows_default_apps_settings, register_default_browser_hkcu,
    register_default_browser_under, register_taskbar_jump_list, register_uninstall_entry_under,
    set_app_user_model_id, unregister_default_browser_hkcu, unregister_default_browser_under,
    unregister_uninstall_entry_under,
};

#[cfg(not(windows))]
pub use stub_impl::{
    create_windows_shortcut, open_windows_default_apps_settings, register_default_browser_hkcu,
    register_default_browser_under, register_taskbar_jump_list, register_uninstall_entry_under,
    set_app_user_model_id, unregister_default_browser_hkcu, unregister_default_browser_under,
    unregister_uninstall_entry_under,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subkey_validation_blocks_traversal_and_empty() {
        assert!(validate_subkey("", "root").is_err());
        assert!(validate_subkey(r"\Software", "root").is_err());
        assert!(validate_subkey(r"Software\", "root").is_err());
        assert!(validate_subkey(r"Software\..\System", "root").is_err());
        assert!(validate_subkey(r"Software\HelixTest", "root").is_ok());
        assert!(validate_key_segment(r"foo\bar", "key").is_err());
        assert!(validate_key_segment("HelixBrowser", "key").is_ok());
    }
}
