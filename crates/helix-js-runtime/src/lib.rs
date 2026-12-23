//! Per-document JavaScript runtime, HTML `<script>` discovery, Promise microtask scheduling,
//! and categorized diagnostics for Helix Engine (Phase 9).

#![forbid(unsafe_code)]

pub mod cssom_bindings;
pub mod diagnostics;
pub mod document_runtime;
pub mod dom_bindings;
pub mod dom_host;
pub mod event_bindings;
pub mod fetch_bindings;
pub mod microtask;
pub mod mutation_observer;
pub mod script_loader;
pub mod selector_bridge;
pub mod timers;
pub mod window_bindings;

pub use diagnostics::{JsDiagnostic, JsDiagnosticKind};
pub use document_runtime::DocumentJsRuntime;
pub use dom_host::{DomHostState, DomInvalidationFlags, PendingNavigationCommand, SharedDomHost};
pub use event_bindings::NativeEventInit;
pub use microtask::MicrotaskScheduler;
pub use script_loader::{
    classify_script_element, discover_scripts, DiscoveredScript, ScriptExecutionMode,
};
pub use timers::{DueTimer, TimerQueue};
