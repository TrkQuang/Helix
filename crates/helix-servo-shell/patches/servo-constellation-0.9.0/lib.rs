/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![deny(unsafe_code)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::panic)]

#[macro_use]
mod tracing;

mod broadcastchannel;
mod browsingcontext;
mod constellation;
mod constellation_webview;
mod embedder;
mod event_loop;
mod logging;
mod pipeline;
#[cfg(feature = "multiprocess")]
mod process_manager;
#[cfg(feature = "multiprocess")]
mod sandboxing;
mod screenshot_readiness_request;
mod serviceworker;
mod session_history;

pub use crate::constellation::{
    Constellation, InitialConstellationState, is_default_private_browsing_enabled,
    is_same_site_process_reuse_enabled, set_default_private_browsing, set_same_site_process_reuse,
};
pub use crate::embedder::ConstellationToEmbedderMsg;
pub use crate::event_loop::{EventLoop, webview_content_process_pids};
#[cfg(feature = "multiprocess")]
pub use crate::event_loop::NewScriptEventLoopProcessInfo;
pub use crate::logging::{FromEmbedderLogger, FromScriptLogger};
#[cfg(feature = "multiprocess")]
pub use crate::process_manager::SandboxedProcessHandle;
#[cfg(feature = "multiprocess")]
pub use crate::sandboxing::{
    ContentProcessLaunchSpec, ContentProcessSpawner, UnprivilegedContent,
    content_process_sandbox_profile, has_content_process_spawner, set_content_process_spawner,
};
