//! WHATWG URL parsing, normalization, relative resolution, and `SecurityOrigin` mapping.

use std::fmt;
use std::path::PathBuf;

use helix_core::{OriginGenerator, SecurityOrigin};
use url::Url;

use crate::error::NetworkError;

/// Validated, normalized URL wrapper backed by the `url` crate (WHATWG URL Standard).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HelixUrl(Url);

impl HelixUrl {
    /// Returns the canonical `about:blank` URL.
    #[allow(clippy::missing_panics_doc)]
    pub fn about_blank() -> Self {
        Self(Url::parse("about:blank").expect("static about:blank is valid"))
    }

    /// Parses an absolute URL string.
    ///
    /// # Errors
    /// Returns [`NetworkError::InvalidUrl`] if parsing fails.
    pub fn parse(raw: &str) -> Result<Self, NetworkError> {
        let trimmed = raw.trim();
        Url::parse(trimmed)
            .map(Self)
            .map_err(|e| NetworkError::InvalidUrl(format!("'{trimmed}': {e}")))
    }

    /// Parses user-entered address-bar text (adds `https://` when scheme is omitted,
    /// or `http://` for `localhost` / loopback IP literals).
    ///
    /// # Errors
    /// Returns [`NetworkError::InvalidUrl`] for empty or malformed inputs.
    pub fn parse_address_bar_input(raw: &str) -> Result<Self, NetworkError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(NetworkError::InvalidUrl(String::from("empty URL")));
        }
        if let Ok(parsed) = Url::parse(trimmed) {
            // Avoid treating "localhost:8080" as scheme "localhost" unless it has "://" or is "about:".
            let s = parsed.scheme();
            if s == "about" || trimmed.contains("://") || s == "file" {
                return Ok(Self(parsed));
            }
            if s == "localhost" || s == "127.0.0.1" {
                return Self::parse(&format!("http://{trimmed}"));
            }
            return Ok(Self(parsed));
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "localhost"
            || lower.starts_with("localhost:")
            || lower.starts_with("localhost/")
            || lower.starts_with("127.0.0.1")
            || lower.starts_with("[::1]")
        {
            Self::parse(&format!("http://{trimmed}"))
        } else {
            Self::parse(&format!("https://{trimmed}"))
        }
    }

    /// Resolves `reference` relative to `self` (e.g. `<link href="../app.css">`).
    ///
    /// # Errors
    /// Returns [`NetworkError::InvalidUrl`] if resolution fails.
    pub fn resolve_relative(&self, reference: &str) -> Result<Self, NetworkError> {
        self.0
            .join(reference.trim())
            .map(Self)
            .map_err(|e| NetworkError::InvalidUrl(format!("relative '{reference}': {e}")))
    }

    /// Returns the lowercased URL scheme (e.g. `"http"`, `"https"`, `"about"`, `"file"`).
    pub fn scheme(&self) -> &str {
        self.0.scheme()
    }

    /// Returns `true` if the scheme is `http` or `https`.
    pub fn is_http_or_https(&self) -> bool {
        matches!(self.scheme(), "http" | "https")
    }

    /// Returns `true` if the scheme is `https`.
    pub fn is_https(&self) -> bool {
        self.scheme() == "https"
    }

    /// Returns `true` if this URL represents `about:blank`.
    pub fn is_about_blank(&self) -> bool {
        self.scheme() == "about" && self.0.path() == "blank"
    }

    /// Returns `true` if the scheme is `file`.
    pub fn is_file(&self) -> bool {
        self.scheme() == "file"
    }

    /// Returns the host string (without brackets for IPv6), if present.
    pub fn host_str(&self) -> Option<&str> {
        self.0.host_str()
    }

    /// Returns the effective port (`80` for `http`, `443` for `https`), if applicable.
    pub fn port_or_known_default(&self) -> Option<u16> {
        self.0.port_or_known_default()
    }

    /// Returns the request target (`path` + optional `?query`) used on the HTTP/1.1 wire.
    pub fn request_target(&self) -> String {
        let mut target = if self.0.path().is_empty() {
            String::from("/")
        } else {
            self.0.path().to_owned()
        };
        if let Some(q) = self.0.query() {
            target.push('?');
            target.push_str(q);
        }
        target
    }

    /// Returns the `Host` HTTP header value (omitting default port).
    pub fn host_header(&self) -> Option<String> {
        let host = self.0.host_str()?;
        match self.0.port() {
            Some(port) => Some(format!("{host}:{port}")),
            None => Some(host.to_owned()),
        }
    }

    /// Returns the URL fragment (after `#`), if any.
    pub fn fragment(&self) -> Option<&str> {
        self.0.fragment()
    }

    /// Returns the full serialized URL string.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Converts a `file://` URL to a local filesystem path.
    ///
    /// # Errors
    /// Returns [`NetworkError::FileAccessDenied`] if conversion fails.
    pub fn to_file_path(&self) -> Result<PathBuf, NetworkError> {
        self.0
            .to_file_path()
            .map_err(|()| NetworkError::FileAccessDenied(format!("invalid file URL: {}", self.0)))
    }

    /// Returns `true` if `self` and `other` differ only by their `#fragment`.
    pub fn is_same_document_as(&self, other: &Self) -> bool {
        let mut a = self.0.clone();
        let mut b = other.0.clone();
        a.set_fragment(None);
        b.set_fragment(None);
        a == b
    }

    /// Computes the [`SecurityOrigin`] for this URL (`Opaque` for `about:`/`file://`).
    pub fn origin(&self, gen: &mut OriginGenerator) -> SecurityOrigin {
        if self.is_http_or_https() {
            if let Some(host) = self.0.host_str() {
                if let Ok(origin) = SecurityOrigin::tuple(self.scheme(), host, self.0.port()) {
                    return origin;
                }
            }
        }
        gen.new_opaque()
    }
}

impl fmt::Display for HelixUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_resolves_relative_urls() {
        let base = HelixUrl::parse("HTTPS://Example.COM:443/docs/index.html?a=1#top").unwrap();
        assert_eq!(base.as_str(), "https://example.com/docs/index.html?a=1#top");
        assert_eq!(base.request_target(), "/docs/index.html?a=1");
        assert_eq!(base.host_header().as_deref(), Some("example.com"));
        let rel = base.resolve_relative("../css/app.css").unwrap();
        assert_eq!(rel.as_str(), "https://example.com/css/app.css");
        let same = base.resolve_relative("#bottom").unwrap();
        assert!(base.is_same_document_as(&same));
        assert!(!base.is_same_document_as(&rel));
    }

    #[test]
    fn address_bar_infers_scheme_safely() {
        assert_eq!(
            HelixUrl::parse_address_bar_input("localhost:8080/test")
                .unwrap()
                .as_str(),
            "http://localhost:8080/test"
        );
        assert_eq!(
            HelixUrl::parse_address_bar_input("example.com")
                .unwrap()
                .as_str(),
            "https://example.com/"
        );
        assert!(HelixUrl::parse_address_bar_input("about:blank")
            .unwrap()
            .is_about_blank());
        assert!(HelixUrl::parse_address_bar_input("   ").is_err());
    }

    #[test]
    fn origin_mapping_normalizes_http_and_isolates_opaque() {
        let mut gen = OriginGenerator::new();
        let a = HelixUrl::parse("http://EXAMPLE.COM:80/a").unwrap();
        let b = HelixUrl::parse("http://example.com/b").unwrap();
        assert!(a.origin(&mut gen).is_same_origin(&b.origin(&mut gen)));

        let blank = HelixUrl::about_blank();
        assert!(blank.origin(&mut gen).is_opaque());
    }
}
