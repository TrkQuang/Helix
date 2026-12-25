//! Error types for the Helix multimedia subsystem.

use std::fmt;

/// Errors returned by `helix-media` protocol, broker, decoder, or audio operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaError {
    /// IPC message failed framing, bounds, or tag validation.
    InvalidMessage(String),
    /// IPC authentication handshake failed or token mismatch.
    Unauthorized(String),
    /// Resource limit exceeded (buffer, frame dimensions, player count, message size).
    LimitExceeded {
        /// Name of the exceeded resource.
        resource: &'static str,
        /// Observed value.
        actual: usize,
        /// Maximum permitted value.
        limit: usize,
    },
    /// Underlying IPC transport disconnected or errored.
    Ipc(String),
    /// Media utility process failed to start or exited unexpectedly.
    Process(String),
    /// WMF / COM / DXVA decoder initialization or decode error.
    Decoder(String),
    /// WASAPI audio output error.
    Audio(String),
    /// Codec or container is not supported on this host.
    Unsupported(String),
    /// Requested player identifier was not found.
    PlayerNotFound(u64),
    /// Operation is unavailable on this platform.
    PlatformUnavailable(String),
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMessage(m) => write!(f, "invalid media IPC message: {m}"),
            Self::Unauthorized(m) => write!(f, "unauthorized media IPC peer: {m}"),
            Self::LimitExceeded {
                resource,
                actual,
                limit,
            } => write!(f, "media limit exceeded for {resource}: {actual} > {limit}"),
            Self::Ipc(m) => write!(f, "media IPC error: {m}"),
            Self::Process(m) => write!(f, "media utility process error: {m}"),
            Self::Decoder(m) => write!(f, "media decoder error: {m}"),
            Self::Audio(m) => write!(f, "media audio error: {m}"),
            Self::Unsupported(m) => write!(f, "unsupported media format: {m}"),
            Self::PlayerNotFound(id) => write!(f, "media player {id} not found"),
            Self::PlatformUnavailable(m) => write!(f, "media platform unavailable: {m}"),
        }
    }
}

impl std::error::Error for MediaError {}
