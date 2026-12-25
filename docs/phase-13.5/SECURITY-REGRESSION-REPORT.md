# Phase 13.5 Milestone 13.5.7 — Security Regression Report

- **Date:** 2026-12-25
- **Branch:** `feature/phase-13.5-rendering-completeness`
- **G8 Security Gate Verdict:** **GO**

## 1. Live Release Windows `AppContainer` Token Verification (`release-appcontainer-tokens.txt`)
Verified on final Phase 13.5 MSVC Release `helix-servo.exe -M` (3 distinct HTTPS origins: `example.com`, `example.org`, `iana.org`):

| PID | Role | `IsAppContainer` | Integrity Level | Capabilities | `InJob` | `StrictHandle` | `NoChildProc` | Handles |
|---:|---|---|---|---|---|---|---|---|
| `20304` | Browser Shell | `False` | Medium (`0x2000`) | `0` | `True` | `False` | `False` | 920 |
| `12172` | Renderer | **`True`** | **Low (`0x1000`)** | **`0`** | **`True`** | **`True`** | **`True`** | 272 |
| `16712` | Renderer | **`True`** | **Low (`0x1000`)** | **`0`** | **`True`** | **`True`** | **`True`** | 259 |
| `21868` | Renderer | **`True`** | **Low (`0x1000`)** | **`0`** | **`True`** | **`True`** | **`True`** | 279 |

- **AppContainer SID:** `S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158` (exact SID, wildcard `S-1-15-2-1` forbidden).
- **Orphan processes after shutdown:** **`HELIX_LEFTOVER=0`** (and `0` across all 93 soak cycles).

## 2. Preserved Security Boundaries
- **Zero-capability AppContainer + Job Object (`512 MiB` shared ceiling / `256 MiB` default):** Unchanged.
- **`ProcessSiteKey` schemeful+port isolation:** Preserved in `servo-constellation-0.9.0` across `site_event_loops` and `BrowsingContextGroup::event_loops`.
- **Exact-SID Named Pipe ACL + Broker-Pull IPC + stale IOCP fix:** Preserved in `ipc-channel-0.23.2`.
- **Private Browsing (`--private`):** Wired to Servo's separate `private_resource_threads` and `private_storage_threads`; verified cookie and `localStorage` isolation (`{"hdr":"NONE","doc":"","ls":null}`).
- **Content Security Policy (`script-src 'none'`):** Verified inline script blocked (`PROBE_JSON=true`).
- **Rust Memory Safety Audit:**
  - **19 / 19** safe Helix crates enforce `#![forbid(unsafe_code)]` (`helix-browser`, `helix-core`, `helix-css`, `helix-dom`, `helix-events`, `helix-gpu`, `helix-html`, `helix-ipc`, `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-layout`, `helix-network`, `helix-paint`, `helix-runtime`, `helix-security`, `helix-servo-shell`, `helix-style`, `helix-window`).
  - **`helix-sandbox`** is the sole Win32 FFI crate (`unsafe_code = "deny"`).
- **Forbidden DLLs:** `0` Chromium, CEF, WebView2, GStreamer, FFmpeg, or OpenSSL 1.1.x DLLs.

## 3. Security Test Suites
*(Exact final pass counts recorded in [TEST-COVERAGE-REPORT.md](TEST-COVERAGE-REPORT.md) after full CI execution.)*
- `helix-sandbox` unit & negative isolation tests (root GNU workspace)
- `origin_isolation_sop` (schemeful/port/opaque/sandboxed process isolation, CORS, cross-origin iframe, cookie port/host rules)
- `sandbox_crash_recovery` (external `taskkill /F` on one AppContainer renderer; browser + sibling survive; 0 orphans)
- `web_platform_apis::private_browsing_cli_isolates_cookies_and_storage`
- `web_platform_apis::web_platform_apis_full_matrix` (CSP `script-src 'none'`)
