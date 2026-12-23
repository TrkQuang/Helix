//! Structured error types shared across Helix Engine.

use std::fmt;

/// Errors returned by `helix-core` operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelixError {
    /// A fixed-index container cannot grow further without overflowing its index type.
    CapacityExceeded {
        /// Logical container name.
        container: &'static str,
        /// Maximum supported capacity.
        limit: usize,
    },
    /// A defensive resource limit was exceeded.
    LimitExceeded {
        /// Logical resource name.
        resource: &'static str,
        /// Observed value.
        actual: usize,
        /// Configured ceiling.
        limit: usize,
    },
    /// A color literal could not be parsed.
    InvalidColor {
        /// Original color string.
        input: String,
    },
    /// A security origin tuple failed validation.
    InvalidOrigin {
        /// Validation failure reason.
        reason: &'static str,
    },
}

impl fmt::Display for HelixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CapacityExceeded { container, limit } => {
                write!(f, "{container} capacity exceeded (limit: {limit})")
            }
            Self::LimitExceeded {
                resource,
                actual,
                limit,
            } => {
                write!(
                    f,
                    "resource limit exceeded for {resource}: {actual} > {limit}"
                )
            }
            Self::InvalidColor { input } => write!(f, "invalid color literal: {input:?}"),
            Self::InvalidOrigin { reason } => write!(f, "invalid security origin: {reason}"),
        }
    }
}

impl std::error::Error for HelixError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_formats_all_variants() {
        let cap = HelixError::CapacityExceeded {
            container: "Arena",
            limit: 10,
        };
        assert!(cap.to_string().contains("Arena"));
        assert!(cap.to_string().contains("10"));

        let lim = HelixError::LimitExceeded {
            resource: "dom_depth",
            actual: 513,
            limit: 512,
        };
        assert!(lim.to_string().contains("dom_depth"));
        assert!(lim.to_string().contains("513"));
        assert!(lim.to_string().contains("512"));

        let col = HelixError::InvalidColor {
            input: "#bad".to_owned(),
        };
        assert!(col.to_string().contains("#bad"));

        let org = HelixError::InvalidOrigin {
            reason: "empty host",
        };
        assert!(org.to_string().contains("empty host"));
    }
}
