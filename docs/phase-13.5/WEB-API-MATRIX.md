# Phase 13.5 Milestone 13.5.3 — Web Platform API Matrix

- **Date:** 2026-12-25
- **Branch:** `feature/phase-13.5-rendering-completeness`
- **Test Binary:** `crates/helix-servo-shell/tests/web_platform_apis.rs` (`-M` AppContainer, `3/3 PASS` in `9.29s`)
- **Zero Fake Shims:** Every result reflects native `servo = "=0.9.0"` behavior (plus Phase 13.4/13.5 prefs/patches).

## 1. DOM, HTML & Components

| API / Feature | Status | Actual Probe Output |
|---|---|---|
| Shadow DOM (`attachShadow` open + `<slot>`) | **PASS** | `shadowDom: true` |
| Custom Elements (`customElements.define` + `connectedCallback`) | **PASS** | `customElements: true` |
| HTML `<template>` (`content`) | **PASS** | `template: true` |
| `MutationObserver` / `ResizeObserver` / `IntersectionObserver` | **PASS** | Verified in Phase 13.4 `wpt_compat` (re-run in 13.5.9 CI) |
| `requestIdleCallback` | **UNSUPPORTED** | `hasRequestIdleCallback: false` (absent in Servo `0.9.0`) |

## 2. JavaScript Runtime & Web Core

| API / Feature | Status | Actual Probe Output |
|---|---|---|
| ES Modules (`<script type="module">`) | **PASS** | `esm: 123` |
| Dynamic `import()` | **PASS** | `dynImport: "DYN_OK"` |
| Promise / Microtask vs Macrotask Order | **PASS** | `taskOrder: "micro,macro"` |
| `structuredClone` | **PASS** | `structuredClone: true` |
| `URL` / `URLSearchParams` | **PASS** | `urlParams: true` |
| `TextEncoder` / `TextDecoder` | **PASS** | `textEncoder: true` |
| `performance.now()` | **PASS** | `perfNow: true` |
| `AbortController` | **PASS** | `abort: "AbortError"` (in `network_loading.rs`) |
| `crypto.subtle` (Web Crypto SHA-256) | **MISSING / UNSUPPORTED** | `cryptoSha256: "MISSING"` on `http://127.0.0.1` |

## 3. Networking & Realtime

| API / Feature | Status | Actual Probe Output |
|---|---|---|
| `fetch()` Redirects (`301`/`307`), Chunked, Gzip, Range `206` | **PASS** | Verified in `tests/network_loading.rs` |
| `fetch()` Streaming (`response.body.getReader()`) | **PASS** | `"stream": "3:A:B:C"` |
| Server-Sent Events (`EventSource`) | **PASS** | `sse: "SSE_OK"` |
| WebSocket (RFC 6455 handshake + text echo) | **PASS** | `ws: "WS_ECHO"` |

## 4. Storage, Browser APIs & Private Isolation

| API / Feature | Status | Actual Probe Output |
|---|---|---|
| `localStorage` | **PASS** | `localStorage: true` |
| `sessionStorage` | **PASS** | `sessionStorage: true` |
| `IndexedDB` | **PASS** | Verified in Phase 13.4 `wpt_compat` (re-run in 13.5.9 CI) |
| Cache API (`caches`) | **MISSING / UNSUPPORTED** | `cacheApi: "MISSING"` (not exposed in this Servo `0.9.0` build) |
| `--private` Browsing Cookie & Storage Isolation | **PASS** | `{"hdr":"NONE","doc":"","ls":null}` |
| History API (`pushState` / `replaceState`) | **PASS** | `history: "/pushed->/replaced"` |
| `FileReader` + `Blob` | **PASS** | `fileReader: "FR_OK"` |

## 5. Security Headers

| API / Feature | Status | Actual Probe Output |
|---|---|---|
| CSP (`script-src 'none'`) | **PASS** | Inline script blocked (`true`) |
| CORS enforcement | **PASS** | Verified in `origin_isolation_sop.rs` |
| COOP / COEP / CORP / `Origin-Agent-Cluster` (`crossOriginIsolated`) | **UNSUPPORTED** | `{"coi":false,"sab":false}` |
| `SharedArrayBuffer` | **UNSUPPORTED** | `hasSharedArrayBuffer: false` |

## 6. CSS & Layout

| Feature | Status | Actual Probe Output |
|---|---|---|
| CSS Flexbox (`gap`, `flex: 1`) | **PASS** | `cssFlex: 104` (100px + 4px/half gap) |
| CSS Grid (`grid-template-columns: 1fr 1fr`, `gap`) | **PASS** | `cssGrid: 102` |
| `position: sticky` | **PASS** | `cssSticky: "sticky"` |
| CSS Transforms (`translateX(20px)`) | **PASS** | `cssTransform: "matrix(1, 0, 0, 1, 20, 0)"` |
| CSS `aspect-ratio: 2/1` | **PASS** | `cssAspectRatio: 50` (for `width: 100px`) |
| CSS `backdrop-filter: blur(4px)` | **PASS** | `cssBackdrop: "blur(4px)"` |
| CSS Animations (`@keyframes`) | **PASS** | `cssAnimation: "pulse"` |
| CSS Container Queries (`@container`) | **UNSUPPORTED / FAIL** | `CONTAINER_QUERY_MATCHED=false` (`rgb(255, 0, 0)` even on block `<div>` with `layout_css_container_queries_enabled = true`) |
| Media Codecs (`<video>`/`<audio>`/`MSE`/`EME`) | **UNSUPPORTED** | See [MEDIA-ARCHITECTURE-REPORT.md](MEDIA-ARCHITECTURE-REPORT.md) |
