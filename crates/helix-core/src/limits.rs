//! Defensive resource ceilings to guard parsers and layout against hostile input.

use crate::error::HelixError;

/// Configurable per-document safety and stability limits.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ResourceLimits {
    /// Maximum nesting depth allowed in a DOM tree.
    pub max_dom_depth: usize,
    /// Maximum total nodes allowed in a single DOM tree.
    pub max_dom_nodes: usize,
    /// Maximum byte size allowed for a single stylesheet.
    pub max_stylesheet_bytes: usize,
    /// Maximum retained diagnostics per collector.
    pub max_diagnostics: usize,
    /// Maximum layout convergence passes per frame.
    pub max_layout_passes: usize,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            max_dom_depth: 512,
            max_dom_nodes: 500_000,
            max_stylesheet_bytes: 16 * 1024 * 1024,
            max_diagnostics: 1_000,
            max_layout_passes: 16,
        }
    }
}

impl ResourceLimits {
    /// Validates `depth` against [`Self::max_dom_depth`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `depth > self.max_dom_depth`.
    pub fn check_dom_depth(&self, depth: usize) -> Result<(), HelixError> {
        check_limit("dom_depth", depth, self.max_dom_depth)
    }

    /// Validates `count` against [`Self::max_dom_nodes`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `count > self.max_dom_nodes`.
    pub fn check_dom_nodes(&self, count: usize) -> Result<(), HelixError> {
        check_limit("dom_nodes", count, self.max_dom_nodes)
    }

    /// Validates `bytes` against [`Self::max_stylesheet_bytes`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `bytes > self.max_stylesheet_bytes`.
    pub fn check_stylesheet_bytes(&self, bytes: usize) -> Result<(), HelixError> {
        check_limit("stylesheet_bytes", bytes, self.max_stylesheet_bytes)
    }
}

fn check_limit(resource: &'static str, actual: usize, limit: usize) -> Result<(), HelixError> {
    if actual > limit {
        Err(HelixError::LimitExceeded {
            resource,
            actual,
            limit,
        })
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_checks_allow_equal_and_reject_above() {
        let limits = ResourceLimits::default();
        assert!(limits.check_dom_depth(limits.max_dom_depth).is_ok());
        assert_eq!(
            limits.check_dom_depth(limits.max_dom_depth + 1),
            Err(HelixError::LimitExceeded {
                resource: "dom_depth",
                actual: limits.max_dom_depth + 1,
                limit: limits.max_dom_depth,
            })
        );

        assert!(limits.check_dom_nodes(limits.max_dom_nodes).is_ok());
        assert!(limits.check_dom_nodes(limits.max_dom_nodes + 1).is_err());

        assert!(limits
            .check_stylesheet_bytes(limits.max_stylesheet_bytes)
            .is_ok());
        assert!(limits
            .check_stylesheet_bytes(limits.max_stylesheet_bytes + 1)
            .is_err());
    }
}
