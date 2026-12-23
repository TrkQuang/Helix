# Helix DOM–JavaScript & Web APIs Architecture

- **Date**: `2026-12-24`
- **Status**: Phase 10 Design Specification (ADR-0033 – ADR-0036)

## 1. End-to-End Pipeline

```mermaid
flowchart TD
    JS["JavaScript (Author Scripts & Event Listeners)"] --> QJS["QuickJS-NG (crates/helix-js — isolated rquickjs 0.15)"]
    QJS --> BOOT["Private Web IDL Bootstrap (web_bootstrap.js — WeakRef + FinalizationRegistry)"]
    BOOT --> BRIDGE["Private Bridge Closures (zero __helix_* globals on window)"]
    BRIDGE --> REG["HostObjectRegistry (generational Arena u64 keys) & Web IDL Conversions"]
    REG --> DOM["helix-dom (Rc&lt;RefCell&lt;Document&gt;&gt;)"]
    REG --> EVT["helix-events (EventTargetState — Document &amp; Window)"]
    REG --> CSS["helix-css &amp; helix-style (selectors, inline style, lazy ComputedStyleMap)"]
    REG --> PARSE["helix-html IncrementalHtmlParser&lt;SharedDocSink&gt; (document.write)"]
    REG --> TIMER["TimerQueue &amp; MutationObserverRegistry &amp; PendingJsFetch"]
    TIMER --> RT["helix-runtime BrowserRuntime (Single Main Thread)"]
    NET["helix-network ResourceLoader (Worker Pool — GET/POST + CORS/SOP Gate)"] <--> RT
    WIN["helix-window winit Event Loop (ControlFlow::WaitUntil)"] <--> RT
    DOM --> INV["DomInvalidationFlags (style / layout / paint / title)"]
    INV --> RT
    RT --> PIPE["Style -> Layout -> Paint -> GPU / CPU Presentation"]
```

## 2. Strict Crate Dependency Direction (Zero Cycles)

```text
helix-core
  ^
  +-- helix-html
  +-- helix-events
  +-- helix-dom (uses helix-core, helix-html, helix-events)
  +-- helix-css
  +-- helix-style (uses helix-css, helix-dom)
  +-- helix-layout / helix-paint / helix-gpu
  +-- helix-network
  +-- helix-js (rquickjs isolated here; zero leaked types)
  +-- helix-js-bindings (helix-core, helix-js)
  +-- helix-js-runtime (helix-core, helix-dom, helix-events, helix-css, helix-style, helix-html, helix-js, helix-js-bindings, helix-network)
  +-- helix-runtime (orchestrates all above)
  +-- helix-window / helix-browser
```

## 3. Ownership & Lifetime Rules
1. **Drop order in `JsRealm::dispose()`**: `self.hooks.take()` (`Persistent<Object<'static>>`) **must** drop before `self.context.take()`, which **must** drop before `self.runtime.take()`.
2. **Borrow discipline**: Every host bridge callback acquires `Rc<RefCell<...>>`, completes its work, and releases the borrow before returning to QuickJS. No Rust borrow spans a JS callback invocation.
3. **Navigation isolation**: On `navigate()`, `stop()`, or tab close, `BrowserRuntime` cancels `CancellationToken`, signals `AtomicBool` interrupt, clears timers/observers/pending fetches, drops any paused `IncrementalHtmlParser`, invalidates all `HostObjectRegistry` handles, and destroys the QuickJS `Context`/`Runtime`.
4. **Thread boundary**: Network I/O runs exclusively on `helix-network` worker threads. JavaScript, DOM mutations, timers, microtasks, and `MutationObserver` callbacks run exclusively on the main runtime thread.
