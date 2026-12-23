//! Capability-based permissions descriptor assigned to each renderer context/worker.

use helix_core::SecurityOrigin;
use url::Url;

use crate::error::SecurityError;

/// Least-privilege capability set enforced at the browser broker boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RendererCapabilities {
    /// Bound security origin for this renderer (may be opaque for isolated/file docs).
    pub origin: SecurityOrigin,
    /// Whether the renderer may request HTTP(S) fetches through the browser broker.
    pub allow_network_broker: bool,
    /// Whether local `file://` reads are permitted (`false` by default).
    pub allow_filesystem: bool,
    /// Whether spawning child OS processes is permitted (`false` always for web renderers).
    pub allow_subprocesses: bool,
    /// Maximum single IPC frame size in bytes.
    pub max_ipc_bytes: usize,
    /// Hard OS/renderer memory budget in bytes.
    pub max_renderer_memory_bytes: usize,
    /// Maximum concurrent in-flight fetch requests delegated to the broker.
    pub max_concurrent_fetches: usize,
}

impl RendererCapabilities {
    /// Default least-privilege capability profile for an untrusted web renderer.
    pub fn web_renderer(origin: SecurityOrigin) -> Self {
        Self {
            origin,
            allow_network_broker: true,
            allow_filesystem: false,
            allow_subprocesses: false,
            max_ipc_bytes: 8 * 1024 * 1024,
            max_renderer_memory_bytes: 256 * 1024 * 1024,
            max_concurrent_fetches: 16,
        }
    }

    /// Validates whether a renderer holding `self` is allowed to ask the broker to fetch `url`.
    ///
    /// # Errors
    /// Returns [`SecurityError::CapabilityDenied`] or [`SecurityError::InvalidUrl`].
    pub fn validate_fetch_capability(&self, url: &Url) -> Result<(), SecurityError> {
        if !self.allow_network_broker {
            return Err(SecurityError::CapabilityDenied(String::from(
                "renderer lacks allow_network_broker capability",
            )));
        }
        match url.scheme() {
            "http" | "https" => Ok(()),
            "file" if self.allow_filesystem => Ok(()),
            "file" => Err(SecurityError::CapabilityDenied(String::from(
                "renderer lacks allow_filesystem capability for file:// access",
            ))),
            other => Err(SecurityError::CapabilityDenied(format!(
                "renderer cannot fetch disallowed scheme '{other}'"
            ))),
        }
    }
}
