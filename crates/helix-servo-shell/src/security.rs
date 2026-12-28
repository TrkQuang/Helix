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
        if trimmed.chars().any(char::is_control) {
            return NavigationDecision::Deny(String::from(
                "URL contains disallowed control characters",
            ));
        }
        if trimmed.eq_ignore_ascii_case(NEW_TAB_URL) {
            return NavigationDecision::InternalPage;
        }
        // Check explicit dangerous schemes before generic URL parsing so diagnostics are clear.
        let lower = trimmed.to_ascii_lowercase();
        for forbidden in [
            "javascript:",
            "vbscript:",
            "data:text/html",
            "data:application/xhtml+xml",
            "data:image/svg+xml",
        ] {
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
        if parsed.is_file() {
            if let Err(reason) = validate_local_file_url_syntax(trimmed) {
                return NavigationDecision::Deny(reason.to_owned());
            }
            if let Err(err) = self.policy.file_access.validate_file_url(&parsed) {
                return NavigationDecision::Deny(err.to_string());
            }
        }
        NavigationDecision::Allow
    }

    /// Validates a `url::Url` emitted by Servo's `WebViewDelegate::request_navigation`.
    pub fn evaluate_url_str(&self, url: &str) -> NavigationDecision {
        self.evaluate(url)
    }
}

/// Windows reserved device basenames that must never be used directly as download filenames.
const RESERVED_WINDOWS_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
    "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9",
];

/// Executable or script extensions flagged as dangerous when downloading files on Windows.
const DANGEROUS_DOWNLOAD_EXTENSIONS: &[&str] = &[
    "exe", "msi", "msp", "msc", "com", "pif", "cpl", "reg", "bat", "cmd", "ps1", "psm1", "psd1",
    "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "scr", "scf", "lnk", "jar", "dll",
];

/// Maximum character length preserved by [`sanitize_download_filename`].
const MAX_DOWNLOAD_FILENAME_CHARS: usize = 180;

/// Checks whether `ch` is a Unicode bidirectional control or zero-width character used for
/// extension spoofing.
const fn is_bidi_or_zero_width_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// Returns `true` if `stem` (without extension) matches a reserved Windows DOS device name.
fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    RESERVED_WINDOWS_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

/// Sanitizes an untrusted download filename so it cannot escape the download directory or abuse
/// Windows reserved device names, trailing dots/spaces, control characters, or bidi overrides.
pub fn sanitize_download_filename(raw: &str) -> String {
    // Strip path components on both POSIX and Windows separators.
    let base = raw
        .rsplit(['/', '\\'])
        .find(|seg| !seg.trim().is_empty())
        .unwrap_or("");

    let mut cleaned = String::with_capacity(base.len().min(MAX_DOWNLOAD_FILENAME_CHARS));
    for ch in base.chars() {
        if ch.is_control() || is_bidi_or_zero_width_control(ch) {
            continue;
        }
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }

    // Trim leading/trailing spaces and trailing dots (Windows strips these during path resolution,
    // which otherwise lets attackers bypass extension checks).
    let trimmed = cleaned
        .trim_matches(|c: char| c == ' ' || c == '\t')
        .trim_end_matches(['.', ' ', '\t']);

    // Reject pure traversal segments and collapse any embedded `..` sequences.
    let collapsed = if trimmed.contains("..") {
        trimmed.replace("..", "_")
    } else {
        trimmed.to_owned()
    };
    let final_base = collapsed
        .trim_matches([' ', '\t'])
        .trim_end_matches(['.', ' ', '\t']);

    let mut safe =
        if final_base.is_empty() || final_base == "." || final_base.chars().all(|c| c == '_') {
            String::from("download")
        } else {
            final_base.to_owned()
        };

    if is_reserved_windows_name(&safe) {
        safe.insert(0, '_');
    }

    // Bound filename length while preserving the trailing extension when feasible.
    if safe.chars().count() > MAX_DOWNLOAD_FILENAME_CHARS {
        let ext = safe
            .rfind('.')
            .map(|idx| &safe[idx..])
            .filter(|e| e.len() <= 16)
            .unwrap_or("");
        let keep = MAX_DOWNLOAD_FILENAME_CHARS.saturating_sub(ext.chars().count());
        let mut truncated: String = safe.chars().take(keep).collect();
        truncated.push_str(ext);
        safe = truncated.trim_end_matches(['.', ' ', '\t']).to_owned();
        if safe.is_empty() {
            return String::from("download");
        }
    }

    safe
}

/// Classifies whether `filename` ends with a dangerous executable/script extension after
/// sanitization (blocking trailing-dot/space/bidi spoofing bypasses).
pub fn is_dangerous_download_extension(filename: &str) -> bool {
    let safe = sanitize_download_filename(filename);
    let Some(dot_idx) = safe.rfind('.') else {
        return false;
    };
    let ext = &safe[dot_idx + 1..];
    DANGEROUS_DOWNLOAD_EXTENSIONS
        .iter()
        .any(|dangerous| ext.eq_ignore_ascii_case(dangerous))
}

/// Rejects `file://` URLs targeting remote UNC hosts, Windows device namespaces, or NUL bytes
/// before touching the filesystem (`std::fs::canonicalize`).
fn validate_local_file_url_syntax(raw: &str) -> Result<(), &'static str> {
    if raw.contains('\0') {
        return Err("NUL byte in file:// URL is blocked");
    }
    let lower_norm = raw.to_ascii_lowercase().replace('\\', "/");
    if lower_norm.starts_with("file:////") {
        return Err("UNC or Windows device file:// path is blocked");
    }
    if lower_norm.contains("%00") {
        return Err("NUL byte in file:// URL is blocked");
    }
    let parsed = url::Url::parse(raw).map_err(|_| "malformed file:// URL")?;
    if parsed.scheme() != "file" {
        return Err("not a file:// URL");
    }
    if let Some(host) = parsed.host_str() {
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            return Err("remote UNC file:// host is blocked");
        }
    }
    let path_norm = parsed
        .path()
        .to_ascii_lowercase()
        .replace("%5c", "/")
        .replace('\\', "/");
    if path_norm.starts_with("//")
        || path_norm.contains("//./")
        || path_norm.contains("//?/")
        || path_norm.starts_with("/./")
        || path_norm.starts_with("/?/")
    {
        return Err("UNC or Windows device file:// path is blocked");
    }
    Ok(())
}

/// Evaluates whether a `file://` URL is explicitly allowed under `policy`.
///
/// Always returns `false` for non-`file://` URLs, malformed URLs, UNC/device paths, NUL smuggling,
/// [`helix_network::FileAccessPolicy::Disabled`], nonexistent paths, and paths escaping configured
/// `AllowedRoots`.
pub fn is_file_url_allowed(raw_url: &str, policy: &SchemePolicy) -> bool {
    let trimmed = raw_url.trim();
    let Ok(parsed) = HelixUrl::parse(trimmed) else {
        return false;
    };
    if !parsed.is_file() {
        return false;
    }
    if validate_local_file_url_syntax(trimmed).is_err() {
        return false;
    }
    policy.file_access.validate_file_url(&parsed).is_ok()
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
