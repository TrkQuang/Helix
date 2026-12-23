//! Pure-`std` HTTP/1.1 client with optional `rustls` TLS 1.2/1.3 transport.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};

use crate::cancel::CancellationToken;
use crate::error::NetworkError;
use crate::limits::NetworkLimits;
use crate::mime::MimeType;
use crate::security::{validate_redirect, SchemePolicy};
use crate::url_util::HelixUrl;
use helix_core::SecurityOrigin;
use helix_security::{
    evaluate_cors_redirect, non_safelisted_request_headers, requires_cors_preflight,
    validate_ip_access, validate_preflight_response, CorsMode, CredentialsMode, IpAddressSpace,
    PreflightCache, PrivateNetworkPolicy,
};

/// Optional CORS and Private Network Access parameters enforced during HTTP fetch.
#[derive(Clone, Debug)]
pub struct CorsFetchParams {
    /// Initiating document security origin.
    pub doc_origin: SecurityOrigin,
    /// Fetch CORS mode (`Cors`, `SameOrigin`, `NoCors`).
    pub cors_mode: CorsMode,
    /// Fetch credentials mode (`Omit`, `SameOrigin`, `Include`).
    pub credentials: CredentialsMode,
    /// Address space of the initiating document (for PNA DNS-rebinding checks).
    pub doc_address_space: IpAddressSpace,
    /// Private Network Access enforcement posture.
    pub pna_policy: PrivateNetworkPolicy,
}

/// HTTP request method supported by Helix's HTTP/1.1 client.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum HttpMethod {
    /// Retrieve representation body.
    #[default]
    Get,
    /// Retrieve status and headers only.
    Head,
    /// Submit request payload body (`fetch` POST subset).
    Post,
    /// CORS preflight request.
    Options,
    /// Replace target resource (`fetch` PUT).
    Put,
    /// Delete target resource (`fetch` DELETE).
    Delete,
    /// Partially modify target resource (`fetch` PATCH).
    Patch,
}

impl HttpMethod {
    /// Wire-format method token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Options => "OPTIONS",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
            Self::Patch => "PATCH",
        }
    }

    /// Returns `true` when this method may carry an HTTP request body.
    pub const fn allows_body(self) -> bool {
        matches!(self, Self::Post | Self::Put | Self::Patch)
    }
}

/// Single HTTP response header name/value pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpHeader {
    /// Lowercased header field name.
    pub name: String,
    /// Trimmed header field value.
    pub value: String,
}

/// Parsed HTTP/1.1 response returned after following permitted redirects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    /// Final URL after redirects.
    pub final_url: HelixUrl,
    /// HTTP status code (e.g. `200`, `404`).
    pub status: u16,
    /// Status reason phrase.
    pub reason: String,
    /// Parsed response headers (lowercased names).
    pub headers: Vec<HttpHeader>,
    /// Parsed `Content-Type` header, if valid.
    pub content_type: Option<MimeType>,
    /// Decoded response body bytes.
    pub body: Vec<u8>,
    /// Number of redirect hops followed.
    pub redirect_count: usize,
}

impl HttpResponse {
    /// Returns the first header value matching `name` (ASCII case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }

    /// Decodes body text as UTF-8 (lossy replacement on invalid byte sequences).
    pub fn text_lossy(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Parsed response head (`status`, `reason`, `headers`) prior to body decoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedHead {
    /// HTTP status code.
    pub status: u16,
    /// Reason phrase.
    pub reason: String,
    /// Lowercased headers.
    pub headers: Vec<HttpHeader>,
}

/// Parses an HTTP/1.1 status line and header block (without trailing `\r\n\r\n`).
///
/// # Errors
/// Returns [`NetworkError::MalformedResponse`] or [`NetworkError::LimitExceeded`].
pub fn parse_http_response_head(
    raw: &[u8],
    limits: NetworkLimits,
) -> Result<ParsedHead, NetworkError> {
    limits.check_header_bytes(raw.len())?;
    let text = std::str::from_utf8(raw)
        .map_err(|_| NetworkError::MalformedResponse(String::from("non-UTF-8 response headers")))?;
    let mut lines = text.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| NetworkError::MalformedResponse(String::from("empty status line")))?;

    if !status_line.starts_with("HTTP/1.") {
        return Err(NetworkError::MalformedResponse(format!(
            "unsupported HTTP version in status line: '{status_line}'"
        )));
    }
    let rest = status_line
        .split_once(' ')
        .map(|(_, r)| r)
        .ok_or_else(|| NetworkError::MalformedResponse(String::from("missing status code")))?;
    let (code_str, reason) = rest
        .split_once(' ')
        .map_or((rest, ""), |(c, r)| (c, r.trim()));
    if code_str.len() != 3 || !code_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(NetworkError::MalformedResponse(format!(
            "invalid status code: '{code_str}'"
        )));
    }
    let status = code_str
        .parse::<u16>()
        .map_err(|_| NetworkError::MalformedResponse(format!("bad status code: '{code_str}'")))?;

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        limits.check_headers(headers.len() + 1)?;
        let (name, value) = line.split_once(':').ok_or_else(|| {
            NetworkError::MalformedResponse(format!("malformed header line: '{line}'"))
        })?;
        let trimmed_name = name.trim();
        if trimmed_name.is_empty() || trimmed_name.bytes().any(|b| b <= 0x20 || b >= 0x7f) {
            return Err(NetworkError::MalformedResponse(format!(
                "invalid header name: '{trimmed_name}'"
            )));
        }
        headers.push(HttpHeader {
            name: trimmed_name.to_ascii_lowercase(),
            value: value.trim().to_owned(),
        });
    }
    Ok(ParsedHead {
        status,
        reason: reason.to_owned(),
        headers,
    })
}

/// Decodes an HTTP/1.1 `Transfer-Encoding: chunked` body with overflow and size bounds.
///
/// # Errors
/// Returns [`NetworkError::MalformedResponse`] or [`NetworkError::LimitExceeded`].
pub fn decode_chunked_body(raw: &[u8], max_bytes: usize) -> Result<Vec<u8>, NetworkError> {
    let mut out = Vec::new();
    let mut cursor = 0_usize;
    loop {
        let Some(rel_end) = find_crlf(&raw[cursor..]) else {
            return Err(NetworkError::MalformedResponse(String::from(
                "truncated chunk size line",
            )));
        };
        let size_line = &raw[cursor..cursor + rel_end];
        cursor += rel_end + 2;

        let size_str = std::str::from_utf8(size_line)
            .map_err(|_| NetworkError::MalformedResponse(String::from("non-UTF-8 chunk size")))?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        if size_str.is_empty() {
            return Err(NetworkError::MalformedResponse(String::from(
                "empty chunk size",
            )));
        }
        let chunk_len = usize::from_str_radix(size_str, 16).map_err(|_| {
            NetworkError::MalformedResponse(format!("invalid chunk size '{size_str}'"))
        })?;
        if chunk_len == 0 {
            return Ok(out);
        }
        let next_total = out.len().checked_add(chunk_len).ok_or_else(|| {
            NetworkError::MalformedResponse(String::from("chunk length overflow"))
        })?;
        if next_total > max_bytes {
            return Err(NetworkError::LimitExceeded(
                helix_core::HelixError::LimitExceeded {
                    resource: "network_response_bytes",
                    actual: next_total,
                    limit: max_bytes,
                },
            ));
        }
        let end = cursor.checked_add(chunk_len).ok_or_else(|| {
            NetworkError::MalformedResponse(String::from("chunk cursor overflow"))
        })?;
        if end + 2 > raw.len() {
            return Err(NetworkError::MalformedResponse(String::from(
                "truncated chunk payload",
            )));
        }
        out.extend_from_slice(&raw[cursor..end]);
        if &raw[end..end + 2] != b"\r\n" {
            return Err(NetworkError::MalformedResponse(String::from(
                "missing CRLF after chunk payload",
            )));
        }
        cursor = end + 2;
    }
}

/// Performs an HTTP/1.1 or HTTPS `GET`/`HEAD` request with redirect, timeout, size, and cancel bounds.
///
/// # Errors
/// Returns [`NetworkError`] on scheme rejection, DNS/TCP/TLS failure, timeout, cancellation,
/// malformed response, redirect loop, or resource limit breach.
pub fn http_fetch(
    start_url: &HelixUrl,
    method: HttpMethod,
    max_body_bytes: usize,
    limits: NetworkLimits,
    policy: &SchemePolicy,
    tls_config: &Arc<ClientConfig>,
    token: &CancellationToken,
) -> Result<HttpResponse, NetworkError> {
    http_fetch_with_options(
        start_url,
        method,
        &[],
        None,
        None,
        max_body_bytes,
        limits,
        policy,
        tls_config,
        token,
    )
}

/// Performs an HTTP/1.1 or HTTPS request (`GET`/`HEAD`/`POST`/`PUT`/`DELETE`/`PATCH`) with
/// validated custom headers, optional body, optional `Origin` header, CORS `OPTIONS` preflight,
/// cross-origin redirect tainting, and PNA IP checks.
///
/// # Errors
/// Returns [`NetworkError`] on forbidden headers, body limit breach, scheme rejection, TLS/IO error,
/// timeout, cancel, CORS/PNA rejection, or redirect violations.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
pub fn http_fetch_with_options(
    start_url: &HelixUrl,
    method: HttpMethod,
    req_headers: &[HttpHeader],
    req_body: Option<&[u8]>,
    origin_header: Option<&str>,
    max_body_bytes: usize,
    limits: NetworkLimits,
    policy: &SchemePolicy,
    tls_config: &Arc<ClientConfig>,
    token: &CancellationToken,
) -> Result<HttpResponse, NetworkError> {
    http_fetch_with_cors(
        start_url,
        method,
        req_headers,
        req_body,
        origin_header,
        None,
        None,
        max_body_bytes,
        limits,
        policy,
        tls_config,
        token,
    )
}

/// Full CORS- and PNA-aware HTTP/1.1 or HTTPS fetch entrypoint.
///
/// # Errors
/// Returns [`NetworkError`] on forbidden headers, PNA denial, CORS preflight failure, redirect
/// tainting/userinfo rejection, TLS/IO errors, timeouts, cancellation, or limit breaches.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
pub fn http_fetch_with_cors(
    start_url: &HelixUrl,
    method: HttpMethod,
    req_headers: &[HttpHeader],
    req_body: Option<&[u8]>,
    origin_header: Option<&str>,
    cors: Option<&CorsFetchParams>,
    preflight_cache: Option<&std::sync::Mutex<PreflightCache>>,
    max_body_bytes: usize,
    limits: NetworkLimits,
    policy: &SchemePolicy,
    tls_config: &Arc<ClientConfig>,
    token: &CancellationToken,
) -> Result<HttpResponse, NetworkError> {
    for h in req_headers {
        if crate::security::is_forbidden_request_header(&h.name) {
            return Err(NetworkError::SecurityBlocked(format!(
                "forbidden request header '{}'",
                h.name
            )));
        }
        if h.name.contains('\r')
            || h.name.contains('\n')
            || h.value.contains('\r')
            || h.value.contains('\n')
        {
            return Err(NetworkError::SecurityBlocked(String::from(
                "CRLF injection rejected in request header",
            )));
        }
    }
    if let Some(body) = req_body {
        limits.check_request_body_bytes(body.len())?;
    }

    let deadline = Instant::now() + limits.total_timeout;
    let mut current_url = start_url.clone();
    let mut cur_method = method;
    let mut cur_body = req_body;
    let mut cur_origin = origin_header.map(ToOwned::to_owned);
    let mut tainted = false;
    let mut redirects = 0_usize;
    let mut tmp_origin_gen = helix_core::OriginGenerator::new();

    let (doc_space, pna_policy) = cors.map_or((None, PrivateNetworkPolicy::Enforce), |c| {
        (Some(c.doc_address_space), c.pna_policy)
    });

    loop {
        check_cancel_and_deadline(token, deadline)?;
        policy.validate_url(&current_url)?;
        if !current_url.is_http_or_https() {
            return Err(NetworkError::UnsupportedScheme(
                current_url.scheme().to_owned(),
            ));
        }

        if let Some(cors_cfg) = cors {
            if let Ok(parsed_cur) = url::Url::parse(current_url.as_str()) {
                if !parsed_cur.username().is_empty() || parsed_cur.password().is_some() {
                    return Err(NetworkError::SecurityBlocked(String::from(
                        "CORS request URL with embedded userinfo is forbidden",
                    )));
                }
            }
            let target_origin = current_url.origin(&mut tmp_origin_gen);
            let same_origin = cors_cfg.doc_origin.is_same_origin(&target_origin);
            if !same_origin {
                if cors_cfg.cors_mode == CorsMode::SameOrigin {
                    return Err(NetworkError::SecurityBlocked(String::from(
                        "same-origin mode blocked cross-origin request",
                    )));
                }
                let origin_to_send = if tainted {
                    String::from("null")
                } else {
                    cors_cfg.doc_origin.serialize()
                };
                cur_origin = Some(origin_to_send.clone());

                let pair_headers: Vec<(String, String)> = req_headers
                    .iter()
                    .map(|h| (h.name.clone(), h.value.clone()))
                    .collect();
                if cors_cfg.cors_mode == CorsMode::Cors
                    && requires_cors_preflight(cur_method.as_str(), &pair_headers)
                {
                    let req_hdr_names = non_safelisted_request_headers(&pair_headers);
                    let cached = preflight_cache.is_some_and(|m| {
                        m.lock().is_ok_and(|mut c| {
                            c.is_authorized(
                                &origin_to_send,
                                current_url.as_str(),
                                cur_method.as_str(),
                                &req_hdr_names,
                                cors_cfg.credentials,
                            )
                        })
                    });
                    if !cached {
                        let mut pf_headers = vec![HttpHeader {
                            name: String::from("access-control-request-method"),
                            value: cur_method.as_str().to_owned(),
                        }];
                        if !req_hdr_names.is_empty() {
                            pf_headers.push(HttpHeader {
                                name: String::from("access-control-request-headers"),
                                value: req_hdr_names.join(", "),
                            });
                        }
                        let pf_resp = fetch_single_hop(
                            &current_url,
                            HttpMethod::Options,
                            &pf_headers,
                            None,
                            Some(&origin_to_send),
                            doc_space,
                            pna_policy,
                            limits.max_header_bytes,
                            limits,
                            tls_config,
                            token,
                            deadline,
                        )?;
                        let pf_pairs: Vec<(String, String)> = pf_resp
                            .headers
                            .iter()
                            .map(|h| (h.name.clone(), h.value.clone()))
                            .collect();
                        let max_age = validate_preflight_response(
                            &cors_cfg.doc_origin,
                            cur_method.as_str(),
                            &req_hdr_names,
                            cors_cfg.credentials,
                            pf_resp.status,
                            &pf_pairs,
                        )
                        .map_err(|e| NetworkError::SecurityBlocked(e.to_string()))?;
                        if let Some(m) = preflight_cache {
                            if let Ok(mut c) = m.lock() {
                                c.insert(
                                    &origin_to_send,
                                    current_url.as_str(),
                                    cur_method.as_str(),
                                    &req_hdr_names,
                                    cors_cfg.credentials,
                                    max_age,
                                );
                            }
                        }
                    }
                }
            }
        }

        let single = fetch_single_hop(
            &current_url,
            cur_method,
            req_headers,
            cur_body,
            cur_origin.as_deref(),
            doc_space,
            pna_policy,
            max_body_bytes,
            limits,
            tls_config,
            token,
            deadline,
        )?;

        if matches!(single.status, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = single.header("location") {
                redirects += 1;
                limits.check_redirects(redirects)?;
                let next_url = current_url.resolve_relative(loc)?;
                validate_redirect(&current_url, &next_url, policy)?;
                if let Some(cors_cfg) = cors {
                    let prev_origin = current_url.origin(&mut tmp_origin_gen);
                    let parsed_next = url::Url::parse(next_url.as_str())
                        .map_err(|e| NetworkError::InvalidUrl(e.to_string()))?;
                    let resp_pairs: Vec<(String, String)> = single
                        .headers
                        .iter()
                        .map(|h| (h.name.clone(), h.value.clone()))
                        .collect();
                    let redir = evaluate_cors_redirect(
                        &cors_cfg.doc_origin,
                        &prev_origin,
                        tainted,
                        &parsed_next,
                        &resp_pairs,
                        cors_cfg.credentials,
                    )
                    .map_err(|e| NetworkError::SecurityBlocked(e.to_string()))?;
                    tainted = redir.tainted;
                    cur_origin = Some(redir.next_origin_header);
                }
                if single.status == 303
                    || (matches!(single.status, 301 | 302) && cur_method == HttpMethod::Post)
                {
                    cur_method = HttpMethod::Get;
                    cur_body = None;
                }
                current_url = next_url;
                continue;
            }
        }

        return Ok(HttpResponse {
            redirect_count: redirects,
            ..single
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn fetch_single_hop(
    url: &HelixUrl,
    method: HttpMethod,
    req_headers: &[HttpHeader],
    req_body: Option<&[u8]>,
    origin_header: Option<&str>,
    doc_space: Option<IpAddressSpace>,
    pna_policy: PrivateNetworkPolicy,
    max_body_bytes: usize,
    limits: NetworkLimits,
    tls_config: &Arc<ClientConfig>,
    token: &CancellationToken,
    deadline: Instant,
) -> Result<HttpResponse, NetworkError> {
    let host = url
        .host_str()
        .ok_or_else(|| NetworkError::InvalidUrl(format!("missing host in '{url}'")))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| NetworkError::InvalidUrl(format!("missing port in '{url}'")))?;

    let tcp = connect_with_timeout(
        host,
        port,
        limits.connect_timeout,
        deadline,
        token,
        doc_space,
        pna_policy,
    )?;
    let _ = tcp.set_read_timeout(Some(limits.read_timeout.min(Duration::from_millis(500))));
    let _ = tcp.set_write_timeout(Some(limits.read_timeout));

    let host_header = url.host_header().unwrap_or_else(|| host.to_owned());
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {host_header}\r\nUser-Agent: Helix/0.1\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n",
        method.as_str(),
        url.request_target()
    );
    if let Some(orig) = origin_header {
        if !orig.contains('\r') && !orig.contains('\n') {
            use std::fmt::Write;
            let _ = write!(head, "Origin: {orig}\r\n");
        }
    }
    for h in req_headers {
        use std::fmt::Write;
        let _ = write!(head, "{}: {}\r\n", h.name, h.value);
    }
    let body_bytes = req_body.unwrap_or(&[]);
    if method.allows_body() {
        use std::fmt::Write;
        let _ = write!(head, "Content-Length: {}\r\n", body_bytes.len());
    }
    head.push_str("\r\n");

    if url.is_https() {
        let server_name = ServerName::try_from(host.to_owned())
            .map_err(|e| NetworkError::Tls(format!("invalid TLS server name '{host}': {e}")))?;
        let conn = ClientConnection::new(Arc::clone(tls_config), server_name)
            .map_err(|e| NetworkError::Tls(e.to_string()))?;
        let mut tls_stream = StreamOwned::new(conn, tcp);
        tls_stream
            .write_all(head.as_bytes())
            .map_err(|e| map_tls_io_err(&e))?;
        if method.allows_body() && !body_bytes.is_empty() {
            tls_stream
                .write_all(body_bytes)
                .map_err(|e| map_tls_io_err(&e))?;
        }
        tls_stream.flush().map_err(|e| map_tls_io_err(&e))?;
        read_http_response(
            &mut tls_stream,
            url,
            method,
            max_body_bytes,
            limits,
            token,
            deadline,
            true,
        )
    } else {
        let mut stream = tcp;
        stream
            .write_all(head.as_bytes())
            .map_err(|e| NetworkError::ConnectionFailed(e.to_string()))?;
        if method.allows_body() && !body_bytes.is_empty() {
            stream
                .write_all(body_bytes)
                .map_err(|e| NetworkError::ConnectionFailed(e.to_string()))?;
        }
        stream
            .flush()
            .map_err(|e| NetworkError::ConnectionFailed(e.to_string()))?;
        read_http_response(
            &mut stream,
            url,
            method,
            max_body_bytes,
            limits,
            token,
            deadline,
            false,
        )
    }
}

fn connect_with_timeout(
    host: &str,
    port: u16,
    connect_timeout: Duration,
    deadline: Instant,
    token: &CancellationToken,
    doc_space: Option<IpAddressSpace>,
    pna_policy: PrivateNetworkPolicy,
) -> Result<TcpStream, NetworkError> {
    check_cancel_and_deadline(token, deadline)?;
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|e| NetworkError::ConnectionFailed(format!("DNS resolve '{host}:{port}': {e}")))?;
    let mut last_err = None;
    for addr in addrs {
        check_cancel_and_deadline(token, deadline)?;
        if let Some(space) = doc_space {
            validate_ip_access(space, addr.ip(), pna_policy)
                .map_err(|e| NetworkError::SecurityBlocked(e.to_string()))?;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(NetworkError::Timeout(String::from(
                "connect deadline elapsed",
            )));
        }
        let per_try = connect_timeout.min(remaining);
        match TcpStream::connect_timeout(&addr, per_try) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_err = Some(e),
        }
    }
    Err(NetworkError::ConnectionFailed(match last_err {
        Some(e) => format!("connect '{host}:{port}': {e}"),
        None => format!("no addresses resolved for '{host}:{port}'"),
    }))
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn read_http_response<R: Read>(
    reader: &mut R,
    url: &HelixUrl,
    method: HttpMethod,
    max_body_bytes: usize,
    limits: NetworkLimits,
    token: &CancellationToken,
    deadline: Instant,
    is_tls: bool,
) -> Result<HttpResponse, NetworkError> {
    let mut header_buf = Vec::with_capacity(2048);
    let mut tmp = [0_u8; 4096];
    let head_end = loop {
        check_cancel_and_deadline(token, deadline)?;
        match reader.read(&mut tmp) {
            Ok(0) => {
                return Err(NetworkError::MalformedResponse(String::from(
                    "connection closed before HTTP headers completed",
                )));
            }
            Ok(n) => {
                header_buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = find_double_crlf(&header_buf) {
                    break pos;
                }
                if header_buf.len() > limits.max_header_bytes {
                    return Err(NetworkError::LimitExceeded(
                        helix_core::HelixError::LimitExceeded {
                            resource: "network_header_bytes",
                            actual: header_buf.len(),
                            limit: limits.max_header_bytes,
                        },
                    ));
                }
            }
            Err(e) if is_would_block_or_timeout(&e) => {}
            Err(e) => {
                return Err(if is_tls {
                    map_tls_io_err(&e)
                } else {
                    NetworkError::ConnectionFailed(e.to_string())
                });
            }
        }
    };

    let head = parse_http_response_head(&header_buf[..head_end], limits)?;
    let body_start = head_end + 4;
    let initial_body = &header_buf[body_start..];
    let content_type = head
        .headers
        .iter()
        .find(|h| h.name == "content-type")
        .and_then(|h| MimeType::parse(&h.value));

    let body_forbidden = method == HttpMethod::Head || matches!(head.status, 100..=199 | 204 | 304);
    let body = if body_forbidden {
        Vec::new()
    } else {
        let is_chunked = head.headers.iter().any(|h| {
            h.name == "transfer-encoding" && h.value.to_ascii_lowercase().contains("chunked")
        });
        let content_lengths: Vec<&str> = head
            .headers
            .iter()
            .filter(|h| h.name == "content-length")
            .map(|h| h.value.as_str())
            .collect();

        if is_chunked {
            let raw = read_until_eof_bounded(
                reader,
                initial_body,
                max_body_bytes.saturating_add(limits.max_header_bytes),
                token,
                deadline,
                is_tls,
            )?;
            decode_chunked_body(&raw, max_body_bytes)?
        } else if !content_lengths.is_empty() {
            let first = content_lengths[0];
            if content_lengths.iter().any(|v| *v != first) {
                return Err(NetworkError::MalformedResponse(String::from(
                    "conflicting Content-Length headers",
                )));
            }
            let expected = first.parse::<usize>().map_err(|_| {
                NetworkError::MalformedResponse(format!("invalid Content-Length '{first}'"))
            })?;
            if expected > max_body_bytes {
                return Err(NetworkError::LimitExceeded(
                    helix_core::HelixError::LimitExceeded {
                        resource: "network_response_bytes",
                        actual: expected,
                        limit: max_body_bytes,
                    },
                ));
            }
            read_exact_bounded(reader, initial_body, expected, token, deadline, is_tls)?
        } else {
            read_until_eof_bounded(
                reader,
                initial_body,
                max_body_bytes,
                token,
                deadline,
                is_tls,
            )?
        }
    };

    Ok(HttpResponse {
        final_url: url.clone(),
        status: head.status,
        reason: head.reason,
        headers: head.headers,
        content_type,
        body,
        redirect_count: 0,
    })
}

fn read_exact_bounded<R: Read>(
    reader: &mut R,
    initial: &[u8],
    expected: usize,
    token: &CancellationToken,
    deadline: Instant,
    is_tls: bool,
) -> Result<Vec<u8>, NetworkError> {
    if initial.len() >= expected {
        return Ok(initial[..expected].to_vec());
    }
    let mut out = Vec::with_capacity(expected.min(64 * 1024));
    out.extend_from_slice(initial);
    let mut buf = [0_u8; 8192];
    while out.len() < expected {
        check_cancel_and_deadline(token, deadline)?;
        let need = (expected - out.len()).min(buf.len());
        match reader.read(&mut buf[..need]) {
            Ok(0) => {
                return Err(NetworkError::MalformedResponse(format!(
                    "truncated body: got {} of {expected} bytes",
                    out.len()
                )));
            }
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if is_would_block_or_timeout(&e) => {}
            Err(e) => {
                return Err(if is_tls {
                    map_tls_io_err(&e)
                } else {
                    NetworkError::ConnectionFailed(e.to_string())
                });
            }
        }
    }
    Ok(out)
}

fn read_until_eof_bounded<R: Read>(
    reader: &mut R,
    initial: &[u8],
    max_bytes: usize,
    token: &CancellationToken,
    deadline: Instant,
    is_tls: bool,
) -> Result<Vec<u8>, NetworkError> {
    if initial.len() > max_bytes {
        return Err(NetworkError::LimitExceeded(
            helix_core::HelixError::LimitExceeded {
                resource: "network_response_bytes",
                actual: initial.len(),
                limit: max_bytes,
            },
        ));
    }
    let mut out = initial.to_vec();
    let mut buf = [0_u8; 8192];
    loop {
        check_cancel_and_deadline(token, deadline)?;
        match reader.read(&mut buf) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                let next = out.len().saturating_add(n);
                if next > max_bytes {
                    return Err(NetworkError::LimitExceeded(
                        helix_core::HelixError::LimitExceeded {
                            resource: "network_response_bytes",
                            actual: next,
                            limit: max_bytes,
                        },
                    ));
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(e) if is_would_block_or_timeout(&e) => {}
            Err(e) if is_tls && e.kind() == ErrorKind::UnexpectedEof && !out.is_empty() => {
                // Some legacy servers close TLS socket without close_notify after HTTP body.
                return Ok(out);
            }
            Err(e) => {
                return Err(if is_tls {
                    map_tls_io_err(&e)
                } else {
                    NetworkError::ConnectionFailed(e.to_string())
                });
            }
        }
    }
}

fn check_cancel_and_deadline(
    token: &CancellationToken,
    deadline: Instant,
) -> Result<(), NetworkError> {
    if token.is_cancelled() {
        return Err(NetworkError::Cancelled);
    }
    if Instant::now() > deadline {
        return Err(NetworkError::Timeout(String::from(
            "total request deadline exceeded",
        )));
    }
    Ok(())
}

fn is_would_block_or_timeout(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

fn map_tls_io_err(err: &std::io::Error) -> NetworkError {
    if let Some(inner) = err.get_ref() {
        let msg = inner.to_string();
        if msg.contains("certificate") || msg.contains("TLS") || msg.contains("handshake") {
            return NetworkError::Tls(msg);
        }
    }
    if err.kind() == ErrorKind::InvalidData {
        NetworkError::Tls(err.to_string())
    } else {
        NetworkError::ConnectionFailed(err.to_string())
    }
}

fn find_double_crlf(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|w| w == b"\r\n\r\n")
}

fn find_crlf(bytes: &[u8]) -> Option<usize> {
    bytes.windows(2).position(|w| w == b"\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_head_and_rejects_malformed() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5";
        let head = parse_http_response_head(raw, NetworkLimits::default()).unwrap();
        assert_eq!(head.status, 200);
        assert_eq!(head.reason, "OK");
        assert_eq!(head.headers.len(), 2);
        assert_eq!(head.headers[0].name, "content-type");

        assert!(parse_http_response_head(b"FTP/1.0 200 OK", NetworkLimits::default()).is_err());
        assert!(parse_http_response_head(b"HTTP/1.1 20 OK", NetworkLimits::default()).is_err());
        assert!(
            parse_http_response_head(b"HTTP/1.1 200 OK\r\nNoColon", NetworkLimits::default())
                .is_err()
        );
    }

    #[test]
    fn decodes_chunked_body_and_enforces_limits() {
        let chunked = b"5\r\nHello\r\n7;ext=1\r\n, Helix\r\n0\r\n\r\n";
        let out = decode_chunked_body(chunked, 1024).unwrap();
        assert_eq!(out, b"Hello, Helix");

        assert!(decode_chunked_body(chunked, 6).is_err());
        assert!(decode_chunked_body(b"ZZ\r\nabc\r\n0\r\n\r\n", 1024).is_err());
        assert!(decode_chunked_body(b"5\r\nabc", 1024).is_err());
    }
}
