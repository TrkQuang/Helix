# Phase 11 Repository & Security Audit

- **Date:** `2026-12-24`
- **Base Branch / Commit:** `main` at `9df60c50f0ae12ae11c003f5fc90090e9ef15630` (synced with `origin/main`)
- **Working Branch:** `feature/phase-11-security-isolation` (created cleanly from `9df60c5`)
- **Safety Posture at Baseline:** All 16 existing crates enforce `#![forbid(unsafe_code)]`; zero regex; zero embedded Chromium/Blink/WebKit/Gecko/Servo.

## 1. Git Ancestry Verification
Verified with `git log --oneline --graph` and `git merge-base`:
- `9df60c5` merges `feature/phase-10-dom-webapis` (`c9b9494`) into `main`.
- `fe14cb8` merges `feature/phase-9-javascript` (`e84e7ef`) into `main`.
- Phase 8 (`helix-network`, `helix-runtime`, `helix-window`), Phase 7 (`helix-gpu`), and Phase 6 (`helix-paint`) are all ancestors of `main`.
- No uncommitted or untracked files existed prior to branching.

## 2. Audit of Existing 16 Crates

| Crate | Security-Relevant Capabilities Existing at `9df60c5` | Key Gaps / Risks |
|---|---|---|
| `helix-core` | `SecurityOrigin` (`Opaque(u64)` / `Tuple`), `OriginGenerator`, `ResourceLimits` | No `Site` / schemeful same-site, no eTLD+1 registrable domain, no Secure Context check |
| `helix-network` | `HelixUrl` (`url` crate), `SchemePolicy`, `FileAccessPolicy` (canonicalized root check), `rustls` + `webpki-roots` TLS 1.2/1.3, `NetworkLimits`, `is_forbidden_request_header`, basic ACAO check, `validate_redirect` (blocks remote→`file://`), `validate_js_fetch_request` | No DNS/IP Private Network Access (PNA) check (`127.0.0.0/8`, `10/8`, `172.16/12`, `192.168/16`, `169.254/16`, `::ffff:*`); no CORS `OPTIONS` preflight, no `Access-Control-Allow-Credentials`/`Methods`/`Headers`/`Expose-Headers`/`Max-Age`, no cross-origin redirect `Origin: null` tainting, no `Vary: Origin` tracking, no userinfo check on CORS redirects, no Mixed Content upgrade/blocking |
| `helix-html` | `IncrementalHtmlParser`, `max_input_bytes`, `max_tokens`, `max_dom_depth`, `max_dom_nodes` | No `<meta http-equiv="Content-Security-Policy">` extraction integrated into runtime |
| `helix-dom` | Arena generational `NodeId`, `DocumentId` ownership | No `blob:` URL origin association |
| `helix-events` | Bounded dispatch, `capture`/`target`/`bubble` | — |
| `helix-css` / `helix-style` | `CssLimits`, recursion/variable caps, cycle detection | Inline `<style>` not gated by CSP `style-src` |
| `helix-layout` / `helix-paint` / `helix-gpu` | `LayoutLimits`, `PaintLimits`, `GpuLimits` | Runs inside the same OS process as runtime & JS |
| `helix-js` / `helix-js-bindings` / `helix-js-runtime` | QuickJS-NG isolated inside `helix-js`, `JsRuntimeLimits`, hard heap cap, preemptive timeout interrupt, `WeakRef` handles, forbidden header check | `eval()`/`new Function()` not gated by CSP `'unsafe-eval'`; `fetch()` limited to `GET`/`POST` with no `credentials` option; `Headers` whitespace normalization bug |
| `helix-runtime` | `DocumentSession` lifecycle, `NavigationId` stale drop, `validate_js_fetch_cors_response` | No CSP header/`<meta>` parsing or enforcement; no Mixed Content gate; single-process (JS shares OS process with network & filesystem) |
| `helix-window` / `helix-browser` | `winit` single event loop (`ControlFlow::WaitUntil`), CLI `self-check` (24/24) | No `renderer-worker` out-of-process subcommand; no OS-level Job Object / Restricted Token / Mitigation sandbox |

## 3. Dependency & License Baseline
Existing crates already locked in `Cargo.lock` that Phase 11 can reuse cleanly with zero unnecessary bloat:
- `ring 0.17.14` (ISC/OpenSSL) — used for SHA-256/384/512 CSP hash matching (zero custom cryptography).
- `url 2` (MIT/Apache-2.0) — WHATWG URL parsing & host classification.
- `windows-sys 0.61.2` (MIT/Apache-2.0) — Win32 Job Objects, Restricted Tokens, Process Mitigation Policies, `GetProcessMemoryInfo` (isolated strictly in `crates/helix-sandbox`).

## 4. Prioritized Phase 11 Plan
1. `helix-security` (`#![forbid(unsafe_code)]`): Origin/Site, Secure Context, `about:blank` inheritance, `BlobUrlRegistry`, PNA/IPv4-mapped-IPv6 classification, Mixed Content, `RendererCapabilities`.
2. Full SOP & CORS engine (`helix-security::cors` + `helix-network` + `helix-js-runtime` + `helix-runtime`): `OPTIONS` preflight, `PreflightCache`, credentials mode, `Access-Control-Expose-Headers` filtering, `Origin: null` redirect tainting, userinfo rejection, PNA IP validation right before `TcpStream::connect_timeout`.
3. CSP Level 3 parser & live runtime enforcement (`script-src`, `style-src`, `connect-src`, `img-src`, `font-src`, `object-src`, `base-uri`, `form-action`, `frame-ancestors`, `upgrade-insecure-requests`, nonces, SHA-256/384/512 hashes, `eval`/`Function` blocking, `Report-Only` violations).
4. `helix-ipc` (`#![forbid(unsafe_code)]`): Zero-`serde` typed binary framed protocol (`HLXI`, v1), pre-allocation bounds checks, correlation tracking, and `BrokerCapabilityGate`.
5. `helix-sandbox` (`#![deny(unsafe_code)]`, audited Win32 FFI only) + out-of-process `helix renderer-worker` with Job Object, UI restrictions, memory cap, active process limit, self-hardening mitigations, and crash recovery.
6. Vendored official WPT security fixtures, release benchmarks, real OS memory comparison, and `self-check` upgrade.
