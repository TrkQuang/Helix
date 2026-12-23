# Helix Engine Security Architecture (Phase 11)

- **Date:** `2026-12-24`
- **Status:** Baseline Specification & Implementation Blueprint

## 1. Origin, Site & Context Model
- **Origin (`helix_core::SecurityOrigin`):** Normalized `(scheme, host, port)` tuple with default ports stripped (`http`/`ws`: 80, `https`/`wss`: 443), or unique `Opaque(u64)` nonce serialized as `"null"`. String URL comparisons are never used for origin equality.
- **Schemeful Same-Site (`helix_security::origin::Site`):** `(scheme, registrable_domain)` derived via a curated multi-label Public Suffix List (PSL) subset (explicitly documented; IP literals and `localhost` map directly to themselves; opaque origins never match).
- **`about:blank` Origin Inheritance:** `DocumentOriginContext` supports inheriting the creator document's origin for `about:blank` subframes/popups while keeping top-level untrusted `about:blank` opaque.
- **`file://` Isolation:** Every `file://` document receives a unique opaque origin (`Opaque(n)`). Remote `http(s)` and `about:blank` documents are strictly blocked from navigating, redirecting, or fetching `file://` resources.
- **`blob:` URL Origin Association:** `BlobUrlRegistry` mints `blob:<origin>/<id>` bound strictly to the creator's `SecurityOrigin`. Lookup succeeds **only** for same-origin callers; disposal revokes all blobs owned by the document.
- **Secure Contexts (W3C):** `https:`, `wss:`, `127.0.0.0/8`, `::1`, `localhost`, and `*.localhost` qualify as potentially trustworthy.
- **Mixed Content:** Active mixed content (`script`, `stylesheet`, `fetch`, `font`, `object`) from HTTPS documents to non-trustworthy HTTP targets is blocked by default; when CSP `upgrade-insecure-requests` is active, `http://` upgrades to `https://` prior to fetch.

## 2. Same-Origin Policy & CORS Model
Helix explicitly separates three stages:
1. **Network Request Sent:** Subject to scheme, Mixed Content, CSP `connect-src`, Private Network Access (PNA), forbidden header checks, and URL userinfo rejection.
2. **Response Received by Browser:** Raw HTTP status & headers are visible solely to the privileged network/broker layer (for CSP, redirect checks, `PreflightCache`, and diagnostics).
3. **Response Exposed to JavaScript:** Cross-origin responses require matching `Access-Control-Allow-Origin` (wildcard `*` forbidden when `credentials == Include`), `Access-Control-Allow-Credentials: true` when credentialed, and strict header filtering (only CORS-safelisted response headers + `Access-Control-Expose-Headers`; `Set-Cookie`/`Set-Cookie2` always stripped).

Non-simple requests (`PUT`/`DELETE`/`PATCH` or non-safelisted headers) trigger a real HTTP `OPTIONS` preflight cached per `(origin, url, method, headers)` bounded by `Access-Control-Max-Age` (clamped to `600s`). Cross-origin redirect chains validate CORS on the redirect hop and taint `Origin` to `"null"`.

## 3. Content Security Policy (CSP Level 3)
Multiple `Content-Security-Policy` headers intersect (all enforcing policies must allow); `Content-Security-Policy-Report-Only` headers record violations without blocking. `<meta http-equiv="Content-Security-Policy">` tags are enforced while ignoring `frame-ancestors` and `report-uri` per W3C CSP §3.1.
- Inline `<script>`/`<style>` require `'unsafe-inline'`, a matching `'nonce-...'`, or a matching `'sha256-...'`/`'sha384-...'`/`'sha512-...'` computed via `ring::digest`.
- `eval()` / `new Function()` are blocked unless `'unsafe-eval'` is permitted.
- All resource URLs (`script-src`, `style-src`, `img-src`, `connect-src`, `font-src`, `object-src`, `base-uri`, `form-action`) fall back to `default-src` where appropriate per CSP Level 3 fallback rules.

## 4. Capability-Based Isolation
Each renderer context carries an immutable `RendererCapabilities` descriptor (`allow_filesystem = false`, `allow_subprocesses = false`, `allow_network_broker`, `max_ipc_bytes`, `max_renderer_memory_bytes`, `max_concurrent_fetches`). Every IPC request leaving the renderer passes through `BrokerCapabilityGate`.
