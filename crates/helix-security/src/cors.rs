//! Complete Same-Origin Policy & CORS engine aligned with the WHATWG Fetch Standard.
//!
//! Explicitly separates:
//! 1. Whether the network request was sent / response received by the browser.
//! 2. Whether the response (and which headers) may be exposed to JavaScript.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use helix_core::SecurityOrigin;
use url::Url;

use crate::error::SecurityError;

/// Fetch Standard credentials mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CredentialsMode {
    /// Never send or accept credentials.
    Omit,
    /// Send/accept credentials only for same-origin requests (Fetch default).
    #[default]
    SameOrigin,
    /// Send/accept credentials even cross-origin (forbids `*` wildcards).
    Include,
}

/// Fetch Standard request mode affecting CORS handling.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CorsMode {
    /// Full CORS check (`fetch()` default).
    #[default]
    Cors,
    /// Same-origin only — reject cross-origin URLs immediately.
    SameOrigin,
    /// Opaque no-CORS mode (response body & headers hidden from JS cross-origin).
    NoCors,
}

/// Result of validating a received HTTP response against SOP & CORS rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorsResponseDecision {
    /// Always `true` once the browser network stack received the HTTP response.
    pub network_received: bool,
    /// `true` only when JavaScript is permitted to read the response body & headers.
    pub exposed_to_js: bool,
    /// Filtered headers safe to expose to JavaScript (`Set-Cookie*` always stripped).
    pub exposed_headers: Vec<(String, String)>,
    /// `true` when the response carries `Vary: Origin` or `Vary: *`.
    pub vary_includes_origin: bool,
    /// Non-empty denial reason when `exposed_to_js == false`.
    pub denial_reason: Option<String>,
}

/// Outcome of validating a CORS redirect hop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorsRedirectResult {
    /// Effective origin to send on the subsequent hop (`"null"` if cross-origin tainted).
    pub next_origin_header: String,
    /// Whether the chain is now tainted cross-origin (`Origin: null`).
    pub tainted: bool,
}

/// Returns `true` for CORS-safelisted HTTP methods (`GET`, `HEAD`, `POST`).
pub fn is_cors_safelisted_method(method: &str) -> bool {
    matches!(
        method.to_ascii_uppercase().as_str(),
        "GET" | "HEAD" | "POST"
    )
}

/// Returns `true` for Fetch Standard forbidden request headers JS cannot set.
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

/// Returns `true` for forbidden response headers (`Set-Cookie`, `Set-Cookie2`) never exposed to JS.
pub fn is_forbidden_response_header_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(lower.as_str(), "set-cookie" | "set-cookie2")
}

/// Returns `true` for CORS-safelisted response headers exposed cross-origin by default.
pub fn is_cors_safelisted_response_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "cache-control"
            | "content-language"
            | "content-length"
            | "content-type"
            | "expires"
            | "last-modified"
            | "pragma"
    )
}

/// Returns `true` for CORS-safelisted request headers that do NOT trigger preflight.
pub fn is_cors_safelisted_request_header(name: &str, value: &str) -> bool {
    if value.len() > 128 {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "accept" | "accept-language" | "content-language" => true,
        "content-type" => {
            let essence = value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            matches!(
                essence.as_str(),
                "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"
            )
        }
        _ => false,
    }
}

/// Returns the sorted, deduplicated list of non-safelisted request header names (lowercased).
pub fn non_safelisted_request_headers(headers: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (k, v) in headers {
        if !is_cors_safelisted_request_header(k, v) {
            let lower = k.to_ascii_lowercase();
            if !out.contains(&lower) {
                out.push(lower);
            }
        }
    }
    out.sort();
    out
}

/// Returns `true` if a cross-origin request with `method` and `headers` requires an `OPTIONS` preflight.
pub fn requires_cors_preflight(method: &str, headers: &[(String, String)]) -> bool {
    !is_cors_safelisted_method(method) || !non_safelisted_request_headers(headers).is_empty()
}

/// Returns `true` when `Vary` response headers include `Origin` or `*`.
pub fn response_vary_includes_origin(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("vary"))
        .any(|(_, v)| {
            v.split(',').any(|tok| {
                let t = tok.trim();
                t == "*" || t.eq_ignore_ascii_case("origin")
            })
        })
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim())
}

fn validate_acao_and_credentials(
    doc_origin: &SecurityOrigin,
    resp_headers: &[(String, String)],
    credentials: CredentialsMode,
) -> Result<(), SecurityError> {
    let doc_ser = doc_origin.serialize();
    let allow_creds = find_header(resp_headers, "access-control-allow-credentials") == Some("true");
    if credentials == CredentialsMode::Include && !allow_creds {
        return Err(SecurityError::CorsBlocked(String::from(
            "credentialed request missing 'Access-Control-Allow-Credentials: true'",
        )));
    }
    let Some(acao) = find_header(resp_headers, "access-control-allow-origin") else {
        return Err(SecurityError::CorsBlocked(format!(
            "missing Access-Control-Allow-Origin for origin '{doc_ser}'"
        )));
    };
    if acao == "*" {
        if credentials == CredentialsMode::Include {
            return Err(SecurityError::CorsBlocked(String::from(
                "wildcard Access-Control-Allow-Origin '*' is invalid with credentials: 'include'",
            )));
        }
        return Ok(());
    }
    if doc_ser != "null" && acao.eq_ignore_ascii_case(&doc_ser) {
        return Ok(());
    }
    Err(SecurityError::CorsBlocked(format!(
        "Access-Control-Allow-Origin '{acao}' does not match origin '{doc_ser}'"
    )))
}

/// Validates a CORS `OPTIONS` preflight HTTP response per Fetch Standard §4.9.
///
/// # Errors
/// Returns [`SecurityError::CorsBlocked`] when status, ACAO, ACAC, allowed methods, or allowed
/// headers fail validation.
pub fn validate_preflight_response(
    doc_origin: &SecurityOrigin,
    requested_method: &str,
    requested_headers: &[String],
    credentials: CredentialsMode,
    status: u16,
    resp_headers: &[(String, String)],
) -> Result<Duration, SecurityError> {
    if !(200..=299).contains(&status) {
        return Err(SecurityError::CorsBlocked(format!(
            "CORS preflight returned non-2xx HTTP status {status}"
        )));
    }
    validate_acao_and_credentials(doc_origin, resp_headers, credentials)?;

    let upper_method = requested_method.to_ascii_uppercase();
    if !is_cors_safelisted_method(&upper_method) {
        let methods_hdr = find_header(resp_headers, "access-control-allow-methods").unwrap_or("");
        let ok = methods_hdr.split(',').any(|tok| {
            let t = tok.trim();
            (t == "*" && credentials != CredentialsMode::Include)
                || t.eq_ignore_ascii_case(&upper_method)
        });
        if !ok {
            return Err(SecurityError::CorsBlocked(format!(
                "method '{upper_method}' not allowed by Access-Control-Allow-Methods '{methods_hdr}'"
            )));
        }
    }

    if !requested_headers.is_empty() {
        let hdrs_raw = find_header(resp_headers, "access-control-allow-headers").unwrap_or("");
        let allowed_tokens: Vec<String> = hdrs_raw
            .split(',')
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        let has_wildcard =
            allowed_tokens.iter().any(|t| t == "*") && credentials != CredentialsMode::Include;
        for req_h in requested_headers {
            let lower = req_h.to_ascii_lowercase();
            // `authorization` is never matched by wildcard `*` per Fetch Standard.
            let matched = (has_wildcard && lower != "authorization")
                || allowed_tokens.iter().any(|t| t == &lower);
            if !matched {
                return Err(SecurityError::CorsBlocked(format!(
                    "header '{lower}' not allowed by Access-Control-Allow-Headers '{hdrs_raw}'"
                )));
            }
        }
    }

    let max_age_secs = find_header(resp_headers, "access-control-max-age")
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(5, |s| s.min(600));
    Ok(Duration::from_secs(max_age_secs))
}

/// Validates a received HTTP response against SOP & CORS and computes JS-visible exposed headers.
pub fn validate_cors_response(
    doc_origin: &SecurityOrigin,
    resp_origin: &SecurityOrigin,
    cors_mode: CorsMode,
    credentials: CredentialsMode,
    resp_headers: &[(String, String)],
) -> CorsResponseDecision {
    let vary_includes_origin = response_vary_includes_origin(resp_headers);
    if doc_origin.is_same_origin(resp_origin) {
        let exposed = resp_headers
            .iter()
            .filter(|(k, _)| !is_forbidden_response_header_name(k))
            .cloned()
            .collect();
        return CorsResponseDecision {
            network_received: true,
            exposed_to_js: true,
            exposed_headers: exposed,
            vary_includes_origin,
            denial_reason: None,
        };
    }

    if cors_mode == CorsMode::SameOrigin {
        return CorsResponseDecision {
            network_received: true,
            exposed_to_js: false,
            exposed_headers: Vec::new(),
            vary_includes_origin,
            denial_reason: Some(String::from(
                "same-origin mode rejected cross-origin response",
            )),
        };
    }

    if cors_mode == CorsMode::NoCors {
        return CorsResponseDecision {
            network_received: true,
            exposed_to_js: false,
            exposed_headers: Vec::new(),
            vary_includes_origin,
            denial_reason: Some(String::from("opaque no-cors response hidden from JS")),
        };
    }

    if let Err(err) = validate_acao_and_credentials(doc_origin, resp_headers, credentials) {
        return CorsResponseDecision {
            network_received: true,
            exposed_to_js: false,
            exposed_headers: Vec::new(),
            vary_includes_origin,
            denial_reason: Some(err.to_string()),
        };
    }

    let aceh_tokens: Vec<String> = resp_headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("access-control-expose-headers"))
        .flat_map(|(_, v)| v.split(','))
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let expose_wildcard =
        aceh_tokens.iter().any(|t| t == "*") && credentials != CredentialsMode::Include;

    let exposed = resp_headers
        .iter()
        .filter(|(k, _)| {
            if is_forbidden_response_header_name(k) {
                return false;
            }
            let lower = k.to_ascii_lowercase();
            is_cors_safelisted_response_header(&lower)
                || expose_wildcard
                || aceh_tokens.iter().any(|t| t == &lower)
        })
        .cloned()
        .collect();

    CorsResponseDecision {
        network_received: true,
        exposed_to_js: true,
        exposed_headers: exposed,
        vary_includes_origin,
        denial_reason: None,
    }
}

/// Validates a redirect hop during a CORS fetch, rejecting URL userinfo and tainting `Origin: null`
/// on cross-origin redirect chains.
///
/// # Errors
/// Returns [`SecurityError::CorsBlocked`] or [`SecurityError::InvalidUrl`].
pub fn evaluate_cors_redirect(
    doc_origin: &SecurityOrigin,
    prev_origin: &SecurityOrigin,
    already_tainted: bool,
    next_url: &Url,
    resp_headers: &[(String, String)],
    credentials: CredentialsMode,
) -> Result<CorsRedirectResult, SecurityError> {
    if !next_url.username().is_empty() || next_url.password().is_some() {
        return Err(SecurityError::CorsBlocked(String::from(
            "CORS redirect URL with embedded credentials (userinfo) is forbidden",
        )));
    }
    if !doc_origin.is_same_origin(prev_origin) {
        validate_acao_and_credentials(doc_origin, resp_headers, credentials)?;
    }
    let next_origin = match next_url.host_str() {
        Some(h) if matches!(next_url.scheme(), "http" | "https") => {
            SecurityOrigin::tuple(next_url.scheme(), h, next_url.port())
                .map_err(|e| SecurityError::InvalidUrl(e.to_string()))?
        }
        _ => {
            return Err(SecurityError::CorsBlocked(format!(
                "CORS redirect to unsupported scheme '{}'",
                next_url.scheme()
            )));
        }
    };
    let tainted = already_tainted
        || (!doc_origin.is_same_origin(&next_origin) && !prev_origin.is_same_origin(&next_origin));
    let next_origin_header = if tainted {
        String::from("null")
    } else {
        doc_origin.serialize()
    };
    Ok(CorsRedirectResult {
        next_origin_header,
        tainted,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PreflightKey {
    origin: String,
    url: String,
    method: String,
    headers: Vec<String>,
    credentials: CredentialsMode,
}

/// Bounded cache storing successful CORS `OPTIONS` preflight authorizations (`max-age <= 600s`).
#[derive(Debug)]
pub struct PreflightCache {
    max_entries: usize,
    entries: HashMap<PreflightKey, Instant>,
}

impl Default for PreflightCache {
    fn default() -> Self {
        Self::new(256)
    }
}

impl PreflightCache {
    /// Creates a bounded preflight cache holding up to `max_entries`.
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            entries: HashMap::new(),
        }
    }

    /// Returns `true` if a non-expired preflight entry authorizes the request.
    pub fn is_authorized(
        &mut self,
        origin: &str,
        url: &str,
        method: &str,
        headers: &[String],
        credentials: CredentialsMode,
    ) -> bool {
        let key = PreflightKey {
            origin: origin.to_owned(),
            url: url.to_owned(),
            method: method.to_ascii_uppercase(),
            headers: headers.to_vec(),
            credentials,
        };
        if let Some(&exp) = self.entries.get(&key) {
            if Instant::now() < exp {
                return true;
            }
            self.entries.remove(&key);
        }
        false
    }

    /// Records a validated preflight authorization for `max_age`.
    pub fn insert(
        &mut self,
        origin: &str,
        url: &str,
        method: &str,
        headers: &[String],
        credentials: CredentialsMode,
        max_age: Duration,
    ) {
        if max_age.is_zero() || self.max_entries == 0 {
            return;
        }
        if self.entries.len() >= self.max_entries {
            let now = Instant::now();
            self.entries.retain(|_, exp| *exp > now);
            if self.entries.len() >= self.max_entries {
                if let Some(first) = self.entries.keys().next().cloned() {
                    self.entries.remove(&first);
                }
            }
        }
        let key = PreflightKey {
            origin: origin.to_owned(),
            url: url.to_owned(),
            method: method.to_ascii_uppercase(),
            headers: headers.to_vec(),
            credentials,
        };
        self.entries
            .insert(key, Instant::now() + max_age.min(Duration::from_secs(600)));
    }
}
