//! Honest non-Windows fallback reporting OS sandbox controls unavailable on this target.

#![cfg(not(windows))]

use crate::config::{
    ProcessMemorySnapshot, ProcessMitigationReport, SandboxConfig, SandboxEnforcementReport,
};

/// Placeholder Job Object handle on non-Windows hosts.
pub struct WindowsJobObject {
    /// Honest enforcement report showing OS sandbox inactive on non-Windows targets.
    pub report: SandboxEnforcementReport,
}

impl WindowsJobObject {
    /// Returns an inactive placeholder report.
    ///
    /// # Errors
    /// Never fails on non-Windows.
    pub fn create(_cfg: &SandboxConfig) -> Result<Self, String> {
        Ok(Self {
            report: SandboxEnforcementReport {
                summary: String::from("windows-sandbox-unavailable-on-this-os"),
                ..SandboxEnforcementReport::default()
            },
        })
    }

    /// No-op on non-Windows hosts.
    ///
    /// # Errors
    /// Never fails.
    pub fn assign_child(&self, _child: &std::process::Child) -> Result<(), String> {
        Ok(())
    }
}

/// No-op on non-Windows hosts.
pub fn apply_renderer_self_hardening() -> ProcessMitigationReport {
    ProcessMitigationReport::default()
}

/// Returns `None` on non-Windows hosts.
pub fn query_current_process_memory() -> Option<ProcessMemorySnapshot> {
    None
}

/// Returns `None` on non-Windows hosts.
pub fn query_child_process_memory(_child: &std::process::Child) -> Option<ProcessMemorySnapshot> {
    None
}

/// Returns current OS process ID via `std::process::id`.
pub fn current_pid() -> u32 {
    std::process::id()
}

/// Returns empty child PID list on non-Windows hosts.
pub fn enumerate_child_pids(_parent_pid: u32) -> Vec<u32> {
    Vec::new()
}

/// Returns default mouse-wheel scroll lines (`3`) on non-Windows hosts.
pub fn query_wheel_scroll_lines() -> u32 {
    3
}

/// Returns `None` on non-Windows hosts.
pub fn query_process_memory_detailed(_pid: u32) -> Option<crate::config::DetailedProcessMemory> {
    None
}

/// No-op on non-Windows hosts.
pub fn terminate_process_if_alive(_pid: u32, _exit_code: u32) -> bool {
    false
}

/// No-op on non-Windows hosts.
pub fn attach_parent_console_if_needed() -> bool {
    true
}

/// Unavailable on non-Windows hosts.
pub fn open_file_picker_dialog(
    _title: &str,
    _filters: &[(String, String)],
    _multiple: bool,
) -> Option<Vec<std::path::PathBuf>> {
    None
}

/// Unavailable on non-Windows hosts.
pub fn save_file_dialog(
    _title: &str,
    _suggested_name: &str,
    _default_ext: Option<&str>,
    _filters: &[(String, String)],
) -> Option<std::path::PathBuf> {
    None
}
