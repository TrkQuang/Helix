//! Defensive resource ceilings for CSS tokenization, parsing, and selector processing.

use helix_core::HelixError;

/// Configurable ceilings guarding CSS parsing against adversarial or runaway input.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CssLimits {
    /// Maximum input stylesheet byte length.
    pub max_stylesheet_bytes: usize,
    /// Maximum number of tokens produced while tokenizing a single stylesheet.
    pub max_tokens: usize,
    /// Maximum number of rules (qualified + at-rules) retained per stylesheet.
    pub max_rules: usize,
    /// Maximum number of declarations retained per declaration block / stylesheet.
    pub max_declarations: usize,
    /// Maximum nesting depth of functional pseudo-classes (`:is`, `:not`, `:where`, `:has`).
    pub max_selector_depth: usize,
    /// Maximum nesting depth of CSS function calls (`rgb(var(...))`).
    pub max_function_depth: usize,
    /// Maximum nesting depth of blocks and nested at-rules (`{ ... { ... } }`).
    pub max_nesting_depth: usize,
    /// Maximum diagnostics retained in the stylesheet's [`helix_core::DiagnosticSink`].
    pub max_diagnostics: usize,
}

impl Default for CssLimits {
    fn default() -> Self {
        Self {
            max_stylesheet_bytes: 16 * 1024 * 1024,
            max_tokens: 500_000,
            max_rules: 100_000,
            max_declarations: 250_000,
            max_selector_depth: 64,
            max_function_depth: 64,
            max_nesting_depth: 64,
            max_diagnostics: 1_000,
        }
    }
}

impl CssLimits {
    /// Validates `bytes` against [`Self::max_stylesheet_bytes`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `bytes > self.max_stylesheet_bytes`.
    pub fn check_stylesheet_bytes(self, bytes: usize) -> Result<(), HelixError> {
        check("stylesheet_bytes", bytes, self.max_stylesheet_bytes)
    }

    /// Validates `count` against [`Self::max_tokens`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `count > self.max_tokens`.
    pub fn check_tokens(self, count: usize) -> Result<(), HelixError> {
        check("css_tokens", count, self.max_tokens)
    }

    /// Validates `count` against [`Self::max_rules`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `count > self.max_rules`.
    pub fn check_rules(self, count: usize) -> Result<(), HelixError> {
        check("css_rules", count, self.max_rules)
    }

    /// Validates `count` against [`Self::max_declarations`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `count > self.max_declarations`.
    pub fn check_declarations(self, count: usize) -> Result<(), HelixError> {
        check("css_declarations", count, self.max_declarations)
    }

    /// Validates `depth` against [`Self::max_selector_depth`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `depth > self.max_selector_depth`.
    pub fn check_selector_depth(self, depth: usize) -> Result<(), HelixError> {
        check("css_selector_depth", depth, self.max_selector_depth)
    }

    /// Validates `depth` against [`Self::max_function_depth`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `depth > self.max_function_depth`.
    pub fn check_function_depth(self, depth: usize) -> Result<(), HelixError> {
        check("css_function_depth", depth, self.max_function_depth)
    }

    /// Validates `depth` against [`Self::max_nesting_depth`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `depth > self.max_nesting_depth`.
    pub fn check_nesting_depth(self, depth: usize) -> Result<(), HelixError> {
        check("css_nesting_depth", depth, self.max_nesting_depth)
    }
}

fn check(resource: &'static str, actual: usize, limit: usize) -> Result<(), HelixError> {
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
