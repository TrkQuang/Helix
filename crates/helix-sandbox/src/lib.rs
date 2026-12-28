//! OS-level sandbox enforcement and brokered out-of-process renderer host for Helix Engine.
//!
//! This is the **only** crate in the workspace permitted audited `unsafe` Win32 FFI
//! (`unsafe_code = "deny"`, ADR-0040). All 18 other crates enforce `#![forbid(unsafe_code)]`.

pub mod appcontainer;
pub mod config;
pub mod dpapi;
pub mod host;
pub mod os_integration;
pub mod single_instance;
pub mod spawner;
pub mod token_inspect;
pub mod uia;

#[cfg(not(windows))]
mod fallback;
#[cfg(windows)]
mod windows_sandbox;

#[cfg(not(windows))]
pub use fallback::{
    apply_renderer_self_hardening, attach_parent_console_if_needed, current_pid,
    enumerate_child_pids, open_file_picker_dialog, query_child_process_memory,
    query_current_process_memory, query_process_memory_detailed, query_wheel_scroll_lines,
    save_file_dialog, terminate_process_if_alive, WindowsJobObject,
};
#[cfg(windows)]
pub use windows_sandbox::{
    apply_renderer_self_hardening, attach_parent_console_if_needed, current_pid,
    enumerate_child_pids, open_file_picker_dialog, probe_restricted_token,
    query_child_process_memory, query_current_process_memory, query_process_memory_detailed,
    query_wheel_scroll_lines, save_file_dialog, terminate_process_if_alive, WindowsJobObject,
};

pub use appcontainer::{
    AppContainerCapability, AppContainerError, AppContainerIdentity, AppContainerProfile,
    AppContainerProfileConfig, DEFAULT_RENDERER_PROFILE_NAME,
};
pub use config::{
    DetailedProcessMemory, ProcessMemorySnapshot, ProcessMitigationReport, SandboxConfig,
    SandboxEnforcementReport,
};
pub use dpapi::{dpapi_protect, dpapi_unprotect, MAX_DPAPI_PAYLOAD_BYTES};
pub use host::RendererProcessHost;
pub use os_integration::{
    create_windows_shortcut, open_windows_default_apps_settings, register_default_browser_hkcu,
    register_default_browser_under, register_taskbar_jump_list, register_uninstall_entry_under,
    set_app_user_model_id, unregister_default_browser_hkcu, unregister_default_browser_under,
    unregister_uninstall_entry_under, HELIX_APP_USER_MODEL_ID,
};
pub use single_instance::{
    forward_to_existing_instance, profile_instance_key, validate_external_open_target,
    ExternalOpenRequest, SingleInstanceServer, MAX_IPC_PAYLOAD_BYTES,
};
pub use spawner::{
    AppContainerProcessSpawner, ContentProcessSpawnRequest, SpawnedSandboxedProcess,
};
pub use token_inspect::{
    inspect_current_process_sandbox, inspect_process_sandbox, ProcessSandboxInspection,
};
pub use uia::{
    notify_win_a11y_event, HelixA11yNode, HelixA11yRole, HelixA11yTree, EVENT_OBJECT_FOCUS,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_STATECHANGE,
};
