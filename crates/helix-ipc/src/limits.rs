//! Defensive limits enforced before allocating any memory while decoding untrusted IPC frames.

use std::time::Duration;

/// Strict ceilings for the `HLXI` v1 binary IPC channel.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct IpcLimits {
    /// Hard maximum payload bytes inside a single IPC frame (default `8 MiB`).
    pub max_message_bytes: usize,
    /// Hard maximum UTF-8 bytes in any single string field (default `2 MiB`).
    pub max_string_bytes: usize,
    /// Hard maximum HTTP header pairs in a single message (default `128`).
    pub max_headers: usize,
    /// Hard maximum body byte length (default `4 MiB`).
    pub max_body_bytes: usize,
    /// Hard maximum concurrent in-flight correlated requests (default `64`).
    pub max_in_flight: usize,
    /// Default request timeout for correlated broker/renderer roundtrips (default `5s`).
    pub request_timeout: Duration,
}

impl Default for IpcLimits {
    fn default() -> Self {
        Self {
            max_message_bytes: 8 * 1024 * 1024,
            max_string_bytes: 2 * 1024 * 1024,
            max_headers: 128,
            max_body_bytes: 4 * 1024 * 1024,
            max_in_flight: 64,
            request_timeout: Duration::from_secs(5),
        }
    }
}
