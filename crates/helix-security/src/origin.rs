//! Origin, Schemeful Same-Site (`eTLD+1` curated PSL subset), Secure Contexts,
//! `about:blank` origin inheritance, `file://` isolation, and `blob:` URL origin association.

use std::collections::HashMap;
use std::net::IpAddr;

use helix_core::{OriginGenerator, SecurityOrigin};
use url::Url;

use crate::error::SecurityError;

/// Curated multi-label public suffix subset (NOT the complete Mozilla PSL).
const MULTI_LABEL_SUFFIXES: &[&str] = &[
    "co.uk",
    "org.uk",
    "gov.uk",
    "ac.uk",
    "net.uk",
    "com.au",
    "net.au",
    "org.au",
    "edu.au",
    "gov.au",
    "co.jp",
    "ne.jp",
    "or.jp",
    "ac.jp",
    "go.jp",
    "com.vn",
    "net.vn",
    "org.vn",
    "edu.vn",
    "gov.vn",
    "co.nz",
    "co.kr",
    "com.br",
    "com.cn",
    "net.cn",
    "org.cn",
    "co.in",
    "github.io",
    "gitlab.io",
    "pages.dev",
    "web.app",
    "firebaseapp.com",
    "cloudfront.net",
];

/// Schemeful site tuple per WHATWG HTML Standard §7.5.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Site {
    /// Opaque site bound to a unique nonce (never same-site with another opaque site).
    Opaque(u64),
    /// Schemeful tuple site `(scheme, registrable_domain)`.
    Schemeful {
        /// ASCII-lowercase scheme (`http`, `https`, etc.).
        scheme: String,
        /// Lowercased registrable domain (`eTLD+1`), IP literal, or `localhost`.
        registrable_domain: String,
    },
}

impl Site {
    /// Derives the schemeful [`Site`] for `origin`.
    pub fn from_origin(origin: &SecurityOrigin) -> Self {
        match origin {
            SecurityOrigin::Opaque(id) => Self::Opaque(*id),
            SecurityOrigin::Tuple { scheme, host, .. } => Self::Schemeful {
                scheme: scheme.to_ascii_lowercase(),
                registrable_domain: registrable_domain(host),
            },
        }
    }

    /// Returns `true` if two sites are schemefully same-site.
    pub fn is_same_site(&self, other: &Self) -> bool {
        self == other
    }
}

/// Computes a host's registrable domain (`eTLD+1`) using a curated multi-label PSL subset.
///
/// IPv4/IPv6 literals (with or without brackets) and `localhost` return themselves unchanged.
pub fn registrable_domain(host: &str) -> String {
    let trimmed = host
        .trim()
        .trim_end_matches('.')
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "localhost" {
        return trimmed;
    }
    if trimmed.parse::<IpAddr>().is_ok() {
        return trimmed;
    }
    if trimmed.ends_with(".localhost") {
        return String::from("localhost");
    }
    let labels: Vec<&str> = trimmed.split('.').filter(|s| !s.is_empty()).collect();
    if labels.len() <= 2 {
        return labels.join(".");
    }
    let last_two = format!("{}.{}", labels[labels.len() - 2], labels[labels.len() - 1]);
    if MULTI_LABEL_SUFFIXES.contains(&last_two.as_str()) {
        format!("{}.{}", labels[labels.len() - 3], last_two)
    } else {
        last_two
    }
}

/// Returns `true` if `a` and `b` are schemefully same-site per HTML Standard §7.5.
pub fn is_same_site(a: &SecurityOrigin, b: &SecurityOrigin) -> bool {
    Site::from_origin(a) == Site::from_origin(b)
}

/// Evaluates whether `origin` is a potentially trustworthy origin (W3C Secure Contexts §3.1).
///
/// `https:`, `wss:`, `127.0.0.0/8`, `::1`, `localhost`, and `*.localhost` return `true`.
pub fn is_potentially_trustworthy_origin(origin: &SecurityOrigin) -> bool {
    let SecurityOrigin::Tuple { scheme, host, .. } = origin else {
        return false;
    };
    if matches!(scheme.as_str(), "https" | "wss") {
        return true;
    }
    if !matches!(scheme.as_str(), "http" | "ws") {
        return false;
    }
    let h = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback(),
            IpAddr::V6(v6) => {
                if v6.is_loopback() {
                    true
                } else {
                    v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
                }
            }
        };
    }
    false
}

/// Resolves the effective security origin for a document navigation, handling
/// `about:blank` creator inheritance and strict `file://` opaque isolation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentOriginContext {
    /// Effective origin used for SOP, CORS, `blob:`, and CSP `'self'`.
    pub origin: SecurityOrigin,
    /// `true` when this context inherited its origin from a creator document (e.g. `about:blank`).
    pub inherited: bool,
    /// `true` when the document is in a W3C Secure Context.
    pub secure_context: bool,
}

impl DocumentOriginContext {
    /// Derives the origin context for `url`, optionally inheriting `creator_origin` for `about:blank`.
    pub fn for_navigation(
        url: &Url,
        creator_origin: Option<&SecurityOrigin>,
        origin_gen: &mut OriginGenerator,
    ) -> Self {
        if url.scheme() == "about" && url.path() == "blank" {
            if let Some(creator) = creator_origin {
                return Self {
                    origin: creator.clone(),
                    inherited: true,
                    secure_context: is_potentially_trustworthy_origin(creator),
                };
            }
            return Self {
                origin: origin_gen.new_opaque(),
                inherited: false,
                secure_context: false,
            };
        }
        if matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
            if let Some(host) = url.host_str() {
                if let Ok(origin) = SecurityOrigin::tuple(url.scheme(), host, url.port()) {
                    let secure = is_potentially_trustworthy_origin(&origin);
                    return Self {
                        origin,
                        inherited: false,
                        secure_context: secure,
                    };
                }
            }
        }
        // `file://`, `data:`, and unknown schemes always receive a unique opaque origin.
        Self {
            origin: origin_gen.new_opaque(),
            inherited: false,
            secure_context: false,
        }
    }

    /// Returns the schemeful [`Site`] for this document context.
    pub fn site(&self) -> Site {
        Site::from_origin(&self.origin)
    }

    /// Returns `true` if `self` qualifies as a Secure Context.
    pub const fn is_secure_context(&self) -> bool {
        self.secure_context
    }
}

/// Stored `blob:` URL entry bound strictly to its creator's [`SecurityOrigin`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlobEntry {
    /// Origin that created this blob URL.
    pub creator_origin: SecurityOrigin,
    /// Media MIME type.
    pub content_type: String,
    /// Stored payload bytes.
    pub data: Vec<u8>,
}

/// Per-broker registry associating `blob:<origin>/<id>` URLs strictly with creator origins.
#[derive(Debug)]
pub struct BlobUrlRegistry {
    next_id: u64,
    max_entries: usize,
    entries: HashMap<String, BlobEntry>,
}

impl Default for BlobUrlRegistry {
    fn default() -> Self {
        Self::new(256)
    }
}

impl BlobUrlRegistry {
    /// Creates a bounded blob URL store allowing up to `max_entries` live blobs.
    pub fn new(max_entries: usize) -> Self {
        Self {
            next_id: 1,
            max_entries,
            entries: HashMap::new(),
        }
    }

    /// Mints a `blob:` URL owned exclusively by `creator_origin`.
    ///
    /// # Errors
    /// Returns [`SecurityError::LimitExceeded`] when `max_entries` is reached.
    pub fn register(
        &mut self,
        creator_origin: SecurityOrigin,
        content_type: impl Into<String>,
        data: Vec<u8>,
    ) -> Result<String, SecurityError> {
        if self.entries.len() >= self.max_entries {
            return Err(SecurityError::LimitExceeded {
                resource: "blob_url_entries",
                actual: self.entries.len() + 1,
                limit: self.max_entries,
            });
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let origin_ser = creator_origin.serialize();
        let url = format!("blob:{origin_ser}/{id}");
        self.entries.insert(
            url.clone(),
            BlobEntry {
                creator_origin,
                content_type: content_type.into(),
                data,
            },
        );
        Ok(url)
    }

    /// Resolves `blob_url` only if `requester_origin` is strictly same-origin with its creator.
    ///
    /// # Errors
    /// Returns [`SecurityError::BlobAccessDenied`] if missing, revoked, or cross-origin.
    pub fn resolve(
        &self,
        blob_url: &str,
        requester_origin: &SecurityOrigin,
    ) -> Result<&BlobEntry, SecurityError> {
        let entry = self
            .entries
            .get(blob_url)
            .ok_or_else(|| SecurityError::BlobAccessDenied(format!("unknown blob '{blob_url}'")))?;
        if !entry.creator_origin.is_same_origin(requester_origin) {
            return Err(SecurityError::BlobAccessDenied(format!(
                "cross-origin blob access denied for requester '{}'",
                requester_origin.serialize()
            )));
        }
        Ok(entry)
    }

    /// Revokes a single blob URL if owned by `requester_origin`.
    pub fn revoke(&mut self, blob_url: &str, requester_origin: &SecurityOrigin) -> bool {
        let allowed = self
            .entries
            .get(blob_url)
            .is_some_and(|e| e.creator_origin.is_same_origin(requester_origin));
        if allowed {
            self.entries.remove(blob_url);
            true
        } else {
            false
        }
    }

    /// Revokes every blob owned by `origin` (used on document disposal).
    pub fn revoke_for_origin(&mut self, origin: &SecurityOrigin) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|_, e| !e.creator_origin.is_same_origin(origin));
        before - self.entries.len()
    }

    /// Returns the number of live registered blobs.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no blobs are live.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
