# Helix Engine Architecture

## 1. Design Goals

- **Independence**: Custom implementations of core browser subsystems (HTML, DOM, CSS, Style, Layout, Paint, JS VM).
- **Memory Safety**: `#![forbid(unsafe_code)]` across workspace crates by default; any future `unsafe` requires an ADR, proof, and isolated encapsulation.
- **Modularity**: Strict acyclic crate layering with explicit interfaces.
- **Predictable Performance**: Cache-friendly arenas, string interning, zero-copy slicing where practical, and bounded resource usage.
- **Security by Construction**: Explicit origin representation, resource limits, and a target multi-process sandboxed architecture.

## 2. End-to-End Rendering Pipeline

```mermaid
flowchart LR
    Net["helix-network / helix-fetch<br/>(HTTP, TLS, Fetch)"] --> Html["helix-html<br/>(Tokenizer + Tree Builder)"]
    Html --> Dom["helix-dom<br/>(Generational Arena Tree)"]
    Css["helix-css<br/>(Tokenizer + Parser)"] --> Style["helix-style<br/>(Cascade + Computed Styles)"]
    Dom --> Style
    Style --> Layout["helix-layout<br/>(Block, Inline, Flex, Grid)"]
    Layout --> Paint["helix-paint<br/>(Display List + Software Raster)"]
    Paint --> Gpu["helix-gpu<br/>(wgpu Compositor)"]
    Dom <--> Js["helix-js<br/>(Bytecode VM + GC + Event Loop)"]
    Dom <--> Events["helix-events<br/>(Dispatch + Hit Testing)"]
    Sec["helix-security<br/>(Origin, CORS, CSP, Sandbox)"] -.-> Net
    Sec -.-> Js
    Sec -.-> Dom
```

*Note: Active crates as of Phase 10 are `helix-core`, `helix-html`, `helix-events`, `helix-dom`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-gpu`, `helix-network`, `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-runtime`, `helix-window`, and `helix-browser` (16 crates, all `#![forbid(unsafe_code)]`). Phase 10 extended these crates with Web IDL bindings, live DOM/Events/CSSOM/Timers/`MutationObserver`/Fetch bindings, `WeakRef` wrapper identity, `IncrementalHtmlParser` (`document.write()`), and `ControlFlow::WaitUntil` scheduling. See ADR-0009, ADR-0010, ADR-0013–0015, ADR-0016–0019, ADR-0020–0023, ADR-0024–0028, ADR-0029–0032, and ADR-0033–0036.*

## 3. Target Crate Dependency DAG

All crate dependencies flow strictly downward toward `helix-core`. Cyclic dependencies are prohibited.

| Layer | Crate | Status | Responsibility | Direct Internal Deps |
|-------|-------|--------|----------------|----------------------|
| **L0** | `helix-core` | **Phase 1 (Active)** | Generational arena, interner/atoms, geometry, color, diagnostics, limits, origin, error types | *(none — pure `std`)* |
| **L1** | `helix-security` | Planned (Phase 11) | Same-origin enforcement, CORS, CSP, sandbox policy | `helix-core` |
| **L1** | `helix-events` | **Phase 3 (Active)** | Event, EventTargetState, capture/target/bubble dispatch | *(none — pure `std`)* |
| **L1** | `helix-css` | **Phase 4 (Active)** | CSS Syntax Level 3 tokenizer, parser, Selectors 4 AST, Color 4, Property Registry | `helix-core` |
| **L1** | `helix-storage` | Planned (Phase 10+) | Cookies, localStorage, HTTP cache persistence | `helix-core` |
| **L2** | `helix-html` | **Phase 2 (Active)** | WHATWG §13.2 tokenizer, entities, `TreeSink`, tree builder, §13.4 fragments | `helix-core` |
| **L2** | `helix-network` | **Phase 8 (Active)** | URL handling (`url`), `FileAccessPolicy`/`SchemePolicy`, MIME, pure-`std` HTTP/1.1 + `rustls`/`ring`/`webpki-roots` TLS 1.2/1.3, bounded `ResourceLoader` | `helix-core` |
| **L3** | `helix-dom` | **Phase 3 (Active)** | Intrusive arena DOM, `<template>`, mutations, traversal, `TreeSink`, Events | `helix-core`, `helix-events`, `helix-html` |
| **L3** | `helix-fetch` | Planned (Phase 10+) | Full WHATWG Fetch lifecycle, CORS checks, HTTP caching | `helix-core`, `helix-network`, `helix-security`, `helix-storage` |
| **L4** | `helix-style` | **Phase 4 (Active)** | Selector matching, Bloom filter, Cascade 5, Custom Properties 1, computed styles | `helix-core`, `helix-dom`, `helix-css`, `helix-html` |
| **L4** | `helix-layout` | **Phase 5 (Active)** | `BoxTree`, `FragmentTree`, box model, BFC, IFC, text metrics abstraction, Flexbox Level 1, positioning, overflow, intrinsic sizing, incremental layout | `helix-core`, `helix-dom`, `helix-css`, `helix-html`, `helix-style` |
| **L4** | `helix-js` | **Phase 9 (Active)** | Engine-agnostic ECMAScript VM wrapper isolating `rquickjs 0.15` (QuickJS-NG), hard heap/stack caps, preemptive interrupt, Promise job drain | *(none internal)* |
| **L4** | `helix-js-bindings` | **Phase 9 (Active)** | Rust ↔ JS value conversion, generational `Arena` host handles, `HostEnvironmentInstaller` hook, cycle-safe `console` | `helix-core`, `helix-js` |
| **L5** | `helix-js-runtime` | **Phase 9 (Active)** | Per-document `DocumentJsRuntime`, HTML `<script>` discovery/classification, `MicrotaskScheduler`, categorized diagnostics | `helix-core`, `helix-dom`, `helix-html`, `helix-js`, `helix-js-bindings`, `helix-network` |
| **L5** | `helix-paint` | **Phase 6 (Active)** | Backend-agnostic `DisplayList`, CSS 2.2 Appendix E stacking contexts, scroll offsets, clipping/transforms, mitered borders/`border-radius`, CPU `SoftwareRasterizer`, `parley 0.14`/`swash 0.2` text shaping, `png 0.18` codec | `helix-core`, `helix-css`, `helix-style`, `helix-layout` |
| **L6** | `helix-gpu` | **Phase 7–8 (Active)** | `wgpu 31` hardware-accelerated rendering backend, adapter discovery/recovery, resource pools/budget, 4 WGSL pipelines, scissor-first clipping, `R8Unorm` glyph atlas, readback, `SurfaceManager` & direct swapchain presentation, CPU fallback engine | `helix-core`, `helix-css`, `helix-paint` |
| **L6** | `helix-runtime` | **Phase 8 (Active)** | Headless-testable document lifecycle, `SessionHistory`, `<link rel="stylesheet">` discovery, DPI `BrowserViewport`, paint-order hit testing, zero-relayout scrolling, `FrameScheduler`, isolated Browser Chrome UI | `helix-core`, `helix-html`, `helix-events`, `helix-dom`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-network` |
| **L7** | `helix-window` | **Phase 8 (Active)** | `winit 0.30` event loop (`ControlFlow::Wait`), `wgpu` swapchain & `softbuffer 0.4` CPU fallback presenter, key/wheel/pointer mapping | `helix-core`, `helix-gpu`, `helix-network`, `helix-paint`, `helix-runtime` |
| **L8** | `helix-browser` | **Phase 1–8 (Active)** | Executable CLI (`open`, `navigate`, `self-check`, `parse-*`, `inspect-*`, `compute-style`, `layout`, `render --backend cpu\|gpu\|auto`, `gpu-info`) | `helix-core`, `helix-html`, `helix-events`, `helix-dom`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-gpu`, `helix-network`, `helix-runtime`, `helix-window` |

## 4. Core Architectural Invariants

1. **Generational Arena Ownership (`helix-core::arena`)**: DOM, style, and layout trees store nodes in contiguous `Arena<T>` buffers addressed by `Index { slot: u32, generation: u32 }`. This eliminates `Rc<RefCell<Node>>` heap scatter, prevents reference cycles, and neutralizes ABA stale-index bugs. Slots whose generation reaches `u32::MAX` are permanently retired.
2. **String Interning (`helix-core::intern`)**: Tag names, attribute names, CSS property names, and selectors use compact `Atom(u32)` handles backed by `Rc<str>` storage so each unique string's bytes live once in memory. `intern_ascii_lowercase` enforces WHATWG ASCII-only case folding without allocating when already lowercase.
3. **Bounded Diagnostics (`helix-core::diagnostics`)**: Parsers never panic or unboundedly allocate error logs on malformed input. `DiagnosticSink` caps retained entries and tracks dropped count accurately.
4. **Defensive Resource Limits (`helix-core::limits`)**: `ResourceLimits` enforces explicit ceilings for DOM depth, node count, stylesheet byte size, diagnostic count, and layout passes.
5. **Security Origin Primitive (`helix-core::origin`)**: Origins are first-class types from Phase 1—either a normalized `(scheme, host, port)` tuple or a unique monotonically numbered `Opaque(u64)` nonce (serializing as `"null"`).
6. **Display-List Separation**: Layout produces immutable box/fragment geometry; Paint emits a backend-agnostic display list; Software rasterization (Phase 6) and GPU compositing (Phase 7) consume the same display list format.
7. **Zero `unsafe` Default**: Workspace lint `unsafe_code = "forbid"` applies to every crate unless explicitly overridden with an ADR.

## 5. Target Concurrency & Multi-Process Model

Drawing from architectural studies of Servo, Ladybird, and Chromium (without embedding any of them), Helix's Phase 11 target process layout is:

```mermaid
flowchart TB
    Hub["Browser / Hub Process<br/>(Privileged: UI, Tab Lifecycle, Process Broker, Storage)"]
    Net["Network Process<br/>(HTTP/TLS/DNS/Cache, per-session isolation)"]
    RenderA["WebContent Process A<br/>(Sandboxed: Site A — HTML/DOM/CSS/Layout/JS)"]
    RenderB["WebContent Process B<br/>(Sandboxed: Site B / OOPIF — HTML/DOM/CSS/Layout/JS)"]
    Img["ImageDecoder Utility<br/>(Sandboxed: Untrusted Image Decoding)"]
    Gpu["Compositor / GPU Process<br/>(Display List Aggregation, wgpu Surface Submission)"]

    Hub <-->|"IPC"| Net
    Hub <-->|"IPC"| RenderA
    Hub <-->|"IPC"| RenderB
    Hub <-->|"IPC"| Img
    Hub <-->|"IPC"| Gpu
    RenderA -->|"Display Lists / Frames"| Gpu
    RenderB -->|"Display Lists / Frames"| Gpu
    RenderA <-->|"Mediated Fetch"| Net
    RenderB <-->|"Mediated Fetch"| Net
```

Key properties:
- **Site Isolation**: Cross-site documents and iframes run in distinct renderer processes.
- **No direct OS privileges in WebContent**: Disk, raw sockets, and GPU handles live outside content processes.
- **Parallel Style/Layout within WebContent** (future optimization inspired by Servo): Only introduced once single-threaded correctness and benchmarks justify it.
