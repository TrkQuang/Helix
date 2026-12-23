//! Structured error types for URL handling, TLS, HTTP/1.1, and resource loading.

use std::fmt;

use helix_core::HelixError;

/// Errors returned by `helix-network` operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetworkError {
    /// Invalid or malformed URL string.
    InvalidUrl(String),
    /// URL scheme is unsupported or disallowed by policy.
    UnsupportedScheme(String),
    /// Access to a `file://` path was denied by [`crate::FileAccessPolicy`].
    FileAccessDenied(String),
    /// Cross-scheme redirect or subresource load was blocked for security.
    SecurityBlocked(String),
    /// Filesystem I/O error reading a permitted local `file://` resource.
    FileIo(String),
    /// DNS resolution or TCP connection failed.
    ConnectionFailed(String),
    /// TLS handshake or certificate/hostname verification failed.
    Tls(String),
    /// Socket read/write or total request deadline timed out.
    Timeout(String),
    /// Server returned an invalid or truncated HTTP/1.1 response.
    MalformedResponse(String),
    /// Redirect response lacked a valid `Location` header or exceeded hop limits.
    RedirectFailed(String),
    /// Request was canceled before completion.
    Cancelled,
    /// A defensive [`crate::NetworkLimits`] ceiling was exceeded.
    LimitExceeded(HelixError),
    /// Worker queue is full or shut down.
    QueueUnavailable(String),
}

impl From<HelixError> for NetworkError {
    fn from(err: HelixError) -> Self {
        Self::LimitExceeded(err)
    }
}

impl fmt::Display for NetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(msg) => write!(f, "invalid URL: {msg}"),
            Self::UnsupportedScheme(s) => write!(f, "unsupported or blocked URL scheme: {s}"),
            Self::FileAccessDenied(msg) => write!(f, "file access denied: {msg}"),
            Self::SecurityBlocked(msg) => write!(f, "blocked by network security policy: {msg}"),
            Self::FileIo(msg) => write!(f, "local file I/O error: {msg}"),
            Self::ConnectionFailed(msg) => write!(f, "connection failed: {msg}"),
            Self::Tls(msg) => write!(f, "TLS verification/handshake failed: {msg}"),
            Self::Timeout(msg) => write!(f, "request timed out: {msg}"),
            Self::MalformedResponse(msg) => write!(f, "malformed HTTP response: {msg}"),
            Self::RedirectFailed(msg) => write!(f, "redirect failed: {msg}"),
            Self::Cancelled => write!(f, "request cancelled"),
            Self::LimitExceeded(err) => write!(f, "network limit exceeded: {err}"),
            Self::QueueUnavailable(msg) => write!(f, "resource loader queue unavailable: {msg}"),
        }
    }
}

impl std::error::Error for NetworkError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::LimitExceeded(err) => Some(err),
            _ => None,
        }
    }
}
