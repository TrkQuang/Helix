//! Browser-level navigation security gate enforced before Servo loads a URL.

use crate::chrome::NEW_TAB_URL;
use helix_network::{HelixUrl, SchemePolicy};

use crate::types::NavigationDecision;

/// Enforces Helix's [`SchemePolicy`] and blocks dangerous schemes before navigation reaches Servo.
#[derive(Clone, Debug)]
pub struct HelixNavigationGate {
    policy: SchemePolicy,
}

impl Default for HelixNavigationGate {
    fn default() -> Self {
        Self::new(SchemePolicy::browser_default())
    }
}

impl HelixNavigationGate {
    /// Creates a navigation gate backed by `policy`.
    pub const fn new(policy: SchemePolicy) -> Self {
        Self { policy }
    }

    /// Returns the underlying [`SchemePolicy`].
    pub const fn policy(&self) -> &SchemePolicy {
        &self.policy
    }

    /// Validates `raw_url` before allowing navigation inside a tab.
    pub fn evaluate(&self, raw_url: &str) -> NavigationDecision {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return NavigationDecision::Deny(String::from("empty URL"));
        }
        if trimmed.eq_ignore_ascii_case(NEW_TAB_URL) {
            return NavigationDecision::InternalPage;
        }
        // Check explicit dangerous schemes before generic URL parsing so diagnostics are clear.
        let lower = trimmed.to_ascii_lowercase();
        for forbidden in ["javascript:", "vbscript:", "data:text/html"] {
            if lower.starts_with(forbidden) {
                return NavigationDecision::Deny(format!("scheme '{forbidden}' is blocked"));
            }
        }
        let parsed = match HelixUrl::parse(trimmed) {
            Ok(u) => u,
            Err(err) => return NavigationDecision::Deny(format!("malformed URL: {err}")),
        };
        if let Err(err) = self.policy.validate_url(&parsed) {
            return NavigationDecision::Deny(err.to_string());
        }
        NavigationDecision::Allow
    }

    /// Validates a `url::Url` emitted by Servo's `WebViewDelegate::request_navigation`.
    pub fn evaluate_url_str(&self, url: &str) -> NavigationDecision {
        self.evaluate(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_http_https_about_blank_and_newtab() {
        let gate = HelixNavigationGate::default();
        assert_eq!(
            gate.evaluate("https://example.com/"),
            NavigationDecision::Allow
        );
        assert_eq!(
            gate.evaluate("http://127.0.0.1:8080/test"),
            NavigationDecision::Allow
        );
        assert_eq!(gate.evaluate("about:blank"), NavigationDecision::Allow);
        assert_eq!(
            gate.evaluate("helix://newtab"),
            NavigationDecision::InternalPage
        );
    }

    #[test]
    fn blocks_dangerous_and_disallowed_schemes() {
        let gate = HelixNavigationGate::default();
        assert!(matches!(
            gate.evaluate("javascript:alert(1)"),
            NavigationDecision::Deny(_)
        ));
        assert!(matches!(
            gate.evaluate("vbscript:msgbox(1)"),
            NavigationDecision::Deny(_)
        ));
        assert!(matches!(
            gate.evaluate("data:text/html,<script>alert(1)</script>"),
            NavigationDecision::Deny(_)
        ));
        assert!(matches!(
            gate.evaluate("file:///C:/Windows/win.ini"),
            NavigationDecision::Deny(_)
        ));
        assert!(matches!(gate.evaluate(""), NavigationDecision::Deny(_)));
        assert!(matches!(
            gate.evaluate("not a valid url"),
            NavigationDecision::Deny(_)
        ));
    }
}
