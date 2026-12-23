//! Scheme restrictions, sandboxed `file://` access policy, and redirect/subresource guards.

use std::path::{Path, PathBuf};

use crate::error::NetworkError;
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

/// Validates a redirect hop from `from` to `to`, blocking remote-to-`file://` transitions.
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
        let file = HelixUrl::parse("file:///C:/secret.txt").unwrap();
        assert!(validate_redirect(&http, &file, &policy).is_err());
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
