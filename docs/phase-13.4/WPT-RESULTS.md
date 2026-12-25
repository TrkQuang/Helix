# Phase 13.4 — WPT-Aligned Behavioral Test Results (Milestone 13.4.7)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Test Harness:** `crates/helix-servo-shell/tests/wpt_compat.rs` + `crates/helix-servo-shell/tests/origin_isolation_sop.rs`  
**Environment:** `helix-servo.exe -M` (zero-capability Windows `AppContainer`, `Low IL 0x1000`, `Caps=0`, `512 MiB` Job cap) against local loopback multi-origin HTTP servers  
**Raw Log:** `docs/phase-13.4/data/wpt-results.txt`

> **Note:** Rather than vendoring large portions of the upstream WPT repository, Helix runs targeted WPT-aligned behavioral checks inside the real multi-process sandboxed browser engine via `--probe-js`.

---

## 1. Summary Counts

| Suite | Groups Executed | Passed | Failed | Skipped | Unsupported Specs Observed |
|---|---:|---:|---:|---:|---|
| `wpt_compat.rs` | 4 | **4** | **0** | 0 | `Element.checkVisibility()`, `requestIdleCallback` (`undefined`) |
| `origin_isolation_sop.rs` | 4 | **4** | **0** | 0 | COOP / `Origin-Agent-Cluster` (absent in Servo `0.9.0`) |
| **Total** | **8** | **8** | **0** | **0** | — |

---

## 2. Detailed Assertion Matrix

| Domain | Check | Result | Classification |
|---|---|---|---|
| **IntersectionObserver** | Constructor validation (`SyntaxError` on bad `rootMargin`, `RangeError` on `threshold: [1.5]`) | **PASS** | — |
| **IntersectionObserver** | Initial entry (`isIntersecting: true`, `intersectionRatio: 1`, rects, `time`) | **PASS** | — |
| **IntersectionObserver** | Off-screen target (`isIntersecting: false`) | **PASS** | — |
| **IntersectionObserver** | Explicit scroll-container `root` (`isIntersecting: false`) | **PASS** | — |
| **IntersectionObserver** | `takeRecords()`, `unobserve()`, `disconnect()` | **PASS** | — |
| **DOM & Visibility** | `document.visibilityState` (`"visible"`), `document.hidden` (`false`) | **PASS** | — |
| **DOM & Visibility** | `Element.checkVisibility()` | `UNSUPPORTED` (`undefined`) | Upstream Servo `0.9.0` limitation |
| **Geometry** | `getBoundingClientRect()` (`120×60`), `getClientRects().length === 1` | **PASS** | — |
| **Observers** | `ResizeObserver` (`contentRect.width === 120`), `MutationObserver` | **PASS** | — |
| **Event Loop** | `Promise` microtask before `setTimeout(0)` (`sync,micro,timer`) | **PASS** | — |
| **Event Loop** | `requestAnimationFrame` fires | **PASS** | — |
| **Event Loop** | `requestIdleCallback` | `UNSUPPORTED` (`undefined`) | Upstream Servo `0.9.0` limitation |
| **DOM Events** | Capture → target → bubble (`cap,tgt,bub`) | **PASS** | — |
| **DOM Events** | `AbortController` / `AbortSignal` cancels listener | **PASS** | — |
| **Web APIs** | `fetch` JSON GET, `URL`/`URLSearchParams`, `FormData`, `Blob`, `File`, `TextEncoder`/`TextDecoder`, `MessageChannel`, `BroadcastChannel`, `adoptedStyleSheets`, `FontFace`, `visualViewport` | **PASS** | — |
| **Web APIs** | `WebSocket` constructor exposed (`"function"`) | **PASS (presence)** | Live WS echo server not executed in 13.4 |
| **CORS & Security** | Same-origin allowed; cross-origin without ACAO blocked; ACAO `*` allowed; `OPTIONS` preflight verified | **PASS** | — |
| **CSP** | `script-src 'none'` blocked inline `<script>` (`false`) | **PASS** | — |
| **Referrer Policy** | `no-referrer` stripped `Referer` header | **PASS** | — |
| **Secure Context** | `window.isSecureContext === true` on `http://127.0.0.1` | **PASS** | — |
| **Storage** | `localStorage`, `sessionStorage`, `IndexedDB` (`open/put/get` `"ok:ok_val"`) under `AppContainer` | **PASS** | — |
| **SOP & Isolation** | Same-origin DOM allowed; cross-origin `contentDocument===null`, `contentWindow.document` / `parent` / `top` throw `SecurityError`; `postMessage` origin & targetOrigin filter; cross-host cookies isolated; sandbox/`data:`/`blob:` iframes | **PASS** | — |
| **Process Isolation** | Same-origin reuse (1 proc); cross-port + `localhost` (3 procs); cross-scheme `http://` vs `https://` (2 procs) | **PASS** | — |
| **COOP / OAC** | `Cross-Origin-Opener-Policy` / `Origin-Agent-Cluster` | `UNSUPPORTED` | Upstream Servo `0.9.0` limitation |

---

## 3. Helix Regressions Observed
- **Zero (0)** Helix regressions detected across all 8 suites.
