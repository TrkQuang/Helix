# Phase 8 Navigation, URL & Networking Analysis

- **Date**: 2026-12-23
- **Scope**: Subset of WHATWG URL Standard, WHATWG HTML Navigation Model, HTTP/1.1 Semantics (RFC 9110 / RFC 9112), TLS 1.2/1.3, and MIME handling implemented in `helix-network` and `helix-runtime`.

## 1. URL Handling & Security Origins

- Parsing and normalization delegate to the `url` crate (`2.x`, `MIT OR Apache-2.0`), providing WHATWG-compliant parsing, percent-encoding, IDNA/punycode host handling, port defaults, and relative URL resolution (`base.join(href)`).
- Supported schemes:
  - `about:blank` — synthesized empty HTML document with an opaque `SecurityOrigin`.
  - `file://` — disabled by default unless explicitly permitted by `FileAccessPolicy::AllowedRoots(Vec<PathBuf>)`. Target paths are canonicalized and verified to stay within an allowed root (`starts_with`) to block path traversal (`..`).
  - `http://` and `https://` — fetched via Helix's independent HTTP/1.1 + `rustls` client.
- Disallowed/unsupported schemes (`javascript:`, `data:`, `blob:`, `ftp:`, `ws:`, `wss:`, unknown schemes) are rejected cleanly with `NetworkError::UnsupportedScheme`.
- Cross-scheme protection:
  - Remote `http://` or `https://` documents cannot navigate via redirect or load `<link rel="stylesheet">` subresources from `file://`.
  - Redirects are validated at every hop against scheme policy, allowed-root policy, and `max_redirects`.
- `SecurityOrigin` mapping uses `helix_core::SecurityOrigin`:
  - `http`/`https` → normalized tuple origin `(scheme, host, non_default_port)`.
  - `about:blank` and `file://` → unique opaque origin generated via `OriginGenerator`.

## 2. HTTP/1.1 Transport Subset

- Pure `std::net::TcpStream` + `rustls::StreamOwned` (TLS 1.2 / 1.3 via `ring` crypto provider and `webpki-roots` Mozilla CA bundle).
- **Certificate verification is mandatory and never disabled.** Invalid, expired, self-signed (untrusted), or hostname-mismatched certificates fail with `NetworkError::Tls`.
- Supported request methods: `GET` and `HEAD`.
- Headers sent: `Host`, `User-Agent: Helix/0.1`, `Accept-Encoding: identity`, `Connection: close`.
- Supported response framings:
  - `Content-Length` (validated against `max_response_bytes` before allocation).
  - `Transfer-Encoding: chunked` (overflow-safe hex chunk-size parser, bounded total bytes).
  - Close-delimited (EOF) body for responses without `Content-Length` or `chunked`.
- Redirect handling: `301`, `302`, `303`, `307`, `308` with `Location` resolution relative to current hop URL, bounded by `NetworkLimits::max_redirects` (default `10`).
- Timeouts & cancellation: connect timeout, read timeout, total request deadline, and cooperative `CancellationToken` checks between reads/hops.
- **Explicit honesty note**: HTTP/2, HTTP/3, keep-alive connection pooling, gzip/brotli decompression, cookies, caching, and full CORS/Fetch credentials handling are NOT implemented in Phase 8.

## 3. External Stylesheet & Document Pipeline

1. Parse main HTML document using `helix_dom::Document::parse_html` (bounded by `ResourceLimits`).
2. Extract `<title>` text for window title / Chrome display.
3. Scan connected HTML `<link>` elements in document order where `rel` contains ASCII-case-insensitive `stylesheet` and `href` is non-empty.
4. Resolve each `href` relative to the document base URL, enforce `validate_subresource_url`, cap count at `RuntimeLimits::max_stylesheets_per_document`, and issue bounded concurrent fetches using the document's `CancellationToken`.
5. Each stylesheet load failure records a diagnostic without crashing the document; successfully loaded stylesheets are parsed with `CssLimits` and applied in document order before `<style>` elements (note: Phase 4's `StyleResolver` already appends `<style>` elements after attached author stylesheets; exact interleaved `<link>`/`<style>` source ordering is documented as a known limitation).
6. MIME handling checks `Content-Type` (`text/html`, `text/css`, `text/plain`, charset parameter). `file://` falls back to safe extension mapping (`.html`/`.htm`, `.css`, `.txt`).

## 4. Session History & Stale-Navigation Immunity

- Every navigation allocates a monotonically increasing `NavigationId(u64)` and its own `CancellationSource`.
- Starting a new navigation cancels the previous `DocumentSession`'s `CancellationSource`.
- When background workers post `FetchEvent` messages into the runtime channel, `poll_events()` discards any event whose `NavigationId` does not match the active `DocumentSession::nav_id`.
- Therefore, a slow response from a superseded URL can **never** overwrite the active DOM, URL bar, or history entry.
- `SessionHistory` stores bounded `HistoryEntry { url, title, scroll_x, scroll_y }` records and supports `Back`, `Forward`, and `Reload`, truncating forward history when pushing a new navigation entry.
- Same-document `#fragment` navigation is detected via `HelixUrl::is_same_document_as` and currently documented as a partial/deferred feature (no JS `hashchange` or anchor scroll target lookup yet).

## 5. Error Pages

- Invalid URLs, unsupported schemes, network/DNS/TLS errors, HTTP `4xx`/`5xx` responses without HTML bodies, or runtime limit breaches render a structured, HTML-escaped internal error page inside the Web Content viewport while keeping Browser Chrome responsive for retry or back navigation.
- When an HTTP `4xx`/`5xx` response carries a real `text/html` body (e.g. a custom 404 page), Helix displays that page while recording the HTTP status code in session diagnostics.
