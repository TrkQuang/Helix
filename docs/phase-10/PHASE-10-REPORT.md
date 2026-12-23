# Helix Engine — Phase 10 Final Engineering Report
## DOM–JavaScript Integration & Web APIs

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-10-dom-webapis` (branched from `main` at `fe14cb8`)
- **Push/Merge Status:** **Local only** (not pushed or merged to GitHub)
- **Safety Invariant:** `#![forbid(unsafe_code)]` across all 16 workspace crates; zero regex; zero embedded Chromium/Blink/WebKit/Gecko/Servo; zero `rquickjs` types leaked outside `crates/helix-js`.

---

## 1. Executive Summary

Phase 10 transformed Helix Engine from an isolated ECMAScript VM (Phase 9) into an interactive browser runtime where real JavaScript interacts directly with `helix-dom`, `helix-events`, `helix-css`/`helix-style`, `helix-layout`, `helix-paint`, `helix-network`, and `helix-runtime`:

- **Single Source of Truth:** Live `Rc<RefCell<helix_dom::Document>>` shared between DOM bindings and rendering (`helix-runtime`), zero shadow JS DOM copy, zero leaked `__helix_*` globals.
- **Stable Identity & GC Safety:** `WeakRef` + `FinalizationRegistry` wrapper cache backed by generational `HostObjectRegistry` (`document.body === document.querySelector("body")`), enforcing `max_host_handles` and instant invalidation on `dispose()`.
- **Full Event Loop Integration:** `setTimeout`, `setInterval`, `queueMicrotask`, `Promise` microtasks, and `MutationObserver` delivery run strictly on the main thread via `winit` `ControlFlow::WaitUntil` (zero per-timer OS threads, zero JS on worker threads).
- **Parser Re-entrancy:** `IncrementalHtmlParser` pauses at closing `</script>` tags for inline and external parser-blocking scripts, supports exact insertion-point `document.write()` / `writeln()` with `max_document_write_depth = 16`, and cancels cleanly on navigation replacement.

---

## 2. Commit History (`feature/phase-10-dom-webapis`)

| Milestone | Commit | Summary |
|---|---|---|
| **M0** | `f47eccf` | Phase 10 audit, DOM/Web IDL/Web API analysis, architecture, `ADR-0033`–`ADR-0036` |
| **M1** | `7fbc1db` | `helix-js` private bootstrap hooks, `ArrayBuffer`, `JsRuntimeLimits` Phase 10 fields; `helix-js-bindings` Web IDL foundation |
| **M2** | `df2df16` | Shared DOM host, Web IDL `Node` prototypes, `WeakRef` + `FinalizationRegistry` wrapper identity, hard-OOM `null` fix |
| **M3** | `9fd2d58` | DOM manipulation, attributes, `DOMTokenList` (`classList`), `innerHTML` fragment parser, CSS selector queries (`querySelector`/`All`, `matches`, `closest`) |
| **M4** | `a2e3ae5` | `helix-events` bridge, `Event`/`CustomEvent`/`UIEvent`/`MouseEvent`/`KeyboardEvent`/`InputEvent`, native hit-tested input → JS → `preventDefault()` |
| **M5** | `72bad11` | `Window` (`window === self === globalThis`), `Location` (wired to validated `NavigationController`), honest `Navigator` subset |
| **M6** | `dc1ad3c` | CSSOM (`element.style` Proxy via `helix-css`, lazy `getComputedStyle` via `helix-style`), `StyleAndPaint` vs `FullStyleAndLayout` invalidation, `BoxTree::refresh_styles` |
| **M7** | `5bae384` | `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval`, `queueMicrotask`, 4ms nesting clamp, `ControlFlow::WaitUntil` |
| **M8** | `03f3c3c` | `MutationObserver` (`childList`, `attributes`, `characterData`, `subtree`, `attributeFilter`, `*OldValue`), microtask delivery, bounded record queue |
| **M9** | `459f567` | Fetch subset (`GET`/`POST`), `Headers`/`Request`/`Response`, `AbortController`/`AbortSignal`, forbidden headers, CRLF check, CORS/SOP gate |
| **M10** | `109ce23` | `IncrementalHtmlParser` (`Cow<'a, str>`, `swap_sink`, cursor splice), parser-blocking inline/external `<script>`, `document.write()`/`writeln()` |
| **M11** | `890ad9c` | Interactive showcase + PNG, 14 unmodified official WPT fixtures (`wpt_dom_conformance`), fuzzing, real-website test, 17 release benchmarks, 24/24 `self-check` |
| **M12** | *(this commit)* | Conformance/benchmark/memory/final reports & top-level doc updates |

---

## 3. Architecture & Boundary Discipline

```text
JavaScript (QuickJS-NG inside helix-js)
   ↓  (private bootstrap bridge, zero leaked globals)
Web IDL Bindings (helix-js-bindings + helix-js-runtime/web_bootstrap.js)
   ↓  (generational HostObjectRegistry + WeakRef cache)
DomHostState (Rc<RefCell<Document>>, EventTargetState, TimerQueue,
              MutationObserverRegistry, FetchRegistry, AuthorStylesheets)
   ↓  (dirty flags: style / layout / paint / title / stylesheets)
BrowserRuntime (helix-runtime) → Style / Layout / Paint / GPU / winit WaitUntil
```

- Zero `rquickjs` imports or types outside `crates/helix-js`.
- `TreeSink` trait in `helix-html` preserved with zero breaking changes via `IncrementalHtmlParser::swap_sink` / `TreeBuilder::swap_sink`.
- All `document.write()` chunks emitted in a single script are concatenated (`writes.concat()`) before splicing at `tokenizer.pos` to preserve exact WHATWG §13.2.2 stream ordering.

---

## 4. API Coverage Matrix

| Category | Implemented | Partial / Subset | Deferred / Unsupported |
|---|---|---|---|
| **Web IDL** | Conversions, `DOMException`, prototype inheritance, optional/nullable args | Manual bridge (no IDL compiler) | Full Web IDL codegen, indexed/named exotic proxies |
| **DOM Core** | `Node`, `Element`, `Document`, `Text`, `Comment`, `DocumentFragment`, `DocumentType`, manipulation, `cloneNode`, `contains`, `normalize`, `attributes`, `classList`, `innerHTML`, `querySelector`/`All`, `matches`, `closest`, `getElementById`/`TagName`/`ClassName` | `HTMLElement` generic class | Typed HTML subclasses (`HTMLAnchorElement`, etc.), Shadow DOM, Custom Elements, `Range`, `Selection` |
| **Events** | `Event`, `CustomEvent`, `UIEvent`, `MouseEvent`, `KeyboardEvent`, `InputEvent`, `EventTarget`, capture/target/bubble, `once`, `passive`, `signal`, `stopPropagation`, `stopImmediatePropagation`, `preventDefault`, native pointer/key/focus/load dispatch | Basic `input`/`submit` hooks | Legacy `createEvent`/`initEvent`, `composedPath` |
| **Window/Nav** | `window === self === globalThis`, `document`, `location` (`assign`/`replace`/`reload` via `NavigationController`), `navigator` (honest subset, `cookieEnabled: false`), `console` | Viewport metrics synced | `history.pushState`, `postMessage`, `localStorage`/`sessionStorage` |
| **CSSOM** | `element.style` (`setProperty`/`getPropertyValue`/`removeProperty`/`cssText` + camelCase Proxy), `getComputedStyle` (returns `""` for unsupported props), `StyleAndPaint` vs `FullStyleAndLayout` | Registry subset (41 longhands) | `document.styleSheets` live mutation API, CSS animations/transitions |
| **Timers/Async** | `setTimeout`, `clearTimeout`, `setInterval`, `clearInterval`, `queueMicrotask`, `Promise`, 4ms clamp for nesting > 5, `ControlFlow::WaitUntil` | — | `requestAnimationFrame` (awaits dedicated vsync frame clock) |
| **Observers** | `MutationObserver` (`observe`, `disconnect`, `takeRecords`, `childList`, `attributes`, `characterData`, `subtree`, `attributeFilter`, `*OldValue`), microtask delivery | — | `ResizeObserver`, `IntersectionObserver` |
| **Fetch/Net** | `fetch()` (`GET`/`POST`), `Headers`, `Request`, `Response`, `AbortController`, `AbortSignal`, forbidden request headers, CRLF rejection, CORS `Access-Control-Allow-Origin` check, `file://` block | HTTP/1.1 + `rustls` TLS | HTTP/2/3, cookies, `ReadableStream`, `FormData`, `Blob`, `WebSocket`, `EventSource`, preflight `OPTIONS` |
| **HTML Parser** | `IncrementalHtmlParser`, parser-blocking inline & external `<script>`, `document.write()`/`writeln()`, `defer`/`async` scheduling | `<script type="module">` boundary reports `UnsupportedFeature` | ES Module loader, full `document.open`/`close` stream semantics |

---

## 5. Verification Results (Fresh Evidence)

### Quality Gates
- `cargo fmt --all -- --check` — verified exit `0`
- `cargo clippy --workspace --all-targets -- -D warnings` — **0 warnings across all 16 crates**
- `cargo test --workspace` — **303 passed; 0 failed; 0 ignored** (all 16 crates + doc-tests)
- `cargo run -p helix-browser -- self-check` — **24/24 PASS**

### Official WPT Subset (`tests/fixtures/wpt-dom/`, commit `d32bff2f9521a06f27e1b4b357b652933a99c503`)
- Command: `cargo test -p helix-js-runtime --test wpt_dom_conformance -- --nocapture`
- **Total: 351 pass / 129 fail / 0 skip / 4 file_errors** (verbatim unmodified upstream fixtures; zero panics)
- See [docs/testing/web-api-conformance.md](../testing/web-api-conformance.md), [dom-conformance.md](../testing/dom-conformance.md), and [event-conformance.md](../testing/event-conformance.md).

### Interactive Showcase Visual Verification
- Generated by `cargo run -p helix-browser --example phase10_showcase` serving [examples/phase10_showcase/](../../examples/phase10_showcase/index.html) over localhost HTTP.
- Output PNG: [docs/phase-10/helix_phase10_showcase.png](helix_phase10_showcase.png) (`960×720`, `51,425 bytes`, `386` display items).
- Runtime state asserted:
  `{"counter":"2","badge":"Mutations: 15","computed":"bg: rgb(29, 78, 86)","cards":3,"get":"GET: Helix (Phase 10)","post":"POST echo: helix-js","abort":"ABORT: AbortError","order":"ORDER: promise > microtask > timeout"}`
- Visual inspection notes (`read_file`):
  - Helix browser chrome, terracotta `H` brand mark, `Mutations: 15` badge, 2×2 panel grid, Counter (`2`, `-1`/`+1`/`Reset`), dark teal CSSOM swatch (`rgb(29, 78, 86)`), and Async/Fetch/Abort panel (`GET`, `POST`, `ABORT`, `ORDER`) all render crisply and legibly.
  - **Honest layout observation:** inside Panel 3 (`display: flex; flex-direction: column`), `.card-item` stretches vertically taller than its natural content height, pushing `Node #2` partially past the bottom edge of the `720px` viewport. Recorded as a known `helix-layout` flex-column height-distribution edge case for future fixing.

### Benchmarks & Memory (`--release`)
- `wrapper_identity_cache_hit`: **1.46 µs/op** vs `wrapper_creation`: **5.14 µs/op** (3.5× faster)
- `setAttribute`: **1.39 µs/op** | `setTimeout` schedule: **1.61 µs/op** (100 fired in **0.144 ms**)
- `querySelector`: **6.01 µs/op** | `element.style.setProperty`: **5.99 µs/op** | `getComputedStyle` cached: **7.50 µs/op**
- `MutationObserver` delivery: **6.26 µs/op** | `fetch` `Headers`/`Request` init: **6.15 µs/op**
- `document_create_dispose`: **3.22 ms/op**
- QuickJS-NG `memory_used_size`: **283,901 B (~277.2 KiB)** idle → **292,453 B (~285.6 KiB)** post-bench (`malloc_size`: **341,517 B**)
- `size_of::<DomHostState>()` = **976 B** | `size_of::<DocumentJsRuntime>()` = **584 B**
- Full tables: [javascript-dom-benchmarks.md](../performance/javascript-dom-benchmarks.md) & [javascript-dom-memory-report.md](../performance/javascript-dom-memory-report.md).

---

## 6. Security & Resource Limits

All limits remain enforced and tested in `phase10_fuzz_and_limits.rs`, `fetch_post_and_cors.rs`, and `parser_script_reentrancy.rs`:
- `max_host_handles`, `max_event_listeners`, `max_event_dispatch_depth`
- `max_pending_timers`, `max_mutation_records`, `max_document_write_depth` (`16`)
- `max_request_body_bytes` (`4 MiB`), `max_fetch_requests_per_document` (`128`)
- Forbidden Fetch headers (`Cookie`, `Host`, `Sec-*`, etc.) & CRLF injection rejected
- Same-origin vs CORS `Access-Control-Allow-Origin` enforced; `file://` fetches from remote origins blocked
- Hard QuickJS heap cap, call-stack cap, and preemptive timeout/cancel interrupts preserved from Phase 9

---

## 7. Known Limitations & Bugs Discovered

1. `Headers` preserves leading/trailing HTTP whitespace instead of trimming (`headers-normalize.any.js`: 0/3), and lacks strict init-type rejection (`null`/`1`) and `keys()`/`values()`/`entries()` iterators.
2. `DOMTokenList` (`classList`) lacks indexed getter (`classList[0]`) and setter assignment.
3. Typed HTML element subclasses (`HTMLAnchorElement`, `HTMLInputElement`, etc.) and legacy `document.createEvent`/`initEvent` are not yet implemented.
4. `helix-layout` flex-column item vertical stretching edge case observed visually in Panel 3 of `helix_phase10_showcase.png`.
5. `web_bootstrap.js` is evaluated from source on every new realm (`3.22 ms/op`); QuickJS bytecode precompilation is not yet implemented.
6. Single-process runtime (no renderer sandbox IPC isolation yet).

---

## 8. Recommended Next Steps (Phase 11)

1. Fix `Headers` HTTP whitespace normalization, validation, and iterators + `DOMTokenList` indexed access.
2. Fix `helix-layout` flex-column `align-self`/`flex-shrink` height calculation seen in Panel 3 of the showcase.
3. Implement ES Modules (`<script type="module">`) graph loader & CORS preflight (`OPTIONS`).
4. Add HTTP/2/3 & persistent storage (`helix-storage`: cookies, `localStorage`, HTTP cache) + security/sandbox multi-process architecture (`helix-security` + IPC).
5. Precompile `web_bootstrap.js` to QuickJS bytecode to reduce realm creation latency from `3.22 ms` to sub-millisecond.
