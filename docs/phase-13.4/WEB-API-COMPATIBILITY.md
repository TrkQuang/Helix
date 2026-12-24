# Phase 13.4 — Essential Web API Compatibility Report (Milestone 13.4.5)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Raw Evidence:** `docs/phase-13.4/data/wpt-results.txt` (**4/4 test groups PASS under `-M` AppContainer**)

---

## 1. Servo `0.9.0` Preferences Enabled in `crates/helix-servo-shell/src/engine.rs`

| Preference | Before | After | Reason / Verification |
|---|---:|---:|---|
| `dom_intersection_observer_enabled` | `false` | **`true`** | Real 1,180-line impl; unblocked `github.com` (`complete` in 6.7s); WPT PASS |
| `dom_adoptedstylesheet_enabled` | `false` | **`true`** | Verified `'adoptedStyleSheets' in document === true` |
| `dom_fontface_enabled` | `false` | **`true`** | Verified `typeof FontFace === 'function'` |
| `dom_visual_viewport_enabled` | `false` | **`true`** | Verified `window.visualViewport !== null` |
| `dom_indexeddb_enabled` | `false` | **`true`** | Verified full `open/createObjectStore/put/get` (`"ok:ok_val"`) inside zero-cap `AppContainer` (storage runs brokered in Browser process!) |
| `layout_css_aspect_ratio_enabled` | `false` | **`true`** | Modern responsive CSS layout |
| `layout_css_container_queries_enabled` | `false` | **`true`** | Modern CSS component styling |
| `layout_css_backdrop_filter_enabled` | `false` | **`true`** | Modern UI styling |
| `js_mem_gc_compacting_enabled` | `false` | `false` | Kept off per Servo upstream `#47577` |

---

## 2. Live Behavioral API Matrix (Under `-M` Windows `AppContainer`)

### DOM & Visibility
| API | Status | Live Evidence |
|---|---|---|
| `document.visibilityState` / `document.hidden` | **SUPPORTED** | `"visible"` / `false` |
| `Element.checkVisibility()` | **UNSUPPORTED** | `"undefined"` (absent from Servo `0.9.0` `Element.webidl`; no fake shim) |
| `getBoundingClientRect()` / `getClientRects()` | **SUPPORTED** | `rectW: 120`, `rectH: 60`, `clientRects: 1` |
| `ResizeObserver` | **SUPPORTED** | `roFired: true` (`contentRect.width === 120`) |
| `IntersectionObserver` | **SUPPORTED** | Full core contract PASS (see `INTERSECTION-OBSERVER-REPORT.md`) |

### JavaScript & Scheduling
| API | Status | Live Evidence |
|---|---|---|
| `Promise` + microtask checkpoint vs `setTimeout` | **SUPPORTED** | `order: "sync,micro,timer"` |
| `MutationObserver` | **SUPPORTED** | `moFired: true` |
| `requestAnimationFrame` | **SUPPORTED** | `rafFired: true` |
| `requestIdleCallback` / `IdleDeadline` | **UNSUPPORTED** | `"undefined"` (absent from Servo `0.9.0` `Window.webidl`; no fake shim) |
| Event capture / target / bubble | **SUPPORTED** | `evOrder: "cap,tgt,bub"` |
| `AbortController` / `AbortSignal` | **SUPPORTED** | `abortOk: true` |

### Browser APIs
| API | Status | Live Evidence |
|---|---|---|
| `fetch` / `Headers` / `Request` / `Response` | **SUPPORTED** | `fetchOk: true` (JSON GET + CORS) |
| `URL` / `URLSearchParams` | **SUPPORTED** | `urlOk: true` |
| `FormData` | **SUPPORTED** | `fdOk: true` |
| `Blob` / `File` | **SUPPORTED** | `blobOk: true`, `fileOk: true` |
| `TextEncoder` / `TextDecoder` | **SUPPORTED** | `textOk: true` |
| `MessageChannel` / `MessagePort` | **SUPPORTED** | `mcOk: true` |
| `BroadcastChannel` | **SUPPORTED** | `bcOk: true` |
| `WebSocket` | **PARTIALLY SUPPORTED** | `wsType: "function"` (constructor verified; live WS echo server not run in Phase 13.4) |
| `adoptedStyleSheets` / `FontFace` / `visualViewport` | **SUPPORTED** | `adoptedSS: true`, `fontFace: true`, `visualVp: true` |

### Security & Storage
| API | Status | Live Evidence |
|---|---|---|
| Same-Origin Policy (`iframe`, `parent`, `top`, `postMessage`) | **SUPPORTED** | `origin_isolation_sop.rs` **4/4 PASS** |
| CORS (simple + blocked + `OPTIONS` preflight) | **SUPPORTED** | `noCorsBlocked: true`, `allowCorsText: "OPEN"`, `preflightText: "PF_OK"` |
| `window.isSecureContext` | **SUPPORTED** | `true` on `http://127.0.0.1` |
| `document.cookie` | **SUPPORTED** | Cross-host isolated; RFC 6265 port-agnostic |
| `localStorage` / `sessionStorage` | **SUPPORTED** | `ls: "v"`, `ss: "w"`, cross-origin isolated |
| `IndexedDB` | **SUPPORTED** | `idbType: "object"`, `idbOpen: "ok:ok_val"`, `idbErr: null` under `AppContainer` |
| `Content-Security-Policy` | **SUPPORTED** | `script-src 'none'` blocked inline execution (`false`) |
| `Referrer-Policy` | **SUPPORTED** | `no-referrer` stripped `Referer` header |
| `Permissions` / `CookieStore` | **UNSUPPORTED** *(pref off)* | Kept off pending dedicated permission prompt UI |
