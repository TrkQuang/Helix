//! WHATWG DOM Standard §2 Events model and propagation engine for Helix Engine.
//!
//! Provides target-generic [`Event`], [`EventTargetState`], and [`dispatch_event`]
//! so `helix-dom` (and future `Window` / `AbortSignal` targets) share exact
//! capture → target → bubble semantics with zero `unsafe` and zero external dependencies.

#![forbid(unsafe_code)]

pub mod dispatch;
pub mod event;
pub mod listener;

pub use dispatch::{dispatch_event, ListenerStore};
pub use event::{Event, EventError, EventInit, EventPhase};
pub use listener::{AddEventListenerOptions, EventTargetState, ListenerEntry, ListenerId};
