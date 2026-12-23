# JavaScript Engine Technical Analysis — QuickJS-NG (`rquickjs 0.15.0`)

- **Access Date**: `2026-12-23`
- **Selected Crate**: `rquickjs = "0.15.0"` (license: `MIT`, MSRV: `1.87`) wrapping QuickJS-NG via `rquickjs-sys = "0.15.0"`.

## 1. Execution & Memory Architecture

- **Interpreter**: Register/stack compact bytecode interpreter compiled directly from JS source with zero multi-tier JIT warmup overhead.
- **Garbage Collection**: Deterministic reference counting combined with a mark-sweep cycle collector (`rt.run_gc()`). Most unreachable objects are freed immediately when their refcount drops to zero; cyclic object graphs are collected periodically or on explicit `run_gc()`.
- **Memory Limit Rule (`rust-alloc` Trap)**: QuickJS-NG tracks every JS allocation using libc allocation hooks (`_msize` on Windows MinGW / `malloc_usable_size` on Linux). Enabling `rquickjs`'s `rust-alloc` feature **disables** `set_memory_limit` (making it a silent no-op). Therefore, Helix explicitly leaves `rust-alloc` **disabled**.
- **Exact Telemetry**: `rt.memory_usage()` reports exact QuickJS allocator counters (`memory_used_size`, `malloc_size`, `malloc_count`, `obj_count`, `str_count`, `atom_count`, `js_func_count`, `prop_count`, etc.), clearly distinguished from native Rust heap and GPU memory.

## 2. Preemptive Interruption & Security Controls

- **Interrupt Handler**: `rt.set_interrupt_handler(Some(Box::new(move || ...)))` runs periodically inside the bytecode dispatch loop and returns `true` to raise an **uncatchable** `InternalError: interrupted` (cannot be swallowed by `try { while (true) {} } catch (e) {}`).
- **Dual Trigger**: Helix checks both:
  1. `cancelled: Arc<AtomicBool>` — toggled immediately on navigation away, `stop()`, tab close, or cross-thread cancellation.
  2. `deadline_ns: Arc<AtomicU64>` — monotonic wall-clock timeout computed relative to a fixed epoch `Instant` before every `eval` and `drain_microtasks` call (cleared to `0` on exit).
- **Hard Stack Limit**: `rt.set_max_stack_size(limits.max_stack_bytes)` raises `RangeError: Maximum call stack size exceeded` before overflowing the native OS thread stack.
- **Security Caveat (Honest Assessment)**: QuickJS-NG itself is written in C, meaning it does not inherit Rust's compile-time memory safety inside the C VM. Helix mitigates this risk by:
  1. Keeping **all** Helix crates `#![forbid(unsafe_code)]` (zero `unsafe` written by Helix).
  2. Isolating `rquickjs` inside `crates/helix-js`.
  3. Enforcing hard heap, stack, script size, microtask queue, nesting, and timeout limits.
  4. Exposing zero filesystem, OS process, or arbitrary network capabilities to JavaScript in Phase 9.
  5. Documenting clearly that Phase 9 is **not** a full multi-process OS sandbox (planned for Phase 11+).

## 3. Promise Jobs & Microtask Integration

- QuickJS-NG enqueues Promise reaction jobs internally when `Promise.resolve().then(...)` or `async`/`await` executes.
- `rt.is_job_pending()` and `rt.execute_pending_job()` give Helix exact single-step draining control so the host `MicrotaskScheduler` enforces `max_microtask_queue_size` (step count per checkpoint), `max_execution_ms`, and navigation cancellation cleanly on the main runtime thread.
- Unhandled Promise rejections are captured via `rt.set_host_promise_rejection_tracker` into a bounded diagnostic buffer (never dropped silently and never overflowing memory).
