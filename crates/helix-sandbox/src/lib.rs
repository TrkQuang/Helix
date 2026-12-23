//! OS-level sandbox enforcement and brokered out-of-process renderer host for Helix Engine.
//!
//! This is the **only** crate in the workspace permitted audited `unsafe` Win32 FFI
//! (`unsafe_code = "deny"`, ADR-0040). All 18 other crates enforce `#![forbid(unsafe_code)]`.

pub mod config;
pub mod host;

#[cfg(not(windows))]
mod fallback;
#[cfg(windows)]
mod windows_sandbox;

#[cfg(not(windows))]
pub use fallback::{
    apply_renderer_self_hardening, current_pid, query_child_process_memory,
    query_current_process_memory, WindowsJobObject,
};
#[cfg(windows)]
pub use windows_sandbox::{
    apply_renderer_self_hardening, current_pid, probe_restricted_token, query_child_process_memory,
    query_current_process_memory, WindowsJobObject,
};

pub use config::{
    ProcessMemorySnapshot, ProcessMitigationReport, SandboxConfig, SandboxEnforcementReport,
};
pub use host::RendererProcessHost;
