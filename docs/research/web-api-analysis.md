# Web APIs Analysis (Phase 10)

- **Access Date**: `2026-12-24`
- **Primary Specifications**:
  - CSSOM — https://drafts.csswg.org/cssom/
  - CSSOM View — https://drafts.csswg.org/cssom-view/
  - WHATWG HTML Timers (§8.6) & Event Loop (§8.1) — https://html.spec.whatwg.org/
  - WHATWG DOM MutationObserver (§4.3) — https://dom.spec.whatwg.org/
  - WHATWG Fetch Standard — https://fetch.spec.whatwg.org/
  - WHATWG URL Standard — https://url.spec.whatwg.org/

## 1. Subsystem Evaluation & Scope

| Web API Area | Classification | Architecture & Limitations |
|---|---|---|
| `Window` / `self` / `globalThis` / `document` / `console` | Must implement | `window === self === globalThis`, `Window.prototype` inherits `EventTarget.prototype`, `innerWidth`/`innerHeight`/`devicePixelRatio` synced from `BrowserViewport` |
| `Location` (`href`, parts, `assign`, `replace`, `reload`) | Must implement | Backed by `HelixUrl`; navigation methods enqueue `PendingNavigationCommand` executed strictly via `BrowserRuntime::navigate`/`reload` (`SchemePolicy` enforced) |
| `Navigator` | Partial implementation | Honest read-only subset (`userAgent`, `appName`, `platform`, `language`, `languages`, `onLine`, `cookieEnabled: false`). No fake capabilities |
| `element.style` (`CSSStyleDeclaration`) | Must implement | Uses `helix_css::parse_declaration_list` (no second CSS parser), JS `Proxy` for camelCase ↔ kebab-case, paint-only vs layout invalidation classification |
| `getComputedStyle(el)` | Partial implementation | Lazily computes `ComputedStyleMap` via `helix_style::StyleResolver` using cached parsed author `Stylesheet`s; unsupported properties honestly return `""` |
| `setTimeout` / `clearTimeout` / `setInterval` / `clearInterval` / `queueMicrotask` | Must implement | Single `winit` event loop (`ControlFlow::WaitUntil(deadline)`), HTML §8.6 4ms clamp for nesting > 5, zero per-timer threads, cancelled on navigation |
| `requestAnimationFrame` | Deferred | Awaits dedicated vsync frame-scheduling contract |
| `MutationObserver` | Must implement | `childList`, `attributes`, `characterData`, `subtree`, `attributeFilter`, `attributeOldValue`, `characterDataOldValue`, `takeRecords`, `disconnect`; strictly delivered at microtask checkpoints, bounded by `max_mutation_records` |
| `fetch`, `Request`, `Response`, `Headers`, `AbortController`, `AbortSignal` | Partial implementation | `GET` and `POST`, async on `helix-network` worker pool, `text()`/`json()`/`arrayBuffer()`, real `CancellationSource` abort, forbidden header checks, Same-Origin allowed, Cross-Origin requires explicit `Access-Control-Allow-Origin` (`*` or serialized origin), `file://` blocked from `http(s)`/`about:blank`, **no automatic cookies** |
| Streaming `ReadableStream`, `FormData`, `Blob`, `WebSocket`, `EventSource` | Deferred | Outside Phase 10 |
| `localStorage` / `sessionStorage` / `IndexedDB` / Service Workers / WebRTC | Unsupported | Future phases |

## 2. Security Posture for Fetch
Without a full cookie store or multi-process renderer sandbox (Phase 11+), Phase 10 enforces a fail-closed subset:
- Forbidden schemes (`javascript:`, `data:`, `file:` from remote/opaque origins) are blocked before spawning network work.
- Forbidden request headers (`host`, `cookie`, `origin`, `referer`, `content-length`, `proxy-*`, `sec-*`) are rejected.
- Cross-origin responses lacking a matching `Access-Control-Allow-Origin` header are rejected before resolving the JS `Promise`.
- `max_fetch_requests` (`128`/document), `max_request_body_bytes` (`4 MiB`), `max_response_bytes`, and per-request timeouts bound resource usage.
