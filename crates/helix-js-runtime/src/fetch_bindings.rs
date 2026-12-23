//! Web Fetch subset (`fetch`, `Headers`, `Request`, `Response`, `AbortController`, `AbortSignal`)
//! routed asynchronously through `helix-network`'s worker pool with SOP + explicit CORS gating.

use std::collections::HashMap;
use std::rc::Rc;

use helix_js::{JsHostCallback, JsValue};
use helix_js_bindings::{arg_at, require_args, to_dom_string, DomExceptionName};
use helix_network::{
    is_forbidden_request_header, CancellationSource, HelixUrl, HttpHeader, HttpMethod,
};
use helix_security::CredentialsMode;

use crate::dom_host::SharedDomHost;

/// A queued JavaScript `fetch()` request waiting for `BrowserRuntime` to dispatch on worker pool.
#[derive(Clone, Debug)]
pub struct PendingJsFetch {
    /// Per-document monotonic fetch identifier.
    pub fetch_id: u64,
    /// Resolved target URL.
    pub url: HelixUrl,
    /// Validated HTTP method (`GET`, `HEAD`, `POST`, `PUT`, `DELETE`, `PATCH`).
    pub method: HttpMethod,
    /// Fetch credentials mode (`Omit`, `SameOrigin`, `Include`).
    pub credentials: CredentialsMode,
    /// Validated non-forbidden request headers.
    pub headers: Vec<HttpHeader>,
    /// Optional request body bytes (`POST`/`PUT`/`PATCH`).
    pub body: Option<Vec<u8>>,
    /// Serialized document origin header (sent for CORS evaluation).
    pub origin_header: Option<String>,
    /// Linked cancellation source aborted by `AbortController.abort()` or navigation disposal.
    pub cancel: CancellationSource,
}

/// Completed HTTP response payload passed back into the JS realm on the main thread.
#[derive(Clone, Debug)]
pub struct JsFetchOutcome {
    /// Final URL after redirects.
    pub url: String,
    /// HTTP status code.
    pub status: u16,
    /// HTTP status reason phrase.
    pub status_text: String,
    /// Lowercased response headers.
    pub headers: Vec<(String, String)>,
    /// Raw response bytes (exposed as `.text()`, `.json()`, `.arrayBuffer()`).
    pub body: Vec<u8>,
}

/// Tracks queued and active JS `fetch()` requests plus their abort handles.
#[derive(Default)]
pub struct FetchRegistry {
    next_id: u64,
    total_started: usize,
    pending: Vec<PendingJsFetch>,
    active_cancels: HashMap<u64, CancellationSource>,
}

impl FetchRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self {
            next_id: 1,
            total_started: 0,
            pending: Vec::new(),
            active_cancels: HashMap::new(),
        }
    }

    /// Drains newly queued fetch requests for `BrowserRuntime` to spawn on worker threads.
    pub fn take_pending(&mut self) -> Vec<PendingJsFetch> {
        std::mem::take(&mut self.pending)
    }

    /// Cancels an active fetch immediately (called from `AbortController.abort()`).
    pub fn abort(&mut self, fetch_id: u64) -> bool {
        if let Some(src) = self.active_cancels.remove(&fetch_id) {
            src.cancel();
            return true;
        }
        false
    }

    /// Removes a completed fetch's cancel handle.
    pub fn finish(&mut self, fetch_id: u64) {
        self.active_cancels.remove(&fetch_id);
    }

    /// Cancels every active fetch and clears queued entries (called on document disposal).
    pub fn cancel_all(&mut self) {
        self.pending.clear();
        for (_, src) in self.active_cancels.drain() {
            src.cancel();
        }
    }
}

/// Registers Fetch & abort bridge functions.
#[allow(clippy::too_many_lines)]
pub fn build_fetch_bridge_fns(host: &SharedDomHost) -> Vec<(String, JsHostCallback)> {
    let mut fns: Vec<(String, JsHostCallback)> = Vec::new();

    // fetchStart(urlStr, methodStr, headerPairs, bodyOpt) -> fetchIdStr
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("fetchStart"),
            Box::new(move |args| {
                require_args("fetch", args, 2)?;
                let raw_url = to_dom_string(arg_at(args, 0))?;
                let method_str = to_dom_string(arg_at(args, 1))?.to_ascii_uppercase();
                let method = match method_str.as_str() {
                    "GET" => HttpMethod::Get,
                    "HEAD" => HttpMethod::Head,
                    "POST" => HttpMethod::Post,
                    "PUT" => HttpMethod::Put,
                    "DELETE" => HttpMethod::Delete,
                    "PATCH" => HttpMethod::Patch,
                    other => {
                        return Err(DomExceptionName::TypeError
                            .into_js_error(format!("fetch method '{other}' is unsupported")))
                    }
                };
                let credentials = match args.get(4) {
                    Some(JsValue::String(s)) => match s.as_str() {
                        "omit" => CredentialsMode::Omit,
                        "include" => CredentialsMode::Include,
                        _ => CredentialsMode::SameOrigin,
                    },
                    _ => CredentialsMode::SameOrigin,
                };
                let mut headers = Vec::new();
                if let Some(JsValue::Array(pairs)) = args.get(2) {
                    for pair in pairs {
                        if let JsValue::Array(kv) = pair {
                            if kv.len() >= 2 {
                                let name = to_dom_string(&kv[0])?.to_ascii_lowercase();
                                let value = to_dom_string(&kv[1])?;
                                if is_forbidden_request_header(&name) {
                                    return Err(DomExceptionName::SecurityError.into_js_error(
                                        format!("forbidden request header '{name}'"),
                                    ));
                                }
                                headers.push(HttpHeader { name, value });
                            }
                        }
                    }
                }
                let body = match args.get(3) {
                    Some(JsValue::String(s)) => Some(s.as_bytes().to_vec()),
                    Some(JsValue::Bytes(b)) => Some(b.clone()),
                    Some(JsValue::Null | JsValue::Undefined) | None => None,
                    Some(other) => Some(to_dom_string(other)?.into_bytes()),
                };

                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                let next_count = st.fetches.total_started + 1;
                st.limits.check_fetch_requests(next_count)?;
                let resolved = st
                    .doc_url
                    .resolve_relative(&raw_url)
                    .map_err(|e| DomExceptionName::TypeError.into_js_error(e.to_string()))?;
                if st.doc_url.is_http_or_https() && resolved.is_file() {
                    return Err(DomExceptionName::SecurityError
                        .into_js_error("remote document cannot fetch file:// resources"));
                }
                if !resolved.is_http_or_https() && !resolved.is_about_blank() {
                    return Err(DomExceptionName::SecurityError.into_js_error(format!(
                        "unsupported fetch scheme '{}'",
                        resolved.scheme()
                    )));
                }
                if let Some(ref b) = body {
                    if b.len() > 4 * 1024 * 1024 {
                        return Err(DomExceptionName::TypeError
                            .into_js_error("fetch request body exceeds 4 MiB limit"));
                    }
                }
                let id = st.fetches.next_id.max(1);
                st.fetches.next_id = id.saturating_add(1);
                st.fetches.total_started = next_count;
                let cancel = CancellationSource::new();
                let origin_ser = st.origin.serialize();
                let origin_header = if origin_ser == "null" {
                    None
                } else {
                    Some(origin_ser)
                };
                st.fetches.active_cancels.insert(id, cancel.clone());
                st.fetches.pending.push(PendingJsFetch {
                    fetch_id: id,
                    url: resolved,
                    method,
                    credentials,
                    headers,
                    body,
                    origin_header,
                    cancel,
                });
                Ok(JsValue::String(id.to_string()))
            }),
        ));
    }

    // fetchAbort(fetchIdStr)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("fetchAbort"),
            Box::new(move |args| {
                if let Some(JsValue::String(s)) = args.first() {
                    if let Ok(id) = s.parse::<u64>() {
                        let aborted = h.borrow_mut().fetches.abort(id);
                        return Ok(JsValue::Bool(aborted));
                    }
                }
                Ok(JsValue::Bool(false))
            }),
        ));
    }

    // isForbiddenHeader(name) -> bool
    fns.push((
        String::from("isForbiddenHeader"),
        Box::new(|args| {
            let name = to_dom_string(arg_at(args, 0))?;
            Ok(JsValue::Bool(is_forbidden_request_header(&name)))
        }),
    ));

    fns
}
