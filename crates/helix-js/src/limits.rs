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
    /// Hard maximum recursive DOM mutation depth. Default: `64`.
    pub max_dom_mutation_depth: usize,
    /// Hard maximum total event listeners registered per document. Default: `4_096`.
    pub max_event_listeners: usize,
    /// Hard maximum nested `dispatchEvent` depth. Default: `32`.
    pub max_event_dispatch_depth: usize,
    /// Hard maximum pending timers (`setTimeout` / `setInterval`) per document. Default: `1_024`.
    pub max_pending_timers: usize,
    /// Hard maximum queued `MutationRecord` entries per document. Default: `10_000`.
    pub max_mutation_records: usize,
    /// Hard maximum JS `fetch()` requests initiated per document. Default: `128`.
    pub max_fetch_requests: usize,
    /// Hard maximum nested `document.write()` re-entrancy depth. Default: `16`.
    pub max_document_write_depth: usize,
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
            max_dom_mutation_depth: 64,
            max_event_listeners: 4_096,
            max_event_dispatch_depth: 32,
            max_pending_timers: 1_024,
            max_mutation_records: 10_000,
            max_fetch_requests: 128,
            max_document_write_depth: 16,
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

    /// Validates DOM mutation depth against `max_dom_mutation_depth`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_dom_mutation_depth(&self, depth: usize) -> Result<(), JsError> {
        if depth > self.max_dom_mutation_depth {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "DOM mutation depth {depth} exceeds max_dom_mutation_depth ({})",
                    self.max_dom_mutation_depth
                ),
            ));
        }
        Ok(())
    }

    /// Validates total event listener count against `max_event_listeners`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_event_listeners(&self, count: usize) -> Result<(), JsError> {
        if count > self.max_event_listeners {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "event listeners {count} exceeds max_event_listeners ({})",
                    self.max_event_listeners
                ),
            ));
        }
        Ok(())
    }

    /// Validates nested `dispatchEvent` depth against `max_event_dispatch_depth`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_event_dispatch_depth(&self, depth: usize) -> Result<(), JsError> {
        if depth > self.max_event_dispatch_depth {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "event dispatch depth {depth} exceeds max_event_dispatch_depth ({})",
                    self.max_event_dispatch_depth
                ),
            ));
        }
        Ok(())
    }

    /// Validates pending timer count against `max_pending_timers`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_pending_timers(&self, count: usize) -> Result<(), JsError> {
        if count > self.max_pending_timers {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "pending timers {count} exceeds max_pending_timers ({})",
                    self.max_pending_timers
                ),
            ));
        }
        Ok(())
    }

    /// Validates queued mutation records count against `max_mutation_records`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_mutation_records(&self, count: usize) -> Result<(), JsError> {
        if count > self.max_mutation_records {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "mutation records {count} exceeds max_mutation_records ({})",
                    self.max_mutation_records
                ),
            ));
        }
        Ok(())
    }

    /// Validates document `fetch()` count against `max_fetch_requests`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_fetch_requests(&self, count: usize) -> Result<(), JsError> {
        if count > self.max_fetch_requests {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "fetch requests {count} exceeds max_fetch_requests ({})",
                    self.max_fetch_requests
                ),
            ));
        }
        Ok(())
    }

    /// Validates `document.write()` nesting depth against `max_document_write_depth`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::LimitExceeded`] when exceeded.
    pub fn check_document_write_depth(&self, depth: usize) -> Result<(), JsError> {
        if depth > self.max_document_write_depth {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!(
                    "document.write depth {depth} exceeds max_document_write_depth ({})",
                    self.max_document_write_depth
                ),
            ));
        }
        Ok(())
    }
}
