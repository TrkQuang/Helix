//! Scheme restrictions, sandboxed `file://` access policy, and redirect/subresource guards.

use std::path::{Path, PathBuf};

use helix_core::SecurityOrigin;

use crate::error::NetworkError;
use crate::http::HttpHeader;
use crate::url_util::HelixUrl;

/// Controls whether and where `file://` URLs are allowed to read local files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FileAccessPolicy {
    /// Default safe posture: all `file://` access is rejected.
    #[default]
    Disabled,
    /// Only canonicalized paths inside one of these root directories may be read.
    AllowedRoots(Vec<PathBuf>),
}

impl FileAccessPolicy {
    /// Validates and canonicalizes a `file://` URL target against this policy.
    ///
    /// # Errors
    /// Returns [`NetworkError::FileAccessDenied`] if disabled, missing, or outside allowed roots.
    pub fn validate_file_url(&self, url: &HelixUrl) -> Result<PathBuf, NetworkError> {
        let Self::AllowedRoots(roots) = self else {
            return Err(NetworkError::FileAccessDenied(String::from(
                "file:// access is disabled by policy",
            )));
        };
        let requested = url.to_file_path()?;
        let canonical = std::fs::canonicalize(&requested)
            .map_err(|e| NetworkError::FileIo(format!("{}: {e}", requested.display())))?;
        for root in roots {
            if let Ok(canon_root) = std::fs::canonicalize(root) {
                if canonical.starts_with(&canon_root) {
                    return Ok(canonical);
                }
            }
        }
        Err(NetworkError::FileAccessDenied(format!(
            "path '{}' escapes allowed roots",
            canonical.display()
        )))
    }

    /// Creates a policy permitting reads strictly within `dir`.
    pub fn allow_directory<P: AsRef<Path>>(dir: P) -> Self {
        Self::AllowedRoots(vec![dir.as_ref().to_path_buf()])
    }
}

/// Top-level URL scheme permissions enforced before every fetch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemePolicy {
    /// Allow `http://` fetches.
    pub allow_http: bool,
    /// Allow `https://` fetches.
    pub allow_https: bool,
    /// Allow `about:blank`.
    pub allow_about_blank: bool,
    /// Local filesystem access rules for `file://`.
    pub file_access: FileAccessPolicy,
}

impl SchemePolicy {
    /// Default browser policy: `http`, `https`, and `about:blank` enabled; `file://` disabled.
    pub const fn browser_default() -> Self {
        Self {
            allow_http: true,
            allow_https: true,
            allow_about_blank: true,
            file_access: FileAccessPolicy::Disabled,
        }
    }

    /// Validates whether `url`'s scheme is permitted under this policy.
    ///
    /// # Errors
    /// Returns [`NetworkError::UnsupportedScheme`] or [`NetworkError::FileAccessDenied`].
    pub fn validate_url(&self, url: &HelixUrl) -> Result<(), NetworkError> {
        match url.scheme() {
            "http" if self.allow_http => Ok(()),
            "https" if self.allow_https => Ok(()),
            "about" if self.allow_about_blank && url.is_about_blank() => Ok(()),
            "file" => {
                if matches!(self.file_access, FileAccessPolicy::Disabled) {
                    Err(NetworkError::FileAccessDenied(String::from(
                        "file:// access is disabled by policy",
                    )))
                } else {
                    Ok(())
                }
            }
            other => Err(NetworkError::UnsupportedScheme(other.to_owned())),
        }
    }
}

/// Validates a redirect hop from `from` to `to`, blocking remote-to-`file://` transitions
/// and `https://` to `http://` scheme downgrades.
///
/// # Errors
/// Returns [`NetworkError::SecurityBlocked`] or [`NetworkError::UnsupportedScheme`].
pub fn validate_redirect(
    from: &HelixUrl,
    to: &HelixUrl,
    policy: &SchemePolicy,
) -> Result<(), NetworkError> {
    if from.is_http_or_https() && to.is_file() {
        return Err(NetworkError::SecurityBlocked(format!(
            "remote origin '{from}' cannot redirect to file:// '{to}'"
        )));
    }
    if !to.is_http_or_https() {
        return Err(NetworkError::SecurityBlocked(format!(
            "HTTP redirect to non-HTTP(S) scheme '{}' is blocked",
            to.scheme()
        )));
    }
    if from.scheme() == "https" && to.scheme() == "http" {
        return Err(NetworkError::SecurityBlocked(format!(
            "HTTPS redirect downgrade from '{from}' to HTTP '{to}' is blocked"
        )));
    }
    policy.validate_url(to)
}

/// Validates a subresource URL (such as `<link rel="stylesheet">`) relative to `document_url`.
///
/// # Errors
/// Returns [`NetworkError::SecurityBlocked`] or [`NetworkError::UnsupportedScheme`].
pub fn validate_subresource_url(
    document_url: &HelixUrl,
    resource_url: &HelixUrl,
    policy: &SchemePolicy,
) -> Result<(), NetworkError> {
    if document_url.is_http_or_https() && resource_url.is_file() {
        return Err(NetworkError::SecurityBlocked(format!(
            "remote document '{document_url}' cannot load local file '{resource_url}'"
        )));
    }
    if document_url.is_about_blank() && resource_url.is_file() {
        return Err(NetworkError::SecurityBlocked(String::from(
            "about:blank cannot load local file:// subresources",
        )));
    }
    policy.validate_url(resource_url)
}

/// Returns `true` for Fetch Standard forbidden request headers that JS must not override.
pub fn is_forbidden_request_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("proxy-") || lower.starts_with("sec-") {
        return true;
    }
    matches!(
        lower.as_str(),
        "accept-charset"
            | "accept-encoding"
            | "access-control-request-headers"
            | "access-control-request-method"
            | "connection"
            | "content-length"
            | "cookie"
            | "cookie2"
            | "date"
            | "dnt"
            | "expect"
            | "host"
            | "keep-alive"
            | "origin"
            | "referer"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "via"
    )
}

/// Validates a JS `fetch()` target URL against the document URL and active [`SchemePolicy`].
///
/// # Errors
/// Returns [`NetworkError::SecurityBlocked`] or [`NetworkError::UnsupportedScheme`].
pub fn validate_js_fetch_request(
    document_url: &HelixUrl,
    target_url: &HelixUrl,
    policy: &SchemePolicy,
) -> Result<(), NetworkError> {
    if document_url.is_http_or_https() && target_url.is_file() {
        return Err(NetworkError::SecurityBlocked(format!(
            "remote document '{document_url}' cannot fetch file:// '{target_url}'"
        )));
    }
    if document_url.is_about_blank() && target_url.is_file() {
        return Err(NetworkError::SecurityBlocked(String::from(
            "about:blank cannot fetch local file:// resources",
        )));
    }
    if !target_url.is_http_or_https() && !target_url.is_about_blank() && !target_url.is_file() {
        return Err(NetworkError::UnsupportedScheme(
            target_url.scheme().to_owned(),
        ));
    }
    policy.validate_url(target_url)
}

/// Enforces Same-Origin Policy + explicit CORS `Access-Control-Allow-Origin` on JS `fetch()` responses.
///
/// # Errors
/// Returns [`NetworkError::SecurityBlocked`] when a cross-origin response omits a matching ACAO header.
pub fn validate_js_fetch_cors_response(
    doc_origin: &SecurityOrigin,
    resp_origin: &SecurityOrigin,
    resp_headers: &[HttpHeader],
) -> Result<(), NetworkError> {
    if doc_origin == resp_origin {
        return Ok(());
    }
    let doc_ser = doc_origin.serialize();
    let allowed = resp_headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("access-control-allow-origin"))
        .map(|h| h.value.trim());
    match allowed {
        Some("*") => Ok(()),
        Some(v) if doc_ser != "null" && v.eq_ignore_ascii_case(&doc_ser) => Ok(()),
        Some(v) => Err(NetworkError::SecurityBlocked(format!(
            "CORS blocked: Access-Control-Allow-Origin '{v}' does not match origin '{doc_ser}'"
        ))),
        None => Err(NetworkError::SecurityBlocked(format!(
            "CORS blocked: missing Access-Control-Allow-Origin header for origin '{doc_ser}'"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_unsafe_schemes_and_remote_to_file_transitions() {
        let policy = SchemePolicy::browser_default();
        assert!(policy
            .validate_url(&HelixUrl::parse("javascript:alert(1)").unwrap())
            .is_err());
        assert!(policy
            .validate_url(&HelixUrl::parse("data:text/html,hi").unwrap())
            .is_err());
        assert!(policy
            .validate_url(&HelixUrl::parse("file:///etc/passwd").unwrap())
            .is_err());

        let http = HelixUrl::parse("http://example.com/a").unwrap();
        let https = HelixUrl::parse("https://example.com/a").unwrap();
        let file = HelixUrl::parse("file:///C:/secret.txt").unwrap();
        assert!(validate_redirect(&http, &file, &policy).is_err());
        assert!(validate_redirect(&https, &http, &policy).is_err());
        assert!(validate_redirect(&http, &https, &policy).is_ok());
        assert!(validate_redirect(&https, &https, &policy).is_ok());
        assert!(validate_subresource_url(&http, &file, &policy).is_err());
    }

    #[test]
    fn file_policy_blocks_path_traversal() {
        let dir = std::env::temp_dir().join("helix_sec_policy_test");
        let allowed = dir.join("allowed");
        let outside = dir.join("secret.txt");
        let _ = std::fs::create_dir_all(&allowed);
        let inside = allowed.join("page.html");
        std::fs::write(&inside, "<h1>ok</h1>").unwrap();
        std::fs::write(&outside, "secret").unwrap();

        let policy = FileAccessPolicy::allow_directory(&allowed);
        let ok_url = HelixUrl::parse(&format!(
            "file:///{}",
            inside
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        ))
        .unwrap();
        assert!(policy.validate_file_url(&ok_url).is_ok());

        let bad_url = ok_url.resolve_relative("../secret.txt").unwrap();
        assert!(policy.validate_file_url(&bad_url).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
