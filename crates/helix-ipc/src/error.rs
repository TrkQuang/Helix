//! Structured errors produced by `helix-ipc` framing, decoding, correlation, and capability gates.

use std::fmt;

/// Error returned by IPC encode/decode, transport, correlation, or capability checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcError {
    /// Underlying pipe/stream I/O error.
    Io(String),
    /// Frame header did not start with magic bytes `b"HLXI"`.
    InvalidMagic([u8; 4]),
    /// Frame protocol version is not supported.
    UnsupportedVersion(u16),
    /// Frame ended prematurely before all fields were read.
    Truncated,
    /// Frame contained unexpected trailing bytes after a complete message.
    TrailingBytes(usize),
    /// Message discriminator tag was unrecognized.
    UnknownTag(u8),
    /// Frame or field length exceeded configured [`crate::IpcLimits`].
    LimitExceeded {
        /// Logical resource name.
        resource: &'static str,
        /// Attempted size.
        actual: usize,
        /// Configured ceiling.
        limit: usize,
    },
    /// String field contained invalid UTF-8.
    InvalidUtf8,
    /// Renderer attempted an operation forbidden by its [`helix_security::RendererCapabilities`] or CSP.
    CapabilityDenied(String),
    /// Response correlation ID was unknown, duplicate, or out of bounds.
    CorrelationMismatch(u64),
    /// Correlated IPC request exceeded its deadline.
    Timeout(u64),
    /// Peer closed the IPC pipe cleanly or crashed (EOF).
    PeerDisconnected,
}

impl fmt::Display for IpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(m) => write!(f, "IPC I/O error: {m}"),
            Self::InvalidMagic(m) => write!(f, "IPC invalid magic bytes: {m:?}"),
            Self::UnsupportedVersion(v) => write!(f, "IPC unsupported version: {v}"),
            Self::Truncated => write!(f, "IPC frame truncated"),
            Self::TrailingBytes(n) => write!(f, "IPC frame has {n} trailing bytes"),
            Self::UnknownTag(t) => write!(f, "IPC unknown message tag: {t}"),
            Self::LimitExceeded {
                resource,
                actual,
                limit,
            } => write!(f, "IPC limit exceeded for {resource}: {actual} > {limit}"),
            Self::InvalidUtf8 => write!(f, "IPC invalid UTF-8 string"),
            Self::CapabilityDenied(m) => write!(f, "IPC capability denied: {m}"),
            Self::CorrelationMismatch(id) => write!(f, "IPC correlation mismatch for id {id}"),
            Self::Timeout(id) => write!(f, "IPC timeout waiting for id {id}"),
            Self::PeerDisconnected => write!(f, "IPC peer disconnected"),
        }
    }
}

impl std::error::Error for IpcError {}
