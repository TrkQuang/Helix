//! Isolated QuickJS-NG (`rquickjs 0.15`) backend hidden strictly behind [`JsRealm`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rquickjs::function::{MutFn, Rest};
use rquickjs::{
    context::EvalOptions, Array, ArrayBuffer, CatchResultExt, Context, Ctx, Error as QjsError,
    Exception, Function, Object, Persistent, Runtime, Type, Value,
};

use crate::error::{JsError, JsErrorKind};
use crate::limits::JsRuntimeLimits;
use crate::value::{JsExecutionStats, JsHostCallback, JsMemoryUsage, JsValue, ScriptKind};

const MAX_SNAPSHOT_DEPTH: usize = 8;
const MAX_SNAPSHOT_ITEMS: usize = 64;

/// Shared atomic interrupt state read inside QuickJS-NG's periodic interrupt callback.
#[derive(Clone)]
pub struct JsCancelHandle {
    cancelled: Arc<AtomicBool>,
    deadline_ns: Arc<AtomicU64>,
    timed_out: Arc<AtomicBool>,
    epoch: Instant,
}

impl JsCancelHandle {
    fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            deadline_ns: Arc::new(AtomicU64::new(0)),
            timed_out: Arc::new(AtomicBool::new(false)),
            epoch: Instant::now(),
        }
    }

    /// Signals cancellation immediately (thread-safe; aborts running VM loops).
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Returns `true` if cancellation was signaled.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Resets cancellation state (internal use only when disposing/testing).
    fn set_deadline(&self, timeout_ms: u64) {
        self.timed_out.store(false, Ordering::Release);
        if timeout_ms == 0 {
            self.deadline_ns.store(0, Ordering::Release);
            return;
        }
        let now_ns = u64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let budget_ns = timeout_ms.saturating_mul(1_000_000);
        let dl = now_ns.saturating_add(budget_ns).max(1);
        self.deadline_ns.store(dl, Ordering::Release);
    }

    fn clear_deadline(&self) {
        self.deadline_ns.store(0, Ordering::Release);
    }

    fn took_timeout(&self) -> bool {
        self.timed_out.load(Ordering::Acquire)
    }
}

/// Isolated ECMAScript execution realm wrapping a QuickJS-NG `Runtime` + `Context`.
///
/// Zero `rquickjs` types escape this module's public API.
pub struct JsRealm {
    runtime: Option<Runtime>,
    context: Option<Context>,
    /// Private bootstrap hooks object; MUST be dropped BEFORE `context` and `runtime`!
    hooks: Option<Persistent<Object<'static>>>,
    limits: JsRuntimeLimits,
    cancel: JsCancelHandle,
    unhandled_rejections: Rc<RefCell<Vec<String>>>,
    stats: Rc<RefCell<JsExecutionStats>>,
    nesting_depth: Cell<usize>,
    disposed: bool,
}

impl JsRealm {
    /// Creates a new isolated JavaScript realm configured with `limits`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::EngineError`] if QuickJS-NG initialization fails.
    pub fn new(limits: JsRuntimeLimits) -> Result<Self, JsError> {
        let runtime = Runtime::new()
            .map_err(|e| JsError::new(JsErrorKind::EngineError, format!("runtime init: {e}")))?;
        runtime.set_memory_limit(limits.max_heap_bytes);
        runtime.set_max_stack_size(limits.max_stack_bytes);

        let cancel = JsCancelHandle::new();
        let cb_cancelled = Arc::clone(&cancel.cancelled);
        let cb_deadline = Arc::clone(&cancel.deadline_ns);
        let cb_timed_out = Arc::clone(&cancel.timed_out);
        let cb_epoch = cancel.epoch;
        runtime.set_interrupt_handler(Some(Box::new(move || {
            if cb_cancelled.load(Ordering::Acquire) {
                return true;
            }
            let dl = cb_deadline.load(Ordering::Acquire);
            if dl > 0 {
                let now_ns = u64::try_from(cb_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
                if now_ns >= dl {
                    cb_timed_out.store(true, Ordering::Release);
                    return true;
                }
            }
            false
        })));

        let unhandled_rejections: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let rej_buf = Rc::clone(&unhandled_rejections);
        let max_pending = limits.max_pending_jobs;
        runtime.set_host_promise_rejection_tracker(Some(Box::new(
            move |ctx, _promise, reason, is_handled| {
                if is_handled {
                    return;
                }
                let msg = format_qjs_value_safe(&ctx, &reason, 4, 256);
                let mut guard = rej_buf.borrow_mut();
                if guard.len() < max_pending {
                    guard.push(msg);
                }
            },
        )));

        let context = Context::full(&runtime)
            .map_err(|e| JsError::new(JsErrorKind::EngineError, format!("context init: {e}")))?;

        Ok(Self {
            runtime: Some(runtime),
            context: Some(context),
            hooks: None,
            limits,
            cancel,
            unhandled_rejections,
            stats: Rc::new(RefCell::new(JsExecutionStats::default())),
            nesting_depth: Cell::new(0),
            disposed: false,
        })
    }

    /// Returns a thread-safe cancellation handle tied to this realm's interrupt callback.
    pub fn cancel_handle(&self) -> JsCancelHandle {
        self.cancel.clone()
    }

    /// Returns the active [`JsRuntimeLimits`].
    pub const fn limits(&self) -> JsRuntimeLimits {
        self.limits
    }

    /// Returns `true` if [`Self::dispose`] has already been called.
    pub const fn is_disposed(&self) -> bool {
        self.disposed
    }

    /// Returns cumulative execution statistics.
    pub fn stats(&self) -> JsExecutionStats {
        *self.stats.borrow()
    }

    /// Returns exact JS VM allocator memory usage, or zeroed metrics if disposed.
    pub fn memory_usage(&self) -> JsMemoryUsage {
        let Some(ref rt) = self.runtime else {
            return JsMemoryUsage::default();
        };
        let m = rt.memory_usage();
        JsMemoryUsage {
            malloc_size: m.malloc_size,
            malloc_limit: m.malloc_limit,
            memory_used_size: m.memory_used_size,
            malloc_count: m.malloc_count,
            obj_count: m.obj_count,
            str_count: m.str_count,
            atom_count: m.atom_count,
            js_func_count: m.js_func_count,
            array_count: m.array_count,
        }
    }

    /// Triggers QuickJS-NG's cycle-collecting garbage collector manually.
    pub fn run_gc(&self) {
        if let Some(ref rt) = self.runtime {
            rt.run_gc();
        }
    }

    /// Returns `true` when `WeakRef` and `FinalizationRegistry` are available in this realm.
    pub fn supports_weak_ref(&self) -> bool {
        let Ok(ctx) = self.alive_context() else {
            return false;
        };
        ctx.with(|c| {
            c.eval::<bool, _>(
                "typeof WeakRef === 'function' && typeof FinalizationRegistry === 'function'",
            )
            .unwrap_or(false)
        })
    }

    /// Installs a private host bootstrap script receiving a private `bridge` object (never exposed
    /// on `globalThis`). The script must return a plain object of hook functions callable via
    /// [`Self::invoke_hook`].
    ///
    /// # Errors
    /// Returns [`JsError`] if the realm is disposed, bridge registration fails, or the bootstrap
    /// throws/returns a non-object.
    pub fn install_host_bootstrap(
        &mut self,
        script: &str,
        bridge_fns: Vec<(String, JsHostCallback)>,
    ) -> Result<(), JsError> {
        self.alive_context()?;
        let stats = Rc::clone(&self.stats);
        let ctx = self.alive_context()?;
        let saved = ctx.with(|c| -> Result<Persistent<Object<'static>>, JsError> {
            let bridge = Object::new(c.clone())
                .map_err(|e| JsError::new(JsErrorKind::EngineError, format!("bridge init: {e}")))?;
            for (name, callback) in bridge_fns {
                let cb = Rc::new(RefCell::new(callback));
                let func =
                    make_host_function(&c, &format!("bridge.{name}"), cb, Rc::clone(&stats))?;
                bridge.set(name.as_str(), func).map_err(|e| {
                    JsError::new(
                        JsErrorKind::EngineError,
                        format!("bridge set '{name}': {e}"),
                    )
                })?;
            }
            let wrapped = format!("(function(__helix_bridge) {{\n{script}\n}})");
            let mut opts = EvalOptions::default();
            opts.global = true;
            opts.strict = false;
            opts.promise = false;
            opts.filename = Some(String::from("helix:web-bootstrap"));
            let factory: Function<'_> = c
                .eval_with_options(wrapped.as_bytes(), opts)
                .catch(&c)
                .map_err(|e| map_caught_error(e, "helix:web-bootstrap", &self.cancel))?;
            let result: Value<'_> = factory
                .call((bridge,))
                .catch(&c)
                .map_err(|e| map_caught_error(e, "helix:web-bootstrap", &self.cancel))?;
            let obj = result.into_object().ok_or_else(|| {
                JsError::new(
                    JsErrorKind::EngineError,
                    "host bootstrap must return a hooks object",
                )
            })?;
            Ok(Persistent::save(&c, obj))
        })?;
        self.hooks = Some(saved);
        Ok(())
    }

    /// Invokes a named hook function returned by [`Self::install_host_bootstrap`] under timeout,
    /// cancellation, and nesting depth checks.
    ///
    /// # Errors
    /// Returns [`JsError`] if disposed, no hooks object or hook exists, or execution fails.
    pub fn invoke_hook(&mut self, hook_name: &str, args: &[JsValue]) -> Result<JsValue, JsError> {
        self.alive_context()?;
        if self.cancel.is_cancelled() {
            return Err(JsError::new(JsErrorKind::Cancelled, "realm cancelled"));
        }
        let Some(ref persistent_hooks) = self.hooks else {
            return Err(JsError::new(
                JsErrorKind::EngineError,
                "host bootstrap hooks are not installed",
            ));
        };
        let next_depth = self.nesting_depth.get().saturating_add(1);
        self.limits.check_nesting(next_depth)?;
        self.nesting_depth.set(next_depth);

        let start = Instant::now();
        self.cancel.set_deadline(self.limits.max_execution_ms);
        let ctx = self.alive_context()?;
        let res = ctx.with(|c| {
            let hooks_obj: Object<'_> = persistent_hooks.clone().restore(&c).map_err(|e| {
                JsError::new(JsErrorKind::EngineError, format!("restore hooks: {e}"))
            })?;
            let func: Function<'_> = hooks_obj.get(hook_name).map_err(|_| {
                JsError::new(
                    JsErrorKind::RuntimeException,
                    format!("hook '{hook_name}' is not defined or callable"),
                )
            })?;
            let mut qargs = Vec::with_capacity(args.len());
            for a in args {
                qargs.push(value_to_qjs(&c, a)?);
            }
            let call_res = match qargs.as_slice() {
                [] => func.call::<_, Value<'_>>(()),
                [a0] => func.call::<_, Value<'_>>((a0.clone(),)),
                [a0, a1] => func.call::<_, Value<'_>>((a0.clone(), a1.clone())),
                [a0, a1, a2] => func.call::<_, Value<'_>>((a0.clone(), a1.clone(), a2.clone())),
                rest => func.call::<_, Value<'_>>((Rest(rest.to_vec()),)),
            };
            match call_res.catch(&c) {
                Ok(val) => Ok(snapshot_js_value(&c, &val, 0, &mut Vec::new())),
                Err(err) => Err(map_caught_error(err, hook_name, &self.cancel)),
            }
        });
        self.cancel.clear_deadline();
        self.nesting_depth.set(next_depth.saturating_sub(1));

        let elapsed_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        {
            let mut st = self.stats.borrow_mut();
            st.total_eval_ns = st.total_eval_ns.saturating_add(elapsed_ns);
        }
        res
    }

    /// Returns `true` when at least one ECMAScript Promise job is queued.
    pub fn is_job_pending(&self) -> bool {
        self.runtime.as_ref().is_some_and(Runtime::is_job_pending)
    }

    /// Validates syntax of `source` without executing runtime side effects by wrapping in `new Function` check.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::SyntaxError`] or limit/disposed error.
    pub fn check_syntax(&self, source: &str, filename: &str) -> Result<(), JsError> {
        self.alive_context()?;
        self.limits.check_script_bytes(source.len())?;
        let ctx = self.alive_context()?;
        ctx.with(|c| {
            let escaped = escape_js_template_literal(source);
            let probe = format!("(() => {{ try {{ new Function({escaped}); return null; }} catch (e) {{ return String(e); }} }})()");
            let mut opts = EvalOptions::default();
            opts.global = true;
            opts.strict = false;
            opts.filename = Some(filename.to_owned());
            match c.eval_with_options::<Option<String>, _>(probe, opts).catch(&c) {
                Ok(None) => Ok(()),
                Ok(Some(msg)) => Err(JsError::new(JsErrorKind::SyntaxError, msg).with_filename(filename)),
                Err(e) => Err(map_caught_error(e, filename, &self.cancel)),
            }
        })
    }

    /// Evaluates a classic script in global scope under configured resource and interrupt limits.
    ///
    /// # Errors
    /// Returns a categorized [`JsError`] on syntax error, runtime exception, timeout, cancel, or OOM.
    pub fn eval_script(
        &mut self,
        source: &str,
        filename: &str,
        kind: ScriptKind,
    ) -> Result<JsValue, JsError> {
        self.alive_context()?;
        if kind == ScriptKind::Module {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                "module script execution requires a module loader (not supported as classic script)",
            )
            .with_filename(filename));
        }
        self.limits.check_script_bytes(source.len())?;
        if self.cancel.is_cancelled() {
            return Err(
                JsError::new(JsErrorKind::Cancelled, "realm cancelled").with_filename(filename)
            );
        }
        let next_depth = self.nesting_depth.get().saturating_add(1);
        self.limits.check_nesting(next_depth)?;
        self.nesting_depth.set(next_depth);

        let start = Instant::now();
        self.cancel.set_deadline(self.limits.max_execution_ms);
        let ctx = self.alive_context()?;
        let mut res = ctx.with(|c| {
            let mut opts = EvalOptions::default();
            opts.global = true;
            opts.strict = false;
            opts.filename = Some(filename.to_owned());
            match c
                .eval_with_options::<Value<'_>, _>(source.as_bytes(), opts)
                .catch(&c)
            {
                Ok(val) => Ok(snapshot_js_value(&c, &val, 0, &mut Vec::new())),
                Err(err) => Err(map_caught_error(err, filename, &self.cancel)),
            }
        });
        if let Err(ref mut err) = res {
            // QuickJS-NG throws `null` when hard `set_memory_limit` prevents allocating an Error object.
            if err.kind == JsErrorKind::RuntimeException && err.message.starts_with("Null") {
                let mem = self.memory_usage();
                if mem.malloc_limit > 0 && mem.malloc_size.saturating_mul(2) >= mem.malloc_limit {
                    err.kind = JsErrorKind::MemoryLimitExceeded;
                    err.message = String::from("JavaScript heap limit exceeded");
                }
            }
        }
        self.cancel.clear_deadline();
        self.nesting_depth.set(next_depth.saturating_sub(1));

        let elapsed_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        {
            let mut st = self.stats.borrow_mut();
            st.scripts_executed += 1;
            st.total_eval_ns = st.total_eval_ns.saturating_add(elapsed_ns);
            if res.is_err() {
                st.script_errors += 1;
            }
        }
        res
    }

    /// Sets a property on `globalThis`.
    ///
    /// # Errors
    /// Returns [`JsError`] if disposed or conversion fails.
    pub fn set_global_property(&self, name: &str, value: &JsValue) -> Result<(), JsError> {
        self.alive_context()?;
        let ctx = self.alive_context()?;
        ctx.with(|c| {
            let global = c.globals();
            let qval = value_to_qjs(&c, value)?;
            global.set(name, qval).map_err(|e| {
                JsError::new(
                    JsErrorKind::EngineError,
                    format!("set global '{name}': {e}"),
                )
            })
        })
    }

    /// Registers a Rust host function on `globalThis[name]`.
    ///
    /// # Errors
    /// Returns [`JsError`] if disposed or registration fails.
    pub fn register_host_fn(&self, name: &str, callback: JsHostCallback) -> Result<(), JsError> {
        self.alive_context()?;
        let ctx = self.alive_context()?;
        let stats = Rc::clone(&self.stats);
        let cb = Rc::new(RefCell::new(callback));
        ctx.with(|c| {
            let func = make_host_function(&c, name, cb, stats)?;
            c.globals().set(name, func).map_err(|e| {
                JsError::new(JsErrorKind::EngineError, format!("attach '{name}': {e}"))
            })
        })
    }

    /// Registers a named method inside a global namespace object (e.g. `console.log`).
    /// Creates `globalThis[namespace]` if it does not already exist.
    ///
    /// # Errors
    /// Returns [`JsError`] if disposed or registration fails.
    pub fn register_namespaced_fn(
        &self,
        namespace: &str,
        method: &str,
        callback: JsHostCallback,
    ) -> Result<(), JsError> {
        self.alive_context()?;
        let ctx = self.alive_context()?;
        let stats = Rc::clone(&self.stats);
        let cb = Rc::new(RefCell::new(callback));
        ctx.with(|c| {
            let globals = c.globals();
            let ns_obj: Object<'_> = if let Some(obj) = globals
                .get::<_, Value<'_>>(namespace)
                .ok()
                .and_then(Value::into_object)
            {
                obj
            } else {
                let obj = Object::new(c.clone()).map_err(|e| {
                    JsError::new(
                        JsErrorKind::EngineError,
                        format!("create '{namespace}': {e}"),
                    )
                })?;
                globals.set(namespace, obj.clone()).map_err(|e| {
                    JsError::new(JsErrorKind::EngineError, format!("set '{namespace}': {e}"))
                })?;
                obj
            };
            let full_name = format!("{namespace}.{method}");
            let func = make_host_function(&c, &full_name, cb, stats)?;
            ns_obj.set(method, func).map_err(|e| {
                JsError::new(
                    JsErrorKind::EngineError,
                    format!("attach '{full_name}': {e}"),
                )
            })
        })
    }

    /// Invokes a global function `globalThis[name]` with converted arguments.
    ///
    /// # Errors
    /// Returns [`JsError`] if missing, not callable, threw an exception, timed out, or cancelled.
    pub fn call_global_fn(&mut self, name: &str, args: &[JsValue]) -> Result<JsValue, JsError> {
        self.alive_context()?;
        if self.cancel.is_cancelled() {
            return Err(JsError::new(JsErrorKind::Cancelled, "realm cancelled"));
        }
        let next_depth = self.nesting_depth.get().saturating_add(1);
        self.limits.check_nesting(next_depth)?;
        self.nesting_depth.set(next_depth);

        let start = Instant::now();
        self.cancel.set_deadline(self.limits.max_execution_ms);
        let ctx = self.alive_context()?;
        let res = ctx.with(|c| {
            let func: Function<'_> = c.globals().get(name).map_err(|_| {
                JsError::new(
                    JsErrorKind::RuntimeException,
                    format!("global function '{name}' is not defined or callable"),
                )
            })?;
            let mut qargs = Vec::with_capacity(args.len());
            for a in args {
                qargs.push(value_to_qjs(&c, a)?);
            }
            let call_res = match qargs.as_slice() {
                [] => func.call::<_, Value<'_>>(()),
                [a0] => func.call::<_, Value<'_>>((a0.clone(),)),
                [a0, a1] => func.call::<_, Value<'_>>((a0.clone(), a1.clone())),
                [a0, a1, a2] => func.call::<_, Value<'_>>((a0.clone(), a1.clone(), a2.clone())),
                rest => func.call::<_, Value<'_>>((Rest(rest.to_vec()),)),
            };
            match call_res.catch(&c) {
                Ok(val) => Ok(snapshot_js_value(&c, &val, 0, &mut Vec::new())),
                Err(err) => Err(map_caught_error(err, name, &self.cancel)),
            }
        });
        self.cancel.clear_deadline();
        self.nesting_depth.set(next_depth.saturating_sub(1));

        let elapsed_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        {
            let mut st = self.stats.borrow_mut();
            st.total_eval_ns = st.total_eval_ns.saturating_add(elapsed_ns);
        }
        res
    }

    /// Drains queued ECMAScript Promise jobs under timeout, cancellation, and microtask budget.
    ///
    /// # Errors
    /// Returns any job exception, timeout, cancellation, or disposed error.
    pub fn drain_microtasks(&mut self, max_steps: usize) -> Result<usize, JsError> {
        self.alive_context()?;
        if !self.is_job_pending() {
            return Ok(0);
        }
        let budget = max_steps.min(self.limits.max_microtask_queue_size).max(1);
        let start = Instant::now();
        self.cancel.set_deadline(self.limits.max_execution_ms);
        let ctx = self.alive_context()?;

        let mut executed = 0_usize;
        let mut last_err: Option<JsError> = None;
        let deadline = Duration::from_millis(self.limits.max_execution_ms.max(1));
        loop {
            if !self.is_job_pending() {
                break;
            }
            if self.cancel.is_cancelled() {
                last_err = Some(JsError::new(
                    JsErrorKind::Cancelled,
                    "microtask checkpoint cancelled",
                ));
                break;
            }
            if executed >= budget || start.elapsed() >= deadline {
                last_err = Some(JsError::new(
                    JsErrorKind::Timeout,
                    format!(
                        "microtask checkpoint exceeded budget ({budget} jobs / {} ms)",
                        self.limits.max_execution_ms
                    ),
                ));
                break;
            }
            executed += 1;
            let step_err = ctx.with(|c| {
                c.drain_jobs()
                    .err()
                    .map(|job_err| match job_err.into_value(&c) {
                        Ok(val) => format_qjs_value_safe(&c, &val, 4, 256),
                        Err(e) => format!("job error: {e}"),
                    })
            });
            if let Some(msg) = step_err {
                last_err = Some(if self.cancel.is_cancelled() {
                    JsError::new(JsErrorKind::Cancelled, msg)
                } else if self.cancel.took_timeout() {
                    JsError::new(JsErrorKind::Timeout, msg)
                } else {
                    classify_error_message(JsErrorKind::RuntimeException, msg, None, None)
                });
                break;
            }
        }
        self.cancel.clear_deadline();

        let elapsed_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        {
            let mut st = self.stats.borrow_mut();
            st.microtask_checkpoints += 1;
            st.total_eval_ns = st.total_eval_ns.saturating_add(elapsed_ns);
        }
        if let Some(err) = last_err {
            return Err(err);
        }
        Ok(executed)
    }

    /// Drains any unhandled Promise rejection diagnostics captured since the last call.
    pub fn take_unhandled_rejections(&self) -> Vec<String> {
        let mut guard = self.unhandled_rejections.borrow_mut();
        let out: Vec<String> = guard.drain(..).collect();
        if !out.is_empty() {
            self.stats.borrow_mut().unhandled_rejections += out.len() as u64;
        }
        out
    }

    /// Cancels running execution, clears pending state, and destroys the `QuickJS` `Context` and `Runtime`.
    pub fn dispose(&mut self) {
        if self.disposed {
            return;
        }
        self.cancel.cancel();
        self.unhandled_rejections.borrow_mut().clear();
        // Drop Persistent hooks FIRST, then Context, then Runtime as required by QuickJS.
        self.hooks.take();
        self.context.take();
        self.runtime.take();
        self.disposed = true;
    }

    fn alive_context(&self) -> Result<&Context, JsError> {
        if self.disposed || self.runtime.is_none() {
            return Err(JsError::new(
                JsErrorKind::Disposed,
                "JavaScript realm has been disposed",
            ));
        }
        self.context.as_ref().ok_or_else(|| {
            JsError::new(JsErrorKind::Disposed, "JavaScript realm has been disposed")
        })
    }
}

impl Drop for JsRealm {
    fn drop(&mut self) {
        self.dispose();
    }
}

fn map_caught_error(
    err: rquickjs::CaughtError<'_>,
    filename: &str,
    cancel: &JsCancelHandle,
) -> JsError {
    if cancel.is_cancelled() {
        return JsError::new(JsErrorKind::Cancelled, "script execution cancelled")
            .with_filename(filename);
    }
    if cancel.took_timeout() {
        return JsError::new(JsErrorKind::Timeout, "script execution timed out")
            .with_filename(filename);
    }
    match err {
        rquickjs::CaughtError::Exception(exc) => {
            let msg = exc.message().unwrap_or_else(|| format!("{exc}"));
            let stack = exc.stack();
            let obj_name = exc.as_object().get::<_, String>("name").unwrap_or_default();
            let kind = match obj_name.as_str() {
                "SyntaxError" => JsErrorKind::SyntaxError,
                "RangeError" if msg.to_ascii_lowercase().contains("stack") => {
                    JsErrorKind::StackOverflow
                }
                _ => JsErrorKind::RuntimeException,
            };
            classify_error_message(kind, msg, Some(filename), stack)
        }
        rquickjs::CaughtError::Value(val) => {
            let msg = val
                .as_string()
                .and_then(|s| s.to_string().ok())
                .unwrap_or_else(|| format!("{val:?}"));
            classify_error_message(JsErrorKind::RuntimeException, msg, Some(filename), None)
        }
        rquickjs::CaughtError::Error(QjsError::Allocation) => JsError::new(
            JsErrorKind::MemoryLimitExceeded,
            "JavaScript heap limit exceeded",
        )
        .with_filename(filename),
        rquickjs::CaughtError::Error(other) => {
            let msg = other.to_string();
            classify_error_message(JsErrorKind::EngineError, msg, Some(filename), None)
        }
    }
}

fn classify_error_message(
    default_kind: JsErrorKind,
    msg: String,
    filename: Option<&str>,
    stack: Option<String>,
) -> JsError {
    let lower = msg.to_ascii_lowercase();
    let kind = if lower.contains("out of memory") || lower.contains("allocation failed") {
        JsErrorKind::MemoryLimitExceeded
    } else if lower.contains("maximum call stack") || lower.contains("stack overflow") {
        JsErrorKind::StackOverflow
    } else if lower.contains("interrupted") {
        JsErrorKind::Timeout
    } else {
        default_kind
    };
    let mut e = JsError::new(kind, msg);
    if let Some(f) = filename {
        e = e.with_filename(f);
    }
    if let Some(st) = stack {
        e = e.with_stack(st);
    }
    e
}

fn value_to_qjs<'js>(ctx: &Ctx<'js>, value: &JsValue) -> Result<Value<'js>, JsError> {
    let mk_err = |e: QjsError| JsError::new(JsErrorKind::EngineError, format!("to_js: {e}"));
    match value {
        JsValue::Null => Ok(Value::new_null(ctx.clone())),
        JsValue::Bool(b) => Ok(Value::new_bool(ctx.clone(), *b)),
        JsValue::Int(i) => Ok(Value::new_int(ctx.clone(), *i)),
        JsValue::Float(f) => Ok(Value::new_float(ctx.clone(), *f)),
        JsValue::String(s) => rquickjs::String::from_str(ctx.clone(), s)
            .map(rquickjs::String::into_value)
            .map_err(mk_err),
        JsValue::BigInt(s) => {
            let code = format!("BigInt({s})");
            ctx.eval::<Value<'js>, _>(code).map_err(mk_err)
        }
        JsValue::Array(items) => {
            let arr = Array::new(ctx.clone()).map_err(mk_err)?;
            for (idx, item) in items.iter().enumerate() {
                arr.set(idx, value_to_qjs(ctx, item)?).map_err(mk_err)?;
            }
            Ok(arr.into_value())
        }
        JsValue::Object(entries) => {
            let obj = Object::new(ctx.clone()).map_err(mk_err)?;
            for (k, v) in entries {
                obj.set(k.as_str(), value_to_qjs(ctx, v)?).map_err(mk_err)?;
            }
            Ok(obj.into_value())
        }
        JsValue::Bytes(bytes) => {
            let ab = ArrayBuffer::new_copy(ctx.clone(), bytes).map_err(mk_err)?;
            Ok(ab.into_value())
        }
        JsValue::Undefined | JsValue::Function(_) | JsValue::Symbol(_) => {
            Ok(Value::new_undefined(ctx.clone()))
        }
    }
}

fn make_host_function<'js>(
    ctx: &Ctx<'js>,
    label: &str,
    cb: Rc<RefCell<JsHostCallback>>,
    stats: Rc<RefCell<JsExecutionStats>>,
) -> Result<Function<'js>, JsError> {
    let f = Function::new(
        ctx.clone(),
        MutFn::new(move |inner_ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            stats.borrow_mut().host_calls += 1;
            let converted: Vec<JsValue> = args
                .0
                .iter()
                .map(|v| snapshot_js_value(&inner_ctx, v, 0, &mut Vec::new()))
                .collect();
            let result = (cb.borrow_mut())(&converted);
            match result {
                Ok(val) => value_to_qjs(&inner_ctx, &val)
                    .map_err(|err| Exception::throw_internal(&inner_ctx, &err.message)),
                Err(err) => Err(throw_js_error(&inner_ctx, &err)),
            }
        }),
    );
    f.map_err(|e| JsError::new(JsErrorKind::EngineError, format!("register '{label}': {e}")))
}

fn snapshot_js_value<'js>(
    ctx: &Ctx<'js>,
    val: &Value<'js>,
    depth: usize,
    visited: &mut Vec<Value<'js>>,
) -> JsValue {
    match val.type_of() {
        Type::Null => JsValue::Null,
        Type::Bool => JsValue::Bool(val.as_bool().unwrap_or(false)),
        Type::Int => JsValue::Int(val.as_int().unwrap_or(0)),
        Type::Float => JsValue::Float(val.as_float().unwrap_or(f64::NAN)),
        Type::String => JsValue::String(
            val.as_string()
                .and_then(|s| s.to_string().ok())
                .unwrap_or_default(),
        ),
        Type::BigInt => {
            let s = call_to_string(ctx, val).unwrap_or_else(|| String::from("0"));
            JsValue::BigInt(s)
        }
        Type::Symbol => {
            let desc = val
                .as_symbol()
                .and_then(|s| s.description().ok())
                .and_then(|d| d.as_string().and_then(|ss| ss.to_string().ok()))
                .unwrap_or_default();
            JsValue::Symbol(desc)
        }
        Type::Function | Type::Constructor => {
            let name = val
                .as_object()
                .and_then(|o| o.get::<_, String>("name").ok())
                .unwrap_or_default();
            JsValue::Function(name)
        }
        Type::Array => {
            if depth >= MAX_SNAPSHOT_DEPTH {
                return JsValue::String(String::from("[Array]"));
            }
            if visited.iter().any(|seen| seen == val) {
                return JsValue::String(String::from("[Circular]"));
            }
            visited.push(val.clone());
            let mut out = Vec::new();
            if let Some(arr) = val.as_array() {
                let len = arr.len().min(MAX_SNAPSHOT_ITEMS);
                for idx in 0..len {
                    if let Ok(elem) = arr.get::<Value<'js>>(idx) {
                        out.push(snapshot_js_value(ctx, &elem, depth + 1, visited));
                    }
                }
            }
            visited.pop();
            JsValue::Array(out)
        }
        Type::Object | Type::Promise | Type::Proxy | Type::Exception => {
            if let Some(bytes) = try_read_array_buffer(ctx, val) {
                return JsValue::Bytes(bytes);
            }
            if depth >= MAX_SNAPSHOT_DEPTH {
                return JsValue::String(String::from("[Object]"));
            }
            if visited.iter().any(|seen| seen == val) {
                return JsValue::String(String::from("[Circular]"));
            }
            visited.push(val.clone());
            let mut entries = Vec::new();
            if let Some(obj) = val.as_object() {
                for k in obj.keys::<String>().take(MAX_SNAPSHOT_ITEMS).flatten() {
                    if let Ok(v) = obj.get::<_, Value<'js>>(k.as_str()) {
                        entries.push((k, snapshot_js_value(ctx, &v, depth + 1, visited)));
                    }
                }
            }
            visited.pop();
            JsValue::Object(entries)
        }
        Type::Uninitialized | Type::Undefined | Type::Module | Type::Unknown => JsValue::Undefined,
    }
}

fn try_read_array_buffer<'js>(ctx: &Ctx<'js>, val: &Value<'js>) -> Option<Vec<u8>> {
    val.as_object()?.as_array_buffer()?;
    let helper: Function<'js> = ctx
        .eval(
            "(function(ab){ try { return Array.from(new Uint8Array(ab)); } catch (_) { return null; } })",
        )
        .ok()?;
    let arr: Option<Array<'js>> = helper.call((val.clone(),)).ok()?;
    let arr = arr?;
    let mut out = Vec::with_capacity(arr.len());
    for i in 0..arr.len() {
        out.push(arr.get::<u8>(i).ok()?);
    }
    Some(out)
}

fn call_to_string<'js>(ctx: &Ctx<'js>, val: &Value<'js>) -> Option<String> {
    let f: Function<'js> = ctx.globals().get("String").ok()?;
    f.call::<_, String>((val.clone(),)).ok()
}

fn format_qjs_value_safe<'js>(
    ctx: &Ctx<'js>,
    val: &Value<'js>,
    max_depth: usize,
    max_bytes: usize,
) -> String {
    let snap = snapshot_js_value(
        ctx,
        val,
        MAX_SNAPSHOT_DEPTH.saturating_sub(max_depth),
        &mut Vec::new(),
    );
    let mut s = snap.to_diagnostic_string();
    if s.len() > max_bytes {
        let mut end = max_bytes;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.push_str("...");
    }
    s
}

fn throw_js_error(ctx: &Ctx<'_>, err: &JsError) -> QjsError {
    match err.dom_name.as_deref() {
        Some("TypeError") => Exception::throw_type(ctx, &err.message),
        Some("RangeError") => Exception::throw_range(ctx, &err.message),
        Some("SyntaxError") => Exception::throw_syntax(ctx, &err.message),
        Some(dom_name) => {
            if let Ok(exc) = Exception::from_message(ctx.clone(), &err.message) {
                let _ = exc.as_object().set("name", dom_name);
                ctx.throw(exc.into_value())
            } else {
                Exception::throw_message(ctx, &err.message)
            }
        }
        None => Exception::throw_message(ctx, &err.message),
    }
}

fn escape_js_template_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
