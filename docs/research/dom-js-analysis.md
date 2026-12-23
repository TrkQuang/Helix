# DOM–JavaScript Integration Analysis

- **Access Date**: `2026-12-24`
- **Primary Specifications**:
  - WHATWG DOM Living Standard — https://dom.spec.whatwg.org/
  - WHATWG HTML Living Standard (§4.12 Scripting, §8.1 Event Loop, §13.2 Parsing) — https://html.spec.whatwg.org/
- **Architectural References**:
  - Servo (`script` crate, DOM wrapper caching & generational GC tracing) — https://github.com/servo/servo
  - Ladybird (`LibWeb` DOM/IDL bindings & `WeakPtr` wrapper tables) — https://github.com/LadybirdBrowser/ladybird

## 1. Core Design Problem
Helix's DOM lives in Rust inside `helix_dom::Document` (`helix_core::Arena<Node>` with intrusive doubly-linked sibling pointers). JavaScript runs inside QuickJS-NG (`rquickjs 0.15`), which manages its own cycle-collecting garbage collector. Phase 10 must connect both worlds with:
1. **Single source of truth** (zero duplicate JS DOM tree).
2. **Stable wrapper identity** (`document.body === document.querySelector("body")`).
3. **Zero `unsafe` code** across all Helix crates (`#![forbid(unsafe_code)]`).
4. **Strict document lifetime isolation** (no stale handles or callbacks after navigation/disposal).

## 2. Wrapper Identity & GC Strategy
- **Rust side**: `ActiveDocumentData` and `DomHostState` share `Rc<RefCell<Document>>`. `HostObjectRegistry` interns `(HostObjectTag, target_id)` pairs into generational `HostHandle`s encoded as `u64` keys (`(slot << 32) | generation`). A side map `HashMap<u64, NodeId>` translates keys back to `helix_dom::NodeId` without exposing private `helix_core::Index` fields or raw pointers.
- **JS side**: Private bootstrap code (`web_bootstrap.js`) caches wrappers in a `Map<keyStr, WeakRef<wrapper>>` and registers them with `FinalizationRegistry` to notify Rust (`releaseHandle(keyStr)`) once GC reclaims an unreachable wrapper.
- **Disposal**: When `DocumentJsRuntime::dispose()` runs (on navigation, `stop()`, or tab close), `HostObjectRegistry::dispose_all()` increments arena generations and clears handles, so any retained JS wrapper immediately throws a clean `DOMException`/`Disposed` error on subsequent method/property access rather than touching freed memory or another document.

## 3. Event Dispatch & Re-Entrancy Avoidance
Calling Rust `dispatch_event` with a closure that re-enters `rquickjs::Context::with(...)` would double-borrow QuickJS context internals. Instead:
- `helix_events::EventTargetState` remains the sole listener storage (`Document::listeners` + `DomHostState::window_listeners`).
- Rust exposes step-based bridge functions (`eventPath`, `snapshotListeners`, `isListenerActive`, `removeOnceListener`, `enterDispatchDepth`/`leaveDispatchDepth`).
- Both JS-originated `dispatchEvent(ev)` and Rust-originated `dispatchNativeEvent(target, init)` execute listeners via the same JS dispatch loop inside the active `Ctx`, guaranteeing identical capture → target → bubble, `once`, `passive`, `stopPropagation`, `stopImmediatePropagation`, and `preventDefault` behavior with zero `RefCell` borrows held during callbacks.

## 4. Scope Classification

| Feature | Classification | Notes |
|---|---|---|
| `Node` / `Element` / `Document` / `Text` / `Comment` / `DocumentFragment` / `DocumentType` | Must implement | Backed directly by `helix_dom::Document` |
| `appendChild`, `insertBefore`, `removeChild`, `replaceChild`, `cloneNode`, `contains`, `normalize`, `append`, `prepend`, `remove`, `replaceWith` | Must implement | Enforces DOM §4.2.4 validity & `max_dom_mutation_depth` |
| Attributes, `classList` (`DOMTokenList`), `innerHTML` | Must implement | `innerHTML` uses `helix_dom::parse_html_fragment_standalone` |
| `getElementById`, `getElementsByTagName`, `getElementsByClassName`, `querySelector`, `querySelectorAll`, `matches`, `closest` | Must implement | Uses real `helix-css` + `helix-style` selector engine |
| `WeakRef` + `FinalizationRegistry` wrapper caching | Must implement | Preserves JS object identity & prevents unbounded cache growth |
| Shadow DOM / Custom Elements / `Range` / `Selection` | Deferred | Future phases |
| `document.write()` & parser-blocking scripts | Partial implementation | Implemented via `IncrementalHtmlParser<SharedDocSink>` with `max_document_write_depth` cap; synchronous `document.open()`/`close()` full replacement deferred |
