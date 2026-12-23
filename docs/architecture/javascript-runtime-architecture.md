# JavaScript Runtime Architecture (Phase 9)

## 1. Crate Dependency Graph

```text
helix-core
    ▲
    ├── helix-js                 (Engine abstraction; ONLY crate depending on rquickjs)
    │       ▲
    ├── helix-js-bindings        (Rust <-> JS values, Arena HostObjectRegistry, cycle-safe console)
    │       ▲
    └── helix-js-runtime         (DocumentJsRuntime, <script> discovery/mode, MicrotaskScheduler)
            ▲
helix-runtime                    (Owns 1 DocumentJsRuntime per DocumentSession; main UI thread ONLY)
    ▲
helix-window / helix-browser     (Event loop ControlFlow::Wait, --js-debug, eval-js CLI)
```

Strict isolation guarantees:
- **Zero** `rquickjs` types appear in any public signature of `helix-js`, `helix-js-bindings`, `helix-js-runtime`, or `helix-runtime`.
- **Zero** JavaScript ever executes on `helix-network` worker threads (workers only fetch bytes and push `FetchEvent` over channel).
- **Zero** `unsafe` code in any Helix crate (`#![forbid(unsafe_code)]`).

## 2. Boundary Between ECMAScript VM and Browser Host Environment

| Layer | Responsibility | Phase 9 Scope |
|---|---|---|
| **ECMAScript VM** (`helix-js`) | Parsing, compiling, executing ECMAScript, GC, Promise job queue, hard heap/stack limits, preemptive interrupt | Full QuickJS-NG core (`Object`, `Array`, `String`, `Number`, `Math`, `Date`, `RegExp`, `JSON`, `Promise`, `Map`, `Set`, `WeakMap`, `WeakSet`, `Symbol`, `BigInt`, `Error`, `TypedArray`, `ArrayBuffer`) |
| **Bindings** (`helix-js-bindings`) | Value conversion, generational `HostHandle`s (`helix_core::Arena`), `HostFunctionRegistry`, `HostEnvironmentInstaller` trait, cycle-safe `console` | `console.{log,info,warn,error,debug}`, `globalThis.__helix_version__`, extension trait for Phase 10 DOM/Web APIs |
| **Browser JS Runtime** (`helix-js-runtime`) | Per-document `DocumentJsRuntime`, `<script>` discovery & classification, `MicrotaskScheduler`, categorized `JsDiagnostic`s, clean `dispose()` | Inline & external classic scripts, `defer` ordering, `async` scheduling, `type="module"` boundary (reported honestly, NOT run as classic) |
| **DOM & Web APIs** (Phase 10+) | `window`, `document`, `Element`, `EventTarget`, `fetch`, timers | **Not implemented in Phase 9** — clean extension point via `HostEnvironmentInstaller` |

## 3. Document Lifecycle & Stale Navigation Immunity

1. Each `DocumentSession` gets a **brand-new** `DocumentJsRuntime` bound to `(nav_id, document_id, origin, cancel_token)`.
2. When navigating away, closing a tab, or calling `stop()`:
   - The old session's `CancellationToken` flips immediately (also tripping the VM's `Arc<AtomicBool>` interrupt flag).
   - Pending external script responses with old `nav_id` are dropped as stale.
   - The old `DocumentJsRuntime::dispose()` clears host handles (invalidating all generational handles), drains/clears pending jobs, marks `JsRealm` disposed, and drops the QuickJS `Context` and `Runtime`.
3. Every `eval_script` / `drain_microtasks` runs on the main UI thread inside `BrowserRuntime`, followed by a bounded `perform_microtask_checkpoint()`.

## 4. Parser & Script Execution Honesty Note

In Phase 9, `helix-html` does **not** yet support re-entrant parser suspension for `document.write()`. Therefore:
- Classic inline and external scripts execute in document order immediately after HTML parse completes (classic before `defer`, `async` as arrived), with microtask checkpoints between each script.
- `document.write()` is not implemented (Phase 10 DOM integration).
- `<script type="module">` is recognized by `discover_scripts` and reported as `JsDiagnosticKind::UnsupportedFeature` rather than mistakenly executed as a classic script.
