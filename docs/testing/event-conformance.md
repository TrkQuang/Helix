# DOM Events Conformance Report (Phase 10)

- **Date:** `2026-12-24`
- **Upstream WPT Commit:** `d32bff2f9521a06f27e1b4b357b652933a99c503` (BSD-3-Clause, verbatim unmodified copies in [tests/fixtures/wpt-dom/](../../tests/fixtures/wpt-dom/SOURCE.md))
- **Harness:** `crates/helix-js-runtime/tests/wpt_dom_conformance.rs`

## Official WPT `dom/events/` Results

| Fixture File | Pass | Fail | Skip | File Error | Notes |
|---|---:|---:|---:|---:|---|
| `dom/events/Event-constructors.any.js` | 11 | 3 | 0 | false | Missing `assert_throws_exactly` in shim; 2 `null` vs `undefined` target defaults |
| `dom/events/EventTarget-addEventListener.any.js` | 1 | 0 | 0 | false | Passes cleanly |
| `dom/events/Event-defaultPrevented.html` | 0 | 8 | 0 | false | Legacy `document.createEvent` / `initEvent` APIs unimplemented |
| `dom/events/Event-propagation.html` | 0 | 0 | 0 | true | Harness/helper incompatibility on upstream file |
| `dom/events/Event-stopImmediatePropagation.html` | 0 | 0 | 0 | true | Harness/helper incompatibility on upstream file |
| **Subtotal (`dom/events/`)** | **12** | **11** | **0** | **2** | Honest unmodified run |

## Helix Verified Event Suites

- `crates/helix-dom/tests/events_conformance.rs` (6/6 passing):
  - Capture, target, and bubble phase ordering.
  - Registration order at target.
  - Non-bubbling events skip bubble phase.
  - `stopPropagation()` vs `stopImmediatePropagation()`.
  - `preventDefault()`, `passive`, `once` removal before invocation.
  - Dynamic add ignored, dynamic remove skipped, re-entrancy rejected.
  - Disconnected fragment dispatch stops at fragment root.
- `crates/helix-js-runtime/tests/dom_events_js.rs` (2/2 passing):
  - JS `Event`, `CustomEvent`, `UIEvent`, `MouseEvent`, `KeyboardEvent`, `InputEvent`.
  - `capture`, `once`, `passive`, `signal` (`AbortSignal`).
  - `max_event_listeners` and `max_event_dispatch_depth` enforcement.
- `crates/helix-runtime/tests/js_dom_events_integration.rs` (1/1 passing):
  - Native hit-tested pointer click → JS listener → real DOM mutation → `preventDefault()` blocking `<a href>` navigation.

## Known Gaps
- Legacy `document.createEvent()` / `event.initEvent()`.
- `Event.prototype.composedPath()` (awaits Shadow DOM).
- `event.timeStamp` monotonic high-res clock parity.
- `submit` / `change` form validation pipeline (awaits form control state machine).
