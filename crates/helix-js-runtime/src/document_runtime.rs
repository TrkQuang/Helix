//! Per-document JavaScript runtime bound 1-to-1 to a browser `DocumentSession`.

use helix_core::SecurityOrigin;
use helix_dom::DocumentId;
use helix_js::{
    JsCancelHandle, JsExecutionStats, JsMemoryUsage, JsRealm, JsRuntimeLimits, JsValue, ScriptKind,
};
use helix_js_bindings::{
    ConsoleBuffer, ConsoleEntry, HostEnvironmentInstaller, HostObjectRegistry, MinimalHostEnv,
};
use helix_network::CancellationToken;

use crate::diagnostics::{JsDiagnostic, JsDiagnosticKind};
use crate::microtask::MicrotaskScheduler;
use crate::script_loader::DiscoveredScript;

/// Owns the isolated JS realm, host handles, console buffer, microtask scheduler, and diagnostics
/// for a single navigated document.
pub struct DocumentJsRuntime {
    /// Navigation session ID this realm belongs to.
    pub nav_id: u64,
    /// Optional parsed DOM document ID.
    pub document_id: Option<DocumentId>,
    /// Document security origin.
    pub origin: SecurityOrigin,
    cancel_token: CancellationToken,
    realm: JsRealm,
    handles: HostObjectRegistry,
    console: ConsoleBuffer,
    microtasks: MicrotaskScheduler,
    diagnostics: Vec<JsDiagnostic>,
    max_output_bytes: usize,
    disposed: bool,
}

impl DocumentJsRuntime {
    /// Creates a new isolated runtime for a document session and installs [`MinimalHostEnv`].
    ///
    /// # Errors
    /// Returns [`JsDiagnostic`] if VM initialization or minimal host setup fails.
    pub fn new(
        nav_id: u64,
        document_id: Option<DocumentId>,
        origin: SecurityOrigin,
        cancel_token: CancellationToken,
        limits: JsRuntimeLimits,
    ) -> Result<Self, JsDiagnostic> {
        Self::with_installer(
            nav_id,
            document_id,
            origin,
            cancel_token,
            limits,
            &MinimalHostEnv,
        )
    }

    /// Creates a new isolated runtime and installs a custom [`HostEnvironmentInstaller`]
    /// (extension point for Phase 10 DOM & Web APIs).
    ///
    /// # Errors
    /// Returns [`JsDiagnostic`] if VM initialization or installer fails.
    pub fn with_installer(
        nav_id: u64,
        document_id: Option<DocumentId>,
        origin: SecurityOrigin,
        cancel_token: CancellationToken,
        limits: JsRuntimeLimits,
        installer: &dyn HostEnvironmentInstaller,
    ) -> Result<Self, JsDiagnostic> {
        let realm = JsRealm::new(limits).map_err(|e| JsDiagnostic::from_js_error(&e, "init"))?;
        let mut handles = HostObjectRegistry::new(limits.max_host_handles);
        let console = ConsoleBuffer::new(limits.max_output_bytes);
        installer
            .install(&realm, &mut handles, &console)
            .map_err(|e| JsDiagnostic::from_js_error(&e, "host-init"))?;

        Ok(Self {
            nav_id,
            document_id,
            origin,
            cancel_token,
            realm,
            handles,
            console,
            microtasks: MicrotaskScheduler::new(limits.max_microtask_queue_size),
            diagnostics: Vec::new(),
            max_output_bytes: limits.max_output_bytes,
            disposed: false,
        })
    }

    /// Returns a thread-safe cancel handle wired into the VM interrupt handler.
    pub fn cancel_handle(&self) -> JsCancelHandle {
        self.realm.cancel_handle()
    }

    /// Evaluates a classic JavaScript snippet and immediately performs a microtask checkpoint.
    ///
    /// # Errors
    /// Returns [`JsDiagnostic`] on syntax, runtime, timeout, cancel, or limit failure.
    pub fn eval_script(&mut self, source: &str, label: &str) -> Result<JsValue, JsDiagnostic> {
        if self.disposed || self.cancel_token.is_cancelled() {
            self.realm.cancel_handle().cancel();
            let d = JsDiagnostic::new(
                JsDiagnosticKind::Cancelled,
                "navigation cancelled or runtime disposed",
            )
            .with_source(label);
            self.push_diagnostic(d.clone());
            return Err(d);
        }
        let result = self.realm.eval_script(source, label, ScriptKind::Classic);
        let diag = match result {
            Ok(val) => {
                self.perform_microtask_checkpoint();
                return Ok(val);
            }
            Err(err) => {
                let d = JsDiagnostic::from_js_error(&err, label);
                self.push_diagnostic(d.clone());
                d
            }
        };
        // Still report any unhandled rejections triggered before the throw.
        self.perform_microtask_checkpoint();
        Err(diag)
    }

    /// Executes an inline classic `<script>` element.
    ///
    /// # Errors
    /// Returns [`JsDiagnostic`] on failure.
    pub fn execute_inline_classic(
        &mut self,
        script: &DiscoveredScript,
    ) -> Result<JsValue, JsDiagnostic> {
        self.eval_script(&script.inline_source, &script.label)
    }

    /// Executes an external classic `<script src="...">` payload on the main thread.
    ///
    /// # Errors
    /// Returns [`JsDiagnostic`] on failure.
    pub fn execute_external_classic(
        &mut self,
        source: &str,
        url_label: &str,
    ) -> Result<JsValue, JsDiagnostic> {
        self.eval_script(source, url_label)
    }

    /// Records a `<script type="module">` honestly without running it as a classic script.
    pub fn handle_module_script(&mut self, script: &DiscoveredScript) {
        self.push_diagnostic(
            JsDiagnostic::new(
                JsDiagnosticKind::UnsupportedFeature,
                "ECMAScript module loader is not yet implemented in Phase 9; module script was not executed as classic",
            )
            .with_source(script.label.clone()),
        );
    }

    /// Records an external script loading/network error diagnostic.
    pub fn record_network_error(&mut self, url_label: &str, message: impl Into<String>) {
        self.push_diagnostic(
            JsDiagnostic::new(JsDiagnosticKind::NetworkError, message).with_source(url_label),
        );
    }

    /// Records a custom diagnostic (bounded by `max_output_bytes`).
    pub fn push_diagnostic(&mut self, diag: JsDiagnostic) {
        let max_entries = (self.max_output_bytes / 128).clamp(32, 4_096);
        if self.diagnostics.len() < max_entries {
            self.diagnostics.push(diag);
        }
    }

    /// Runs a bounded Promise microtask checkpoint on the main runtime thread.
    pub fn perform_microtask_checkpoint(&mut self) -> usize {
        if self.disposed {
            return 0;
        }
        let (executed, diags) = self
            .microtasks
            .perform_checkpoint(&mut self.realm, &self.cancel_token);
        for d in diags {
            self.push_diagnostic(d);
        }
        executed
    }

    /// Returns captured console entries (`console.{log,info,warn,error,debug}`).
    pub fn console_entries(&self) -> Vec<ConsoleEntry> {
        self.console.entries()
    }

    /// Returns captured categorized diagnostics.
    pub fn diagnostics(&self) -> &[JsDiagnostic] {
        &self.diagnostics
    }

    /// Returns cumulative VM execution stats.
    pub fn stats(&self) -> JsExecutionStats {
        self.realm.stats()
    }

    /// Returns exact JS VM allocator memory usage (distinct from native Rust heap).
    pub fn memory_usage(&self) -> JsMemoryUsage {
        self.realm.memory_usage()
    }

    /// Triggers manual cycle-collecting GC on the JS VM.
    pub fn run_gc(&self) {
        self.realm.run_gc();
    }

    /// Returns a reference to the per-document [`HostObjectRegistry`].
    pub const fn handles(&self) -> &HostObjectRegistry {
        &self.handles
    }

    /// Returns a mutable reference to the per-document [`HostObjectRegistry`].
    pub fn handles_mut(&mut self) -> &mut HostObjectRegistry {
        &mut self.handles
    }

    /// Cancels execution, invalidates all host handles, and tears down the JS realm safely.
    pub fn dispose(&mut self) {
        if self.disposed {
            return;
        }
        self.disposed = true;
        self.handles.dispose_all();
        self.realm.dispose();
    }

    /// Returns `true` after [`Self::dispose`] has completed.
    pub const fn is_disposed(&self) -> bool {
        self.disposed
    }
}

impl Drop for DocumentJsRuntime {
    fn drop(&mut self) {
        self.dispose();
    }
}
