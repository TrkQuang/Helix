# Web API Conformance Tracking (Phase 10)

- **Last Updated**: `2026-12-24` (Milestone 0 baseline — updated with real test counts in Milestone 11/12)
- **Honest Status Rule**: Skipped, unsupported, and harness-limited tests are NEVER counted as Pass.

## Planned WPT Coverage (Milestone 11)
| Area | Upstream WPT Path | Target Subset | Status |
|---|---|---|---|
| DOM Nodes | `dom/nodes/` | node creation, tree mutation, `textContent`, `contains`, `cloneNode`, `normalize`, `classList`, `getElementById` | Pending Milestone 11 |
| DOM Events | `dom/events/` | `Event`, capture/target/bubble, `once`, `passive`, `stopPropagation`, `stopImmediatePropagation`, `preventDefault` | Pending Milestone 11 |
| HTML Timers | `html/webappapis/timers/` | `setTimeout`, `clearTimeout`, `setInterval`, `clearInterval`, `queueMicrotask` | Pending Milestone 11 |
| Fetch Headers | `fetch/api/headers/` | `Headers` CRUD, case-insensitivity, iteration | Pending Milestone 11 |

## Explicitly Deferred / Unsupported APIs
- Shadow DOM, Custom Elements, `Range`, `Selection`
- `requestAnimationFrame` (awaits dedicated vsync frame clock)
- Cookies / `document.cookie` / automatic credentialed Fetch
- `ReadableStream`, `FormData`, `Blob`, `WebSocket`, `EventSource`
- `localStorage`, `sessionStorage`, `IndexedDB`, Service Workers, WebRTC
- `<script type="module">` loader (still reports `UnsupportedFeature`, never run as classic)
- Multi-process renderer sandbox (Phase 11+)
