//! Strictly opt-in, read-only HTTPS update checker for Helix Browser.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero regex, zero external JSON deps.
//! NEVER downloads, saves, or executes installers — only fetches and validates
//! a bounded JSON manifest (max 64 KiB) over verified TLS (`rustls` + `webpki-roots`).

use std::time::Duration;

use helix_network::{
    build_default_tls_config, http_fetch_with_options, CancellationToken, FileAccessPolicy,
    HelixUrl, HttpHeader, HttpMethod, NetworkLimits, SchemePolicy,
};

/// Maximum permitted update manifest payload size (64 KiB).
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;

/// Maximum permitted length for `release_url` or `manifest_url`.
const MAX_URL_BYTES: usize = 2048;

/// Default HTTPS release manifest URL (only queried when user opts in or clicks check).
pub const DEFAULT_UPDATE_MANIFEST_URL: &str =
    "https://github.com/TrkQuang/Helix/releases/latest/download/helix-update-manifest.json";

/// Parsed SemVer 2.0.0 version identifier (`major.minor.patch[-prerelease]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemVer {
    /// Major version number.
    pub major: u64,
    /// Minor version number.
    pub minor: u64,
    /// Patch version number.
    pub patch: u64,
    /// Optional dot-separated prerelease tag (e.g. `"beta"` or `"rc.1"`).
    pub prerelease: Option<String>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)) {
            std::cmp::Ordering::Equal => compare_prerelease(
                self.prerelease.as_deref(),
                other.prerelease.as_deref(),
            ),
            ord => ord,
        }
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Compares optional SemVer prerelease strings (`None` > `Some(_)`).
fn compare_prerelease(a: Option<&str>, b: Option<&str>) -> std::cmp::Ordering {
    match (a, b) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(la), Some(lb)) => {
            let mut ia = la.split('.');
            let mut ib = lb.split('.');
            loop {
                match (ia.next(), ib.next()) {
                    (None, None) => return std::cmp::Ordering::Equal,
                    (None, Some(_)) => return std::cmp::Ordering::Less,
                    (Some(_), None) => return std::cmp::Ordering::Greater,
                    (Some(pa), Some(pb)) => {
                        let na = pa.parse::<u64>().ok();
                        let nb = pb.parse::<u64>().ok();
                        let ord = match (na, nb) {
                            (Some(x), Some(y)) => x.cmp(&y),
                            (Some(_), None) => std::cmp::Ordering::Less,
                            (None, Some(_)) => std::cmp::Ordering::Greater,
                            (None, None) => pa.cmp(pb),
                        };
                        if ord != std::cmp::Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

/// Zero-regex SemVer 2.0.0 parser accepting an optional leading `'v'` and optional `+build`.
pub fn parse_semver(raw: &str) -> Result<SemVer, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(String::from("empty version string"));
    }
    let no_v = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let no_build = no_v.split('+').next().unwrap_or(no_v);
    let (core, prerelease) = match no_build.split_once('-') {
        Some((c, pre)) => {
            if pre.is_empty()
                || pre.split('.').any(|seg| {
                    seg.is_empty()
                        || !seg
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
            {
                return Err(format!("invalid prerelease identifier in '{raw}'"));
            }
            (c, Some(pre.to_owned()))
        }
        None => (no_build, None),
    };
    let mut parts = core.split('.');
    let (Some(maj_s), Some(min_s), Some(pat_s), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(format!("expected major.minor.patch in '{raw}'"));
    };
    let parse_num = |s: &str| -> Result<u64, String> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("invalid numeric component '{s}' in '{raw}'"));
        }
        if s.len() > 1 && s.starts_with('0') {
            return Err(format!("leading zero not allowed in '{raw}'"));
        }
        s.parse::<u64>()
            .map_err(|_| format!("numeric overflow in '{raw}'"))
    };
    Ok(SemVer {
        major: parse_num(maj_s)?,
        minor: parse_num(min_s)?,
        patch: parse_num(pat_s)?,
        prerelease,
    })
}

/// Returns `true` when `candidate` is strictly newer than `current` per SemVer 2.0.0.
pub fn is_newer_version(current: &str, candidate: &str) -> Result<bool, String> {
    let cur = parse_semver(current)?;
    let cand = parse_semver(candidate)?;
    Ok(cand > cur)
}

/// Validates that `digest` is strictly 64 ASCII hexadecimal characters (SHA-256).
pub fn is_valid_sha256_hex(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Validates a strict `https://` URL with no userinfo, no control chars, and bounded length.
pub fn validate_https_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_URL_BYTES {
        return Err(String::from("URL is empty or exceeds length limit"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(String::from("URL contains disallowed control characters"));
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("invalid URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err(String::from("only strict https:// URLs are permitted"));
    }
    if !parsed.has_host() || parsed.host_str().is_none_or(str::is_empty) {
        return Err(String::from("URL missing host"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(String::from("URL must not contain embedded credentials"));
    }
    Ok(parsed.to_string())
}

/// Validated metadata for an available Helix Browser release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateManifest {
    /// Release SemVer string (e.g. `"0.18.0-beta"`).
    pub version: String,
    /// Verified 64-hex SHA-256 digest of the official release artifact.
    pub sha256: String,
    /// Strict `https://` URL pointing to the release notes/download page (user opens manually).
    pub release_url: String,
    /// Minimum supported OS string (e.g. `"windows-10-x64"`).
    pub min_os: String,
    /// Short Vietnamese release summary.
    pub notes_vi: String,
}

/// Result of a read-only update manifest check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheckResult {
    /// Installed version matches or exceeds the latest published manifest.
    UpToDate,
    /// A strictly newer validated release manifest is available.
    UpdateAvailable(UpdateManifest),
    /// Network, TLS, size-limit, or manifest validation error.
    Error(String),
}

/// Minimal strict zero-dependency JSON parser extracting top-level string fields.
struct JsonCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonCursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        self.skip_ws();
        match self.next_byte() {
            Some(b) if b == expected => Ok(()),
            Some(b) => Err(format!(
                "expected '{}', found '{}'",
                expected as char, b as char
            )),
            None => Err(format!("unexpected EOF waiting for '{}'", expected as char)),
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut val = 0_u16;
        for _ in 0..4 {
            let b = self
                .next_byte()
                .ok_or_else(|| String::from("truncated \\uXXXX escape"))?;
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err(String::from("invalid hex digit in \\uXXXX escape")),
            };
            val = (val << 4) | digit;
        }
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while let Some(b) = self.next_byte() {
            match b {
                b'"' => return Ok(out),
                0x00..=0x1F => {
                    return Err(String::from("unescaped control character in JSON string"));
                }
                b'\\' => {
                    let esc = self
                        .next_byte()
                        .ok_or_else(|| String::from("truncated JSON escape"))?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            let ch = char::from_u32(u32::from(code))
                                .ok_or_else(|| String::from("invalid unicode scalar escape"))?;
                            out.push(ch);
                        }
                        _ => return Err(String::from("invalid escape sequence in JSON string")),
                    }
                }
                _ if b < 0x80 => out.push(b as char),
                _ => {
                    // Decode UTF-8 sequence starting at self.pos - 1.
                    let start = self.pos - 1;
                    let width = if b & 0xE0 == 0xC0 {
                        2
                    } else if b & 0xF0 == 0xE0 {
                        3
                    } else if b & 0xF8 == 0xF0 {
                        4
                    } else {
                        return Err(String::from("invalid UTF-8 lead byte in JSON string"));
                    };
                    let end = start
                        .checked_add(width)
                        .filter(|&e| e <= self.bytes.len())
                        .ok_or_else(|| String::from("truncated UTF-8 in JSON string"))?;
                    let slice = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|_| String::from("invalid UTF-8 in JSON string"))?;
                    out.push_str(slice);
                    self.pos = end;
                }
            }
        }
        Err(String::from("unterminated JSON string"))
    }

    fn skip_non_string_value(&mut self, depth: usize) -> Result<(), String> {
        if depth > 16 {
            return Err(String::from("JSON nesting too deep"));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'"') => {
                let _ = self.parse_string()?;
                Ok(())
            }
            Some(b'{') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    let _ = self.parse_string()?;
                    self.expect_byte(b':')?;
                    self.skip_non_string_value(depth + 1)?;
                    self.skip_ws();
                    match self.next_byte() {
                        Some(b',') => {}
                        Some(b'}') => return Ok(()),
                        _ => return Err(String::from("malformed nested JSON object")),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_non_string_value(depth + 1)?;
                    self.skip_ws();
                    match self.next_byte() {
                        Some(b',') => {}
                        Some(b']') => return Ok(()),
                        _ => return Err(String::from("malformed nested JSON array")),
                    }
                }
            }
            Some(b't') => self.expect_literal(b"true"),
            Some(b'f') => self.expect_literal(b"false"),
            Some(b'n') => self.expect_literal(b"null"),
            Some(b'-' | b'0'..=b'9') => {
                while let Some(b) = self.peek() {
                    if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Ok(())
            }
            _ => Err(String::from("unexpected JSON token")),
        }
    }

    fn expect_literal(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(String::from("invalid JSON literal"))
        }
    }
}

/// Parses and strictly validates an update manifest JSON payload against `current_version`.
///
/// Enforces:
/// - payload size `<= MAX_MANIFEST_BYTES` (64 KiB)
/// - valid UTF-8 and well-formed JSON object without duplicate required keys
/// - valid SemVer for both `current_version` and manifest `version`
/// - strict 64-hex SHA-256 checksum
/// - strict `https://` `release_url` with no userinfo or control characters
pub fn parse_and_validate_manifest(
    json_bytes: &[u8],
    current_version: &str,
) -> Result<UpdateCheckResult, String> {
    if json_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "manifest exceeds limit ({} > {MAX_MANIFEST_BYTES} bytes)",
            json_bytes.len()
        ));
    }
    let _ = std::str::from_utf8(json_bytes)
        .map_err(|_| String::from("manifest is not valid UTF-8"))?;

    let mut version: Option<String> = None;
    let mut sha256: Option<String> = None;
    let mut release_url: Option<String> = None;
    let mut min_os: Option<String> = None;
    let mut notes_vi: Option<String> = None;

    let mut cur = JsonCursor::new(json_bytes);
    cur.expect_byte(b'{')?;
    cur.skip_ws();
    if cur.peek() == Some(b'}') {
        return Err(String::from("empty manifest object"));
    }
    loop {
        let key = cur.parse_string()?;
        cur.expect_byte(b':')?;
        match key.as_str() {
            "version" => {
                if version.is_some() {
                    return Err(String::from("duplicate 'version' field"));
                }
                version = Some(cur.parse_string()?);
            }
            "sha256" => {
                if sha256.is_some() {
                    return Err(String::from("duplicate 'sha256' field"));
                }
                sha256 = Some(cur.parse_string()?);
            }
            "release_url" => {
                if release_url.is_some() {
                    return Err(String::from("duplicate 'release_url' field"));
                }
                release_url = Some(cur.parse_string()?);
            }
            "min_os" => {
                if min_os.is_some() {
                    return Err(String::from("duplicate 'min_os' field"));
                }
                min_os = Some(cur.parse_string()?);
            }
            "notes_vi" => {
                if notes_vi.is_some() {
                    return Err(String::from("duplicate 'notes_vi' field"));
                }
                notes_vi = Some(cur.parse_string()?);
            }
            _ => cur.skip_non_string_value(1)?,
        }
        cur.skip_ws();
        match cur.next_byte() {
            Some(b',') => {}
            Some(b'}') => break,
            _ => return Err(String::from("expected ',' or '}' in manifest JSON")),
        }
    }
    cur.skip_ws();
    if cur.pos != cur.bytes.len() {
        return Err(String::from("trailing bytes after manifest JSON object"));
    }

    let version = version.ok_or_else(|| String::from("missing 'version' field"))?;
    let sha256 = sha256.ok_or_else(|| String::from("missing 'sha256' field"))?;
    let release_url_raw =
        release_url.ok_or_else(|| String::from("missing 'release_url' field"))?;
    let min_os = min_os.unwrap_or_else(|| String::from("windows-10-x64"));
    let notes_vi = notes_vi.unwrap_or_default();

    if !is_valid_sha256_hex(&sha256) {
        return Err(String::from("invalid sha256 (expected 64 hex chars)"));
    }
    let release_url = validate_https_url(&release_url_raw)?;
    let newer = is_newer_version(current_version, &version)?;
    if !newer {
        return Ok(UpdateCheckResult::UpToDate);
    }

    Ok(UpdateCheckResult::UpdateAvailable(UpdateManifest {
        version,
        sha256: sha256.to_ascii_lowercase(),
        release_url,
        min_os,
        notes_vi,
    }))
}

/// Performs a strictly read-only HTTPS GET for an update manifest using `helix_network`.
///
/// Enforces:
/// - strict `https://` scheme only (no HTTP downgrade, no `file://`)
/// - TLS certificate verification via `rustls` + `webpki-roots`
/// - bounded payload (`<= MAX_MANIFEST_BYTES`) and tight timeouts
/// - NEVER downloads or executes any installer binary
pub fn check_updates_https(manifest_url: &str, current_version: &str) -> UpdateCheckResult {
    let validated_url = match validate_https_url(manifest_url) {
        Ok(u) => u,
        Err(e) => return UpdateCheckResult::Error(e),
    };
    let parsed = match HelixUrl::parse(&validated_url) {
        Ok(u) => u,
        Err(e) => return UpdateCheckResult::Error(format!("invalid manifest URL: {e}")),
    };
    let tls_cfg = match build_default_tls_config() {
        Ok(c) => c,
        Err(e) => return UpdateCheckResult::Error(format!("TLS init failed: {e}")),
    };
    let policy = SchemePolicy {
        allow_http: false,
        allow_https: true,
        allow_about_blank: false,
        file_access: FileAccessPolicy::Disabled,
    };
    let limits = NetworkLimits {
        max_response_bytes: MAX_MANIFEST_BYTES,
        max_document_bytes: MAX_MANIFEST_BYTES,
        max_header_bytes: 16 * 1024,
        max_headers: 64,
        max_redirects: 3,
        connect_timeout: Duration::from_secs(5),
        read_timeout: Duration::from_secs(8),
        total_timeout: Duration::from_secs(10),
        ..NetworkLimits::default()
    };
    let headers = [HttpHeader {
        name: String::from("Accept"),
        value: String::from("application/json"),
    }];
    let token = CancellationToken::never();
    let resp = match http_fetch_with_options(
        &parsed,
        HttpMethod::Get,
        &headers,
        None,
        None,
        MAX_MANIFEST_BYTES,
        limits,
        &policy,
        &tls_cfg,
        &token,
    ) {
        Ok(r) => r,
        Err(e) => return UpdateCheckResult::Error(format!("update fetch failed: {e}")),
    };
    if resp.status != 200 {
        return UpdateCheckResult::Error(format!("update server returned HTTP {}", resp.status));
    }
    match parse_and_validate_manifest(&resp.body, current_version) {
        Ok(res) => res,
        Err(e) => UpdateCheckResult::Error(e),
    }
}
