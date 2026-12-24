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

/// Detailed OS-level process memory, handle, thread, and CPU metrics (Windows `PROCESS_MEMORY_COUNTERS_EX2`).
///
/// Clearly separates unshared committed/resident memory (`private_bytes`, `working_set_private_bytes`)
/// from shared executable/DLL/section pages (`working_set_shared_bytes`, `shared_commit_bytes`)
/// so multi-process totals do not double-count shared pages as physical RAM consumption.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DetailedProcessMemory {
    /// OS process identifier.
    pub pid: u32,
    /// Unshared committed private charge (`PrivateUsage` / `PagefileUsage`).
    pub private_bytes: u64,
    /// Total resident working set including shared pages (`WorkingSetSize`).
    pub working_set_bytes: u64,
    /// Unshared resident working set (`PrivateWorkingSetSize` on Win11 `EX2`).
    pub working_set_private_bytes: u64,
    /// Shared resident working set (`WorkingSetSize - PrivateWorkingSetSize`).
    pub working_set_shared_bytes: u64,
    /// Peak resident working set (`PeakWorkingSetSize`).
    pub peak_working_set_bytes: u64,
    /// Total commit charge (`PagefileUsage`).
    pub commit_size_bytes: u64,
    /// Shared commit usage (`SharedCommitUsage` on Win11 `EX2`).
    pub shared_commit_bytes: u64,
    /// Open kernel handle count (`GetProcessHandleCount`).
    pub handle_count: u32,
    /// Active OS thread count (from `TH32CS_SNAPPROCESS`).
    pub thread_count: u32,
    /// Cumulative user-mode CPU time in milliseconds (`GetProcessTimes`).
    pub cpu_user_ms: u64,
    /// Cumulative kernel-mode CPU time in milliseconds (`GetProcessTimes`).
    pub cpu_kernel_ms: u64,
    /// True when `PROCESS_MEMORY_COUNTERS_EX2` populated exact kernel `PrivateWorkingSetSize`.
    pub exact_private_ws: bool,
}
