//! Internal `helix://about` and `helix://diagnostics` page models and zero-secret
//! diagnostic bundle export.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero regex, zero network traffic, zero web-origin
//! privileges. Diagnostic exports aggressively redact cookies, auth headers, passwords,
//! vault entries, tokens, browsing history, and URL paths/queries/fragments.

use std::fmt::Write as _;
use std::path::Path;

use crate::user_data::atomic_write_text;

/// Internal About page URL.
pub const ABOUT_URL: &str = "helix://about";

/// Internal Diagnostics page URL.
pub const DIAGNOSTICS_URL: &str = "helix://diagnostics";

/// Current Helix Browser beta version label displayed on `helix://about`.
pub const HELIX_VERSION_LABEL: &str = "0.17.0-beta";

/// Embedded Servo engine version label displayed on `helix://about`.
pub const SERVO_VERSION_LABEL: &str = "0.9.0";

/// Default sandbox posture summary displayed on `helix://about`.
pub const SANDBOX_SUMMARY_LABEL: &str = "AppContainer Caps=0, Low IL, Job 512 MiB";

/// Maximum extra notes length accepted into a diagnostic bundle (bytes).
pub const MAX_EXTRA_NOTES_BYTES: usize = 8192;

/// Placeholder replacing any redacted secret, header, or unsafe URL.
pub const REDACTED_TOKEN: &str = "[REDACTED]";

/// Classifies recognized internal `helix://` chrome pages.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InternalPageKind {
    /// `helix://newtab`
    NewTab,
    /// `helix://about`
    About,
    /// `helix://diagnostics`
    Diagnostics,
}

impl InternalPageKind {
    /// Parses `url` into an [`InternalPageKind`] when it matches a built-in Helix page.
    pub fn from_url(url: &str) -> Option<Self> {
        let trimmed = url.trim();
        if trimmed.eq_ignore_ascii_case(crate::chrome::NEW_TAB_URL) {
            Some(Self::NewTab)
        } else if trimmed.eq_ignore_ascii_case(ABOUT_URL) {
            Some(Self::About)
        } else if trimmed.eq_ignore_ascii_case(DIAGNOSTICS_URL) {
            Some(Self::Diagnostics)
        } else {
            None
        }
    }

    /// Canonical lowercase internal URL.
    pub const fn url(self) -> &'static str {
        match self {
            Self::NewTab => crate::chrome::NEW_TAB_URL,
            Self::About => ABOUT_URL,
            Self::Diagnostics => DIAGNOSTICS_URL,
        }
    }

    /// Default tab title for this internal page.
    pub const fn title(self) -> &'static str {
        match self {
            Self::NewTab => crate::chrome::NEW_TAB_TITLE,
            Self::About => "Giới thiệu Helix",
            Self::Diagnostics => "Chẩn đoán hệ thống",
        }
    }
}

/// Returns `true` for internal zero-privilege pages (`helix://newtab`, `helix://about`,
/// `helix://diagnostics`).
pub fn is_internal_helix_url(url: &str) -> bool {
    InternalPageKind::from_url(url).is_some()
}

/// Metadata displayed on the `helix://about` internal page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutPageInfo {
    /// Helix browser version (e.g. `"0.17.0-beta"`).
    pub helix_version: String,
    /// Servo web engine version (e.g. `"0.9.0"`).
    pub servo_version: String,
    /// Platform & subsystem label (e.g. `"Windows x64 GUI subsystem"`).
    pub platform_label: String,
    /// Sandbox posture summary (`"AppContainer Caps=0, Low IL, Job 512 MiB"`).
    pub sandbox_summary: String,
    /// Active GPU adapter name (or `"CPU Software"`).
    pub gpu_adapter: String,
    /// Windows Media Foundation hardware decode status summary.
    pub wmf_hw_decode_status: String,
    /// Whether Helix is currently registered as default browser for the user.
    pub default_browser_registered: bool,
    /// Opt-in update checker toggle state (default `false`).
    pub check_updates_opt_in: bool,
    /// Human-readable latest update check status (read-only).
    pub update_status: String,
}

impl Default for AboutPageInfo {
    fn default() -> Self {
        let platform_label = if cfg!(windows) {
            format!("Windows {} GUI subsystem", std::env::consts::ARCH)
        } else {
            format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
        };
        Self {
            helix_version: String::from(HELIX_VERSION_LABEL),
            servo_version: String::from(SERVO_VERSION_LABEL),
            platform_label,
            sandbox_summary: String::from(SANDBOX_SUMMARY_LABEL),
            gpu_adapter: String::from("Unknown"),
            wmf_hw_decode_status: String::from("Chưa kiểm tra"),
            default_browser_registered: false,
            check_updates_opt_in: false,
            update_status: String::from("Tắt (chỉ kiểm tra khi bật tùy chọn)"),
        }
    }
}

/// Memory footprint entry for one process shown on `helix://diagnostics`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessMemEntry {
    /// OS process identifier.
    pub pid: u32,
    /// Process role (`browser`, `renderer`, `media`, `gpu`, `other`).
    pub role: String,
    /// Unshared private committed bytes.
    pub private_bytes: u64,
    /// Working set bytes.
    pub working_set_bytes: u64,
}

/// Point-in-time diagnostics snapshot rendered on `helix://diagnostics` and sanitized on export.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticsSnapshot {
    /// Helix version label.
    pub helix_version: String,
    /// Servo version label.
    pub servo_version: String,
    /// OS and architecture description.
    pub os_arch: String,
    /// Active rendering backend label (e.g. `"gpu-wgl-d3d11"` or `"cpu-software"`).
    pub render_backend: String,
    /// GPU adapter description.
    pub gpu_adapter: String,
    /// WMF hardware decode status string.
    pub wmf_hw_decode_status: String,
    /// Sandbox posture summary.
    pub sandbox_summary: String,
    /// Active tab count.
    pub tab_count: usize,
    /// Optional active tab URL (ALWAYS sanitized to `scheme://host` or `[REDACTED]` on export).
    pub active_tab_url: Option<String>,
    /// Open tab URLs (ALWAYS sanitized to `scheme://host` or `[REDACTED]` on export).
    pub open_tab_urls: Vec<String>,
    /// Per-process memory accounting entries.
    pub processes: Vec<ProcessMemEntry>,
    /// Recent console/log lines (ALWAYS scrubbed through [`strip_sensitive_kv_lines`] on export).
    pub recent_logs: Vec<String>,
    /// Cumulative number of blocked requests by Helix Shields in this session.
    pub shields_session_blocked: u64,
    /// Number of active adblock rules loaded.
    pub shields_active_rules: usize,
    /// Whether this snapshot was taken in Private or Guest mode.
    pub private_or_guest: bool,
    /// Raw sensitive fields that MUST NEVER appear in exported JSON bundles.
    pub cookie_header: Option<String>,
    /// Raw auth header that MUST NEVER appear in exported JSON bundles.
    pub authorization_header: Option<String>,
    /// Raw password/vault count or text that MUST NEVER leak in exported JSON bundles.
    pub vault_entries_raw: Vec<String>,
    /// Raw browsing history that MUST NEVER appear in exported JSON bundles.
    pub browsing_history_raw: Vec<String>,
    /// Raw session token that MUST NEVER appear in exported JSON bundles.
    pub session_token: Option<String>,
}

/// Sanitizes a URL for safe diagnostic export.
///
/// Strips userinfo, path, query string, and fragment — keeping only `scheme://host`
/// for `http`/`https` or canonical `helix://<page>` for internal pages, and returning
/// `[REDACTED]` for everything else (including `file://`, `data:`, credentials-bearing
/// or malformed URLs).
pub fn sanitize_url_for_diagnostics(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return String::from(REDACTED_TOKEN);
    }
    if let Some(kind) = InternalPageKind::from_url(trimmed) {
        return String::from(kind.url());
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return String::from(REDACTED_TOKEN);
    };
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https") {
        return String::from(REDACTED_TOKEN);
    }
    let Some(host) = parsed.host_str() else {
        return String::from(REDACTED_TOKEN);
    };
    if host.is_empty() {
        return String::from(REDACTED_TOKEN);
    }
    format!("{scheme}://{host}")
}

/// Case-insensitive sensitive key/value markers redacted line-by-line (zero regex).
const SENSITIVE_MARKERS: &[&str] = &[
    "cookie:",
    "cookie=",
    "set-cookie:",
    "set-cookie=",
    "authorization:",
    "authorization=",
    "proxy-authorization:",
    "password=",
    "password:",
    "passwd=",
    "passwd:",
    "token=",
    "token:",
    "access_token=",
    "refresh_token=",
    "id_token=",
    "x-auth-token:",
    "bearer ",
    "secret=",
    "secret:",
    "api_key=",
    "api_key:",
    "api-key:",
    "apikey=",
    "session=",
    "sessionid=",
    "sid=",
    "vault:",
    "history:",
    "\"cookie\":",
    "\"set-cookie\":",
    "\"authorization\":",
    "\"password\":",
    "\"passwd\":",
    "\"token\":",
    "\"access_token\":",
    "\"refresh_token\":",
    "\"id_token\":",
    "\"secret\":",
    "\"api_key\":",
    "\"apikey\":",
];

/// Returns `true` when `line` contains a sensitive credential/cookie/token marker.
fn line_has_sensitive_marker(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    SENSITIVE_MARKERS.iter().any(|m| lower.contains(m))
}

/// Scrubs sensitive lines (`cookie:`, `set-cookie:`, `authorization:`, `password=`, `token=`,
/// `bearer `, `secret=`, etc.) and embedded URLs with paths/queries from free-form text.
///
/// Zero regex implementation using deterministic byte/char scanning.
pub fn strip_sensitive_kv_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_EXTRA_NOTES_BYTES));
    for (idx, line) in text.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if line_has_sensitive_marker(line) {
            out.push_str(REDACTED_TOKEN);
        } else {
            out.push_str(&sanitize_inline_urls(line));
        }
    }
    out
}

/// Replaces inline `http://...`, `https://...`, `file://...`, `data:...`, and `ftp://...`
/// substrings in a single log/note line with [`sanitize_url_for_diagnostics`], preserving
/// surrounding delimiters (whitespace, quotes, parentheses, brackets, commas, semicolons).
fn sanitize_inline_urls(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        let next_pos = [
            "http://", "https://", "file://", "data:", "ftp://",
        ]
        .iter()
        .filter_map(|scheme| lower.find(scheme))
        .min();
        let Some(start) = next_pos else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';'
                    )
            })
            .unwrap_or(tail.len());
        out.push_str(&sanitize_url_for_diagnostics(&tail[..end]));
        rest = &tail[end..];
    }
    out
}

/// Escapes a string as a valid JSON string literal body (RFC 8259).
fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Produces a strictly sanitized JSON diagnostic bundle ready for user inspection and export.
///
/// Guarantees:
/// - Cookies, authorization headers, passwords, vault entries, session tokens, and browsing
///   history are ALWAYS replaced with `[REDACTED]` or omitted.
/// - Every URL is stripped to `scheme://host` (or `[REDACTED]`).
/// - Recent log lines and `extra_notes` pass through [`strip_sensitive_kv_lines`].
pub fn sanitize_diagnostic_bundle(raw_input: &DiagnosticsSnapshot, extra_notes: &str) -> String {
    let truncated_notes = if extra_notes.len() > MAX_EXTRA_NOTES_BYTES {
        let mut end = MAX_EXTRA_NOTES_BYTES;
        while !extra_notes.is_char_boundary(end) {
            end -= 1;
        }
        &extra_notes[..end]
    } else {
        extra_notes
    };
    let clean_notes = strip_sensitive_kv_lines(truncated_notes);

    let mut out = String::with_capacity(2048);
    out.push_str("{\n");
    out.push_str("  \"schema\": \"helix.diagnostics.v1\",\n");
    out.push_str("  \"helix_version\": ");
    push_json_str(
        &mut out,
        if raw_input.helix_version.is_empty() {
            HELIX_VERSION_LABEL
        } else {
            &raw_input.helix_version
        },
    );
    out.push_str(",\n  \"servo_version\": ");
    push_json_str(
        &mut out,
        if raw_input.servo_version.is_empty() {
            SERVO_VERSION_LABEL
        } else {
            &raw_input.servo_version
        },
    );
    out.push_str(",\n  \"os_arch\": ");
    push_json_str(&mut out, &raw_input.os_arch);
    out.push_str(",\n  \"render_backend\": ");
    push_json_str(&mut out, &raw_input.render_backend);
    out.push_str(",\n  \"gpu_adapter\": ");
    push_json_str(&mut out, &raw_input.gpu_adapter);
    out.push_str(",\n  \"wmf_hw_decode_status\": ");
    push_json_str(&mut out, &raw_input.wmf_hw_decode_status);
    out.push_str(",\n  \"sandbox_summary\": ");
    push_json_str(&mut out, &raw_input.sandbox_summary);
    let _ = write!(out, ",\n  \"tab_count\": {}", raw_input.tab_count);
    out.push_str(",\n  \"active_tab_origin\": ");
    match raw_input.active_tab_url.as_deref() {
        Some(u) => push_json_str(&mut out, &sanitize_url_for_diagnostics(u)),
        None => out.push_str("null"),
    }
    out.push_str(",\n  \"open_tab_origins\": [");
    for (i, u) in raw_input.open_tab_urls.iter().take(100).enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        push_json_str(&mut out, &sanitize_url_for_diagnostics(u));
    }
    out.push_str("],\n  \"processes\": [");
    for (i, p) in raw_input.processes.iter().take(64).enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "\n    {{\"pid\": {}, \"role\": ",
            p.pid
        );
        push_json_str(&mut out, &p.role);
        let _ = write!(
            out,
            ", \"private_bytes\": {}, \"working_set_bytes\": {}}}",
            p.private_bytes, p.working_set_bytes
        );
    }
    if !raw_input.processes.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("],\n  \"shields\": {\"session_blocked\": ");
    let _ = write!(
        out,
        "{}, \"active_rules\": {}}},",
        raw_input.shields_session_blocked, raw_input.shields_active_rules
    );
    let _ = write!(
        out,
        "\n  \"private_or_guest\": {},",
        raw_input.private_or_guest
    );
    out.push_str("\n  \"redacted_categories\": {");
    let _ = write!(
        out,
        "\"cookies\": \"{REDACTED_TOKEN}\", \"authorization\": \"{REDACTED_TOKEN}\", \"passwords\": \"{REDACTED_TOKEN}\", \"vault\": \"{REDACTED_TOKEN}\", \"tokens\": \"{REDACTED_TOKEN}\", \"history\": \"{REDACTED_TOKEN}\""
    );
    out.push_str("},\n  \"recent_logs\": [");
    for (i, line) in raw_input.recent_logs.iter().take(100).enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        push_json_str(&mut out, &strip_sensitive_kv_lines(line));
    }
    out.push_str("],\n  \"extra_notes\": ");
    push_json_str(&mut out, &clean_notes);
    out.push_str("\n}\n");
    out
}

/// Formats bytes concisely as MiB with one decimal place (e.g. `"142.3 MiB"`).
pub fn format_mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

/// Writes a sanitized diagnostic bundle atomically to `path`, refusing symlinks.
///
/// Returns the byte count written.
pub fn export_diagnostic_bundle(
    path: &Path,
    snapshot: &DiagnosticsSnapshot,
    extra_notes: &str,
) -> Result<usize, String> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(String::from(
            "refusing to overwrite symlink target during diagnostic export",
        ));
    }
    let json = sanitize_diagnostic_bundle(snapshot, extra_notes);
    atomic_write_text(path, &json)?;
    Ok(json.len())
}
