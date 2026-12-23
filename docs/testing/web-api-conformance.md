# Web API Conformance Tracking (Phase 10)

- **Last Updated:** `2026-12-24` (Milestone 12 final verified results)
- **Upstream WPT Commit:** `d32bff2f9521a06f27e1b4b357b652933a99c503` (BSD-3-Clause, verbatim unmodified copies in [tests/fixtures/wpt-dom/](../../tests/fixtures/wpt-dom/SOURCE.md))
- **Honest Status Rule:** Failed, skipped, unsupported, and harness-limited tests are NEVER counted as `Pass`.

## Official WPT Subset Summary (14 Unmodified Files)

Command: `cargo test -p helix-js-runtime --test wpt_dom_conformance -- --nocapture`

| Area | Files | Pass | Fail | Skip | File Errors | Highlights / Notes |
|---|---:|---:|---:|---:|---:|---|
| `dom/nodes/` | 6 | 328 | 103 | 0 | 2 | `Element-classlist.html`: **270/14**; `Node-cloneNode.html`: **53/82** (typed HTML subclasses missing); `Node-appendChild.html`: **5/6** (legacy `HIERARCHY_REQUEST_ERR` alias) |
| `dom/events/` | 5 | 12 | 11 | 0 | 2 | `Event-constructors.any.js`: **11/3**; `EventTarget-addEventListener.any.js`: **1/0**; `Event-defaultPrevented.html` needs legacy `createEvent`/`initEvent` |
| `html/webappapis/timers/` | 1 | 0 | 0 | 0 | 0 | `cleartimeout-clearinterval.any.js` loads cleanly without error (uses upstream async worker test helpers) |
| `fetch/api/headers/` | 2 | 11 | 15 | 0 | 0 | `headers-basic.any.js`: **11/12** (`keys()` iterator + null/1 init validation); `headers-normalize.any.js`: **0/3** (HTTP whitespace normalization gap: `" space "` not trimmed) |
| **Total** | **14** | **351** | **129** | **0** | **4** | Zero panics; verbatim upstream fixtures |

## Detailed Per-Area Reports
- [docs/testing/dom-conformance.md](dom-conformance.md)
- [docs/testing/event-conformance.md](event-conformance.md)

## Explicitly Verified Helix Integration Suites
- **DOM & Wrapper Identity**: `dom_wrappers_identity` (2/2), `dom_manipulation_and_queries` (2/2)
- **Window / Location / Navigator**: `window_location_navigator` (1/1)
- **CSSOM & Invalidation**: `cssom_and_invalidation` (1/1) — `element.style`, `getComputedStyle`, `StyleAndPaint` vs `FullStyleAndLayout`
- **Timers & Event Loop**: `timers_and_event_loop` (2/2) — `setTimeout`, `clearTimeout`, `setInterval`, `clearInterval`, `queueMicrotask`, 4ms nesting clamp, `ControlFlow::WaitUntil`
- **MutationObserver**: `mutation_observer` (2/2) — option validation, filters, `*OldValue`, `takeRecords`, record cap, microtask delivery
- **Fetch / POST / CORS / Abort**: `fetch_post_and_cors` (1/1), `fetch_and_abort` (1/1)
- **Incremental HTML Parser & `document.write()`**: `incremental_parser` (2/2), `parser_script_reentrancy` (2/2)
- **Real Website Integration & Fuzzing**: `real_website_integration` (1/1), `phase10_fuzz_and_limits` (2/2)

## Known Spec Bugs Caught by WPT
1. `Headers` currently preserves leading/trailing HTTP whitespace (e.g. `" space "` instead of `"space"` in `headers-normalize.any.js`).
2. `Headers` constructor accepts `null` / numeric primitives instead of throwing `TypeError`, and lacks full `keys()`/`values()`/`entries()` iterators.
3. `DOMTokenList` (`classList`) lacks indexed getter (`classList[0]`) and setter assignment.
4. `Event` lacks legacy `document.createEvent()` / `initEvent()`.

## Explicitly Deferred / Unsupported APIs
- Shadow DOM, Custom Elements, `Range`, `Selection`
- `requestAnimationFrame` (awaits dedicated vsync frame clock)
- Cookies / `document.cookie` / automatic credentialed Fetch
- `ReadableStream`, `FormData`, `Blob`, `WebSocket`, `EventSource`
- `localStorage`, `sessionStorage`, `IndexedDB`, Service Workers, WebRTC
- `<script type="module">` loader (still reports `UnsupportedFeature`, never run as classic)
- Multi-process renderer sandbox (Phase 11+)
