//! Sandbox configuration, truthful enforcement report, and process memory snapshot types.

use helix_ipc::IpcLimits;
use helix_security::RendererCapabilities;

/// Policy knobs applied when spawning a sandboxed renderer worker process.
#[derive(Clone, Debug)]
pub struct SandboxConfig {
    /// Hard OS commit memory limit in bytes assigned to the Windows Job Object.
    pub max_memory_bytes: usize,
    /// Block child process creation via Job `ActiveProcessLimit = 1` and mitigation policy.
    pub deny_child_processes: bool,
    /// Apply Windows `JOBOBJECT_BASIC_UI_RESTRICTIONS` (clipboard/handles/desktop/display).
    pub apply_ui_restrictions: bool,
    /// Kill worker automatically if the Broker process closes or crashes.
    pub kill_on_job_close: bool,
    /// IPC frame limits.
    pub ipc_limits: IpcLimits,
    /// Capability profile enforced by the broker for this worker.
    pub capabilities: RendererCapabilities,
}

impl SandboxConfig {
    /// Default hardened configuration for an untrusted web renderer worker.
    pub fn web_renderer(capabilities: RendererCapabilities) -> Self {
        Self {
            max_memory_bytes: capabilities.max_renderer_memory_bytes,
            deny_child_processes: true,
            apply_ui_restrictions: true,
            kill_on_job_close: true,
            ipc_limits: IpcLimits::default(),
            capabilities,
        }
    }
}

/// Honest, OS-verified report describing which sandbox controls actually succeeded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct SandboxEnforcementReport {
    /// Windows Job Object created and worker assigned.
    pub job_object_active: bool,
    /// OS process commit memory ceiling applied via Job Object.
    pub memory_limit_enforced: bool,
    /// Child process creation blocked via Job `ActiveProcessLimit = 1`.
    pub child_process_blocked: bool,
    /// Windows basic UI restrictions applied via Job Object.
    pub ui_restrictions_enforced: bool,
    /// Restricted token creation probe succeeded (`DISABLE_MAX_PRIVILEGE`).
    pub restricted_token_probed: bool,
    /// Windows `SetProcessMitigationPolicy` applied (self-hardening in worker).
    pub process_mitigations_applied: bool,
    /// Honest flag: full Windows `AppContainer` profile is NOT provisioned in Phase 11.
    pub appcontainer_active: bool,
    /// Explanation of active vs deferred OS controls.
    pub summary: String,
}

/// Results reported by [`crate::apply_renderer_self_hardening`] inside the child worker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessMitigationReport {
    /// `ProcessStrictHandleCheckPolicy` applied.
    pub strict_handle_check: bool,
    /// `ProcessChildProcessPolicy` (`NoChildProcessCreation`) applied.
    pub no_child_process: bool,
}

impl ProcessMitigationReport {
    /// Short human-readable label for IPC `Ready` handshake.
    pub fn label(&self) -> String {
        match (self.strict_handle_check, self.no_child_process) {
            (true, true) => String::from("win-job+strict-handles+no-child"),
            (true, false) => String::from("win-job+strict-handles"),
            (false, true) => String::from("win-job+no-child"),
            (false, false) => String::from("win-job-only-or-non-windows"),
        }
    }
}

/// Process memory snapshot retrieved from the OS (`GetProcessMemoryInfo` on Windows).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessMemorySnapshot {
    /// Current resident working set in bytes.
    pub working_set_bytes: usize,
    /// Peak working set in bytes.
    pub peak_working_set_bytes: usize,
    /// Committed private/pagefile usage in bytes.
    pub pagefile_usage_bytes: usize,
}
