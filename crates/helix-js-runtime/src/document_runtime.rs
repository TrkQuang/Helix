//! Per-document JavaScript runtime bound 1-to-1 to a browser `DocumentSession`.

use std::cell::RefCell;
use std::rc::Rc;

use helix_core::SecurityOrigin;
use helix_css::Stylesheet;
use helix_dom::{Document, DocumentId};
use helix_js::{
    JsCancelHandle, JsExecutionStats, JsMemoryUsage, JsRealm, JsRuntimeLimits, JsValue, ScriptKind,
};
use helix_js_bindings::{
    install_console, ConsoleBuffer, ConsoleEntry, HostEnvironmentInstaller, HostObjectRegistry,
    MinimalHostEnv,
};
use helix_network::{CancellationToken, HelixUrl};

use crate::cssom_bindings::build_cssom_bridge_fns;
use crate::diagnostics::{JsDiagnostic, JsDiagnosticKind};
use crate::dom_bindings::build_dom_bridge_fns;
use crate::dom_host::{
    DomHostState, DomInvalidationFlags, PendingNavigationCommand, SharedDomHost,
};
use crate::event_bindings::{build_event_bridge_fns, NativeEventInit};
use crate::fetch_bindings::{build_fetch_bridge_fns, JsFetchOutcome, PendingJsFetch};
use crate::microtask::MicrotaskScheduler;
use crate::mutation_observer::{build_mutation_observer_bridge_fns, records_to_js};
use crate::script_loader::DiscoveredScript;
use crate::selector_bridge::build_selector_bridge_fns;
use crate::timers::build_timer_bridge_fns;
use crate::window_bindings::build_window_bridge_fns;

const WEB_BOOTSTRAP_JS: &str = include_str!("web_bootstrap.js");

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
    dom_host: Option<SharedDomHost>,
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

    /// Creates a new isolated runtime backed by a live shared `helix_dom::Document`
    /// and installs the Phase 10 Web IDL DOM environment (`Node`, `Element`, `Document`, etc.).
    ///
    /// # Errors
    /// Returns [`JsDiagnostic`] if VM or DOM bootstrap initialization fails.
    pub fn with_document(
        nav_id: u64,
        doc: Rc<RefCell<Document>>,
        doc_url: HelixUrl,
        origin: SecurityOrigin,
        cancel_token: CancellationToken,
        limits: JsRuntimeLimits,
    ) -> Result<Self, JsDiagnostic> {
        let doc_id = doc.borrow().id();
        let mut realm =
            JsRealm::new(limits).map_err(|e| JsDiagnostic::from_js_error(&e, "init"))?;
        let handles = HostObjectRegistry::new(limits.max_host_handles);
        let console = ConsoleBuffer::new(limits.max_output_bytes);
        install_console(&realm, &console)
            .map_err(|e| JsDiagnostic::from_js_error(&e, "console-init"))?;
        realm
            .set_global_property("__helix_version__", &JsValue::String(String::from("0.1.0")))
            .map_err(|e| JsDiagnostic::from_js_error(&e, "version-init"))?;

        let dom_host = Rc::new(RefCell::new(DomHostState::new(
            doc,
            doc_url,
            origin.clone(),
            limits,
        )));
        let mut bridge_fns = build_dom_bridge_fns(&dom_host);
        bridge_fns.extend(build_selector_bridge_fns(&dom_host));
        bridge_fns.extend(build_event_bridge_fns(&dom_host));
        bridge_fns.extend(build_window_bridge_fns(&dom_host));
        bridge_fns.extend(build_cssom_bridge_fns(&dom_host));
        bridge_fns.extend(build_timer_bridge_fns(&dom_host));
        bridge_fns.extend(build_mutation_observer_bridge_fns(&dom_host));
        bridge_fns.extend(build_fetch_bridge_fns(&dom_host));
        realm
            .install_host_bootstrap(WEB_BOOTSTRAP_JS, bridge_fns)
            .map_err(|e| JsDiagnostic::from_js_error(&e, "web-bootstrap"))?;

        Ok(Self {
            nav_id,
            document_id: Some(doc_id),
            origin,
            cancel_token,
            realm,
            handles,
            dom_host: Some(dom_host),
            console,
            microtasks: MicrotaskScheduler::new(limits.max_microtask_queue_size),
            diagnostics: Vec::new(),
            max_output_bytes: limits.max_output_bytes,
            disposed: false,
        })
    }

    /// Creates a new isolated runtime and installs a custom [`HostEnvironmentInstaller`].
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
            dom_host: None,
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

    /// Runs a bounded Promise microtask checkpoint + `MutationObserver` delivery on the main thread.
    pub fn perform_microtask_checkpoint(&mut self) -> usize {
        if self.disposed {
            return 0;
        }
        let mut total = 0_usize;
        for _ in 0..64 {
            let (executed, diags) = self
                .microtasks
                .perform_checkpoint(&mut self.realm, &self.cancel_token);
            total += executed;
            for d in diags {
                self.push_diagnostic(d);
            }
            let pending_obs = {
                let Some(ref host) = self.dom_host else {
                    break;
                };
                if !host.borrow().mutation_observers.has_pending() {
                    break;
                }
                host.borrow_mut().mutation_observers.drain_all_pending()
            };
            let Some(host) = self.dom_host.clone() else {
                break;
            };
            for (obs_id, records) in pending_obs {
                if self.disposed || self.cancel_token.is_cancelled() {
                    break;
                }
                match records_to_js(&host, &records) {
                    Ok(js_records) => {
                        if let Err(err) = self.realm.invoke_hook(
                            "deliverMutations",
                            &[JsValue::String(obs_id.to_string()), js_records],
                        ) {
                            self.push_diagnostic(JsDiagnostic::from_js_error(
                                &err,
                                "mutation-observer",
                            ));
                        }
                        total += 1;
                    }
                    Err(err) => {
                        self.push_diagnostic(JsDiagnostic::from_js_error(
                            &err,
                            "mutation-observer",
                        ));
                    }
                }
            }
        }
        total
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

    /// Returns and clears any navigation command requested via `location.*`.
    pub fn take_pending_navigation(&mut self) -> Option<PendingNavigationCommand> {
        self.dom_host
            .as_ref()
            .and_then(|h| h.borrow_mut().pending_navigation.take())
    }

    /// Drains newly queued JS `fetch()` requests for `BrowserRuntime` to dispatch on worker pool.
    pub fn take_pending_fetches(&mut self) -> Vec<PendingJsFetch> {
        self.dom_host
            .as_ref()
            .map_or_else(Vec::new, |h| h.borrow_mut().fetches.take_pending())
    }

    /// Resolves or rejects a pending JS `fetch()` Promise on the main thread and drains microtasks.
    pub fn complete_fetch(&mut self, fetch_id: u64, outcome: Result<JsFetchOutcome, String>) {
        if self.disposed || self.cancel_token.is_cancelled() {
            return;
        }
        if let Some(ref host) = self.dom_host {
            host.borrow_mut().fetches.finish(fetch_id);
        }
        let res = match outcome {
            Ok(resp) => {
                let hdrs: Vec<JsValue> = resp
                    .headers
                    .into_iter()
                    .map(|(k, v)| JsValue::Array(vec![JsValue::String(k), JsValue::String(v)]))
                    .collect();
                let payload = JsValue::Object(vec![
                    (String::from("url"), JsValue::String(resp.url)),
                    (String::from("status"), JsValue::Int(i32::from(resp.status))),
                    (
                        String::from("statusText"),
                        JsValue::String(resp.status_text),
                    ),
                    (String::from("headers"), JsValue::Array(hdrs)),
                    (String::from("body"), JsValue::Bytes(resp.body)),
                ]);
                self.realm.invoke_hook(
                    "resolveFetch",
                    &[JsValue::String(fetch_id.to_string()), payload],
                )
            }
            Err(msg) => self.realm.invoke_hook(
                "rejectFetch",
                &[JsValue::String(fetch_id.to_string()), JsValue::String(msg)],
            ),
        };
        if let Err(err) = res {
            self.push_diagnostic(JsDiagnostic::from_js_error(
                &err,
                &format!("fetch:{fetch_id}"),
            ));
        }
        self.perform_microtask_checkpoint();
    }

    /// Returns the earliest pending timer deadline for `ControlFlow::WaitUntil`.
    pub fn next_timer_deadline(&self) -> Option<std::time::Instant> {
        if self.disposed || self.cancel_token.is_cancelled() {
            return None;
        }
        self.dom_host
            .as_ref()
            .and_then(|h| h.borrow().timers.next_deadline())
    }

    /// Executes all timers whose deadline `<= now`, running a microtask checkpoint after each task.
    pub fn poll_due_timers(&mut self, now: std::time::Instant) -> usize {
        if self.disposed || self.cancel_token.is_cancelled() {
            return 0;
        }
        let due = {
            let Some(ref host) = self.dom_host else {
                return 0;
            };
            host.borrow_mut().timers.pop_due(now)
        };
        if due.is_empty() {
            return 0;
        }
        let mut ran = 0_usize;
        for timer in due {
            if self.disposed || self.cancel_token.is_cancelled() {
                break;
            }
            if let Some(ref host) = self.dom_host {
                host.borrow_mut().timers.current_nesting = timer.nesting;
            }
            let res = self.realm.invoke_hook(
                "fireTimer",
                &[
                    JsValue::String(timer.id.to_string()),
                    JsValue::Bool(timer.repeat),
                ],
            );
            if let Some(ref host) = self.dom_host {
                host.borrow_mut().timers.current_nesting = 0;
            }
            if let Err(err) = res {
                self.push_diagnostic(JsDiagnostic::from_js_error(
                    &err,
                    &format!("timer:{}", timer.id),
                ));
            }
            self.perform_microtask_checkpoint();
            ran += 1;
        }
        ran
    }

    /// Updates cached parsed author stylesheets used by `window.getComputedStyle`.
    pub fn set_author_stylesheets(&self, sheets: Vec<Stylesheet>) {
        if let Some(ref host) = self.dom_host {
            let mut st = host.borrow_mut();
            st.author_stylesheets = sheets;
            st.computed_cache_dirty = true;
        }
    }

    /// Updates synced viewport metrics `(innerWidth, innerHeight, devicePixelRatio)`.
    pub fn set_viewport_metrics(&self, width: f32, height: f32, dpr: f32) {
        if let Some(ref host) = self.dom_host {
            host.borrow_mut().viewport_metrics = (width, height, dpr);
        }
    }

    /// Returns and clears accumulated rendering invalidation flags emitted by DOM/CSSOM mutations.
    pub fn take_invalidation(&mut self) -> DomInvalidationFlags {
        self.dom_host
            .as_ref()
            .map_or_else(DomInvalidationFlags::default, |h| {
                h.borrow_mut().invalidation.take()
            })
    }

    /// Returns the shared [`SharedDomHost`] if created with [`Self::with_document`].
    pub const fn dom_host(&self) -> Option<&SharedDomHost> {
        self.dom_host.as_ref()
    }

    /// Enables or blocks `eval()` and `new Function()` per the document's active CSP policy.
    pub fn set_csp_eval_allowed(&mut self, allowed: bool) {
        if self.disposed {
            return;
        }
        let _ = self
            .realm
            .invoke_hook("setCspEvalAllowed", &[JsValue::Bool(allowed)]);
    }

    /// Opens or closes the HTML parser insertion point for `document.write()` / `writeln()`.
    pub fn set_parser_insertion_open(&self, open: bool) {
        if let Some(ref host) = self.dom_host {
            host.borrow_mut().parser_insertion_open = open;
        }
    }

    /// Drains HTML chunks emitted via `document.write()` / `writeln()` during the last script run.
    pub fn take_pending_document_writes(&self) -> Vec<String> {
        self.dom_host.as_ref().map_or_else(Vec::new, |h| {
            std::mem::take(&mut h.borrow_mut().pending_doc_writes)
        })
    }

    /// Resets the `document.write()` nesting counter once parsing completes normally.
    pub fn reset_doc_write_depth(&self) {
        if let Some(ref host) = self.dom_host {
            host.borrow_mut().doc_write_depth = 0;
        }
    }

    /// Dispatches a trusted native browser event (`click`, `keydown`, `input`, `load`, etc.)
    /// into JS listeners on `target` (or `window` when `target` is `None`).
    ///
    /// Returns `true` if default action is permitted (`!event.defaultPrevented`).
    /// Listener exceptions are recorded as [`JsDiagnostic`]s and never crash the runtime.
    pub fn dispatch_native_event(
        &mut self,
        target: Option<helix_dom::NodeId>,
        init: &NativeEventInit,
    ) -> bool {
        if self.disposed || self.cancel_token.is_cancelled() {
            return true;
        }
        let Some(ref host) = self.dom_host else {
            return true;
        };
        let target_arg = match target {
            Some(node_id) => match crate::dom_bindings::node_desc_to_js(host, Some(node_id)) {
                Ok(v) => v,
                Err(_) => return true,
            },
            None => JsValue::Object(vec![(String::from("window"), JsValue::Bool(true))]),
        };
        let res = self
            .realm
            .invoke_hook("dispatchNativeEvent", &[target_arg, init.to_js_value()]);
        let allow_default = match res {
            Ok(JsValue::Object(entries)) => {
                if let Some((_, JsValue::Array(errs))) = entries.iter().find(|(k, _)| k == "errors")
                {
                    for e in errs {
                        self.push_diagnostic(
                            JsDiagnostic::new(
                                JsDiagnosticKind::RuntimeException,
                                e.to_diagnostic_string(),
                            )
                            .with_source(format!("event:{}", init.event_type)),
                        );
                    }
                }
                entries
                    .iter()
                    .find(|(k, _)| k == "allowDefault")
                    .is_none_or(|(_, v)| !matches!(v, JsValue::Bool(false)))
            }
            Ok(_) => true,
            Err(err) => {
                self.push_diagnostic(JsDiagnostic::from_js_error(
                    &err,
                    &format!("event:{}", init.event_type),
                ));
                true
            }
        };
        self.perform_microtask_checkpoint();
        allow_default
    }

    /// Invokes a private bootstrap hook (used internally for tests and native events/timers).
    ///
    /// # Errors
    /// Returns [`JsDiagnostic`] on failure.
    pub fn invoke_hook(&mut self, name: &str, args: &[JsValue]) -> Result<JsValue, JsDiagnostic> {
        self.realm
            .invoke_hook(name, args)
            .map_err(|e| JsDiagnostic::from_js_error(&e, name))
    }

    /// Cancels execution, invalidates all host handles, and tears down the JS realm safely.
    pub fn dispose(&mut self) {
        if self.disposed {
            return;
        }
        self.disposed = true;
        if let Some(ref host) = self.dom_host {
            host.borrow_mut().dispose();
        }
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
