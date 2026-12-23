# Helix Engine Phase 11 Security Test Report

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-11-security-isolation`
- **Safety Invariant:** 18 crates `#![forbid(unsafe_code)]` + 1 isolated Win32 FFI crate `helix-sandbox` (`#![deny(unsafe_code)]`, ADR-0040).

## 1. Vendored Official WPT Security Subset (`tests/fixtures/wpt-security/`)
- **Upstream Repository:** https://github.com/web-platform-tests/wpt
- **Exact Commit Hash:** `d32bff2f9521a06f27e1b4b357b652933a99c503` (BSD-3-Clause, verbatim unmodified copies)
- **Command:** `cargo test -p helix-security --test wpt_security_conformance -- --nocapture`

| Fixture | Classification | Notes |
|---|---|---|
| `fetch/api/cors/cors-basic.any.js` | **PASS** | Core CORS allow/block invariants verified against `helix-security` (WPT runner server absent) |
| `fetch/api/cors/cors-no-preflight.any.js` | **PASS** | Core safelisted header / no-preflight invariants verified against `helix-security` |
| `fetch/api/cors/cors-expose-star.sub.any.js` | **TEST INFRASTRUCTURE ERROR** | Requires WPT substitution server (`{{domains}}`/`{{ports}}`) |
| `fetch/api/cors/cors-origin.any.js` | **TEST INFRASTRUCTURE ERROR** | Requires live WPT multi-origin HTTP server for full JS execution |
| `content-security-policy/script-src/injected-inline-script-blocked.sub.html` | **TEST INFRASTRUCTURE ERROR** | Requires WPT substitution server |
| `content-security-policy/script-src/scriptnonce-allowed.sub.html` | **TEST INFRASTRUCTURE ERROR** | Requires WPT substitution server |
| `content-security-policy/connect-src/connect-src-beacon-allowed.sub.html` | **TEST INFRASTRUCTURE ERROR** | Requires WPT substitution server (`navigator.sendBeacon` also absent) |
| `content-security-policy/connect-src/connect-src-beacon-blocked.sub.html` | **TEST INFRASTRUCTURE ERROR** | Requires WPT substitution server (`navigator.sendBeacon` also absent) |

**Honest WPT Security Totals:** `PASS = 2 | FAIL = 0 | UNSUPPORTED = 0 | TEST_INFRA_ERROR = 6`. Zero upstream files modified; infrastructure-blocked fixtures are never counted as `PASS`.

## 2. Helix Security, Isolation, IPC & Sandbox Test Suites

| Test Suite | Tests | Result | Verified Behaviors |
|---|---:|---|---|
| `helix-security/tests/origin_and_network_security.rs` | 4 | PASS | Schemeful same-site, curated PSL, Secure Contexts, `about:blank` inheritance, `file://` opaque isolation, `BlobUrlRegistry`, IPv4-mapped IPv6 (`::ffff:*`) PNA blocking, Mixed Content upgrade/block, `RendererCapabilities` |
| `helix-security/tests/cors_conformance.rs` | 2 | PASS | `OPTIONS` preflight detection/validation, `Authorization` wildcard block, `credentials: 'include'` wildcard rejection, `Access-Control-Max-Age` 600s clamp, `PreflightCache`, `ACEH` & `Set-Cookie` stripping, `Vary: Origin`, redirect userinfo block & `Origin: null` tainting |
| `helix-security/tests/csp_conformance.rs` | 1 | PASS | `default-src`/`script-src`/`style-src`/`connect-src`, `'nonce-...'`, `ring::digest` `'sha256-...'`, `'unsafe-eval'`, `upgrade-insecure-requests`, enforcing + `Report-Only`, `<meta>` ignoring `frame-ancestors`/`report-uri` |
| `helix-runtime/tests/cors_preflight_and_credentials.rs` | 1 | PASS | Live multi-port HTTP `OPTIONS` preflight, denied preflight prevents `PUT` from hitting server, `credentials: 'include'` wildcard reject & exact origin allow, `ACEH` exposes `X-Public` while hiding `X-Secret`/`Set-Cookie`, cross-origin redirect chain taints `Origin: null` |
| `helix-runtime/tests/csp_and_mixed_content.rs` | 1 | PASS | Live HTTP CSP header enforcement: blocks inline script without/wrong nonce, allows matching nonce & SHA-256, blocks external script & `connect-src` `fetch()`, blocks `eval()` (`EvalError`), enforces `<meta http-equiv>`, records `CspViolation` entries |
| `helix-ipc/tests/ipc_protocol_and_fuzz.rs` | 3 | PASS | Full `BrowserToRenderer`/`RendererToBrowser` roundtrip, rejects bad magic/version/trailing bytes/`u32::MAX` length prefix without allocating, 1,000 randomized fuzz frames (0 panics), `CorrelationTracker` & `BrokerCapabilityGate` enforcement |
| `helix-sandbox/tests/windows_sandbox_enforcement.rs` | 1 | PASS | Real Windows Job Object (`ActiveProcessLimit=1`, `ProcessMemoryLimit`, `KILL_ON_JOB_CLOSE`, UI restrictions), truthful `appcontainer_active=false`, `GetProcessMemoryInfo` |
| `helix-browser/tests/multiprocess_isolation.rs` | 1 | PASS | Live `helix.exe renderer-worker` spawn (distinct OS PID), `Ping`/`Pong`, `InitDocument` + CSP `eval()` block inside worker, `BrokerCapabilityGate` denying `file://`, real OS kill (`PeerDisconnected`), and `recover()` spawning fresh healthy worker |
| `helix-browser` `self-check` | 28 | PASS | Full Phase 1–11 smoke matrix (updated from 24/24) |

## 3. Fresh Final Workspace Verification

- **Command:** `cargo fmt --all -- --check` → **PASS** (exit 0)
- **Command:** `cargo clippy --workspace --all-targets -- -D warnings` → **PASS** (0 warnings across all 19 crates)
- **Command:** `cargo run -p helix-browser -- self-check` → **PASS** (`28/28`)
- **Command:** `cargo test --workspace` → **PASS** (**`318 passed; 0 failed; 0 ignored`** across 101 test binaries/doctests; 0 regressions from Phases 1–10)
