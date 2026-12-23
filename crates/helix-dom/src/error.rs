//! Structured DOM exception and error types aligned with WHATWG DOM §4.

use std::fmt;

use helix_core::HelixError;
use helix_events::EventError;

/// Errors returned by DOM mutations, queries, and event dispatch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomError {
    /// Operation violates DOM tree hierarchy rules (`HierarchyRequestError`).
    HierarchyRequestError(&'static str),
    /// Referenced child node is not a child of the given parent (`NotFoundError`).
    NotFoundError(&'static str),
    /// Operation is unsupported on this node type (`NotSupportedError`).
    NotSupportedError(&'static str),
    /// Handle does not refer to a live node inside this document.
    InvalidNode,
    /// Defensive resource or arena capacity limit exceeded.
    LimitExceeded(HelixError),
    /// Error propagated from `helix-events` dispatch.
    EventError(EventError),
}

impl From<HelixError> for DomError {
    fn from(err: HelixError) -> Self {
        Self::LimitExceeded(err)
    }
}

impl From<EventError> for DomError {
    fn from(err: EventError) -> Self {
        Self::EventError(err)
    }
}

impl fmt::Display for DomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HierarchyRequestError(msg) => write!(f, "HierarchyRequestError: {msg}"),
            Self::NotFoundError(msg) => write!(f, "NotFoundError: {msg}"),
            Self::NotSupportedError(msg) => write!(f, "NotSupportedError: {msg}"),
            Self::InvalidNode => f.write_str("InvalidNode: handle is stale or not live"),
            Self::LimitExceeded(err) => write!(f, "{err}"),
            Self::EventError(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for DomError {}
