//! Rust <-> JavaScript interop, generational host handles, and cycle-safe console (Phase 9).
//!
//! Zero `rquickjs` types leak into this crate; depends strictly on `helix-core` and `helix-js`.

#![forbid(unsafe_code)]

pub mod console;
pub mod convert;
pub mod handles;
pub mod host;
pub mod webidl;

pub use console::{
    format_console_args, install_console, ConsoleBuffer, ConsoleEntry, ConsoleLevel,
};
pub use convert::{FromHelixJs, ToHelixJs};
pub use handles::{HostEntry, HostHandle, HostObjectRegistry, HostObjectTag};
pub use host::{HostEnvironmentInstaller, HostFunctionRegistry, MinimalHostEnv};
pub use webidl::{
    arg_at, optional_string, require_args, to_boolean, to_dom_string, to_double, to_long,
    to_nullable_dom_string, to_unsigned_long, to_usv_string, DomExceptionName, InterfaceDescriptor,
    InterfaceRegistry,
};
