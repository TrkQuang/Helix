//! Bounded Promise microtask checkpoint scheduler integrated with the main browser thread.

use helix_js::JsRealm;
use helix_network::CancellationToken;

use crate::diagnostics::{JsDiagnostic, JsDiagnosticKind};

/// Coordinates Promise reaction job draining on the main runtime thread.
///
/// Never spawns a competing event loop and never runs on `helix-network` worker threads.
#[derive(Copy, Clone, Debug)]
pub struct MicrotaskScheduler {
    max_jobs_per_checkpoint: usize,
}

impl MicrotaskScheduler {
    /// Creates a new scheduler capping jobs executed per checkpoint.
    pub fn new(max_jobs_per_checkpoint: usize) -> Self {
        Self {
            max_jobs_per_checkpoint: max_jobs_per_checkpoint.max(1),
        }
    }

    /// Runs a microtask checkpoint on `realm`, stopping cleanly if `cancel` triggers.
    ///
    /// Returns `(jobs_executed, diagnostics)`.
    pub fn perform_checkpoint(
        self,
        realm: &mut JsRealm,
        cancel: &CancellationToken,
    ) -> (usize, Vec<JsDiagnostic>) {
        let mut diagnostics = Vec::new();
        if cancel.is_cancelled() {
            realm.cancel_handle().cancel();
            return (0, diagnostics);
        }
        if realm.is_disposed() {
            return (0, diagnostics);
        }

        let executed = match realm.drain_microtasks(self.max_jobs_per_checkpoint) {
            Ok(n) => n,
            Err(err) => {
                diagnostics.push(JsDiagnostic::from_js_error(&err, "microtask"));
                0
            }
        };

        for reason in realm.take_unhandled_rejections() {
            diagnostics.push(
                JsDiagnostic::new(
                    JsDiagnosticKind::UnhandledRejection,
                    format!("Unhandled Promise rejection: {reason}"),
                )
                .with_source("promise"),
            );
        }

        (executed, diagnostics)
    }
}
