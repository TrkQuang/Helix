# Phase 13.5 Milestone 13.5.4 — Network & Resource Loading Report

- **Date:** 2026-12-25
- **Branch:** `feature/phase-13.5-rendering-completeness`
- **Engine:** `servo-net = "=0.9.0"` (locally patched under `crates/helix-servo-shell/patches/servo-net-0.9.0`)

## 1. Happy Eyeballs (RFC 8305) Restoration
In upstream `servo-net-0.9.0/connector.rs:56`, `HyperHttpConnector::set_happy_eyeballs_timeout(None)` explicitly disabled RFC 8305 dual-stack racing, forcing sequential connection attempts that stall or fail on IPv6-blackholed networks.

- **Patch applied:** `inner.set_happy_eyeballs_timeout(Some(Duration::from_millis(300)));` (matching `hyper-util`'s default 300 ms Connection Attempt Delay).
- **Diff:** `crates/helix-servo-shell/patches/servo-net-0.9.0.diff`
- **TLS & ALPN:** Preserves `rustls` + `aws-lc-rs` provider, HTTP/1.1 + HTTP/2 (`ALPN_H2`, `http2_max_header_list_size = 64 KiB`), and `http/1.1` ALPN for WebSockets (`http_loader.rs:2252`).

## 2. Automated Live Network Verification (`tests/network_loading.rs`, `-M` AppContainer)

| Capability | Test Probe | Result | Actual Output / Evidence |
|---|---|---|---|
| HTTP/1.1 301 Redirect | `fetch('/redir-301')` | **PASS** | `"r301":"200:REDIRECT"` |
| HTTP/1.1 307 Redirect | `fetch('/redir-307')` | **PASS** | `"r307":"200:REDIRECT"` |
| Chunked Transfer Encoding | `fetch('/chunked')` | **PASS** | `"chunked":"hello-world"` |
| `Accept-Encoding` Negotiation | Server header capture | **PASS** | `Accept-Encoding: gzip, deflate, br, zstd` |
| Gzip Content-Encoding Decode | RFC 1952 gzip response | **PASS** | `"gzip":"GZIP_OK_PAYLOAD"` |
| Range Requests (`206 Partial Content`) | `Range: bytes=0-9` | **PASS** | `"range":"206:0123456789"` |
| Streaming `fetch()` (`ReadableStream`) | `sr.body.getReader()` | **PASS** | `"stream":"3:A:B:C"` |
| Request Cancellation | `AbortController.abort()` | **PASS** | `"abort":"AbortError"` |
| IPv6 Loopback Connectivity | `http://[::1]:<port>/` | **PASS** | `IPv6 OK:v6` |
| Live HTTPS Navigation | `https://www.iana.org/domains/reserved` | **PASS** | `title = "IANA-managed Reserved Domains"` |
| Navigation Timing `nextHopProtocol` | `performance.getEntriesByType('navigation')[0].nextHopProtocol` | **PARTIAL (Upstream Gap)** | Returned empty string `""` in Servo `0.9.0` |

## 3. Known Upstream Network Limitations
- **HTTP/3 (QUIC):** Not implemented in `servo-net-0.9.0`.
- **Navigation Timing `nextHopProtocol`:** Empty string reported by Servo `0.9.0` even over HTTPS.
- **`--private` Isolation:** Enabled alongside this batch via `servo-constellation-0.9.0` (`DEFAULT_PRIVATE_BROWSING` + `set_default_private_browsing()`), verified separately in `tests/web_platform_apis.rs`.
- **Test Harness Note:** Local HTTP test servers on Windows must call `stream.set_nonblocking(false)` after `accept()` because Winsock inherits non-blocking mode from the listener.
