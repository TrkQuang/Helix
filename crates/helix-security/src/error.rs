//! Error types returned by Helix Engine security policy checks.

use std::fmt;

/// Structured security policy failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecurityError {
    /// Same-Origin Policy or CORS verification rejected access.
    CorsBlocked(String),
    /// Content Security Policy rejected a resource, inline payload, or `eval()`.
    CspBlocked {
        /// Effective CSP directive that triggered the block.
        directive: String,
        /// Blocked URI or keyword (`inline`, `eval`).
        blocked_uri: String,
        /// Human-readable reason.
        reason: String,
    },
    /// Private Network Access / IP address-space check denied connection.
    PrivateNetworkBlocked(String),
    /// Active mixed content was blocked on an HTTPS document.
    MixedContentBlocked(String),
    /// Blob URL was missing, revoked, or requested cross-origin.
    BlobAccessDenied(String),
    /// Renderer capability check denied an operation.
    CapabilityDenied(String),
    /// Malformed or unsupported URL / userinfo / scheme.
    InvalidUrl(String),
    /// Defensive limit exceeded (e.g. blob registry or preflight cache cap).
    LimitExceeded {
        /// Resource name.
        resource: &'static str,
        /// Attempted count.
        actual: usize,
        /// Configured ceiling.
        limit: usize,
    },
}

impl fmt::Display for SecurityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CorsBlocked(m) => write!(f, "CORS blocked: {m}"),
            Self::CspBlocked {
                directive,
                blocked_uri,
                reason,
            } => write!(f, "CSP blocked ({directive} -> {blocked_uri}): {reason}"),
            Self::PrivateNetworkBlocked(m) => write!(f, "private network access blocked: {m}"),
            Self::MixedContentBlocked(m) => write!(f, "mixed content blocked: {m}"),
            Self::BlobAccessDenied(m) => write!(f, "blob access denied: {m}"),
            Self::CapabilityDenied(m) => write!(f, "capability denied: {m}"),
            Self::InvalidUrl(m) => write!(f, "invalid URL: {m}"),
            Self::LimitExceeded {
                resource,
                actual,
                limit,
            } => write!(
                f,
                "security limit exceeded for {resource}: {actual} > {limit}"
            ),
        }
    }
}

impl std::error::Error for SecurityError {}
