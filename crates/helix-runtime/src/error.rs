//! Structured runtime error enum.

use std::fmt;

use helix_core::HelixError;
use helix_network::NetworkError;

/// Errors emitted by `helix-runtime` orchestration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    /// Network or URL policy failure.
    Network(NetworkError),
    /// Core/CSS/Layout/Paint engine error or limit breach.
    Engine(HelixError),
    /// Invalid document lifecycle state transition.
    InvalidLifecycleTransition {
        /// Current state label.
        from: &'static str,
        /// Attempted state label.
        to: &'static str,
    },
    /// No active document is available for the requested operation.
    NoActiveDocument,
    /// Invalid viewport dimensions (zero or non-finite).
    InvalidViewport(String),
}

impl From<NetworkError> for RuntimeError {
    fn from(err: NetworkError) -> Self {
        Self::Network(err)
    }
}

impl From<HelixError> for RuntimeError {
    fn from(err: HelixError) -> Self {
        Self::Engine(err)
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(err) => write!(f, "network error: {err}"),
            Self::Engine(err) => write!(f, "engine error: {err}"),
            Self::InvalidLifecycleTransition { from, to } => {
                write!(f, "invalid lifecycle transition: {from} -> {to}")
            }
            Self::NoActiveDocument => write!(f, "no active document"),
            Self::InvalidViewport(msg) => write!(f, "invalid viewport: {msg}"),
        }
    }
}

impl std::error::Error for RuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Network(err) => Some(err),
            Self::Engine(err) => Some(err),
            _ => None,
        }
    }
}
