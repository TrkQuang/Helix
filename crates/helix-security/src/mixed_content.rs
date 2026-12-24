//! W3C Mixed Content blocking and `upgrade-insecure-requests` handling.

use helix_core::SecurityOrigin;
use url::Url;

use crate::origin::is_potentially_trustworthy_origin;

/// Subresource category used to distinguish active (blockable) vs passive mixed content.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SubresourceCategory {
    /// Executable JavaScript (`<script src>`).
    Script,
    /// Stylesheets (`<link rel="stylesheet">`).
    Stylesheet,
    /// `fetch()` / network API calls.
    Fetch,
    /// Web fonts (`@font-face`).
    Font,
    /// Images (`<img>`).
    Image,
    /// Audio/video media.
    Media,
    /// Embedded objects (`<object>`, `<embed>`).
    Object,
    /// Top-level document navigation.
    Navigation,
}

impl SubresourceCategory {
    /// Returns `true` when insecure loading compromises document integrity directly.
    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::Script | Self::Stylesheet | Self::Fetch | Self::Font | Self::Object
        )
    }
}

/// Decision produced by Mixed Content evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixedContentDecision {
    /// Proceed with the original target URL.
    Allow,
    /// Upgrade `http://` to `https://` before issuing the request.
    UpgradeToHttps(Url),
    /// Reject the request because it violates Mixed Content policy.
    Block(String),
}

/// Evaluates whether a document with `doc_origin` may load `target_url`.
pub fn evaluate_mixed_content(
    doc_origin: &SecurityOrigin,
    target_url: &Url,
    category: SubresourceCategory,
    upgrade_insecure_requests: bool,
) -> MixedContentDecision {
    if target_url.scheme() != "http" {
        return MixedContentDecision::Allow;
    }

    // Potentally trustworthy HTTP targets (127.0.0.1, ::1, localhost) are not mixed content.
    if let Some(host) = target_url.host_str() {
        if let Ok(target_origin) = SecurityOrigin::tuple("http", host, target_url.port()) {
            if is_potentially_trustworthy_origin(&target_origin) {
                return MixedContentDecision::Allow;
            }
        }
    }

    if upgrade_insecure_requests && category != SubresourceCategory::Navigation {
        let mut upgraded = target_url.clone();
        if upgraded.set_scheme("https").is_ok() {
            return MixedContentDecision::UpgradeToHttps(upgraded);
        }
    }

    let doc_is_https =
        matches!(doc_origin, SecurityOrigin::Tuple { scheme, .. } if scheme == "https");
    if !doc_is_https || category == SubresourceCategory::Navigation {
        return MixedContentDecision::Allow;
    }

    if category.is_active() {
        MixedContentDecision::Block(format!(
            "active mixed content blocked: HTTPS origin '{}' cannot load insecure '{target_url}'",
            doc_origin.serialize()
        ))
    } else {
        // Passive mixed content is upgraded when requested above; otherwise allowed in baseline.
        MixedContentDecision::Allow
    }
}
