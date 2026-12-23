//! Per-document JavaScript runtime, HTML `<script>` discovery, Promise microtask scheduling,
//! and categorized diagnostics for Helix Engine (Phase 9).

#![forbid(unsafe_code)]

pub mod diagnostics;
pub mod document_runtime;
pub mod microtask;
pub mod script_loader;

pub use diagnostics::{JsDiagnostic, JsDiagnosticKind};
pub use document_runtime::DocumentJsRuntime;
pub use microtask::MicrotaskScheduler;
pub use script_loader::{discover_scripts, DiscoveredScript, ScriptExecutionMode};
