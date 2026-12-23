//! Engine-agnostic ECMAScript VM wrapper for Helix Engine (Phase 9).
//!
//! Strictly encapsulates `rquickjs` (QuickJS-NG) inside this crate with zero `unsafe` code
//! and zero engine-specific types exposed in the public API.

#![forbid(unsafe_code)]

mod engine;
pub mod error;
pub mod limits;
pub mod value;

pub use engine::{JsCancelHandle, JsRealm};
pub use error::{JsError, JsErrorKind};
pub use limits::{JsRuntimeLimits, LimitEnforcement};
pub use value::{JsExecutionStats, JsHostCallback, JsMemoryUsage, JsValue, ScriptKind};
