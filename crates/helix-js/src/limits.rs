//! Resource limits and enforcement classification for JavaScript execution.

use crate::error::{JsError, JsErrorKind};

/// Enforcement strength of a runtime limit.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LimitEnforcement {
    /// Enforced strictly inside the VM allocator, stack check, or host boundary.
    Hard,
    /// Enforced cooperatively at VM interrupt checkpoints or between jobs.
    Soft,
    /// Recorded for diagnostics without blocking execution by itself.
    TelemetryOnly,
}

/// Configurable safety bounds for a single [`crate::JsRealm`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct JsRuntimeLimits {
    /// Hard JS heap memory cap enforced by QuickJS-NG (`set_memory_limit`). Default: `16 MiB`.
    pub max_heap_bytes: usize,
    /// Soft wall-clock execution duration per script or microtask checkpoint (ms). Default: `500`.
    pub max_execution_ms: u64,
    /// Hard maximum source size accepted for a single script (bytes). Default: `4 MiB`.
    pub max_script_bytes: usize,
    /// Hard maximum JS call-stack size enforced by QuickJS-NG (`set_max_stack_size`). Default: `512 KiB`.
    pub max_stack_bytes: usize,
    /// Hard maximum pending Promise jobs retained in tracking buffers. Default: `4_096`.
    pub max_pending_jobs: usize,
    /// Soft maximum microtask iterations / Promise jobs executed in one checkpoint. Default: `10_000`.
    pub max_microtask_queue_size: usize,
    /// Hard maximum live generational host-object handles per document. Default: `8_192`.
    pub max_host_handles: usize,
    /// Hard maximum `<script>` elements executed per document. Default: `64`.
    pub max_scripts_per_document: usize,
    /// Hard maximum nested host → JS → host re-entrant calls. Default: `16`.
    pub max_execution_nesting: usize,
    /// Hard maximum console / diagnostic output bytes retained per document. Default: `256 KiB`.
    pub max_output_bytes: usize,
}

impl Default for JsRuntimeLimits {
    fn default() -> Self {
        Self {
            max_heap_bytes: 16 * 1024 * 1024,
            max_execution_ms: 500,
            max_script_bytes: 4 * 1024 * 1024,
            max_stack_bytes: 512 * 1024,
            max_pending_jobs: 4_096,
            max_microtask_queue_size: 10_000,
            max_host_handles: 8_192,
            max_scripts_per_document: 64,
            max_execution_nesting: 16,
            max_output_bytes: 256 * 1024,
        }
    }
}

impl JsRuntimeLimits {
    /// Documents whether a named limit is hard, soft, or telemetry.
    pub fn enforcement_for(name: &str) -> LimitEnforcement {
        match name {
            "max_execution_ms" | "max_microtask_queue_size" => LimitEnforcement::Soft,
            "memory_usage" => LimitEnforcement::TelemetryOnly,
            _ => LimitEnforcement::Hard,
        }
    }

    /// Validates script byte length against `max_script_bytes`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_script_bytes(&self, bytes: usize) -> Result<(), JsError> {
        if bytes > self.max_script_bytes {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "script size {bytes} bytes exceeds max_script_bytes ({})",
                    self.max_script_bytes
                ),
            ));
        }
        Ok(())
    }

    /// Validates re-entrant JS execution nesting depth.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_nesting(&self, next_depth: usize) -> Result<(), JsError> {
        if next_depth > self.max_execution_nesting {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "execution nesting {next_depth} exceeds max_execution_nesting ({})",
                    self.max_execution_nesting
                ),
            ));
        }
        Ok(())
    }

    /// Validates pending job count against `max_pending_jobs`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_pending_jobs(&self, count: usize) -> Result<(), JsError> {
        if count > self.max_pending_jobs {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "pending jobs {count} exceeds max_pending_jobs ({})",
                    self.max_pending_jobs
                ),
            ));
        }
        Ok(())
    }
}
