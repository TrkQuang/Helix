//! Rust <-> JavaScript interop, generational host handles, and cycle-safe console (Phase 9).
//!
//! Zero `rquickjs` types leak into this crate; depends strictly on `helix-core` and `helix-js`.

#![forbid(unsafe_code)]

pub mod console;
pub mod convert;
pub mod handles;
pub mod host;

pub use console::{
    format_console_args, install_console, ConsoleBuffer, ConsoleEntry, ConsoleLevel,
};
pub use convert::{FromHelixJs, ToHelixJs};
pub use handles::{HostEntry, HostHandle, HostObjectRegistry, HostObjectTag};
pub use host::{HostEnvironmentInstaller, HostFunctionRegistry, MinimalHostEnv};
